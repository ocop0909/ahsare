//! Phase 3 GPU Compute (WGSL / `wgpu`) & NVIDIA CUDA `.cu` Emitter for Ahsare v3.0.0.

mod cuda;
mod runner;
mod wgsl;

pub use cuda::emit_cuda_kernel;
pub use runner::run_wgsl_gpu_benchmark;
pub use wgsl::emit_wgsl_shader;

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
}

/// Summary report returned by [`run_wgsl_gpu_benchmark`].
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
    /// Timed GPU compute dispatch latency in microseconds.
    pub elapsed_us: u64,
    /// Cosine similarity between GPU output and exact CPU reference.
    pub cosine_sim_vs_cpu: f64,
    /// Number of `f32` elements returned (`batch * dim`).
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
    fn test_emit_wgsl_shader_valid_and_structural() {
        let src_silu = r#"
            @bare @noalloc @tile(64)
            fn ffn_silu[B, D, H](x: f32[B, D], w1: t158[D, H], w2: t158[H, D]) -> f32[B, D]:
                rms(x) |> w1 +^ silu |> w2
        "#;
        let k_silu = parse_ai_kernel(src_silu).unwrap();
        let wgsl_silu = emit_wgsl_shader(&k_silu);

        assert!(wgsl_silu.contains("@compute @workgroup_size(64)"));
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
        assert!(wgsl_silu.contains("@group(0) @binding(4) var<uniform> params: Params;"));
        assert!(wgsl_silu.contains("silu"));
        assert!(wgsl_silu.contains("inverseSqrt"));

        validate_wgsl(&wgsl_silu).expect("silu WGSL must parse and validate cleanly");

        for act in ["relu", "gelu", "tanh", "sigmoid"] {
            let src = format!(
                "@tile(32) fn ffn_{act}[B, D, H](x: f32[B, D], w1: t158[D, H], w2: t158[H, D]) -> f32[B, D]: rms(x) |> w1 +^ {act} |> w2"
            );
            let k = parse_ai_kernel(&src).unwrap();
            let wgsl = emit_wgsl_shader(&k);
            assert!(wgsl.contains(act), "expected activation `{act}` in WGSL");
            validate_wgsl(&wgsl).unwrap_or_else(|e| {
                panic!("WGSL validation failed for `{act}`: {e}");
            });
        }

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
                    source: wgpu::ShaderSource::Wgsl(wgsl_silu.into()),
                });
            }
        }
    }

    #[test]
    fn test_emit_cuda_kernel_structural_and_no_heap_alloc() {
        let src = r#"
            @bare @noalloc @tile(128)
            fn ffn_bitnet[B, D, H](x: f32[B, D], w1: t158[D, H], w2: t158[H, D]) -> f32[B, D]:
                rms(x) |> w1 +^ silu |> w2
        "#;
        let kernel = parse_ai_kernel(src).unwrap();
        let cu = emit_cuda_kernel(&kernel);

        assert!(cu.contains("extern \"C\" __global__ void ahsare_cuda_ffn_bitnet("));
        assert!(cu.contains("const float* __restrict__ x"));
        assert!(cu.contains("const uint8_t* __restrict__ w1_packed"));
        assert!(cu.contains("const uint8_t* __restrict__ w2_packed"));
        assert!(cu.contains("float* __restrict__ out"));
        assert!(cu.contains("__shared__ float tile_buf[128];"));
        assert!(cu.contains("extern \"C\" void launch_ahsare_cuda_ffn_bitnet("));
        assert!(cu.contains("rsqrtf("));
        assert!(cu.contains("ahsare_add_only_ternary"));
        assert!(!cu.contains("malloc"), "CUDA emitter must not use malloc");
        assert!(!cu.contains("free"), "CUDA emitter must not use free");

        // Test ReLU variant as well.
        let src_relu = "@tile(64) fn ffn_relu[B, D, H](x: f32[B, D], w1: t158[D, H], w2: t158[H, D]) -> f32[B, D]: rms(x) |> w1 +^ relu |> w2";
        let cu_relu = emit_cuda_kernel(&parse_ai_kernel(src_relu).unwrap());
        assert!(cu_relu.contains("__shared__ float tile_buf[64];"));
        assert!(cu_relu.contains("ahsare_activate_relu"));
        assert!(!cu_relu.contains("malloc"));
        assert!(!cu_relu.contains("free"));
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

        match run_wgsl_gpu_benchmark(&w1, &w2, &x, batch) {
            Ok(rep) => {
                eprintln!(
                    "[wgpu GPU benchmark] adapter=\"{}\" backend={} batch={} dim={} hidden={} wgsl_bytes={} elapsed_us={} cosine_sim={:.6} output_len={} checksum={:.6}",
                    rep.adapter_name,
                    rep.backend,
                    rep.batch,
                    rep.dim,
                    rep.hidden,
                    rep.wgsl_bytes,
                    rep.elapsed_us,
                    rep.cosine_sim_vs_cpu,
                    rep.output_len,
                    rep.checksum,
                );
                assert_eq!(rep.batch, batch);
                assert_eq!(rep.dim, dim);
                assert_eq!(rep.hidden, hidden);
                assert_eq!(rep.output_len, batch * dim);
                assert!(rep.wgsl_bytes > 0);
                assert!(rep.checksum.is_finite());
                assert!(
                    rep.cosine_sim_vs_cpu >= 0.999,
                    "cosine_sim_vs_cpu too low: {}",
                    rep.cosine_sim_vs_cpu
                );
            }
            Err(GpuError::NoAdapter) => {
                eprintln!("[wgpu GPU benchmark] skipped gracefully: GpuError::NoAdapter (headless CI)");
            }
            Err(other) => {
                panic!("unexpected GPU benchmark error: {other}");
            }
        }
    }
}
