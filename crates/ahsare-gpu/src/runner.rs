//! Real `wgpu` WebGPU compute execution, packing, and CPU reference verification.

use std::time::Instant;

use ahsare_matrix::{rms_norm_row, silu, BitMat158, RMS_NORM_EPS};
use wgpu::util::DeviceExt;

use crate::wgsl::{PASS1_RMSNORM_W1_SILU_WGSL, PASS2_W2_PROJ_WGSL};
use crate::{GpuError, GpuRunReport};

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

fn cosine_similarity_f64(a: &[f32], b: &[f32]) -> f64 {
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
        return if na == 0.0 && nb == 0.0 { 1.0 } else { 0.0 };
    }
    dot / (na.sqrt() * nb.sqrt())
}

fn compute_cpu_reference(
    w1: &BitMat158,
    w2: &BitMat158,
    x: &[f32],
    batch: usize,
) -> Result<Vec<f32>, GpuError> {
    let dim = w1.rows;
    let hidden = w1.cols;

    let mut x_norm = vec![0.0_f32; batch * dim];
    for b in 0..batch {
        rms_norm_row(
            &x[b * dim..(b + 1) * dim],
            &mut x_norm[b * dim..(b + 1) * dim],
        );
    }

    let mut h = vec![0.0_f32; batch * hidden];
    w1.matmul_add_only(&x_norm, batch, &mut h)
        .map_err(|e| GpuError::DimensionMismatch(e.to_string()))?;
    for v in &mut h {
        *v = silu(*v);
    }

    let mut out = vec![0.0_f32; batch * dim];
    w2.matmul_add_only(&h, batch, &mut out)
        .map_err(|e| GpuError::DimensionMismatch(e.to_string()))?;
    Ok(out)
}

fn create_compute_bgl(device: &wgpu::Device, label: &str) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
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

/// Runs a two-pass real WebGPU (`wgpu`) WGSL compute benchmark for
/// `RMSNorm -> BitMat158(w1) -> SiLU -> BitMat158(w2)` and verifies cosine similarity
/// against the exact CPU reference.
pub fn run_wgsl_gpu_benchmark(
    w1: &BitMat158,
    w2: &BitMat158,
    x: &[f32],
    batch: usize,
) -> Result<GpuRunReport, GpuError> {
    let dim = w1.rows;
    let hidden = w1.cols;

    if dim == 0 || hidden == 0 || batch == 0 {
        return Err(GpuError::DimensionMismatch(format!(
            "batch, dim, and hidden must all be > 0 (got batch={batch}, dim={dim}, hidden={hidden})"
        )));
    }
    if w1.rows != w2.cols || w1.cols != w2.rows {
        return Err(GpuError::DimensionMismatch(format!(
            "w1 ({}x{}) and w2 ({}x{}) must satisfy w1.rows == w2.cols and w1.cols == w2.rows",
            w1.rows, w1.cols, w2.rows, w2.cols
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

    // Validate WGSL shaders statically via naga before creating GPU modules.
    validate_wgsl(PASS1_RMSNORM_W1_SILU_WGSL)?;
    validate_wgsl(PASS2_W2_PROJ_WGSL)?;
    let wgsl_bytes = PASS1_RMSNORM_W1_SILU_WGSL.len() + PASS2_W2_PROJ_WGSL.len();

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
    let w2_words = pack_bitmat_u32(w2);
    let params = GpuParams {
        batch: u32::try_from(batch)
            .map_err(|_| GpuError::DimensionMismatch("batch exceeds u32::MAX".into()))?,
        dim: u32::try_from(dim)
            .map_err(|_| GpuError::DimensionMismatch("dim exceeds u32::MAX".into()))?,
        hidden: u32::try_from(hidden)
            .map_err(|_| GpuError::DimensionMismatch("hidden exceeds u32::MAX".into()))?,
        w1_scale: w1.scale,
        w2_scale: w2.scale,
        eps: RMS_NORM_EPS,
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

    let hidden_byte_len = (batch * hidden * std::mem::size_of::<f32>()) as u64;
    let out_byte_len = (batch * dim * std::mem::size_of::<f32>()) as u64;

    let hidden_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("hidden_buf"),
        size: hidden_byte_len,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    let out_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("out_buf"),
        size: out_byte_len,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let staging_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("staging_buf"),
        size: out_byte_len,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let p1_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("pass1_rmsnorm_w1_act"),
        source: wgpu::ShaderSource::Wgsl(PASS1_RMSNORM_W1_SILU_WGSL.into()),
    });
    let p2_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("pass2_w2_proj"),
        source: wgpu::ShaderSource::Wgsl(PASS2_W2_PROJ_WGSL.into()),
    });

    let p1_bgl = create_compute_bgl(&device, "pass1_bgl");
    let p2_bgl = create_compute_bgl(&device, "pass2_bgl");

    let p1_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("pass1_layout"),
        bind_group_layouts: &[&p1_bgl],
        push_constant_ranges: &[],
    });
    let p2_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("pass2_layout"),
        bind_group_layouts: &[&p2_bgl],
        push_constant_ranges: &[],
    });

    let p1_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("pass1_pipeline"),
        layout: Some(&p1_layout),
        module: &p1_module,
        entry_point: "main",
        compilation_options: Default::default(),
        cache: None,
    });
    let p2_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("pass2_pipeline"),
        layout: Some(&p2_layout),
        module: &p2_module,
        entry_point: "main",
        compilation_options: Default::default(),
        cache: None,
    });

    let p1_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("pass1_bg"),
        layout: &p1_bgl,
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
                resource: hidden_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: params_buf.as_entire_binding(),
            },
        ],
    });
    let p2_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("pass2_bg"),
        layout: &p2_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: hidden_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: w2_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: out_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: params_buf.as_entire_binding(),
            },
        ],
    });

    let wg_x_p1 = hidden.div_ceil(64) as u32;
    let wg_x_p2 = dim.div_ceil(64) as u32;
    let wg_y = batch as u32;

    let dispatch_both = |device: &wgpu::Device, queue: &wgpu::Queue| {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ahsare_compute_encoder"),
        });
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("pass1_rmsnorm_w1_act"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&p1_pipeline);
            cpass.set_bind_group(0, &p1_bg, &[]);
            cpass.dispatch_workgroups(wg_x_p1, wg_y, 1);
        }
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("pass2_w2_proj"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&p2_pipeline);
            cpass.set_bind_group(0, &p2_bg, &[]);
            cpass.dispatch_workgroups(wg_x_p2, wg_y, 1);
        }
        queue.submit(Some(encoder.finish()));
        device.poll(wgpu::Maintain::Wait);
    };

    // Untimed warmup dispatch.
    dispatch_both(&device, &queue);

    // Timed GPU compute dispatch.
    let t0 = Instant::now();
    dispatch_both(&device, &queue);
    let elapsed_us = t0.elapsed().as_micros() as u64;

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

    let cpu_ref = compute_cpu_reference(w1, w2, x, batch)?;
    let cosine_sim_vs_cpu = cosine_similarity_f64(&gpu_out, &cpu_ref);
    let checksum: f64 = gpu_out.iter().map(|&v| v as f64).sum();

    Ok(GpuRunReport {
        adapter_name,
        backend,
        batch,
        dim,
        hidden,
        wgsl_bytes,
        elapsed_us,
        cosine_sim_vs_cpu,
        output_len: gpu_out.len(),
        checksum,
    })
}
