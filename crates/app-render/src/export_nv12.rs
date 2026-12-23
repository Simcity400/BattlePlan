use app_capture::capture::{
    CaptureError, CaptureToken, FrameKey, GpuAllocationLedger, GpuResourceKind, Nv12Layout, PreparedReadback, ReadbackLayout, ReadbackSlot,
    is_supported_capture_format,
};
use video_export::{ColorSignal, Nv12Frame};

pub(crate) const LEDGER_LABEL: &str = "export NV12 conversion";
const PARAMS_BYTES: u64 = 32;
const WORKGROUP: u32 = 8;

pub struct Nv12Converter {
    pipeline: wgpu::ComputePipeline,
    bind_layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    output: wgpu::Buffer,
    layout: Nv12Layout,
    source_format: wgpu::TextureFormat,
}

impl Nv12Converter {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, size: [u32; 2], source_format: wgpu::TextureFormat) -> Result<Self, CaptureError> {
        if !is_supported_capture_format(source_format) {
            return Err(CaptureError::UnsupportedTextureFormat(source_format));
        }
        let layout = Nv12Layout::checked_for_device(device, size)?;
        let limit = u64::from(device.limits().max_storage_buffer_binding_size);
        if layout.padded_bytes > limit {
            return Err(CaptureError::BufferBeyondDevice { required: layout.padded_bytes, limit });
        }
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("battleplan export nv12"),
            source: wgpu::ShaderSource::Wgsl(include_str!("export_nv12.wgsl").into()),
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("battleplan export nv12"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: false }, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("battleplan export nv12"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("battleplan export nv12"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("convert"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("battleplan export nv12 planes"),
            size: layout.padded_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("battleplan export nv12 params"),
            size: PARAMS_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uv_offset = u32::try_from(layout.uv_plane_offset).map_err(|_| CaptureError::Overflow("NV12 chroma plane offset"))?;
        let words = [layout.width, layout.height, layout.bytes_per_row, uv_offset, u32::from(source_format.is_srgb()), 0, 0, 0];
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        queue.write_buffer(&params, 0, &bytes);
        Ok(Self { pipeline, bind_layout, params, output, layout, source_format })
    }

    pub fn layout(&self) -> Nv12Layout {
        self.layout
    }

    pub fn output(&self) -> &wgpu::Buffer {
        &self.output
    }

    pub fn gpu_bytes(&self) -> u64 {
        self.layout.padded_bytes + PARAMS_BYTES
    }

    pub fn charge(&self, ledger: &mut GpuAllocationLedger) {
        ledger.set_named(GpuResourceKind::ConversionBuffer, LEDGER_LABEL, self.gpu_bytes());
    }

    pub fn encode(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, source: &wgpu::Texture) -> Result<(), CaptureError> {
        if [source.width(), source.height()] != [self.layout.width, self.layout.height] {
            return Err(CaptureError::InvalidLayout(format!(
                "the NV12 converter is {}x{} but the frame is {}x{}",
                self.layout.width,
                self.layout.height,
                source.width(),
                source.height()
            )));
        }
        if source.format() != self.source_format {
            return Err(CaptureError::UnsupportedTextureFormat(source.format()));
        }
        if !source.usage().contains(wgpu::TextureUsages::TEXTURE_BINDING) {
            return Err(CaptureError::InvalidLayout("the frame texture cannot be read by the NV12 converter".to_owned()));
        }
        let view = source.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("battleplan export nv12"),
            layout: &self.bind_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: self.output.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: self.params.as_entire_binding() },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("battleplan export nv12"), timestamp_writes: None });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(self.layout.width.div_ceil(4).div_ceil(WORKGROUP), (self.layout.height / 2).div_ceil(WORKGROUP), 1);
        Ok(())
    }

    pub(crate) fn encode_with_readback(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        slot: &mut ReadbackSlot,
    ) -> Result<PreparedReadback, CaptureError> {
        self.encode(device, encoder, source)?;
        slot.encode_buffer_copy(encoder, &self.output, 0, ReadbackLayout::Nv12 { layout: self.layout })
    }

    pub fn submit_readback(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        source: &wgpu::Texture,
        slot: &mut ReadbackSlot,
        frame: FrameKey,
    ) -> Result<CaptureToken, CaptureError> {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("battleplan export nv12") });
        let prepared = self.encode_with_readback(device, &mut encoder, source, slot)?;
        let submission = queue.submit([encoder.finish()]);
        slot.begin_map_after_submit(prepared, Some(submission), frame)
    }
}

pub fn nv12_frame(bytes: &[u8], layout: Nv12Layout) -> Nv12Frame<'_> {
    Nv12Frame { width: layout.width, height: layout.height, stride: layout.bytes_per_row, data: bytes, color: ColorSignal::BT709_LIMITED }
}
