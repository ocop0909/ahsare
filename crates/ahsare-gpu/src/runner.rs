//! Real `wgpu` WebGPU compute execution, packing, statistical benchmarking, and CPU reference verification.

use std::time::Instant;

use ahsare_ai_dsl::{
    compute_error_metrics, eval_ir_reference, parse_ai_kernel, Activation, AiKernel, AHSARE_FFN_V2,
};
use ahsare_matrix::BitMat158;
use wgpu::util::DeviceExt;

use crate::wgsl::{emit_wgsl_shader, inspect_kernel_pipeline};
use crate::{GpuError, GpuRunReport};

const WARMUP_ITERS: usize = 20;
const TIMED_ITERS: usize = 50;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuParams {
    batch: u32,
    dim: u32,
    hidden: u32,
    w1_scale: f32,
    w2_scale: f32,
    eps: f32,
}

#[derive(Debug, Clone, Copy)]
struct LatencyStats {
    min_us: u64,
    p50_us: u64,
    p90_us: u64,
    p99_us: u64,
    max_us: u64,
    mean_us: f64,
    std_dev_us: f64,
}

fn compute_latency_stats(samples: &[u64]) -> LatencyStats {
    debug_assert!(!samples.is_empty());
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();

    let pct_idx = |pct: usize| -> usize {
        ((n * pct).div_ceil(100))
            .saturating_sub(1)
            .min(n - 1)
    };

    let min_us = sorted[0];
    let max_us = sorted[n - 1];
    let p50_us = sorted[pct_idx(50)];
    let p90_us = sorted[pct_idx(90)];
    let p99_us = sorted[pct_idx(99)];

    let sum: f64 = sorted.iter().map(|&v| v as f64).sum();
    let mean_us = sum / (n as f64);
    let var = sorted
        .iter()
        .map(|&v| {
            let d = (v as f64) - mean_us;
            d * d
        })
        .sum::<f64>()
        / (n as f64);
    let std_dev_us = var.sqrt();

    LatencyStats {
        min_us,
        p50_us,
        p90_us,
        p99_us,
        max_us,
        mean_us,
        std_dev_us,
    }
}

/// Parses and validates a WGSL shader string using `wgpu::naga`.
pub(crate) fn validate_wgsl(src: &str) -> Result<(), GpuError> {
    let module = wgpu::naga::front::wgsl::parse_str(src)
        .map_err(|e| GpuError::ShaderValidation(e.emit_to_string(src)))?;

    let mut validator = wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::empty(),
    );
    validator
        .validate(&module)
        .map_err(|e| GpuError::ShaderValidation(e.emit_to_string(src)))?;
    Ok(())
}

/// Packs a [`BitMat158`] into GPU-friendly `u32` words: 16 ternary 2-bit weights per `u32`,
/// row-major `[row * row_words + (col >> 4)]`, shift `(col & 15) * 2`, using `w.get(r, c)`.
pub(crate) fn pack_bitmat_u32(w: &BitMat158) -> Vec<u32> {
    let row_words = w.cols.div_ceil(16);
    let mut words = vec![0u32; w.rows * row_words];
    for r in 0..w.rows {
        for c in 0..w.cols {
            let code: u32 = match w.get(r, c) {
                1 => 0b01,
                -1 => 0b10,
                _ => 0b00,
            };
            let word_idx = r * row_words + (c >> 4);
            let shift = (c & 15) * 2;
            words[word_idx] |= code << shift;
        }
    }
    words
}

fn unpack_bitmat_f32(w: &BitMat158) -> Vec<f32> {
    let mut dense = Vec::with_capacity(w.rows * w.cols);
    for r in 0..w.rows {
        for c in 0..w.cols {
            dense.push(f32::from(w.get(r, c)) * w.scale);
        }
    }
    dense
}

fn create_unified_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let storage_entry = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };

    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("ahsare_unified_bgl"),
        entries: &[
            storage_entry(0, true),  // x
            storage_entry(1, true),  // w1_packed
            storage_entry(2, true),  // w2_packed
            storage_entry(3, false), // out
            storage_entry(4, false), // hidden_buf
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    })
}

fn create_entry_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry_point: &str,
) -> wgpu::ComputePipeline {
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry_point),
        layout: Some(layout),
        module,
        entry_point,
        compilation_options: Default::default(),
        cache: None,
    })
}

/// Compiles and runs the exact WGSL shader emitted by [`emit_wgsl_shader`] for `kernel`
/// on a real `wgpu` device, performs 20 warmup + 50 timed dispatches, and verifies
/// full numerical error metrics against [`eval_ir_reference`].
pub fn run_kernel_wgsl_benchmark(
    kernel: &AiKernel,
    w1: &BitMat158,
    w2: Option<&BitMat158>,
    x: &[f32],
    batch: usize,
) -> Result<GpuRunReport, GpuError> {
    let (ir, plan) = inspect_kernel_pipeline(kernel)?;

    let dim = w1.rows;
    let hidden = w1.cols;

    if dim == 0 || hidden == 0 || batch == 0 {
        return Err(GpuError::DimensionMismatch(format!(
            "batch, dim, and hidden must all be > 0 (got batch={batch}, dim={dim}, hidden={hidden})"
        )));
    }

    let expected_x = batch
        .checked_mul(dim)
        .ok_or_else(|| GpuError::DimensionMismatch("batch * dim overflow".into()))?;
    if x.len() != expected_x {
        return Err(GpuError::DimensionMismatch(format!(
            "x.len() == {} != batch * dim ({expected_x})",
            x.len()
        )));
    }

    let w2_ref = match plan.projection_count {
        1 => {
            if w2.is_some() {
                return Err(GpuError::DimensionMismatch(
                    "1-projection kernel does not accept a second weight matrix w2".into(),
                ));
            }
            None
        }
        2 => {
            let m2 = w2.ok_or_else(|| {
                GpuError::DimensionMismatch("2-projection kernel requires weight matrix w2".into())
            })?;
            if w1.rows != m2.cols || w1.cols != m2.rows {
                return Err(GpuError::DimensionMismatch(format!(
                    "w1 ({}x{}) and w2 ({}x{}) must satisfy w1.rows == w2.cols and w1.cols == w2.rows",
                    w1.rows, w1.cols, m2.rows, m2.cols
                )));
            }
            Some(m2)
        }
        other => {
            return Err(GpuError::UnsupportedPipeline(format!(
                "unsupported projection count {other}"
            )));
        }
    };

    // Emit and statically validate the exact WGSL shader executed on the GPU.
    let wgsl_src = emit_wgsl_shader(kernel)?;
    validate_wgsl(&wgsl_src)?;
    let wgsl_bytes = wgsl_src.len();

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::default());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))
    .or_else(|| {
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: true,
        }))
    })
    .ok_or(GpuError::NoAdapter)?;

    let adapter_info = adapter.get_info();
    let adapter_name = adapter_info.name.clone();
    let backend = format!("{:?}", adapter_info.backend);

    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))
            .map_err(|e| GpuError::DeviceCreation(e.to_string()))?;

    let w1_words = pack_bitmat_u32(w1);
    let w2_words = w2_ref.map_or_else(|| vec![0u32; 1], pack_bitmat_u32);
    let params = GpuParams {
        batch: u32::try_from(batch)
            .map_err(|_| GpuError::DimensionMismatch("batch exceeds u32::MAX".into()))?,
        dim: u32::try_from(dim)
            .map_err(|_| GpuError::DimensionMismatch("dim exceeds u32::MAX".into()))?,
        hidden: u32::try_from(hidden)
            .map_err(|_| GpuError::DimensionMismatch("hidden exceeds u32::MAX".into()))?,
        w1_scale: w1.scale,
        w2_scale: w2_ref.map_or(1.0, |m| m.scale),
        eps: plan.rms_eps,
    };

    let x_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("x_buf"),
        contents: bytemuck::cast_slice(x),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let w1_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("w1_packed_buf"),
        contents: bytemuck::cast_slice(&w1_words),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let w2_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("w2_packed_buf"),
        contents: bytemuck::cast_slice(&w2_words),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("params_buf"),
        contents: bytemuck::bytes_of(&params),
        usage: wgpu::BufferUsages::UNIFORM,
    });

    let out_cols = if plan.projection_count == 1 {
        hidden
    } else {
        dim
    };
    let out_elems = batch
        .checked_mul(out_cols)
        .ok_or_else(|| GpuError::DimensionMismatch("output element count overflow".into()))?;
    let out_byte_len = (out_elems * std::mem::size_of::<f32>()) as u64;
    let hidden_byte_len = if plan.projection_count == 2 {
        (batch * hidden * std::mem::size_of::<f32>()) as u64
    } else {
        4u64
    };

    let out_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("out_buf"),
        size: out_byte_len,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let hidden_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("hidden_buf"),
        size: hidden_byte_len,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    let staging_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("staging_buf"),
        size: out_byte_len,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let shader_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ahsare_emitted_wgsl"),
        source: wgpu::ShaderSource::Wgsl(wgsl_src.into()),
    });

    let bgl = create_unified_bgl(&device);
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("ahsare_unified_layout"),
        bind_group_layouts: &[&bgl],
        push_constant_ranges: &[],
    });
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ahsare_unified_bg"),
        layout: &bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: x_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: w1_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: w2_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: out_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: hidden_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: params_buf.as_entire_binding(),
            },
        ],
    });

    let pass1_w1_pipe = create_entry_pipeline(&device, &layout, &shader_module, "pass1_w1");
    let pass1_softmax_pipe = (plan.act1 == Activation::Softmax)
        .then(|| create_entry_pipeline(&device, &layout, &shader_module, "pass1_softmax"));
    let pass2_w2_pipe = (plan.projection_count == 2)
        .then(|| create_entry_pipeline(&device, &layout, &shader_module, "pass2_w2"));
    let pass2_softmax_pipe = (plan.projection_count == 2 && plan.act2 == Activation::Softmax)
        .then(|| create_entry_pipeline(&device, &layout, &shader_module, "pass2_softmax"));

    let wg_p1 = u32::try_from((batch * hidden).div_ceil(64))
        .map_err(|_| GpuError::DimensionMismatch("pass1 workgroup count exceeds u32::MAX".into()))?;
    let wg_p2 = u32::try_from((batch * dim).div_ceil(64))
        .map_err(|_| GpuError::DimensionMismatch("pass2 workgroup count exceeds u32::MAX".into()))?;
    let wg_batch = u32::try_from(batch)
        .map_err(|_| GpuError::DimensionMismatch("batch exceeds u32::MAX".into()))?;

    let dispatch_kernel = || {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ahsare_compute_encoder"),
        });
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("pass1_w1"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&pass1_w1_pipe);
            cpass.set_bind_group(0, &bg, &[]);
            cpass.dispatch_workgroups(wg_p1, 1, 1);
        }
        if let Some(ref sm_pipe) = pass1_softmax_pipe {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("pass1_softmax"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(sm_pipe);
            cpass.set_bind_group(0, &bg, &[]);
            cpass.dispatch_workgroups(wg_batch, 1, 1);
        }
        if let Some(ref p2_pipe) = pass2_w2_pipe {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("pass2_w2"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(p2_pipe);
            cpass.set_bind_group(0, &bg, &[]);
            cpass.dispatch_workgroups(wg_p2, 1, 1);
        }
        if let Some(ref sm2_pipe) = pass2_softmax_pipe {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("pass2_softmax"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(sm2_pipe);
            cpass.set_bind_group(0, &bg, &[]);
            cpass.dispatch_workgroups(wg_batch, 1, 1);
        }
        queue.submit(Some(encoder.finish()));
        device.poll(wgpu::Maintain::Wait);
    };

    for _ in 0..WARMUP_ITERS {
        dispatch_kernel();
    }

    let mut samples_us = Vec::with_capacity(TIMED_ITERS);
    for _ in 0..TIMED_ITERS {
        let t0 = Instant::now();
        dispatch_kernel();
        samples_us.push(t0.elapsed().as_micros() as u64);
    }
    let stats = compute_latency_stats(&samples_us);

    // Copy output buffer to staging buffer for host readback.
    let mut copy_encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("staging_copy_encoder"),
    });
    copy_encoder.copy_buffer_to_buffer(&out_buf, 0, &staging_buf, 0, out_byte_len);
    queue.submit(Some(copy_encoder.finish()));
    device.poll(wgpu::Maintain::Wait);

    let slice = staging_buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    device.poll(wgpu::Maintain::Wait);
    rx.recv()
        .map_err(|e| GpuError::BufferReadback(e.to_string()))?
        .map_err(|e| GpuError::BufferReadback(e.to_string()))?;

    let mapped = slice.get_mapped_range();
    let gpu_out: Vec<f32> = bytemuck::cast_slice(&mapped).to_vec();
    drop(mapped);
    staging_buf.unmap();

    let w1_unpacked = unpack_bitmat_f32(w1);
    let w2_unpacked = w2_ref.map(unpack_bitmat_f32);
    let cpu_ref = eval_ir_reference(
        &ir,
        x,
        batch,
        dim,
        hidden,
        &w1_unpacked,
        w2_unpacked.as_deref(),
    )
    .map_err(|e| GpuError::UnsupportedPipeline(e.to_string()))?;

    let metrics = compute_error_metrics(&gpu_out, &cpu_ref);
    let checksum: f64 = gpu_out.iter().map(|&v| f64::from(v)).sum();

    Ok(GpuRunReport {
        adapter_name,
        backend,
        batch,
        dim,
        hidden,
        wgsl_bytes,
        elapsed_us: stats.p50_us,
        warmup_iters: WARMUP_ITERS,
        timed_iters: TIMED_ITERS,
        p50_us: stats.p50_us,
        p90_us: stats.p90_us,
        p99_us: stats.p99_us,
        min_us: stats.min_us,
        max_us: stats.max_us,
        mean_us: stats.mean_us,
        std_dev_us: stats.std_dev_us,
        cosine_sim_vs_cpu: metrics.cosine_sim,
        mae: metrics.mae,
        rmse: metrics.rmse,
        max_abs_err: metrics.max_abs_err,
        rel_l2_err: metrics.rel_l2_err,
        nan_count: metrics.nan_count,
        inf_count: metrics.inf_count,
        output_len: gpu_out.len(),
        checksum,
    })
}

/// Runs a two-pass real WebGPU (`wgpu`) WGSL compute benchmark for [`AHSARE_FFN_V2`]
/// (`RMSNorm -> BitMat158(w1) -> SiLU -> BitMat158(w2)`) using [`run_kernel_wgsl_benchmark`].
pub fn run_wgsl_gpu_benchmark(
    w1: &BitMat158,
    w2: &BitMat158,
    x: &[f32],
    batch: usize,
) -> Result<GpuRunReport, GpuError> {
    let kernel = parse_ai_kernel(AHSARE_FFN_V2)
        .map_err(|e| GpuError::UnsupportedPipeline(e.to_string()))?;
    run_kernel_wgsl_benchmark(&kernel, w1, Some(w2), x, batch)
}
