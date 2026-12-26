//! GPU compute for Ahsare AI-DSL kernels: a WGSL emitter with a `wgpu` runner that checks its
//! output against the CPU reference, and an NVIDIA CUDA `.cu` source emitter.

mod cuda;
mod runner;
mod wgsl;

pub use cuda::emit_cuda_kernel;
pub use runner::dense::DenseSession;
pub use runner::{
    run_kernel_wgsl_benchmark, run_wgsl_gpu_benchmark, run_wgsl_gpu_benchmark_with_policy,
};
pub use wgsl::emit_wgsl_shader;

/// Probes the host for a WebGPU (`wgpu`) adapter and returns `(adapter_name, backend)`.
///
/// Returns `None` gracefully if no compatible GPU or software adapter is available
/// (for example on headless CI runners).
pub fn probe_gpu_adapter_info() -> Option<(String, String)> {
    // Same selection policy as the benchmark runner, so `sysinfo` names the adapter that
    // `gpu-bench` will actually use on machines with more than one GPU.
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::default());
    let adapter = runner::request_adapter(&instance).ok()?;
    let info = adapter.get_info();
    Some((info.name, format!("{:?}", info.backend)))
}

/// Errors produced during WGSL/CUDA codegen, adapter discovery, shader validation,
/// or WebGPU compute execution.
#[derive(Debug, thiserror::Error)]
pub enum GpuError {
    /// No compatible GPU or software WebGPU adapter was found on the host.
    #[error("no compatible GPU adapter found")]
    NoAdapter,
    /// Failed to create a logical GPU device/queue.
    #[error("failed to create GPU device: {0}")]
    DeviceCreation(String),
    /// WGSL shader parsing or validation failed.
    #[error("WGSL shader validation failed: {0}")]
    ShaderValidation(String),
    /// Input matrix or tensor dimensions are inconsistent or invalid.
    #[error("dimension mismatch: {0}")]
    DimensionMismatch(String),
    /// Failed to map or read back a GPU staging buffer.
    #[error("GPU buffer readback failed: {0}")]
    BufferReadback(String),
    /// A buffer or dispatch exceeds what the GPU device permits.
    #[error("GPU resource limit exceeded: {0}")]
    ResourceLimit(String),
    /// The GPU device reported a validation or out-of-memory error.
    #[error("GPU device error: {0}")]
    DeviceError(String),
    /// Kernel pipeline is invalid or uses operations unsupported on GPU.
    #[error("unsupported GPU pipeline: {0}")]
    UnsupportedPipeline(String),
}

impl From<ahsare_ai_dsl::AiDslError> for GpuError {
    fn from(err: ahsare_ai_dsl::AiDslError) -> Self {
        Self::UnsupportedPipeline(err.to_string())
    }
}

/// Summary report returned by [`run_wgsl_gpu_benchmark`] and [`run_kernel_wgsl_benchmark`].
#[derive(Debug, Clone, PartialEq)]
pub struct GpuRunReport {
    /// Human-readable GPU or software adapter name.
    pub adapter_name: String,
    /// Driver-reported device class, including software adapters.
    pub adapter_type: String,
    /// Active `wgpu` backend name (e.g. `Vulkan`, `Metal`, `Dx12`, `Gl`).
    pub backend: String,
    /// Batch size (`B`).
    pub batch: usize,
    /// Model embedding dimension (`D`).
    pub dim: usize,
    /// Hidden FFN dimension (`H`).
    pub hidden: usize,
    /// Combined WGSL shader source size in bytes.
    pub wgsl_bytes: usize,
    /// Median (`p50`) host wall-clock latency of one dispatch in microseconds: command
    /// encoding, submission, and waiting for GPU completion. Upload, shader compilation,
    /// and readback are excluded and reported in their own fields.
    pub elapsed_us: u64,
    /// Number of untimed warmup dispatches executed prior to measurement.
    pub warmup_iters: usize,
    /// Number of timed GPU dispatches recorded.
    pub timed_iters: usize,
    /// 50th-percentile (median) dispatch latency in microseconds.
    pub p50_us: u64,
    /// 90th-percentile dispatch latency in microseconds.
    pub p90_us: u64,
    /// 95th-percentile dispatch latency in microseconds.
    pub p95_us: u64,
    /// 99th-percentile dispatch latency in microseconds.
    pub p99_us: u64,
    /// Minimum observed dispatch latency in microseconds.
    pub min_us: u64,
    /// Maximum observed dispatch latency in microseconds.
    pub max_us: u64,
    /// Arithmetic mean dispatch latency in microseconds.
    pub mean_us: f64,
    /// Population standard deviation of dispatch latency in microseconds.
    pub std_dev_us: f64,
    /// Number of compute passes submitted per dispatch (RMS, projections, softmax reductions).
    pub compute_passes: usize,
    /// One-off host time to create and upload all GPU buffers, in microseconds.
    pub upload_us: u64,
    /// One-off host time to compile the shader module and compute pipelines, in microseconds.
    pub shader_compile_us: u64,
    /// One-off host time to copy and map the output buffer back to the CPU, in microseconds.
    pub readback_us: u64,
    /// Minimum on-device execution time from GPU timestamp queries (`None` if unsupported).
    pub gpu_time_min_us: Option<f64>,
    /// Median on-device execution time from GPU timestamp queries (`None` if unsupported).
    pub gpu_time_p50_us: Option<f64>,
    /// 99th-percentile on-device execution time from GPU timestamp queries (`None` if unsupported).
    pub gpu_time_p99_us: Option<f64>,
    /// Cosine similarity between GPU output and exact CPU reference.
    pub cosine_sim_vs_cpu: f64,
    /// Mean absolute error vs exact CPU reference.
    pub mae: f64,
    /// Root mean squared error vs exact CPU reference.
    pub rmse: f64,
    /// Maximum pointwise absolute error vs exact CPU reference.
    pub max_abs_err: f64,
    /// Relative L2 error vs exact CPU reference.
    pub rel_l2_err: f64,
    /// Number of `NaN` elements in GPU output.
    pub nan_count: usize,
    /// Number of infinite (`±inf`) elements in GPU output.
    pub inf_count: usize,
    /// Number of `f32` elements returned (`batch * dim` for 2-proj, `batch * hidden` for 1-proj).
    pub output_len: usize,
    /// Sum of GPU output elements as `f64`.
    pub checksum: f64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::{pack_bitmat_u32, validate_wgsl};
    use ahsare_ai_dsl::parse_ai_kernel;
    use ahsare_matrix::{BitMat158, DenseMatF32};

    fn make_test_vec(len: usize, seed: u64) -> Vec<f32> {
        let mut s = seed;
        (0..len)
            .map(|_| {
                s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
                let mut z = s;
                z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                z ^= z >> 31;
                let unit = ((z >> 40) as f32) / ((1u32 << 24) as f32);
                unit * 2.0 - 1.0
            })
            .collect()
    }

    #[test]
    fn test_emit_wgsl_shader_valid_all_activations_and_multipass() {
        // 1) SiLU 2-projection kernel: must emit pass1_w1, pass2_w2, hidden_buf at @binding(4),
        // and zero O(B*D^2*H) nested recomputation.
        let src_silu = r#"
            @bare @noalloc @tile(64)
            fn ffn_silu[B, D, H](x: f32[B, D], w1: t158[D, H], w2: t158[H, D]) -> f32[B, D]:
                rms(x) |> w1 +^ silu |> w2
        "#;
        let k_silu = parse_ai_kernel(src_silu).unwrap();
        let wgsl_silu = emit_wgsl_shader(&k_silu).unwrap();

        assert!(wgsl_silu.contains("@compute @workgroup_size(64)"));
        assert!(wgsl_silu.contains("fn pass1_w1("));
        assert!(wgsl_silu.contains("fn pass2_w2("));
        assert!(wgsl_silu.contains("struct Params"));
        assert!(wgsl_silu.contains("batch: u32"));
        assert!(wgsl_silu.contains("dim: u32"));
        assert!(wgsl_silu.contains("hidden: u32"));
        assert!(wgsl_silu.contains("w1_scale: f32"));
        assert!(wgsl_silu.contains("w2_scale: f32"));
        assert!(wgsl_silu.contains("eps: f32"));
        assert!(wgsl_silu.contains("@group(0) @binding(0) var<storage, read> x: array<f32>;"));
        assert!(
            wgsl_silu.contains("@group(0) @binding(1) var<storage, read> w1_packed: array<u32>;")
        );
        assert!(
            wgsl_silu.contains("@group(0) @binding(2) var<storage, read> w2_packed: array<u32>;")
        );
        assert!(
            wgsl_silu.contains("@group(0) @binding(3) var<storage, read_write> out: array<f32>;")
        );
        assert!(wgsl_silu
            .contains("@group(0) @binding(4) var<storage, read_write> hidden_buf: array<f32>;"));
        assert!(wgsl_silu.contains("@group(0) @binding(5) var<uniform> params: Params;"));
        assert!(wgsl_silu
            .contains("@group(0) @binding(6) var<storage, read_write> row_scale: array<f32>;"));
        // The RMS reduction runs once per batch row in its own pass, never per output element.
        assert!(wgsl_silu.contains("fn pass0_rms("));
        assert_eq!(wgsl_silu.matches("inverseSqrt").count(), 1);
        assert!(wgsl_silu.contains("//   pass0_rms -> dispatchWorkgroups("));
        assert!(wgsl_silu.contains("//   pass1_w1 -> dispatchWorkgroups("));
        assert!(wgsl_silu.contains("//   pass2_w2 -> dispatchWorkgroups("));
        assert!(wgsl_silu.contains("apply_silu"));
        assert!(wgsl_silu.contains("apply_identity"));
        assert!(wgsl_silu.contains("inverseSqrt"));
        validate_wgsl(&wgsl_silu).expect("silu WGSL must validate cleanly");

        // 2) Identity (no activation after w1 or w2): MUST NOT silently emit SiLU (#02).
        let src_identity = r#"
            @bare @noalloc @tile(64)
            fn ffn_ident[B, D, H](x: f32[B, D], w1: t158[D, H], w2: t158[H, D]) -> f32[B, D]:
                rms(x) |> w1 |> w2
        "#;
        let wgsl_ident = emit_wgsl_shader(&parse_ai_kernel(src_identity).unwrap()).unwrap();
        assert!(wgsl_ident.contains("apply_identity"));
        assert!(
            !wgsl_ident.contains("apply_silu"),
            "identity must never emit silu"
        );
        validate_wgsl(&wgsl_ident).expect("identity WGSL must validate cleanly");

        // 3) All elementwise activations (Relu, Silu, Gelu, Tanh, Sigmoid).
        for act in ["relu", "silu", "gelu", "tanh", "sigmoid"] {
            let src = format!(
                "@tile(32) fn ffn_{act}[B, D, H](x: f32[B, D], w1: t158[D, H], w2: t158[H, D]) -> f32[B, D]: rms(x) |> w1 +^ {act} |> w2"
            );
            let k = parse_ai_kernel(&src).unwrap();
            let wgsl = emit_wgsl_shader(&k).unwrap();
            assert!(
                wgsl.contains(&format!("apply_{act}")),
                "expected apply_{act} in WGSL"
            );
            validate_wgsl(&wgsl).unwrap_or_else(|e| {
                panic!("WGSL validation failed for `{act}`: {e}");
            });
        }

        // 4) Single-projection Softmax (rms(x) |> w1 |> softmax -> [B, H]).
        let src_sm = r#"
            @bare @noalloc @tile(64)
            fn proj_sm[B, D, H](x: f32[B, D], w1: t158[D, H]) -> f32[B, H]:
                rms(x) |> w1 |> softmax
        "#;
        let wgsl_sm = emit_wgsl_shader(&parse_ai_kernel(src_sm).unwrap()).unwrap();
        assert!(wgsl_sm.contains("fn pass1_w1("));
        assert!(wgsl_sm.contains("fn pass1_softmax("));
        assert!(!wgsl_sm.contains("fn pass2_w2("));
        validate_wgsl(&wgsl_sm).expect("1-projection softmax WGSL must validate cleanly");

        // 5) Two distinct activations: relu after w1 AND sigmoid after w2 (#04).
        let src_two = r#"
            @bare @noalloc @tile(64)
            fn two_act[B, D, H](x: f32[B, D], w1: t158[D, H], w2: t158[H, D]) -> f32[B, D]:
                rms(x) |> (w1 ⊕ relu) |> (w2 ⊕ sigmoid)
        "#;
        let wgsl_two = emit_wgsl_shader(&parse_ai_kernel(src_two).unwrap()).unwrap();
        assert!(wgsl_two.contains("apply_relu"));
        assert!(wgsl_two.contains("apply_sigmoid"));
        validate_wgsl(&wgsl_two).expect("two-activation WGSL must validate cleanly");

        // 6) Two-projection Softmax on both stages.
        let src_two_sm = r#"
            @bare @noalloc @tile(64)
            fn two_sm[B, D, H](x: f32[B, D], w1: t158[D, H], w2: t158[H, D]) -> f32[B, D]:
                rms(x) |> (w1 ⊕ softmax) |> (w2 ⊕ softmax)
        "#;
        let wgsl_two_sm = emit_wgsl_shader(&parse_ai_kernel(src_two_sm).unwrap()).unwrap();
        assert!(wgsl_two_sm.contains("fn pass1_softmax("));
        assert!(wgsl_two_sm.contains("fn pass2_softmax("));
        validate_wgsl(&wgsl_two_sm).expect("two-softmax WGSL must validate cleanly");

        // If a wgpu adapter exists on this host, verify real device shader module creation too.
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::default());
        if let Some(adapter) =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        {
            if let Ok((device, _queue)) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))
            {
                let _module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("test_emit_wgsl_shader"),
                    source: wgpu::ShaderSource::Wgsl(wgsl_two_sm.into()),
                });
            }
        }
    }

    #[test]
    fn test_emit_cuda_kernel_structural_all_variants_and_no_heap_alloc() {
        let src = r#"
            @bare @noalloc @tile(128)
            fn ffn_bitnet[B, D, H](x: f32[B, D], w1: t158[D, H], w2: t158[H, D]) -> f32[B, D]:
                rms(x) |> w1 +^ silu |> w2
        "#;
        let kernel = parse_ai_kernel(src).unwrap();
        let cu = emit_cuda_kernel(&kernel).unwrap();

        assert!(cu.contains("extern \"C\" __global__ void ahsare_cuda_ffn_bitnet("));
        assert!(cu.contains("const float* __restrict__ x"));
        assert!(cu.contains("const uint8_t* __restrict__ w1_packed"));
        assert!(cu.contains("const uint8_t* __restrict__ w2_packed"));
        assert!(cu.contains("float* __restrict__ out"));
        assert!(cu.contains("__shared__ float tile_buf[128];"));
        assert!(cu.contains("extern \"C\" int launch_ahsare_cuda_ffn_bitnet("));
        assert!(cu.contains("return static_cast<int>(cudaGetLastError());"));
        assert!(cu.contains("if (w2_packed == nullptr)"));
        assert!(cu.contains("rsqrtf("));
        assert!(cu.contains("ahsare_add_only_ternary"));
        assert!(cu.contains("ahsare_activate_silu"));
        assert!(cu.contains("ahsare_activate_identity"));
        assert!(!cu.contains("malloc"), "CUDA emitter must not use malloc");
        assert!(!cu.contains("free"), "CUDA emitter must not use free");

        // Identity must not silently emit SiLU (#02).
        let src_ident = "@tile(64) fn ffn_ident[B, D, H](x: f32[B, D], w1: t158[D, H], w2: t158[H, D]) -> f32[B, D]: rms(x) |> w1 |> w2";
        let cu_ident = emit_cuda_kernel(&parse_ai_kernel(src_ident).unwrap()).unwrap();
        assert!(cu_ident.contains("ahsare_activate_identity"));
        assert!(!cu_ident.contains("ahsare_activate_silu"));
        assert!(!cu_ident.contains("malloc"));
        assert!(!cu_ident.contains("free"));

        // Softmax single-projection [B, H].
        let src_sm = "@tile(64) fn ffn_sm[B, D, H](x: f32[B, D], w1: t158[D, H]) -> f32[B, H]: rms(x) |> w1 |> softmax";
        let cu_sm = emit_cuda_kernel(&parse_ai_kernel(src_sm).unwrap()).unwrap();
        assert!(cu_sm.contains("ahsare_cuda_softmax_row"));
        assert!(cu_sm.contains("out + static_cast<size_t>(b) * static_cast<size_t>(hidden)"));
        assert!(!cu_sm.contains("malloc"));
        assert!(!cu_sm.contains("free"));

        // Two distinct activations: relu + sigmoid (#04).
        let src_two = "@tile(64) fn ffn_two[B, D, H](x: f32[B, D], w1: t158[D, H], w2: t158[H, D]) -> f32[B, D]: rms(x) |> (w1 ⊕ relu) |> (w2 ⊕ sigmoid)";
        let cu_two = emit_cuda_kernel(&parse_ai_kernel(src_two).unwrap()).unwrap();
        assert!(cu_two.contains("__shared__ float tile_buf[64];"));
        assert!(cu_two.contains("ahsare_activate_relu"));
        assert!(cu_two.contains("ahsare_activate_sigmoid"));
        assert!(!cu_two.contains("malloc"));
        assert!(!cu_two.contains("free"));
    }

    #[test]
    fn test_unsupported_pipelines_return_error() {
        let three_projs = "@bare @noalloc @tile(64) fn deep[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D], w3:t158[D,H]) -> f32[B,H]: rms(x) |> w1 |> w2 |> w3";
        let k3 = parse_ai_kernel(three_projs).unwrap();
        assert!(matches!(
            emit_wgsl_shader(&k3),
            Err(GpuError::UnsupportedPipeline(_))
        ));
        assert!(matches!(
            emit_cuda_kernel(&k3),
            Err(GpuError::UnsupportedPipeline(_))
        ));

        let non_ternary = "@bare @noalloc @tile(64) fn sp[B,D,H](x:f32[B,D], w1:sp24[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> w1 |> w2";
        let k_sp = parse_ai_kernel(non_ternary).unwrap();
        assert!(matches!(
            emit_wgsl_shader(&k_sp),
            Err(GpuError::UnsupportedPipeline(_))
        ));
        assert!(matches!(
            emit_cuda_kernel(&k_sp),
            Err(GpuError::UnsupportedPipeline(_))
        ));
    }

    #[test]
    fn test_pack_bitmat_u32_exact_roundtrip() {
        let rows = 5;
        let cols = 19; // spans 2 u32 words per row (16 + 3)
        let dense = DenseMatF32::deterministic_init(rows, cols, 77);
        let bm = BitMat158::from_f32_absmean(&dense.data, rows, cols).unwrap();
        let words = pack_bitmat_u32(&bm);
        let row_words = cols.div_ceil(16);
        assert_eq!(words.len(), rows * row_words);

        for r in 0..rows {
            for c in 0..cols {
                let word = words[r * row_words + (c >> 4)];
                let code = (word >> ((c & 15) * 2)) & 0b11;
                let unpacked = match code {
                    1 => 1i8,
                    2 => -1i8,
                    _ => 0i8,
                };
                assert_eq!(unpacked, bm.get(r, c), "mismatch at ({r}, {c})");
            }
        }
    }

    fn assert_valid_gpu_report(rep: &GpuRunReport, expected_out_len: usize, label: &str) {
        eprintln!(
            "[wgpu GPU {label}] adapter=\"{}\" backend={} batch={} dim={} hidden={} wgsl_bytes={} warmup={} timed={} min_us={} p50_us={} p90_us={} p99_us={} max_us={} mean_us={:.2} std_dev_us={:.2} cosine_sim={:.6} mae={:.6e} rmse={:.6e} max_abs_err={:.6e} rel_l2_err={:.6e} nan={} inf={} output_len={} checksum={:.6}",
            rep.adapter_name,
            rep.backend,
            rep.batch,
            rep.dim,
            rep.hidden,
            rep.wgsl_bytes,
            rep.warmup_iters,
            rep.timed_iters,
            rep.min_us,
            rep.p50_us,
            rep.p90_us,
            rep.p99_us,
            rep.max_us,
            rep.mean_us,
            rep.std_dev_us,
            rep.cosine_sim_vs_cpu,
            rep.mae,
            rep.rmse,
            rep.max_abs_err,
            rep.rel_l2_err,
            rep.nan_count,
            rep.inf_count,
            rep.output_len,
            rep.checksum,
        );
        assert_eq!(rep.output_len, expected_out_len);
        assert!(rep.wgsl_bytes > 0);
        assert!(rep.checksum.is_finite());
        assert_eq!(rep.warmup_iters, 20);
        assert_eq!(rep.timed_iters, 50);
        assert_eq!(rep.elapsed_us, rep.p50_us);
        assert!(rep.min_us <= rep.p50_us);
        assert!(rep.p50_us <= rep.p90_us);
        assert!(rep.p90_us <= rep.p99_us);
        assert!(rep.p99_us <= rep.max_us);
        assert!(rep.mean_us >= rep.min_us as f64);
        assert!(rep.std_dev_us >= 0.0 && rep.std_dev_us.is_finite());
        assert!(rep.p90_us <= rep.p95_us && rep.p95_us <= rep.p99_us);
        assert!(
            rep.compute_passes >= 2,
            "{label}: rms + at least one projection pass"
        );
        assert!(
            rep.shader_compile_us > 0,
            "{label}: shader compilation must be timed"
        );
        match (
            rep.gpu_time_min_us,
            rep.gpu_time_p50_us,
            rep.gpu_time_p99_us,
        ) {
            (Some(min), Some(p50), Some(p99)) => {
                assert!(min.is_finite() && min >= 0.0);
                assert!(
                    min <= p50 && p50 <= p99,
                    "{label}: gpu timestamps out of order"
                );
            }
            (None, None, None) => {}
            other => panic!("{label}: partial GPU timestamp statistics: {other:?}"),
        }
        assert_eq!(rep.nan_count, 0);
        assert_eq!(rep.inf_count, 0);
        assert!(
            rep.cosine_sim_vs_cpu >= 0.999,
            "{label}: cosine_sim_vs_cpu too low: {}",
            rep.cosine_sim_vs_cpu
        );
        assert!(
            rep.max_abs_err < 1e-3,
            "{label}: max_abs_err too high: {}",
            rep.max_abs_err
        );
    }

    #[test]
    fn test_run_wgsl_gpu_benchmark_and_dimension_validation() {
        let batch = 4usize;
        let dim = 64usize;
        let hidden = 128usize;

        let w1_dense = DenseMatF32::deterministic_init(dim, hidden, 101);
        let w2_dense = DenseMatF32::deterministic_init(hidden, dim, 202);
        let w1 = BitMat158::from_f32_absmean(&w1_dense.data, dim, hidden).unwrap();
        let w2 = BitMat158::from_f32_absmean(&w2_dense.data, hidden, dim).unwrap();
        let x = make_test_vec(batch * dim, 303);

        // Dimension mismatch checks.
        let err_x = run_wgsl_gpu_benchmark(&w1, &w2, &x[..10], batch).unwrap_err();
        assert!(matches!(err_x, GpuError::DimensionMismatch(_)));

        let err_w = run_wgsl_gpu_benchmark(&w1, &w1, &x, batch).unwrap_err();
        assert!(matches!(err_w, GpuError::DimensionMismatch(_)));

        let err_zero = run_wgsl_gpu_benchmark(&w1, &w2, &[], 0).unwrap_err();
        assert!(matches!(err_zero, GpuError::DimensionMismatch(_)));

        // 1) Default AHSARE_FFN_V2 (SiLU) benchmark.
        match run_wgsl_gpu_benchmark(&w1, &w2, &x, batch) {
            Ok(rep) => {
                assert_eq!(rep.batch, batch);
                assert_eq!(rep.dim, dim);
                assert_eq!(rep.hidden, hidden);
                assert_valid_gpu_report(&rep, batch * dim, "ffn_v2_silu");
            }
            Err(GpuError::NoAdapter) => {
                eprintln!(
                    "[wgpu GPU benchmark] skipped gracefully: GpuError::NoAdapter (headless CI)"
                );
                return;
            }
            Err(other) => {
                panic!("unexpected GPU benchmark error: {other}");
            }
        }

        // 2) Single-projection Softmax dispatch: output_len == batch * hidden.
        let k_sm = parse_ai_kernel(
            "@bare @noalloc @tile(64) fn proj_sm[B,D,H](x:f32[B,D], w1:t158[D,H]) -> f32[B,H]: rms(x) |> w1 |> softmax",
        )
        .unwrap();
        let rep_sm = run_kernel_wgsl_benchmark(&k_sm, &w1, None, &x, batch).unwrap();
        assert_valid_gpu_report(&rep_sm, batch * hidden, "1proj_softmax");
        assert!(
            (rep_sm.checksum - (batch as f64)).abs() < 1e-3,
            "softmax rows should sum to batch={batch}, got checksum={}",
            rep_sm.checksum
        );

        // 3) Identity 2-projection dispatch (no activation).
        let k_id = parse_ai_kernel(
            "@bare @noalloc @tile(64) fn lin[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> w1 |> w2",
        )
        .unwrap();
        let rep_id = run_kernel_wgsl_benchmark(&k_id, &w1, Some(&w2), &x, batch).unwrap();
        assert_valid_gpu_report(&rep_id, batch * dim, "2proj_identity");

        // 4) Two-activation dispatch: relu after w1 AND sigmoid after w2.
        let k_two = parse_ai_kernel(
            "@bare @noalloc @tile(64) fn two_act[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> (w1 ⊕ relu) |> (w2 ⊕ sigmoid)",
        )
        .unwrap();
        let rep_two = run_kernel_wgsl_benchmark(&k_two, &w1, Some(&w2), &x, batch).unwrap();
        assert_valid_gpu_report(&rep_two, batch * dim, "2proj_relu_sigmoid");

        // 5) Two-projection Softmax dispatch (pass1_softmax + pass2_softmax).
        let k_two_sm = parse_ai_kernel(
            "@bare @noalloc @tile(64) fn two_sm[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> (w1 ⊕ softmax) |> (w2 ⊕ softmax)",
        )
        .unwrap();
        let rep_two_sm = run_kernel_wgsl_benchmark(&k_two_sm, &w1, Some(&w2), &x, batch).unwrap();
        assert_valid_gpu_report(&rep_two_sm, batch * dim, "2proj_softmax_softmax");
        assert!(
            (rep_two_sm.checksum - (batch as f64)).abs() < 1e-3,
            "2proj softmax rows should sum to batch={batch}, got checksum={}",
            rep_two_sm.checksum
        );

        // 6) Gelu + Tanh activations on non-aligned dimensions (B=3, D=65, H=130).
        let (b_odd, d_odd, h_odd) = (3usize, 65usize, 130usize);
        let w1_odd = BitMat158::from_f32_absmean(
            &DenseMatF32::deterministic_init(d_odd, h_odd, 404).data,
            d_odd,
            h_odd,
        )
        .unwrap();
        let w2_odd = BitMat158::from_f32_absmean(
            &DenseMatF32::deterministic_init(h_odd, d_odd, 505).data,
            h_odd,
            d_odd,
        )
        .unwrap();
        let x_odd = make_test_vec(b_odd * d_odd, 606);
        let k_gelu_tanh = parse_ai_kernel(
            "@bare @noalloc @tile(64) fn gt[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> (w1 ⊕ gelu) |> (w2 ⊕ tanh)",
        )
        .unwrap();
        let rep_gt =
            run_kernel_wgsl_benchmark(&k_gelu_tanh, &w1_odd, Some(&w2_odd), &x_odd, b_odd).unwrap();
        assert_valid_gpu_report(&rep_gt, b_odd * d_odd, "2proj_gelu_tanh_odd");
    }

    #[test]
    fn test_probe_gpu_adapter_info_no_panic() {
        if let Some((name, backend)) = probe_gpu_adapter_info() {
            assert!(!name.is_empty());
            assert!(!backend.is_empty());
        }
    }

    #[test]
    fn test_dispatch_plan_matches_emitted_entry_points() {
        use crate::wgsl::{inspect_kernel_pipeline, wgsl_dispatch_plan, WorkgroupCount};

        let cases = [
            (
                "@tile(64) fn a[B,D,H](x:f32[B,D], w1:t158[D,H]) -> f32[B,H]: rms(x) |> w1",
                vec!["pass0_rms", "pass1_w1"],
            ),
            (
                "@tile(64) fn b[B,D,H](x:f32[B,D], w1:t158[D,H]) -> f32[B,H]: rms(x) |> w1 |> softmax",
                vec!["pass0_rms", "pass1_w1", "pass1_softmax"],
            ),
            (
                "@tile(64) fn c[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> (w1 ⊕ silu) |> w2",
                vec!["pass0_rms", "pass1_w1", "pass2_w2"],
            ),
            (
                "@tile(64) fn d[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> (w1 ⊕ softmax) |> (w2 ⊕ softmax)",
                vec!["pass0_rms", "pass1_w1", "pass1_softmax", "pass2_w2", "pass2_softmax"],
            ),
        ];
        for (src, expected) in cases {
            let kernel = parse_ai_kernel(src).unwrap();
            let (_ir, plan) = inspect_kernel_pipeline(&kernel).unwrap();
            let steps = wgsl_dispatch_plan(&plan);
            let names: Vec<&str> = steps.iter().map(|s| s.entry_point).collect();
            assert_eq!(names, expected, "{src}");

            // Every planned entry point exists in the shader, and the shader has no others.
            let wgsl = emit_wgsl_shader(&kernel).unwrap();
            for name in &names {
                assert!(
                    wgsl.contains(&format!("fn {name}(")),
                    "missing `{name}` in {src}"
                );
            }
            assert_eq!(wgsl.matches("@compute").count(), names.len(), "{src}");
        }

        // Workgroup counts cover every element exactly once (64 invocations per workgroup).
        assert_eq!(WorkgroupCount::BatchRows.resolve(130, 7, 9), Some(3));
        assert_eq!(
            WorkgroupCount::BatchTimesHidden.resolve(3, 65, 130),
            Some(7)
        );
        assert_eq!(WorkgroupCount::BatchTimesDim.resolve(3, 65, 130), Some(4));
        assert_eq!(WorkgroupCount::OnePerBatchRow.resolve(5, 65, 130), Some(5));
        assert_eq!(
            WorkgroupCount::BatchTimesHidden.resolve(usize::MAX, 2, 2),
            None
        );
    }

    #[test]
    fn test_device_limits_reject_oversized_buffers_and_dispatches() {
        use crate::runner::check_device_limits;

        let limits = wgpu::Limits {
            max_storage_buffer_binding_size: 1024,
            max_buffer_size: 4096,
            max_compute_workgroups_per_dimension: 16,
            ..wgpu::Limits::default()
        };
        check_device_limits(&limits, &[("x", 1024)], &[("pass1_w1", 16)]).unwrap();

        let err =
            check_device_limits(&limits, &[("x", 512), ("hidden_buf", 1025)], &[]).unwrap_err();
        match err {
            GpuError::ResourceLimit(msg) => assert!(msg.contains("hidden_buf"), "{msg}"),
            other => panic!("expected ResourceLimit, got {other}"),
        }

        let err = check_device_limits(&limits, &[], &[("pass2_w2", 17)]).unwrap_err();
        match err {
            GpuError::ResourceLimit(msg) => assert!(msg.contains("pass2_w2"), "{msg}"),
            other => panic!("expected ResourceLimit, got {other}"),
        }
    }

    #[test]
    fn test_gpu_runner_rejects_signature_violations_before_touching_the_device() {
        // `w1: t158[D, D]` forces dim == hidden; a rectangular weight must be refused.
        let square = parse_ai_kernel(
            "@tile(64) fn sq[B,D](x:f32[B,D], w1:t158[D,D]) -> f32[B,D]: rms(x) |> w1",
        )
        .unwrap();
        let w_rect =
            BitMat158::from_f32_absmean(&DenseMatF32::deterministic_init(8, 12, 1).data, 8, 12)
                .unwrap();
        let x = make_test_vec(2 * 8, 9);
        let err = run_kernel_wgsl_benchmark(&square, &w_rect, None, &x, 2).unwrap_err();
        assert!(
            matches!(
                err,
                GpuError::UnsupportedPipeline(_) | GpuError::DimensionMismatch(_)
            ),
            "unexpected error: {err}"
        );

        // A two-projection kernel without its second weight is a caller error, not a panic.
        let two = parse_ai_kernel(
            "@tile(64) fn two[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> w1 |> w2",
        )
        .unwrap();
        let err = run_kernel_wgsl_benchmark(&two, &w_rect, None, &x, 2).unwrap_err();
        assert!(
            matches!(err, GpuError::DimensionMismatch(_)),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn test_cuda_launch_guards_follow_the_kernel_signature() {
        // One symbol for both roles: the wrapper must refuse dim != hidden.
        let cu_sq = emit_cuda_kernel(
            &parse_ai_kernel(
                "@tile(64) fn sq[B,D](x:f32[B,D], w1:t158[D,D], w2:t158[D,D]) -> f32[B,D]: rms(x) |> w1 |> w2",
            )
            .unwrap(),
        )
        .unwrap();
        assert!(cu_sq.contains("if (dim != hidden) {"));

        // Literal dimensions are pinned at launch time.
        let cu_lit = emit_cuda_kernel(
            &parse_ai_kernel(
                "@tile(32) fn lit[B,H](x:f32[B,24], w1:t158[24,H]) -> f32[B,H]: rms(x) |> w1",
            )
            .unwrap(),
        )
        .unwrap();
        assert!(cu_lit.contains("if (dim != 24) {"));
        assert!(!cu_lit.contains("if (w2_packed == nullptr)"));

        // Distinct symbols add no cross-dimension guard.
        let cu_free = emit_cuda_kernel(
            &parse_ai_kernel(
                "@tile(64) fn ffn[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> w1 |> w2",
            )
            .unwrap(),
        )
        .unwrap();
        assert!(!cu_free.contains("if (dim != hidden)"));
        assert!(!cu_free.contains("cudaErrorInvalidConfiguration"));

        // Softmax-first keeps the hidden row in dynamic shared memory and bounds it:
        // 48 KiB - 2 KiB reduction scratch - 64 * 4 tile bytes = 46848 bytes = 11712 floats.
        let cu_sm = emit_cuda_kernel(
            &parse_ai_kernel(
                "@tile(64) fn sm[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> (w1 ⊕ softmax) |> w2",
            )
            .unwrap(),
        )
        .unwrap();
        assert!(cu_sm.contains("if (hidden > 11712) {"));
        assert!(cu_sm.contains("cudaErrorInvalidConfiguration"));

        // A tile that cannot fit in shared memory is rejected when the kernel is emitted. The
        // parser only admits small tiles, so build the oversized kernel value directly.
        let mut huge_tile = parse_ai_kernel(
            "@tile(64) fn big[B,D,H](x:f32[B,D], w1:t158[D,H]) -> f32[B,H]: rms(x) |> w1",
        )
        .unwrap();
        huge_tile.tile_size = 20_000;
        assert!(matches!(
            emit_cuda_kernel(&huge_tile),
            Err(GpuError::UnsupportedPipeline(_))
        ));
    }

    /// Minimal stand-in for `cuda_runtime.h`, enough for clang's CUDA front end to parse and
    /// type-check the generated translation unit without an installed CUDA toolkit.
    #[cfg(target_os = "linux")]
    const CUDA_STUB_HEADER: &str = r#"#pragma once
#include <stddef.h>
#define __global__ __attribute__((global))
#define __device__ __attribute__((device))
#define __host__ __attribute__((host))
#define __shared__ __attribute__((shared))
#define __forceinline__ __attribute__((always_inline))
struct dim3 {
    unsigned int x, y, z;
    __host__ __device__ dim3(unsigned int vx = 1, unsigned int vy = 1, unsigned int vz = 1) : x(vx), y(vy), z(vz) {}
};
struct uint3 { unsigned int x, y, z; };
typedef struct CUstream_st* cudaStream_t;
enum cudaError { cudaSuccess = 0, cudaErrorInvalidValue = 1, cudaErrorInvalidConfiguration = 9 };
typedef enum cudaError cudaError_t;
extern "C" cudaError_t cudaGetLastError(void);
extern "C" int cudaConfigureCall(dim3 grid, dim3 block, size_t shared = 0, cudaStream_t stream = 0);
extern "C" unsigned __cudaPushCallConfiguration(dim3 grid, dim3 block, size_t shared = 0, void* stream = 0);
extern const __device__ uint3 threadIdx;
extern const __device__ uint3 blockIdx;
extern const __device__ dim3 blockDim;
__device__ float rsqrtf(float);
__device__ float expf(float);
__device__ float tanhf(float);
"#;

    /// The generated source is platform independent, so one host OS is enough to check it.
    #[cfg(target_os = "linux")]
    #[test]
    fn test_emitted_cuda_passes_clang_cuda_front_end() {
        use std::process::Command;

        let dir = std::env::temp_dir().join(format!("ahsare_cuda_syntax_{}", std::process::id()));
        let stub_dir = dir.join("stub");
        std::fs::create_dir_all(&stub_dir).unwrap();
        std::fs::write(stub_dir.join("cuda_runtime.h"), CUDA_STUB_HEADER).unwrap();

        let check = |file: &std::path::Path| {
            Command::new("clang")
                .args([
                    "-x",
                    "cuda",
                    "-nocudainc",
                    "-nocudalib",
                    "-fsyntax-only",
                    "-I",
                ])
                .arg(&stub_dir)
                .arg(file)
                .output()
        };

        // Probe: skip when clang is missing or was built without the CUDA front end.
        let probe = dir.join("probe.cu");
        std::fs::write(
            &probe,
            "#include <cuda_runtime.h>\n__global__ void probe_kernel(float* p) { p[threadIdx.x] = 0.0f; }\n",
        )
        .unwrap();
        match check(&probe) {
            Ok(out) if out.status.success() => {}
            _ => {
                eprintln!("[cuda syntax] skipped: clang with CUDA front end is not available");
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
        }

        let kernels = [
            "@tile(128) fn ffn_bitnet[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> w1 +^ silu |> w2",
            "@tile(64) fn ident[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> w1 |> w2",
            "@tile(64) fn one[B,D,H](x:f32[B,D], w1:t158[D,H]) -> f32[B,H]: rms(x) |> w1",
            "@tile(64) fn one_sm[B,D,H](x:f32[B,D], w1:t158[D,H]) -> f32[B,H]: rms(x) |> w1 |> softmax",
            "@tile(64) fn two_act[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> (w1 ⊕ relu) |> (w2 ⊕ sigmoid)",
            "@tile(64) fn gelu_tanh[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> (w1 ⊕ gelu) |> (w2 ⊕ tanh)",
            "@tile(64) fn sm_first[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> (w1 ⊕ softmax) |> w2",
            "@tile(64) fn sm_both[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> (w1 ⊕ softmax) |> (w2 ⊕ softmax)",
            "@tile(64) fn sm_last[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> w1 |> (w2 ⊕ softmax)",
            "@tile(64) fn sq[B,D](x:f32[B,D], w1:t158[D,D], w2:t158[D,D]) -> f32[B,D]: rms(x) |> (w1 ⊕ silu) |> w2",
            "@tile(32) fn lit[B,H](x:f32[B,24], w1:t158[24,H]) -> f32[B,H]: rms(x) |> w1 |> softmax",
        ];
        for (i, src) in kernels.iter().enumerate() {
            let cu = emit_cuda_kernel(&parse_ai_kernel(src).unwrap()).unwrap();
            let file = dir.join(format!("kernel_{i}.cu"));
            std::fs::write(&file, &cu).unwrap();
            let out = check(&file).unwrap();
            assert!(
                out.status.success(),
                "clang rejected the CUDA emitted for `{src}`:\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
