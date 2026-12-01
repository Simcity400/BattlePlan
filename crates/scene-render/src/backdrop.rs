use crate::QueueWrites;
use crate::gpu::{LightsGpu, PassGpu};
use scene_marks::Color;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PassStats {
    pub passes: u64,
    pub allocations: u64,
}

#[derive(Default)]
pub(crate) struct Counters {
    pub writes: QueueWrites,
    pub passes: PassStats,
}

impl Counters {
    fn allocated(&mut self, n: u64) {
        self.passes.allocations += n;
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Light {
    pub rect: [f32; 4],
    pub color: Color,
}

#[derive(Clone, PartialEq, Debug)]
pub struct BackdropSpec {
    pub canvas: Color,
    pub lights: Vec<Light>,
    pub light_blur: f32,
    pub saturation: f32,
    pub live_margin: f32,
}

const GLOW_A: [f32; 4] = [-0.06, -0.18, 0.56, 0.52];
const GLOW_B: [f32; 4] = [0.50, 0.50, 1.08, 1.22];

impl BackdropSpec {
    pub fn ambient(backdrop: &scene_style::Backdrop, saturation: f32, live_margin: f32) -> Self {
        let [b, a] = backdrop.lights;
        BackdropSpec {
            canvas: backdrop.canvas.into(),
            lights: vec![Light { rect: GLOW_A, color: a.into() }, Light { rect: GLOW_B, color: b.into() }],
            light_blur: backdrop.bake_blur,
            saturation,
            live_margin,
        }
    }
}

fn rgba(c: Color) -> [f32; 4] {
    [c.r(), c.g(), c.b(), c.a()].map(|v| f32::from(v) / 255.0)
}

const CHAIN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[derive(Clone)]
struct Chain {
    layout: wgpu::BindGroupLayout,
    generate: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    lights: wgpu::Buffer,
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

impl Chain {
    fn new(device: &wgpu::Device, target: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene backdrop"),
            source: wgpu::ShaderSource::Wgsl(include_str!("backdrop.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene backdrop"),
            entries: &[
                uniform_entry(0),
                uniform_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene backdrop"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipe = |entry: &str, format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("fullscreen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Chain {
            generate: pipe("generate", CHAIN_FORMAT),
            down: pipe("down", CHAIN_FORMAT),
            up: pipe("up", CHAIN_FORMAT),
            blit: pipe("blit", target),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("scene backdrop"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            lights: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("scene lights"),
                size: size_of::<LightsGpu>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            layout,
        }
    }

    fn bind(&self, device: &wgpu::Device, count: &mut Counters, pass: &wgpu::Buffer, src: &wgpu::TextureView) -> wgpu::BindGroup {
        count.allocated(1);
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene backdrop"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.lights.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: pass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        })
    }

    fn pass_buffer(device: &wgpu::Device, queue: &wgpu::Queue, count: &mut Counters, texel: [f32; 2], saturation: f32) -> wgpu::Buffer {
        count.allocated(1);
        count.writes.count(size_of::<PassGpu>() as u64);
        let b = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene blur pass"),
            size: size_of::<PassGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&b, 0, bytemuck::bytes_of(&PassGpu { texel, saturation, pad: 0.0 }));
        b
    }

    fn run(&self, encoder: &mut wgpu::CommandEncoder, count: &mut Counters, pipeline: &wgpu::RenderPipeline, bind: &wgpu::BindGroup, out: &wgpu::TextureView) {
        count.passes.passes += 1;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene blur"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: out,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn texture(device: &wgpu::Device, label: &str, w: u32, h: u32, format: wgpu::TextureFormat, extra: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | extra,
        view_formats: &[],
    })
}

struct BlurPass {
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    out: wgpu::TextureView,
    texel: [f32; 2],
}

struct Blurred {
    levels: Vec<wgpu::Texture>,
    out: wgpu::Texture,
    passes: Vec<BlurPass>,
    saturation: f32,
}

impl Blurred {
    fn new(chain: &Chain, device: &wgpu::Device, queue: &wgpu::Queue, count: &mut Counters, src: &wgpu::Texture, (w, h): (u32, u32), first: u32, saturation: f32) -> Self {
        let ra = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let levels: Vec<wgpu::Texture> = (first..=3).map(|k| texture(device, "scene blur level", (w >> k).max(1), (h >> k).max(1), CHAIN_FORMAT, ra)).collect();
        let out = texture(device, "scene blurred", (w >> 2).max(1), (h >> 2).max(1), CHAIN_FORMAT, ra);
        count.allocated(levels.len() as u64 + 1);
        let mut passes = Vec::with_capacity(levels.len() + 1);
        let mut prev = (src.create_view(&Default::default()), (src.width(), src.height()));
        for target in levels.iter().chain([&out]) {
            let texel = [1.0 / prev.1.0 as f32, 1.0 / prev.1.1 as f32];
            let last = std::ptr::eq(target, &raw const out);
            let uniform = Chain::pass_buffer(device, queue, count, texel, if last { saturation } else { 1.0 });
            let bind = chain.bind(device, count, &uniform, &prev.0);
            let view = target.create_view(&Default::default());
            prev = (view.clone(), (target.width(), target.height()));
            passes.push(BlurPass { uniform, bind, out: view, texel });
        }
        Blurred { levels, out, passes, saturation }
    }

    fn bytes(&self) -> u64 {
        self.levels.iter().chain([&self.out]).map(|t| u64::from(t.width()) * u64::from(t.height()) * 4).sum()
    }

    fn set_saturation(&mut self, queue: &wgpu::Queue, count: &mut Counters, saturation: f32) {
        if saturation == self.saturation {
            return;
        }
        self.saturation = saturation;
        if let Some(p) = self.passes.last() {
            queue.write_buffer(&p.uniform, 0, bytemuck::bytes_of(&PassGpu { texel: p.texel, saturation, pad: 0.0 }));
            count.writes.count(size_of::<PassGpu>() as u64);
        }
    }

    fn encode(&self, chain: &Chain, encoder: &mut wgpu::CommandEncoder, count: &mut Counters) {
        let n = self.passes.len();
        for (i, p) in self.passes.iter().enumerate() {
            chain.run(encoder, count, if i + 1 == n { &chain.up } else { &chain.down }, &p.bind, &p.out);
        }
    }
}

pub(crate) struct Backdrop {
    chain: Chain,
    spec: Option<BackdropSpec>,
    size: (u32, u32),
    dirty: bool,
    sharp: Option<wgpu::Texture>,
    blurred: Option<Blurred>,
    sharp_bind: Option<wgpu::BindGroup>,
    placeholder: wgpu::Texture,
    pub count: Counters,
}

impl Backdrop {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        Backdrop {
            chain: Chain::new(device, format),
            spec: None,
            size: (0, 0),
            dirty: true,
            sharp: None,
            blurred: None,
            sharp_bind: None,
            placeholder: texture(device, "scene placeholder", 1, 1, CHAIN_FORMAT, wgpu::TextureUsages::empty()),
            count: Counters::default(),
        }
    }

    pub fn set(&mut self, spec: BackdropSpec) {
        if self.spec.as_ref() != Some(&spec) {
            self.spec = Some(spec);
            self.dirty = true;
        }
    }

    pub fn saturation(&self) -> f32 {
        self.spec.as_ref().map_or(1.0, |s| s.saturation)
    }

    pub fn live_margin(&self) -> f32 {
        self.spec.as_ref().map_or(0.0, |s| s.live_margin)
    }

    pub fn bytes(&self) -> u64 {
        self.sharp.as_ref().map_or(0, |t| u64::from(t.width()) * u64::from(t.height()) * 4) + self.blurred.as_ref().map_or(0, Blurred::bytes)
    }

    pub fn blurred_view(&self) -> wgpu::TextureView {
        self.blurred.as_ref().map_or(&self.placeholder, |b| &b.out).create_view(&Default::default())
    }

    pub fn bake(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, size: (u32, u32), blur: bool) -> bool {
        let stale = self.dirty || self.size != size;
        if !stale && !(blur && self.blurred.is_none()) {
            return false;
        }
        let Some(spec) = self.spec.clone() else { return false };
        let mut changed = false;
        if stale {
            self.generate(device, queue, encoder, size, &spec);
            changed = true;
        }
        if blur
            && self.blurred.is_none()
            && let Some(sharp) = &self.sharp
        {
            let blurred = Blurred::new(&self.chain, device, queue, &mut self.count, sharp, size, 2, spec.saturation);
            blurred.encode(&self.chain, encoder, &mut self.count);
            self.blurred = Some(blurred);
            changed = true;
        }
        changed
    }

    fn generate(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, size: (u32, u32), spec: &BackdropSpec) {
        self.dirty = false;
        self.size = size;
        let mut lights = LightsGpu {
            page: [size.0 as f32, size.1 as f32],
            count: spec.lights.len().min(4) as u32,
            sigma: spec.light_blur,
            canvas: rgba(spec.canvas),
            ..LightsGpu::default()
        };
        for (i, l) in spec.lights.iter().take(4).enumerate() {
            lights.rects[i] = l.rect;
            lights.colours[i] = rgba(l.color);
        }
        queue.write_buffer(&self.chain.lights, 0, bytemuck::bytes_of(&lights));
        self.count.writes.count(size_of::<LightsGpu>() as u64);
        let sharp = texture(device, "scene backdrop", (size.0 / 2).max(1), (size.1 / 2).max(1), CHAIN_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT);
        self.count.allocated(1);
        let pb = Chain::pass_buffer(device, queue, &mut self.count, [0.0, 0.0], 1.0);
        let bind = self.chain.bind(device, &mut self.count, &pb, &self.placeholder.create_view(&Default::default()));
        self.chain.run(encoder, &mut self.count, &self.chain.generate, &bind, &sharp.create_view(&Default::default()));
        self.sharp_bind = Some(self.chain.bind(device, &mut self.count, &pb, &sharp.create_view(&Default::default())));
        self.sharp = Some(sharp);
        self.blurred = None;
    }

    pub fn draw_sharp(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(bind) = &self.sharp_bind {
            pass.set_pipeline(&self.chain.blit);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    pub fn live(&self) -> LiveBlur {
        LiveBlur { chain: self.chain.clone(), src: None, blurred: None, region: [0; 4], placeholder: self.placeholder.clone(), count: Counters::default() }
    }
}

pub(crate) struct LiveBlur {
    chain: Chain,
    src: Option<wgpu::Texture>,
    blurred: Option<Blurred>,
    region: [u32; 4],
    placeholder: wgpu::Texture,
    pub count: Counters,
}

impl LiveBlur {
    pub fn bytes(&self) -> u64 {
        self.src.as_ref().map_or(0, |t| u64::from(t.width()) * u64::from(t.height()) * 4) + self.blurred.as_ref().map_or(0, Blurred::bytes)
    }

    pub fn view(&self) -> wgpu::TextureView {
        self.blurred.as_ref().map_or(&self.placeholder, |b| &b.out).create_view(&Default::default())
    }

    pub fn ensure(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat, r: [u32; 4], saturation: f32) -> bool {
        let (w, h) = (r[2] - r[0], r[3] - r[1]);
        let same = self.src.as_ref().is_some_and(|t| t.width() == w && t.height() == h && t.format() == format);
        self.region = r;
        if same {
            return false;
        }
        let src = texture(device, "scene live source", w, h, format, wgpu::TextureUsages::COPY_DST);
        self.count.allocated(1);
        self.blurred = Some(Blurred::new(&self.chain, device, queue, &mut self.count, &src, (w, h), 1, saturation));
        self.src = Some(src);
        true
    }

    pub fn capture(&mut self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture, saturation: f32) {
        let (Some(src), Some(blurred)) = (&self.src, &mut self.blurred) else { return };
        let r = self.region;
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo { texture: target, mip_level: 0, origin: wgpu::Origin3d { x: r[0], y: r[1], z: 0 }, aspect: wgpu::TextureAspect::All },
            src.as_image_copy(),
            wgpu::Extent3d { width: r[2] - r[0], height: r[3] - r[1], depth_or_array_layers: 1 },
        );
        blurred.set_saturation(queue, &mut self.count, saturation);
        blurred.encode(&self.chain, encoder, &mut self.count);
    }
}
