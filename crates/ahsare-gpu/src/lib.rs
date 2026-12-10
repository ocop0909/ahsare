//! Phase 3 GPU Compute (WGSL / `wgpu`) & NVIDIA CUDA `.cu` Emitter for Ahsare v3.0.0.

mod cuda;
mod runner;
mod wgsl;

pub use cuda::emit_cuda_kernel;
pub use runner::{run_kernel_wgsl_benchmark, run_wgsl_gpu_benchmark};
pub use wgsl::emit_wgsl_shader;

/// Probes the host for a WebGPU (`wgpu`) adapter and returns `(adapter_name, backend)`.
///
/// Returns `None` gracefully if no compatible GPU or software adapter is available
/// (for example on headless CI runners).
pub fn probe_gpu_adapter_info() -> Option<(String, String)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::default());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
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
    /// Median (`p50`) GPU compute dispatch latency in microseconds.
    pub elapsed_us: u64,
    /// Number of untimed warmup dispatches executed prior to measurement.
    pub warmup_iters: usize,
    /// Number of timed GPU dispatches recorded.
    pub timed_iters: usize,
    /// 50th-percentile (median) dispatch latency in microseconds.
    pub p50_us: u64,
    /// 90th-percentile dispatch latency in microseconds.
    pub p90_us: u64,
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
        assert!(wgsl_silu.contains("@group(0) @binding(1) var<storage, read> w1_packed: array<u32>;"));
        assert!(wgsl_silu.contains("@group(0) @binding(2) var<storage, read> w2_packed: array<u32>;"));
        assert!(wgsl_silu.contains("@group(0) @binding(3) var<storage, read_write> out: array<f32>;"));
        assert!(
            wgsl_silu
                .contains("@group(0) @binding(4) var<storage, read_write> hidden_buf: array<f32>;")
        );
        assert!(wgsl_silu.contains("@group(0) @binding(5) var<uniform> params: Params;"));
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
        assert!(!wgsl_ident.contains("apply_silu"), "identity must never emit silu");
        validate_wgsl(&wgsl_ident).expect("identity WGSL must validate cleanly");

        // 3) All elementwise activations (Relu, Silu, Gelu, Tanh, Sigmoid).
        for act in ["relu", "silu", "gelu", "tanh", "sigmoid"] {
            let src = format!(
                "@tile(32) fn ffn_{act}[B, D, H](x: f32[B, D], w1: t158[D, H], w2: t158[H, D]) -> f32[B, D]: rms(x) |> w1 +^ {act} |> w2"
            );
            let k = parse_ai_kernel(&src).unwrap();
            let wgsl = emit_wgsl_shader(&k).unwrap();
            assert!(wgsl.contains(&format!("apply_{act}")), "expected apply_{act} in WGSL");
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
        assert!(cu.contains("extern \"C\" void launch_ahsare_cuda_ffn_bitnet("));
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
        assert!(cu_sm.contains("out + b * hidden"));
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
                eprintln!("[wgpu GPU benchmark] skipped gracefully: GpuError::NoAdapter (headless CI)");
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
            run_kernel_wgsl_benchmark(&k_gelu_tanh, &w1_odd, Some(&w2_odd), &x_odd, b_odd)
                .unwrap();
        assert_valid_gpu_report(&rep_gt, b_odd * d_odd, "2proj_gelu_tanh_odd");
    }

    #[test]
    fn test_probe_gpu_adapter_info_no_panic() {
        if let Some((name, backend)) = probe_gpu_adapter_info() {
            assert!(!name.is_empty());
            assert!(!backend.is_empty());
        }
    }
}
