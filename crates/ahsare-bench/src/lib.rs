//! Ahsare v2.0 benchmark suite and performance reporting.

use std::time::Instant;
use ahsare_ai_dsl::{compile_and_run_bare_metal, compare_tokens, parse_ai_kernel, TokenSavingsReport, AHSARE_FFN_V2, PYTORCH_FFN_REF};
use ahsare_matrix::{BitMat158, DenseMatF32, FusedFfnKernel, LowRankMat, SparseZeroSkipMat};

/// Comprehensive benchmark report comparing dense baseline matrices, 1.58-bit ternary,
/// sparse zero-skip, low-rank factorized, fused FFN kernels, and bare-metal compiled C binaries.
#[derive(Clone, Debug)]
pub struct BenchmarkSuiteReport {
    pub batch: usize,
    pub dim: usize,
    pub hidden: usize,
    pub rank: usize,
    pub tokens: TokenSavingsReport,
    pub dense_bytes: usize,
    pub t158_bytes: usize,
    pub sparse_bytes: usize,
    pub lowrank_bytes: usize,
    pub ram_reduction_t158: f64,
    pub ram_reduction_lowrank: f64,
    pub dense_us: u64,
    pub t158_us: u64,
    pub sparse_us: u64,
    pub lowrank_us: u64,
    pub fused_ffn_us: u64,
    pub bare_metal_c_us: u64,
    pub bare_metal_binary_bytes: u64,
}

impl BenchmarkSuiteReport {
    /// Formats a clean aligned ASCII/Unicode summary table showing Token %, RAM bytes & reduction factor,
    /// and real CPU execution times in µs.
    pub fn format_table(&self) -> String {
        let mut s = String::new();
        s.push_str("========================================================================================\n");
        s.push_str("                   AHSARE v2.0 BARE-METAL & TOKEN-SAVINGS BENCHMARK SUITE                \n");
        s.push_str("========================================================================================\n");
        s.push_str(&format!("Configuration: batch = {}, dim = {}, hidden = {}, rank = {}\n", self.batch, self.dim, self.hidden, self.rank));
        s.push_str("----------------------------------------------------------------------------------------\n");
        s.push_str(" [1] SUBWORD TOKEN SAVINGS (vs PyTorch/Standard LLM Tokenizer)\n");
        s.push_str(&format!("     PyTorch Tokens:    {:>8}\n", self.tokens.pytorch_tokens));
        s.push_str(&format!("     Ahsare Tokens:     {:>8}\n", self.tokens.ahsare_tokens));
        s.push_str(&format!("     Token Savings:     {:>7.2}%\n", self.tokens.savings_percent));
        s.push_str("----------------------------------------------------------------------------------------\n");
        s.push_str(" [2] MEMORY FOOTPRINT & RAM REDUCTION FACTORS\n");
        s.push_str(&format!("     Dense Baseline:    {:>8} bytes\n", self.dense_bytes));
        s.push_str(&format!("     BitMat 1.58-bit:   {:>8} bytes (RAM Reduction: {:.2}x)\n", self.t158_bytes, self.ram_reduction_t158));
        s.push_str(&format!("     Sparse Zero-Skip:  {:>8} bytes\n", self.sparse_bytes));
        s.push_str(&format!("     Low-Rank Factor:   {:>8} bytes (RAM Reduction: {:.2}x)\n", self.lowrank_bytes, self.ram_reduction_lowrank));
        s.push_str("----------------------------------------------------------------------------------------\n");
        s.push_str(" [3] REAL CPU EXECUTION TIMES (Warm/Hot Loops, 100 iterations)\n");
        s.push_str(&format!("     Dense Matmul:      {:>8} µs\n", self.dense_us));
        s.push_str(&format!("     BitMat 1.58 Matmul:{:>8} µs\n", self.t158_us));
        s.push_str(&format!("     Sparse Zero-Skip:  {:>8} µs\n", self.sparse_us));
        s.push_str(&format!("     Low-Rank Matmul:   {:>8} µs\n", self.lowrank_us));
        s.push_str(&format!("     Fused FFN Kernel:  {:>8} µs\n", self.fused_ffn_us));
        s.push_str(&format!("     Bare-Metal C Bin:  {:>8} µs (Binary Size: {} bytes)\n", self.bare_metal_c_us, self.bare_metal_binary_bytes));
        s.push_str("========================================================================================\n");
        s
    }
}

/// Runs the full benchmark suite across all five matrix representations, fused kernels,
/// subword token savings, and bare-metal C compilation & execution.
pub fn run_full_benchmark() -> BenchmarkSuiteReport {
    let batch = 8;
    let dim = 256;
    let hidden = 512;
    let rank = 32;

    // 1. Token Savings
    let tokens = compare_tokens(PYTORCH_FFN_REF, AHSARE_FFN_V2);

    // 2. Memory Footprint & matrices
    let dense_w1_data = vec![0.1_f32; dim * hidden];
    let dense_w2_data = vec![0.1_f32; hidden * dim];
    let dense_w1 = DenseMatF32::new(dim, hidden, dense_w1_data).unwrap();
    let dense_w2 = DenseMatF32::new(hidden, dim, dense_w2_data).unwrap();

    let t158_w1 = BitMat158::from_f32_absmean(&vec![0.5_f32; dim * hidden], dim, hidden).unwrap();
    let t158_w2 = BitMat158::from_f32_absmean(&vec![0.5_f32; hidden * dim], hidden, dim).unwrap();

    let sparse_w1 = SparseZeroSkipMat::from_threshold(&vec![0.5_f32; dim * hidden], dim, hidden, 0.05).unwrap();
    let sparse_w2 = SparseZeroSkipMat::from_threshold(&vec![0.5_f32; hidden * dim], hidden, dim, 0.05).unwrap();

    let lowrank_w1 = LowRankMat::deterministic_init(dim, hidden, rank, 42).unwrap();
    let lowrank_w2 = LowRankMat::deterministic_init(hidden, dim, rank, 43).unwrap();

    let dense_bytes = dense_w1.memory_bytes() + dense_w2.memory_bytes();
    let t158_bytes = t158_w1.memory_bytes() + t158_w2.memory_bytes();
    let sparse_bytes = sparse_w1.memory_bytes() + sparse_w2.memory_bytes();
    let lowrank_bytes = lowrank_w1.memory_bytes() + lowrank_w2.memory_bytes();

    let ram_reduction_t158 = dense_bytes as f64 / t158_bytes as f64;
    let ram_reduction_lowrank = dense_bytes as f64 / lowrank_bytes as f64;

    // 3. Execution Timings (100 iterations)
    let x_dense = vec![0.5_f32; batch * dim];
    let mut out_dense = vec![0.0_f32; batch * hidden];
    let mut out_dense2 = vec![0.0_f32; batch * dim];

    let start = Instant::now();
    for _ in 0..100 {
        dense_w1.matmul(&x_dense, batch, &mut out_dense).unwrap();
        dense_w2.matmul(&out_dense, batch, &mut out_dense2).unwrap();
    }
    let dense_us = start.elapsed().as_micros() as u64;

    let x_t158 = vec![0.5_f32; batch * dim];
    let mut out_t158 = vec![0.0_f32; batch * hidden];
    let mut out_t158_2 = vec![0.0_f32; batch * dim];

    let start = Instant::now();
    for _ in 0..100 {
        t158_w1.matmul_add_only(&x_t158, batch, &mut out_t158).unwrap();
        t158_w2.matmul_add_only(&out_t158, batch, &mut out_t158_2).unwrap();
    }
    let t158_us = start.elapsed().as_micros() as u64;

    let x_sparse = vec![0.5_f32; batch * dim];
    let mut out_sparse = vec![0.0_f32; batch * hidden];
    let mut out_sparse2 = vec![0.0_f32; batch * dim];

    let start = Instant::now();
    for _ in 0..100 {
        sparse_w1.matmul_zero_skip(&x_sparse, batch, &mut out_sparse).unwrap();
        sparse_w2.matmul_zero_skip(&out_sparse, batch, &mut out_sparse2).unwrap();
    }
    let sparse_us = start.elapsed().as_micros() as u64;

    let x_lr = vec![0.5_f32; batch * dim];
    let mut out_lr = vec![0.0_f32; batch * hidden];
    let mut out_lr2 = vec![0.0_f32; batch * dim];
    let mut lr_scratch = vec![0.0_f32; batch * rank];

    let start = Instant::now();
    for _ in 0..100 {
        lowrank_w1.matmul_factorized(&x_lr, batch, &mut lr_scratch, &mut out_lr).unwrap();
        lowrank_w2.matmul_factorized(&out_lr, batch, &mut lr_scratch, &mut out_lr2).unwrap();
    }
    let lowrank_us = start.elapsed().as_micros() as u64;

    // Fused FFN Kernel
    let fused_kernel = FusedFfnKernel::new(dim, hidden, 64, t158_w1.clone(), t158_w2.clone()).unwrap();
    let x_fused = vec![0.5_f32; batch * dim];
    let mut out_fused = vec![0.0_f32; batch * dim];
    let mut scratch = vec![0.0_f32; batch * dim + 64];

    let start = Instant::now();
    for _ in 0..100 {
        fused_kernel.forward(&x_fused, batch, &mut scratch, &mut out_fused).unwrap();
    }
    let fused_ffn_us = start.elapsed().as_micros() as u64;

    // Bare-metal C compilation & execution
    let ai_kernel = parse_ai_kernel(AHSARE_FFN_V2).unwrap();
    let temp_bin = std::env::temp_dir().join(format!("ahsare_bench_bin_{}", std::process::id()));
    let bare_report = compile_and_run_bare_metal(&ai_kernel, batch, dim, hidden, &temp_bin).unwrap();
    let bare_metal_c_us = bare_report.elapsed_us;
    let bare_metal_binary_bytes = bare_report.binary_size_bytes;
    let _ = std::fs::remove_file(&temp_bin);

    BenchmarkSuiteReport {
        batch,
        dim,
        hidden,
        rank,
        tokens,
        dense_bytes,
        t158_bytes,
        sparse_bytes,
        lowrank_bytes,
        ram_reduction_t158,
        ram_reduction_lowrank,
        dense_us,
        t158_us,
        sparse_us,
        lowrank_us,
        fused_ffn_us,
        bare_metal_c_us,
        bare_metal_binary_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_benchmark_suite_assertions() {
        let report = run_full_benchmark();
        assert!(report.tokens.savings_percent >= 75.0, "Token savings must be >= 75.0%, got {}%", report.tokens.savings_percent);
        assert!(report.ram_reduction_t158 >= 15.0, "RAM reduction t158 must be >= 15.0x, got {}x", report.ram_reduction_t158);
        assert!(report.ram_reduction_lowrank >= 4.0, "RAM reduction lowrank must be >= 4.0x, got {}x", report.ram_reduction_lowrank);
        let table = report.format_table();
        assert!(!table.is_empty());
        assert!(report.bare_metal_binary_bytes > 0);
    }
}
