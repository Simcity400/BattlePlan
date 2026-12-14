use crate::QueueWrites;
use crate::gpu::{LightsGpu, PassGpu, TAPS};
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
    pub lit: bool,
    pub light_blur: f32,
    pub saturation: f32,
    pub pattern: Option<Pattern>,
    pub image: Option<BackdropImage>,
    pub main: Option<MainGround>,
}

/// The ground behind the main view, drawn inside `rect` (physical pixels) in place of the window's own.
#[derive(Clone, PartialEq, Debug)]
pub struct MainGround {
    pub rect: [f32; 4],
    pub lit: bool,
    pub image: Option<BackdropImage>,
}

/// A picture drawn over the canvas, covering the window. `rgba` is premultiplied; `dim` mixes it toward the canvas and `blur` is a Gaussian sigma in physical pixels.
#[derive(Clone, Debug)]
pub struct BackdropImage {
    pub name: String,
    pub size: [u32; 2],
    pub rgba: std::sync::Arc<[u8]>,
    pub dim: f32,
    pub blur: f32,
}

impl PartialEq for BackdropImage {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.size == other.size && self.dim == other.dim && self.blur == other.blur
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pattern {
    pub kind: scene_style::Pattern,
    pub ink: Color,
    pub scale: f32,
}

impl Pattern {
    fn code(kind: scene_style::Pattern) -> f32 {
        match kind {
            scene_style::Pattern::None => 0.0,
            scene_style::Pattern::Grid => 1.0,
            scene_style::Pattern::Grain => 2.0,
            scene_style::Pattern::Contours => 3.0,
            scene_style::Pattern::Scanlines => 4.0,
        }
    }
}

const GLOW_A: [f32; 4] = [-0.06, -0.18, 0.56, 0.52];
const GLOW_B: [f32; 4] = [0.50, 0.50, 1.08, 1.22];

impl BackdropSpec {
    pub fn ambient(backdrop: &scene_style::Backdrop, saturation: f32) -> Self {
        let [b, a] = backdrop.lights;
        BackdropSpec {
            canvas: backdrop.canvas.into(),
            lights: vec![Light { rect: GLOW_A, color: a.into() }, Light { rect: GLOW_B, color: b.into() }],
            lit: true,
            light_blur: backdrop.bake_blur,
            saturation,
            pattern: (backdrop.pattern != scene_style::Pattern::None).then(|| Pattern { kind: backdrop.pattern, ink: backdrop.pattern_ink.into(), scale: backdrop.scale }),
            image: None,
            main: None,
        }
    }
}

fn rgba(c: Color) -> [f32; 4] {
    [c.r(), c.g(), c.b(), c.a()].map(|v| f32::from(v) / 255.0)
}

const SHARP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub(crate) const BLUR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const MAX_OCTAVES: u32 = 6;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct BlurShape {
    pub sigma: f32,
    pub octaves: u32,
}

impl BlurShape {
    pub fn of(sigma: f32, texel: f32, lite: bool) -> Self {
        let s = (sigma / texel).max(0.5);
        let octaves = (s / 3.0).log2().floor().clamp(0.0, (MAX_OCTAVES - 1) as f32) as u32 + u32::from(lite);
        BlurShape { sigma: s, octaves: octaves.min(MAX_OCTAVES) }
    }

    fn passes(self) -> [PassGpu; 2] {
        let step = (1u32 << self.octaves) as f32;
        let chain = if self.octaves == 0 { 0.0 } else { 0.6 * step };
        let sigma = (self.sigma * self.sigma - chain * chain).max(0.25 * step * step).sqrt() / step;
        let sigma = sigma.min(6.0);
        let radius = (3.0 * sigma).ceil().max(1.0) as i32;
        let weight = |i: i32| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp();
        let total: f32 = (-radius..=radius).map(weight).sum();
        let mut offsets = [0.0f32; TAPS];
        let mut weights = [0.0f32; TAPS];
        weights[0] = weight(0) / total;
        let mut n = 1;
        let mut i = 1;
        while i <= radius && n < TAPS {
            let (wa, wb) = (weight(i) / total, if i < radius { weight(i + 1) / total } else { 0.0 });
            offsets[n] = (i as f32 * wa + (i + 1) as f32 * wb) / (wa + wb);
            weights[n] = wa + wb;
            n += 1;
            i += 2;
        }
        let pack = |v: [f32; TAPS]| std::array::from_fn(|k| [v[k * 4], v[k * 4 + 1], v[k * 4 + 2], v[k * 4 + 3]]);
        [[1.0, 0.0], [0.0, 1.0]].map(|dir| PassGpu { texel: [0.0; 2], dir, count: n as u32, pad: [0; 3], offsets: pack(offsets), weights: pack(weights) })
    }
}

#[derive(Clone)]
pub(crate) struct Chain {
    layout: wgpu::BindGroupLayout,
    generate: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    gauss: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    copy: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    lights: wgpu::Buffer,
    blank: wgpu::TextureView,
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
    fn new(device: &wgpu::Device, target: wgpu::TextureFormat, cache: Option<&wgpu::PipelineCache>) -> Self {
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
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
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
                cache,
            })
        };
        Chain {
            generate: pipe("generate", SHARP_FORMAT),
            down: pipe("down", BLUR_FORMAT),
            gauss: pipe("gauss", BLUR_FORMAT),
            blit: pipe("blit", target),
            copy: pipe("copy", target),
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
            blank: texture(device, "scene backdrop blank", 1, 1, SHARP_FORMAT, wgpu::TextureUsages::empty()).create_view(&Default::default()),
            layout,
        }
    }

    fn bind(&self, device: &wgpu::Device, count: &mut Counters, pass: &wgpu::Buffer, src: &wgpu::TextureView) -> wgpu::BindGroup {
        self.bind_two(device, count, pass, src, &self.blank)
    }

    fn bind_two(&self, device: &wgpu::Device, count: &mut Counters, pass: &wgpu::Buffer, src: &wgpu::TextureView, second: &wgpu::TextureView) -> wgpu::BindGroup {
        count.allocated(1);
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene backdrop"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.lights.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: pass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(second) },
            ],
        })
    }

    fn pass_buffer(device: &wgpu::Device, queue: &wgpu::Queue, count: &mut Counters, pass: PassGpu) -> wgpu::Buffer {
        count.allocated(1);
        count.writes.count(size_of::<PassGpu>() as u64);
        let b = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene blur pass"),
            size: size_of::<PassGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&b, 0, bytemuck::bytes_of(&pass));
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

pub(crate) fn texture(device: &wgpu::Device, label: &str, w: u32, h: u32, format: wgpu::TextureFormat, extra: wgpu::TextureUsages) -> wgpu::Texture {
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

fn bytes_of(t: &wgpu::Texture) -> u64 {
    let texel = t.format().block_copy_size(None).map_or(4, u64::from);
    u64::from(t.width()) * u64::from(t.height()) * texel
}

struct Stage {
    step: Step,
    bind: wgpu::BindGroup,
    out: wgpu::TextureView,
}

#[derive(Clone, Copy)]
enum Step {
    Down,
    Gauss,
}

pub(crate) struct Blur {
    shape: BlurShape,
    textures: Vec<wgpu::Texture>,
    stages: Vec<Stage>,
    out: usize,
}

impl Blur {
    fn new(chain: &Chain, device: &wgpu::Device, queue: &wgpu::Queue, count: &mut Counters, src: &wgpu::Texture, shape: BlurShape) -> Self {
        let ra = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let (w, h) = (src.width(), src.height());
        let mut textures = Vec::new();
        let mut stages = Vec::new();
        let mut prev = src.create_view(&Default::default());
        for k in 1..=shape.octaves {
            let t = texture(device, "scene blur level", (w >> k).max(1), (h >> k).max(1), BLUR_FORMAT, ra);
            let pass = PassGpu { texel: [1.0 / (w >> (k - 1)).max(1) as f32, 1.0 / (h >> (k - 1)).max(1) as f32], ..PassGpu::default() };
            let uniform = Chain::pass_buffer(device, queue, count, pass);
            let bind = chain.bind(device, count, &uniform, &prev);
            prev = t.create_view(&Default::default());
            stages.push(Stage { step: Step::Down, bind, out: prev.clone() });
            textures.push(t);
        }
        let (lw, lh) = ((w >> shape.octaves).max(1), (h >> shape.octaves).max(1));
        let level = textures.len().checked_sub(1);
        let [across, down] = shape.passes();
        let tmp = texture(device, "scene blur", lw, lh, BLUR_FORMAT, ra);
        let out = match level {
            Some(i) => i,
            None => {
                textures.push(texture(device, "scene blur", lw, lh, BLUR_FORMAT, ra));
                0
            }
        };
        let texel = [1.0 / lw as f32, 1.0 / lh as f32];
        let uniform = Chain::pass_buffer(device, queue, count, PassGpu { texel, ..across });
        let bind = chain.bind(device, count, &uniform, &prev);
        let tmp_view = tmp.create_view(&Default::default());
        stages.push(Stage { step: Step::Gauss, bind, out: tmp_view.clone() });
        let uniform = Chain::pass_buffer(device, queue, count, PassGpu { texel, ..down });
        let bind = chain.bind(device, count, &uniform, &tmp_view);
        stages.push(Stage { step: Step::Gauss, bind, out: textures[out].create_view(&Default::default()) });
        textures.push(tmp);
        count.allocated(textures.len() as u64);
        Blur { shape, textures, stages, out }
    }

    fn out(&self) -> &wgpu::Texture {
        &self.textures[self.out]
    }

    fn bytes(&self) -> u64 {
        self.textures.iter().map(bytes_of).sum()
    }

    fn encode(&self, chain: &Chain, encoder: &mut wgpu::CommandEncoder, count: &mut Counters) {
        for s in &self.stages {
            let pipeline = match s.step {
                Step::Down => &chain.down,
                Step::Gauss => &chain.gauss,
            };
            chain.run(encoder, count, pipeline, &s.bind, &s.out);
        }
    }
}

pub(crate) struct Backdrop {
    chain: Chain,
    spec: Option<BackdropSpec>,
    size: (u32, u32),
    dirty: bool,
    sharp: Option<wgpu::Texture>,
    blurred: Option<Blur>,
    sharp_bind: Option<wgpu::BindGroup>,
    placeholder: wgpu::Texture,
    images: [Option<Picture>; 2],
    pub count: Counters,
}

struct Picture {
    name: String,
    size: [u32; 2],
    texture: wgpu::Texture,
    blurred: Option<Blur>,
}

impl Picture {
    fn bytes(&self) -> u64 {
        bytes_of(&self.texture) + self.blurred.as_ref().map_or(0, Blur::bytes)
    }

    fn targets(&self) -> usize {
        1 + self.blurred.as_ref().map_or(0, |blur| blur.textures.len())
    }

    fn view(&self) -> wgpu::TextureView {
        self.blurred.as_ref().map_or(&self.texture, Blur::out).create_view(&Default::default())
    }
}

impl Backdrop {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, cache: Option<&wgpu::PipelineCache>) -> Self {
        Backdrop {
            chain: Chain::new(device, format, cache),
            spec: None,
            size: (0, 0),
            dirty: true,
            sharp: None,
            blurred: None,
            sharp_bind: None,
            placeholder: texture(device, "scene placeholder", 1, 1, SHARP_FORMAT, wgpu::TextureUsages::empty()),
            images: [None, None],
            count: Counters::default(),
        }
    }

    pub fn set(&mut self, spec: BackdropSpec) -> bool {
        if self.spec.as_ref() != Some(&spec) {
            self.spec = Some(spec);
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn saturation(&self) -> f32 {
        self.spec.as_ref().map_or(1.0, |s| s.saturation)
    }

    pub fn bytes(&self) -> u64 {
        self.sharp.as_ref().map_or(0, bytes_of) + self.blurred.as_ref().map_or(0, Blur::bytes) + self.images.iter().flatten().map(Picture::bytes).sum::<u64>()
    }

    pub fn targets(&self) -> usize {
        usize::from(self.sharp.is_some()) + self.blurred.as_ref().map_or(0, |b| b.textures.len()) + self.images.iter().flatten().map(Picture::targets).sum::<usize>()
    }

    pub fn placeholder(&self) -> &wgpu::Texture {
        &self.placeholder
    }

    pub fn blurred_view(&self) -> wgpu::TextureView {
        self.blurred.as_ref().map_or(&self.placeholder, Blur::out).create_view(&Default::default())
    }

    pub fn bake(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, size: (u32, u32), blur: Option<(f32, bool)>) -> bool {
        let stale = self.dirty || self.size != size;
        let Some(spec) = self.spec.clone() else { return false };
        let mut changed = false;
        if stale {
            self.generate(device, queue, encoder, size, &spec);
            changed = true;
        }
        if let (Some((sigma, lite)), Some(sharp)) = (blur, &self.sharp) {
            let shape = BlurShape::of(sigma, 2.0, lite);
            if self.blurred.as_ref().is_none_or(|b| b.shape != shape) {
                let blurred = Blur::new(&self.chain, device, queue, &mut self.count, sharp, shape);
                blurred.encode(&self.chain, encoder, &mut self.count);
                self.blurred = Some(blurred);
                changed = true;
            }
        }
        changed
    }

    fn generate(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, size: (u32, u32), spec: &BackdropSpec) {
        self.dirty = false;
        self.size = size;
        let aspect = |image: &BackdropImage| image.size[0].max(1) as f32 / image.size[1].max(1) as f32;
        let page = [size.0.max(1) as f32, size.1.max(1) as f32];
        let main_image = spec.main.as_ref().and_then(|main| main.image.as_ref());
        let mut lights = LightsGpu {
            page,
            count: spec.lights.len().min(4) as u32,
            sigma: spec.light_blur,
            canvas: rgba(spec.canvas),
            pattern: spec.pattern.map_or([0.0; 4], |pattern| [Pattern::code(pattern.kind), pattern.scale, 0.0, 0.0]),
            ink: spec.pattern.map_or([0.0; 4], |pattern| rgba(pattern.ink)),
            image: [f32::from(u8::from(spec.image.is_some())), spec.image.as_ref().map_or(0.0, |image| image.dim.clamp(0.0, 1.0)), spec.image.as_ref().map_or(1.0, aspect), f32::from(u8::from(spec.lit))],
            main_rect: spec.main.as_ref().map_or([0.0; 4], |main| [main.rect[0] / page[0], main.rect[1] / page[1], main.rect[2] / page[0], main.rect[3] / page[1]]),
            main: spec.main.as_ref().map_or([0.0; 4], |main| [if main.lit { 2.0 } else { 1.0 }, main_image.map_or(0.0, |image| image.dim.clamp(0.0, 1.0)), f32::from(u8::from(main_image.is_some())), main_image.map_or(1.0, aspect)]),
            ..LightsGpu::default()
        };
        let source = self.picture(device, queue, encoder, 0, spec.image.as_ref(), page);
        let main_source = self.picture(device, queue, encoder, 1, main_image, page);
        for (i, l) in spec.lights.iter().take(4).enumerate() {
            lights.rects[i] = l.rect;
            lights.colours[i] = rgba(l.color);
        }
        queue.write_buffer(&self.chain.lights, 0, bytemuck::bytes_of(&lights));
        self.count.writes.count(size_of::<LightsGpu>() as u64);
        let sharp = texture(device, "scene backdrop", (size.0 / 2).max(1), (size.1 / 2).max(1), SHARP_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT);
        self.count.allocated(1);
        let pb = Chain::pass_buffer(device, queue, &mut self.count, PassGpu::default());
        let bind = self.chain.bind_two(device, &mut self.count, &pb, &source, &main_source);
        self.chain.run(encoder, &mut self.count, &self.chain.generate, &bind, &sharp.create_view(&Default::default()));
        self.sharp_bind = Some(self.chain.bind(device, &mut self.count, &pb, &sharp.create_view(&Default::default())));
        self.sharp = Some(sharp);
        self.blurred = None;
    }

    fn picture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, slot: usize, wanted: Option<&BackdropImage>, page: [f32; 2]) -> wgpu::TextureView {
        let Some(wanted) = wanted else {
            self.images[slot] = None;
            return self.placeholder.create_view(&Default::default());
        };
        let held = self.images[slot].as_ref().is_some_and(|held| held.name == wanted.name && held.size == wanted.size);
        if !held {
            let [w, h] = wanted.size;
            let image = texture(device, "scene backdrop image", w, h, SHARP_FORMAT, wgpu::TextureUsages::COPY_DST);
            queue.write_texture(
                image.as_image_copy(),
                &wanted.rgba,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            self.count.allocated(1);
            self.count.writes.count(wanted.rgba.len() as u64);
            self.images[slot] = Some(Picture { name: wanted.name.clone(), size: wanted.size, texture: image, blurred: None });
        }
        let Some(picture) = self.images[slot].as_mut() else { return self.placeholder.create_view(&Default::default()) };
        let cover = (page[0] / picture.size[0].max(1) as f32).max(page[1] / picture.size[1].max(1) as f32).max(f32::MIN_POSITIVE);
        let shape = (wanted.blur > 0.0).then(|| BlurShape::of(wanted.blur / cover, 1.0, false));
        if picture.blurred.as_ref().map(|blur| blur.shape) != shape {
            picture.blurred = shape.map(|shape| {
                let blurred = Blur::new(&self.chain, device, queue, &mut self.count, &picture.texture, shape);
                blurred.encode(&self.chain, encoder, &mut self.count);
                blurred
            });
        }
        picture.view()
    }

    pub fn draw_sharp(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(bind) = &self.sharp_bind {
            pass.set_pipeline(&self.chain.blit);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    pub fn draw_sharp_rects(&self, pass: &mut wgpu::RenderPass<'_>, rects: &[[u32; 4]]) {
        if let Some(bind) = &self.sharp_bind {
            pass.set_pipeline(&self.chain.blit);
            pass.set_bind_group(0, bind, &[]);
            for d in rects {
                pass.set_scissor_rect(d[0], d[1], d[2] - d[0], d[3] - d[1]);
                pass.draw(0..3, 0..1);
            }
        }
    }

    pub fn bind_copy(&self, device: &wgpu::Device, queue: &wgpu::Queue, src: &wgpu::TextureView) -> wgpu::BindGroup {
        let mut scratch = Counters::default();
        let pb = Chain::pass_buffer(device, queue, &mut scratch, PassGpu::default());
        self.chain.bind(device, &mut scratch, &pb, src)
    }

    pub fn draw_copy(&self, pass: &mut wgpu::RenderPass<'_>, bind: &wgpu::BindGroup) {
        pass.set_pipeline(&self.chain.copy);
        pass.set_bind_group(0, bind, &[]);
        pass.draw(0..3, 0..1);
    }

    pub fn chain(&self) -> Chain {
        self.chain.clone()
    }
}

pub(crate) struct Capture {
    pub region: [u32; 4],
    src: wgpu::Texture,
    blur: Blur,
}

impl Capture {
    pub fn view(&self) -> wgpu::TextureView {
        self.blur.out().create_view(&Default::default())
    }

    fn bytes(&self) -> u64 {
        bytes_of(&self.src) + self.blur.bytes()
    }
}

pub(crate) struct Live {
    chain: Chain,
    captures: Vec<Capture>,
    pub count: Counters,
}

impl Live {
    pub fn new(chain: Chain) -> Self {
        Live { chain, captures: Vec::new(), count: Counters::default() }
    }

    pub fn captures(&self) -> &[Capture] {
        &self.captures
    }

    pub fn bytes(&self) -> u64 {
        self.captures.iter().map(Capture::bytes).sum()
    }

    pub fn targets(&self) -> usize {
        self.captures.iter().map(|c| 1 + c.blur.textures.len()).sum()
    }

    pub fn clear(&mut self) -> bool {
        let had = !self.captures.is_empty();
        self.captures.clear();
        had
    }

    pub fn ensure(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat, regions: &[([u32; 4], BlurShape)]) -> bool {
        let fits = |c: &Capture, (r, shape): &([u32; 4], BlurShape)| c.src.width() == r[2] - r[0] && c.src.height() == r[3] - r[1] && c.src.format() == format && c.blur.shape == *shape;
        if self.captures.len() == regions.len() && self.captures.iter().zip(regions).all(|(c, r)| fits(c, r)) {
            for (c, (r, _)) in self.captures.iter_mut().zip(regions) {
                c.region = *r;
            }
            return false;
        }
        let mut old = std::mem::take(&mut self.captures);
        for wanted @ (r, shape) in regions {
            let reuse = old.iter().position(|c| fits(c, wanted));
            let capture = match reuse {
                Some(i) => {
                    let mut c = old.swap_remove(i);
                    c.region = *r;
                    c
                }
                None => {
                    let src = texture(device, "scene live source", r[2] - r[0], r[3] - r[1], format, wgpu::TextureUsages::COPY_DST);
                    self.count.allocated(1);
                    let blur = Blur::new(&self.chain, device, queue, &mut self.count, &src, *shape);
                    Capture { region: *r, src, blur }
                }
            };
            self.captures.push(capture);
        }
        true
    }

    pub fn capture(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture, mask: u32) {
        for (i, c) in self.captures.iter().enumerate() {
            if mask & (1u32 << i) == 0 {
                continue;
            }
            let r = c.region;
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture: target, mip_level: 0, origin: wgpu::Origin3d { x: r[0], y: r[1], z: 0 }, aspect: wgpu::TextureAspect::All },
                c.src.as_image_copy(),
                wgpu::Extent3d { width: r[2] - r[0], height: r[3] - r[1], depth_or_array_layers: 1 },
            );
            c.blur.encode(&self.chain, encoder, &mut self.count);
        }
    }
}
