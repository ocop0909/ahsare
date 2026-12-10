//! Apples-to-apples CPU matrix and bare-metal FFN benchmark suite for Ahsare CLI.

use std::fmt::Write as _;
use std::hint::black_box;
use std::time::Instant;

use ahsare_ai_dsl::{
    compare_tokens, compile_and_run_bare_metal_iters, parse_ai_kernel, verify_shapes,
    AHSARE_FFN_V2, PYTORCH_FFN_REF,
};
use ahsare_matrix::{
    active_simd_backend, rms_norm_row, silu, BitMat158, DenseMatF32, FusedFfnKernel, LowRankMat,
    SparseZeroSkipMat,
};

const BENCH_BATCH: usize = 8;
const BENCH_DIM: usize = 256;
const BENCH_HIDDEN: usize = 512;
const BENCH_RANK: usize = 32;
const BENCH_ITERS: usize = 100;
const BENCH_WARMUP: usize = 2;
const BENCH_TILE_SIZE: usize = 64;

/// Single row in the Ahsare benchmark comparison table.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchmarkRow {
    /// Human-readable name of the matrix/kernel engine.
    pub name: String,
    /// Total weight memory footprint in bytes across `W1` and `W2`.
    pub memory_bytes: usize,
    /// RAM reduction factor relative to `DenseMatF32`.
    pub ram_reduction: f64,
    /// Total elapsed execution time across `iters` iterations in microseconds.
    pub total_us: u64,
    /// Average per-iteration latency in microseconds.
    pub avg_us: f64,
    /// Speedup factor relative to `DenseMatF32`.
    pub speedup: f64,
    /// Cosine similarity against the `DenseMatF32` reference output (or `1.0` when identical).
    pub cosine_sim: f64,
}

/// Complete report produced by [`run_full_benchmark`].
#[derive(Debug, Clone, PartialEq)]
pub struct BenchmarkSuiteReport {
    /// Batch size (`B`).
    pub batch: usize,
    /// Embedding dimension (`D`).
    pub dim: usize,
    /// Hidden FFN dimension (`H`).
    pub hidden: usize,
    /// Low-rank factorization rank (`r`).
    pub rank: usize,
    /// Number of timed iterations per engine.
    pub iters: usize,
    /// Active CPU SIMD backend detected at runtime.
    pub simd_backend: String,
    /// Benchmark rows ordered from baseline to bare-metal.
    pub rows: Vec<BenchmarkRow>,
    /// Subword token count for PyTorch/Triton FFN reference.
    pub pytorch_tokens: usize,
    /// Subword token count for Ahsare AI-DSL FFN kernel.
    pub ahsare_tokens: usize,
    /// Percentage of LLM tokens saved by Ahsare AI-DSL.
    pub token_savings_percent: f64,
    /// Compiled bare-metal binary size in bytes, if `clang` succeeded.
    pub bare_metal_binary_bytes: Option<u64>,
    /// Error message if bare-metal C99 compilation was skipped/unavailable.
    pub bare_metal_note: Option<String>,
}

impl BenchmarkSuiteReport {
    /// Formats the benchmark results into a readable ASCII summary table.
    pub fn format_table(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "========================================================================================================="
        );
        let _ = writeln!(
            out,
            "                                    AHSARE 0.2.0-alpha BENCHMARK SUITE                                   "
        );
        let _ = writeln!(
            out,
            "========================================================================================================="
        );
        let _ = writeln!(
            out,
            "  Workload: RMSNorm(x) -> W1[{dim},{hidden}] -> SiLU -> W2[{hidden},{dim}]  |  batch={batch}, rank={rank}, iters={iters}",
            dim = self.dim,
            hidden = self.hidden,
            batch = self.batch,
            rank = self.rank,
            iters = self.iters,
        );
        let _ = writeln!(out, "  Active SIMD Backend: {}", self.simd_backend);
        let _ = writeln!(
            out,
            "  AI-DSL Token Savings: {} tokens vs {} PyTorch/Triton tokens ({:.2}% saved)",
            self.ahsare_tokens, self.pytorch_tokens, self.token_savings_percent
        );
        if let Some(bin_bytes) = self.bare_metal_binary_bytes {
            let _ = writeln!(out, "  Bare-Metal C99 Binary: {} bytes (-O3)", bin_bytes);
        } else if let Some(note) = &self.bare_metal_note {
            let _ = writeln!(out, "  Bare-Metal C99 Note: {note}");
        }
        let _ = writeln!(
            out,
            "---------------------------------------------------------------------------------------------------------"
        );
        let _ = writeln!(
            out,
            "  {:<26} {:>11} {:>9} {:>12} {:>11} {:>9} {:>10}",
            "Engine", "Weights", "RAM Red.", "Total (µs)", "Avg (µs)", "Speedup", "CosSim"
        );
        let _ = writeln!(
            out,
            "---------------------------------------------------------------------------------------------------------"
        );
        for row in &self.rows {
            let _ = writeln!(
                out,
                "  {:<26} {:>9} B {:>8.2}x {:>12} {:>11.2} {:>8.2}x {:>10.6}",
                row.name,
                row.memory_bytes,
                row.ram_reduction,
                row.total_us,
                row.avg_us,
                row.speedup,
                row.cosine_sim
            );
        }
        let _ = writeln!(
            out,
            "========================================================================================================="
        );
        out
    }
}

/// Executes the apples-to-apples Ahsare FFN benchmark suite across all matrix engines
/// (`DenseMatF32`, `BitMat158 T-MAC SIMD`, `BitMat158 add-only f32`, `SparseZeroSkipMat`,
/// `LowRankMat`, `FusedFfnKernel`, and `Bare-Metal C99`).
pub fn run_full_benchmark() -> BenchmarkSuiteReport {
    let batch = BENCH_BATCH;
    let dim = BENCH_DIM;
    let hidden = BENCH_HIDDEN;
    let rank = BENCH_RANK;
    let iters = BENCH_ITERS;

    let w1_dense = DenseMatF32::deterministic_init(dim, hidden, 42);
    let w2_dense = DenseMatF32::deterministic_init(hidden, dim, 43);
    let x = DenseMatF32::deterministic_init(batch, dim, 7).data;

    let w1_t158 = BitMat158::from_f32_absmean(&w1_dense.data, dim, hidden)
        .expect("valid BitMat158 w1 dimensions");
    let w2_t158 = BitMat158::from_f32_absmean(&w2_dense.data, hidden, dim)
        .expect("valid BitMat158 w2 dimensions");

    let w1_sparse = SparseZeroSkipMat::from_2_4_structured(&w1_dense.data, dim, hidden)
        .expect("valid 2:4 sparse w1");
    let w2_sparse = SparseZeroSkipMat::from_2_4_structured(&w2_dense.data, hidden, dim)
        .expect("valid 2:4 sparse w2");

    let w1_lr = LowRankMat::deterministic_init(dim, hidden, rank, 42)
        .expect("valid low-rank w1");
    let w2_lr = LowRankMat::deterministic_init(hidden, dim, rank, 43)
        .expect("valid low-rank w2");

    let fused_kernel = FusedFfnKernel::new(
        dim,
        hidden,
        BENCH_TILE_SIZE,
        w1_t158.clone(),
        w2_t158.clone(),
    )
    .expect("valid FusedFfnKernel");

    let dense_mem = w1_dense.memory_bytes() + w2_dense.memory_bytes();
    let t158_mem = w1_t158.memory_bytes() + w2_t158.memory_bytes();
    let sparse_mem = w1_sparse.memory_bytes() + w2_sparse.memory_bytes();
    let lr_mem = w1_lr.memory_bytes() + w2_lr.memory_bytes();

    let mut x_norm = vec![0.0_f32; batch * dim];
    let mut h_buf = vec![0.0_f32; batch * hidden];
    let mut out_dense = vec![0.0_f32; batch * dim];
    let mut out_buf = vec![0.0_f32; batch * dim];
    let mut lr_scratch = vec![0.0_f32; batch * rank];
    let mut fused_scratch = vec![0.0_f32; batch * dim + BENCH_TILE_SIZE];

    // 1. DenseMatF32 baseline
    let dense_us = time_ffn(iters, || {
        run_rmsnorm(&x, batch, dim, &mut x_norm);
        let _ = w1_dense.matmul(black_box(&x_norm), batch, &mut h_buf);
        apply_silu(&mut h_buf);
        let _ = w2_dense.matmul(&h_buf, batch, &mut out_dense);
        black_box(&out_dense);
    });

    // 2. BitMat158 T-MAC SIMD
    let tmac_us = time_ffn(iters, || {
        run_rmsnorm(&x, batch, dim, &mut x_norm);
        let _ = w1_t158.matmul_tmac_simd(black_box(&x_norm), batch, &mut h_buf);
        apply_silu(&mut h_buf);
        let _ = w2_t158.matmul_tmac_simd(&h_buf, batch, &mut out_buf);
        black_box(&out_buf);
    });
    let tmac_cos = cosine_similarity(&out_dense, &out_buf);

    // 3. BitMat158 add-only f32
    let add_only_us = time_ffn(iters, || {
        run_rmsnorm(&x, batch, dim, &mut x_norm);
        let _ = w1_t158.matmul_add_only(black_box(&x_norm), batch, &mut h_buf);
        apply_silu(&mut h_buf);
        let _ = w2_t158.matmul_add_only(&h_buf, batch, &mut out_buf);
        black_box(&out_buf);
    });
    let add_only_cos = cosine_similarity(&out_dense, &out_buf);

    // 4. SparseZeroSkipMat (2:4 structured)
    let sparse_us = time_ffn(iters, || {
        run_rmsnorm(&x, batch, dim, &mut x_norm);
        let _ = w1_sparse.matmul_zero_skip(black_box(&x_norm), batch, &mut h_buf);
        apply_silu(&mut h_buf);
        let _ = w2_sparse.matmul_zero_skip(&h_buf, batch, &mut out_buf);
        black_box(&out_buf);
    });
    let sparse_cos = cosine_similarity(&out_dense, &out_buf);

    // 5. LowRankMat (rank = 32)
    let lr_us = time_ffn(iters, || {
        run_rmsnorm(&x, batch, dim, &mut x_norm);
        let _ = w1_lr.matmul_factorized(black_box(&x_norm), batch, &mut lr_scratch, &mut h_buf);
        apply_silu(&mut h_buf);
        let _ = w2_lr.matmul_factorized(&h_buf, batch, &mut lr_scratch, &mut out_buf);
        black_box(&out_buf);
    });
    let lr_cos = cosine_similarity(&out_dense, &out_buf);

    // 6. FusedFfnKernel (L1-tiled zero-DRAM T-MAC SIMD)
    let fused_us = time_ffn(iters, || {
        let _ = fused_kernel.forward_tmac_simd(
            black_box(&x),
            batch,
            &mut fused_scratch,
            &mut out_buf,
        );
        black_box(&out_buf);
    });
    let fused_cos = cosine_similarity(&out_dense, &out_buf);

    let mut rows = vec![
        make_row("DenseMatF32 (baseline)", dense_mem, dense_mem, dense_us, dense_us, iters, 1.0),
        make_row("BitMat158 T-MAC SIMD", t158_mem, dense_mem, tmac_us, dense_us, iters, tmac_cos),
        make_row("BitMat158 add-only f32", t158_mem, dense_mem, add_only_us, dense_us, iters, add_only_cos),
        make_row("SparseZeroSkipMat (2:4)", sparse_mem, dense_mem, sparse_us, dense_us, iters, sparse_cos),
        make_row("LowRankMat (rank=32)", lr_mem, dense_mem, lr_us, dense_us, iters, lr_cos),
        make_row("FusedFfnKernel (L1-tiled)", t158_mem, dense_mem, fused_us, dense_us, iters, fused_cos),
    ];

    // 7. Bare-Metal C99 (-O3)
    let mut bare_metal_binary_bytes = None;
    let mut bare_metal_note = None;
    if let Ok(kernel) = parse_ai_kernel(AHSARE_FFN_V2) {
        if verify_shapes(&kernel).is_ok() {
            let out_bin = std::env::temp_dir().join(format!(
                "ahsare_cli_bench_c99_{}",
                std::process::id()
            ));
            match compile_and_run_bare_metal_iters(&kernel, batch, dim, hidden, iters, &out_bin) {
                Ok(rep) => {
                    bare_metal_binary_bytes = Some(rep.binary_size_bytes);
                    rows.push(make_row(
                        "Bare-Metal C99 (-O3)",
                        t158_mem,
                        dense_mem,
                        rep.elapsed_us,
                        dense_us,
                        iters,
                        fused_cos,
                    ));
                    let _ = std::fs::remove_file(&rep.output_path);
                }
                Err(err) => {
                    bare_metal_note = Some(format!("skipped ({err})"));
                }
            }
        }
    }

    let tokens = compare_tokens(PYTORCH_FFN_REF, AHSARE_FFN_V2);

    BenchmarkSuiteReport {
        batch,
        dim,
        hidden,
        rank,
        iters,
        simd_backend: active_simd_backend().to_string(),
        rows,
        pytorch_tokens: tokens.pytorch_tokens,
        ahsare_tokens: tokens.ahsare_tokens,
        token_savings_percent: tokens.savings_percent,
        bare_metal_binary_bytes,
        bare_metal_note,
    }
}

fn time_ffn(iters: usize, mut f: impl FnMut()) -> u64 {
    for _ in 0..BENCH_WARMUP {
        f();
    }
    let start = Instant::now();
    for _ in 0..iters {
        f();
    }
    start.elapsed().as_micros() as u64
}

fn run_rmsnorm(x: &[f32], batch: usize, dim: usize, out: &mut [f32]) {
    for b in 0..batch {
        let off = b * dim;
        rms_norm_row(&x[off..off + dim], &mut out[off..off + dim]);
    }
}

fn apply_silu(buf: &mut [f32]) {
    for v in buf.iter_mut() {
        *v = silu(*v);
    }
}

fn make_row(
    name: &str,
    memory_bytes: usize,
    baseline_bytes: usize,
    total_us: u64,
    baseline_us: u64,
    iters: usize,
    cosine_sim: f64,
) -> BenchmarkRow {
    let ram_reduction = if memory_bytes == 0 {
        0.0
    } else {
        baseline_bytes as f64 / memory_bytes as f64
    };
    let avg_us = total_us as f64 / iters.max(1) as f64;
    let speedup = if total_us == 0 {
        0.0
    } else {
        baseline_us as f64 / total_us as f64
    };
    BenchmarkRow {
        name: name.to_string(),
        memory_bytes,
        ram_reduction,
        total_us,
        avg_us,
        speedup,
        cosine_sim,
    }
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
    debug_assert_eq!(a.len(), b.len());
    let mut dot = 0.0_f64;
    let mut na = 0.0_f64;
    let mut nb = 0.0_f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = x as f64;
        let yf = y as f64;
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    if na == 0.0 || nb == 0.0 {
        if na == 0.0 && nb == 0.0 {
            1.0
        } else {
            0.0
        }
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn benchmark_suite_runs_and_formats_clean_table() {
        let report = run_full_benchmark();
        assert_eq!(report.batch, 8);
        assert_eq!(report.dim, 256);
        assert_eq!(report.hidden, 512);
        assert_eq!(report.rank, 32);
        assert_eq!(report.iters, 100);
        assert!(report.rows.len() >= 6);
        assert!(report.token_savings_percent >= 75.0);

        let table = report.format_table();
        assert!(table.contains("AHSARE 0.2.0-alpha BENCHMARK SUITE"));
        assert!(table.contains("DenseMatF32 (baseline)"));
        assert!(table.contains("BitMat158 T-MAC SIMD"));
        assert!(table.contains("BitMat158 add-only f32"));
        assert!(table.contains("SparseZeroSkipMat (2:4)"));
        assert!(table.contains("LowRankMat (rank=32)"));
        assert!(table.contains("FusedFfnKernel (L1-tiled)"));
    }
}
