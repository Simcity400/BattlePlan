use viewer_gpu::ui_scale::device_corners;
use shader_pipeline::gpu::stats::CountedPasses as _;
use shader_pipeline::stream::Alpha;
use std::collections::BTreeMap;
use std::collections::HashSet;
use std::{collections::HashMap, io, sync::Arc};

use wgpu;
use content_reader_layers::ResolvedLayers;
use content_reader_gui::gui::native::resources;
use content_reader_gfx::gfx;
use content_reader_image::{dds, native::Decode};

use viewer_gpu::{
    icon_tracks::{IconAnchor, Track},
    gpu_contract::{Targets, sampler_entry, texture_entry},
    textures::{
        Bound, ColorSpace, DeferredGui, GuiSource, GuiTexture, upload, upload_gui, upload_gui_sources,
    },
};
use super::{free_icons::Present, lazy_icons::{DYNAMIC_BASE, LazyTextures}, text};

mod fade;
mod packets;
mod resident;
mod retained;

pub use resident::failures as overlay_check_failures;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpriteSheet {
    pub name: String,
    pub texture: usize,
    pub frames: u32,
    pub size: [u32; 2],
}

impl SpriteSheet {
    pub fn frame_size(&self) -> [f32; 2] {
        [
            (self.size[0] / self.frames.max(1)) as f32,
            self.size[1] as f32,
        ]
    }

    pub fn frame_uv(&self, frame: u32) -> [f32; 4] {
        let frames = self.frames.max(1);
        let index = frame.min(frames - 1);
        [
            index as f32 / frames as f32,
            0.0,
            (index + 1) as f32 / frames as f32,
            1.0,
        ]
    }
}

pub struct Interface {
    pub registry: Arc<resources::Registry>,
    pub sprites: gfx::SpriteSet,
    pub decode: Decode,
}

impl Interface {
    pub fn load(layers: &ResolvedLayers, decode: Decode) -> io::Result<Self> {
        let registry = resources::Registry::load(layers)?;
        let sprites = gfx::SpriteSet::new(&registry.files).following(layers);
        Ok(Self {
            registry: Arc::new(registry),
            sprites,
            decode,
        })
    }
}

pub fn gui_refusal(draw: &super::native_shader::draw::Quad) -> String {
    format!(
        "GUI shader {:?}: effect {:?} technique {:?}",
        draw.path, draw.effect.asset.source.effect, draw.effect.technique
    )
}


pub fn load_deferred_sheet(
    layers: &Arc<ResolvedLayers>,
    sprites: &gfx::SpriteSet,
    name: &str,
    decode: Decode,
) -> io::Result<(GuiSource, u32, [u32; 2])> {
    let sprite = sprites.lookup(name).map_err(invalid)?;
    let path = sprite
        .texture
        .as_deref()
        .ok_or_else(|| invalid(format!("sprite {name} names no texturefile")))?;
    let recorded = layers.without_overlays().map(Arc::new);
    let texture = resources::stack_texture_or_recorded_transient(
        layers,
        recorded.as_deref(),
        path.as_bytes(),
        decode,
    )?
    .map_err(|why| invalid(format!("sprite {name}: {why}")))?;
    let texture = texture.image;
    if sprite.frames == 0 || texture.width < sprite.frames {
        return Err(invalid(format!(
            "sprite {name} declares {} frames for a {} texel wide strip",
            sprite.frames, texture.width
        )));
    }
    let size = [texture.width, texture.height];
    let source = GuiSource::deferred_stack(
        Arc::clone(layers),
        recorded,
        path.as_bytes().to_vec(),
        decode,
        &texture,
    );
    Ok((source, sprite.frames, size))
}


#[derive(Clone, Debug, PartialEq)]
pub struct Quad {
    pub texture: usize,
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub color: [f32; 4],
    pub rotation: Option<f32>,
    pub layer: u64,
    pub shade: f32,
    pub exact: Option<Exact>,
    pub anchor: Option<IconAnchor>,
    pub present: Option<Present>,
    pub zoom: Option<Zoom>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    pub pivot: [f32; 2],
    pub scale: f32,
    pub shift: [f32; 2],
}

impl Zoom {
    pub fn rect(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        let [x, y] = self.point([x, y]);
        [x, y, w * self.scale, h * self.scale]
    }

    pub fn point(&self, at: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|axis| self.pivot[axis] + (at[axis] - self.pivot[axis]) * self.scale + self.shift[axis])
    }

    pub fn unpoint(&self, at: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|axis| self.pivot[axis] + (at[axis] - self.shift[axis] - self.pivot[axis]) / self.scale)
    }
}

impl Quad {
    pub(crate) fn visit_static_textures(&self, mut visit: impl FnMut(usize)) {
        let quad = self;
        let mut push_static = |id| {
            if id < DYNAMIC_BASE {
                visit(id);
            }
        };
        push_static(quad.texture);
        if let Some(exact) = quad.exact.as_ref() {
            if let Some(id) = exact.second {
                push_static(id);
            }
            if let Some(id) = exact.masking {
                push_static(id);
            }
            if let Some(draw) = exact.native.as_ref() {
                for &(_, id) in &draw.textures {
                    if let Some(id) = id {
                        push_static(id);
                    }
                }
                if let Some(bake) = draw.bake.as_ref() {
                    for sub in &bake.draws {
                        for &(_, id) in &sub.textures {
                            if let Some(id) = id {
                                push_static(id);
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn screen_bounds(&self) -> [f32; 4] {
        let bounds = self.unzoomed_bounds();
        self.zoom.map_or(bounds, |zoom| zoom.rect(bounds))
    }

    pub fn art_bounds(&self) -> Option<[f32; 4]> {
        let bounds = match &self.exact {
            Some(exact) => {
                let [x0, y0, x1, y1] = exact.corners.iter().fold([f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY], |[a, b, c, d], [x, y]| [a.min(*x), b.min(*y), c.max(*x), d.max(*y)]);
                let [x0, y0, x1, y1] = exact.scissor.map_or([x0, y0, x1, y1], |clip| {
                    let [c0, c1, c2, c3] = clip.map(|value| value as f32);
                    [x0.max(c0), y0.max(c1), x1.min(c2), y1.min(c3)]
                });
                [x0, y0, x1 - x0, y1 - y0]
            }
            None => self.unzoomed_bounds(),
        };
        (bounds[2] > 0.0 && bounds[3] > 0.0).then(|| self.zoom.map_or(bounds, |zoom| zoom.rect(bounds)))
    }

    fn unzoomed_bounds(&self) -> [f32; 4] {
        let Some(rotation) = self.rotation else {
            return self.rect;
        };
        if rotation == 0.0 {
            return self.rect;
        }
        let corners = plain_quad_corners(self, 1.0);
        let min_x = corners.iter().map(|c| c[0]).fold(f32::INFINITY, f32::min);
        let min_y = corners.iter().map(|c| c[1]).fold(f32::INFINITY, f32::min);
        let max_x = corners
            .iter()
            .map(|c| c[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let max_y = corners
            .iter()
            .map(|c| c[1])
            .fold(f32::NEG_INFINITY, f32::max);
        [min_x, min_y, max_x - min_x, max_y - min_y]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Exact {
    pub native: Option<Arc<super::native_shader::draw::Quad>>,
    pub corners: [[f32; 2]; 4],
    pub uv: [[f32; 2]; 4],
    pub scissor: Option<[i32; 4]>,
    pub technique: u32,
    pub blend: super::native_effects::Blend,
    pub samplers: u32,
    pub lod_bias: [f32; 3],
    pub second: Option<usize>,
    pub masking: Option<usize>,
    pub offsets: [f32; 4],
    pub inputs: [f32; 4],
    pub second_color: [f32; 4],
}

pub const fn layer(priority: i8, icon: u32, child: u32) -> u64 {
    band_layer((priority as u8 ^ 0x80) as u64, icon, child)
}

pub const fn hovered_layer(priority: i8, hovered: bool, icon: u32, child: u32) -> u64 {
    band_layer(
        (priority as i32 + 128 + if hovered { 5 } else { 0 }) as u64,
        icon,
        child,
    )
}

pub const fn gui_layer(icon: u32, child: u32) -> u64 {
    band_layer(GUI_BAND, icon, child)
}

const fn band_layer(band: u64, icon: u32, child: u32) -> u64 {
    band * PRIORITY_STRIDE + icon as u64 * CHILD_SLOTS as u64 + child as u64
}

pub const CHILD_SLOTS: u32 = 32;

const PRIORITY_STRIDE: u64 = 1 << 40;
const _: () = assert!((u32::MAX as u64 + 1) * CHILD_SLOTS as u64 <= PRIORITY_STRIDE);
const GUI_BAND: u64 = 261;

pub const TOOLTIP_LAYER: u64 = band_layer(GUI_BAND + 1, 0, 0);



pub const fn icon_offset(icons: u32) -> u64 {
    icons as u64 * CHILD_SLOTS as u64
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowPool {
    Base,
    FactionPing,
    LandCombat,
    LandCounter,
    Label,
    Raid,
    AdjacencyIcon,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowKey {
    pub pool: WindowPool,
    pub part: u32,
    pub owner: u64,
}

impl WindowKey {
    pub fn new(pool: WindowPool, part: u32, owner: impl Into<u64>) -> Self {
        Self {
            pool,
            part,
            owner: owner.into(),
        }
    }
}

impl std::fmt::Display for WindowKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} {} of owner {}", self.pool, self.part, self.owner)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowStamp {
    pub painting: u64,
    pub taken: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatchWindow {
    pub key: WindowKey,
    pub stamp: WindowStamp,
    pub first: u32,
    pub count: u32,
    pub shift: [i32; 2],
}

impl BatchWindow {
    pub fn quads(&self) -> std::ops::Range<usize> {
        self.first as usize..(self.first + self.count) as usize
    }
}

pub fn next_painting() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Debug)]
pub struct Batch {
    pub quads: Vec<Quad>,
    windows: Vec<BatchWindow>,
    open: Option<(WindowKey, WindowStamp, u32, [i32; 2])>,
    layer: u64,
    anchor: Option<IconAnchor>,
    part_anchor: Option<(String, IconAnchor)>,
    current: Option<IconAnchor>,
    painting: u64,
    tracks: Vec<(u32, Track)>,
}

impl Default for Batch {
    fn default() -> Self {
        Self {
            quads: Vec::new(),
            windows: Vec::new(),
            open: None,
            layer: 0,
            anchor: None,
            part_anchor: None,
            current: None,
            painting: next_painting(),
            tracks: Vec::new(),
        }
    }
}

impl Batch {
    pub fn loose(quads: Vec<Quad>) -> Self {
        Self {
            quads,
            ..Self::default()
        }
    }


    pub fn is_empty(&self) -> bool {
        self.quads.is_empty()
    }

    pub fn static_texture_indices(&self) -> Vec<usize> {
        let mut static_textures = Vec::new();
        for quad in &self.quads {
            quad.visit_static_textures(|id| static_textures.push(id));
        }
        static_textures
    }

    pub fn painting(&self) -> u64 {
        self.painting
    }

    pub fn clear(&mut self) {
        self.painting = next_painting();
        self.tracks.clear();
        self.quads.clear();
        self.windows.clear();
        self.open = None;
        self.layer = 0;
        self.anchor = None;
        self.part_anchor = None;
        self.current = None;
    }

    pub fn at_window(&mut self, key: WindowKey, stamp: WindowStamp) {
        self.at_window_standing(key, stamp, [0; 2]);
    }

    pub fn at_window_standing(&mut self, key: WindowKey, stamp: WindowStamp, from: [i32; 2]) {
        self.no_window();
        self.open = Some((key, stamp, self.quads.len() as u32, from));
    }

    pub fn add_track(&mut self, track: Track) -> u32 {
        let serial = viewer_gpu::icon_tracks::next_track();
        self.tracks.push((serial, track));
        serial
    }

    pub fn track_of(&self, anchor: &IconAnchor) -> Option<&Track> {
        self.track(anchor.moves?)
    }

    pub fn track(&self, serial: u32) -> Option<&Track> {
        self.tracks
            .iter()
            .rev()
            .find_map(|(at, track)| (*at == serial).then_some(track))
    }

    pub fn moves(&self) -> bool {
        !self.tracks.is_empty()
    }

    pub fn no_window(&mut self) {
        if let Some((key, stamp, first, shift)) = self.open.take()
            && self.quads.len() as u32 > first
        {
            self.windows.push(BatchWindow {
                key,
                stamp,
                first,
                count: self.quads.len() as u32 - first,
                shift,
            });
        }
    }

    pub fn standing_windows(&mut self) -> &mut [BatchWindow] {
        self.no_window();
        &mut self.windows
    }

    pub fn windows(&self) -> impl Iterator<Item = BatchWindow> + '_ {
        let open = self.open.and_then(|(key, stamp, first, shift)| {
            (self.quads.len() as u32 > first).then_some(BatchWindow {
                key,
                stamp,
                first,
                count: self.quads.len() as u32 - first,
                shift,
            })
        });
        self.windows.iter().copied().chain(open)
    }

    pub fn append(&mut self, other: &Batch) {
        self.no_window();
        self.tracks.extend_from_slice(&other.tracks);
        let shift = self.quads.len() as u32;
        self.quads.extend_from_slice(&other.quads);
        self.windows.extend(other.windows().map(|window| BatchWindow {
            first: window.first + shift,
            ..window
        }));
    }

    pub fn splice(&mut self, range: std::ops::Range<usize>, other: &Batch) -> std::ops::Range<usize> {
        self.no_window();
        self.tracks.extend_from_slice(&other.tracks);
        let (first, last) = (range.start as u32, range.end as u32);
        let after = self.windows.iter().filter(|window| window.first >= last).count();
        self.windows.retain(|window| window.first < first || window.first >= last);
        let at = self.windows.len() - after;
        let shift = other.quads.len() as i64 - range.len() as i64;
        for window in &mut self.windows[at..] {
            window.first = (i64::from(window.first) + shift) as u32;
        }
        let taken: Vec<_> = other
            .windows()
            .map(|window| BatchWindow { first: window.first + first, ..window })
            .collect();
        self.windows.splice(at..at, taken);
        let start = range.start;
        self.quads.splice(range, other.quads.iter().cloned());
        start..start + other.quads.len()
    }

    pub fn at_layer(&mut self, layer: u64) {
        self.layer = layer;
    }

    pub fn at_anchor(&mut self, anchor: Option<IconAnchor>) {
        self.anchor = anchor;
        self.part_anchor = None;
        self.current = anchor;
    }

    pub fn at_part_anchor(&mut self, name: &str, anchor: IconAnchor) {
        self.part_anchor = Some((name.to_owned(), anchor));
    }

    pub fn at_part(&mut self, path: &str) {
        self.current = match &self.part_anchor {
            Some((name, anchor)) if path.ends_with(name.as_str()) => Some(*anchor),
            _ => self.anchor,
        };
    }

    pub fn push(&mut self, quad: Quad) {
        self.quads.push(Quad {
            layer: self.layer,
            anchor: self.current,
            ..quad
        });
    }

    pub fn scaled(
        &mut self,
        sheet: &SpriteSheet,
        frame: u32,
        at: [f32; 2],
        size: [f32; 2],
        color: [f32; 4],
    ) {
        self.quads.push(Quad {
            texture: sheet.texture,
            rect: [at[0], at[1], size[0], size[1]],
            uv: sheet.frame_uv(frame),
            color,
            rotation: None,
            layer: self.layer,
            shade: 0.0,
            exact: None,
            anchor: self.current,
            present: None,
            zoom: None,
        });
    }

    pub fn cell(
        &mut self,
        texture: usize,
        at: [f32; 2],
        size: [f32; 2],
        uv: [f32; 4],
        color: [f32; 4],
    ) {
        self.quads.push(Quad {
            texture,
            rect: [at[0], at[1], size[0], size[1]],
            uv,
            color,
            rotation: None,
            layer: self.layer,
            shade: 0.0,
            exact: None,
            anchor: self.current,
            present: None,
            zoom: None,
        });
    }

    pub fn bar(
        &mut self,
        sheet: &SpriteSheet,
        at: [f32; 2],
        size: [f32; 2],
        pixels: f32,
        rotation: f32,
        color: [f32; 4],
    ) {
        let [fw, fh] = sheet.frame_size();
        let vertical = fh > fw;
        let length = if vertical { size[1] } else { size[0] };
        let drawn = pixels.clamp(0.0, length + 1.0).floor();
        if drawn < 1.0 {
            return;
        }
        let fill = (drawn / length).min(1.0);
        let [u0, v0, u1, v1] = sheet.frame_uv(0);
        let bottom = at[1] + size[1].trunc();
        let pivot = [at[0] + fw * 0.5, bottom - fh * 0.5];
        let (unrot_center, rw, rh, uv) = if vertical {
            (
                [at[0] + size[0] * 0.5, bottom - size[1] * 0.5],
                size[0],
                drawn,
                [u0, v0, u1, v0 + (v1 - v0) * fill],
            )
        } else {
            (
                [at[0] + drawn * 0.5, bottom - size[1] * 0.5],
                drawn,
                size[1],
                [u0, v0, u0 + (u1 - u0) * fill, v1],
            )
        };
        let [cx, cy] = if rotation == 0.0 {
            unrot_center
        } else {
            let (sin, cos) = rotation.sin_cos();
            let [dx, dy] = [unrot_center[0] - pivot[0], unrot_center[1] - pivot[1]];
            [
                pivot[0] + dx * cos + dy * sin,
                pivot[1] + dy * cos - dx * sin,
            ]
        };
        self.quads.push(Quad {
            texture: sheet.texture,
            rect: [cx - rw * 0.5, cy - rh * 0.5, rw, rh],
            uv,
            color,
            rotation: Some(rotation),
            layer: self.layer,
            shade: 0.0,
            exact: None,
            anchor: self.current,
            present: None,
            zoom: None,
        });
    }

    pub fn text(&mut self, glyphs: &[text::TextGlyph]) {
        self.quads.extend(glyphs.iter().map(|glyph| Quad {
            texture: glyph.page,
            rect: glyph.rect,
            uv: glyph.uv,
            color: glyph.color,
            rotation: None,
            layer: self.layer,
            shade: 0.0,
            exact: None,
            anchor: self.current,
            present: None,
            zoom: None,
        }));
    }
}

pub fn device_scissor(scissor: [i32; 4], ui_scale: f32, size: [u32; 2]) -> Option<[u32; 4]> {
    let device = scissor.map(|value| (value as f32 * ui_scale) as i64);
    let x0 = device[0].clamp(0, i64::from(size[0]));
    let y0 = device[1].clamp(0, i64::from(size[1]));
    let x1 = device[2].clamp(0, i64::from(size[0]));
    let y1 = device[3].clamp(0, i64::from(size[1]));
    (x1 > x0 && y1 > y0).then(|| [x0, y0, x1 - x0, y1 - y0].map(|value| value as u32))
}


#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
    cell: [f32; 4],
    filter: f32,
    shade: f32,
}

pub fn filter_mode(ui_scale: f32) -> f32 {
    if ui_scale == 1.0 {
        0.0
    } else if ui_scale > 1.0 {
        1.0
    } else {
        2.0
    }
}

#[derive(Clone)]
pub struct IconTextures {
    bound: Arc<[GuiTexture]>,
    deferred: Option<Arc<DeferredGui>>,
    unpack: Arc<wgpu::ComputePipeline>,
    screen: wgpu::Sampler,
}

impl IconTextures {
    fn texture(&self, index: usize) -> Option<&GuiTexture> {
        self.bound.get(index).or_else(|| self.deferred.as_ref()?.get(index))
    }

    pub fn view(&self, index: usize) -> Option<shader_pipeline::gpu::TextureBinding> {
        self.texture(index).map(GuiTexture::binding)
    }

    pub fn has_pending_page(&self, index: usize) -> bool {
        self.deferred.as_ref().is_some_and(|pages| pages.has_pending_page(index))
    }

    pub fn cold_page_representatives(&self, indices: &[usize]) -> Vec<usize> {
        self.deferred.as_ref().map_or_else(Vec::new, |pages| pages.cold_page_representatives(indices))
    }

    pub fn all_cold_representatives(&self) -> Vec<usize> {
        self.deferred.as_ref().map_or_else(Vec::new, |pages| pages.all_cold_representatives())
    }

    pub fn warm_pages(&self, indices: &[usize]) {
        if let Some(deferred) = &self.deferred {
            deferred.warm_pages(indices);
        }
    }

    pub fn warnings(&self) -> Vec<String> {
        self.deferred.as_ref().map_or_else(Vec::new, |pages| pages.warnings())
    }

    pub fn failure(&self) -> Option<&str> {
        self.deferred.as_ref()?.failure()
    }

    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        images: &[dds::Texture],
    ) -> io::Result<Self> {
        let unpack = viewer_gpu::textures::unpack_pipeline(device);
        let bound = upload_gui(device, queue, images, &unpack)?;
        Ok(Self::from_bound(device, bound, unpack, None))
    }

    pub fn from_sources(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        images: &[GuiSource],
    ) -> io::Result<Self> {
        let unpack = viewer_gpu::textures::unpack_pipeline(device);
        let bound = upload_gui_sources(device, queue, images, &unpack)?;
        Ok(Self::from_bound(device, bound, unpack, None))
    }

    pub fn deferred(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        images: Arc<[GuiSource]>,
    ) -> io::Result<Self> {
        let unpack = viewer_gpu::textures::unpack_pipeline(device);
        let pages = DeferredGui::new(device, queue, images, Arc::clone(&unpack))?;
        Ok(Self::from_bound(device, Vec::new(), unpack, Some(Arc::new(pages))))
    }

    fn from_bound(
        device: &wgpu::Device,
        bound: Vec<GuiTexture>,
        unpack: Arc<wgpu::ComputePipeline>,
        deferred: Option<Arc<DeferredGui>>,
    ) -> Self {
        let clamp = |label, mip, max_lod| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                address_mode_w: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: mip,
                lod_min_clamp: 0.0,
                lod_max_clamp: max_lod,
                ..Default::default()
            })
        };
        Self {
            bound: bound.into(),
            deferred,
            unpack,
            screen: clamp("icon screen sampler", wgpu::MipmapFilterMode::Nearest, 0.0),
        }
    }

    fn bind_page(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        index: usize,
    ) -> Option<wgpu::BindGroup> {
        self.texture(index)
            .map(|texture| {
                shader_pipeline::gpu::stats::create_bind_group(
                    &device,
                    &wgpu::BindGroupDescriptor {
                        label: Some("icon page"),
                        layout,
                        entries: &[wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&texture.view),
                        }],
                    },
                )
            })
    }

    pub fn screen_clamp(&self) -> &wgpu::Sampler {
        &self.screen
    }

    pub fn page_count(&self) -> usize {
        self.deferred.as_ref().map_or(self.bound.len(), |pages| pages.page_count())
    }

    pub fn resident_bytes(&self) -> u64 {
        self.bound.iter().map(|page| texture_bytes(&page.texture)).sum()
    }

    pub fn same_pages(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.bound, &other.bound)
    }

    pub fn identity(&self) -> usize {
        Arc::as_ptr(&self.bound).cast::<GuiTexture>() as usize
    }
}

pub fn texture_bytes(texture: &wgpu::Texture) -> u64 {
    let size = texture.size();
    let format = texture.format();
    let (block_w, block_h) = format.block_dimensions();
    let block = u64::from(format.block_copy_size(None).unwrap_or(4));
    (0..texture.mip_level_count())
        .map(|level| {
            let width = (size.width >> level).max(1).div_ceil(block_w);
            let height = (size.height >> level).max(1).div_ceil(block_h);
            u64::from(width) * u64::from(height) * u64::from(size.depth_or_array_layers) * block
        })
        .sum()
}

fn texel_bytes(format: wgpu::TextureFormat) -> u64 {
    u64::from(format.block_copy_size(None).unwrap_or(4))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub origin: [i32; 2],
    pub size: [u32; 2],
    pub clip: [u32; 4],
    pub target: [u32; 2],
}

impl Placed {
    pub fn cut(&self, scissor: [u32; 4]) -> Option<[u32; 4]> {
        let [sx, sy, sw, sh] = scissor.map(i64::from);
        let left = i64::from(self.origin[0]) + sx;
        let top = i64::from(self.origin[1]) + sy;
        let [cx, cy, cw, ch] = self.clip.map(i64::from);
        let [tw, th] = self.target.map(i64::from);
        let x0 = left.max(cx).max(0);
        let y0 = top.max(cy).max(0);
        let x1 = (left + sw).min(cx + cw).min(tw);
        let y1 = (top + sh).min(cy + ch).min(th);
        (x1 > x0 && y1 > y0).then(|| [x0, y0, x1 - x0, y1 - y0].map(|value| value as u32))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Pipe {
    Legacy,
    Native(usize),
    Composite(usize),
}

struct Run {
    pipe: Pipe,
    texture: usize,
    scissor: Option<[u32; 4]>,
    range: std::ops::Range<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Frame,
    Page { page: usize, cell: [u32; 4] },
}

const OPAQUE: f32 = 1.0 - 0.5 / 255.0;

struct DynamicPage {
    revision: u64,
    texture: GuiTexture,
    group: wgpu::BindGroup,
}

pub const NO_TEXTURE: usize = usize::MAX;
pub const SOLID_TEXTURE: usize = usize::MAX - 1;

type ClipBits = Option<[u32; 4]>;

type PaintingKey = u64;

type KeptWindowQuad = (
    ClipBits,
    Option<std::sync::Weak<super::native_shader::draw::Quad>>,
    Option<shader_pipeline::gpu::batch::Data>,
);

struct KeptWindow {
    shift: [i32; 2],
    count: u32,
    range: std::ops::Range<usize>,
}

pub struct SpritePass {
    uploads: Option<shader_pipeline::gpu::Arena>,
    retained: Option<retained::Upload>,
    retained_valid: bool,
    prepared_packets: Vec<Option<shader_pipeline::gpu::batch::Data>>,
    window_packets: HashMap<PaintingKey, Option<KeptWindow>>,
    window_packet_quads: Vec<KeptWindowQuad>,
    prev_window_packet_quads: Vec<KeptWindowQuad>,
    window_packets_key: Option<([u32; 2], u32, bool)>,
    bounds_scratch: Vec<(f64, f64)>,
    changed_dynamic: HashSet<usize>,
    retained_diagnostics: content_reader_layers::content::diagnostics::Diagnostics,
    packets: packets::Cache,
    packet_views: Vec<(u32, View)>,
    bake_views: Vec<(u32, View)>,
    native: shader_pipeline::stream::Stream,
    native_draws: Vec<shader_pipeline::stream::Submission>,
    native_packets: Vec<Option<shader_pipeline::gpu::batch::Packet>>,
    fade_packets: Vec<Option<shader_pipeline::gpu::batch::Packet>>,
    array_views: shader_pipeline::gpu::batch::Views,
    native_format: wgpu::TextureFormat,
    bakes: Vec<CachedBake>,
    bake_buffers: Vec<wgpu::CommandBuffer>,
    bake_stream: shader_pipeline::stream::Stream,
    pub native_refusals: BTreeMap<String, u64>,
    pipeline: wgpu::RenderPipeline,
    _pipelines: Arc<SpritePipelines>,
    bind_groups: Vec<Option<wgpu::BindGroup>>,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::BindGroup,
    textures: IconTextures,
    empty: Bound,
    solid: Bound,
    solid_group: wgpu::BindGroup,
    lazy: Arc<LazyTextures>,
    synced: Option<u64>,
    dynamic: HashMap<usize, DynamicPage>,
    failed: HashMap<usize, u64>,
    vertices: Stream,
    runs: Vec<Run>,
    count: u32,
    fade: fade::Pages,
    fade_legacy: wgpu::RenderPipeline,
    fade_stream: shader_pipeline::stream::Stream,
    fade_draws: Vec<shader_pipeline::stream::Submission>,
    fade_runs: Vec<Vec<Run>>,
    fade_vertices: Stream,
    composite_vertices: Stream,
    fade_pages: usize,
    scratch: Scratch,
    layer: bool,
    builds: shader_pipeline::stream::Builds,
    waited: bool,
    logged: HashSet<String>,
    unpack: Arc<wgpu::ComputePipeline>,
    written: u64,
    prepared: [u64; 2],
    resident: resident::Record,
    recording: bool,
    window: Option<WindowKey>,
    uploaded: u64,
    drawn_dynamic: Vec<usize>,
    drawn_dynamic_valid: bool,
}

#[derive(Default)]
struct Scratch {
    order: Vec<usize>,
    frame: Vec<Vertex>,
    pages: Vec<Vertex>,
    composites: Vec<fade::CompositeVertex>,
    icons: Vec<Icon>,
    reusable: Vec<Option<(bool, ClipBits, shader_pipeline::gpu::batch::Data)>>,
    eligible_clip: Vec<Option<ClipBits>>,
}

#[derive(Clone, Debug)]
struct Icon {
    quads: std::ops::Range<usize>,
    placement: fade::Placement,
    fading: Option<([u32; 4], f32)>,
    cell: (usize, [u32; 2]),
}

const INITIAL_VERTICES: u64 = 6 * 4096;

struct SpritePipelines {
    layout: wgpu::BindGroupLayout,
    samplers: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    fade_legacy: wgpu::RenderPipeline,
}

impl SpritePipelines {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprite texture"),
            entries: &[
                texture_entry(
                    0,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::TextureViewDimension::D2,
                ),
            ],
        });
        let samplers = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprite sampler"),
            entries: &[sampler_entry(0)],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sprites"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sprites"),
            bind_group_layouts: &[Some(&layout), Some(&samplers)],
            immediate_size: 0,
        });
        let target = |blend| {
            [Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::COLOR,
            })]
        };
        let legacy_targets = target(Some(wgpu::BlendState::ALPHA_BLENDING));
        let page_targets = [Some(wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let snapped = |label, targets: &[Option<wgpu::ColorTargetState>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vertex_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![
                            0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4,
                            4 => Float32, 5 => Float32
                        ],
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fragment_main"),
                    compilation_options: Default::default(),
                    targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let fade_legacy = snapped("sprite fade page", &page_targets);
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sprites"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vertex_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4,
                        4 => Float32, 5 => Float32
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fragment_main"),
                compilation_options: Default::default(),
                targets: &legacy_targets,
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            layout,
            samplers,
            pipeline,
            fade_legacy,
        }
    }
}

impl SpritePass {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        textures: &IconTextures,
        lazy: &Arc<LazyTextures>,
        format: wgpu::TextureFormat,
    ) -> io::Result<Self> {
        let pipelines = viewer_runtime::device_shared::shared(device, ("sprites", format), || {
            SpritePipelines::new(device, format)
        });
        let layout = pipelines.layout.clone();
        let bind_groups = vec![None; textures.page_count()];
        let sampler = shader_pipeline::gpu::stats::create_bind_group(
            device,
            &wgpu::BindGroupDescriptor {
                label: Some("sprite sampler"),
                layout: &pipelines.samplers,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Sampler(textures.screen_clamp()),
                }],
            },
        );
        let pipeline = pipelines.pipeline.clone();
        let fade_legacy = pipelines.fade_legacy.clone();
        let empty = upload(
            device,
            queue,
            "empty sprite slot",
            &dds::Texture::from_rgba8(content_reader_image::Rgba8Image {
                width: 1,
                height: 1,
                pixels: vec![0; 4],
            }),
            ColorSpace::Linear,
        )?;
        let solid = upload(
            device,
            queue,
            "solid sprite slot",
            &dds::Texture::from_rgba8(content_reader_image::Rgba8Image {
                width: 1,
                height: 1,
                pixels: vec![255; 4],
            }),
            ColorSpace::Linear,
        )?;
        let solid_group = shader_pipeline::gpu::stats::create_bind_group(
            device,
            &wgpu::BindGroupDescriptor {
                label: Some("solid sprite slot"),
                layout: &layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&solid.view),
                }],
            },
        );
        Ok(Self {
            native: shader_pipeline::stream::Stream::gui(),
            uploads: Some(shader_pipeline::gpu::Arena::new(device)),
            retained: None,
            retained_valid: false,
            prepared_packets: Vec::new(),
            window_packets: HashMap::new(),
            window_packet_quads: Vec::new(),
            prev_window_packet_quads: Vec::new(),
            window_packets_key: None,
            bounds_scratch: Vec::new(),
            changed_dynamic: HashSet::new(),
            retained_diagnostics: Default::default(),
            packets: Default::default(),
            packet_views: Vec::new(),
            bake_views: Vec::new(),
            native_draws: Vec::new(),
            native_packets: Vec::new(),
            fade_packets: Vec::new(),
            array_views: Default::default(),
            bakes: Vec::new(),
            bake_buffers: Vec::new(),
            bake_stream: shader_pipeline::stream::Stream::gui(),
            native_format: format,
            native_refusals: Default::default(),
            pipeline,
            _pipelines: pipelines,
            bind_groups,
            layout,
            sampler,
            textures: textures.clone(),
            empty,
            solid,
            solid_group,
            lazy: Arc::clone(lazy),
            synced: None,
            dynamic: HashMap::new(),
            failed: HashMap::new(),
            vertices: Stream::new::<Vertex>(device),
            runs: Vec::new(),
            count: 0,
            fade: fade::Pages::new(device, format),
            fade_legacy,
            fade_stream: shader_pipeline::stream::Stream::gui(),
            fade_draws: Vec::new(),
            fade_runs: Vec::new(),
            fade_vertices: Stream::new::<Vertex>(device),
            composite_vertices: Stream::new::<fade::CompositeVertex>(device),
            fade_pages: 0,
            scratch: Scratch::default(),
            layer: false,
            builds: Default::default(),
            waited: false,
            logged: HashSet::new(),
            unpack: Arc::clone(&textures.unpack),
            written: 0,
            prepared: [0; 2],
            resident: Default::default(),
            recording: false,
            window: None,
            uploaded: 0,
            drawn_dynamic: Vec::new(),
            drawn_dynamic_valid: false,
        })
    }

    pub fn rebind_textures(&mut self, device: &wgpu::Device, textures: &IconTextures) {
        self.bind_groups = vec![None; textures.page_count()];
        self.sampler = shader_pipeline::gpu::stats::create_bind_group(
            device,
            &wgpu::BindGroupDescriptor {
                label: Some("sprite sampler"),
                layout: &self._pipelines.samplers,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Sampler(textures.screen_clamp()),
                }],
            },
        );
        self.textures = textures.clone();
        self.unpack = Arc::clone(&textures.unpack);
        self.retained = None;
        self.retained_valid = false;
        self.window_packets.clear();
        self.window_packet_quads.clear();
        self.window_packets_key = None;
        self.changed_dynamic.clear();
    }

    pub fn defer_builds(&mut self, defer: bool) {
        let builds = defer.then(|| self.builds.clone());
        for stream in [
            &mut self.native,
            &mut self.fade_stream,
            &mut self.bake_stream,
        ] {
            stream.defer_builds(builds.clone());
        }
    }

    pub fn warm(
        &mut self,
        device: &wgpu::Device,
        effects: impl IntoIterator<Item = Arc<shader_pipeline::library::Effect>>,
    ) {
        use wgpu::PrimitiveTopology::{TriangleList, TriangleStrip};
        let mut unique = Vec::new();
        let mut seen = HashSet::new();
        for effect in effects {
            if seen.insert(Arc::as_ptr(&effect) as usize) {
                unique.push(effect);
            }
        }
        let (format, alpha) = (self.native_format, frame_alpha(self.layer));
        let Self {
            native,
            fade_stream,
            bake_stream,
            ..
        } = self;
        std::thread::scope(|scope| {
            for effect in &unique {
                content_reader_layers::parallel::spawn(scope, move || {
                    effect.warm();
                });
            }
        });
        let selections: Vec<shader_pipeline::library::Selection> = unique
            .iter()
            .flat_map(|effect| {
                (0..effect.source.techniques.len()).map(move |index| {
                    shader_pipeline::library::Selection {
                        effect: Arc::clone(effect),
                        index,
                    }
                })
            })
            .collect();
        std::thread::scope(|scope| {
            let selections_ref = &selections;
            let h_fade = content_reader_layers::parallel::spawn(scope, move || {
                for selection in selections_ref {
                    for (topology, default_blend) in [TriangleStrip, TriangleList]
                        .into_iter()
                        .flat_map(|topology| [(topology, false), (topology, true)])
                    {
                        fade_stream.warm(
                            device,
                            selection,
                            (default_blend, Alpha::Accumulate),
                            (BAKE_FORMAT, 1, topology),
                        );
                        if format != BAKE_FORMAT {
                            fade_stream.warm(
                                device,
                                selection,
                                (default_blend, Alpha::Accumulate),
                                (format, 1, topology),
                            );
                        }
                    }
                }
            });
            let h_bake = content_reader_layers::parallel::spawn(scope, move || {
                for selection in selections_ref {
                    for default_blend in [false, true] {
                        bake_stream.warm(
                            device,
                            selection,
                            (default_blend, Alpha::Authored),
                            (BAKE_FORMAT, 1, TriangleList),
                        );
                    }
                }
            });
            for selection in selections_ref {
                for (topology, default_blend) in [TriangleStrip, TriangleList]
                    .into_iter()
                    .flat_map(|topology| [(topology, false), (topology, true)])
                {
                    native.warm(
                        device,
                        selection,
                        (default_blend, alpha),
                        (format, 1, topology),
                    );
                }
            }
            content_reader_layers::parallel::join(h_fade);
            content_reader_layers::parallel::join(h_bake);
        });
    }

    pub fn sync(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let version = self.lazy.version();
        if self.synced == Some(version) {
            return;
        }
        let resident = self.lazy.snapshot();
        let uploaded: HashMap<usize, u64> = self
            .dynamic
            .iter()
            .map(|(id, page)| (*id, page.revision))
            .collect();
        let revisions: Vec<(usize, u64)> = resident
            .iter()
            .map(|(id, entry)| (*id, entry.revision))
            .collect();
        let plan = plan_sync(&uploaded, &self.failed, &revisions);
        for id in &plan.drop {
            if self.dynamic.remove(id).is_some() {
                self.changed_dynamic.insert(*id);
            }
            self.failed.remove(id);
        }
        for (id, entry) in resident {
            if !plan.upload.contains(&id) {
                continue;
            }
            if let Some(page) = self.dynamic.get_mut(&id)
                && !entry.cells.is_empty()
            {
                page.texture.update_cells(
                    queue,
                    &entry.texture,
                    entry.cells.iter().filter_map(|(cell, revision)| {
                        (*revision > page.revision).then_some(*cell)
                    }),
                );
                page.revision = entry.revision;
                self.failed.remove(&id);
                continue;
            }
            let texture = match GuiTexture::upload(
                device,
                queue,
                &format!("lazy icon {}", id - DYNAMIC_BASE),
                &entry.texture,
                &self.unpack,
            ) {
                Ok(texture) => texture,
                Err(error) => {
                    if self.failed.insert(id, entry.revision).is_none() {
                        eprintln!("Warning: an icon texture is not drawn: {error}");
                    }
                    if self.dynamic.remove(&id).is_some() {
                        self.changed_dynamic.insert(id);
                    }
                    continue;
                }
            };
            self.failed.remove(&id);
            let group = shader_pipeline::gpu::stats::create_bind_group(
                &device,
                &wgpu::BindGroupDescriptor {
                    label: Some("lazy icon"),
                    layout: &self.layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&texture.view),
                    }],
                },
            );
            self.changed_dynamic.insert(id);
            self.dynamic.insert(
                id,
                DynamicPage {
                    revision: entry.revision,
                    texture,
                    group,
                },
            );
        }
        self.synced = Some(version);
    }

    fn group(&self, texture: usize) -> Option<&wgpu::BindGroup> {
        if texture == SOLID_TEXTURE {
            return Some(&self.solid_group);
        }
        self.bind_groups
            .get(texture)
            .and_then(Option::as_ref)
            .or_else(|| self.dynamic.get(&texture).map(|page| &page.group))
    }

    fn view(&self, texture: usize) -> Option<shader_pipeline::gpu::TextureBinding> {
        let fixed = match texture {
            NO_TEXTURE => Some(&self.empty),
            SOLID_TEXTURE => Some(&self.solid),
            _ => None,
        };
        if let Some(fixed) = fixed {
            return Some(shader_pipeline::gpu::TextureBinding {
                view: fixed.view.clone(),
                format: fixed.view_format,
                array: None,
            });
        }
        self.textures.view(texture).or_else(|| {
            self.dynamic
                .get(&texture)
                .map(|page| page.texture.binding())
        })
    }

    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        arena: &shader_pipeline::gpu::Arena,
        batch: &Batch,
        size: [u32; 2],
        ui_scale: f32,
    ) {
        let ((), diagnostics) = content_reader_layers::content::diagnostics::capture(|| {
            self.upload_inner(device, queue, arena, batch, size, ui_scale)
        });
        diagnostics.credit();
        self.retained_diagnostics = diagnostics;
    }

    fn upload_inner(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        arena: &shader_pipeline::gpu::Arena,
        batch: &Batch,
        size: [u32; 2],
        ui_scale: f32,
    ) {
        self.written = 0;
        self.uploaded += 1;
        self.recording = resident::every().is_some();
        let uploads = self
            .uploads
            .take()
            .expect("sprite uploads belong to the pass");
        let current = self.retained_valid && !self.waited;
        let same = current
            && self
                .retained
                .as_ref()
                .is_some_and(|retained| retained.matches(batch, size, ui_scale, self.synced));
        let reordered = current && !same && self.retained.is_some() && {
            let _order = viewer_runtime::profiling::span("sprite_order");
            sort_order(batch, &mut self.scratch.order);
            self.retained.as_ref().is_some_and(|retained| {
                retained.matches_in_order(batch, &self.scratch.order, size, ui_scale, self.synced)
            })
        };
        if !(same || reordered) || !self.drawn_dynamic_valid {
            self.drawn_dynamic.clear();
            for quad in &batch.quads {
                if quad.texture >= DYNAMIC_BASE {
                    self.drawn_dynamic.push(quad.texture);
                }
                if let Some(exact) = quad.exact.as_ref() {
                    if let Some(id) = exact.second.filter(|&id| id >= DYNAMIC_BASE) {
                        self.drawn_dynamic.push(id);
                    }
                    if let Some(id) = exact.masking.filter(|&id| id >= DYNAMIC_BASE) {
                        self.drawn_dynamic.push(id);
                    }
                    if let Some(draw) = exact.native.as_ref() {
                        for &(_, id) in &draw.textures {
                            if let Some(id) = id.filter(|&id| id >= DYNAMIC_BASE) {
                                self.drawn_dynamic.push(id);
                            }
                        }
                        if let Some(bake) = draw.bake.as_ref() {
                            for sub in &bake.draws {
                                for &(_, id) in &sub.textures {
                                    if let Some(id) = id.filter(|&id| id >= DYNAMIC_BASE) {
                                        self.drawn_dynamic.push(id);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            self.drawn_dynamic.sort_unstable();
            self.drawn_dynamic.dedup();
            self.drawn_dynamic_valid = true;
        }
        self.lazy.mark_drawn(self.drawn_dynamic.iter().copied());
        let moved = (!same && !reordered && current)
            .then(|| {
                let _span = viewer_runtime::profiling::span("sprite_moved_windows");
                self.retained
                    .as_ref()
                    .and_then(|retained| retained.moved_windows(batch, size, ui_scale, self.synced))
            })
            .flatten()
            .filter(|windows| !windows.is_empty());
        let keeps = self.keeps_packets(batch, moved.as_deref());
        if same || reordered {
            self.retained_diagnostics.credit();
            if reordered {
                self.prepared_packets.clear();
                if let Some(retained) = self.retained.as_mut() {
                    retained.update(batch, &self.scratch.order, size, ui_scale, self.synced);
                }
            }
        } else {
            self.waited = false;
            self.logged.clear();
            uploads.reset();
            let before = uploads.written_bytes();
            self.upload_changed(device, queue, &uploads, batch, size, ui_scale, keeps, current);
            self.note_waiting(arena);
            uploads.flush(queue);
            self.written += uploads.written_bytes() - before;
            let order = &self.scratch.order;
            match self.retained.as_mut() {
                Some(retained) => retained.update(batch, order, size, ui_scale, self.synced),
                None => {
                    self.retained = Some(retained::Upload::new(
                        batch,
                        order,
                        size,
                        ui_scale,
                        self.synced,
                    ));
                }
            }
        }
        self.retained_valid = true;
        for reason in uploads.refusals() {
            arena.refuse(&reason);
        }
        viewer_runtime::redraws::note("sprite.written_bytes", self.written);
        self.check_resident(
            device,
            queue,
            &uploads,
            batch,
            size,
            ui_scale,
            same || reordered,
        );
        self.uploads = Some(uploads);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the upload's own inputs, which the rebuild is made with"
    )]
    fn check_resident(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        arena: &shader_pipeline::gpu::Arena,
        batch: &Batch,
        size: [u32; 2],
        ui_scale: f32,
        quiet: bool,
    ) {
        let Some(every) = resident::every() else {
            return;
        };
        if quiet {
            resident::check_quiet(self.written);
        }
        if self.uploaded % every != 0 {
            return;
        }
        viewer_runtime::redraws::note("sprite.checked", 1);
        let held = std::mem::take(&mut self.resident);
        self.waited = false;
        self.logged.clear();
        arena.reset();
        self.window_packets.clear();
        self.window_packet_quads.clear();
        self.window_packets_key = None;
        self.changed_dynamic.clear();
        self.upload_changed(device, queue, arena, batch, size, ui_scale, None, false);
        self.note_waiting(arena);
        arena.flush(queue);
        resident::check(&held, &self.resident, self.written);
        self.retained_valid = true;
        if let Some(retained) = self.retained.as_mut() {
            retained.update(batch, &self.scratch.order, size, ui_scale, self.synced);
        } else {
            self.retained = Some(retained::Upload::new(
                batch,
                &self.scratch.order,
                size,
                ui_scale,
                self.synced,
            ));
        }
    }

    fn keeps_packets(&self, batch: &Batch, moved: Option<&[usize]>) -> Option<Vec<bool>> {
        let moved = moved?;
        let retained = self.retained.as_ref()?;
        if self.prepared_packets.len() != batch.quads.len() {
            viewer_runtime::redraws::note("sprite.keeps_refused_no_packets", 1);
            return None;
        }
        for (quad, prepared) in batch.quads.iter().zip(&self.prepared_packets) {
            if quad.exact.is_some() && prepared.is_none() {
                viewer_runtime::redraws::note("sprite.keeps_refused_a_draw", 1);
                return None;
            }
        }
        let mut stands = vec![false; batch.quads.len()];
        for window in moved {
            for quad in retained.window(*window).quads() {
                stands[quad] = true;
            }
        }
        Some(stands)
    }

    #[expect(clippy::too_many_arguments, reason = "the upload's inputs and what it keeps")]
    fn upload_changed(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        arena: &shader_pipeline::gpu::Arena,
        batch: &Batch,
        size: [u32; 2],
        ui_scale: f32,
        keeps: Option<Vec<bool>>,
        reuse_windows: bool,
    ) {
        if keeps.is_none() {
            self.packets.begin();
        }
        self.array_views.begin();
        self.native_packets.clear();
        self.fade_packets.clear();
        self.runs.clear();
        self.native_draws.clear();
        self.fade_draws.clear();
        for runs in &mut self.fade_runs {
            runs.clear();
        }
        self.fade_pages = 0;
        if keeps.is_none() {
            for bake in &mut self.bakes {
                bake.used = false;
            }
        }
        self.native_refusals.clear();
        self.native.refused.clear();
        if self.recording {
            self.resident.clear();
        }
        self.reset_stream();
        self.take_waiting();
        self.count = 0;
        if batch.is_empty() || size[0] == 0 || size[1] == 0 {
            self.prepared_packets.clear();
            self.window_packets.clear();
            self.window_packet_quads.clear();
            self.window_packets_key = None;
            self.changed_dynamic.clear();
            self.bakes.clear();
            self.array_views.finish();
            self.fade.fit(device, &[]);
            self.packets.finish();
            return;
        }
        let mut prepared = std::mem::take(&mut self.prepared_packets);
        match &keeps {
            Some(_) => viewer_runtime::redraws::note("sprite.packets_kept", 1),
            None => {
                prepared.clear();
                prepared.resize(batch.quads.len(), None);
            }
        }
        let keeping = keeps.as_deref();
        let Scratch {
            mut order,
            mut frame,
            mut pages,
            mut composites,
            mut icons,
            mut reusable,
            mut eligible_clip,
        } = std::mem::take(&mut self.scratch);
        let cache_key = (size, ui_scale.to_bits(), self.layer);
        let changed_dynamic = std::mem::take(&mut self.changed_dynamic);
        reusable.clear();
        reusable.resize(batch.quads.len(), None);
        eligible_clip.clear();
        eligible_clip.resize(batch.quads.len(), None);
        let mut prev_windows = std::mem::take(&mut self.window_packets);
        let reuse_kept_windows = keeps.is_some() && self.window_packets_key == Some(cache_key);
        if reuse_kept_windows {
            let stands = keeps.as_deref().expect("keeps is some");
            for now in batch.windows() {
                if now.stamp.painting == 0 {
                    continue;
                }
                if let Some(Some(kept)) = prev_windows.get(&now.stamp.painting)
                    && (kept.shift != now.shift || now.quads().any(|q| stands.get(q).copied().unwrap_or(false)))
                {
                    for entry in &mut self.window_packet_quads[kept.range.clone()] {
                        entry.2 = None;
                    }
                }
            }
        } else {
            std::mem::swap(&mut self.prev_window_packet_quads, &mut self.window_packet_quads);
            self.window_packet_quads.clear();
        }
        if keeps.is_none()
            && reuse_windows
            && self.window_packets_key == Some(cache_key)
            && stream_self_contained(batch)
        {
            for now in batch.windows() {
                if now.stamp.painting == 0 {
                    continue;
                }
                let pkey = now.stamp.painting;
                if let Some(Some(prev)) = prev_windows.remove(&pkey)
                    && prev.count == now.count
                    && prev.range.len() == now.count as usize
                {
                    let moved = prev.shift != now.shift;
                    let first = now.first as usize;
                    for (offset, (clip_bits, native_weak, data)) in
                        self.prev_window_packet_quads[prev.range].iter_mut().enumerate()
                    {
                        let Some(data) = data.take() else {
                            continue;
                        };
                        let Some(quad) = batch.quads.get(first + offset) else {
                            continue;
                        };
                        let Some(native) = quad.exact.as_ref().and_then(|e| e.native.as_ref()) else {
                            continue;
                        };
                        if !moved
                            && !native_weak.as_ref().is_some_and(|weak| {
                                weak.strong_count() > 0 && std::ptr::eq(weak.as_ptr(), Arc::as_ptr(native))
                            })
                        {
                            continue;
                        }
                        if !changed_dynamic.is_empty()
                            && native.textures.iter().any(|(_, id)| {
                                id.is_some_and(|id| id >= DYNAMIC_BASE && changed_dynamic.contains(&id))
                            })
                        {
                            continue;
                        }
                        if let Some(slot) = reusable.get_mut(first + offset) {
                            *slot = Some((moved, *clip_bits, data));
                        }
                    }
                }
            }
        }
        if !reuse_kept_windows {
            prev_windows.clear();
            self.prev_window_packet_quads.clear();
        }
        self.window_packets = prev_windows;
        {
            let _order = viewer_runtime::profiling::span("sprite_order");
            sort_order(batch, &mut order);
        }
        let emit = viewer_runtime::profiling::span("sprite_emit");
        if keeps.is_none() {
            let _warm = viewer_runtime::profiling::thread_span("sprite_warm_static");
            self.textures.warm_pages(&batch.static_texture_indices());
        }
        let owners = self
            .recording
            .then(|| resident::owners(&batch.windows().collect::<Vec<_>>(), batch.quads.len()))
            .unwrap_or_default();
        frame.clear();
        pages.clear();
        composites.clear();
        icons.clear();
        let mut at = 0;
        while at < order.len() {
            let Some(present) = batch.quads[order[at]].present else {
                break;
            };
            let end = at
                + order[at..]
                    .iter()
                    .take_while(|&&index| {
                        batch.quads[index]
                            .present
                            .is_some_and(|other| other.rank == present.rank)
                    })
                    .count();
            let quads = at..end;
            at = end;
            let placement = fade::Placement {
                scale: present.scale,
                pivot: present.pivot.map(|value| value * ui_scale),
                shift: [0.0; 2],
                size,
                out: size,
            };
            let fading = if present.alpha < OPAQUE {
                let bounds = order[quads.clone()]
                    .iter()
                    .filter_map(|&index| quad_bounds(&batch.quads[index], size, ui_scale))
                    .map(|rect| placement.rect(rect))
                    .reduce(|a, b| {
                        [
                            a[0].min(b[0]),
                            a[1].min(b[1]),
                            a[2].max(b[2]),
                            a[3].max(b[3]),
                        ]
                    })
                    .and_then(|rect| fade::cut(rect, [0, 0, size[0], size[1]]));
                let Some(rect) = bounds else {
                    continue;
                };
                Some((rect, present.alpha))
            } else {
                None
            };
            icons.push(Icon {
                quads,
                placement,
                fading,
                cell: (0, [0, 0]),
            });
        }
        let screen = at;
        let fade_pages = viewer_runtime::profiling::thread_span("sprite_fade_pages");
        let largest = icons
            .iter()
            .filter_map(|icon| icon.fading)
            .fold([0, 0], |most, (rect, _)| {
                [most[0].max(rect[2]), most[1].max(rect[3])]
            });
        let mut shelves = self.fade.shelves(largest);
        for icon in &mut icons {
            if let Some((rect, _)) = icon.fading {
                icon.cell = shelves.place([rect[2], rect[3]]);
            }
        }
        self.fade.fit(device, &shelves.extents);
        self.fade_pages = shelves.pages;
        fade_pages.finish();
        let world_icons = viewer_runtime::profiling::thread_span("sprite_emit_world");
        for icon in &icons {
            let (placement, target) = match icon.fading {
                Some(([x, y, width, height], alpha)) => {
                    let (page, corner) = icon.cell;
                    let page_size = self.fade.size(page);
                    let cell = [corner[0], corner[1], corner[0] + width, corner[1] + height];
                    let start = composites.len() as u32;
                    composites.extend(fade::composite_quad(
                        cell.map(|v| v as f32),
                        page_size,
                        [x, y, x + width, y + height].map(|v| v as f32),
                        size,
                        alpha,
                    ));
                    self.runs.push(Run {
                        pipe: Pipe::Composite(page),
                        texture: NO_TEXTURE,
                        scissor: None,
                        range: start..composites.len() as u32,
                    });
                    if self.recording {
                        self.resident.draws.push(resident::Draw::Composite {
                            page,
                            vertices: bytemuck::cast_slice(&composites[start as usize..]).to_vec(),
                        });
                    }
                    (
                        fade::Placement {
                            shift: [corner[0] as f32 - x as f32, corner[1] as f32 - y as f32],
                            out: page_size,
                            ..icon.placement
                        },
                        Target::Page { page, cell },
                    )
                }
                None => (icon.placement, Target::Frame),
            };
            for &index in &order[icon.quads.clone()] {
                self.window = owners.get(index).copied().flatten();
                self.emit(
                    (device, queue, arena),
                    (index, &batch.quads[index]),
                    placement,
                    target,
                    ui_scale,
                    (&mut frame, &mut pages),
                    (keeping, &mut prepared, &mut reusable, &mut eligible_clip),
                );
            }
        }
        world_icons.finish();
        let screen_icons = viewer_runtime::profiling::thread_span("sprite_emit_screen");
        for &index in &order[screen..] {
            self.window = owners.get(index).copied().flatten();
            let placement = batch.quads[index].zoom.map_or_else(
                || fade::Placement::identity(size),
                |zoom| fade::Placement {
                    scale: zoom.scale,
                    pivot: zoom.pivot.map(|value| value * ui_scale),
                    shift: zoom.shift.map(|value| value * ui_scale),
                    size,
                    out: size,
                },
            );
            self.emit(
                (device, queue, arena),
                (index, &batch.quads[index]),
                placement,
                Target::Frame,
                ui_scale,
                (&mut frame, &mut pages),
                (keeping, &mut prepared, &mut reusable, &mut eligible_clip),
            );
        }
        self.window = None;

        screen_icons.finish();
        drop(emit);
        {
            use viewer_runtime::redraws::note;
            let mut native = 0;
            let mut plain = 0;
            let mut exact_no_native = 0;
            for quad in &batch.quads {
                match &quad.exact {
                    None => plain += 1,
                    Some(exact) if exact.native.is_some() => native += 1,
                    Some(_) => exact_no_native += 1,
                }
            }
            note("sprite.quads_plain", plain);
            note("sprite.quads_native", native);
            note("sprite.quads_exact_no_native", exact_no_native);
            note("sprite.packets_native", self.prepared[0]);
            note("sprite.packets_batched", self.prepared[1]);
            self.prepared = [0; 2];
        }
        let batching = viewer_runtime::profiling::span("sprite_batch");
        if reuse_kept_windows {
            let stands = keeps.as_deref().expect("keeps is some");
            for now in batch.windows() {
                if now.stamp.painting == 0 {
                    continue;
                }
                if let Some(Some(kept)) = self.window_packets.get_mut(&now.stamp.painting)
                    && (kept.shift != now.shift
                        || now.quads().any(|q| stands.get(q).copied().unwrap_or(false)))
                {
                    kept.shift = now.shift;
                    for (entry, q) in self.window_packet_quads[kept.range.clone()]
                        .iter_mut()
                        .zip(now.quads())
                    {
                        entry.0 = eligible_clip[q].unwrap_or(None);
                        entry.1 = eligible_clip[q].and_then(|_| {
                            batch.quads[q]
                                .exact
                                .as_ref()
                                .and_then(|e| e.native.as_ref().map(Arc::downgrade))
                        });
                        entry.2 = eligible_clip[q].and_then(|_| prepared[q].clone());
                    }
                }
            }
        } else {
            self.window_packets.clear();
            self.window_packet_quads.clear();
            for now in batch.windows() {
                if now.stamp.painting == 0 {
                    continue;
                }
                let pkey = now.stamp.painting;
                if let Some(existing) = self.window_packets.get_mut(&pkey) {
                    *existing = None;
                    continue;
                }
                let range = now.quads();
                if range.clone().any(|q| eligible_clip[q].is_some() && prepared[q].is_some()) {
                    let start = self.window_packet_quads.len();
                    self.window_packet_quads.extend(range.map(|q| match eligible_clip[q] {
                        Some(cb) => (
                            cb,
                            batch.quads[q].exact.as_ref().and_then(|e| e.native.as_ref().map(Arc::downgrade)),
                            prepared[q].clone(),
                        ),
                        None => (None, None, None),
                    }));
                    let end = self.window_packet_quads.len();
                    self.window_packets.insert(
                        pkey,
                        Some(KeptWindow {
                            shift: now.shift,
                            count: now.count,
                            range: start..end,
                        }),
                    );
                }
            }
            self.window_packets_key = Some(cache_key);
        }
        self.prepared_packets = prepared;
        self.runs = batch_runs(
            std::mem::take(&mut self.runs),
            &mut self.native_packets,
            &mut self.native_draws,
            &mut self.array_views,
            arena,
            size,
            &mut self.native_refusals,
        );
        for page in 0..self.fade_pages {
            self.fade_runs[page] = batch_runs(
                std::mem::take(&mut self.fade_runs[page]),
                &mut self.fade_packets,
                &mut self.fade_draws,
                &mut self.array_views,
                arena,
                self.fade.size(page),
                &mut self.native_refusals,
            );
        }
        self.array_views.finish();
        if keeps.is_none() {
            self.bakes.retain(|bake| bake.used);
            self.packets.finish();
        }
        if self.recording {
            let run = |run: &Run| resident::Run {
                native: match run.pipe {
                    Pipe::Native(index) => Some(index),
                    _ => None,
                },
                composite: match run.pipe {
                    Pipe::Composite(page) => Some(page),
                    _ => None,
                },
                texture: run.texture,
                scissor: run.scissor,
                range: run.range.clone(),
            };
            self.resident.runs = self.runs.iter().map(run).collect();
            self.resident.pages = (0..self.fade_pages)
                .map(|page| self.fade_runs[page].iter().map(run).collect())
                .collect();
            self.resident.extents = (0..self.fade_pages).map(|page| self.fade.size(page)).collect();
        }
        drop(batching);
        let _write = viewer_runtime::profiling::span("sprite_write");
        self.count = frame.len() as u32;
        self.written += self.vertices.write(device, queue, &frame)
            + self.fade_vertices.write(device, queue, &pages)
            + self.composite_vertices.write(device, queue, &composites);
        self.scratch = Scratch {
            order,
            frame,
            pages,
            composites,
            icons,
            reusable,
            eligible_clip,
        };
        {
            use viewer_runtime::redraws::note;
            note("sprite.runs", self.runs.len() as u64);
            note("sprite.submissions", self.native_draws.len() as u64);
            note("sprite.legacy_vertices", u64::from(self.count));
        }
    }

    #[expect(clippy::too_many_arguments, reason = "one quad's own inputs and what it may keep")]
    fn emit(
        &mut self,
        (device, queue, arena): (&wgpu::Device, &wgpu::Queue, &shader_pipeline::gpu::Arena),
        (index, quad): (usize, &Quad),
        placement: fade::Placement,
        target: Target,
        ui_scale: f32,
        (frame, pages): (&mut Vec<Vertex>, &mut Vec<Vertex>),
        (keeping, prepared_packets, reusable, eligible_clip): (
            Option<&[bool]>,
            &mut [Option<shader_pipeline::gpu::batch::Data>],
            &mut [Option<(bool, ClipBits, shader_pipeline::gpu::batch::Data)>],
            &mut [Option<ClipBits>],
        ),
    ) {
        let size = placement.size;
        let within = match target {
            Target::Frame => [0, 0, size[0], size[1]],
            Target::Page { cell, .. } => cell,
        };
        let cell_scissor = match target {
            Target::Frame => None,
            Target::Page { cell, .. } => {
                Some([cell[0], cell[1], cell[2] - cell[0], cell[3] - cell[1]])
            }
        };
        if let Some(exact) = &quad.exact {
            let Some(native) = &exact.native else {
                self.reset_stream();
                *self
                    .native_refusals
                    .entry("GUI quad has no compiled effect payload".into())
                    .or_default() += 1;
                arena.refuse("GUI shader: a quad without a compiled effect");
                return;
            };
            let clip = (!placement.is_identity()).then(|| placement.clip());
            let clip_bits = clip.map(|c| {
                [
                    c.scale[0].to_bits(),
                    c.scale[1].to_bits(),
                    c.offset[0].to_bits(),
                    c.offset[1].to_bits(),
                ]
            });
            let frame_reusable = matches!(target, Target::Frame) && native.bake.is_none();
            use shader_pipeline::gpu::stats::{Count, add};
            add(Count::GuiHanded, 1);
            let kept = keeping
                .and_then(|stands| {
                    let held = prepared_packets[index].as_mut()?;
                    if stands[index] {
                        let viewport = super::native_shader::draw::gui_viewport(size, ui_scale);
                        let constants = buffer_zero(native, viewport, clip);
                        held.rebound(&*TRANSFORM_BINDINGS, bytemuck::cast_slice(&constants));
                    }
                    Some(held.clone())
                })
                .or_else(|| {
                    if !frame_reusable {
                        return None;
                    }
                    let (moved, prev_clip, mut held) = reusable[index].take()?;
                    if prev_clip != clip_bits {
                        return None;
                    }
                    if moved {
                        let viewport = super::native_shader::draw::gui_viewport(size, ui_scale);
                        let constants = buffer_zero(native, viewport, clip);
                        held.rebound(&*TRANSFORM_BINDINGS, bytemuck::cast_slice(&constants));
                        held.ensure_bounds(size, &mut self.bounds_scratch);
                    }
                    prepared_packets[index] = Some(held.clone());
                    Some(held)
                });
            let prepared = match kept {
                Some(data) => {
                    if frame_reusable {
                        eligible_clip[index] = Some(clip_bits);
                    }
                    Ok(shader_pipeline::gpu::batch::Packet::Batched(data))
                }
                None => {
                    let mut prepared = self
                        .prepare_target((device, queue, arena), native, (size, ui_scale, clip), target);
                    add(Count::GuiPrepared, 1);
                    prepared_packets[index] = match &mut prepared {
                        Ok(shader_pipeline::gpu::batch::Packet::Batched(data)) => {
                            if frame_reusable {
                                data.ensure_bounds(size, &mut self.bounds_scratch);
                                eligible_clip[index] = Some(clip_bits);
                            }
                            Some(data.clone())
                        }
                        _ => None,
                    };
                    prepared
                }
            };
            if matches!(prepared, Ok(shader_pipeline::gpu::batch::Packet::Native { .. })) {
                add(Count::GuiNative, 1);
            }
            match prepared {
                Ok(submission) => {
                    let scissor = match exact.scissor {
                        Some(clip) => match device_scissor(clip, ui_scale, size)
                            .and_then(|scissor| placement.scissor(scissor, within))
                        {
                            Some(scissor) => Some(scissor),
                            None => return,
                        },
                        None => cell_scissor,
                    };
                    if self.recording {
                        let viewport = super::native_shader::draw::gui_viewport(size, ui_scale);
                        let constants = buffer_zero(native, viewport, clip);
                        self.resident.draws.push(resident::Draw::Native {
                            window: self.window,
                            page: match target {
                                Target::Frame => None,
                                Target::Page { page, .. } => Some(page),
                            },
                            path: native.path.clone(),
                            constants: bytemuck::cast_slice(&constants).to_vec(),
                            extra: native
                                .extra_constants
                                .iter()
                                .map(|(slot, values, _)| {
                                    (*slot, bytemuck::cast_slice(values).to_vec())
                                })
                                .collect(),
                            vertices: native.vertices.clone(),
                            textures: native.textures.clone(),
                            scissor,
                            batched: !matches!(
                                submission,
                                shader_pipeline::gpu::batch::Packet::Native { .. }
                            ),
                        });
                    }
                    let run = |index| Run {
                        pipe: Pipe::Native(index),
                        texture: NO_TEXTURE,
                        scissor,
                        range: 0..0,
                    };
                    match target {
                        Target::Frame => {
                            let index = self.native_packets.len();
                            self.native_packets.push(Some(submission));
                            self.runs.push(run(index));
                        }
                        Target::Page { page, .. } => {
                            let index = self.fade_packets.len();
                            self.fade_packets.push(Some(submission));
                            self.page_runs(page).push(run(index));
                        }
                    }
                }
                Err(_) if self.take_waiting() => self.waited = true,
                Err(reason) => {
                    if self.logged.insert(reason.clone()) {
                        eprintln!("{reason}");
                    }
                    *self.native_refusals.entry(reason).or_default() += native.source_draws;
                    arena.refuse(&gui_refusal(native));
                }
            }
            return;
        }
        self.reset_stream();
        if let Some(group) = self.bind_groups.get_mut(quad.texture)
            && group.is_none()
        {
            *group = self.textures.bind_page(device, &self.layout, quad.texture);
        }
        if self.group(quad.texture).is_none() {
            return;
        }
        let corners = plain_corners(quad, placement, ui_scale);
        let (vertices, runs): (&mut Vec<Vertex>, Option<usize>) = match target {
            Target::Frame => (frame, None),
            Target::Page { page, .. } => (pages, Some(page)),
        };
        let start = vertices.len() as u32;
        vertices.extend(corners);
        let end = vertices.len() as u32;
        if self.recording {
            self.resident.draws.push(resident::Draw::Plain {
                window: self.window,
                page: match target {
                    Target::Frame => None,
                    Target::Page { page, .. } => Some(page),
                },
                texture: quad.texture,
                scissor: cell_scissor,
                vertices: bytemuck::cast_slice(&vertices[start as usize..end as usize]).to_vec(),
            });
        }
        let fresh = Run {
            pipe: Pipe::Legacy,
            texture: quad.texture,
            scissor: cell_scissor,
            range: start..end,
        };
        let extends = |run: &Run| {
            run.pipe == Pipe::Legacy
                && run.texture == quad.texture
                && run.scissor == cell_scissor
                && run.range.end == start
        };
        match runs {
            None => match self.runs.last_mut() {
                Some(run) if extends(run) => run.range.end = end,
                _ => self.runs.push(fresh),
            },
            Some(page) => {
                let runs = self.page_runs(page);
                match runs.last_mut() {
                    Some(run) if extends(run) => run.range.end = end,
                    _ => runs.push(fresh),
                }
            }
        }
    }

    fn prepare_target(
        &mut self,
        (device, queue, arena): (&wgpu::Device, &wgpu::Queue, &shader_pipeline::gpu::Arena),
        native: &super::native_shader::draw::Quad,
        (size, ui_scale, clip): ([u32; 2], f32, Option<fade::ClipAffine>),
        target: Target,
    ) -> Result<shader_pipeline::gpu::batch::Packet, String> {
        match target {
            Target::Frame => {
                self.prepare_native(device, queue, arena, native, (size, ui_scale, clip), None)
            }
            Target::Page { .. } => {
                self.fade_stream.inherit_bindings(&self.native);
                let prepared = self.prepare_native(
                    device,
                    queue,
                    arena,
                    native,
                    (size, ui_scale, clip),
                    Some(self.native_format),
                );
                self.native.inherit_bindings(&self.fade_stream);
                prepared
            }
        }
    }

    fn reset_stream(&mut self) {
        self.native.invalidate_bindings();
    }

    fn page_runs(&mut self, page: usize) -> &mut Vec<Run> {
        if self.fade_runs.len() <= page {
            self.fade_runs.resize_with(page + 1, Vec::new);
        }
        &mut self.fade_runs[page]
    }

    pub fn bake_buffers(&mut self) -> Vec<wgpu::CommandBuffer> {
        std::mem::take(&mut self.bake_buffers)
    }

    pub fn draw(&self, encoder: &mut wgpu::CommandEncoder, targets: &Targets) {
        if self.runs.is_empty() {
            return;
        }
        self.draw_pages(encoder);
        let mut pass = encoder.counted_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sprites"),
            color_attachments: &[Some(targets.output_attachment(wgpu::LoadOp::Load))],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let [width, height] = targets.size();
        self.draw_runs(&mut pass, [width, height]);
    }

    fn draw_pages(&self, encoder: &mut wgpu::CommandEncoder) {
        for (index, page) in self.fade.pages.iter().take(self.fade_pages).enumerate() {
            let mut pass = encoder.counted_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sprite fade page"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &page.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut bound = false;
            let mut previous_native = None;
            let mut scissor = None;
            for run in self.fade_runs.get(index).into_iter().flatten() {
                let [x, y, w, h] = run.scissor.unwrap_or([0, 0, page.size[0], page.size[1]]);
                if scissor != Some([x, y, w, h]) {
                    pass.set_scissor_rect(x, y, w, h);
                    scissor = Some([x, y, w, h]);
                }
                match run.pipe {
                    Pipe::Native(draw) => {
                        let submission = &self.fade_draws[draw];
                        submission.pipeline.draw_after(
                            &mut pass,
                            &submission.draw,
                            previous_native,
                        );
                        previous_native = Some(&submission.draw);
                        bound = false;
                    }
                    Pipe::Legacy => {
                        let Some(group) = self.group(run.texture) else {
                            continue;
                        };
                        previous_native = None;
                        if !bound {
                            shader_pipeline::gpu::stats::pipeline();
                            pass.set_pipeline(&self.fade_legacy);
                            shader_pipeline::gpu::stats::state();
                            pass.set_vertex_buffer(0, self.fade_vertices.slice());
                            shader_pipeline::gpu::stats::bind();
                            pass.set_bind_group(1, &self.sampler, &[]);
                            bound = true;
                        }
                        shader_pipeline::gpu::stats::bind();
                        pass.set_bind_group(0, group, &[]);
                        shader_pipeline::gpu::stats::draw();
                        pass.draw(run.range.clone(), 0..1);
                    }
                    Pipe::Composite(_) => unreachable!("fade pages hold no composites"),
                }
            }
        }
    }

    fn draw_runs(&self, pass: &mut wgpu::RenderPass<'_>, size: [u32; 2]) {
        self.draw_runs_within(pass, size, None);
    }

    fn draw_runs_within(&self, pass: &mut wgpu::RenderPass<'_>, [width, height]: [u32; 2], placed: Option<&Placed>) {
        let mut bound = None;
        let mut previous_native = None;
        let mut scissor = None;
        for run in &self.runs {
            let local = run.scissor.unwrap_or([0, 0, width, height]);
            let Some([x, y, w, h]) = placed.map_or(Some(local), |placed| placed.cut(local)) else { continue };
            if scissor != Some([x, y, w, h]) {
                pass.set_scissor_rect(x, y, w, h);
                scissor = Some([x, y, w, h]);
            }
            if let Pipe::Native(index) = run.pipe {
                let submission = &self.native_draws[index];
                submission
                    .pipeline
                    .draw_after(pass, &submission.draw, previous_native);
                previous_native = Some(&submission.draw);
                bound = None;
                continue;
            }
            previous_native = None;
            if let Pipe::Composite(page) = run.pipe {
                if bound != Some(Pipe::Composite(0)) {
                    shader_pipeline::gpu::stats::pipeline();
                    pass.set_pipeline(if self.layer { &self.fade.layered } else { &self.fade.composite });
                    shader_pipeline::gpu::stats::state();
                    pass.set_vertex_buffer(0, self.composite_vertices.slice());
                    bound = Some(Pipe::Composite(0));
                }
                shader_pipeline::gpu::stats::bind();
                pass.set_bind_group(0, &self.fade.pages[page].group, &[]);
                shader_pipeline::gpu::stats::draw();
                pass.draw(run.range.clone(), 0..1);
                continue;
            }
            if bound != Some(run.pipe) {
                match run.pipe {
                    Pipe::Legacy => {
                        shader_pipeline::gpu::stats::pipeline();
                        pass.set_pipeline(&self.pipeline);
                        shader_pipeline::gpu::stats::state();
                        pass.set_vertex_buffer(0, self.vertices.slice());
                        shader_pipeline::gpu::stats::bind();
                        pass.set_bind_group(1, &self.sampler, &[]);
                    }
                    Pipe::Native(_) | Pipe::Composite(_) => unreachable!(),
                }
                bound = Some(run.pipe);
            }
            let group = match run.pipe {
                Pipe::Legacy => self.group(run.texture),
                Pipe::Native(_) | Pipe::Composite(_) => unreachable!(),
            };
            let Some(group) = group else {
                continue;
            };
            shader_pipeline::gpu::stats::bind();
            pass.set_bind_group(0, group, &[]);
            shader_pipeline::gpu::stats::draw();
            pass.draw(run.range.clone(), 0..1);
        }
    }

    pub fn set_layer(&mut self, layer: bool) {
        self.layer = layer;
    }

    fn layer_ready(&self) -> Result<(), String> {
        if let Some(why) = self.textures.failure() {
            return Err(why.to_owned());
        }
        if !self.layer {
            return Err("the sprite pass is not drawing a layer".into());
        }
        if self.runs.iter().any(|run| run.pipe == Pipe::Legacy) {
            return Err("a layer holds a quad without a compiled effect".into());
        }
        Ok(())
    }

    pub fn draw_placed(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        placed: Placed,
    ) -> Result<(), String> {
        self.layer_ready()?;
        if placed.size[0] == 0 || placed.size[1] == 0 {
            return Ok(());
        }
        self.draw_pages(encoder);
        let mut pass = encoder.counted_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sprite layer in frame"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_viewport(
            placed.origin[0] as f32,
            placed.origin[1] as f32,
            placed.size[0] as f32,
            placed.size[1] as f32,
            0.0,
            1.0,
        );
        self.draw_runs_within(&mut pass, placed.size, Some(&placed));
        Ok(())
    }

    pub fn held_bytes(&self) -> u64 {
        let streams: u64 = [&self.vertices, &self.fade_vertices, &self.composite_vertices]
            .iter()
            .map(|stream| stream.capacity * stream.stride as u64)
            .sum();
        let pages: u64 = self
            .fade
            .pages
            .iter()
            .map(|page| u64::from(page.size[0]) * u64::from(page.size[1]) * texel_bytes(self.native_format))
            .sum();
        let bakes: u64 = self
            .bakes
            .iter()
            .map(|bake| u64::from(bake.source.size[0]) * u64::from(bake.source.size[1]) * texel_bytes(BAKE_FORMAT))
            .sum();
        streams + pages + bakes
    }

    pub fn mirror_bytes(&self) -> u64 {
        [&self.vertices, &self.fade_vertices, &self.composite_vertices]
            .iter()
            .map(|stream| stream.held.len() as u64)
            .sum()
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.native_format
    }

    pub fn draw_layer(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        size: [u32; 2],
    ) -> Result<(), String> {
        self.layer_ready()?;
        self.draw_pages(encoder);
        let mut pass = encoder.counted_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sprite layer"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.draw_runs(&mut pass, size);
        Ok(())
    }

    pub fn quad_count(&self) -> u32 {
        self.count / 6 + self.native_draws.len() as u32
    }

    pub fn fade_pages(&self) -> usize {
        self.fade_pages
    }

    pub fn written_bytes(&self) -> u64 {
        self.written
    }

    fn prepare_native(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        arena: &shader_pipeline::gpu::Arena,
        draw: &super::native_shader::draw::Quad,
        (size, scale, clip): ([u32; 2], f32, Option<fade::ClipAffine>),
        page: Option<wgpu::TextureFormat>,
    ) -> Result<shader_pipeline::gpu::batch::Packet, String> {
        let _span = viewer_runtime::profiling::span("sprite_native");
        let baked = draw.bake.as_ref().map(|bake| {
            self.prepare_bake(device, queue, arena, bake)
                .map(|view| shader_pipeline::gpu::TextureBinding {
                    view,
                    format: BAKE_FORMAT,
                    array: None,
                })
                .map_err(|why| {
                    format!(
                        "effect {:?}, text sprite {:?}: {why}",
                        draw.effect.asset.source.effect, draw.path
                    )
                })
        });
        let mut views = std::mem::take(&mut self.packet_views);
        self.native_views(draw, &mut views);
        let viewport = super::native_shader::draw::gui_viewport(size, scale);
        let prepared = match page {
            None => prepare_draw(
                &mut self.native,
                &mut self.packets,
                arena,
                draw,
                &views,
                baked,
                Output {
                    viewport,
                    format: self.native_format,
                    clip,
                    alpha: frame_alpha(self.layer),
                    layer: self.layer,
                },
            ),
            Some(format) => prepare_draw(
                &mut self.fade_stream,
                &mut self.packets,
                arena,
                draw,
                &views,
                baked,
                Output {
                    viewport,
                    format,
                    clip,
                    alpha: Alpha::Accumulate,
                    layer: false,
                },
            ),
        };
        views.clear();
        self.packet_views = views;
        match &prepared {
            Ok(shader_pipeline::gpu::batch::Packet::Native { .. }) => self.prepared[0] += 1,
            Ok(_) => self.prepared[1] += 1,
            Err(_) => {}
        }
        prepared
    }

    fn note_waiting(&mut self, arena: &shader_pipeline::gpu::Arena) {
        if !self.waited {
            return;
        }
        arena.request_frame();
        let reason = if shader_pipeline::gpu::builds_under_way() == 0 {
            "a GUI draw waited for a pipeline no build was making"
        } else {
            "a GUI draw's pipeline was still being built"
        }
        .to_string();
        *self.native_refusals.entry(reason.clone()).or_default() += 1;
        arena.refuse(&reason);
        shader_pipeline::gpu::stats::add(shader_pipeline::gpu::stats::Count::GuiJoins, 1);
    }

    fn take_waiting(&mut self) -> bool {
        let native = self.native.take_waiting();
        let fade = self.fade_stream.take_waiting();
        let bake = self.bake_stream.take_waiting();
        native || fade || bake
    }

    fn native_views(
        &self,
        draw: &super::native_shader::draw::Quad,
        storage: &mut Vec<(u32, View)>,
    ) {
        packets::views(storage, draw, |id| self.view(id));
    }

    fn prepare_bake(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        arena: &shader_pipeline::gpu::Arena,
        bake: &Arc<super::native_shader::draw::Bake>,
    ) -> Result<wgpu::TextureView, String> {
        let (result, diagnostics) = content_reader_layers::content::diagnostics::capture(|| {
            self.prepare_bake_inner(device, queue, arena, bake)
        });
        diagnostics.credit();
        let revision = self.lazy.version();
        if result.is_ok()
            && let Some(cached) = self
                .bakes
                .iter_mut()
                .find(|cached| cached.revision == revision && cached.source == *bake)
        {
            cached.diagnostics = diagnostics;
        }
        result
    }

    fn prepare_bake_inner(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        arena: &shader_pipeline::gpu::Arena,
        bake: &Arc<super::native_shader::draw::Bake>,
    ) -> Result<wgpu::TextureView, String> {
        let _span = viewer_runtime::profiling::span("sprite_bake");
        let revision = self.lazy.version();
        let stable = bake.draws.iter().all(self_contained);
        if stable
            && let Some(cached) = self
                .bakes
                .iter_mut()
                .find(|c| c.revision == revision && c.source == *bake)
        {
            cached.used = true;
            cached.diagnostics.credit();
            return Ok(cached.view.clone());
        }
        let _made = viewer_runtime::profiling::span("sprite_bake_made");
        let [width, height] = bake.size;
        if width == 0 || height == 0 || width.max(height) > device.limits().max_texture_dimension_2d
        {
            return Err(format!(
                "text bake target {width}x{height} exceeds device limits"
            ));
        }
        let format = BAKE_FORMAT;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("text sprite bake"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        self.bake_stream.inherit_bindings(&self.native);
        let mut submissions = Vec::new();
        for draw in &bake.draws {
            let mut views = std::mem::take(&mut self.bake_views);
            self.native_views(draw, &mut views);
            let submission = prepare_draw(
                &mut self.bake_stream,
                &mut self.packets,
                arena,
                draw,
                &views,
                None,
                Output {
                    viewport: bake.size,
                    format,
                    clip: None,
                    alpha: Alpha::Authored,
                    layer: false,
                },
            );
            views.clear();
            self.bake_views = views;
            submissions.push(submission?);
        }
        let submissions = shader_pipeline::gpu::batch::prepare(
            submissions
                .into_iter()
                .map(|packet| shader_pipeline::gpu::batch::Item {
                    packet,
                    scissor: [0, 0, width, height],
                })
                .collect(),
            &mut self.array_views,
            arena,
            [width, height],
            |reason, count| {
                arena.refuse(&reason);
                *self.native_refusals.entry(reason).or_default() += count;
            },
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.counted_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("text background then alpha MAX glyphs"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut previous = None;
            for (submission, scissor) in &submissions {
                let [x, y, w, h] = scissor.unwrap_or([0, 0, width, height]);
                pass.set_scissor_rect(x, y, w, h);
                submission
                    .pipeline
                    .draw_after(&mut pass, &submission.draw, previous);
                previous = Some(&submission.draw);
            }
        }
        arena.flush(queue);
        self.bake_buffers.push(encoder.finish());
        self.bakes.push(CachedBake {
            source: bake.clone(),
            revision,
            view: view.clone(),
            used: true,
            diagnostics: Default::default(),
        });
        Ok(view)
    }
}

fn sort_order(batch: &Batch, order: &mut Vec<usize>) {
    order.clear();
    order.extend(0..batch.quads.len());
    order.sort_by_key(|&index| {
        let quad = &batch.quads[index];
        (
            quad.present.map_or(1u8, |_| 0),
            quad.present.map_or(0, |present| present.rank),
            quad.layer,
            if quad.exact.is_some() {
                0
            } else {
                quad.texture
            },
        )
    });
}

fn batch_runs(
    runs: Vec<Run>,
    packets: &mut [Option<shader_pipeline::gpu::batch::Packet>],
    draws: &mut Vec<shader_pipeline::stream::Submission>,
    array_views: &mut shader_pipeline::gpu::batch::Views,
    arena: &shader_pipeline::gpu::Arena,
    size: [u32; 2],
    refusals: &mut BTreeMap<String, u64>,
) -> Vec<Run> {
    let mut output = Vec::new();
    let mut pending = Vec::new();
    let mut refuse = |reason: String, count| {
        arena.refuse(&reason);
        *refusals.entry(reason).or_default() += count;
    };
    let mut flush = |pending: &mut Vec<shader_pipeline::gpu::batch::Item>,
                     output: &mut Vec<Run>,
                     draws: &mut Vec<shader_pipeline::stream::Submission>,
                     array_views: &mut shader_pipeline::gpu::batch::Views| {
        if pending.is_empty() {
            return;
        }
        for (submission, scissor) in shader_pipeline::gpu::batch::prepare(
            std::mem::take(pending),
            array_views,
            arena,
            size,
            &mut refuse,
        ) {
            let index = draws.len();
            draws.push(submission);
            output.push(Run {
                pipe: Pipe::Native(index),
                texture: NO_TEXTURE,
                scissor,
                range: 0..0,
            });
        }
    };
    for run in runs {
        if let Pipe::Native(index) = run.pipe {
            pending.push(shader_pipeline::gpu::batch::Item {
                packet: packets[index].take().expect("each packet is drawn once"),
                scissor: run.scissor.unwrap_or([0, 0, size[0], size[1]]),
            });
        } else {
            flush(&mut pending, &mut output, draws, array_views);
            output.push(run);
        }
    }
    flush(&mut pending, &mut output, draws, array_views);
    output
}

const BAKE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

struct CachedBake {
    source: Arc<super::native_shader::draw::Bake>,
    revision: u64,
    view: wgpu::TextureView,
    used: bool,
    diagnostics: content_reader_layers::content::diagnostics::Diagnostics,
}

fn selection_self_contained(
    draw: &super::native_shader::draw::Quad,
    selection: &shader_pipeline::library::Selection,
    has_baked: bool,
) -> bool {
    use content_reader_gui::pdxshader::program::Stage;
    use shader_pipeline::binding;
    let Ok(compiled) = selection.effect.compiled(selection.index) else {
        return false;
    };
    let has_texture = |b: u32| {
        (has_baked && b == binding(0, Stage::Pixel))
            || draw
                .textures
                .iter()
                .any(|(slot, _)| binding(*slot, Stage::Pixel) == b)
    };
    let has_buffer = |b: u32| {
        b == binding(0, Stage::Vertex)
            || (draw.pixel_constants && b == binding(0, Stage::Pixel))
            || draw.extra_constants.iter().any(|(slot, _, _)| {
                binding(*slot, Stage::Vertex) == b || binding(*slot, Stage::Pixel) == b
            })
    };
    let source = &selection.effect.source;
    [&compiled.vertex, &compiled.pixel]
        .into_iter()
        .all(|shader| {
            shader.buffers.iter().all(|b| has_buffer(b.binding))
                && shader.textures.iter().all(|&(b, _)| has_texture(b))
                && shader
                    .samplers
                    .iter()
                    .all(|&b| has_texture(b) && source.sampler(b / 2).is_some())
        })
}

fn self_contained_with_baked(draw: &super::native_shader::draw::Quad, has_baked: bool) -> bool {
    let Ok(Some(selection)) = draw.effect.asset.select(&draw.effect.technique) else {
        return false;
    };
    selection_self_contained(draw, &selection, has_baked)
        && selection
            .recorded()
            .is_none_or(|recorded| selection_self_contained(draw, &recorded, has_baked))
}

fn self_contained(draw: &super::native_shader::draw::Quad) -> bool {
    self_contained_with_baked(draw, false)
}

fn stream_self_contained(batch: &Batch) -> bool {
    batch.quads.iter().all(|quad| {
        quad.exact
            .as_ref()
            .and_then(|exact| exact.native.as_ref())
            .is_none_or(|draw| {
                self_contained_with_baked(draw, draw.bake.is_some())
                    && draw
                        .bake
                        .as_ref()
                        .is_none_or(|bake| bake.draws.iter().all(self_contained))
            })
    })
}

type View = Result<Option<shader_pipeline::gpu::TextureBinding>, String>;

fn frame_alpha(layer: bool) -> Alpha {
    if layer { Alpha::Accumulate } else { Alpha::Cover }
}

struct Output {
    viewport: [u32; 2],
    format: wgpu::TextureFormat,
    clip: Option<fade::ClipAffine>,
    alpha: Alpha,
    layer: bool,
}

const SOURCE_OVER: wgpu::BlendComponent = wgpu::BlendComponent {
    src_factor: wgpu::BlendFactor::SrcAlpha,
    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
    operation: wgpu::BlendOperation::Add,
};

fn unflattenable(blend: Option<wgpu::BlendState>, mask: wgpu::ColorWrites) -> Option<String> {
    match blend {
        Some(blend) if blend.color == SOURCE_OVER && mask.contains(wgpu::ColorWrites::COLOR) => {
            None
        }
        Some(blend) if blend.color == SOURCE_OVER => Some(format!(
            "it writes only {mask:?} of its colour, which a composited image cannot keep"
        )),
        Some(blend) => Some(format!(
            "it blends colour as {:?}, which a composited image cannot reproduce",
            blend.color
        )),
        None => Some("it draws without blending, which a composited image cannot reproduce".into()),
    }
}

fn bind_draw(
    native: &mut shader_pipeline::stream::Stream,
    packets: &mut packets::Cache,
    draw: &super::native_shader::draw::Quad,
    views: &[(u32, View)],
    baked: Option<Result<shader_pipeline::gpu::TextureBinding, String>>,
    &Output {
        viewport,
        clip,
        alpha,
        layer,
        ..
    }: &Output,
) -> (packets::Text, Option<String>) {
    use content_reader_gui::pdxshader::program::Stage;
    let packets::Metadata { label, selection } = packets.metadata(draw);
    let mut refused = baked
        .as_ref()
        .and_then(|baked| baked.as_ref().err().cloned());
    if refused.is_none() {
        refused = views
            .iter()
            .find_map(|(_, view)| view.as_ref().err().cloned());
    }
    let declared = !matches!(selection, Ok(None));
    match selection {
        Ok(selection) => {
            if let Err(why) = native.bind_effect(selection, draw.declaration) {
                refused.get_or_insert(format!("native GUI draw {label:?}: {why}"));
            }
        }
        Err(why) => {
            native.forget_program();
            refused.get_or_insert(why);
        }
    }
    if draw.default_blend {
        native.bind_blend(None, wgpu::ColorWrites::ALL);
    }
    if layer {
        let (blend, mask) = native.blend();
        if let Some(why) = unflattenable(blend, mask) {
            refused.get_or_insert(format!(
                "native GUI draw {label:?} (effect {:?}, technique {}): {why}",
                draw.effect.asset.source.effect, draw.effect.technique
            ));
        }
    }
    native.apply_alpha(alpha);
    let constants = buffer_zero(draw, viewport, clip);
    let known = [std::ops::Range {
        start: 0,
        end: draw.known,
    }];
    for stage in [Stage::Vertex, Stage::Pixel] {
        if stage == Stage::Pixel && !draw.pixel_constants {
            continue;
        }
        native.bind_partial_constants(0, stage, Some(bytemuck::cast_slice(&constants)), &known);
    }
    for (slot, constants, known) in &draw.extra_constants {
        for stage in [Stage::Vertex, Stage::Pixel] {
            native.bind_partial_constants(
                *slot,
                stage,
                Some(bytemuck::cast_slice(constants)),
                known,
            );
        }
    }
    for (slot, view) in views {
        let slot = *slot;
        let view = match (&baked, slot) {
            (Some(baked), 0) => baked.clone().map(Some),
            _ => view.clone(),
        };
        let sampler = declared
            .then(|| draw.effect.asset.source.sampler(slot))
            .flatten();
        match view {
            Ok(view) => native.bind_formatted_texture(slot, Stage::Pixel, view, sampler),
            Err(_) => native.forget_texture(slot, Stage::Pixel, sampler),
        }
    }
    (label, refused)
}

fn buffer_zero(
    draw: &super::native_shader::draw::Quad,
    viewport: [u32; 2],
    clip: Option<fade::ClipAffine>,
) -> Vec<f32> {
    let mut constants = draw.projected_constants(viewport);
    if let Some(clip) = clip {
        fade::apply(clip, &mut constants);
    }
    if draw.declaration == shader_pipeline::vertices::Declaration::LineChart {
        for row in 0..4 {
            for column in row + 1..4 {
                constants.swap(row * 4 + column, column * 4 + row);
            }
        }
    }
    constants
}

fn prepare_draw(
    native: &mut shader_pipeline::stream::Stream,
    packets: &mut packets::Cache,
    arena: &shader_pipeline::gpu::Arena,
    draw: &super::native_shader::draw::Quad,
    views: &[(u32, View)],
    baked: Option<Result<shader_pipeline::gpu::TextureBinding, String>>,
    output: Output,
) -> Result<shader_pipeline::gpu::batch::Packet, String> {
    let (label, refused) = bind_draw(native, packets, draw, views, baked, &output);
    if let Some(reason) = refused {
        return Err(reason);
    }
    native
        .prepare_packet(
            arena,
            &label,
            &draw.vertices,
            draw.stride,
            draw.vertices.len() / draw.stride,
            draw.topology,
            output.format,
            1,
        )
        .map(|mut packet| {
            packet.source_draws(draw.source_draws);
            packet
        })
}

#[derive(Debug, Default, PartialEq, Eq)]
struct SyncPlan {
    drop: Vec<usize>,
    upload: Vec<usize>,
}

fn plan_sync(
    uploaded: &HashMap<usize, u64>,
    failed: &HashMap<usize, u64>,
    resident: &[(usize, u64)],
) -> SyncPlan {
    let live: HashSet<usize> = resident.iter().map(|(id, _)| *id).collect();
    let mut drop: Vec<usize> = uploaded
        .keys()
        .chain(failed.keys())
        .filter(|id| !live.contains(id))
        .copied()
        .collect();
    drop.sort_unstable();
    drop.dedup();
    let upload = resident
        .iter()
        .filter(|(id, revision)| {
            uploaded.get(id) != Some(revision) && failed.get(id) != Some(revision)
        })
        .map(|(id, _)| *id)
        .collect();
    SyncPlan { drop, upload }
}

struct Stream {
    buffer: wgpu::Buffer,
    capacity: u64,
    held: Vec<u8>,
    stride: usize,
}

impl Stream {
    fn new<T>(device: &wgpu::Device) -> Self {
        let stride = std::mem::size_of::<T>();
        Self {
            buffer: buffer(device, INITIAL_VERTICES, stride),
            capacity: INITIAL_VERTICES,
            held: Vec::new(),
            stride,
        }
    }

    fn slice(&self) -> wgpu::BufferSlice<'_> {
        self.buffer.slice(..)
    }

    fn write<T: bytemuck::Pod>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vertices: &[T],
    ) -> u64 {
        if vertices.is_empty() {
            return 0;
        }
        let count = vertices.len() as u64;
        if count > self.capacity {
            self.capacity = count.next_power_of_two();
            self.buffer = buffer(device, self.capacity, self.stride);
            self.held.clear();
        }
        let fresh: &[u8] = bytemuck::cast_slice(vertices);
        let known = self.held.len().min(fresh.len());
        let mut written = 0;
        for span in shader_pipeline::gpu::unheld(0, &fresh[..known], &self.held[..known]) {
            written += (span.end - span.start) as u64;
            shader_pipeline::gpu::stats::write_buffer(
                &queue,
                &self.buffer,
                span.start as u64,
                &fresh[span.clone()],
            );
            self.held[span.clone()].copy_from_slice(&fresh[span]);
        }
        if fresh.len() > known {
            written += (fresh.len() - known) as u64;
            shader_pipeline::gpu::stats::write_buffer(
                &queue,
                &self.buffer,
                known as u64,
                &fresh[known..],
            );
            self.held.resize(fresh.len(), 0);
            self.held[known..].copy_from_slice(&fresh[known..]);
        }
        written
    }
}

static TRANSFORM_BINDINGS: std::sync::LazyLock<[u32; 2]> = std::sync::LazyLock::new(|| {
    use content_reader_gui::pdxshader::program::Stage;
    [
        shader_pipeline::binding(0, Stage::Vertex),
        shader_pipeline::binding(0, Stage::Pixel),
    ]
});

fn plain_quad_corners(quad: &Quad, ui_scale: f32) -> [[f32; 2]; 4] {
    let Some(rotation) = quad.rotation else {
        let [x0, y0, x1, y1] = device_corners(quad.rect, ui_scale);
        return [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    };
    let x0 = quad.rect[0] * ui_scale;
    let y0 = quad.rect[1] * ui_scale;
    let x1 = (quad.rect[0] + quad.rect[2]) * ui_scale;
    let y1 = (quad.rect[1] + quad.rect[3]) * ui_scale;
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    if rotation == 0.0 {
        return corners;
    }
    let centre = [(x0 + x1) * 0.5, (y0 + y1) * 0.5];
    let (sin, cos) = rotation.sin_cos();
    corners.map(|[x, y]| {
        let (dx, dy) = (x - centre[0], y - centre[1]);
        [
            centre[0] + dx * cos + dy * sin,
            centre[1] + dy * cos - dx * sin,
        ]
    })
}

fn plain_corners(quad: &Quad, placement: fade::Placement, ui_scale: f32) -> [Vertex; 6] {
    let corners = plain_quad_corners(quad, ui_scale);
    let filter = filter_mode(ui_scale * placement.scale);
    let [out_width, out_height] = placement.out.map(|v| v as f32);
    let corner = |[x, y]: [f32; 2], u: f32, v: f32| {
        let [x, y] = placement.point([x, y]);
        Vertex {
            position: [x / out_width * 2.0 - 1.0, 1.0 - y / out_height * 2.0],
            uv: [u, v],
            color: quad.color,
            cell: quad.uv,
            filter,
            shade: quad.shade,
        }
    };
    let [u0, v0, u1, v1] = quad.uv;
    [
        corner(corners[0], u0, v0),
        corner(corners[1], u1, v0),
        corner(corners[2], u1, v1),
        corner(corners[0], u0, v0),
        corner(corners[2], u1, v1),
        corner(corners[3], u0, v1),
    ]
}

fn quad_bounds(quad: &Quad, size: [u32; 2], ui_scale: f32) -> Option<[f32; 4]> {
    let corners: [[f32; 2]; 4] = match &quad.exact {
        Some(exact) => {
            let native = exact.native.as_ref()?;
            let viewport = native
                .font_viewport
                .map(|font| font.map(|v| v as f32))
                .unwrap_or_else(|| {
                    super::native_shader::draw::gui_viewport(size, ui_scale).map(|v| v as f32)
                });
            exact.corners.map(|[x, y]| {
                [
                    x / viewport[0] * size[0] as f32,
                    y / viewport[1] * size[1] as f32,
                ]
            })
        }
        None => plain_quad_corners(quad, ui_scale),
    };
    let [x, y] = corners[0];
    let mut bounds = [x, y, x, y];
    for [x, y] in corners {
        bounds = [
            bounds[0].min(x),
            bounds[1].min(y),
            bounds[2].max(x),
            bounds[3].max(y),
        ];
    }
    Some([
        bounds[0] - 1.0,
        bounds[1] - 1.0,
        bounds[2] + 1.0,
        bounds[3] + 1.0,
    ])
}

fn buffer(device: &wgpu::Device, vertices: u64, stride: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("sprite vertices"),
        size: vertices * stride as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub const SHADER: &str = r#"
struct SpriteVertex {
    @location(0) clip_xy: vec2<f32>,
    @location(1) texcoord: vec2<f32>,
    @location(2) tint: vec4<f32>,
    @location(3) cell: vec4<f32>,
    @location(4) sampling: f32,
    @location(5) shade: f32,
}

struct SpriteFragment {
    @builtin(position) position: vec4<f32>,
    @location(0) texcoord: vec2<f32>,
    @location(1) tint: vec4<f32>,
    @location(2) @interpolate(flat) cell: vec4<f32>,
    @location(3) @interpolate(flat) sampling: f32,
    @location(4) @interpolate(flat) shade: f32,
}

@group(0) @binding(0) var sprite_texture: texture_2d<f32>;
@group(1) @binding(0) var sprite_sampler: sampler;

@vertex
fn vertex_main(vertex: SpriteVertex) -> SpriteFragment {
    var fragment: SpriteFragment;
    fragment.position = vec4<f32>(vertex.clip_xy, 0.0, 1.0);
    fragment.texcoord = vertex.texcoord;
    fragment.tint = vertex.tint;
    fragment.cell = vertex.cell;
    fragment.sampling = vertex.sampling;
    fragment.shade = vertex.shade;
    return fragment;
}

fn read_sprite(
    texcoord: vec2<f32>,
    cell: vec4<f32>,
    sampling: f32,
    horizontal: vec2<f32>,
    vertical: vec2<f32>,
) -> vec4<f32> {
    if sampling < 0.5 {
        return textureSampleLevel(sprite_texture, sprite_sampler, texcoord, 0.0);
    }

    let dimensions = vec2<f32>(textureDimensions(sprite_texture, 0));
    let first_corner = min(cell.xy, cell.zw);
    let last_corner = max(cell.xy, cell.zw);
    let middle = (first_corner + last_corner) * 0.5;
    let inset = vec2<f32>(0.5) / dimensions;
    let lower = min(first_corner + inset, middle);
    let upper = max(last_corner - inset, middle);

    if sampling <= 1.5 {
        return textureSampleLevel(
            sprite_texture,
            sprite_sampler,
            clamp(texcoord, lower, upper),
            0.0,
        );
    }

    let footprint = max(abs(horizontal), abs(vertical)) * dimensions;
    let longest_axis = max(footprint.x, footprint.y);
    let count = u32(clamp(ceil(longest_axis - 0.001), 1.0, 4.0));
    let taps_per_axis = f32(count);
    var total = vec4<f32>(0.0);

    for (var row = 0u; row < count; row += 1u) {
        let row_center = (f32(row) + 0.5) / taps_per_axis - 0.5;
        for (var column = 0u; column < count; column += 1u) {
            let column_center = (f32(column) + 0.5) / taps_per_axis - 0.5;
            let horizontal_uv = texcoord + horizontal * column_center;
            let tap = clamp(horizontal_uv + vertical * row_center, lower, upper);
            total += textureSampleLevel(sprite_texture, sprite_sampler, tap, 0.0);
        }
    }
    return total / f32(count * count);
}

fn shade_sprite(source: vec4<f32>, tint: vec4<f32>, shade: f32) -> vec4<f32> {
    if tint.a < 0.0 {
        let luminance = dot(source.rgb, vec3<f32>(0.212671, 0.715160, 0.072169));
        return vec4<f32>(luminance * tint.rgb, source.a * abs(tint.a));
    }

    let tinted = source * tint;
    let brightened = tinted.rgb + shade * (tinted.rgb + vec3<f32>(0.5));
    return vec4<f32>(brightened, tinted.a);
}

@fragment
fn fragment_main(fragment: SpriteFragment) -> @location(0) vec4<f32> {
    let horizontal = dpdx(fragment.texcoord);
    let vertical = dpdy(fragment.texcoord);
    let source = read_sprite(
        fragment.texcoord,
        fragment.cell,
        fragment.sampling,
        horizontal,
        vertical,
    );
    return shade_sprite(source, fragment.tint, fragment.shade);
}
"#;

pub const DISABLED: [f32; 4] = [1.0, 1.0, 1.0, -1.0];

pub fn dump_sprites<'a>(batch: &Batch, extra: &Batch, sprites: &'a mut Batch) -> &'a Batch {
    sprites.clear();
    sprites.quads.extend_from_slice(&batch.quads);
    sprites.quads.extend_from_slice(&extra.quads);
    sprites
}
