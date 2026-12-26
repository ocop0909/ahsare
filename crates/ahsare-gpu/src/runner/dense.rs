//! Dense floating-point products for the interpreter. Each call transfers
//! inputs and returns a host result. Device and pipeline live across calls.
use super::{
    byte_len_of, check_device_limits, check_device_type, guarded, read_buffer_blocking,
    request_adapter, request_device, validate_wgsl,
};
use crate::GpuError;
use wgpu::util::DeviceExt;

const SOURCE: &str = include_str!("dense.wgsl");

/// A hardware-only f32 matrix multiplication session.
pub struct DenseSession {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    /// Adapter name, device class and graphics backend as reported by wgpu.
    pub adapter: String,
}

fn elements(x: usize, y: usize) -> Result<usize, GpuError> {
    x.checked_mul(y)
        .filter(|&n| n > 0 && n <= u32::MAX as usize)
        .ok_or_else(|| GpuError::DimensionMismatch("dense shape outside u32 range".into()))
}

impl DenseSession {
    /// Refuse software, virtual or unclassified adapters before dispatch.
    pub fn new() -> Result<Self, GpuError> {
        validate_wgsl(SOURCE)?;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::default());
        let adapter = request_adapter(&instance)?;
        let info = adapter.get_info();
        check_device_type(info.device_type, true, &info.name)?;
        let (device, queue, _) = request_device(&adapter)?;
        let pipeline = guarded(&device, "dense matrix pipeline", || {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("matrix product"),
                source: wgpu::ShaderSource::Wgsl(SOURCE.into()),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("matrix product"),
                layout: None,
                module: &module,
                entry_point: "mm",
                compilation_options: Default::default(),
                cache: None,
            })
        })?;
        Ok(Self {
            device,
            queue,
            pipeline,
            adapter: format!("{} {:?} {:?}", info.name, info.device_type, info.backend),
        })
    }

    /// Compute one rectangular product. Exclusive access keeps device error
    /// scopes paired even if evaluations are running in parallel.
    pub fn multiply(
        &mut self,
        a: &[f32],
        b: &[f32],
        [m, k, n]: [usize; 3],
    ) -> Result<Vec<f32>, GpuError> {
        if elements(m, k)? != a.len() || elements(k, n)? != b.len() {
            return Err(GpuError::DimensionMismatch("dense input length".into()));
        }
        let length = elements(m, n)?;
        let bytes = byte_len_of::<f32>(length, "dense result")?;
        let gx = n.div_ceil(8) as u32;
        let gy = m.div_ceil(8) as u32;
        let device = &self.device;
        check_device_limits(
            &device.limits(),
            &[
                ("left", byte_len_of::<f32>(a.len(), "left")?),
                ("right", byte_len_of::<f32>(b.len(), "right")?),
                ("product", bytes),
            ],
            &[("columns", gx), ("rows", gy)],
        )?;
        let staging = guarded(device, "dense dispatch", || {
            use wgpu::BufferUsages as Usage;
            let upload = |contents: &[u8], usage| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents,
                    usage,
                })
            };
            let left = upload(bytemuck::cast_slice(a), Usage::STORAGE);
            let right = upload(bytemuck::cast_slice(b), Usage::STORAGE);
            let shape = [m as u32, k as u32, n as u32, 0];
            let dims = upload(bytemuck::cast_slice(&shape), Usage::UNIFORM);
            let buffer = |usage| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: bytes,
                    usage,
                    mapped_at_creation: false,
                })
            };
            let result = buffer(Usage::STORAGE | Usage::COPY_SRC);
            let staging = buffer(Usage::MAP_READ | Usage::COPY_DST);
            let entries: Vec<_> = [&left, &right, &result, &dims]
                .into_iter()
                .enumerate()
                .map(|(i, buf)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: buf.as_entire_binding(),
                })
                .collect();
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(gx, gy, 1);
            }
            encoder.copy_buffer_to_buffer(&result, 0, &staging, 0, bytes);
            self.queue.submit(Some(encoder.finish()));
            staging
        })?;
        let data = read_buffer_blocking(device, &staging)?;
        let values: Vec<f32> = data
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(f32::from_ne_bytes)
            .collect();
        if values.len() != length || !values.iter().all(|v| v.is_finite()) {
            return Err(GpuError::BufferReadback("invalid dense output".into()));
        }
        Ok(values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangular_shader_and_index_limits() {
        validate_wgsl(SOURCE).unwrap();
        assert_eq!(elements(13, 17).unwrap(), 221);
        assert!(elements(0, 3).is_err());
        assert!(elements(usize::MAX, 2).is_err());
        assert!(elements(u32::MAX as usize, 2).is_err());
    }
}
