use std::borrow::Cow;
use std::time::Duration;

use crate::pace;

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
const SIDE: u32 = 32;

pub const LAYERS: &str = include_str!("layers.wgsl");

pub struct Card {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    target: wgpu::Texture,
    view: wgpu::TextureView,
    times: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    read: wgpu::Buffer,
    corner: wgpu::Buffer,
    kept: Vec<wgpu::Buffer>,
}

fn buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false })
}

impl Card {
    pub fn open(name: &str) -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::VULKAN, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
        let adapter = adapters.into_iter().find(|one| one.get_info().name.contains(name)).expect("the card is there");
        let mut descriptor = viewer_gpu::gpu_contract::device_descriptor(&adapter);
        descriptor.required_features |= wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor)).expect("the card opens");
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(LAYERS)) });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[], immediate_size: 0 });
        let part = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("corners"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("paint"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba16Float, blend: Some(wgpu::BlendState { color: part, alpha: part }), write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: WIDTH, height: HEIGHT, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        let times = device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 2 });
        let resolved = buffer(&device, 16, wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
        let read = buffer(&device, 16, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        let corner = buffer(&device, u64::from(SIDE * SIDE * 8), wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        Self { device, queue, pipeline, target, view, times, resolved, read, corner, kept: Vec::new() }
    }

    pub fn keep(&mut self, mebibytes: u64) {
        pace::start();
        self.kept.push(buffer(&self.device, mebibytes << 20, wgpu::BufferUsages::STORAGE));
        pace::stop();
    }

    fn finished(&self) -> bool {
        self.device.poll(wgpu::PollType::Poll).expect("the card is there").is_queue_empty()
    }

    fn spin(&self) {
        while !self.finished() {
            std::hint::spin_loop();
        }
    }

    fn wait(&self) {
        self.device.poll(wgpu::PollType::wait_indefinitely()).expect("the card is there");
    }

    pub fn empty(&self, blocking: bool) {
        pace::start();
        self.queue.submit([self.device.create_command_encoder(&Default::default()).finish()]);
        if blocking { self.wait() } else { self.spin() }
        pace::stop();
    }

    pub fn layers(&self, count: u32, rest: Duration) {
        std::thread::sleep(rest);
        pace::start();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.write_timestamp(&self.times, 0);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.draw(0..3, 0..count);
        }
        encoder.write_timestamp(&self.times, 1);
        encoder.resolve_query_set(&self.times, 0..2, &self.resolved, 0);
        self.queue.submit([encoder.finish()]);
        self.spin();
        pace::stop();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.resolved, 0, &self.read, 0, 16);
        encoder.copy_texture_to_buffer(
            self.target.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &self.corner, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIDE * 8), rows_per_image: Some(SIDE) } },
            wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        let times = self.bytes(&self.read);
        let word = |at: usize| u64::from_le_bytes(times[at..at + 8].try_into().expect("eight bytes"));
        pace::sent(1);
        pace::card(word(0), word(8), f64::from(self.queue.get_timestamp_period()));
        pace::answer(pace::hash(&self.bytes(&self.corner)));
    }

    fn bytes(&self, from: &wgpu::Buffer) -> Vec<u8> {
        from.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        self.wait();
        let held = from.slice(..).get_mapped_range().expect("the bytes are there").to_vec();
        from.unmap();
        held
    }
}
