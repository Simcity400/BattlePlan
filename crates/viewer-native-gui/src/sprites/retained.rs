use super::{Batch, Exact, Quad};
use crate::native_shader::draw;
use std::sync::Arc;


pub(super) struct Upload {
    quads: usize,
    windows: Vec<super::BatchWindow>,
    loose: Vec<(usize, Quad)>,
    order: Vec<usize>,
    size: [u32; 2],
    scale: u32,
    artwork: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stands {
    Window(super::WindowKey, super::WindowStamp, [i32; 2], u32),
    Loose,
}

impl Upload {
    pub(super) fn new(
        batch: &Batch,
        order: &[usize],
        size: [u32; 2],
        scale: f32,
        artwork: Option<u64>,
    ) -> Self {
        let mut upload = Self {
            quads: 0,
            windows: Vec::new(),
            loose: Vec::new(),
            order: Vec::new(),
            size,
            scale: scale.to_bits(),
            artwork,
        };
        upload.update(batch, order, size, scale, artwork);
        upload
    }

    pub(super) fn update(
        &mut self,
        batch: &Batch,
        order: &[usize],
        size: [u32; 2],
        scale: f32,
        artwork: Option<u64>,
    ) {
        self.quads = batch.quads.len();
        self.windows.clear();
        self.windows.extend(batch.windows());
        self.loose.clear();
        self.loose.extend(
            (0..self.quads)
                .filter(|index| stands(&self.windows, *index) == Stands::Loose)
                .map(|index| (index, batch.quads[index].clone())),
        );
        self.order.clear();
        if order.len() == batch.quads.len() {
            self.order.extend_from_slice(order);
        }
        self.size = size;
        self.scale = scale.to_bits();
        self.artwork = artwork;
    }

    fn stood(&self, index: usize) -> Stands {
        stands(&self.windows, index)
    }

    pub(super) fn matches(
        &self,
        batch: &Batch,
        size: [u32; 2],
        scale: f32,
        artwork: Option<u64>,
    ) -> bool {
        self.size == size
            && self.scale == scale.to_bits()
            && self.artwork == artwork
            && self.quads == batch.quads.len()
            && self.windows.iter().copied().eq(batch.windows())
            && self
                .loose
                .iter()
                .all(|(index, quad)| same_quad(quad, &batch.quads[*index]))
    }

    pub(super) fn moved_windows(
        &self,
        batch: &Batch,
        size: [u32; 2],
        scale: f32,
        artwork: Option<u64>,
    ) -> Option<Vec<usize>> {
        if self.size != size
            || self.scale != scale.to_bits()
            || self.artwork != artwork
            || self.quads != batch.quads.len()
        {
            return None;
        }
        let mut moved = Vec::new();
        let mut windows = batch.windows();
        for (at, held) in self.windows.iter().enumerate() {
            let now = windows.next()?;
            if (now.key, now.stamp, now.first, now.count)
                != (held.key, held.stamp, held.first, held.count)
            {
                return None;
            }
            if now.shift != held.shift {
                moved.push(at);
            }
        }
        if windows.next().is_some() {
            return None;
        }
        self.loose
            .iter()
            .all(|(index, quad)| same_quad(quad, &batch.quads[*index]))
            .then_some(moved)
    }

    pub(super) fn window(&self, at: usize) -> super::BatchWindow {
        self.windows[at]
    }

    pub(super) fn matches_in_order(
        &self,
        batch: &Batch,
        order: &[usize],
        size: [u32; 2],
        scale: f32,
        artwork: Option<u64>,
    ) -> bool {
        if self.size != size
            || self.scale != scale.to_bits()
            || self.artwork != artwork
            || self.quads != batch.quads.len()
            || self.order.len() != self.quads
            || order.len() != batch.quads.len()
        {
            return false;
        }
        let windows: Vec<_> = batch.windows().collect();
        order.iter().zip(&self.order).all(|(&now, &then)| {
            let stands = stands(&windows, now);
            match (stands, self.stood(then)) {
                (Stands::Window(..), _) | (_, Stands::Window(..)) => stands == self.stood(then),
                (Stands::Loose, Stands::Loose) => self
                    .loose
                    .binary_search_by_key(&then, |(index, _)| *index)
                    .is_ok_and(|at| same_drawn(&batch.quads[now], &self.loose[at].1)),
            }
        })
    }
}

fn stands(windows: &[super::BatchWindow], index: usize) -> Stands {
    let at = windows.partition_point(|window| (window.first as usize) <= index);
    match at.checked_sub(1).map(|at| windows[at]) {
        Some(window) if window.quads().contains(&index) => {
            Stands::Window(window.key, window.stamp, window.shift, index as u32 - window.first)
        }
        _ => Stands::Loose,
    }
}

#[inline]
fn floats(a: &[f32], b: &[f32]) -> bool {
    let a: &[u8] = bytemuck::cast_slice(a);
    a == bytemuck::cast_slice::<_, u8>(b)
}

fn same_quad(a: &Quad, b: &Quad) -> bool {
    a.layer == b.layer && same_drawn(a, b)
}

fn same_drawn(a: &Quad, b: &Quad) -> bool {
    a.texture == b.texture
        && floats(&a.rect, &b.rect)
        && floats(&a.uv, &b.uv)
        && floats(&a.color, &b.color)
        && match (a.rotation, b.rotation) {
            (None, None) => true,
            (Some(a), Some(b)) => a.to_bits() == b.to_bits(),
            _ => false,
        }
        && a.shade.to_bits() == b.shade.to_bits()
        && match (a.anchor, b.anchor) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.family == b.family
                    && floats(&a.world, &b.world)
                    && a.cutoff.to_bits() == b.cutoff.to_bits()
            }
            _ => false,
        }
        && match (a.present, b.present) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.rank == b.rank
                    && floats(&a.pivot, &b.pivot)
                    && a.scale.to_bits() == b.scale.to_bits()
                    && a.alpha.to_bits() == b.alpha.to_bits()
            }
            _ => false,
        }
        && match (&a.exact, &b.exact) {
            (None, None) => true,
            (Some(a), Some(b)) => same_exact(a, b),
            _ => false,
        }
}

fn same_exact(a: &Exact, b: &Exact) -> bool {
    a.scissor == b.scissor
        && a.technique == b.technique
        && a.blend == b.blend
        && a.samplers == b.samplers
        && a.second == b.second
        && a.masking == b.masking
        && floats(
            bytemuck::cast_slice(&a.corners),
            bytemuck::cast_slice(&b.corners),
        )
        && floats(bytemuck::cast_slice(&a.uv), bytemuck::cast_slice(&b.uv))
        && floats(&a.lod_bias, &b.lod_bias)
        && floats(&a.offsets, &b.offsets)
        && floats(&a.inputs, &b.inputs)
        && floats(&a.second_color, &b.second_color)
        && match (&a.native, &b.native) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || same_native(a, b),
            _ => false,
        }
}

fn same_native_constants(a: &draw::Quad, b: &draw::Quad) -> bool {
    if floats(&a.constants, &b.constants) {
        return true;
    }
    if a.constants.len() != b.constants.len() || a.constants.len() < 26 {
        return false;
    }
    if !floats(&a.constants[..24], &b.constants[..24]) || !floats(&a.constants[26..], &b.constants[26..]) {
        return false;
    }
    let Ok(Some(selection)) = a.effect.asset.select(&a.effect.technique) else {
        return false;
    };
    let Ok(program) = selection.effect.compiled(selection.index) else {
        return false;
    };
    let time_same = a.constants[24].to_bits() == b.constants[24].to_bits()
        || program.settles(0, draw::SPRITE_TIME, u32::MAX)
            == Some(shader_pipeline::clock::Settling::NOW);
    if !time_same {
        return false;
    }
    a.constants[25].to_bits() == b.constants[25].to_bits()
        || program.settles(0, draw::SPRITE_ANIMATION_TIME, u32::MAX)
            == Some(shader_pipeline::clock::Settling::NOW)
}

fn same_native(a: &draw::Quad, b: &draw::Quad) -> bool {
    a.stride == b.stride
        && a.known == b.known
        && a.pixel_constants == b.pixel_constants
        && a.font_viewport == b.font_viewport
        && a.topology == b.topology
        && a.default_blend == b.default_blend
        && a.declaration == b.declaration
        && a.effect.technique == b.effect.technique
        && (Arc::ptr_eq(&a.effect.asset, &b.effect.asset) || a.effect.asset == b.effect.asset)
        && same_native_constants(a, b)
        && a.textures == b.textures
        && a.extra_constants.len() == b.extra_constants.len()
        && a.extra_constants
            .iter()
            .zip(&b.extra_constants)
            .all(|(a, b)| a.0 == b.0 && a.2 == b.2 && floats(&a.1, &b.1))
        && a.path == b.path
        && a.vertices == b.vertices
        && match (&a.bake, &b.bake) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                Arc::ptr_eq(a, b)
                    || (a.size == b.size
                        && a.draws.len() == b.draws.len()
                        && a.draws.iter().zip(&b.draws).all(|(a, b)| same_native(a, b)))
            }
            _ => false,
        }
}
