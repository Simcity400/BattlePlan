mod apply;
mod art;
mod backdrop;
mod gpu;
mod lens;
mod plates;

pub use apply::{Buffer, PatchError};
pub use art::ArtError;
pub use backdrop::{BackdropImage, BackdropSpec, Light, MainGround, PassStats};
pub use lens::{Bend, Lens, LensFill, Sheen, Specular};
pub use plates::{Plate, ShellGlass};
pub use scene_style::GlassTier;

use apply::{BLANK, Known, grown};
use backdrop::{Backdrop, BlurShape, Live};
use art::ArtAtlas;
use gpu::{ArtGpu, BandGpu, GlyphGpu, Grow, LENSES, LensGpu, REGIONS, UniformGpu, WidgetGpu};
use scene_marks::record::{kind, Record, SlotRecord};

const SLOT_BYTES: u64 = size_of::<SlotRecord>() as u64;
use scene_marks::{ArtId, GlyphId, LensId, Patch, Presented, RampId, Rect};
use scene_text::{AtlasEntry, GlyphAtlas, Ink, InkedGlyph, TextSystem};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    Page,
    Overlay,
    Chrome,
    Window,
    Detached,
}

impl Layer {
    pub const ABOVE_PAGE: [Layer; 3] = [Layer::Chrome, Layer::Window, Layer::Overlay];

    fn band(self) -> usize {
        match self {
            Layer::Page => 0,
            Layer::Chrome => 1,
            Layer::Window => 2,
            Layer::Overlay => 3,
            Layer::Detached => 4,
        }
    }
}

const BANDS: usize = 5;
const REGION_STEP: u32 = 64;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Placement {
    pub rect: Rect,
    pub layer: Layer,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct WidgetId {
    renderer: u32,
    index: u32,
    generation: u32,
}

static NEXT_RENDERER: AtomicU32 = AtomicU32::new(0);
const SIZES: [u64; 4] = [64, 4, SLOT_BYTES, 16];

pub const MAX_WIDGETS: usize = 1 << 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RenderError {
    BeyondDevice { buffer: Buffer, required: u64, limit: u64 },
    StaleWidget(WidgetId),
    ForeignWidget(WidgetId),
    TooManyWidgets { limit: usize },
    Patch(PatchError),
}

impl From<PatchError> for RenderError {
    fn from(e: PatchError) -> Self {
        RenderError::Patch(e)
    }
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            RenderError::BeyondDevice { buffer, required, limit } => apply::beyond_device(f, buffer, required, limit),
            RenderError::StaleWidget(_) => f.write_str("it had already been removed"),
            RenderError::ForeignWidget(_) => f.write_str("it belongs to another window"),
            RenderError::TooManyWidgets { limit } => write!(f, "more than {limit} widgets are shown at once"),
            RenderError::Patch(e) => std::fmt::Display::fmt(&e, f),
        }
    }
}

impl std::error::Error for RenderError {}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OptionsError {
    BindingBeyondDevice { binding: &'static str, required: u64, limit: u64 },
    GlyphPage { page: u32, max: u32 },
    ArtPage { page: u32, min: u32, max: u32 },
}

impl std::fmt::Display for OptionsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            OptionsError::BindingBeyondDevice { binding, required, limit } => write!(f, "its {binding} would take {required} bytes, more than the graphics device allows ({limit})"),
            OptionsError::GlyphPage { page, max } => write!(f, "a {page}-pixel page for text is outside what the graphics device allows (1 to {max})"),
            OptionsError::ArtPage { page, min, max } => write!(f, "a {page}-pixel page for pictures is outside what the graphics device allows ({min} to {max})"),
        }
    }
}

impl std::error::Error for OptionsError {}

#[derive(Clone, Copy, Debug)]
struct Limits {
    storage: u64,
    uniform: u64,
}

fn fits_under(limit: u64, element: u64) -> u64 {
    let unit = element / gcd(element, 4) * 4;
    limit / unit * unit
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Limits {
    fn storage(&self, element: u64) -> u64 {
        fits_under(self.storage, element)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RendererOptions {
    pub glyph_page: u32,
    pub glyph_budget: usize,
    pub art_page: u32,
    pub art_budget: usize,
}

impl Default for RendererOptions {
    fn default() -> Self {
        Self { glyph_page: 1024, glyph_budget: 8 << 20, art_page: 1024, art_budget: 32 << 20 }
    }
}

pub struct Target<'a> {
    pub view: &'a wgpu::TextureView,
    pub texture: Option<&'a wgpu::Texture>,
    pub size: (u32, u32),
    pub backdrop: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct QueueWrites {
    pub calls: u64,
    pub bytes: u64,
}

impl QueueWrites {
    pub(crate) fn count(&mut self, bytes: u64) {
        self.calls += 1;
        self.bytes += bytes;
    }

    fn take(&mut self) -> QueueWrites {
        std::mem::take(self)
    }
}

impl std::ops::Add for QueueWrites {
    type Output = QueueWrites;
    fn add(self, o: QueueWrites) -> QueueWrites {
        QueueWrites { calls: self.calls + o.calls, bytes: self.bytes + o.bytes }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct BlurStats {
    pub backdrop: PassStats,
    pub live: PassStats,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct BlurTargets {
    pub backdrop: usize,
    pub live: usize,
    pub bytes: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GpuMemory {
    pub records: u64,
    pub order: u64,
    pub slots: u64,
    pub clips: u64,
    pub widget_table: u64,
    pub glyph_table: u64,
    pub art_table: u64,
    pub ramps: u64,
    pub lenses: u64,
    pub uniforms: u64,
    pub glyph_atlas: u64,
    pub art_atlas: u64,
    pub backdrop: u64,
    pub live_blur: u64,
}

impl GpuMemory {
    pub fn tracked_total(&self) -> u64 {
        self.records
            + self.order
            + self.slots
            + self.clips
            + self.widget_table
            + self.glyph_table
            + self.art_table
            + self.ramps
            + self.lenses
            + self.uniforms
            + self.glyph_atlas
            + self.art_atlas
            + self.backdrop
            + self.live_blur
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CpuMemory {
    pub mirrors: u64,
    pub shadows: u64,
}

impl CpuMemory {
    pub fn tracked_total(&self) -> u64 {
        self.mirrors + self.shadows
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct MemoryStats {
    pub gpu: GpuMemory,
    pub cpu: CpuMemory,
}

#[derive(Clone, Copy, Default, Debug)]
struct Range {
    base: u32,
    cap: u32,
}

#[derive(Default)]
struct Dirty {
    full: bool,
    records: Vec<(u32, u32)>,
    order: Vec<(u32, u32)>,
    slots: Vec<(u32, u32)>,
    clips: bool,
}

#[derive(Clone, Copy, Default)]
struct GlassUse {
    sigma: f32,
    live: bool,
    any: bool,
}

struct Widget {
    glass: GlassUse,
    placement: Placement,
    mirror: Presented,
    records: Range,
    order: Range,
    slots: Range,
    clips: Range,
    dirty: Dirty,
    drawn: Vec<u32>,
    held: Vec<Option<InkedGlyph>>,
    waves: u64,
    wave_rects: Vec<Rect>,
    wave_slots: Vec<u16>,
    fade: f32,
    clip: Option<Rect>,
}

impl Widget {
    fn shown(&self) -> Rect {
        let r = self.placement.rect;
        self.clip.map_or(r, |c| Rect::new(r.x0.max(c.x0), r.y0.max(c.y0), r.x1.min(c.x1), r.y1.min(c.y1)))
    }
}

struct Entry {
    generation: u32,
    retired: bool,
    widget: Option<Widget>,
}

pub struct Renderer {
    id: u32,
    limits: Limits,
    lens: [u64; 4],
    glyph_layers: u32,
    format: wgpu::TextureFormat,
    marks: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    records: Grow,
    order: Grow,
    slots: Grow,
    clips: Grow,
    widget_table: Grow,
    glyph_table: Grow,
    art_table: Grow,
    ramps: wgpu::Buffer,
    ramp_data: Vec<[f32; 4]>,
    ramps_dirty: bool,
    lenses: wgpu::Buffer,
    lens_data: Vec<LensGpu>,
    lenses_dirty: bool,
    lenses_known: [bool; LENSES],
    glyph_cpu: Vec<GlyphGpu>,
    glyph_dirty: Vec<u32>,
    atlas: GlyphAtlas,
    glyph_texture: wgpu::Texture,
    art: ArtAtlas,
    text: Arc<TextSystem>,
    ramps_known: [bool; 256],
    widgets: Vec<Entry>,
    paint: Vec<u32>,
    touched: Vec<u32>,
    outgoing: Vec<InkedGlyph>,
    incoming: Vec<InkedGlyph>,
    compact: bool,
    table_dirty: bool,
    bind: Option<wgpu::BindGroup>,
    backdrop: Backdrop,
    band_layout: wgpu::BindGroupLayout,
    page_band: Option<wgpu::BindGroup>,
    page_uniform: wgpu::Buffer,
    bands: [Band; 3],
    gens: [u64; BANDS],
    backdrop_gen: u64,
    waves: [u64; BANDS],
    clock: f64,
    external_still: bool,
    backdrop_drawn: bool,
    external_dirty: Vec<[u32; 4]>,
    last_size: (u32, u32),
    tier: GlassTier,
    text_gamma: [f32; 2],
    writes: QueueWrites,
    shadow: Shadow,
    sent_uniforms: Option<UniformGpu>,
    page_cache: Option<PageCache>,
    page_cache_enabled: bool,
    page_full_dirty: bool,
    page_dirty_rects: Vec<[u32; 4]>,
}

struct PageCache {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    copy_bind: wgpu::BindGroup,
    size: (u32, u32),
    scissor: [u32; 4],
    backdrop_gen: u64,
    clock_bits: u64,
    valid: bool,
}

impl PageCache {
    fn bytes(&self) -> u64 {
        let texel = self.texture.format().block_copy_size(None).map_or(4, u64::from);
        u64::from(self.size.0) * u64::from(self.size.1) * texel
    }
}

struct Band {
    live: Live,
    uniform: wgpu::Buffer,
    sent: Option<BandGpu>,
    bind: Option<wgpu::BindGroup>,
    seen: Vec<Option<(u64, bool, [u32; 4], BlurShape)>>,
}

#[derive(Default)]
struct Shadow {
    records: Vec<Record>,
    order: Vec<u32>,
    slots: Vec<SlotRecord>,
    clips: Vec<[f32; 4]>,
}

const MERGE_BYTES: usize = 4096;

fn flush<T: bytemuck::Pod>(queue: &wgpu::Queue, buffer: &wgpu::Buffer, shadow: &[T], mut spans: Vec<(u32, u32)>, stats: &mut QueueWrites) {
    if spans.is_empty() {
        return;
    }
    spans.sort_unstable();
    let gap = (MERGE_BYTES / size_of::<T>()).max(1) as u32;
    let mut cur = spans[0];
    let mut emit = |a: u32, n: u32| {
        let data: &[T] = &shadow[a as usize..(a + n) as usize];
        queue.write_buffer(buffer, u64::from(a) * size_of::<T>() as u64, bytemuck::cast_slice(data));
        stats.count((n as usize * size_of::<T>()) as u64);
    };
    for &(a, n) in &spans[1..] {
        if a <= cur.0 + cur.1 + gap {
            cur.1 = cur.1.max(a + n - cur.0);
        } else {
            emit(cur.0, cur.1);
            cur = (a, n);
        }
    }
    emit(cur.0, cur.1);
}

pub const TEXT_GAMMA: [f32; 2] = [1.1, 1.0];
const RAMP_STRIDE: usize = 17;
const MERGE_GAP: u32 = 4;

fn storage_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture_entry(binding: u32, dimension: wgpu::TextureViewDimension, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: dimension,
            multisampled: false,
        },
        count: None,
    }
}

fn array_texture(device: &wgpu::Device, label: &str, size: u32, layers: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: layers },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn merge(mut runs: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    runs.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(runs.len());
    for (a, n) in runs {
        match out.last_mut() {
            Some(last) if a <= last.0 + last.1 + MERGE_GAP => last.1 = last.1.max(a + n - last.0),
            _ => out.push((a, n)),
        }
    }
    out
}

pub const SHADER_SOURCES: [&str; 2] = [include_str!("marks.wgsl"), include_str!("backdrop.wgsl")];

impl Renderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, options: RendererOptions, text: Arc<TextSystem>) -> Result<Self, OptionsError> {
        Self::new_with_cache(device, format, options, text, None)
    }

    pub fn new_with_cache(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        options: RendererOptions,
        text: Arc<TextSystem>,
        cache: Option<&wgpu::PipelineCache>,
    ) -> Result<Self, OptionsError> {
        assert!(!format.is_srgb(), "the presenter composites sRGB-encoded values and draws to a non-sRGB target");
        let dl = device.limits();
        let (max_side, max_layers) = (dl.max_texture_dimension_2d.min(u32::from(u16::MAX)), dl.max_texture_array_layers.max(1));
        if options.glyph_page == 0 || options.glyph_page > max_side {
            return Err(OptionsError::GlyphPage { page: options.glyph_page, max: max_side });
        }
        if options.art_page < 3 || options.art_page > max_side {
            return Err(OptionsError::ArtPage { page: options.art_page, min: 3, max: max_side });
        }
        let limits = Limits { storage: u64::from(dl.max_storage_buffer_binding_size).min(dl.max_buffer_size), uniform: u64::from(dl.max_uniform_buffer_binding_size).min(dl.max_buffer_size) };
        let fixed: [(&'static str, u64, u64); 6] = [
            ("ramps", (256 * RAMP_STRIDE * 16) as u64, limits.storage(16)),
            ("lenses", (LENSES * size_of::<LensGpu>()) as u64, limits.storage(size_of::<LensGpu>() as u64)),
            ("uniforms", size_of::<UniformGpu>() as u64, fits_under(limits.uniform, 16)),
            ("backdrop lights", size_of::<gpu::LightsGpu>() as u64, fits_under(limits.uniform, 16)),
            ("blur pass", size_of::<gpu::PassGpu>() as u64, fits_under(limits.uniform, 16)),
            ("glass band", size_of::<BandGpu>() as u64, fits_under(limits.uniform, 16)),
        ];
        if let Some(&(binding, required, limit)) = fixed.iter().find(|f| f.1 > f.2) {
            return Err(OptionsError::BindingBeyondDevice { binding, required, limit });
        }
        let layers = |budget: usize, page_bytes: u64| (budget as u64 / page_bytes).clamp(1, u64::from(max_layers)) as u32;
        let glyph_page_bytes = u64::from(options.glyph_page) * u64::from(options.glyph_page);
        let glyph_layers = layers(options.glyph_budget, glyph_page_bytes);
        let art_layers = layers(options.art_budget, u64::from(options.art_page) * u64::from(options.art_page) * 4);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene marks"),
            source: wgpu::ShaderSource::Wgsl(include_str!("marks.wgsl").into()),
        });
        let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene marks"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: vf,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage_entry(1, wgpu::ShaderStages::VERTEX),
                storage_entry(2, wgpu::ShaderStages::VERTEX),
                storage_entry(3, wgpu::ShaderStages::VERTEX),
                storage_entry(4, wgpu::ShaderStages::VERTEX),
                storage_entry(5, wgpu::ShaderStages::VERTEX),
                storage_entry(6, wgpu::ShaderStages::VERTEX),
                storage_entry(7, wgpu::ShaderStages::VERTEX),
                storage_entry(8, wgpu::ShaderStages::FRAGMENT),
                texture_entry(9, wgpu::TextureViewDimension::D2Array, true),
                texture_entry(10, wgpu::TextureViewDimension::D2Array, true),
                storage_entry(11, wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 13,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let band_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene glass band"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                texture_entry(1, wgpu::TextureViewDimension::D2, true),
                texture_entry(2, wgpu::TextureViewDimension::D2, true),
                texture_entry(3, wgpu::TextureViewDimension::D2, true),
                texture_entry(4, wgpu::TextureViewDimension::D2, true),
                texture_entry(5, wgpu::TextureViewDimension::D2, true),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene marks"),
            bind_group_layouts: &[Some(&layout), Some(&band_layout)],
            immediate_size: 0,
        });
        let marks = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene marks"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("scene linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let storage = wgpu::BufferUsages::STORAGE;
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene uniforms"),
            size: size_of::<UniformGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let ramp_data = vec![[0.0f32; 4]; 256 * RAMP_STRIDE];
        let ramps = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene ramps"),
            size: (ramp_data.len() * 16) as u64,
            usage: storage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lens_data = vec![LensGpu::default(); LENSES];
        let lenses = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene lenses"),
            size: (lens_data.len() * size_of::<LensGpu>()) as u64,
            usage: storage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let atlas = GlyphAtlas::new(options.glyph_page, (u64::from(glyph_layers) * glyph_page_bytes) as usize, text.clone());
        let glyph_texture = array_texture(device, "scene glyph atlas", options.glyph_page, glyph_layers, wgpu::TextureFormat::R8Unorm);
        let art_texture = array_texture(device, "scene art atlas", options.art_page, 1, wgpu::TextureFormat::Rgba8Unorm);
        let art = ArtAtlas::new(art_texture, options.art_page, art_layers);
        let backdrop = Backdrop::new(device, format, cache);
        let band_uniform = || {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("scene glass band"),
                size: size_of::<BandGpu>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let bands = std::array::from_fn(|_| Band { live: Live::new(backdrop.chain()), uniform: band_uniform(), sent: None, bind: None, seen: Vec::new() });
        let page_uniform = band_uniform();
        Ok(Renderer {
            id: NEXT_RENDERER.fetch_add(1, Ordering::Relaxed),
            limits,
            lens: [0; 4],
            glyph_layers,
            format,
            records: Grow::new(device, "scene records", storage, (64 << 10).min(limits.storage(64))),
            order: Grow::new(device, "scene order", storage, (16 << 10).min(limits.storage(4))),
            slots: Grow::new(device, "scene slots", storage, (16 << 10).min(limits.storage(SLOT_BYTES))),
            clips: Grow::new(device, "scene clips", storage, (4 << 10).min(limits.storage(16))),
            widget_table: Grow::new(device, "scene widgets", storage, (4 << 10).min(limits.storage(size_of::<WidgetGpu>() as u64))),
            glyph_table: Grow::new(device, "scene glyph table", storage, (16 << 10).min(limits.storage(16))),
            art_table: Grow::new(device, "scene art table", storage, (1 << 10).min(limits.storage(32))),
            backdrop,
            band_layout,
            page_band: None,
            page_uniform,
            bands,
            gens: [0; BANDS],
            backdrop_gen: 0,
            waves: [0; BANDS],
            clock: 0.0,
            external_still: false,
            backdrop_drawn: false,
            external_dirty: Vec::new(),
            last_size: (0, 0),
            marks,
            layout,
            sampler,
            uniforms,
            ramps,
            ramp_data,
            ramps_dirty: true,
            lenses,
            lens_data,
            lenses_dirty: true,
            lenses_known: [false; LENSES],
            glyph_cpu: Vec::new(),
            glyph_dirty: Vec::new(),
            atlas,
            glyph_texture,
            art,
            text,
            ramps_known: [false; 256],
            widgets: Vec::new(),
            paint: Vec::new(),
            touched: Vec::new(),
            outgoing: Vec::new(),
            incoming: Vec::new(),
            compact: false,
            table_dirty: true,
            bind: None,
            tier: GlassTier::Full,
            text_gamma: TEXT_GAMMA,
            writes: QueueWrites::default(),
            shadow: Shadow::default(),
            sent_uniforms: None,
            page_cache: None,
            page_cache_enabled: true,
            page_full_dirty: true,
            page_dirty_rects: Vec::new(),
        })
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn text(&self) -> &Arc<TextSystem> {
        &self.text
    }

    pub fn add_widget(&mut self, placement: Placement) -> Result<WidgetId, RenderError> {
        let w = Widget {
            glass: GlassUse::default(),
            placement,
            mirror: Presented::default(),
            records: Range::default(),
            order: Range::default(),
            slots: Range::default(),
            clips: Range::default(),
            dirty: Dirty { full: true, ..Dirty::default() },
            drawn: Vec::new(),
            held: Vec::new(),
            waves: 0,
            wave_rects: Vec::new(),
            wave_slots: Vec::new(),
            fade: 1.0,
            clip: None,
        };
        let index = match self.widgets.iter().position(|e| e.widget.is_none() && !e.retired) {
            Some(i) => i,
            None if self.widgets.len() < MAX_WIDGETS => {
                let table = size_of::<WidgetGpu>() as u64;
                let (required, limit) = ((self.widgets.len() as u64 + 1) * table, self.limits.storage(table));
                if required > limit {
                    return Err(RenderError::BeyondDevice { buffer: Buffer::WidgetTable, required, limit });
                }
                self.widgets.push(Entry { generation: 0, retired: false, widget: None });
                self.widgets.len() - 1
            }
            None => return Err(RenderError::TooManyWidgets { limit: MAX_WIDGETS }),
        };
        self.widgets[index].widget = Some(w);
        self.table_dirty = true;
        self.paint.push(index as u32);
        self.gens[placement.layer.band()] += 1;
        if placement.layer == Layer::Page {
            self.mark_page_dirty(placement.rect);
        }
        Ok(WidgetId { renderer: self.id, index: index as u32, generation: self.widgets[index].generation })
    }

    fn live(&self, id: WidgetId) -> Result<usize, RenderError> {
        if id.renderer != self.id {
            return Err(RenderError::ForeignWidget(id));
        }
        match self.widgets.get(id.index as usize) {
            Some(e) if e.generation == id.generation && e.widget.is_some() => Ok(id.index as usize),
            _ => Err(RenderError::StaleWidget(id)),
        }
    }

    pub fn raise(&mut self, id: WidgetId) -> Result<(), RenderError> {
        let i = self.live(id)?;
        if let Some(k) = self.paint.iter().position(|&p| p == id.index) {
            self.paint.remove(k);
            self.paint.push(id.index);
        }
        let placement = self.widgets[i].widget.as_ref().expect("live widget").placement;
        self.gens[placement.layer.band()] += 1;
        if placement.layer == Layer::Page {
            self.mark_page_dirty(placement.rect);
        }
        Ok(())
    }

    pub fn beneath_unchanged(&mut self) {
        self.external_still = true;
    }

    pub fn mark_external_dirty(&mut self, rect: [u32; 4]) {
        if rect[2] <= rect[0] || rect[3] <= rect[1] {
            return;
        }
        self.external_dirty.push(rect);
    }

    pub fn set_clock(&mut self, seconds: f64) {
        if self.clock.to_bits() == seconds.to_bits() {
            return;
        }
        self.clock = seconds;
        for (generation, waves) in self.gens.iter_mut().zip(self.waves) {
            if waves > 0 {
                *generation += 1;
            }
        }
    }

    pub fn clock(&self) -> f64 {
        self.clock
    }

    pub fn waving(&self) -> bool {
        self.waves.iter().any(|&n| n > 0)
    }

    pub fn set_placement(&mut self, id: WidgetId, placement: Placement) -> Result<(), RenderError> {
        let i = self.live(id)?;
        let old = self.widgets[i].widget.as_ref().expect("live widget").placement;
        if old != placement {
            let w = self.widgets[i].widget.as_mut().expect("live widget");
            self.gens[old.layer.band()] += 1;
            self.gens[placement.layer.band()] += 1;
            self.waves[old.layer.band()] -= w.waves;
            self.waves[placement.layer.band()] += w.waves;
            w.placement = placement;
            self.table_dirty = true;
            if old.layer == Layer::Page {
                self.mark_page_dirty(old.rect);
            }
            if placement.layer == Layer::Page {
                self.mark_page_dirty(placement.rect);
            }
        }
        Ok(())
    }

    pub fn set_fade(&mut self, id: WidgetId, fade: f32) -> Result<(), RenderError> {
        let i = self.live(id)?;
        let fade = fade.clamp(0.0, 1.0);
        let changed = {
            let w = self.widgets[i].widget.as_mut().expect("live widget");
            if w.fade.to_bits() != fade.to_bits() {
                w.fade = fade;
                self.table_dirty = true;
                self.gens[w.placement.layer.band()] += 1;
                Some(w.placement)
            } else {
                None
            }
        };
        if let Some(placement) = changed
            && placement.layer == Layer::Page
        {
            self.mark_page_dirty(placement.rect);
        }
        Ok(())
    }

    pub fn set_clip(&mut self, id: WidgetId, clip: Option<Rect>) -> Result<(), RenderError> {
        let i = self.live(id)?;
        let w = self.widgets[i].widget.as_mut().expect("live widget");
        if w.clip == clip {
            return Ok(());
        }
        w.clip = clip;
        self.table_dirty = true;
        let placement = w.placement;
        self.gens[placement.layer.band()] += 1;
        if placement.layer == Layer::Page {
            self.mark_page_dirty(placement.rect);
        }
        Ok(())
    }

    pub fn remove_widget(&mut self, id: WidgetId) -> Result<(), RenderError> {
        let i = self.live(id)?;
        let e = &mut self.widgets[i];
        let w = e.widget.take().expect("live widget");
        match e.generation.checked_add(1) {
            Some(g) => e.generation = g,
            None => e.retired = true,
        }
        for (total, n) in self.lens.iter_mut().zip([w.mirror.pool.len(), w.mirror.order.len(), w.mirror.slots.len(), w.mirror.clips.len()]) {
            *total -= n as u64;
        }
        for g in w.held.into_iter().flatten() {
            self.atlas.release(g);
        }
        self.atlas.retry();
        self.paint.retain(|&p| p != id.index);
        self.table_dirty = true;
        self.gens[w.placement.layer.band()] += 1;
        self.waves[w.placement.layer.band()] -= w.waves;
        if w.placement.layer == Layer::Page {
            self.mark_page_dirty(w.placement.rect);
        }
        Ok(())
    }

    pub fn set_tier(&mut self, tier: GlassTier) {
        if self.tier != tier {
            self.tier = tier;
            self.backdrop_gen += 1;
        }
    }

    pub fn tier(&self) -> GlassTier {
        self.tier
    }

    pub fn set_text_gamma(&mut self, dark_ink: f32, light_ink: f32) {
        if self.text_gamma != [dark_ink, light_ink] {
            self.text_gamma = [dark_ink, light_ink];
            self.backdrop_gen += 1;
        }
    }

    pub fn set_backdrop(&mut self, spec: BackdropSpec) {
        if self.backdrop.set(spec) {
            self.backdrop_gen += 1;
        }
    }

    pub fn set_ramp(&mut self, id: RampId, ramp: &scene_style::Ramp) {
        let base = usize::from(id.0) * RAMP_STRIDE;
        let steps: &[scene_style::Colour] = ramp.steps();
        let n = steps.len().min(RAMP_STRIDE - 1);
        self.ramp_data[base] = [n as f32, 0.0, 0.0, 0.0];
        for (i, c) in steps[..n].iter().enumerate() {
            let lab = c.oklab();
            self.ramp_data[base + 1 + i] = [lab[0], lab[1], lab[2], 1.0];
        }
        self.ramps_dirty = true;
        self.ramps_known[usize::from(id.0)] = true;
        self.backdrop_gen += 1;
    }

    pub fn set_lens(&mut self, id: LensId, lens: &Lens) {
        let gpu = lens.gpu();
        let slot = &mut self.lens_data[usize::from(id.0)];
        if self.lenses_known[usize::from(id.0)] && bytemuck::bytes_of(slot) == bytemuck::bytes_of(&gpu) {
            return;
        }
        *slot = gpu;
        self.lenses_dirty = true;
        self.lenses_known[usize::from(id.0)] = true;
        self.backdrop_gen += 1;
    }

    pub fn set_faces(&mut self, glass: &scene_style::LiquidGlass) {
        for role in scene_style::LensFaceRole::ALL {
            self.set_lens(LensId::face(role), &Lens::face(glass, role));
        }
    }

    pub fn set_art(&mut self, queue: &wgpu::Queue, id: ArtId, name: &str, width: u32, height: u32, rgba: &[u8]) -> Result<(), ArtError> {
        let limit = self.limits.storage(size_of::<ArtGpu>() as u64);
        if (u64::from(id.0) + 1) * size_of::<ArtGpu>() as u64 > limit {
            return Err(ArtError::IdBeyondTable { id: id.0, limit });
        }
        self.backdrop_gen += 1;
        self.art.set(queue, &mut self.writes, id.0, name, width, height, rgba)
    }

    pub fn release_art(&mut self, ids: &[ArtId]) -> Vec<ArtId> {
        if ids.is_empty() {
            return Vec::new();
        }
        let held: std::collections::HashSet<u32> = self
            .live_widgets()
            .flat_map(|w| w.mirror.pool.iter().filter(|r| r.kind == kind::ART).map(|r| r.color2))
            .collect();
        let released: Vec<ArtId> = ids.iter().copied().filter(|id| !held.contains(&id.0)).collect();
        for id in &released {
            self.art.release(id.0);
        }
        if !released.is_empty() {
            self.backdrop_gen += 1;
        }
        released
    }

    pub fn art_name(&self, id: ArtId) -> Option<&str> {
        self.art.name(id.0)
    }

    pub fn art_is_placeholder(&self, id: ArtId) -> bool {
        self.art.is_placeholder(id.0)
    }

    pub fn apply(&mut self, id: WidgetId, patch: &Patch) -> Result<(), RenderError> {
        self.apply_with_rasters(id, patch, None)
    }

    pub fn apply_batch(&mut self, patches: &[(WidgetId, &Patch)]) -> Vec<(usize, RenderError)> {
        if patches.len() <= 1 {
            let mut errs = Vec::new();
            for (idx, &(id, patch)) in patches.iter().enumerate() {
                if let Err(err) = self.apply(id, patch) {
                    errs.push((idx, err));
                }
            }
            return errs;
        }
        let mut candidates: Vec<InkedGlyph> = Vec::new();
        for &(_, patch) in patches {
            for rec in &patch.records {
                if rec.kind == kind::GLYPH {
                    candidates.push(inked(rec));
                }
            }
        }
        let rasters = self.atlas.prerender(&candidates);
        let mut errs = Vec::new();
        for (idx, &(id, patch)) in patches.iter().enumerate() {
            if let Err(err) = self.apply_with_rasters(id, patch, Some(&rasters)) {
                errs.push((idx, err));
            }
        }
        errs
    }

    fn apply_with_rasters(
        &mut self,
        id: WidgetId,
        patch: &Patch,
        prerendered: Option<&std::collections::HashMap<InkedGlyph, scene_text::GlyphBitmap>>,
    ) -> Result<(), RenderError> {
        let i = self.live(id)?;
        let w = self.widgets[i].widget.as_mut().expect("live widget");
        let m = &w.mirror;
        let before = [m.pool.len(), m.order.len(), m.slots.len(), m.clips.len()].map(|n| n as u64);
        let after = [
            patch.pool_len.map_or(before[0], u64::from),
            patch.order_len.map_or(before[1], u64::from),
            patch.slot_len.map_or(before[2], u64::from),
            patch.clips.as_ref().map_or(before[3], |c| c.len() as u64),
        ];
        let buffers = [Buffer::Records, Buffer::Order, Buffer::Slots, Buffer::Clips];
        for k in 0..4 {
            let required = (self.lens[k] - before[k] + after[k]).saturating_mul(SIZES[k]);
            let limit = self.limits.storage(SIZES[k]);
            if required > limit {
                return Err(PatchError::BeyondDevice { buffer: buffers[k], required, limit }.into());
            }
        }
        {
            let glyphs = self.text.glyphs();
            let art = &self.art;
            let known = Known { glyphs: &glyphs, glyph_limit: self.limits.storage(size_of::<GlyphGpu>() as u64) / size_of::<GlyphGpu>() as u64 / 2, art: &|a| art.known(a), ramps: &self.ramps_known, lenses: &self.lenses_known };
            apply::validate(&w.mirror, patch, &known)?;
        }
        for k in 0..4 {
            self.lens[k] = self.lens[k] - before[k] + after[k];
        }
        let (touched, outgoing, incoming) = (&mut self.touched, &mut self.outgoing, &mut self.incoming);
        let lens = apply::commit(&mut w.mirror, &mut w.drawn, touched, patch);
        let band = w.placement.layer.band();
        let waves = w.waves.saturating_add_signed(lens.waved);
        self.waves[band] = self.waves[band] - w.waves + waves;
        w.waves = waves;
        let pool = lens.pool.1;
        if pool < w.held.len() {
            outgoing.extend(w.held.drain(pool..).flatten());
        }
        w.held.resize(pool, None);
        for r in touched.drain(..) {
            let i = r as usize;
            let Some(rec) = w.mirror.pool.get(i) else { continue };
            let want = (w.drawn[i] > 0 && rec.kind == kind::GLYPH).then(|| inked(rec));
            if w.held[i] != want {
                outgoing.extend(w.held[i]);
                incoming.extend(want);
                w.held[i] = want;
            }
        }
        for g in outgoing.drain(..) {
            self.atlas.release(g);
        }
        if let Some(rasters) = prerendered {
            self.atlas.acquire_batch_with(incoming, rasters);
        } else {
            self.atlas.acquire_batch(incoming);
        }
        incoming.clear();
        self.atlas.retry();
        let need = |len: usize, r: Range| len as u32 > r.cap;
        if need(w.mirror.pool.len(), w.records)
            || need(w.mirror.order.len(), w.order)
            || need(w.mirror.slots.len(), w.slots)
            || need(w.mirror.clips.len(), w.clips)
        {
            w.dirty.full = true;
            self.compact = true;
        }
        if !w.dirty.full {
            w.dirty.records.extend(patch.record_runs.iter().map(|r| (r.first, r.count)).chain(grown(lens.pool)));
            w.dirty.order.extend(patch.order_runs.iter().map(|r| (r.first, r.count)).chain(grown(lens.order)));
            w.dirty.slots.extend(patch.slot_runs.iter().map(|r| (r.first, r.count)).chain(grown(lens.slots)));
            w.dirty.clips |= patch.clips.is_some();
        }
        if patch.widget.is_some() || patch.order_len.is_some() || patch.slot_len.is_some() || patch.clips.is_some() {
            self.table_dirty = true;
        }
        if !patch.record_runs.is_empty() || patch.pool_len.is_some() {
            w.glass = glass_use(&w.mirror);
        }
        if w.waves == 0 {
            w.wave_rects.clear();
            w.wave_slots.clear();
        } else if !patch.is_empty() {
            let needs_wave = lens.waved != 0
                || !patch.record_runs.is_empty()
                || !patch.order_runs.is_empty()
                || patch.pool_len.is_some()
                || patch.order_len.is_some()
                || patch.clips.is_some()
                || w.wave_slots.is_empty()
                || patch.slot_runs.iter().any(|r| {
                    w.wave_slots.iter().any(|&slot| {
                        let slot = u32::from(slot);
                        slot >= r.first && slot - r.first < r.count
                    })
                });
            if needs_wave {
                (w.wave_rects, w.wave_slots) = wave_rects(&w.mirror);
            }
        }
        if !patch.is_empty() {
            let placement = w.placement;
            self.gens[placement.layer.band()] += 1;
            if placement.layer == Layer::Page {
                self.mark_page_dirty(placement.rect);
            }
        }
        Ok(())
    }

    fn live_widgets(&self) -> impl Iterator<Item = &Widget> {
        self.widgets.iter().filter_map(|e| e.widget.as_ref())
    }

    pub fn release_page_cache(&mut self) {
        self.page_cache = None;
    }

    pub fn set_page_cache_enabled(&mut self, enabled: bool) {
        self.page_cache_enabled = enabled;
        if !enabled {
            self.page_cache = None;
        }
    }

    pub fn atlas_stats(&self) -> scene_text::AtlasStats {
        self.atlas.stats()
    }

    pub fn take_queue_writes(&mut self) -> QueueWrites {
        let live = self.bands.iter_mut().fold(QueueWrites::default(), |acc, b| acc + b.live.count.writes.take());
        self.writes.take() + self.backdrop.count.writes.take() + live
    }

    pub fn blur_stats(&self) -> BlurStats {
        let live = self.bands.iter().fold(PassStats::default(), |acc, b| PassStats { passes: acc.passes + b.live.count.passes.passes, allocations: acc.allocations + b.live.count.passes.allocations });
        BlurStats { backdrop: self.backdrop.count.passes, live }
    }

    pub fn blur_targets(&self) -> BlurTargets {
        BlurTargets {
            backdrop: self.backdrop.targets(),
            live: self.bands.iter().map(|b| b.live.targets()).sum(),
            bytes: self.backdrop.bytes() + self.bands.iter().map(|b| b.live.bytes()).sum::<u64>(),
        }
    }

    pub fn instance_count(&self) -> usize {
        self.live_widgets().map(|w| w.mirror.order.len()).sum()
    }

    pub fn memory(&self) -> MemoryStats {
        let s = self.atlas.stats();
        let bytes = |n: usize, size: usize| (n * size) as u64;
        let sh = &self.shadow;
        MemoryStats {
            gpu: GpuMemory {
                records: self.records.capacity,
                order: self.order.capacity,
                slots: self.slots.capacity,
                clips: self.clips.capacity,
                widget_table: self.widget_table.capacity,
                glyph_table: self.glyph_table.capacity,
                art_table: self.art_table.capacity,
                ramps: self.ramps.size(),
                lenses: self.lenses.size(),
                uniforms: self.uniforms.size(),
                glyph_atlas: u64::from(self.glyph_layers) * s.page_bytes as u64,
                art_atlas: u64::from(self.art.page) * u64::from(self.art.page) * 4 * u64::from(self.art.layers),
                backdrop: self.backdrop.bytes() + self.page_cache.as_ref().map_or(0, PageCache::bytes),
                live_blur: self.bands.iter().map(|b| b.live.bytes()).sum(),
            },
            cpu: CpuMemory {
                mirrors: self
                    .live_widgets()
                    .map(|w| {
                        bytes(w.mirror.pool.capacity(), size_of::<Record>())
                            + bytes(w.mirror.order.capacity(), 4)
                            + bytes(w.mirror.slots.capacity(), size_of::<SlotRecord>())
                            + bytes(w.mirror.clips.capacity(), size_of::<Rect>())
                            + bytes(w.drawn.capacity(), 4)
                            + bytes(w.held.capacity(), size_of::<Option<InkedGlyph>>())
                    })
                    .sum(),
                shadows: bytes(sh.records.capacity(), size_of::<Record>())
                    + bytes(sh.order.capacity(), 4)
                    + bytes(sh.slots.capacity(), size_of::<SlotRecord>())
                    + bytes(sh.clips.capacity(), 16)
                    + bytes(self.glyph_cpu.capacity(), size_of::<GlyphGpu>())
                    + self.art.cpu_bytes()
                    + bytes(self.ramp_data.capacity(), 16)
                    + bytes(self.lens_data.capacity(), size_of::<LensGpu>()),
            },
        }
    }

    fn write(&mut self, queue: &wgpu::Queue, buffer: &wgpu::Buffer, offset: u64, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        queue.write_buffer(buffer, offset, data);
        self.writes.count(data.len() as u64);
    }

    fn compact(&mut self, device: &wgpu::Device) {
        let lens = |w: &Widget| [w.mirror.pool.len(), w.mirror.order.len(), w.mirror.slots.len(), w.mirror.clips.len()].map(|n| n as u64);
        let headroom = |len: u64, cap: u32, floor: u64| if len <= u64::from(cap) { u64::from(cap) } else { (len.saturating_mul(5) / 4).max(floor).next_power_of_two() };
        let floors = [64u64, 64, 64, 4];
        let mut roomy = [0u64; 4];
        for w in self.widgets.iter().filter_map(|e| e.widget.as_ref()) {
            let (l, caps) = (lens(w), [w.records.cap, w.order.cap, w.slots.cap, w.clips.cap]);
            for k in 0..4 {
                roomy[k] = roomy[k].saturating_add(headroom(l[k], caps[k], floors[k]));
            }
        }
        let exact: [bool; 4] = std::array::from_fn(|k| roomy[k].saturating_mul(SIZES[k]) > self.limits.storage(SIZES[k]));
        let mut next = [0u64; 4];
        for w in self.widgets.iter_mut().filter_map(|e| e.widget.as_mut()) {
            let l = lens(w);
            let ranges = [&mut w.records, &mut w.order, &mut w.slots, &mut w.clips];
            for (k, r) in ranges.into_iter().enumerate() {
                let cap = if exact[k] { l[k] } else { headroom(l[k], r.cap, floors[k]) };
                *r = Range { base: next[k] as u32, cap: cap as u32 };
                next[k] += cap;
            }
            w.dirty = Dirty { full: true, ..Dirty::default() };
        }
        let ceilings: [u64; 4] = std::array::from_fn(|k| self.limits.storage(SIZES[k]));
        let bufs = [&mut self.records, &mut self.order, &mut self.slots, &mut self.clips];
        for (k, b) in bufs.into_iter().enumerate() {
            let need = next[k] * SIZES[k];
            if need > b.capacity {
                b.ensure(device, need, ceilings[k]);
            }
        }
        self.shadow.records.resize((self.records.capacity / 64) as usize, Record::default());
        self.shadow.order.resize((self.order.capacity / 4) as usize, 0);
        self.shadow.slots.resize((self.slots.capacity / SLOT_BYTES) as usize, SlotRecord::IDENTITY);
        self.shadow.clips.resize((self.clips.capacity / 16) as usize, [0.0; 4]);
        self.compact = false;
        self.table_dirty = true;
        self.bind = None;
    }

    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if self.compact {
            self.compact(device);
        }
        let mut spans: [Vec<(u32, u32)>; 4] = Default::default();
        let sh = &mut self.shadow;
        for (i, e) in self.widgets.iter_mut().enumerate() {
            let Some(w) = &mut e.widget else { continue };
            let dirty = std::mem::take(&mut w.dirty);
            let m = &w.mirror;
            let clamp = |runs: Vec<(u32, u32)>, len: usize| -> Vec<(u32, u32)> {
                runs.into_iter().filter_map(|(a, n)| {
                    let n = n.min((len as u32).saturating_sub(a));
                    (n > 0).then_some((a, n))
                }).collect()
            };
            let (rec_runs, ord_runs, slot_runs, clips) = if dirty.full {
                (vec![(0, m.pool.len() as u32)], vec![(0, m.order.len() as u32)], vec![(0, m.slots.len() as u32)], true)
            } else {
                (dirty.records, dirty.order, dirty.slots, dirty.clips)
            };
            for (a, n) in clamp(rec_runs, m.pool.len()) {
                let base = (w.records.base + a) as usize;
                for (dst, r) in sh.records[base..base + n as usize].iter_mut().zip(&m.pool[a as usize..(a + n) as usize]) {
                    *dst = Record { widget: i as u16, ..*r };
                }
                spans[0].push((base as u32, n));
            }
            for (a, n) in clamp(ord_runs, m.order.len()) {
                let base = (w.order.base + a) as usize;
                for (dst, &v) in sh.order[base..base + n as usize].iter_mut().zip(&m.order[a as usize..(a + n) as usize]) {
                    *dst = if v == BLANK { u32::MAX } else { v + w.records.base };
                }
                spans[1].push((base as u32, n));
            }
            for (a, n) in clamp(slot_runs, m.slots.len()) {
                let base = (w.slots.base + a) as usize;
                sh.slots[base..base + n as usize].copy_from_slice(&m.slots[a as usize..(a + n) as usize]);
                spans[2].push((base as u32, n));
            }
            if clips && !m.clips.is_empty() {
                let base = w.clips.base as usize;
                for (dst, c) in sh.clips[base..base + m.clips.len()].iter_mut().zip(&m.clips) {
                    *dst = [c.x0, c.y0, c.x1, c.y1];
                }
                spans[3].push((base as u32, m.clips.len() as u32));
            }
        }
        let [rs, os, ss, cs] = spans;
        let mut stats = QueueWrites::default();
        flush(queue, &self.records.buffer, &self.shadow.records, rs, &mut stats);
        flush(queue, &self.order.buffer, &self.shadow.order, os, &mut stats);
        flush(queue, &self.slots.buffer, &self.shadow.slots, ss, &mut stats);
        flush(queue, &self.clips.buffer, &self.shadow.clips, cs, &mut stats);
        self.writes = self.writes + stats;

        if self.table_dirty {
            let table: Vec<WidgetGpu> = self
                .widgets
                .iter()
                .map(|e| match &e.widget {
                    Some(w) => {
                        let r = w.placement.rect;
                        WidgetGpu {
                            rect: [r.x0, r.y0, r.x1, r.y1],
                            shown: w.shown().to_array(),
                            fraction: w.mirror.fraction,
                            opacity: w.mirror.opacity * w.fade,
                            slot_base: w.slots.base,
                            clip_base: w.clips.base,
                            clip_count: w.mirror.clips.len() as u32,
                            slot_count: w.mirror.slots.len() as u32,
                            overlay: if w.placement.layer == Layer::Detached { 0 } else { w.placement.layer.band() as u32 },
                            pad: 0,
                        }
                    }
                    None => WidgetGpu::default(),
                })
                .collect();
            if self.widget_table.ensure(device, (table.len() * size_of::<WidgetGpu>()) as u64, self.limits.storage(size_of::<WidgetGpu>() as u64)) {
                self.bind = None;
            }
            let buf = self.widget_table.buffer.clone();
            self.write(queue, &buf, 0, bytemuck::cast_slice(&table));
            self.table_dirty = false;
        }

        for up in self.atlas.take_uploads() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.glyph_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: up.x, y: up.y, z: u32::from(up.page) },
                    aspect: wgpu::TextureAspect::All,
                },
                &up.data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(up.w), rows_per_image: None },
                wgpu::Extent3d { width: up.w, height: up.h, depth_or_array_layers: 1 },
            );
            self.writes.count(up.data.len() as u64);
        }
        for (id, e) in self.atlas.take_table() {
            let i = id.index() as usize;
            if self.glyph_cpu.len() <= i {
                self.glyph_cpu.resize(i + 1, GlyphGpu::default());
            }
            self.glyph_cpu[i] = glyph_gpu(e);
            self.glyph_dirty.push(id.index());
        }
        if !self.glyph_dirty.is_empty() {
            if self.glyph_table.ensure(device, (self.glyph_cpu.len() * 16) as u64, self.limits.storage(16)) {
                self.bind = None;
                self.glyph_dirty = vec![0];
                let all = std::mem::take(&mut self.glyph_cpu);
                let buf = self.glyph_table.buffer.clone();
                self.write(queue, &buf, 0, bytemuck::cast_slice(&all));
                self.glyph_cpu = all;
            } else {
                let mut ids = std::mem::take(&mut self.glyph_dirty);
                ids.sort_unstable();
                ids.dedup();
                let runs = merge(ids.iter().map(|&i| (i, 1)).collect());
                let buf = self.glyph_table.buffer.clone();
                for (a, n) in runs {
                    let data: Vec<GlyphGpu> = self.glyph_cpu[a as usize..(a + n) as usize].to_vec();
                    self.write(queue, &buf, u64::from(a) * 16, bytemuck::cast_slice(&data));
                }
            }
            self.glyph_dirty.clear();
        }
        if let Some(layers) = self.art.wanted_layers() {
            let texture = array_texture(device, "scene art atlas", self.art.page, layers, wgpu::TextureFormat::Rgba8Unorm);
            self.art.grown(queue, &mut self.writes, texture);
            self.bind = None;
        }
        if self.art.dirty {
            if self.art_table.ensure(device, (self.art.table.len().max(1) * 32) as u64, self.limits.storage(32)) {
                self.bind = None;
            }
            let data = self.art.table.clone();
            let buf = self.art_table.buffer.clone();
            self.write(queue, &buf, 0, bytemuck::cast_slice(&data));
            self.art.dirty = false;
        }
        if self.ramps_dirty {
            let data = self.ramp_data.clone();
            let buf = self.ramps.clone();
            self.write(queue, &buf, 0, bytemuck::cast_slice(&data));
            self.ramps_dirty = false;
        }
        if self.lenses_dirty {
            let data = self.lens_data.clone();
            let buf = self.lenses.clone();
            self.write(queue, &buf, 0, bytemuck::cast_slice(&data));
            self.lenses_dirty = false;
        }
    }

    fn bind_group(&mut self, device: &wgpu::Device) -> wgpu::BindGroup {
        if let Some(b) = &self.bind {
            return b.clone();
        }
        let glyph_view = self.glyph_texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let art_view = self.art.texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let b = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene marks"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: self.records.buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: self.order.buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: self.widget_table.buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: self.slots.buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: self.clips.buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: self.glyph_table.buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: self.art_table.buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 8, resource: self.ramps.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(&glyph_view) },
                wgpu::BindGroupEntry { binding: 10, resource: wgpu::BindingResource::TextureView(&art_view) },
                wgpu::BindGroupEntry { binding: 11, resource: self.lenses.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 13, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        self.bind = Some(b.clone());
        b
    }

    fn band_bind(&self, device: &wgpu::Device, uniform: &wgpu::Buffer, captures: &[backdrop::Capture]) -> wgpu::BindGroup {
        let placeholder = self.backdrop.placeholder().create_view(&Default::default());
        let views: Vec<wgpu::TextureView> = (0..REGIONS).map(|i| captures.get(i).map_or_else(|| placeholder.clone(), backdrop::Capture::view)).collect();
        let behind = self.backdrop.blurred_view();
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene glass band"),
            layout: &self.band_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&views[0]) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&views[1]) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&views[2]) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&views[3]) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&behind) },
            ],
        })
    }

    fn mark_page_dirty(&mut self, rect: Rect) {
        if self.page_full_dirty {
            return;
        }
        if let Some(px) = rect_to_px(rect) {
            self.page_dirty_rects.push(px);
            if self.page_dirty_rects.len() > 128 {
                self.page_full_dirty = true;
                self.page_dirty_rects.clear();
            }
        }
    }

    fn draw_layer(&self, pass: &mut wgpu::RenderPass<'_>, layer: Layer) {
        for w in self.paint.iter().filter_map(|&i| self.widgets[i as usize].widget.as_ref()) {
            if w.placement.layer != layer || w.mirror.order.is_empty() {
                continue;
            }
            let a = w.order.base;
            pass.draw(0..4, a..a + w.mirror.order.len() as u32);
        }
    }

    fn draw_layer_intersecting(&self, pass: &mut wgpu::RenderPass<'_>, layer: Layer, bounds: [u32; 4]) {
        for w in self.paint.iter().filter_map(|&i| self.widgets[i as usize].widget.as_ref()) {
            if w.placement.layer != layer || w.mirror.order.is_empty() {
                continue;
            }
            let Some(px) = rect_to_px(w.placement.rect) else { continue };
            if px[0] >= bounds[2] || px[2] <= bounds[0] || px[1] >= bounds[3] || px[3] <= bounds[1] {
                continue;
            }
            let a = w.order.base;
            pass.draw(0..4, a..a + w.mirror.order.len() as u32);
        }
    }

    fn page_glass(&self) -> Option<f32> {
        let mut page = self.live_widgets().filter(|w| w.placement.layer == Layer::Page && w.glass.any).map(|w| w.glass.sigma).peekable();
        page.peek().is_some().then(|| page.fold(0.0, f32::max))
    }

    fn plan_band(&self, layers: &[Layer], size: (u32, u32)) -> Option<Vec<Region>> {
        let target = Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
        let mut rects: Vec<(Rect, f32)> = Vec::new();
        for w in self.paint.iter().filter_map(|&i| self.widgets[i as usize].widget.as_ref()) {
            if !layers.contains(&w.placement.layer) || !w.glass.live {
                continue;
            }
            for (quad, s) in live_glass(w, target) {
                let m = (2.0 * s).ceil();
                rects.push((Rect::new(quad.x0 - m, quad.y0 - m, quad.x1 + m, quad.y1 + m), s));
            }
        }
        let regions = regions(rects, size);
        (!regions.is_empty()).then_some(regions)
    }

    pub fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &Target<'_>) {
        self.render_layers(device, queue, encoder, target, true);
    }

    pub fn render_above_page(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &Target<'_>) {
        self.render_layers(device, queue, encoder, target, false);
    }

    pub fn render_backdrop(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &Target<'_>) {
        self.page_cache = None;
        self.page_full_dirty = true;
        self.page_dirty_rects.clear();
        self.bake_backdrop(device, queue, encoder, target.size);
        let mut pass = begin(encoder, target.view, None);
        self.backdrop.draw_sharp(&mut pass);
        self.backdrop_drawn = true;
        self.external_dirty.clear();
    }

    pub fn render_backdrop_and_page(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &Target<'_>,
        scissor: [u32; 4],
    ) {
        if !self.page_cache_enabled {
            self.render_backdrop(device, queue, encoder, target);
            self.render_page(device, queue, encoder, target, scissor);
            return;
        }
        self.bake_backdrop(device, queue, encoder, target.size);
        let [x0, y0, x1, y1] = [
            scissor[0].min(target.size.0),
            scissor[1].min(target.size.1),
            scissor[2].min(target.size.0),
            scissor[3].min(target.size.1),
        ];
        if x1 <= x0 || y1 <= y0 {
            let mut pass = begin(encoder, target.view, None);
            self.backdrop.draw_sharp(&mut pass);
            self.backdrop_drawn = true;
            self.external_dirty.clear();
            return;
        }
        let clipped_scissor = [x0, y0, x1, y1];
        let need_alloc = self.page_cache.as_ref().is_none_or(|c| c.size != target.size);
        if need_alloc {
            let texture = backdrop::texture(
                device,
                "scene page cache",
                target.size.0,
                target.size.1,
                self.format,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            );
            let view = texture.create_view(&Default::default());
            let copy_bind = self.backdrop.bind_copy(device, queue, &view);
            self.page_cache = Some(PageCache {
                texture,
                view,
                copy_bind,
                size: target.size,
                scissor: clipped_scissor,
                backdrop_gen: self.backdrop_gen,
                clock_bits: self.clock.to_bits(),
                valid: false,
            });
        }
        self.send_uniforms(queue, target.size);
        let bind = self.bind_group(device);
        if self.page_band.is_none() {
            self.page_band = Some(self.band_bind(device, &self.page_uniform, &[]));
        }
        let page_band = self.page_band.clone().expect("the page band is bound");
        let full_dirty = std::mem::take(&mut self.page_full_dirty);
        let mut dirty_raw = std::mem::take(&mut self.page_dirty_rects);
        let missing_glyphs = self.atlas.stats().refused > 0;
        let clock_bits = self.clock.to_bits();
        let (full, clock_changed) = {
            let cache = self.page_cache.as_ref().expect("allocated above");
            let full = !cache.valid
                || cache.scissor != clipped_scissor
                || cache.backdrop_gen != self.backdrop_gen
                || full_dirty
                || missing_glyphs;
            (full, cache.clock_bits != clock_bits)
        };
        if !full && clock_changed && self.waves[Layer::Page.band()] > 0 {
            for w in self.paint.iter().filter_map(|&i| self.widgets[i as usize].widget.as_ref()) {
                if w.placement.layer != Layer::Page || w.waves == 0 || w.mirror.order.is_empty() {
                    continue;
                }
                let wr = w.placement.rect;
                let Some(wpx) = rect_to_px(wr) else { continue };
                if wpx[0] >= clipped_scissor[2] || wpx[2] <= clipped_scissor[0] || wpx[1] >= clipped_scissor[3] || wpx[3] <= clipped_scissor[1] {
                    continue;
                }
                if w.wave_rects.is_empty() {
                    dirty_raw.push(wpx);
                } else {
                    for &lr in &w.wave_rects {
                        let global = Rect::new(
                            (wr.x0 + lr.x0).max(wr.x0),
                            (wr.y0 + lr.y0).max(wr.y0),
                            (wr.x0 + lr.x1).min(wr.x1),
                            (wr.y0 + lr.y1).min(wr.y1),
                        );
                        if let Some(px) = rect_to_px(global) {
                            dirty_raw.push(px);
                        }
                    }
                }
            }
        }
        let mut dirty_out: Vec<[u32; 4]> = Vec::new();
        if full {
            let cache = self.page_cache.as_ref().expect("allocated above");
            let mut pass = begin(encoder, &cache.view, None);
            self.backdrop.draw_sharp(&mut pass);
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            pass.set_pipeline(&self.marks);
            pass.set_bind_group(0, &bind, &[]);
            pass.set_bind_group(1, &page_band, &[]);
            self.draw_layer_intersecting(&mut pass, Layer::Page, clipped_scissor);
            drop(pass);
            let cache = self.page_cache.as_mut().expect("allocated above");
            cache.valid = true;
            cache.scissor = clipped_scissor;
            cache.backdrop_gen = self.backdrop_gen;
            cache.clock_bits = clock_bits;
            dirty_out.push(clipped_scissor);
        } else if !dirty_raw.is_empty() {
            let rects = coalesce_dirty_rects(dirty_raw, clipped_scissor);
            let page_area = u64::from(x1 - x0) * u64::from(y1 - y0);
            let dirty_area: u64 = rects.iter().map(|r| u64::from(r[2] - r[0]) * u64::from(r[3] - r[1])).sum();
            if !rects.is_empty() {
                let cache = self.page_cache.as_ref().expect("allocated above");
                let mut pass = begin(encoder, &cache.view, Some(()));
                if rects.len() > 128 || dirty_area.saturating_mul(10) > page_area.saturating_mul(6) {
                    pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                    self.backdrop.draw_sharp(&mut pass);
                    pass.set_pipeline(&self.marks);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.set_bind_group(1, &page_band, &[]);
                    self.draw_layer_intersecting(&mut pass, Layer::Page, clipped_scissor);
                    dirty_out.push(clipped_scissor);
                } else {
                    self.backdrop.draw_sharp_rects(&mut pass, &rects);
                    pass.set_pipeline(&self.marks);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.set_bind_group(1, &page_band, &[]);
                    for d in &rects {
                        pass.set_scissor_rect(d[0], d[1], d[2] - d[0], d[3] - d[1]);
                        self.draw_layer_intersecting(&mut pass, Layer::Page, *d);
                    }
                    dirty_out = rects;
                }
            }
            self.page_cache.as_mut().expect("allocated above").clock_bits = clock_bits;
        } else {
            self.page_cache.as_mut().expect("allocated above").clock_bits = clock_bits;
        }
        let cache = self.page_cache.as_ref().expect("allocated above");
        if let Some(dst) = target.texture
            && dst.usage().contains(wgpu::TextureUsages::COPY_DST)
            && dst.format() == self.format
        {
            encoder.copy_texture_to_texture(
                cache.texture.as_image_copy(),
                dst.as_image_copy(),
                wgpu::Extent3d { width: target.size.0, height: target.size.1, depth_or_array_layers: 1 },
            );
        } else {
            let mut pass = begin(encoder, target.view, None);
            self.backdrop.draw_copy(&mut pass, &cache.copy_bind);
        }
        self.backdrop_drawn = true;
        self.external_dirty = dirty_out;
    }

    fn bake_backdrop(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, size: (u32, u32)) {
        if self.last_size != size {
            self.last_size = size;
            self.backdrop_gen += 1;
        }
        let page = self.page_glass().filter(|_| self.tier.blurs()).map(|sigma| (sigma, self.tier == GlassTier::Lite));
        if self.backdrop.bake(device, queue, encoder, size, page) {
            self.page_band = None;
            self.page_full_dirty = true;
            for b in &mut self.bands {
                b.bind = None;
            }
        }
    }

    fn render_layers(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &Target<'_>, pages: bool) {
        self.bake_backdrop(device, queue, encoder, target.size);
        let blurs = self.tier.blurs();
        let lite = self.tier == GlassTier::Lite;
        let can_copy = target.texture.is_some_and(|t| t.usage().contains(wgpu::TextureUsages::COPY_SRC));
        let format = target.texture.map(wgpu::Texture::format).unwrap_or(self.format);
        let still = target.backdrop || std::mem::take(&mut self.external_still);
        let backdrop_drawn = std::mem::take(&mut self.backdrop_drawn);
        let external_dirty = std::mem::take(&mut self.external_dirty);
        let mut fresh = [0u32; 3];
        let mut source = [0, 1, 2];
        let mut shared: Option<usize> = None;
        for (k, layer) in Layer::ABOVE_PAGE.into_iter().enumerate() {
            let layers = if lite { &Layer::ABOVE_PAGE[k..] } else { &Layer::ABOVE_PAGE[k..=k] };
            let plan = if blurs && can_copy && shared.is_none() { self.plan_band(layers, target.size) } else { None };
            if let Some(from) = shared {
                source[k] = from;
            } else if lite && plan.is_some() {
                shared = Some(k);
            }
            let band = &mut self.bands[k];
            let gpu = match &plan {
                Some(regions) => {
                    let shaped: Vec<([u32; 4], BlurShape)> = regions.iter().map(|r| (r.rect, BlurShape::of(r.sigma[1], 1.0, lite))).collect();
                    let rebuilt = band.live.ensure(device, queue, format, &shaped);
                    if rebuilt {
                        band.bind = None;
                        band.seen.clear();
                    }
                    band.seen.resize(shaped.len(), None);
                    let mut mask = 0u32;
                    for (i, &(rect, shape)) in shaped.iter().enumerate() {
                        let touches_external = external_dirty.iter().any(|ext| {
                            rect[0] < ext[2] && rect[2] > ext[0] && rect[1] < ext[3] && rect[3] > ext[1]
                        });
                        let pure_backdrop = !still && backdrop_drawn && !touches_external;
                        let beneath: u64 = if pure_backdrop {
                            self.backdrop_gen + self.gens[1..layer.band()].iter().sum::<u64>()
                        } else {
                            self.backdrop_gen + self.gens[..layer.band()].iter().sum::<u64>()
                        };
                        let key = (beneath, !pure_backdrop, rect, shape);
                        if !((still || pure_backdrop) && band.seen[i] == Some(key)) {
                            mask |= 1u32 << i;
                        }
                        band.seen[i] = Some(key);
                    }
                    fresh[k] = mask;
                    let mut g = BandGpu { count: regions.len() as u32, ..BandGpu::default() };
                    for (i, r) in regions.iter().enumerate() {
                        g.rects[i] = r.rect.map(|v| v as f32);
                        [g.low[i], g.high[i]] = r.sigma;
                    }
                    g
                }
                None => {
                    if band.live.clear() {
                        band.bind = None;
                    }
                    band.seen.clear();
                    BandGpu::default()
                }
            };
            if band.sent != Some(gpu) {
                queue.write_buffer(&band.uniform, 0, bytemuck::bytes_of(&gpu));
                self.writes.count(size_of::<BandGpu>() as u64);
                band.sent = Some(gpu);
            }
        }
        self.send_uniforms(queue, target.size);
        let bind = self.bind_group(device);
        if self.page_band.is_none() {
            self.page_band = Some(self.band_bind(device, &self.page_uniform, &[]));
        }
        for k in 0..self.bands.len() {
            if self.bands[k].bind.is_none() {
                let b = self.band_bind(device, &self.bands[k].uniform, self.bands[k].live.captures());
                self.bands[k].bind = Some(b);
            }
        }
        let page_band = self.page_band.clone().expect("the page band is bound");
        let band_binds: Vec<wgpu::BindGroup> = self.bands.iter().map(|b| b.bind.clone().expect("every band is bound")).collect();
        let mut pass = begin(encoder, target.view, if target.backdrop { None } else { Some(()) });
        if target.backdrop {
            self.backdrop.draw_sharp(&mut pass);
        }
        pass.set_pipeline(&self.marks);
        pass.set_bind_group(0, &bind, &[]);
        pass.set_bind_group(1, &page_band, &[]);
        if pages {
            self.draw_layer(&mut pass, Layer::Page);
        }
        for (k, layer) in Layer::ABOVE_PAGE.into_iter().enumerate() {
            if fresh[k] != 0
                && let Some(texture) = target.texture
            {
                drop(pass);
                self.bands[k].live.capture(encoder, texture, fresh[k]);
                pass = begin(encoder, target.view, Some(()));
                pass.set_pipeline(&self.marks);
                pass.set_bind_group(0, &bind, &[]);
            }
            pass.set_bind_group(1, &band_binds[source[k]], &[]);
            self.draw_layer(&mut pass, layer);
        }
    }

    fn send_uniforms(&mut self, queue: &wgpu::Queue, size: (u32, u32)) {
        let uniforms = UniformGpu {
            page: [size.0 as f32, size.1 as f32],
            tier: match self.tier {
                GlassTier::Full => 0,
                GlassTier::Flat => 1,
                GlassTier::Lite => 2,
                GlassTier::Solid => 3,
            },
            pad0: 0,
            text_gamma: self.text_gamma,
            saturation: self.backdrop.saturation(),
            clock: if self.waving() { self.clock as f32 } else { 0.0 },
        };
        if self.sent_uniforms.is_none_or(|s| bytemuck::bytes_of(&s) != bytemuck::bytes_of(&uniforms)) {
            self.write(queue, &self.uniforms.clone(), 0, bytemuck::bytes_of(&uniforms));
            self.sent_uniforms = Some(uniforms);
        }
    }

    pub fn render_page(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &Target<'_>, scissor: [u32; 4]) {
        let [x0, y0, x1, y1] = scissor;
        let (x1, y1) = (x1.min(target.size.0), y1.min(target.size.1));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.mark_external_dirty([x0, y0, x1, y1]);
        if self.sent_uniforms.is_none_or(|s| s.page != [target.size.0 as f32, target.size.1 as f32]) {
            self.send_uniforms(queue, target.size);
        }
        let bind = self.bind_group(device);
        if self.page_band.is_none() {
            self.page_band = Some(self.band_bind(device, &self.page_uniform, &[]));
        }
        let page_band = self.page_band.clone().expect("the page band is bound");
        let mut pass = begin(encoder, target.view, Some(()));
        pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
        pass.set_pipeline(&self.marks);
        pass.set_bind_group(0, &bind, &[]);
        pass.set_bind_group(1, &page_band, &[]);
        self.draw_layer_intersecting(&mut pass, Layer::Page, [x0, y0, x1, y1]);
    }

    pub fn render_widgets(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &Target<'_>, widgets: &[WidgetId], scissor: Option<[u32; 4]>) {
        let drawn: Vec<(u32, u32)> = widgets
            .iter()
            .filter_map(|id| self.live(*id).ok())
            .filter_map(|i| self.widgets[i].widget.as_ref())
            .filter(|w| !w.mirror.order.is_empty())
            .map(|w| (w.order.base, w.mirror.order.len() as u32))
            .collect();
        if drawn.is_empty() {
            return;
        }
        let same_page = self.sent_uniforms.is_some_and(|s| s.page == [target.size.0 as f32, target.size.1 as f32]);
        if !same_page {
            self.send_uniforms(queue, target.size);
        }
        let bind = self.bind_group(device);
        if self.page_band.is_none() {
            self.page_band = Some(self.band_bind(device, &self.page_uniform, &[]));
        }
        let page_band = self.page_band.clone().expect("the page band is bound");
        let mut pass = begin(encoder, target.view, Some(()));
        if let Some([x0, y0, x1, y1]) = scissor {
            let (x1, y1) = (x1.min(target.size.0), y1.min(target.size.1));
            if x1 <= x0 || y1 <= y0 {
                return;
            }
            self.mark_external_dirty([x0, y0, x1, y1]);
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
        } else {
            self.mark_external_dirty([0, 0, target.size.0, target.size.1]);
        }
        pass.set_pipeline(&self.marks);
        pass.set_bind_group(0, &bind, &[]);
        pass.set_bind_group(1, &page_band, &[]);
        for (base, len) in drawn {
            pass.draw(0..4, base..base + len);
        }
    }
}

fn rect_to_px(r: Rect) -> Option<[u32; 4]> {
    if !r.x0.is_finite() || !r.y0.is_finite() || !r.x1.is_finite() || !r.y1.is_finite() {
        return None;
    }
    let x0 = (r.x0.floor().max(0.0) as u32).saturating_sub(1);
    let y0 = (r.y0.floor().max(0.0) as u32).saturating_sub(1);
    let x1 = (r.x1.ceil().max(0.0) as u32).saturating_add(1);
    let y1 = (r.y1.ceil().max(0.0) as u32).saturating_add(1);
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
}

fn coalesce_dirty_rects(rects: Vec<[u32; 4]>, clip: [u32; 4]) -> Vec<[u32; 4]> {
    let mut out: Vec<[u32; 4]> = Vec::new();
    for r in rects {
        let mut cur = [r[0].max(clip[0]), r[1].max(clip[1]), r[2].min(clip[2]), r[3].min(clip[3])];
        if cur[2] <= cur[0] || cur[3] <= cur[1] {
            continue;
        }
        while let Some(i) = out.iter().position(|o| o[0] <= cur[2] && cur[0] <= o[2] && o[1] <= cur[3] && cur[1] <= o[3]) {
            let o = out.swap_remove(i);
            cur = [cur[0].min(o[0]), cur[1].min(o[1]), cur[2].max(o[2]), cur[3].max(o[3])];
        }
        out.push(cur);
    }
    out
}

fn wave_rects(m: &Presented) -> (Vec<Rect>, Vec<u16>) {
    let mut out: Vec<Rect> = Vec::new();
    let mut slots: Vec<u16> = Vec::new();
    let xf = |s: &SlotRecord, x: f32, y: f32| (x * s.scale[0] + s.translate[0], y * s.scale[1] + s.translate[1]);
    for &o in &m.order {
        if o == BLANK {
            continue;
        }
        let Some(r) = m.pool.get(o as usize) else { continue };
        let s = m.slot(r.slot);
        let turning = r.kind == kind::SECTOR && r.b[3] > 0.0;
        let waving = s.wave().is_some();
        if !turning && !waving {
            continue;
        }
        if !slots.contains(&r.slot) {
            slots.push(r.slot);
        }
        let a = [
            r.a[0] + s.nudge[0],
            r.a[1] + s.nudge[1],
            r.a[2] + s.nudge[2],
            r.a[3] + s.nudge[3],
        ];
        let f = if (r.flags & 1) == 0 {
            a
        } else {
            [
                r.f[0] + s.nudge[0],
                r.f[1] + s.nudge[1],
                r.f[2] + s.nudge[2],
                r.f[3] + s.nudge[3],
            ]
        };
        let rect = match r.kind {
            kind::SECTOR => {
                let c = xf(&s, r.b[0], r.b[1]);
                let ro = a[1].max(f[1]).max(0.0) + 1.0;
                Rect::new(c.0 - ro, c.1 - ro, c.0 + ro, c.1 + ro)
            }
            kind::RECT | kind::ART | kind::HATCH | kind::GLASS => {
                let p0 = xf(&s, a[0], a[1]);
                let p1 = xf(&s, a[2], a[3]);
                let q0 = xf(&s, f[0], f[1]);
                let q1 = xf(&s, f[2], f[3]);
                Rect::new(
                    p0.0.min(p1.0).min(q0.0).min(q1.0) - 1.0,
                    p0.1.min(p1.1).min(q0.1).min(q1.1) - 1.0,
                    p0.0.max(p1.0).max(q0.0).max(q1.0) + 1.0,
                    p0.1.max(p1.1).max(q0.1).max(q1.1) + 1.0,
                )
            }
            kind::CAPSULE => {
                let p0 = xf(&s, a[0], a[1]);
                let p1 = xf(&s, a[2], a[3]);
                let q0 = xf(&s, f[0], f[1]);
                let q1 = xf(&s, f[2], f[3]);
                let pad = r.b[0].max(0.0) + 1.0;
                Rect::new(
                    p0.0.min(p1.0).min(q0.0).min(q1.0) - pad,
                    p0.1.min(p1.1).min(q0.1).min(q1.1) - pad,
                    p0.0.max(p1.0).max(q0.0).max(q1.0) + pad,
                    p0.1.max(p1.1).max(q0.1).max(q1.1) + pad,
                )
            }
            kind::SHADOW => {
                let p0 = xf(&s, a[0], a[1]);
                let p1 = xf(&s, a[2], a[3]);
                let pad = 3.0 * r.b[1].max(0.5);
                Rect::new(p0.0.min(p1.0) - pad, p0.1.min(p1.1) - pad, p0.0.max(p1.0) + pad, p0.1.max(p1.1) + pad)
            }
            _ => return (Vec::new(), Vec::new()),
        };
        let mut cur = match usize::from(r.clip) {
            0 => rect,
            c if c > m.clips.len() => continue,
            c => {
                let k = m.clips[c - 1];
                Rect::new(rect.x0.max(k.x0), rect.y0.max(k.y0), rect.x1.min(k.x1), rect.y1.min(k.y1))
            }
        };
        if cur.x1 <= cur.x0 || cur.y1 <= cur.y0 {
            continue;
        }
        while let Some(i) = out.iter().position(|o| o.x0 <= cur.x1 && cur.x0 <= o.x1 && o.y0 <= cur.y1 && cur.y0 <= o.y1) {
            let o = out.swap_remove(i);
            cur = Rect::new(cur.x0.min(o.x0), cur.y0.min(o.y0), cur.x1.max(o.x1), cur.y1.max(o.y1));
        }
        out.push(cur);
        if out.len() > 8 {
            return (Vec::new(), Vec::new());
        }
    }
    (out, slots)
}

fn glass_use(m: &Presented) -> GlassUse {
    m.pool.iter().filter(|r| r.kind == kind::GLASS).fold(GlassUse::default(), |g, r| GlassUse { sigma: g.sigma.max(r.f[3]), live: g.live || r.f[2] > 0.5, any: true })
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Region {
    rect: [u32; 4],
    sigma: [f32; 2],
}

fn regions(rects: Vec<(Rect, f32)>, size: (u32, u32)) -> Vec<Region> {
    let area = |r: &Rect| (r.x1 - r.x0).max(0.0) * (r.y1 - r.y0).max(0.0);
    let union = |a: &Rect, b: &Rect| Rect::new(a.x0.min(b.x0), a.y0.min(b.y0), a.x1.max(b.x1), a.y1.max(b.y1));
    let meets = |a: &Rect, b: &Rect| a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1;
    let absorb = |out: &mut Vec<(Rect, [f32; 2])>, mut r: Rect, sigma: [f32; 2]| {
        while let Some(i) = out.iter().position(|(o, s)| *s == sigma && meets(o, &r)) {
            r = union(&out.swap_remove(i).0, &r);
        }
        out.push((r, sigma));
    };
    let mut out: Vec<(Rect, [f32; 2])> = Vec::new();
    for (r, sigma) in rects {
        let r = Rect::new(r.x0.max(0.0), r.y0.max(0.0), r.x1.min(size.0 as f32), r.y1.min(size.1 as f32));
        if area(&r) > 0.0 {
            absorb(&mut out, r, [sigma; 2]);
        }
    }
    while out.len() > REGIONS {
        let mut best = ((true, f32::INFINITY), 0, 1);
        for i in 0..out.len() {
            for j in i + 1..out.len() {
                let grown = area(&union(&out[i].0, &out[j].0)) - area(&out[i].0) - area(&out[j].0);
                let cost = (out[i].1 != out[j].1, grown);
                if cost < best.0 {
                    best = (cost, i, j);
                }
            }
        }
        let b = out.swap_remove(best.2);
        let a = out.swap_remove(best.1);
        absorb(&mut out, union(&a.0, &b.0), [a.1[0].min(b.1[0]), a.1[1].max(b.1[1])]);
    }
    let fit = |from: f32, to: f32, max: u32| -> (u32, u32) {
        let a = from.floor().max(0.0) as u32;
        let b = (to.ceil() as u32).min(max);
        let len = (b - a).next_multiple_of(REGION_STEP).min(max);
        let start = a.min(max - len);
        (start, start + len)
    };
    let fitted = |r: &Rect| {
        let (x0, x1) = fit(r.x0, r.x1, size.0);
        let (y0, y1) = fit(r.y0, r.y1, size.1);
        Rect::new(x0 as f32, y0 as f32, x1 as f32, y1 as f32)
    };
    let overlaps = |a: &Rect, b: &Rect| a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1;
    let mut fit_all: Vec<(Rect, [f32; 2])> = out.iter().map(|(r, s)| (fitted(r), *s)).collect();
    while let Some((i, j)) = (0..fit_all.len()).flat_map(|i| (i + 1..fit_all.len()).map(move |j| (i, j))).find(|&(i, j)| fit_all[i].1 == fit_all[j].1 && overlaps(&fit_all[i].0, &fit_all[j].0)) {
        let b = fit_all.swap_remove(j);
        let a = fit_all.swap_remove(i);
        fit_all.push((fitted(&union(&a.0, &b.0)), a.1));
    }
    let mut regions: Vec<Region> = fit_all.iter().map(|(r, s)| Region { rect: [r.x0 as u32, r.y0 as u32, r.x1 as u32, r.y1 as u32], sigma: *s }).filter(|r| r.rect[2] > r.rect[0] && r.rect[3] > r.rect[1]).collect();
    regions.sort_unstable_by(|a, b| a.rect.cmp(&b.rect).then(a.sigma[1].total_cmp(&b.sigma[1])));
    regions
}

fn live_glass(w: &Widget, target: Rect) -> impl Iterator<Item = (Rect, f32)> + '_ {
    let m = &w.mirror;
    let org = w.placement.rect;
    m.order.iter().filter(move |_| m.opacity * w.fade > 0.0).filter(|&&o| o != BLANK).map(|&o| &m.pool[o as usize]).filter_map(move |r| {
        if r.kind != kind::GLASS || r.f[2] <= 0.5 {
            return None;
        }
        let s = m.slot(r.slot);
        if s.opacity <= 0.0 {
            return None;
        }
        let at = |x: f32, y: f32| (org.x0 + x * s.scale[0] + s.translate[0], org.y0 + y * s.scale[1] + s.translate[1]);
        let (p, q) = (at(r.a[0], r.a[1]), at(r.a[2], r.a[3]));
        let mut quad = Rect::new(p.0.min(q.0) - 1.0, p.1.min(q.1) - 1.0, p.0.max(q.0) + 1.0, p.1.max(q.1) + 1.0);
        let shown = w.shown();
        let mut clip = Rect::new(shown.x0.max(target.x0), shown.y0.max(target.y0), shown.x1.min(target.x1), shown.y1.min(target.y1));
        match usize::from(r.clip) {
            0 => {}
            c if c > m.clips.len() => return None,
            c => {
                let k = m.clips[c - 1];
                clip = Rect::new(clip.x0.max(org.x0 + k.x0), clip.y0.max(org.y0 + k.y0), clip.x1.min(org.x0 + k.x1), clip.y1.min(org.y0 + k.y1));
            }
        }
        quad = Rect::new(quad.x0.max(clip.x0), quad.y0.max(clip.y0), quad.x1.min(clip.x1), quad.y1.min(clip.y1));
        let covers_a_centre = |from: f32, to: f32| (from - 0.5).ceil() + 0.5 < to;
        (covers_a_centre(quad.x0, quad.x1) && covers_a_centre(quad.y0, quad.y1)).then_some((quad, r.f[3]))
    })
}

fn begin<'e>(encoder: &'e mut wgpu::CommandEncoder, view: &'e wgpu::TextureView, load: Option<()>) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("scene"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: if load.is_some() { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::BLACK) },
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

fn inked(r: &Record) -> InkedGlyph {
    InkedGlyph { id: GlyphId(r.color2), ink: Ink::of_tint(r.color) }
}

const MISSING_GLYPH: u32 = 1 << 31;

fn glyph_gpu(e: AtlasEntry) -> GlyphGpu {
    GlyphGpu {
        xy: u32::from(e.x) | (u32::from(e.y) << 16),
        wh: u32::from(e.w) | (u32::from(e.h) << 16),
        lt: u32::from(e.left as u16) | (u32::from(e.top as u16) << 16),
        page: u32::from(e.page) | if e.missing { MISSING_GLYPH } else { 0 },
    }
}

#[cfg(test)]
mod page_cache_tests {
    use super::*;

    #[test]
    fn coalesce_dirty_rects_and_wave_rects_bound_animated_marks() {
        let merged = coalesce_dirty_rects(
            vec![[10, 10, 40, 40], [30, 20, 60, 50], [200, 200, 220, 220], [500, 500, 600, 600], [5, 5, 5, 10]],
            [0, 0, 300, 300],
        );
        assert_eq!(merged.len(), 2, "overlapping rects merge, out-of-bounds and empty rects drop: {merged:?}");
        assert!(merged.contains(&[10, 10, 60, 50]));
        assert!(merged.contains(&[200, 200, 220, 220]));

        let static_rect = Record { kind: kind::RECT, slot: 0, a: [0.0, 0.0, 300.0, 200.0], ..Record::default() };
        let waving_dot = Record { kind: kind::RECT, slot: 1, a: [20.0, 12.0, 28.0, 20.0], ..Record::default() };
        let spinner = Record { kind: kind::SECTOR, slot: 0, a: [4.0, 10.0, 0.0, 0.0], b: [100.0, 50.0, 0.0, 1.5], ..Record::default() };
        let waving_slot = SlotRecord { wave: [0.25, 1.5], ..SlotRecord::IDENTITY };
        let presented = Presented {
            pool: vec![Record::default(), static_rect, waving_dot, spinner],
            order: vec![1, 2, 3],
            slots: vec![SlotRecord::IDENTITY, waving_slot],
            clips: Vec::new(),
            fraction: 0.0,
            opacity: 1.0,
        };
        let (rects, slots) = wave_rects(&presented);
        assert_eq!(rects.len(), 2, "only the waving dot and turning sector produce dirty rects: {rects:?}");
        assert_eq!(slots, vec![1, 0], "wave_slots tracks slots referenced by animated marks");
        assert!(rects.iter().all(|r| r.width() < 30.0 && r.height() < 30.0), "bounds stay tight around animated marks rather than the 300x200 static panel");
    }
}
