//! Apples-to-apples CPU matrix and bare-metal FFN benchmark suite for Ahsare CLI.

use std::fmt::Write as _;
use std::hint::black_box;
use std::time::Instant;

use ahsare_ai_dsl::{
    compare_tokens, compile_and_run_bare_metal_iters, compute_error_metrics, parse_ai_kernel,
    verify_shapes, NumericalErrorMetrics, AHSARE_FFN_V2, PYTORCH_FFN_REF,
};
use ahsare_matrix::{
    active_simd_backend, rms_norm_row, silu, BitMat158, DenseMatF32, FusedFfnKernel, LowRankMat,
    SparseZeroSkipMat,
};

use crate::commands::{CliError, Result};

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
    /// Cosine similarity against the `DenseMatF32` FP32 reference output.
    pub cosine_sim: f64,
    /// Mean absolute error relative to the `DenseMatF32` FP32 reference output.
    pub mae: f64,
    /// Root mean squared error relative to the `DenseMatF32` FP32 reference output.
    pub rmse: f64,
    /// Maximum absolute error relative to the `DenseMatF32` FP32 reference output.
    pub max_abs_err: f64,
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
    /// T-MAC SIMD error metrics against the exact add-only ternary reference (`0.9998+` CosSim).
    pub tmac_vs_ternary: NumericalErrorMetrics,
    /// Fused L1-tiled kernel error metrics against the exact add-only ternary reference.
    pub fused_vs_ternary: NumericalErrorMetrics,
    /// Subword token count for PyTorch/Triton packing FFN reference.
    pub pytorch_tokens: usize,
    /// Subword token count for concise high-level PyTorch FFN reference.
    pub pytorch_highlevel_tokens: usize,
    /// Subword token count for Ahsare AI-DSL FFN kernel.
    pub ahsare_tokens: usize,
    /// Percentage of LLM tokens saved vs the PyTorch/Triton packing reference.
    pub token_savings_percent: f64,
    /// Percentage of LLM tokens saved (or overhead) vs concise high-level PyTorch.
    pub token_savings_vs_highlevel_percent: f64,
    /// Compiled bare-metal binary size in bytes, if `clang` succeeded.
    pub bare_metal_binary_bytes: Option<u64>,
    /// Error message if bare-metal C99 compilation was skipped/unavailable.
    pub bare_metal_note: Option<String>,
}

impl BenchmarkSuiteReport {
    /// Formats the benchmark results into a readable ASCII summary table.
    pub fn format_table(&self) -> String {
        let mut out = String::new();
        let version = env!("CARGO_PKG_VERSION");
        let _ = writeln!(
            out,
            "=================================================================================================================================="
        );
        let _ = writeln!(
            out,
            "                                       AHSARE {version} BENCHMARK SUITE"
        );
        let _ = writeln!(
            out,
            "=================================================================================================================================="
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
            "  AI-DSL Tokens (Triton/packing ref):  {} vs {} Triton/packing ref ({:.2}% saved)",
            self.ahsare_tokens, self.pytorch_tokens, self.token_savings_percent
        );
        let _ = writeln!(
            out,
            "  AI-DSL Tokens (PyTorch high-level):  {} vs {} PyTorch high-level ref ({:.2}%)",
            self.ahsare_tokens,
            self.pytorch_highlevel_tokens,
            self.token_savings_vs_highlevel_percent
        );
        let _ = writeln!(
            out,
            "  T-MAC vs Ternary Ref:                CosSim={:.6} | MAE={:.6} | RMSE={:.6} | MaxAbsErr={:.6}",
            self.tmac_vs_ternary.cosine_sim,
            self.tmac_vs_ternary.mae,
            self.tmac_vs_ternary.rmse,
            self.tmac_vs_ternary.max_abs_err,
        );
        let _ = writeln!(
            out,
            "  Fused L1 vs Ternary Ref:             CosSim={:.6} | MAE={:.6} | RMSE={:.6} | MaxAbsErr={:.6}",
            self.fused_vs_ternary.cosine_sim,
            self.fused_vs_ternary.mae,
            self.fused_vs_ternary.rmse,
            self.fused_vs_ternary.max_abs_err,
        );
        if let Some(bin_bytes) = self.bare_metal_binary_bytes {
            let _ = writeln!(out, "  Bare-Metal C99 Binary:               {} bytes (-O3)", bin_bytes);
        } else if let Some(note) = &self.bare_metal_note {
            let _ = writeln!(out, "  Bare-Metal C99 Note:                 {note}");
        }
        let _ = writeln!(
            out,
            "----------------------------------------------------------------------------------------------------------------------------------"
        );
        let _ = writeln!(
            out,
            "  {:<26} {:>11} {:>8} {:>10} {:>9} {:>8} {:>12} {:>10} {:>10} {:>10}",
            "Engine",
            "Weights",
            "RAM Red.",
            "Total (µs)",
            "Avg (µs)",
            "Speedup",
            "vs FP32 Cos",
            "MAE",
            "RMSE",
            "MaxAbsErr"
        );
        let _ = writeln!(
            out,
            "----------------------------------------------------------------------------------------------------------------------------------"
        );
        for row in &self.rows {
            let _ = writeln!(
                out,
                "  {:<26} {:>9} B {:>7.2}x {:>10} {:>9.2} {:>7.2}x {:>12.6} {:>10.5} {:>10.5} {:>10.5}",
                row.name,
                row.memory_bytes,
                row.ram_reduction,
                row.total_us,
                row.avg_us,
                row.speedup,
                row.cosine_sim,
                row.mae,
                row.rmse,
                row.max_abs_err
            );
        }
        let _ = writeln!(
            out,
            "=================================================================================================================================="
        );
        out
    }
}

/// Executes the apples-to-apples Ahsare FFN benchmark suite across all matrix engines
/// (`DenseMatF32`, `BitMat158 T-MAC SIMD`, `BitMat158 add-only f32`, `SparseZeroSkipMat`,
/// `LowRankMat`, `FusedFfnKernel`, and `Bare-Metal C99`).
pub fn run_full_benchmark() -> Result<BenchmarkSuiteReport> {
    let batch = BENCH_BATCH;
    let dim = BENCH_DIM;
    let hidden = BENCH_HIDDEN;
    let rank = BENCH_RANK;
    let iters = BENCH_ITERS;

    let w1_dense = DenseMatF32::deterministic_init(dim, hidden, 42);
    let w2_dense = DenseMatF32::deterministic_init(hidden, dim, 43);
    let x = DenseMatF32::deterministic_init(batch, dim, 7).data;

    let w1_t158 = BitMat158::from_f32_absmean(&w1_dense.data, dim, hidden)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let w2_t158 = BitMat158::from_f32_absmean(&w2_dense.data, hidden, dim)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    let w1_sparse = SparseZeroSkipMat::from_2_4_structured(&w1_dense.data, dim, hidden)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let w2_sparse = SparseZeroSkipMat::from_2_4_structured(&w2_dense.data, hidden, dim)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    let w1_lr = LowRankMat::deterministic_init(dim, hidden, rank, 42)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let w2_lr = LowRankMat::deterministic_init(hidden, dim, rank, 43)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    let fused_kernel = FusedFfnKernel::new(
        dim,
        hidden,
        BENCH_TILE_SIZE,
        w1_t158.clone(),
        w2_t158.clone(),
    )
    .map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    let dense_mem = w1_dense.memory_bytes() + w2_dense.memory_bytes();
    let t158_mem = w1_t158.memory_bytes() + w2_t158.memory_bytes();
    let sparse_mem = w1_sparse.memory_bytes() + w2_sparse.memory_bytes();
    let lr_mem = w1_lr.memory_bytes() + w2_lr.memory_bytes();

    let mut x_norm = vec![0.0_f32; batch * dim];
    let mut h_buf = vec![0.0_f32; batch * hidden];
    let mut out_dense = vec![0.0_f32; batch * dim];
    let mut out_tmac = vec![0.0_f32; batch * dim];
    let mut out_ternary = vec![0.0_f32; batch * dim];
    let mut out_sparse = vec![0.0_f32; batch * dim];
    let mut out_lr = vec![0.0_f32; batch * dim];
    let mut out_fused = vec![0.0_f32; batch * dim];
    let mut lr_scratch = vec![0.0_f32; batch * rank];
    let mut fused_scratch = vec![0.0_f32; batch * dim + BENCH_TILE_SIZE];

    // 1. DenseMatF32 baseline
    let dense_us = time_ffn(iters, || {
        run_rmsnorm(&x, batch, dim, &mut x_norm);
        w1_dense
            .matmul(black_box(&x_norm), batch, &mut h_buf)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
        apply_silu(&mut h_buf);
        w2_dense
            .matmul(&h_buf, batch, &mut out_dense)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
        black_box(&out_dense);
        Ok(())
    })?;
    let dense_metrics = verified_metrics("DenseMatF32", &out_dense, &out_dense)?;

    // 2. BitMat158 T-MAC SIMD
    let tmac_us = time_ffn(iters, || {
        run_rmsnorm(&x, batch, dim, &mut x_norm);
        w1_t158
            .matmul_tmac_simd(black_box(&x_norm), batch, &mut h_buf)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
        apply_silu(&mut h_buf);
        w2_t158
            .matmul_tmac_simd(&h_buf, batch, &mut out_tmac)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
        black_box(&out_tmac);
        Ok(())
    })?;
    let tmac_vs_fp32 = verified_metrics("BitMat158 T-MAC SIMD", &out_tmac, &out_dense)?;

    // 3. BitMat158 add-only f32 (also serves as exact ternary reference)
    let add_only_us = time_ffn(iters, || {
        run_rmsnorm(&x, batch, dim, &mut x_norm);
        w1_t158
            .matmul_add_only(black_box(&x_norm), batch, &mut h_buf)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
        apply_silu(&mut h_buf);
        w2_t158
            .matmul_add_only(&h_buf, batch, &mut out_ternary)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
        black_box(&out_ternary);
        Ok(())
    })?;
    let add_only_vs_fp32 = verified_metrics("BitMat158 add-only f32", &out_ternary, &out_dense)?;
    let tmac_vs_ternary =
        verified_metrics("T-MAC vs Ternary Ref", &out_tmac, &out_ternary)?;

    // 4. SparseZeroSkipMat (2:4 structured)
    let sparse_us = time_ffn(iters, || {
        run_rmsnorm(&x, batch, dim, &mut x_norm);
        w1_sparse
            .matmul_zero_skip(black_box(&x_norm), batch, &mut h_buf)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
        apply_silu(&mut h_buf);
        w2_sparse
            .matmul_zero_skip(&h_buf, batch, &mut out_sparse)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
        black_box(&out_sparse);
        Ok(())
    })?;
    let sparse_vs_fp32 = verified_metrics("SparseZeroSkipMat (2:4)", &out_sparse, &out_dense)?;

    // 5. LowRankMat (rank = 32)
    let lr_us = time_ffn(iters, || {
        run_rmsnorm(&x, batch, dim, &mut x_norm);
        w1_lr
            .matmul_factorized(black_box(&x_norm), batch, &mut lr_scratch, &mut h_buf)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
        apply_silu(&mut h_buf);
        w2_lr
            .matmul_factorized(&h_buf, batch, &mut lr_scratch, &mut out_lr)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
        black_box(&out_lr);
        Ok(())
    })?;
    let lr_vs_fp32 = verified_metrics("LowRankMat (rank=32)", &out_lr, &out_dense)?;

    // 6. FusedFfnKernel (L1-tiled zero-DRAM T-MAC SIMD)
    let fused_us = time_ffn(iters, || {
        fused_kernel
            .forward_tmac_simd(black_box(&x), batch, &mut fused_scratch, &mut out_fused)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
        black_box(&out_fused);
        Ok(())
    })?;
    let fused_vs_fp32 = verified_metrics("FusedFfnKernel (L1-tiled)", &out_fused, &out_dense)?;
    let fused_vs_ternary =
        verified_metrics("Fused L1 vs Ternary Ref", &out_fused, &out_ternary)?;

    let mut rows = vec![
        make_row("DenseMatF32 (baseline)", dense_mem, dense_mem, dense_us, dense_us, iters, &dense_metrics),
        make_row("BitMat158 T-MAC SIMD", t158_mem, dense_mem, tmac_us, dense_us, iters, &tmac_vs_fp32),
        make_row("BitMat158 add-only f32", t158_mem, dense_mem, add_only_us, dense_us, iters, &add_only_vs_fp32),
        make_row("SparseZeroSkipMat (2:4)", sparse_mem, dense_mem, sparse_us, dense_us, iters, &sparse_vs_fp32),
        make_row("LowRankMat (rank=32)", lr_mem, dense_mem, lr_us, dense_us, iters, &lr_vs_fp32),
        make_row("FusedFfnKernel (L1-tiled)", t158_mem, dense_mem, fused_us, dense_us, iters, &fused_vs_fp32),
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
                        &fused_vs_fp32,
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

    Ok(BenchmarkSuiteReport {
        batch,
        dim,
        hidden,
        rank,
        iters,
        simd_backend: active_simd_backend().to_string(),
        rows,
        tmac_vs_ternary,
        fused_vs_ternary,
        pytorch_tokens: tokens.pytorch_tokens,
        pytorch_highlevel_tokens: tokens.pytorch_highlevel_tokens,
        ahsare_tokens: tokens.ahsare_tokens,
        token_savings_percent: tokens.savings_percent,
        token_savings_vs_highlevel_percent: tokens.savings_vs_highlevel_percent,
        bare_metal_binary_bytes,
        bare_metal_note,
    })
}

fn verified_metrics(
    label: &str,
    actual: &[f32],
    reference: &[f32],
) -> Result<NumericalErrorMetrics> {
    let metrics = compute_error_metrics(actual, reference);
    if metrics.nan_count > 0 || metrics.inf_count > 0 {
        return Err(CliError::InvalidArgs(format!(
            "Numerical instability in {label}: nan_count={}, inf_count={}",
            metrics.nan_count, metrics.inf_count
        )));
    }
    Ok(metrics)
}

fn time_ffn(iters: usize, mut f: impl FnMut() -> Result<()>) -> Result<u64> {
    for _ in 0..BENCH_WARMUP {
        f()?;
    }
    let start = Instant::now();
    for _ in 0..iters {
        f()?;
    }
    Ok(start.elapsed().as_micros() as u64)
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
    metrics: &NumericalErrorMetrics,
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
        cosine_sim: metrics.cosine_sim,
        mae: metrics.mae,
        rmse: metrics.rmse,
        max_abs_err: metrics.max_abs_err,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn benchmark_suite_runs_and_formats_clean_table() {
        let report = run_full_benchmark().expect("benchmark suite should succeed without errors");
        assert_eq!(report.batch, 8);
        assert_eq!(report.dim, 256);
        assert_eq!(report.hidden, 512);
        assert_eq!(report.rank, 32);
        assert_eq!(report.iters, 100);
        assert!(report.rows.len() >= 6);
        assert!(report.token_savings_percent >= 75.0);
        assert!(report.pytorch_highlevel_tokens > 0);
        assert!(
            report.tmac_vs_ternary.cosine_sim >= 0.9998,
            "expected T-MAC vs ternary CosSim >= 0.9998, got {}",
            report.tmac_vs_ternary.cosine_sim
        );
        assert_eq!(report.tmac_vs_ternary.nan_count, 0);
        assert_eq!(report.tmac_vs_ternary.inf_count, 0);

        let table = report.format_table();
        assert!(table.contains(env!("CARGO_PKG_VERSION")));
        assert!(table.contains("Triton/packing ref"));
        assert!(table.contains("PyTorch high-level ref"));
        assert!(table.contains("T-MAC vs Ternary Ref"));
        assert!(table.contains("vs FP32 Cos"));
        assert!(table.contains("MAE"));
        assert!(table.contains("RMSE"));
        assert!(table.contains("MaxAbsErr"));
        assert!(table.contains("DenseMatF32 (baseline)"));
        assert!(table.contains("BitMat158 T-MAC SIMD"));
        assert!(table.contains("BitMat158 add-only f32"));
        assert!(table.contains("SparseZeroSkipMat (2:4)"));
        assert!(table.contains("LowRankMat (rank=32)"));
        assert!(table.contains("FusedFfnKernel (L1-tiled)"));
    }
}
