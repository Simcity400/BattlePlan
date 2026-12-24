use egui::epaint::{ClippedPrimitive, ColorImage, ImageDelta, Primitive, TextureId};
use egui::{Color32, TextureOptions};
use egui_wgpu::{RendererOptions, ScreenDescriptor, wgpu};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 960;

pub struct Card {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderers: [egui_wgpu::Renderer; 2],
    picture: wgpu::Texture,
    staging: wgpu::Buffer,
}

impl Card {
    pub fn open() -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::VULKAN, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let options = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() };
        let adapter = pollster::block_on(instance.request_adapter(&options)).expect("a card");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: adapter.limits(), ..Default::default() })).expect("a device");
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let picture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: WIDTH, height: HEIGHT, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let staging = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(WIDTH * HEIGHT * 4), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let renderers = [false, true].map(|dithering| egui_wgpu::Renderer::new(&device, format, RendererOptions { dithering, ..Default::default() }));
        Self { device, queue, renderers, picture, staging }
    }

    pub fn digest(&mut self, primitives: &[ClippedPrimitive], letters: &ColorImage, scale: f32, dithering: bool) -> u64 {
        let renderer = &mut self.renderers[usize::from(dithering)];
        renderer.update_texture(&self.device, &self.queue, TextureId::default(), &ImageDelta::full(letters.clone(), TextureOptions::LINEAR));
        for one in primitives {
            let Primitive::Mesh(mesh) = &one.primitive else { continue };
            if mesh.texture_id != TextureId::default() && renderer.texture(&mesh.texture_id).is_none() {
                let pattern = ColorImage::new([8, 8], (0..64u8).map(|i| Color32::from_rgb((i % 8) * 32, (i / 8) * 32, 128)).collect());
                renderer.update_texture(&self.device, &self.queue, mesh.texture_id, &ImageDelta::full(pattern, TextureOptions::LINEAR));
            }
        }
        let screen = ScreenDescriptor { size_in_pixels: [WIDTH, HEIGHT], pixels_per_point: scale };
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        renderer.update_buffers(&self.device, &self.queue, &mut encoder, primitives, &screen);
        {
            let view = self.picture.create_view(&wgpu::TextureViewDescriptor::default());
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.1, g: 0.2, b: 0.3, a: 1.0 }), store: wgpu::StoreOp::Store } })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, primitives, &screen);
        }
        encoder.copy_texture_to_buffer(
            self.picture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &self.staging, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(WIDTH * 4), rows_per_image: None } },
            wgpu::Extent3d { width: WIDTH, height: HEIGHT, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        self.staging.slice(..).map_async(wgpu::MapMode::Read, |result| result.expect("the picture"));
        self.device.poll(wgpu::PollType::wait_indefinitely()).expect("the card");
        let mut digest = crate::Digest::new();
        digest.bytes(&self.staging.slice(..).get_mapped_range().expect("the picture"));
        self.staging.unmap();
        digest.0
    }
}
