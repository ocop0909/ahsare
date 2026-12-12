//! CPU matrix and bare-metal FFN benchmark suite for the Ahsare CLI.
//!
//! Every Rust row runs the same workload on the same inputs and on weights derived from the
//! same dense matrices, and its accuracy columns are measured against the dense FP32 output.
//! The bare-metal C99 row is a separate process with the harness's own synthetic weights, so
//! it reports timing only; its correctness is measured against the IR reference evaluator.

use std::fmt::Write as _;
use std::hint::black_box;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Provenance label of the low-rank factors in this suite's report.
const LOWRANK_SOURCE: &str = "truncated randomized SVD of the dense weights";

use ahsare_ai_dsl::{
    compare_tokens, compile_and_capture_bare_metal_outputs, compile_and_run_bare_metal_iters,
    compute_error_metrics, deterministic_test_inputs, eval_ir_reference, lower_to_ir,
    parse_ai_kernel, verify_shapes, NumericalErrorMetrics, AHSARE_FFN_V2, PYTORCH_FFN_REF,
};
use ahsare_matrix::{
    active_simd_backend, rms_norm_row, silu, BitMat158, DenseMatF32, FusedFfnKernel, LowRankMat,
    SparseZeroSkipMat,
};

use crate::commands::{CliError, Result};

const BENCH_WARMUP: usize = 2;
const BENCH_TILE_SIZE: usize = 64;

/// Largest accepted `dim * hidden` (elements of one weight matrix) for an interactive run.
const MAX_WEIGHT_ELEMENTS: usize = 1 << 26;

/// Ceiling for the total bytes of all simultaneously live buffers of one benchmark run.
pub(crate) const MAX_WORKING_BYTES: usize = 4 << 30;

/// Which engines a workload plan accounts for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FfnPlanKind {
    /// The full CPU suite (`rank` is the low-rank factorization rank).
    Suite { rank: usize },
    /// The GPU benchmark: dense + ternary host weights, host input and GPU-side buffers.
    Gpu,
}

/// Total bytes of every buffer that is alive at the same time for a `batch x dim -> hidden -> dim`
/// FFN workload, computed with checked arithmetic. Returns an error naming the quantity that
/// overflowed or exceeded `budget`, before anything is allocated.
pub(crate) fn plan_ffn_memory(
    batch: usize,
    dim: usize,
    hidden: usize,
    kind: FfnPlanKind,
    budget: usize,
) -> Result<usize> {
    const F32: usize = std::mem::size_of::<f32>();
    let overflow = || CliError::InvalidArgs("bench: workload size overflows usize".into());
    let mul = |a: usize, b: usize| a.checked_mul(b).ok_or_else(overflow);
    let add = |a: usize, b: usize| a.checked_add(b).ok_or_else(overflow);

    let weight_elems = mul(dim, hidden)?;
    let act_in = mul(mul(batch, dim)?, F32)?; // one batch x dim f32 buffer
    let act_hidden = mul(mul(batch, hidden)?, F32)?; // one batch x hidden f32 buffer
                                                     // Dense W1 + W2 (f32), ternary W1 + W2 (<= 1 byte/element upper bound).
    let mut total = add(mul(mul(weight_elems, 2)?, F32)?, mul(weight_elems, 2)?)?;
    match kind {
        FfnPlanKind::Suite { rank } => {
            // Sparse 2:4 W1 + W2 (values + indices <= 8 B/element), fused kernel's ternary clone,
            // low-rank factors of both matrices.
            total = add(total, mul(weight_elems, 16)?)?;
            total = add(total, mul(weight_elems, 2)?)?;
            total = add(total, mul(mul(rank, add(dim, hidden)?)?, 2 * F32)?)?;
            // x, x_norm, hidden buffer, six output buffers, low-rank scratch, fused scratch.
            total = add(total, mul(act_in, 8)?)?;
            total = add(total, act_hidden)?;
            total = add(total, mul(mul(batch, rank)?, F32)?)?;
            total = add(total, mul(add(mul(batch, dim)?, 256)?, F32)?)?;
        }
        FfnPlanKind::Gpu => {
            // Host input, GPU input/output/readback buffers, hidden activations on the device.
            total = add(total, mul(act_in, 4)?)?;
            total = add(total, mul(act_hidden, 2)?)?;
            // Device copies of the packed ternary weights.
            total = add(total, mul(weight_elems, 2)?)?;
        }
    }
    if total > budget {
        return Err(CliError::InvalidArgs(format!(
            "bench: batch={batch}, dim={dim}, hidden={hidden} needs about {total} bytes of working memory, over the {budget} byte budget"
        )));
    }
    Ok(total)
}

/// Workload shape and repetition count for [`run_benchmark`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BenchConfig {
    /// Batch size (`B`).
    pub batch: usize,
    /// Embedding dimension (`D`).
    pub dim: usize,
    /// Hidden FFN dimension (`H`).
    pub hidden: usize,
    /// Rank of the truncated low-rank factorization.
    pub rank: usize,
    /// Timed iterations per engine.
    pub iters: usize,
}

impl Default for BenchConfig {
    fn default() -> Self {
        Self {
            batch: 8,
            dim: 256,
            hidden: 512,
            rank: 32,
            iters: 100,
        }
    }
}

impl BenchConfig {
    /// Rejects shapes the suite cannot run (zero sizes, rank above `min(dim, hidden)`,
    /// or sizes large enough to exhaust memory on an ordinary workstation).
    pub fn validate(&self) -> Result<()> {
        let fail = |msg: String| Err(CliError::InvalidArgs(msg));
        if self.batch == 0 || self.dim == 0 || self.hidden == 0 || self.iters == 0 {
            return fail("bench: --batch, --dim, --hidden and --iters must all be >= 1".into());
        }
        if self.rank == 0 || self.rank > self.dim.min(self.hidden) {
            return fail(format!(
                "bench: --rank must be between 1 and min(dim, hidden) = {}",
                self.dim.min(self.hidden)
            ));
        }
        if self.batch > 4096 || self.iters > 1_000_000 {
            return fail("bench: --batch is limited to 4096 and --iters to 1000000".into());
        }
        match self.dim.checked_mul(self.hidden) {
            Some(n) if n <= MAX_WEIGHT_ELEMENTS => {}
            _ => {
                return fail(format!(
                    "bench: dim * hidden must not exceed {MAX_WEIGHT_ELEMENTS} weight elements"
                ))
            }
        }
        plan_ffn_memory(
            self.batch,
            self.dim,
            self.hidden,
            FfnPlanKind::Suite { rank: self.rank },
            MAX_WORKING_BYTES,
        )
        .map(|_| ())
    }
}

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
    /// Median per-iteration latency in microseconds (`None` when only a total was measured).
    pub p50_us: Option<f64>,
    /// Fastest iteration in microseconds (`None` when only a total was measured).
    pub min_us: Option<f64>,
    /// Speedup factor relative to `DenseMatF32` (ratio of average latencies).
    pub speedup: f64,
    /// Error metrics against the `DenseMatF32` FP32 output of the same inputs and weights.
    /// `None` when the engine did not run those weights, so no such comparison exists.
    pub vs_fp32: Option<NumericalErrorMetrics>,
}

/// Complete report produced by [`run_benchmark`].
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
    /// Untimed warmup iterations run before each engine is measured.
    pub warmup_iters: usize,
    /// Active CPU SIMD backend detected at runtime.
    pub simd_backend: String,
    /// Host description: operating system, architecture, CPU model and logical core count.
    pub host: String,
    /// `true` when the suite itself was compiled without optimizations.
    pub debug_build: bool,
    /// Benchmark rows ordered from baseline to bare-metal.
    pub rows: Vec<BenchmarkRow>,
    /// T-MAC SIMD error metrics against the exact add-only ternary reference (`0.9998+` CosSim).
    pub tmac_vs_ternary: NumericalErrorMetrics,
    /// Fused L1-tiled kernel error metrics against the exact add-only ternary reference.
    pub fused_vs_ternary: NumericalErrorMetrics,
    /// Where the low-rank factors come from (never confusable with the MCP tool's synthetic factors).
    pub lowrank_source: String,
    /// Wall-clock cost, in milliseconds, of building both truncated factorizations
    /// (excluded from the timed iterations).
    pub lowrank_prep_ms: f64,
    /// Relative Frobenius error of the rank-`rank` truncation of `W1` (`||W - UV|| / ||W||`).
    pub lowrank_rel_error_w1: f64,
    /// Relative Frobenius error of the rank-`rank` truncation of `W2`.
    pub lowrank_rel_error_w2: f64,
    /// Bare-metal C99 output against the IR reference evaluator on the harness's own inputs
    /// (`None` when the C toolchain was unavailable).
    pub c99_vs_reference: Option<NumericalErrorMetrics>,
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
        const RULE: &str = "==================================================================================================================================================";
        const THIN: &str = "--------------------------------------------------------------------------------------------------------------------------------------------------";
        let mut out = String::new();
        let version = env!("CARGO_PKG_VERSION");
        let _ = writeln!(out, "{RULE}");
        let _ = writeln!(
            out,
            "                                               AHSARE {version} BENCHMARK SUITE"
        );
        let _ = writeln!(out, "{RULE}");
        let _ = writeln!(
            out,
            "  Workload: RMSNorm(x) -> W1[{dim},{hidden}] -> SiLU -> W2[{hidden},{dim}]  |  batch={batch}, rank={rank}, iters={iters} (+{warmup} warmup)",
            dim = self.dim,
            hidden = self.hidden,
            batch = self.batch,
            rank = self.rank,
            iters = self.iters,
            warmup = self.warmup_iters,
        );
        let _ = writeln!(out, "  Host: {}", self.host);
        let _ = writeln!(out, "  Active SIMD Backend: {}", self.simd_backend);
        if self.debug_build {
            let _ = writeln!(
                out,
                "  WARNING: unoptimized (debug) build; timings are not representative, use `cargo run --release`."
            );
        }
        let _ = writeln!(
            out,
            "  Scope: one synthetic, single-threaded workload on this machine. Timings and ratios do not transfer"
        );
        let _ = writeln!(
            out,
            "         to other shapes, models or hosts; error columns compare against FP32 on random weights."
        );
        let _ = writeln!(
            out,
            "  AI-DSL Tokens (Triton/packing ref):  {} vs {} Triton/packing ref ({:+.2}% saved; heuristic estimate)",
            self.ahsare_tokens, self.pytorch_tokens, self.token_savings_percent
        );
        let _ = writeln!(
            out,
            "  AI-DSL Tokens (PyTorch high-level):  {} vs {} PyTorch high-level ref ({:+.2}% saved; negative is an overhead)",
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
        let _ = writeln!(
            out,
            "  LowRank factors:                     source={} | rank={} of {} | prep={:.2} ms (not in timed iterations)",
            self.lowrank_source,
            self.rank,
            self.dim.min(self.hidden),
            self.lowrank_prep_ms,
        );
        let _ = writeln!(
            out,
            "  LowRank truncation (same weights):   rel. Frobenius error W1={:.4} | W2={:.4} (rank {} of {})",
            self.lowrank_rel_error_w1,
            self.lowrank_rel_error_w2,
            self.rank,
            self.dim.min(self.hidden),
        );
        if let Some(bin_bytes) = self.bare_metal_binary_bytes {
            let _ = writeln!(
                out,
                "  Bare-Metal C99 Binary:               {} bytes (-O3)",
                bin_bytes
            );
        }
        if let Some(c99) = &self.c99_vs_reference {
            let _ = writeln!(
                out,
                "  Bare-Metal C99 vs IR Reference:      CosSim={:.6} | MAE={:.6} | RMSE={:.6} | MaxAbsErr={:.6} (harness weights)",
                c99.cosine_sim, c99.mae, c99.rmse, c99.max_abs_err,
            );
        }
        if let Some(note) = &self.bare_metal_note {
            let _ = writeln!(out, "  Bare-Metal C99 Note:                 {note}");
        }
        let _ = writeln!(out, "{THIN}");
        let _ = writeln!(
            out,
            "  {:<30} {:>11} {:>8} {:>10} {:>10} {:>10} {:>10} {:>8} {:>12} {:>10} {:>10} {:>10}",
            "Engine",
            "Weights",
            "RAM Red.",
            "Total (µs)",
            "Avg (µs)",
            "p50 (µs)",
            "Min (µs)",
            "Speedup",
            "vs FP32 Cos",
            "MAE",
            "RMSE",
            "MaxAbsErr"
        );
        let _ = writeln!(out, "{THIN}");
        let opt_us = |v: Option<f64>| v.map_or_else(|| "n/a".to_string(), |v| format!("{v:.2}"));
        for row in &self.rows {
            let (cos, mae, rmse, max_abs) = match &row.vs_fp32 {
                Some(m) => (
                    format!("{:.6}", m.cosine_sim),
                    format!("{:.5}", m.mae),
                    format!("{:.5}", m.rmse),
                    format!("{:.5}", m.max_abs_err),
                ),
                None => (
                    "n/a".to_string(),
                    "n/a".to_string(),
                    "n/a".to_string(),
                    "n/a".to_string(),
                ),
            };
            let _ = writeln!(
                out,
                "  {:<30} {:>9} B {:>7.2}x {:>10} {:>10.2} {:>10} {:>10} {:>7.2}x {:>12} {:>10} {:>10} {:>10}",
                row.name,
                row.memory_bytes,
                row.ram_reduction,
                row.total_us,
                row.avg_us,
                opt_us(row.p50_us),
                opt_us(row.min_us),
                row.speedup,
                cos,
                mae,
                rmse,
                max_abs
            );
        }
        let _ = writeln!(out, "{RULE}");
        out
    }
}

/// Executes the Ahsare FFN benchmark suite across all matrix engines (`DenseMatF32`,
/// `BitMat158 T-MAC SIMD`, `BitMat158 add-only f32`, `SparseZeroSkipMat`, `LowRankMat`,
/// `FusedFfnKernel`, and `Bare-Metal C99`) for the given workload.
///
/// The sparse, ternary and low-rank engines are all derived from the same two dense weight
/// matrices, so their accuracy columns are comparable with each other.
pub fn run_benchmark(config: &BenchConfig) -> Result<BenchmarkSuiteReport> {
    config.validate()?;
    let BenchConfig {
        batch,
        dim,
        hidden,
        rank,
        iters,
    } = *config;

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

    // Best rank-`rank` approximations of the same dense weights (not unrelated matrices).
    let lowrank_prep_start = Instant::now();
    let w1_lr = LowRankMat::from_dense_truncated(&w1_dense.data, dim, hidden, rank, 42)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let w2_lr = LowRankMat::from_dense_truncated(&w2_dense.data, hidden, dim, rank, 43)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let lowrank_prep_ms = lowrank_prep_start.elapsed().as_secs_f64() * 1e3;
    let lowrank_rel_error_w1 = w1_lr
        .reconstruction_rel_error(&w1_dense.data)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let lowrank_rel_error_w2 = w2_lr
        .reconstruction_rel_error(&w2_dense.data)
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
    let lowrank_name = format!("LowRank (SVD of dense, r={rank})");

    // 1. DenseMatF32 baseline
    let dense_time = time_ffn(iters, || {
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
    let tmac_time = time_ffn(iters, || {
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
    let add_only_time = time_ffn(iters, || {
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
    let tmac_vs_ternary = verified_metrics("T-MAC vs Ternary Ref", &out_tmac, &out_ternary)?;

    // 4. SparseZeroSkipMat (2:4 structured)
    let sparse_time = time_ffn(iters, || {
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
    let lr_time = time_ffn(iters, || {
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
    let lr_vs_fp32 = verified_metrics(&lowrank_name, &out_lr, &out_dense)?;

    // 6. FusedFfnKernel (L1-tiled zero-DRAM T-MAC SIMD)
    let fused_time = time_ffn(iters, || {
        fused_kernel
            .forward_tmac_simd(black_box(&x), batch, &mut fused_scratch, &mut out_fused)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
        black_box(&out_fused);
        Ok(())
    })?;
    let fused_vs_fp32 = verified_metrics("FusedFfnKernel (L1-tiled)", &out_fused, &out_dense)?;
    let fused_vs_ternary = verified_metrics("Fused L1 vs Ternary Ref", &out_fused, &out_ternary)?;

    let baseline = dense_time.total_us;
    let mut rows = vec![
        make_row(
            "DenseMatF32 (baseline)",
            dense_mem,
            dense_mem,
            &dense_time,
            baseline,
            iters,
            Some(dense_metrics),
        ),
        make_row(
            "BitMat158 T-MAC SIMD",
            t158_mem,
            dense_mem,
            &tmac_time,
            baseline,
            iters,
            Some(tmac_vs_fp32),
        ),
        make_row(
            "BitMat158 add-only f32",
            t158_mem,
            dense_mem,
            &add_only_time,
            baseline,
            iters,
            Some(add_only_vs_fp32),
        ),
        make_row(
            "SparseZeroSkipMat (2:4)",
            sparse_mem,
            dense_mem,
            &sparse_time,
            baseline,
            iters,
            Some(sparse_vs_fp32),
        ),
        make_row(
            &lowrank_name,
            lr_mem,
            dense_mem,
            &lr_time,
            baseline,
            iters,
            Some(lr_vs_fp32),
        ),
        make_row(
            "FusedFfnKernel (L1-tiled)",
            t158_mem,
            dense_mem,
            &fused_time,
            baseline,
            iters,
            Some(fused_vs_fp32),
        ),
    ];

    // 7. Bare-Metal C99 (-O3): a separate process running the harness's own synthetic ternary
    // weights. Only its timing belongs in the table; its accuracy is checked against the IR
    // reference evaluator on those same harness inputs, never copied from another engine.
    let mut bare_metal_binary_bytes = None;
    let mut bare_metal_note = None;
    let mut c99_vs_reference = None;
    match run_bare_metal_c99(batch, dim, hidden, iters) {
        Ok(c99) => {
            bare_metal_binary_bytes = Some(c99.binary_size_bytes);
            rows.push(make_row(
                "Bare-Metal C99 (-O3, own wts)",
                t158_mem,
                dense_mem,
                &Timing {
                    total_us: c99.elapsed_us,
                    p50_us: None,
                    min_us: None,
                },
                baseline,
                iters,
                None,
            ));
            c99_vs_reference = Some(c99.vs_reference);
        }
        Err(err) => {
            bare_metal_note = Some(format!("skipped ({err})"));
        }
    }

    let tokens = compare_tokens(PYTORCH_FFN_REF, AHSARE_FFN_V2);

    Ok(BenchmarkSuiteReport {
        batch,
        dim,
        hidden,
        rank,
        iters,
        warmup_iters: BENCH_WARMUP,
        simd_backend: active_simd_backend().to_string(),
        host: crate::commands::host_description(),
        debug_build: cfg!(debug_assertions),
        rows,
        tmac_vs_ternary,
        fused_vs_ternary,
        lowrank_source: LOWRANK_SOURCE.to_string(),
        lowrank_prep_ms,
        lowrank_rel_error_w1,
        lowrank_rel_error_w2,
        c99_vs_reference,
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

/// Timing of one engine: the summed duration plus per-iteration order statistics.
struct Timing {
    total_us: u64,
    p50_us: Option<f64>,
    min_us: Option<f64>,
}

fn time_ffn(iters: usize, mut f: impl FnMut() -> Result<()>) -> Result<Timing> {
    for _ in 0..BENCH_WARMUP {
        f()?;
    }
    let mut samples_ns = Vec::with_capacity(iters);
    let start = Instant::now();
    for _ in 0..iters {
        let iter_start = Instant::now();
        f()?;
        samples_ns.push(iter_start.elapsed().as_nanos() as u64);
    }
    let total_us = start.elapsed().as_micros() as u64;
    samples_ns.sort_unstable();
    let to_us = |ns: u64| ns as f64 / 1000.0;
    let median = match samples_ns.len() {
        0 => None,
        n if n % 2 == 1 => Some(to_us(samples_ns[n / 2])),
        n => Some((to_us(samples_ns[n / 2 - 1]) + to_us(samples_ns[n / 2])) / 2.0),
    };
    Ok(Timing {
        total_us,
        p50_us: median,
        min_us: samples_ns.first().copied().map(to_us),
    })
}

/// Outcome of compiling and running the generated C99 kernel for the benchmark shape.
struct BareMetalC99Run {
    binary_size_bytes: u64,
    elapsed_us: u64,
    vs_reference: NumericalErrorMetrics,
}

/// Compiles the `AHSARE_FFN_V2` kernel to C99, measures `iters` iterations, and verifies the
/// binary's actual output against [`eval_ir_reference`] on the harness's deterministic inputs.
fn run_bare_metal_c99(
    batch: usize,
    dim: usize,
    hidden: usize,
    iters: usize,
) -> std::result::Result<BareMetalC99Run, String> {
    let kernel = parse_ai_kernel(AHSARE_FFN_V2).map_err(|e| e.to_string())?;
    verify_shapes(&kernel).map_err(|e| e.to_string())?;
    let ir = lower_to_ir(&kernel).map_err(|e| e.to_string())?;

    // Unique per call: concurrent benchmark runs in one process must never share a binary.
    static RUN_COUNTER: AtomicU64 = AtomicU64::new(0);
    let out_bin = std::env::temp_dir().join(format!(
        "ahsare_cli_bench_c99_{}_{}",
        std::process::id(),
        RUN_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let timed = compile_and_run_bare_metal_iters(&kernel, batch, dim, hidden, iters, &out_bin)
        .map_err(|e| e.to_string());
    let captured = compile_and_capture_bare_metal_outputs(&kernel, batch, dim, hidden, &out_bin)
        .map_err(|e| e.to_string());
    for rep in timed.iter().chain(captured.iter().map(|(rep, _)| rep)) {
        let _ = std::fs::remove_file(&rep.output_path);
    }
    let timed = timed?;
    let (_, c_out) = captured?;

    let (x, w1, w2) = deterministic_test_inputs(batch, dim, hidden);
    let reference = eval_ir_reference(&ir, &x, batch, dim, hidden, &w1, Some(&w2))
        .map_err(|e| e.to_string())?;
    if c_out.len() != reference.len() {
        return Err(format!(
            "C99 binary produced {} outputs but the IR reference produced {}",
            c_out.len(),
            reference.len()
        ));
    }
    let vs_reference = compute_error_metrics(&c_out, &reference);
    if vs_reference.nan_count > 0 || vs_reference.inf_count > 0 {
        return Err(format!(
            "C99 binary produced non-finite outputs (nan={}, inf={})",
            vs_reference.nan_count, vs_reference.inf_count
        ));
    }
    Ok(BareMetalC99Run {
        binary_size_bytes: timed.binary_size_bytes,
        elapsed_us: timed.elapsed_us,
        vs_reference,
    })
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
    timing: &Timing,
    baseline_us: u64,
    iters: usize,
    vs_fp32: Option<NumericalErrorMetrics>,
) -> BenchmarkRow {
    let ram_reduction = if memory_bytes == 0 {
        0.0
    } else {
        baseline_bytes as f64 / memory_bytes as f64
    };
    let avg_us = timing.total_us as f64 / iters.max(1) as f64;
    let speedup = if timing.total_us == 0 {
        0.0
    } else {
        baseline_us as f64 / timing.total_us as f64
    };
    BenchmarkRow {
        name: name.to_string(),
        memory_bytes,
        ram_reduction,
        total_us: timing.total_us,
        avg_us,
        p50_us: timing.p50_us,
        min_us: timing.min_us,
        speedup,
        vs_fp32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn benchmark_suite_runs_and_formats_clean_table() {
        let report = run_benchmark(&BenchConfig::default())
            .expect("benchmark suite should succeed without errors");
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
        assert!(table.contains("LowRank (SVD of dense, r=32)"));
        assert!(table.contains("FusedFfnKernel (L1-tiled)"));
        assert!(table.contains("Host: "));
        assert!(table.contains("Scope: one synthetic, single-threaded workload"));
        assert!(table.contains("LowRank truncation (same weights)"));
        assert!(table.contains("source=truncated randomized SVD of the dense weights"));
        assert!(table.contains("prep="));
        assert!(!table.contains("synthetic factors"));
        assert_eq!(
            table.contains("WARNING: unoptimized (debug) build"),
            cfg!(debug_assertions)
        );
    }

    #[test]
    fn every_row_reports_only_what_it_measured() {
        let config = BenchConfig {
            batch: 3,
            dim: 24,
            hidden: 40,
            rank: 5,
            iters: 4,
        };
        let report = run_benchmark(&config).unwrap();
        assert_eq!(
            (
                report.batch,
                report.dim,
                report.hidden,
                report.rank,
                report.iters
            ),
            (3, 24, 40, 5, 4)
        );

        // The baseline compared with itself is exact; every Rust row has its own measurement.
        let baseline = &report.rows[0];
        let base_metrics = baseline.vs_fp32.as_ref().unwrap();
        assert_eq!(base_metrics.max_abs_err, 0.0);
        assert!((baseline.speedup - 1.0).abs() < 1e-12);
        for row in report.rows.iter().take(6) {
            let metrics = row
                .vs_fp32
                .as_ref()
                .unwrap_or_else(|| panic!("{} has no metrics", row.name));
            assert_eq!(metrics.nan_count, 0);
            assert!(row.p50_us.is_some() && row.min_us.is_some(), "{}", row.name);
            assert!(row.min_us.unwrap() <= row.p50_us.unwrap(), "{}", row.name);
        }

        // The low-rank row follows the requested rank and is built from the dense weights:
        // a rank-5 truncation of a 24x40 random matrix loses energy but not all of it.
        let lowrank = report
            .rows
            .iter()
            .find(|r| r.name == "LowRank (SVD of dense, r=5)")
            .unwrap();
        assert_eq!(report.lowrank_source, LOWRANK_SOURCE);
        assert!(report.lowrank_prep_ms.is_finite() && report.lowrank_prep_ms >= 0.0);
        assert!(report.lowrank_rel_error_w1 > 0.05 && report.lowrank_rel_error_w1 < 1.0);
        assert!(report.lowrank_rel_error_w2 > 0.05 && report.lowrank_rel_error_w2 < 1.0);
        let lr_metrics = lowrank.vs_fp32.as_ref().unwrap();
        assert!(
            lr_metrics.cosine_sim > 0.0,
            "a truncation of the same weights must correlate with FP32, got {}",
            lr_metrics.cosine_sim
        );

        // The C99 row never borrows another engine's accuracy. When the toolchain exists its
        // real output is verified against the IR reference instead.
        match report
            .rows
            .iter()
            .find(|r| r.name.starts_with("Bare-Metal C99"))
        {
            Some(c99) => {
                assert!(c99.vs_fp32.is_none());
                assert!(c99.p50_us.is_none() && c99.min_us.is_none());
                // The generated kernel quantizes activations to 7 bits (T-MAC), so it tracks the
                // exact reference closely but not bit for bit.
                let check = report.c99_vs_reference.as_ref().unwrap();
                assert!(
                    check.cosine_sim >= 0.995,
                    "C99 vs reference CosSim {}",
                    check.cosine_sim
                );
                assert!(
                    check.rel_l2_err < 0.08,
                    "C99 vs reference RelL2 {}",
                    check.rel_l2_err
                );
                let table = report.format_table();
                assert!(table.contains("Bare-Metal C99 vs IR Reference"));
                let line = table
                    .lines()
                    .find(|l| l.contains("Bare-Metal C99 (-O3"))
                    .unwrap();
                assert!(line.contains("n/a"), "{line}");
            }
            None => {
                // Only acceptable when there is no C toolchain to run the kernel with.
                let clang_available = std::process::Command::new("clang")
                    .arg("--version")
                    .output()
                    .is_ok_and(|out| out.status.success());
                assert!(
                    !clang_available,
                    "clang is installed but the C99 row is missing: {:?}",
                    report.bare_metal_note
                );
                assert!(report.bare_metal_note.is_some());
                assert!(report.c99_vs_reference.is_none());
            }
        }
    }

    #[test]
    fn invalid_configurations_are_rejected() {
        let base = BenchConfig::default();
        for bad in [
            BenchConfig { batch: 0, ..base },
            BenchConfig { dim: 0, ..base },
            BenchConfig { hidden: 0, ..base },
            BenchConfig { iters: 0, ..base },
            BenchConfig { rank: 0, ..base },
            BenchConfig { rank: 257, ..base },
            BenchConfig {
                batch: 5000,
                ..base
            },
            BenchConfig {
                dim: 1 << 14,
                hidden: 1 << 14,
                ..base
            },
            BenchConfig {
                dim: usize::MAX,
                hidden: 2,
                rank: 1,
                ..base
            },
        ] {
            assert!(
                matches!(run_benchmark(&bad), Err(CliError::InvalidArgs(_))),
                "{bad:?} must be rejected"
            );
        }
        assert!(BenchConfig { rank: 256, ..base }.validate().is_ok());
    }

    #[test]
    fn memory_planner_is_checked_and_covers_batch_times_dims() {
        let ok = plan_ffn_memory(
            8,
            256,
            512,
            FfnPlanKind::Suite { rank: 32 },
            MAX_WORKING_BYTES,
        )
        .unwrap();
        assert!(ok > 0 && ok < MAX_WORKING_BYTES);
        // Growing the batch grows the plan (batch x dim and batch x hidden are counted).
        let bigger = plan_ffn_memory(
            4096,
            256,
            512,
            FfnPlanKind::Suite { rank: 32 },
            MAX_WORKING_BYTES,
        )
        .unwrap();
        assert!(bigger > ok);
        // Weights within the element cap but batch x dim far over budget.
        assert!(plan_ffn_memory(4096, 1 << 26, 1, FfnPlanKind::Gpu, MAX_WORKING_BYTES).is_err());
        assert!(plan_ffn_memory(4096, 1, 1 << 26, FfnPlanKind::Gpu, MAX_WORKING_BYTES).is_err());
        // Overflow is an error, never a wrap or a panic.
        assert!(plan_ffn_memory(usize::MAX, usize::MAX, 2, FfnPlanKind::Gpu, usize::MAX).is_err());
        assert!(plan_ffn_memory(
            2,
            usize::MAX / 2,
            2,
            FfnPlanKind::Suite { rank: 1 },
            usize::MAX
        )
        .is_err());
        // A tight explicit budget rejects an otherwise fine shape.
        assert!(plan_ffn_memory(8, 256, 512, FfnPlanKind::Gpu, 1024).is_err());
    }

    #[test]
    fn validate_rejects_batch_times_dim_over_budget_before_running() {
        let cfg = BenchConfig {
            batch: 4096,
            dim: 1 << 26,
            hidden: 1,
            rank: 1,
            iters: 1,
        };
        assert!(cfg.validate().is_err());
        assert!(run_benchmark(&cfg).is_err());
    }
}
