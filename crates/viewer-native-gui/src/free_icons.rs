use viewer_gpu::icon_tracks::{Head, IconAnchor, IconFamily};
use std::collections::{HashMap, HashSet};

use viewer_gpu::{camera::Camera, province_map::HeightField, terrain_sight::TerrainSight};
use super::sprites::{Batch, CHILD_SLOTS, Quad};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Present {
    pub pivot: [f32; 2],
    pub scale: f32,
    pub alpha: f32,
    pub rank: u32,
}

impl Present {
    pub(crate) fn unscale(&self, point: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|axis| self.pivot[axis] + (point[axis] - self.pivot[axis]) / self.scale)
    }

    pub fn hittable(&self) -> bool {
        self.alpha >= HIT_ALPHA
    }
}

pub(crate) const SHRINK_FROM: f32 = 0.05;
pub(crate) const SHRINK_TO: f32 = 0.6;
pub(crate) const SMALLEST: f32 = 0.6;
pub(crate) const FADE_SPAN: f32 = 0.2;
pub(crate) const SIGHT_BAND: f32 = 0.25;
pub(crate) const SIGHT_BAND_GROWTH: f32 = 0.002;
pub(crate) const SIGHT_LIFT: f32 = 0.5;
pub(crate) const SIGHT_SKIP: f32 = 1.0;
pub(crate) const HIT_ALPHA: f32 = 0.5;
const DRAWN_ALPHA: f32 = 1.0 / 255.0;

#[derive(Clone, Copy)]
pub struct Ground<'a> {
    pub field: HeightField<'a>,
    pub sight: &'a TerrainSight,
}

pub fn distance_look(distance: f32, cutoff: f32, range: f32) -> (f32, f32) {
    let shrink = smoothstep(SHRINK_FROM * range, SHRINK_TO * range, distance);
    let scale = 1.0 - (1.0 - SMALLEST) * shrink;
    let end = cutoff.min(range);
    let alpha = 1.0 - smoothstep(end * (1.0 - FADE_SPAN), end, distance);
    (scale, alpha)
}

pub fn sight_alpha(ground: &Ground<'_>, eye: [f32; 3], anchor: [f32; 3], distance: f32) -> f32 {
    let band = SIGHT_BAND + SIGHT_BAND_GROWTH * distance;
    let floor = ground.field.surface_height(anchor[0], anchor[2]);
    let target = [anchor[0], anchor[1].max(floor) + SIGHT_LIFT, anchor[2]];
    let clearance = ground
        .sight
        .clearance(&ground.field, eye, target, SIGHT_SKIP, band);
    smoothstep(-band, 0.0, clearance)
}

fn smoothstep(low: f32, high: f32, value: f32) -> f32 {
    if high <= low {
        return if value < low { 0.0 } else { 1.0 };
    }
    let t = ((value - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Clone, Debug, Default)]
pub struct Looks {
    by_icon: HashMap<(IconFamily, u64), Present>,
}

impl Looks {
    pub fn of(&self, family: IconFamily, layer: u64) -> Option<&Present> {
        self.by_icon.get(&(family, layer / u64::from(CHILD_SLOTS)))
    }

    pub fn hit(&self, family: IconFamily, layer: u64, point: [f32; 2]) -> Option<([f32; 2], u32)> {
        self.of(family, layer)
            .filter(|present| present.hittable())
            .map(|present| (present.unscale(point), present.rank))
    }

    pub fn is_empty(&self) -> bool {
        self.by_icon.is_empty()
    }

    pub fn show(&mut self, family: IconFamily, layer: u64, present: Present) {
        self.by_icon
            .insert((family, layer / u64::from(CHILD_SLOTS)), present);
    }
}

pub fn present(
    camera: &Camera,
    viewport: [u32; 2],
    ui_scale: f32,
    ground: Option<&Ground<'_>>,
    batch: &Batch,
    at: Head,
    out: &mut Batch,
) -> Looks {
    out.clear();
    if camera.free().is_none() {
        out.quads.extend_from_slice(&batch.quads);
        return Looks::default();
    }
    let eye = camera.eye();
    let range = camera.object_range();
    let extent = super::gui_resources::viewport(viewport, ui_scale);
    let projection = camera.view_projection(viewport);
    let mut terrain_alpha = HashMap::new();
    let mut visibility = |world: [f32; 3], distance| {
        ground.map_or(1.0, |ground| {
            *terrain_alpha.entry(world.map(f32::to_bits))
                .or_insert_with(|| sight_alpha(ground, eye, world, distance))
        })
    };
    let mut seen: HashMap<[u32; 6], Option<(Present, f32)>> = HashMap::with_capacity(batch.quads.len() / 4);
    let mut shown: Vec<[u32; 6]> = Vec::with_capacity(batch.quads.len() / 8);
    let mut prev_key: Option<[u32; 6]> = None;
    for quad in &batch.quads {
        let Some(anchor) = &quad.anchor else {
            continue;
        };
        let key = anchor.key();
        if prev_key == Some(key) {
            continue;
        }
        prev_key = Some(key);
        if seen.contains_key(&key) {
            continue;
        }
        let world = anchor.at(batch.track_of(anchor), at);
        let look = look(camera, &projection, extent, range, anchor, world, &mut visibility);
        if look.is_some() {
            shown.push(key);
        }
        seen.insert(key, look);
    }
    shown.sort_by(|a, b| {
        let distance = |key| seen[key].as_ref().map_or(0.0, |(_, distance)| *distance);
        distance(b).total_cmp(&distance(a))
    });
    for (rank, key) in shown.iter().enumerate() {
        if let Some(Some((present, _))) = seen.get_mut(key) {
            present.rank = rank as u32;
        }
    }
    let mut looks = Looks {
        by_icon: HashMap::with_capacity(shown.len()),
    };
    out.quads.reserve(batch.quads.len());
    let mut unanchored: Vec<&Quad> = Vec::new();
    let mut cached_key: Option<([u32; 6], Option<Present>)> = None;
    let mut last_shown: Option<([u32; 6], IconFamily, u64)> = None;
    for quad in &batch.quads {
        let Some(anchor) = &quad.anchor else {
            unanchored.push(quad);
            continue;
        };
        let key = anchor.key();
        let present = match cached_key {
            Some((k, present)) if k == key => present,
            _ => {
                let present = seen.get(&key).and_then(|entry| entry.map(|(p, _)| p));
                cached_key = Some((key, present));
                present
            }
        };
        let Some(present) = present else {
            continue;
        };
        let slot = (key, anchor.family, quad.layer / u64::from(CHILD_SLOTS));
        if last_shown != Some(slot) {
            looks.show(anchor.family, quad.layer, present);
            last_shown = Some(slot);
        }
        out.quads.push(Quad {
            present: Some(present),
            ..quad.clone()
        });
    }
    out.quads.extend(unanchored.into_iter().cloned());
    looks
}

pub fn defer_cold_art(batch: &mut Batch, looks: &mut Looks, mut pending: impl FnMut(usize) -> bool) -> Vec<usize> {
    let mut pages = Vec::new();
    let mut icons = HashSet::new();
    let mut screen = HashSet::new();
    for (index, quad) in batch.quads.iter().enumerate() {
        let before = pages.len();
        quad.visit_static_textures(|id| {
            if pending(id) {
                pages.push(id);
            }
        });
        if pages.len() != before {
            if let Some(present) = quad.present {
                icons.insert(present.rank);
            } else {
                screen.insert(index);
            }
        }
    }
    if !pages.is_empty() {
        looks.by_icon.clear();
        let mut index = 0;
        batch.quads.retain(|quad| {
            let keep = quad.present.map_or_else(|| !screen.contains(&index), |present| !icons.contains(&present.rank));
            index += 1;
            if keep && let (Some(anchor), Some(present)) = (&quad.anchor, quad.present) {
                looks.show(anchor.family, quad.layer, present);
            }
            keep
        });
    }
    pages
}

fn look(
    camera: &Camera,
    projection: &[[f32; 4]; 4],
    extent: [i32; 2],
    range: f32,
    anchor: &IconAnchor,
    world: [f32; 3],
    visibility: &mut impl FnMut([f32; 3], f32) -> f32,
) -> Option<(Present, f32)> {
    let distance = camera.icon_distance(world);
    if distance.is_nan() || distance >= anchor.cutoff.min(range) {
        return None;
    }
    let (scale, alpha) = distance_look(distance, anchor.cutoff, range);
    if alpha < DRAWN_ALPHA {
        return None;
    }
    let pivot = camera.project_map_icon_with(projection, world, extent)?.position;
    let margin = (1024.0 * scale).max(256.0);
    if !pivot[0].is_finite()
        || !pivot[1].is_finite()
        || pivot[0] < -margin
        || pivot[0] > extent[0] as f32 + margin
        || pivot[1] < -margin
        || pivot[1] > extent[1] as f32 + margin
    {
        return None;
    }
    let alpha = alpha * visibility(world, distance);
    (alpha >= DRAWN_ALPHA).then_some((
        Present {
            pivot,
            scale,
            alpha,
            rank: 0,
        },
        distance,
    ))
}
