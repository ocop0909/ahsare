//! Ahsare v2.2 benchmark suite and performance reporting.

use std::hint::black_box;
use std::time::Instant;

use ahsare_ai_dsl::{
    compare_tokens, compile_and_run_bare_metal_iters, parse_ai_kernel, TokenSavingsReport,
    AHSARE_FFN_V2, PYTORCH_FFN_REF,
};
use ahsare_matrix::{
    active_simd_backend, rms_norm_row, silu, BitMat158, DenseMatF32, FusedFfnKernel, LowRankMat,
    SparseZeroSkipMat,
};

/// Comprehensive benchmark report comparing dense baseline matrices, 1.58-bit ternary
/// (add-only & T-MAC SIMD), sparse zero-skip, low-rank factorized, fused FFN kernels,
/// and bare-metal compiled C binaries.
#[derive(Clone, Debug)]
pub struct BenchmarkSuiteReport {
    /// Batch size (`B`).
    pub batch: usize,
    /// Model embedding dimension (`D`).
    pub dim: usize,
    /// FFN hidden dimension (`H`).
    pub hidden: usize,
    /// Low-rank factorization rank (`r`).
    pub rank: usize,
    /// Timed iterations executed per engine.
    pub iterations: usize,
    /// Subword token savings vs PyTorch/Triton reference.
    pub tokens: TokenSavingsReport,
    /// Dense `f32` weight storage in bytes (`W1 + W2`).
    pub dense_bytes: usize,
    /// 1.58-bit ternary packed storage in bytes (`W1 + W2`).
    pub t158_bytes: usize,
    /// 2:4 structured CSR sparse storage in bytes (`W1 + W2`).
    pub sparse_bytes: usize,
    /// Low-rank factorized storage in bytes (`W1 + W2`).
    pub lowrank_bytes: usize,
    /// Memory compression ratio `dense_bytes / t158_bytes`.
    pub ram_reduction_t158: f64,
    /// Achieved sparsity percentage for 2:4 structured CSR weights.
    pub sparse_sparsity_pct: f64,
    /// Memory compression ratio `dense_bytes / sparse_bytes`.
    pub ram_reduction_sparse: f64,
    /// Memory compression ratio `dense_bytes / lowrank_bytes`.
    pub ram_reduction_lowrank: f64,
    /// Elapsed time (µs) for `DenseMatF32` 2-layer projection pair.
    pub dense_us: u64,
    /// Elapsed time (µs) for `BitMat158` add-only 2-layer projection pair.
    pub t158_us: u64,
    /// Elapsed time (µs) for `BitMat158` T-MAC SIMD 2-layer projection pair.
    pub t158_tmac_us: u64,
    /// Elapsed time (µs) for `SparseZeroSkipMat` 2:4 CSR 2-layer projection pair.
    pub sparse_us: u64,
    /// Elapsed time (µs) for `LowRankMat` factorized 2-layer projection pair.
    pub lowrank_us: u64,
    /// Elapsed time (µs) for unfused `DenseMatF32` full FFN (`RMSNorm -> W1 -> SiLU -> W2`).
    pub dense_ffn_us: u64,
    /// Elapsed time (µs) for Rust `FusedFfnKernel` (`RMSNorm -> t158 -> SiLU -> t158`).
    pub fused_ffn_us: u64,
    /// Elapsed time (µs) for Rust `FusedFfnKernel` T-MAC SIMD (`forward_tmac_simd`).
    pub fused_ffn_tmac_us: u64,
    /// Elapsed time (µs) for bare-metal C99/SIMD (`clang -O3 -march=native`) full FFN.
    pub bare_metal_c_us: u64,
    /// Compiled native binary size in bytes.
    pub bare_metal_binary_bytes: u64,
    /// Cosine similarity between `matmul_tmac_simd` and exact `matmul_add_only`.
    pub tmac_cosine_sim: f64,
    /// Active SIMD backend detected at runtime (`AVX2 (vpshufb)`, `NEON (vqtbl1q)`, or `Portable LUT`).
    pub simd_backend: String,
}

impl BenchmarkSuiteReport {
    /// Formats a clean aligned ASCII/Unicode summary table showing Token %, RAM bytes & reduction factor,
    /// real CPU execution times in µs, speedups vs Dense, and T-MAC cosine similarity.
    pub fn format_table(&self) -> String {
        let mut s = String::new();
        let tmac_speedup = ratio_f64(self.dense_us, self.t158_tmac_us);
        let fused_tmac_speedup = ratio_f64(self.dense_ffn_us, self.fused_ffn_tmac_us);
        let c_tmac_speedup = ratio_f64(self.dense_ffn_us, self.bare_metal_c_us);

        s.push_str("========================================================================================\n");
        s.push_str("                  AHSARE v2.2 BARE-METAL & T-MAC SIMD BENCHMARK SUITE                   \n");
        s.push_str("========================================================================================\n");
        s.push_str(&format!(
            "Configuration: batch = {}, dim = {}, hidden = {}, rank = {}, iters = {}\n",
            self.batch, self.dim, self.hidden, self.rank, self.iterations
        ));
        s.push_str(&format!("SIMD Backend:  {}\n", self.simd_backend));
        s.push_str("----------------------------------------------------------------------------------------\n");
        s.push_str(" [1] SUBWORD TOKEN SAVINGS (vs PyTorch/Standard LLM Tokenizer)\n");
        s.push_str(&format!(
            "     PyTorch Tokens:    {:>8}\n",
            self.tokens.pytorch_tokens
        ));
        s.push_str(&format!(
            "     Ahsare Tokens:     {:>8}\n",
            self.tokens.ahsare_tokens
        ));
        s.push_str(&format!(
            "     Token Savings:     {:>7.2}%\n",
            self.tokens.savings_percent
        ));
        s.push_str("----------------------------------------------------------------------------------------\n");
        s.push_str(" [2] MEMORY FOOTPRINT & RAM REDUCTION FACTORS\n");
        s.push_str(&format!(
            "     Dense Baseline:    {:>8} bytes\n",
            self.dense_bytes
        ));
        s.push_str(&format!(
            "     BitMat 1.58-bit:   {:>8} bytes (RAM Reduction: {:.2}x)\n",
            self.t158_bytes, self.ram_reduction_t158
        ));
        s.push_str(&format!(
            "     Sparse Zero-Skip:  {:>8} bytes (Sparsity: {:.2}%, RAM Reduction: {:.2}x)\n",
            self.sparse_bytes, self.sparse_sparsity_pct, self.ram_reduction_sparse
        ));
        s.push_str(&format!(
            "     Low-Rank Factor:   {:>8} bytes (RAM Reduction: {:.2}x)\n",
            self.lowrank_bytes, self.ram_reduction_lowrank
        ));
        s.push_str("----------------------------------------------------------------------------------------\n");
        s.push_str(&format!(
            " [3A] 2-LAYER PROJECTION PAIR (W1[D,H] + W2[H,D], {} iters, no activation)\n",
            self.iterations
        ));
        s.push_str(&format!(
            "     DenseMatF32:                   {:>8} µs (1.00x)\n",
            self.dense_us
        ));
        s.push_str(&format!(
            "     BitMat158 (add-only f32):      {:>8} µs ({:.2}x vs Dense)\n",
            self.t158_us,
            ratio_f64(self.dense_us, self.t158_us)
        ));
        s.push_str(&format!(
            "     BitMat158 (T-MAC SIMD):        {:>8} µs ({:.2}x vs Dense, cos_sim = {:.6})\n",
            self.t158_tmac_us, tmac_speedup, self.tmac_cosine_sim
        ));
        s.push_str(&format!(
            "     SparseZeroSkip (2:4 CSR):      {:>8} µs\n",
            self.sparse_us
        ));
        s.push_str(&format!(
            "     LowRankMat (rank={:<2}):          {:>8} µs\n",
            self.rank, self.lowrank_us
        ));
        s.push_str("----------------------------------------------------------------------------------------\n");
        s.push_str(&format!(
            " [3B] FULL END-TO-END FFN (RMSNorm -> W1 -> SiLU -> W2, {} iters)\n",
            self.iterations
        ));
        s.push_str(&format!(
            "     DenseMatF32 Unfused FFN:                       {:>8} µs (1.00x)\n",
            self.dense_ffn_us
        ));
        s.push_str(&format!(
            "     Rust FusedFfnKernel (t158 add-only f32):       {:>8} µs ({:.2}x vs Dense)\n",
            self.fused_ffn_us,
            ratio_f64(self.dense_ffn_us, self.fused_ffn_us)
        ));
        s.push_str(&format!(
            "     Rust FusedFfnKernel (t158 T-MAC SIMD):         {:>8} µs ({:.2}x vs Dense)\n",
            self.fused_ffn_tmac_us, fused_tmac_speedup
        ));
        s.push_str(&format!(
            "     Bare-Metal C99 (clang -O3 -march=native, T-MAC): {:>6} µs ({:.2}x vs Dense, Binary: {} bytes)\n",
            self.bare_metal_c_us, c_tmac_speedup, self.bare_metal_binary_bytes
        ));
        s.push_str("========================================================================================\n");
        s
    }
}

fn ratio_f64(num: u64, denom: u64) -> f64 {
    if denom == 0 {
        0.0
    } else {
        num as f64 / denom as f64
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

/// Runs the full apples-to-apples benchmark suite across all matrix representations,
/// unfused dense FFN vs fused FFN kernels (add-only & T-MAC SIMD), subword token savings,
/// and bare-metal C execution.
pub fn run_full_benchmark() -> BenchmarkSuiteReport {
    let batch = 8;
    let dim = 256;
    let hidden = 512;
    let rank = 32;
    let warmup = 2;
    let iterations = 100;

    let simd_backend = active_simd_backend().to_string();

    // 1. Token Savings
    let tokens = compare_tokens(PYTORCH_FFN_REF, AHSARE_FFN_V2);

    // 2. Shared realistic deterministic weights & inputs
    let dense_w1 = DenseMatF32::deterministic_init(dim, hidden, 42);
    let dense_w2 = DenseMatF32::deterministic_init(hidden, dim, 43);
    let x = DenseMatF32::deterministic_init(batch, dim, 7).data;

    let t158_w1 = BitMat158::from_f32_absmean(&dense_w1.data, dim, hidden).unwrap();
    let t158_w2 = BitMat158::from_f32_absmean(&dense_w2.data, hidden, dim).unwrap();

    let sparse_w1 = SparseZeroSkipMat::from_2_4_structured(&dense_w1.data, dim, hidden).unwrap();
    let sparse_w2 = SparseZeroSkipMat::from_2_4_structured(&dense_w2.data, hidden, dim).unwrap();

    let lowrank_w1 = LowRankMat::deterministic_init(dim, hidden, rank, 42).unwrap();
    let lowrank_w2 = LowRankMat::deterministic_init(hidden, dim, rank, 43).unwrap();

    let dense_bytes = dense_w1.memory_bytes() + dense_w2.memory_bytes();
    let t158_bytes = t158_w1.memory_bytes() + t158_w2.memory_bytes();
    let sparse_bytes = sparse_w1.memory_bytes() + sparse_w2.memory_bytes();
    let lowrank_bytes = lowrank_w1.memory_bytes() + lowrank_w2.memory_bytes();

    let total_weights = dim * hidden + hidden * dim;
    let sparse_nnz = sparse_w1.values.len() + sparse_w2.values.len();
    let sparse_sparsity_pct = ((total_weights - sparse_nnz) as f64 / total_weights as f64) * 100.0;

    let ram_reduction_t158 = dense_bytes as f64 / t158_bytes as f64;
    let ram_reduction_sparse = dense_bytes as f64 / sparse_bytes as f64;
    let ram_reduction_lowrank = dense_bytes as f64 / lowrank_bytes as f64;

    // 3A. 2-Layer Projection Pair timings (2 warmup + 100 timed iterations)
    let mut out_dense = vec![0.0_f32; batch * hidden];
    let mut out_dense2 = vec![0.0_f32; batch * dim];
    for _ in 0..warmup {
        dense_w1.matmul(black_box(&x), batch, &mut out_dense).unwrap();
        dense_w2.matmul(&out_dense, batch, &mut out_dense2).unwrap();
        black_box(&out_dense2);
    }
    let start = Instant::now();
    for _ in 0..iterations {
        dense_w1.matmul(black_box(&x), batch, &mut out_dense).unwrap();
        dense_w2.matmul(&out_dense, batch, &mut out_dense2).unwrap();
        black_box(&out_dense2);
    }
    let dense_us = start.elapsed().as_micros() as u64;

    let mut out_t158 = vec![0.0_f32; batch * hidden];
    let mut out_t158_2 = vec![0.0_f32; batch * dim];
    for _ in 0..warmup {
        t158_w1.matmul_add_only(black_box(&x), batch, &mut out_t158).unwrap();
        t158_w2.matmul_add_only(&out_t158, batch, &mut out_t158_2).unwrap();
        black_box(&out_t158_2);
    }
    let start = Instant::now();
    for _ in 0..iterations {
        t158_w1.matmul_add_only(black_box(&x), batch, &mut out_t158).unwrap();
        t158_w2.matmul_add_only(&out_t158, batch, &mut out_t158_2).unwrap();
        black_box(&out_t158_2);
    }
    let t158_us = start.elapsed().as_micros() as u64;

    let mut out_tmac = vec![0.0_f32; batch * hidden];
    let mut out_tmac_2 = vec![0.0_f32; batch * dim];
    for _ in 0..warmup {
        t158_w1.matmul_tmac_simd(black_box(&x), batch, &mut out_tmac).unwrap();
        t158_w2.matmul_tmac_simd(&out_tmac, batch, &mut out_tmac_2).unwrap();
        black_box(&out_tmac_2);
    }
    let start = Instant::now();
    for _ in 0..iterations {
        t158_w1.matmul_tmac_simd(black_box(&x), batch, &mut out_tmac).unwrap();
        t158_w2.matmul_tmac_simd(&out_tmac, batch, &mut out_tmac_2).unwrap();
        black_box(&out_tmac_2);
    }
    let t158_tmac_us = start.elapsed().as_micros() as u64;

    let tmac_cosine_sim = cosine_similarity(&out_t158_2, &out_tmac_2);

    let mut out_sparse = vec![0.0_f32; batch * hidden];
    let mut out_sparse2 = vec![0.0_f32; batch * dim];
    for _ in 0..warmup {
        sparse_w1.matmul_zero_skip(black_box(&x), batch, &mut out_sparse).unwrap();
        sparse_w2.matmul_zero_skip(&out_sparse, batch, &mut out_sparse2).unwrap();
        black_box(&out_sparse2);
    }
    let start = Instant::now();
    for _ in 0..iterations {
        sparse_w1.matmul_zero_skip(black_box(&x), batch, &mut out_sparse).unwrap();
        sparse_w2.matmul_zero_skip(&out_sparse, batch, &mut out_sparse2).unwrap();
        black_box(&out_sparse2);
    }
    let sparse_us = start.elapsed().as_micros() as u64;

    let mut out_lr = vec![0.0_f32; batch * hidden];
    let mut out_lr2 = vec![0.0_f32; batch * dim];
    let mut lr_scratch = vec![0.0_f32; batch * rank];
    for _ in 0..warmup {
        lowrank_w1
            .matmul_factorized(black_box(&x), batch, &mut lr_scratch, &mut out_lr)
            .unwrap();
        lowrank_w2
            .matmul_factorized(&out_lr, batch, &mut lr_scratch, &mut out_lr2)
            .unwrap();
        black_box(&out_lr2);
    }
    let start = Instant::now();
    for _ in 0..iterations {
        lowrank_w1
            .matmul_factorized(black_box(&x), batch, &mut lr_scratch, &mut out_lr)
            .unwrap();
        lowrank_w2
            .matmul_factorized(&out_lr, batch, &mut lr_scratch, &mut out_lr2)
            .unwrap();
        black_box(&out_lr2);
    }
    let lowrank_us = start.elapsed().as_micros() as u64;

    // 3B. Full End-to-End FFN timings (RMSNorm -> W1 -> SiLU -> W2)
    let mut x_norm = vec![0.0_f32; batch * dim];
    let mut h_dense = vec![0.0_f32; batch * hidden];
    let mut out_dense_ffn = vec![0.0_f32; batch * dim];
    let run_dense_ffn = |x_in: &[f32],
                         x_norm_buf: &mut [f32],
                         h_buf: &mut [f32],
                         out_buf: &mut [f32]| {
        for b in 0..batch {
            rms_norm_row(
                &x_in[b * dim..(b + 1) * dim],
                &mut x_norm_buf[b * dim..(b + 1) * dim],
            );
        }
        dense_w1.matmul(x_norm_buf, batch, h_buf).unwrap();
        for v in h_buf.iter_mut() {
            *v = silu(*v);
        }
        dense_w2.matmul(h_buf, batch, out_buf).unwrap();
    };
    for _ in 0..warmup {
        run_dense_ffn(black_box(&x), &mut x_norm, &mut h_dense, &mut out_dense_ffn);
        black_box(&out_dense_ffn);
    }
    let start = Instant::now();
    for _ in 0..iterations {
        run_dense_ffn(black_box(&x), &mut x_norm, &mut h_dense, &mut out_dense_ffn);
        black_box(&out_dense_ffn);
    }
    let dense_ffn_us = start.elapsed().as_micros() as u64;

    let fused_kernel = FusedFfnKernel::new(dim, hidden, 64, t158_w1, t158_w2).unwrap();
    let mut out_fused = vec![0.0_f32; batch * dim];
    let mut scratch = vec![0.0_f32; batch * dim + 64];
    for _ in 0..warmup {
        fused_kernel
            .forward(black_box(&x), batch, &mut scratch, &mut out_fused)
            .unwrap();
        black_box(&out_fused);
    }
    let start = Instant::now();
    for _ in 0..iterations {
        fused_kernel
            .forward(black_box(&x), batch, &mut scratch, &mut out_fused)
            .unwrap();
        black_box(&out_fused);
    }
    let fused_ffn_us = start.elapsed().as_micros() as u64;

    let mut out_fused_tmac = vec![0.0_f32; batch * dim];
    for _ in 0..warmup {
        fused_kernel
            .forward_tmac_simd(black_box(&x), batch, &mut scratch, &mut out_fused_tmac)
            .unwrap();
        black_box(&out_fused_tmac);
    }
    let start = Instant::now();
    for _ in 0..iterations {
        fused_kernel
            .forward_tmac_simd(black_box(&x), batch, &mut scratch, &mut out_fused_tmac)
            .unwrap();
        black_box(&out_fused_tmac);
    }
    let fused_ffn_tmac_us = start.elapsed().as_micros() as u64;

    // Bare-metal C compilation & execution (matching `iterations` = 100)
    let ai_kernel = parse_ai_kernel(AHSARE_FFN_V2).unwrap();
    let temp_bin = std::env::temp_dir().join(format!("ahsare_bench_bin_{}", std::process::id()));
    let bare_report =
        compile_and_run_bare_metal_iters(&ai_kernel, batch, dim, hidden, iterations, &temp_bin)
            .unwrap();
    let bare_metal_c_us = bare_report.elapsed_us;
    let bare_metal_binary_bytes = bare_report.binary_size_bytes;
    let _ = std::fs::remove_file(&temp_bin);

    BenchmarkSuiteReport {
        batch,
        dim,
        hidden,
        rank,
        iterations,
        tokens,
        dense_bytes,
        t158_bytes,
        sparse_bytes,
        lowrank_bytes,
        ram_reduction_t158,
        sparse_sparsity_pct,
        ram_reduction_sparse,
        ram_reduction_lowrank,
        dense_us,
        t158_us,
        t158_tmac_us,
        sparse_us,
        lowrank_us,
        dense_ffn_us,
        fused_ffn_us,
        fused_ffn_tmac_us,
        bare_metal_c_us,
        bare_metal_binary_bytes,
        tmac_cosine_sim,
        simd_backend,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_benchmark_suite_assertions() {
        let report = run_full_benchmark();
        assert!(
            report.sparse_bytes < report.dense_bytes,
            "sparse_bytes ({}) must be < dense_bytes ({})",
            report.sparse_bytes,
            report.dense_bytes
        );
        assert!(
            report.ram_reduction_t158 >= 15.0,
            "RAM reduction t158 must be >= 15.0x, got {}x",
            report.ram_reduction_t158
        );
        assert!(
            report.ram_reduction_lowrank >= 4.0,
            "RAM reduction lowrank must be >= 4.0x, got {}x",
            report.ram_reduction_lowrank
        );
        assert!(
            report.tokens.savings_percent >= 75.0,
            "Token savings must be >= 75.0%, got {}%",
            report.tokens.savings_percent
        );
        assert!(
            report.tmac_cosine_sim >= 0.998,
            "T-MAC cosine similarity must be >= 0.998, got {}",
            report.tmac_cosine_sim
        );
        assert_eq!(report.iterations, 100);
        assert!(report.dense_ffn_us > 0, "dense_ffn_us must be > 0");
        assert!(report.bare_metal_binary_bytes > 0);
        assert!(!report.simd_backend.is_empty());
        let table = report.format_table();
        assert!(table.contains("AHSARE v2.2"));
        assert!(table.contains("SIMD Backend:"));
        assert!(table.contains("[3A]"));
        assert!(table.contains("[3B]"));
    }
}
