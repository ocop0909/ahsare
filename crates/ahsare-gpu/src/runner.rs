//! Real `wgpu` WebGPU compute execution, packing, statistical benchmarking, and CPU reference verification.

pub(crate) mod dense;

use std::time::Instant;

use ahsare_ai_dsl::{
    compute_error_metrics, eval_ir_reference, parse_ai_kernel, AiKernel, AHSARE_FFN_V2,
};
use ahsare_matrix::BitMat158;
use wgpu::util::DeviceExt;

use crate::wgsl::{emit_wgsl_shader, inspect_kernel_pipeline, wgsl_dispatch_plan};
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
    p95_us: u64,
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

    let pct_idx = |pct: usize| -> usize { ((n * pct).div_ceil(100)).saturating_sub(1).min(n - 1) };

    let min_us = sorted[0];
    let max_us = sorted[n - 1];
    let p50_us = sorted[pct_idx(50)];
    let p90_us = sorted[pct_idx(90)];
    let p95_us = sorted[pct_idx(95)];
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
        p95_us,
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
            storage_entry(6, false), // row_scale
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

/// Runs `f` inside validation and out-of-memory error scopes so that a rejected buffer,
/// pipeline, or dispatch surfaces as [`GpuError::DeviceError`] instead of aborting the process
/// through wgpu's default uncaptured-error handler.
fn guarded<T>(device: &wgpu::Device, what: &str, f: impl FnOnce() -> T) -> Result<T, GpuError> {
    device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let value = f();
    let validation = pollster::block_on(device.pop_error_scope());
    let out_of_memory = pollster::block_on(device.pop_error_scope());
    match validation.or(out_of_memory) {
        Some(err) => Err(GpuError::DeviceError(format!("{what}: {err}"))),
        None => Ok(value),
    }
}

fn byte_len_of<T>(elems: usize, what: &str) -> Result<u64, GpuError> {
    elems
        .checked_mul(std::mem::size_of::<T>())
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or_else(|| GpuError::DimensionMismatch(format!("{what} byte length overflow")))
}

/// Rejects buffers and dispatches the device cannot honour before anything is allocated.
pub(crate) fn check_device_limits(
    limits: &wgpu::Limits,
    buffers: &[(&str, u64)],
    dispatches: &[(&str, u32)],
) -> Result<(), GpuError> {
    let max_binding = u64::from(limits.max_storage_buffer_binding_size);
    let max_buffer = limits.max_buffer_size.min(max_binding);
    for &(name, bytes) in buffers {
        if bytes > max_buffer {
            return Err(GpuError::ResourceLimit(format!(
                "{name} needs {bytes} bytes but the device allows at most {max_buffer} bytes per storage buffer"
            )));
        }
    }
    let max_groups = limits.max_compute_workgroups_per_dimension;
    for &(name, groups) in dispatches {
        if groups > max_groups {
            return Err(GpuError::ResourceLimit(format!(
                "{name} needs {groups} workgroups but the device allows at most {max_groups} per dimension"
            )));
        }
    }
    Ok(())
}

pub(crate) fn request_adapter(instance: &wgpu::Instance) -> Result<wgpu::Adapter, GpuError> {
    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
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
    .ok_or(GpuError::NoAdapter)
}

/// Requests a device with GPU timestamp queries when the adapter offers them and with the
/// adapter's real storage-buffer ceilings instead of the conservative WebGPU defaults.
fn request_device(adapter: &wgpu::Adapter) -> Result<(wgpu::Device, wgpu::Queue, bool), GpuError> {
    let has_timestamps = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    let adapter_limits = adapter.limits();
    let raised_limits = wgpu::Limits {
        max_storage_buffer_binding_size: adapter_limits.max_storage_buffer_binding_size,
        max_buffer_size: adapter_limits.max_buffer_size,
        ..wgpu::Limits::default()
    };
    let required_features = if has_timestamps {
        wgpu::Features::TIMESTAMP_QUERY
    } else {
        wgpu::Features::empty()
    };

    let mut last_err = String::new();
    for required_limits in [raised_limits, adapter_limits] {
        let descriptor = wgpu::DeviceDescriptor {
            label: Some("ahsare_gpu_device"),
            required_features,
            required_limits,
            ..Default::default()
        };
        match pollster::block_on(adapter.request_device(&descriptor, None)) {
            Ok((device, queue)) => return Ok((device, queue, has_timestamps)),
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(GpuError::DeviceCreation(last_err))
}

fn read_buffer_blocking(device: &wgpu::Device, buffer: &wgpu::Buffer) -> Result<Vec<u8>, GpuError> {
    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    device.poll(wgpu::Maintain::Wait);
    rx.recv()
        .map_err(|e| GpuError::BufferReadback(e.to_string()))?
        .map_err(|e| GpuError::BufferReadback(e.to_string()))?;
    let bytes = slice.get_mapped_range().to_vec();
    buffer.unmap();
    Ok(bytes)
}

/// Compiles and runs the exact WGSL shader emitted by [`emit_wgsl_shader`] for `kernel`
/// on a real `wgpu` device, performs 20 warmup + 50 timed dispatches, and verifies
/// full numerical error metrics against [`eval_ir_reference`].
///
/// Timing scope: `p50_us` and friends are host wall-clock per dispatch (command encoding,
/// submission, and waiting for the GPU to finish). Buffer upload, shader compilation, and
/// result readback are excluded and reported separately. When the adapter supports
/// timestamp queries, `gpu_time_*` report the on-device execution time of the same passes.
pub fn run_kernel_wgsl_benchmark(
    kernel: &AiKernel,
    w1: &BitMat158,
    w2: Option<&BitMat158>,
    x: &[f32],
    batch: usize,
) -> Result<GpuRunReport, GpuError> {
    run_kernel_with_policy(kernel, w1, w2, x, batch, false)
}

fn run_kernel_with_policy(
    kernel: &AiKernel,
    w1: &BitMat158,
    w2: Option<&BitMat158>,
    x: &[f32],
    batch: usize,
    require_gpu: bool,
) -> Result<GpuRunReport, GpuError> {
    let (ir, plan) = inspect_kernel_pipeline(kernel)?;

    let dim = w1.rows;
    let hidden = w1.cols;

    if dim == 0 || hidden == 0 || batch == 0 {
        return Err(GpuError::DimensionMismatch(format!(
            "batch, dim, and hidden must all be > 0 (got batch={batch}, dim={dim}, hidden={hidden})"
        )));
    }
    ir.check_concrete_dims(batch, dim, hidden)
        .map_err(|e| GpuError::DimensionMismatch(e.to_string()))?;
    w1.validate()
        .map_err(|e| GpuError::DimensionMismatch(format!("w1: {e}")))?;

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
            m2.validate()
                .map_err(|e| GpuError::DimensionMismatch(format!("w2: {e}")))?;
            Some(m2)
        }
        other => {
            return Err(GpuError::UnsupportedPipeline(format!(
                "unsupported projection count {other}"
            )));
        }
    };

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

    // Every size is derived with checked arithmetic before any GPU resource exists.
    let out_cols = ir.output_cols(dim, hidden);
    let out_elems = batch
        .checked_mul(out_cols)
        .ok_or_else(|| GpuError::DimensionMismatch("output element count overflow".into()))?;
    let out_byte_len = byte_len_of::<f32>(out_elems, "output buffer")?;
    let hidden_byte_len = if plan.projection_count == 2 {
        let hidden_elems = batch.checked_mul(hidden).ok_or_else(|| {
            GpuError::DimensionMismatch("hidden activation element count overflow".into())
        })?;
        byte_len_of::<f32>(hidden_elems, "hidden buffer")?
    } else {
        4u64
    };
    let row_scale_byte_len = byte_len_of::<f32>(batch, "row scale buffer")?;
    let x_byte_len = byte_len_of::<f32>(x.len(), "input buffer")?;
    let w1_word_count = dim
        .checked_mul(hidden.div_ceil(16))
        .ok_or_else(|| GpuError::DimensionMismatch("w1 packed word count overflow".into()))?;
    let w2_word_count = if plan.projection_count == 2 {
        hidden
            .checked_mul(dim.div_ceil(16))
            .ok_or_else(|| GpuError::DimensionMismatch("w2 packed word count overflow".into()))?
    } else {
        1
    };

    let steps = wgsl_dispatch_plan(&plan);
    let mut step_groups = Vec::with_capacity(steps.len());
    for step in &steps {
        let groups = step
            .workgroups
            .resolve(batch, dim, hidden)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| {
                GpuError::DimensionMismatch(format!(
                    "{} workgroup count exceeds u32::MAX",
                    step.entry_point
                ))
            })?;
        step_groups.push(groups);
    }

    // Emit and statically validate the exact WGSL shader executed on the GPU.
    let wgsl_src = emit_wgsl_shader(kernel)?;
    validate_wgsl(&wgsl_src)?;
    let wgsl_bytes = wgsl_src.len();

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::default());
    let adapter = request_adapter(&instance)?;
    let adapter_info = adapter.get_info();
    check_device_type(adapter_info.device_type, require_gpu, &adapter_info.name)?;
    let adapter_name = adapter_info.name.clone();
    let adapter_type = format!("{:?}", adapter_info.device_type);
    let backend = format!("{:?}", adapter_info.backend);

    let (device, queue, has_timestamps) = request_device(&adapter)?;

    let dispatch_limits: Vec<(&str, u32)> = steps
        .iter()
        .zip(&step_groups)
        .map(|(step, &groups)| (step.entry_point, groups))
        .collect();
    check_device_limits(
        &device.limits(),
        &[
            ("input buffer x", x_byte_len),
            (
                "packed weight buffer w1",
                byte_len_of::<u32>(w1_word_count, "w1 buffer")?,
            ),
            (
                "packed weight buffer w2",
                byte_len_of::<u32>(w2_word_count, "w2 buffer")?,
            ),
            ("output buffer", out_byte_len),
            ("hidden activation buffer", hidden_byte_len),
        ],
        &dispatch_limits,
    )?;

    let w1_words = pack_bitmat_u32(w1);
    let w2_words = w2_ref.map_or_else(|| vec![0u32; 1], pack_bitmat_u32);

    let upload_start = Instant::now();
    let (x_buf, w1_buf, w2_buf, params_buf, out_buf, hidden_buf, row_scale_buf, staging_buf) =
        guarded(&device, "buffer creation", || {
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
            let row_scale_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("row_scale_buf"),
                size: row_scale_byte_len,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            let staging_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("staging_buf"),
                size: out_byte_len,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            (
                x_buf,
                w1_buf,
                w2_buf,
                params_buf,
                out_buf,
                hidden_buf,
                row_scale_buf,
                staging_buf,
            )
        })?;
    queue.submit(None);
    device.poll(wgpu::Maintain::Wait);
    let upload_us = upload_start.elapsed().as_micros() as u64;

    let compile_start = Instant::now();
    let (bg, pipelines) = guarded(&device, "shader and pipeline creation", || {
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
        let buffers = [
            &x_buf,
            &w1_buf,
            &w2_buf,
            &out_buf,
            &hidden_buf,
            &params_buf,
            &row_scale_buf,
        ];
        let entries: Vec<wgpu::BindGroupEntry<'_>> = buffers
            .iter()
            .enumerate()
            .map(|(binding, buf)| wgpu::BindGroupEntry {
                binding: binding as u32,
                resource: buf.as_entire_binding(),
            })
            .collect();
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ahsare_unified_bg"),
            layout: &bgl,
            entries: &entries,
        });
        let pipelines: Vec<wgpu::ComputePipeline> = steps
            .iter()
            .map(|step| create_entry_pipeline(&device, &layout, &shader_module, step.entry_point))
            .collect();
        (bg, pipelines)
    })?;
    let shader_compile_us = compile_start.elapsed().as_micros() as u64;

    // Optional on-device timing: one timestamp before the first pass, one after the last.
    let timestamp_resources = if has_timestamps {
        Some(guarded(&device, "timestamp query creation", || {
            let query_set = device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("ahsare_timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            });
            let resolve_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("timestamp_resolve_buf"),
                size: 16,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let read_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("timestamp_read_buf"),
                size: 16,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            (query_set, resolve_buf, read_buf)
        })?)
    } else {
        None
    };

    let last_step = steps.len() - 1;
    let dispatch_kernel = |with_timestamps: bool| {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ahsare_compute_encoder"),
        });
        let ts = timestamp_resources.as_ref().filter(|_| with_timestamps);
        for (idx, (step, pipeline)) in steps.iter().zip(&pipelines).enumerate() {
            let timestamp_writes = ts.and_then(|(query_set, _, _)| {
                let begin = (idx == 0).then_some(0);
                let end = (idx == last_step).then_some(1);
                (begin.is_some() || end.is_some()).then_some(wgpu::ComputePassTimestampWrites {
                    query_set,
                    beginning_of_pass_write_index: begin,
                    end_of_pass_write_index: end,
                })
            });
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(step.entry_point),
                timestamp_writes,
            });
            cpass.set_pipeline(pipeline);
            cpass.set_bind_group(0, &bg, &[]);
            cpass.dispatch_workgroups(step_groups[idx], 1, 1);
        }
        if let Some((query_set, resolve_buf, read_buf)) = ts {
            encoder.resolve_query_set(query_set, 0..2, resolve_buf, 0);
            encoder.copy_buffer_to_buffer(resolve_buf, 0, read_buf, 0, 16);
        }
        queue.submit(Some(encoder.finish()));
        device.poll(wgpu::Maintain::Wait);
    };

    // The first dispatch runs inside error scopes: a shader/dispatch the driver rejects is
    // reported as an error instead of producing timings for work that never ran.
    guarded(&device, "compute dispatch", || dispatch_kernel(false))?;
    for _ in 1..WARMUP_ITERS {
        dispatch_kernel(false);
    }

    let mut samples_us = Vec::with_capacity(TIMED_ITERS);
    for _ in 0..TIMED_ITERS {
        let t0 = Instant::now();
        dispatch_kernel(false);
        samples_us.push(t0.elapsed().as_micros() as u64);
    }
    let stats = compute_latency_stats(&samples_us);

    // Separate timestamp-query iterations keep the host timings above free of query overhead.
    let mut gpu_samples_ns: Vec<u64> = Vec::new();
    if let Some((_, _, read_buf)) = timestamp_resources.as_ref() {
        let period_ns = f64::from(queue.get_timestamp_period());
        guarded(&device, "timestamp query dispatch", || {
            dispatch_kernel(true)
        })?;
        read_buffer_blocking(&device, read_buf)?;
        for _ in 0..TIMED_ITERS {
            dispatch_kernel(true);
            let raw = read_buffer_blocking(&device, read_buf)?;
            let begin = u64::from_le_bytes(raw[0..8].try_into().expect("8 bytes"));
            let end = u64::from_le_bytes(raw[8..16].try_into().expect("8 bytes"));
            if end >= begin {
                gpu_samples_ns.push(((end - begin) as f64 * period_ns).round() as u64);
            }
        }
    }
    let gpu_stats = (!gpu_samples_ns.is_empty()).then(|| compute_latency_stats(&gpu_samples_ns));

    // Copy output buffer to staging buffer for host readback.
    let readback_start = Instant::now();
    guarded(&device, "output readback copy", || {
        let mut copy_encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("staging_copy_encoder"),
        });
        copy_encoder.copy_buffer_to_buffer(&out_buf, 0, &staging_buf, 0, out_byte_len);
        queue.submit(Some(copy_encoder.finish()));
        device.poll(wgpu::Maintain::Wait);
    })?;
    let raw_out = read_buffer_blocking(&device, &staging_buf)?;
    let readback_us = readback_start.elapsed().as_micros() as u64;
    // Decode by value: the mapped bytes carry no f32 alignment guarantee.
    if raw_out.len() % 4 != 0 {
        return Err(GpuError::BufferReadback(format!(
            "output readback returned {} bytes, which is not a whole number of f32 values",
            raw_out.len()
        )));
    }
    let gpu_out: Vec<f32> = raw_out
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect();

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

    if gpu_out.len() != cpu_ref.len() {
        return Err(GpuError::BufferReadback(format!(
            "GPU returned {} elements but the reference produced {}",
            gpu_out.len(),
            cpu_ref.len()
        )));
    }
    let metrics = compute_error_metrics(&gpu_out, &cpu_ref);
    let checksum: f64 = gpu_out.iter().map(|&v| f64::from(v)).sum();
    let ns_to_us = |ns: u64| ns as f64 / 1000.0;

    Ok(GpuRunReport {
        adapter_name,
        adapter_type,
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
        p95_us: stats.p95_us,
        p99_us: stats.p99_us,
        min_us: stats.min_us,
        max_us: stats.max_us,
        mean_us: stats.mean_us,
        std_dev_us: stats.std_dev_us,
        compute_passes: steps.len(),
        upload_us,
        shader_compile_us,
        readback_us,
        gpu_time_min_us: gpu_stats.map(|g| ns_to_us(g.min_us)),
        gpu_time_p50_us: gpu_stats.map(|g| ns_to_us(g.p50_us)),
        gpu_time_p99_us: gpu_stats.map(|g| ns_to_us(g.p99_us)),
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
    run_wgsl_gpu_benchmark_with_policy(w1, w2, x, batch, false)
}

/// In strict mode only a driver-reported integrated or discrete GPU can run
/// the workload. Reject other adapters before requesting a device or queue.
pub fn run_wgsl_gpu_benchmark_with_policy(
    w1: &BitMat158,
    w2: &BitMat158,
    x: &[f32],
    batch: usize,
    require_gpu: bool,
) -> Result<GpuRunReport, GpuError> {
    let kernel =
        parse_ai_kernel(AHSARE_FFN_V2).map_err(|e| GpuError::UnsupportedPipeline(e.to_string()))?;
    run_kernel_with_policy(&kernel, w1, Some(w2), x, batch, require_gpu)
}

fn check_device_type(kind: wgpu::DeviceType, strict: bool, name: &str) -> Result<(), GpuError> {
    use wgpu::DeviceType::{DiscreteGpu, IntegratedGpu};
    if strict && !matches!(kind, IntegratedGpu | DiscreteGpu) {
        return Err(GpuError::DeviceError(format!(
            "E_DEVICE_UNAVAILABLE requested hardware GPU, found {name} ({kind:?})"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod device_tests {
    use super::check_device_type;
    use wgpu::DeviceType::{Cpu, DiscreteGpu, IntegratedGpu, Other, VirtualGpu};

    #[test]
    fn hardware_requirement_is_checked_before_dispatch() {
        for kind in [Cpu, VirtualGpu, Other] {
            check_device_type(kind, false, "test").unwrap();
            let err = check_device_type(kind, true, "test").unwrap_err();
            assert!(err.to_string().contains("E_DEVICE_UNAVAILABLE"));
        }
        for kind in [IntegratedGpu, DiscreteGpu] {
            check_device_type(kind, true, "test").unwrap();
        }
    }
}
