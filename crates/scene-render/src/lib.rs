mod apply;
mod backdrop;
mod gpu;

pub use apply::{Buffer, PatchError};
pub use backdrop::{BackdropSpec, Light, PassStats};
pub use scene_style::GlassTier;

use apply::{BLANK, Known, grown};
use backdrop::{Backdrop, LiveBlur};
use gpu::{ArtGpu, GlyphGpu, Grow, UniformGpu, WidgetGpu};
use scene_marks::record::{kind, Record, SlotRecord};
use scene_marks::{ArtId, GlyphId, Patch, Presented, RampId, Rect};
use scene_text::{AtlasEntry, GlyphAtlas, Ink, InkedGlyph, TextSystem};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    Page,
    Overlay,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Placement {
    pub rect: Rect,
    pub layer: Layer,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct WidgetId {
    index: u32,
    generation: u32,
}

pub const MAX_WIDGETS: usize = 1 << 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RenderError {
    StaleWidget(WidgetId),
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
        std::fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for RenderError {}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArtError {
    EmptyImage { width: u32, height: u32 },
    PixelBytes { expected: u64, got: usize },
    LargerThanPage { width: u32, height: u32, page: u32 },
    AtlasFull,
}

impl std::fmt::Display for ArtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for ArtError {}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RendererOptions {
    pub glyph_page: u32,
    pub glyph_budget: usize,
    pub art_page: u32,
    pub art_budget: usize,
}

impl Default for RendererOptions {
    fn default() -> Self {
        Self { glyph_page: 1024, glyph_budget: 8 << 20, art_page: 1024, art_budget: 8 << 20 }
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
pub struct GpuMemory {
    pub records: u64,
    pub order: u64,
    pub slots: u64,
    pub clips: u64,
    pub widget_table: u64,
    pub glyph_table: u64,
    pub art_table: u64,
    pub ramps: u64,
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
    pub fn total(&self) -> u64 {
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

struct Widget {
    placement: Placement,
    mirror: Presented,
    records: Range,
    order: Range,
    slots: Range,
    clips: Range,
    dirty: Dirty,
    drawn: Vec<u32>,
    held: Vec<Option<InkedGlyph>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ArtPlace {
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    layer: u32,
}

struct ArtAtlas {
    page: u32,
    layers: u32,
    shelf: (u32, u32, u32, u32),
    table: Vec<ArtGpu>,
    places: Vec<Option<ArtPlace>>,
    known: Vec<bool>,
    texture: wgpu::Texture,
    dirty: bool,
}

struct Entry {
    generation: u32,
    widget: Option<Widget>,
}

pub struct Renderer {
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
    next: [u32; 4],
    compact: bool,
    table_dirty: bool,
    bind: Option<wgpu::BindGroup>,
    backdrop: Backdrop,
    live: LiveBlur,
    tier: GlassTier,
    text_gamma: [f32; 2],
    writes: QueueWrites,
    shadow: Shadow,
    sent_uniforms: Option<UniformGpu>,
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
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: layers.max(2) },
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

impl Renderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, options: RendererOptions, text: Arc<TextSystem>) -> Self {
        assert!(!format.is_srgb(), "the presenter composites sRGB-encoded values and draws to a non-sRGB target");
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
                texture_entry(9, wgpu::TextureViewDimension::D2Array, false),
                texture_entry(10, wgpu::TextureViewDimension::D2Array, true),
                texture_entry(11, wgpu::TextureViewDimension::D2, true),
                texture_entry(12, wgpu::TextureViewDimension::D2, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 13,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene marks"),
            bind_group_layouts: &[Some(&layout)],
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
            cache: None,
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
        let atlas = GlyphAtlas::new(options.glyph_page, options.glyph_budget);
        let glyph_texture =
            array_texture(device, "scene glyph atlas", options.glyph_page, atlas.max_pages() as u32, wgpu::TextureFormat::R8Unorm);
        let art_layers = (options.art_budget / (options.art_page as usize * options.art_page as usize * 4)).max(1) as u32;
        let art = ArtAtlas {
            page: options.art_page,
            layers: art_layers,
            shelf: (0, 0, 0, 0),
            table: Vec::new(),
            places: Vec::new(),
            known: Vec::new(),
            texture: array_texture(device, "scene art atlas", options.art_page, art_layers, wgpu::TextureFormat::Rgba8Unorm),
            dirty: true,
        };
        let backdrop = Backdrop::new(device, format);
        let live = backdrop.live();
        Renderer {
            format,
            records: Grow::new(device, "scene records", storage, 64 << 10),
            order: Grow::new(device, "scene order", storage, 16 << 10),
            slots: Grow::new(device, "scene slots", storage, 8 << 10),
            clips: Grow::new(device, "scene clips", storage, 4 << 10),
            widget_table: Grow::new(device, "scene widgets", storage, 4 << 10),
            glyph_table: Grow::new(device, "scene glyph table", storage, 16 << 10),
            art_table: Grow::new(device, "scene art table", storage, 1 << 10),
            backdrop,
            live,
            marks,
            layout,
            sampler,
            uniforms,
            ramps,
            ramp_data,
            ramps_dirty: true,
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
            next: [0; 4],
            compact: false,
            table_dirty: true,
            bind: None,
            tier: GlassTier::Full,
            text_gamma: TEXT_GAMMA,
            writes: QueueWrites::default(),
            shadow: Shadow::default(),
            sent_uniforms: None,
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn text(&self) -> &Arc<TextSystem> {
        &self.text
    }

    pub fn add_widget(&mut self, placement: Placement) -> Result<WidgetId, RenderError> {
        let w = Widget {
            placement,
            mirror: Presented::default(),
            records: Range::default(),
            order: Range::default(),
            slots: Range::default(),
            clips: Range::default(),
            dirty: Dirty { full: true, ..Dirty::default() },
            drawn: Vec::new(),
            held: Vec::new(),
        };
        let index = match self.widgets.iter().position(|e| e.widget.is_none()) {
            Some(i) => i,
            None if self.widgets.len() < MAX_WIDGETS => {
                self.widgets.push(Entry { generation: 0, widget: None });
                self.widgets.len() - 1
            }
            None => return Err(RenderError::TooManyWidgets { limit: MAX_WIDGETS }),
        };
        self.widgets[index].widget = Some(w);
        self.table_dirty = true;
        self.paint.push(index as u32);
        Ok(WidgetId { index: index as u32, generation: self.widgets[index].generation })
    }

    fn live(&self, id: WidgetId) -> Result<usize, RenderError> {
        match self.widgets.get(id.index as usize) {
            Some(e) if e.generation == id.generation && e.widget.is_some() => Ok(id.index as usize),
            _ => Err(RenderError::StaleWidget(id)),
        }
    }

    pub fn raise(&mut self, id: WidgetId) -> Result<(), RenderError> {
        self.live(id)?;
        if let Some(k) = self.paint.iter().position(|&i| i == id.index) {
            self.paint.remove(k);
            self.paint.push(id.index);
        }
        Ok(())
    }

    pub fn set_placement(&mut self, id: WidgetId, placement: Placement) -> Result<(), RenderError> {
        let i = self.live(id)?;
        let w = self.widgets[i].widget.as_mut().expect("live widget");
        if w.placement != placement {
            w.placement = placement;
            self.table_dirty = true;
        }
        Ok(())
    }

    pub fn remove_widget(&mut self, id: WidgetId) -> Result<(), RenderError> {
        let i = self.live(id)?;
        let e = &mut self.widgets[i];
        let w = e.widget.take().expect("live widget");
        e.generation = e.generation.wrapping_add(1);
        for g in w.held.into_iter().flatten() {
            self.atlas.release(g);
        }
        self.atlas.retry(&self.text);
        self.paint.retain(|&p| p != id.index);
        self.table_dirty = true;
        Ok(())
    }

    pub fn set_tier(&mut self, tier: GlassTier) {
        self.tier = tier;
    }

    pub fn set_text_gamma(&mut self, dark_ink: f32, light_ink: f32) {
        self.text_gamma = [dark_ink, light_ink];
    }

    pub fn set_backdrop(&mut self, spec: BackdropSpec) {
        self.backdrop.set(spec);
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
    }

    pub fn set_art(&mut self, queue: &wgpu::Queue, id: ArtId, width: u32, height: u32, rgba: &[u8]) -> Result<(), ArtError> {
        if width == 0 || height == 0 {
            return Err(ArtError::EmptyImage { width, height });
        }
        let expected = u64::from(width) * u64::from(height) * 4;
        if expected != rgba.len() as u64 {
            return Err(ArtError::PixelBytes { expected, got: rgba.len() });
        }
        let a = &mut self.art;
        if width > a.page.saturating_sub(2) || height > a.page.saturating_sub(2) {
            return Err(ArtError::LargerThanPage { width, height, page: a.page });
        }
        let (pw, ph) = (width + 2, height + 2);
        let i = id.0 as usize;
        let reuse = a.places.get(i).copied().flatten().filter(|p| p.width == width && p.height == height);
        let place = match reuse {
            Some(p) => p,
            None => {
                let (mut x, mut y, mut row, mut layer) = a.shelf;
                if x + pw > a.page {
                    x = 0;
                    y += row;
                    row = 0;
                }
                if y + ph > a.page {
                    x = 0;
                    y = 0;
                    row = 0;
                    layer += 1;
                }
                if layer >= a.layers {
                    return Err(ArtError::AtlasFull);
                }
                a.shelf = (x + pw, y, row.max(ph), layer);
                ArtPlace { width, height, x, y, layer }
            }
        };
        let mut padded = vec![0u8; (pw * ph * 4) as usize];
        for py in 0..ph {
            let sy = py.saturating_sub(1).min(height - 1);
            for px in 0..pw {
                let sx = px.saturating_sub(1).min(width - 1);
                let s = ((sy * width + sx) * 4) as usize;
                let d = ((py * pw + px) * 4) as usize;
                padded[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
            }
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &a.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: place.x, y: place.y, z: place.layer },
                aspect: wgpu::TextureAspect::All,
            },
            &padded,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pw * 4), rows_per_image: None },
            wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
        );
        self.writes.count(padded.len() as u64);
        if a.table.len() <= i {
            a.table.resize(i + 1, ArtGpu::default());
            a.places.resize(i + 1, None);
            a.known.resize(i + 1, false);
        }
        let (x, y) = (place.x, place.y);
        a.table[i] = ArtGpu {
            rect: [(x + 1) as f32, (y + 1) as f32, (x + 1 + width) as f32, (y + 1 + height) as f32],
            layer: place.layer,
            pad: [0; 3],
        };
        a.places[i] = Some(place);
        a.known[i] = true;
        a.dirty = true;
        Ok(())
    }

    pub fn apply(&mut self, id: WidgetId, patch: &Patch) -> Result<(), RenderError> {
        let i = self.live(id)?;
        let w = self.widgets[i].widget.as_mut().expect("live widget");
        {
            let glyphs = self.text.glyphs();
            let known = Known { glyphs: &glyphs, art: &self.art.known, ramps: &self.ramps_known };
            apply::validate(&w.mirror, patch, &known)?;
        }
        let (touched, outgoing, incoming) = (&mut self.touched, &mut self.outgoing, &mut self.incoming);
        let lens = apply::commit(&mut w.mirror, &mut w.drawn, touched, patch);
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
        for g in incoming.drain(..) {
            self.atlas.acquire(g, &self.text);
        }
        self.atlas.retry(&self.text);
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
        Ok(())
    }

    fn live_widgets(&self) -> impl Iterator<Item = &Widget> {
        self.widgets.iter().filter_map(|e| e.widget.as_ref())
    }

    pub fn atlas_stats(&self) -> scene_text::AtlasStats {
        self.atlas.stats()
    }

    pub fn take_queue_writes(&mut self) -> QueueWrites {
        self.writes.take() + self.backdrop.count.writes.take() + self.live.count.writes.take()
    }

    pub fn blur_stats(&self) -> BlurStats {
        BlurStats { backdrop: self.backdrop.count.passes, live: self.live.count.passes }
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
                uniforms: self.uniforms.size(),
                glyph_atlas: (s.max_pages.max(2) * s.page_bytes) as u64,
                art_atlas: u64::from(self.art.page) * u64::from(self.art.page) * 4 * u64::from(self.art.layers.max(2)),
                backdrop: self.backdrop.bytes(),
                live_blur: self.live.bytes(),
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
                    + bytes(self.art.table.capacity(), size_of::<ArtGpu>())
                    + bytes(self.ramp_data.capacity(), 16),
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
        let grow = |len: usize, cap: u32| {
            if len as u32 <= cap { cap } else { ((len as u32 * 5 / 4).max(64)).next_power_of_two() }
        };
        let mut next = [0u32; 4];
        for w in self.widgets.iter_mut().filter_map(|e| e.widget.as_mut()) {
            let caps = [
                grow(w.mirror.pool.len(), w.records.cap),
                grow(w.mirror.order.len(), w.order.cap),
                grow(w.mirror.slots.len(), w.slots.cap),
                grow(w.mirror.clips.len(), w.clips.cap.max(4)),
            ];
            let ranges = [&mut w.records, &mut w.order, &mut w.slots, &mut w.clips];
            for (i, r) in ranges.into_iter().enumerate() {
                *r = Range { base: next[i], cap: caps[i] };
                next[i] += caps[i];
            }
            w.dirty = Dirty { full: true, ..Dirty::default() };
        }
        let sizes = [64u64, 4, 32, 16];
        let bufs = [&mut self.records, &mut self.order, &mut self.slots, &mut self.clips];
        for (i, b) in bufs.into_iter().enumerate() {
            let need = u64::from(next[i]) * sizes[i];
            if need > b.capacity {
                b.ensure(device, need * 3 / 2);
            }
        }
        self.shadow.records.resize((self.records.capacity / 64) as usize, Record::default());
        self.shadow.order.resize((self.order.capacity / 4) as usize, 0);
        self.shadow.slots.resize((self.slots.capacity / 32) as usize, SlotRecord::IDENTITY);
        self.shadow.clips.resize((self.clips.capacity / 16) as usize, [0.0; 4]);
        self.next = next;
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
                            fraction: w.mirror.fraction,
                            opacity: w.mirror.opacity,
                            slot_base: w.slots.base,
                            clip_base: w.clips.base,
                            clip_count: w.mirror.clips.len() as u32,
                            slot_count: w.mirror.slots.len() as u32,
                            pad: [0; 2],
                        }
                    }
                    None => WidgetGpu::default(),
                })
                .collect();
            if self.widget_table.ensure(device, (table.len() * size_of::<WidgetGpu>()) as u64) {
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
            if self.glyph_table.ensure(device, (self.glyph_cpu.len() * 16) as u64) {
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
        if self.art.dirty {
            if self.art_table.ensure(device, (self.art.table.len().max(1) * 32) as u64) {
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
        let backdrop_view = self.backdrop.blurred_view();
        let live_view = self.live.view();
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
                wgpu::BindGroupEntry { binding: 11, resource: wgpu::BindingResource::TextureView(&backdrop_view) },
                wgpu::BindGroupEntry { binding: 12, resource: wgpu::BindingResource::TextureView(&live_view) },
                wgpu::BindGroupEntry { binding: 13, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        self.bind = Some(b.clone());
        b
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

    fn live_glass_region(&self, size: (u32, u32), margin: f32) -> Option<[u32; 4]> {
        let live_glass = |r: &Record| r.kind == kind::GLASS && r.f[2] > 0.5;
        let mut r: Option<Rect> = None;
        for w in self.live_widgets() {
            if w.placement.layer != Layer::Overlay || !w.mirror.order.iter().any(|&o| o != BLANK && live_glass(&w.mirror.pool[o as usize])) {
                continue;
            }
            let p = w.placement.rect;
            r = Some(match r {
                None => p,
                Some(q) => Rect::new(q.x0.min(p.x0), q.y0.min(p.y0), q.x1.max(p.x1), q.y1.max(p.y1)),
            });
        }
        let r = r?;
        let x0 = (r.x0 - margin).floor().max(0.0) as u32;
        let y0 = (r.y0 - margin).floor().max(0.0) as u32;
        let x1 = ((r.x1 + margin).ceil() as u32).min(size.0);
        let y1 = ((r.y1 + margin).ceil() as u32).min(size.1);
        (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
    }

    pub fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &Target<'_>) {
        if self.backdrop.bake(device, queue, encoder, target.size, self.tier == GlassTier::Full) {
            self.bind = None;
        }
        let can_copy = target.texture.is_some_and(|t| t.usage().contains(wgpu::TextureUsages::COPY_SRC));
        let live = if self.tier == GlassTier::Full && can_copy { self.live_glass_region(target.size, self.backdrop.live_margin()) } else { None };
        if let Some(r) = live {
            let format = target.texture.map(wgpu::Texture::format).unwrap_or(self.format);
            if self.live.ensure(device, queue, format, r, self.backdrop.saturation()) {
                self.bind = None;
            }
        }
        let uniforms = UniformGpu {
            page: [target.size.0 as f32, target.size.1 as f32],
            tier: match self.tier {
                GlassTier::Full => 0,
                GlassTier::Flat => 1,
            },
            live: u32::from(live.is_some()),
            text_gamma: self.text_gamma,
            pad: [0.0; 2],
            live_rect: live.map_or([0.0; 4], |r| r.map(|v| v as f32)),
        };
        if self.sent_uniforms.is_none_or(|s| bytemuck::bytes_of(&s) != bytemuck::bytes_of(&uniforms)) {
            self.write(queue, &self.uniforms.clone(), 0, bytemuck::bytes_of(&uniforms));
            self.sent_uniforms = Some(uniforms);
        }
        let bind = self.bind_group(device);
        {
            let mut pass = begin(encoder, target.view, if target.backdrop { None } else { Some(()) });
            if target.backdrop {
                self.backdrop.draw_sharp(&mut pass);
            }
            pass.set_pipeline(&self.marks);
            pass.set_bind_group(0, &bind, &[]);
            self.draw_layer(&mut pass, Layer::Page);
            if live.is_none() {
                self.draw_layer(&mut pass, Layer::Overlay);
            }
        }
        if let (Some(_), Some(texture)) = (live, target.texture) {
            self.live.capture(queue, encoder, texture, self.backdrop.saturation());
            let mut pass = begin(encoder, target.view, Some(()));
            pass.set_pipeline(&self.marks);
            pass.set_bind_group(0, &bind, &[]);
            self.draw_layer(&mut pass, Layer::Overlay);
        }
    }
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
