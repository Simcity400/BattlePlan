mod backdrop;
mod gpu;

pub use backdrop::{BackdropSpec, Light};
pub use scene_style::GlassTier;

use backdrop::{Backdrop, LiveBlur};
use gpu::{ArtGpu, GlyphGpu, Grow, UniformGpu, WidgetGpu};
use scene_marks::record::{kind, Record, SlotRecord};
use scene_marks::{ArtId, GlyphId, Patch, Presented, RampId, Rect};
use scene_text::{AtlasEntry, GlyphAtlas, Ink, InkedGlyph, TextSystem};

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
pub struct WidgetId(u32);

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
pub struct UploadStats {
    pub writes: u64,
    pub bytes: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct MemoryStats {
    pub record_buffer: u64,
    pub order_buffer: u64,
    pub slot_buffer: u64,
    pub clip_buffer: u64,
    pub glyph_table: u64,
    pub glyph_atlas: u64,
    pub art_atlas: u64,
    pub backdrop: u64,
    pub live_blur: u64,
    pub mirrors: u64,
}

impl MemoryStats {
    pub fn total(&self) -> u64 {
        self.record_buffer
            + self.order_buffer
            + self.slot_buffer
            + self.clip_buffer
            + self.glyph_table
            + self.glyph_atlas
            + self.art_atlas
            + self.backdrop
            + self.live_blur
            + self.mirrors
    }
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

struct ArtAtlas {
    page: u32,
    layers: u32,
    shelf: (u32, u32, u32, u32),
    table: Vec<ArtGpu>,
    texture: wgpu::Texture,
    dirty: bool,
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
    widgets: Vec<Option<Widget>>,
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
    upload: UploadStats,
    shadow: Shadow,
}

#[derive(Default)]
struct Shadow {
    records: Vec<Record>,
    order: Vec<u32>,
    slots: Vec<SlotRecord>,
    clips: Vec<[f32; 4]>,
}

const MERGE_BYTES: usize = 4096;

fn flush<T: bytemuck::Pod>(queue: &wgpu::Queue, buffer: &wgpu::Buffer, shadow: &[T], mut spans: Vec<(u32, u32)>, stats: &mut UploadStats) {
    if spans.is_empty() {
        return;
    }
    spans.sort_unstable();
    let gap = (MERGE_BYTES / size_of::<T>()).max(1) as u32;
    let mut cur = spans[0];
    let mut emit = |a: u32, n: u32| {
        let data: &[T] = &shadow[a as usize..(a + n) as usize];
        queue.write_buffer(buffer, u64::from(a) * size_of::<T>() as u64, bytemuck::cast_slice(data));
        stats.writes += 1;
        stats.bytes += (n as usize * size_of::<T>()) as u64;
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
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, options: RendererOptions) -> Self {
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
            upload: UploadStats::default(),
            shadow: Shadow::default(),
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn add_widget(&mut self, placement: Placement) -> WidgetId {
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
        self.table_dirty = true;
        let i = match self.widgets.iter().position(Option::is_none) {
            Some(i) => {
                self.widgets[i] = Some(w);
                i
            }
            None => {
                self.widgets.push(Some(w));
                self.widgets.len() - 1
            }
        };
        self.paint.push(i as u32);
        WidgetId(i as u32)
    }

    pub fn raise(&mut self, id: WidgetId) {
        if let Some(k) = self.paint.iter().position(|&i| i == id.0) {
            self.paint.remove(k);
            self.paint.push(id.0);
        }
    }

    pub fn set_placement(&mut self, id: WidgetId, placement: Placement) {
        if let Some(Some(w)) = self.widgets.get_mut(id.0 as usize)
            && w.placement != placement
        {
            w.placement = placement;
            self.table_dirty = true;
        }
    }

    pub fn remove_widget(&mut self, id: WidgetId) {
        if let Some(slot) = self.widgets.get_mut(id.0 as usize)
            && let Some(w) = slot.take()
        {
            for g in w.held.into_iter().flatten() {
                self.atlas.release(g);
            }
            self.paint.retain(|&i| i != id.0);
            self.table_dirty = true;
        }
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
    }

    pub fn set_art(&mut self, queue: &wgpu::Queue, id: ArtId, width: u32, height: u32, rgba: &[u8]) -> bool {
        let a = &mut self.art;
        let (pw, ph) = (width + 2, height + 2);
        if pw > a.page || ph > a.page {
            return false;
        }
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
            return false;
        }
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
                origin: wgpu::Origin3d { x, y, z: layer },
                aspect: wgpu::TextureAspect::All,
            },
            &padded,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pw * 4), rows_per_image: None },
            wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
        );
        let i = id.0 as usize;
        if a.table.len() <= i {
            a.table.resize(i + 1, ArtGpu::default());
        }
        a.table[i] = ArtGpu {
            rect: [(x + 1) as f32, (y + 1) as f32, (x + 1 + width) as f32, (y + 1 + height) as f32],
            layer,
            pad: [0; 3],
        };
        a.shelf = (x + pw, y, row.max(ph), layer);
        a.dirty = true;
        true
    }

    pub fn apply(&mut self, id: WidgetId, patch: &Patch, text: &TextSystem) {
        let Some(Some(w)) = self.widgets.get_mut(id.0 as usize) else { return };
        let (touched, outgoing, incoming) = (&mut self.touched, &mut self.outgoing, &mut self.incoming);
        let new_order = patch.order_len.map_or(w.mirror.order.len(), |n| n as usize);
        let pool = patch.pool_len.map_or(w.mirror.pool.len(), |n| n as usize);
        w.drawn.resize(w.drawn.len().max(pool), 0);
        let old_order = w.mirror.order.len();
        let (mut end, mut grown) = (0usize, 0usize);
        let mut tidy = true;
        for run in &patch.order_runs {
            let first = run.first as usize;
            tidy &= first >= end;
            end = first + run.count as usize;
            grown += end.min(new_order).saturating_sub(first.max(old_order));
        }
        tidy &= grown == new_order.saturating_sub(old_order);
        let mut k = 0;
        for run in patch.order_runs.iter().filter(|_| tidy) {
            for (p, &new) in (run.first as usize..).zip(&patch.order[k..k + run.count as usize]) {
                let old = w.mirror.order.get(p).copied();
                if old == Some(new) {
                    continue;
                }
                if let Some(n) = old.and_then(|o| w.drawn.get_mut(o as usize)) {
                    *n = n.saturating_sub(1);
                    touched.extend(old);
                }
                if let Some(n) = w.drawn.get_mut(new as usize) {
                    *n += 1;
                    touched.push(new);
                }
            }
            k += run.count as usize;
        }
        for &o in w.mirror.order.get(new_order..).filter(|_| tidy).unwrap_or_default() {
            if let Some(n) = w.drawn.get_mut(o as usize) {
                *n = n.saturating_sub(1);
                touched.push(o);
            }
        }
        w.mirror.apply(patch);
        if pool < w.held.len() {
            outgoing.extend(w.held.drain(pool..).flatten());
        }
        w.held.resize(pool, None);
        w.drawn.truncate(pool);
        if !tidy {
            w.drawn.fill(0);
            for &o in &w.mirror.order {
                if let Some(n) = w.drawn.get_mut(o as usize) {
                    *n += 1;
                }
            }
            touched.extend(0..pool as u32);
        }
        touched.extend(patch.record_runs.iter().flat_map(|r| r.first..r.first + r.count));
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
            self.atlas.acquire(g, text);
        }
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
            w.dirty.records.extend(patch.record_runs.iter().map(|r| (r.first, r.count)));
            w.dirty.order.extend(patch.order_runs.iter().map(|r| (r.first, r.count)));
            if !tidy {
                w.dirty.order.push((0, w.mirror.order.len() as u32));
            }
            w.dirty.slots.extend(patch.slot_runs.iter().map(|r| (r.first, r.count)));
            w.dirty.clips |= patch.clips.is_some();
        }
        if patch.widget.is_some() || patch.order_len.is_some() || patch.clips.is_some() {
            self.table_dirty = true;
        }
    }

    pub fn atlas_stats(&self) -> scene_text::AtlasStats {
        self.atlas.stats()
    }

    pub fn take_upload_stats(&mut self) -> UploadStats {
        std::mem::take(&mut self.upload)
    }

    pub fn instance_count(&self) -> usize {
        self.widgets.iter().flatten().map(|w| w.mirror.order.len()).sum()
    }

    pub fn memory(&self) -> MemoryStats {
        let s = self.atlas.stats();
        MemoryStats {
            record_buffer: self.records.capacity,
            order_buffer: self.order.capacity,
            slot_buffer: self.slots.capacity,
            clip_buffer: self.clips.capacity,
            glyph_table: self.glyph_table.capacity,
            glyph_atlas: (s.max_pages.max(2) * s.page_bytes) as u64,
            art_atlas: u64::from(self.art.page) * u64::from(self.art.page) * 4 * u64::from(self.art.layers.max(2)),
            backdrop: self.backdrop.bytes(),
            live_blur: self.live.bytes(),
            mirrors: self
                .widgets
                .iter()
                .flatten()
                .map(|w| {
                    (w.mirror.pool.capacity() * 64
                        + w.mirror.order.capacity() * 4
                        + w.mirror.slots.capacity() * 32
                        + w.drawn.capacity() * 4
                        + w.held.capacity() * size_of::<Option<InkedGlyph>>()) as u64
                })
                .sum(),
        }
    }

    fn write(&mut self, queue: &wgpu::Queue, buffer: &wgpu::Buffer, offset: u64, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        queue.write_buffer(buffer, offset, data);
        self.upload.writes += 1;
        self.upload.bytes += data.len() as u64;
    }

    fn compact(&mut self, device: &wgpu::Device) {
        let grow = |len: usize, cap: u32| {
            if len as u32 <= cap { cap } else { ((len as u32 * 5 / 4).max(64)).next_power_of_two() }
        };
        let mut next = [0u32; 4];
        for w in self.widgets.iter_mut().flatten() {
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
        for (i, slot) in self.widgets.iter_mut().enumerate() {
            let Some(w) = slot else { continue };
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
                for (dst, v) in sh.order[base..base + n as usize].iter_mut().zip(&m.order[a as usize..(a + n) as usize]) {
                    *dst = v + w.records.base;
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
        let mut stats = UploadStats::default();
        flush(queue, &self.records.buffer, &self.shadow.records, rs, &mut stats);
        flush(queue, &self.order.buffer, &self.shadow.order, os, &mut stats);
        flush(queue, &self.slots.buffer, &self.shadow.slots, ss, &mut stats);
        flush(queue, &self.clips.buffer, &self.shadow.clips, cs, &mut stats);
        self.upload.writes += stats.writes;
        self.upload.bytes += stats.bytes;

        if self.table_dirty {
            let table: Vec<WidgetGpu> = self
                .widgets
                .iter()
                .map(|w| match w {
                    Some(w) => {
                        let r = w.placement.rect;
                        WidgetGpu {
                            rect: [r.x0, r.y0, r.x1, r.y1],
                            fraction: w.mirror.fraction,
                            opacity: w.mirror.opacity,
                            slot_base: w.slots.base,
                            clip_base: w.clips.base,
                            clip_count: w.mirror.clips.len() as u32,
                            pad: [0; 3],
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
            self.upload.writes += 1;
            self.upload.bytes += up.data.len() as u64;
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
        for w in self.paint.iter().filter_map(|&i| self.widgets[i as usize].as_ref()) {
            if w.placement.layer != layer || w.mirror.order.is_empty() {
                continue;
            }
            let a = w.order.base;
            pass.draw(0..4, a..a + w.mirror.order.len() as u32);
        }
    }

    fn overlay_region(&self, size: (u32, u32), margin: f32) -> Option<[u32; 4]> {
        let mut r: Option<Rect> = None;
        for w in self.widgets.iter().flatten() {
            if w.placement.layer != Layer::Overlay || w.mirror.order.is_empty() {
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
        let region = self.overlay_region(target.size, self.backdrop.live_margin());
        let can_copy = target.texture.is_some_and(|t| t.usage().contains(wgpu::TextureUsages::COPY_SRC));
        let live = region.filter(|_| self.tier == GlassTier::Full && can_copy);
        if let Some(r) = live {
            if self.live.ensure(device, target.texture.map(wgpu::Texture::format).unwrap_or(self.format), r) {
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
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&uniforms));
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
            self.live.capture(device, queue, encoder, texture, self.backdrop.saturation());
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

fn glyph_gpu(e: AtlasEntry) -> GlyphGpu {
    GlyphGpu {
        xy: u32::from(e.x) | (u32::from(e.y) << 16),
        wh: u32::from(e.w) | (u32::from(e.h) << 16),
        lt: u32::from(e.left as u16) | (u32::from(e.top as u16) << 16),
        page: u32::from(e.page),
    }
}
