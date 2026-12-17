
use super::{Clip, Hit, Holder, Rect, truncate_f32};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct AlphaMask {
    pub width: i32,
    pub transparent: Arc<[u8]>,
}

#[derive(Clone, Debug, PartialEq)]
struct AlphaHit {
    mask: Option<AlphaMask>,
    scale: f32,
    offset: [i32; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct HitGeometry {
    pub form: Hit,
    position: [i32; 2],
    viewport: [i32; 2],
    parents: Vec<(f32, [i32; 2])>,
    initial: [f32; 2],
    shape: Shape,
    clip: Option<Clip>,
    alpha: Option<AlphaHit>,
}

#[derive(Clone, Debug, PartialEq)]
enum Shape {
    Sprite {
        size: [i32; 2],
        frame: [f32; 2],
        physical: [i32; 2],
    },
    Text {
        local: [i32; 2],
        size: [i32; 2],
        measured_height: i32,
    },
    Rectangle([i32; 2]),
}

impl HitGeometry {
    pub(super) fn sprite(
        position: [i32; 2],
        size: [i32; 2],
        frame: [f32; 2],
        form: Hit,
        viewport: [i32; 2],
        physical: [i32; 2],
        clip: Option<Clip>,
    ) -> Self {
        Self {
            form,
            position,
            viewport,
            parents: Vec::new(),
            initial: [0.0; 2],
            shape: Shape::Sprite {
                size,
                frame,
                physical,
            },
            clip,
            alpha: None,
        }
    }

    pub(super) fn text(
        graphics: [i32; 2],
        local: [i32; 2],
        size: [i32; 2],
        measured_height: i32,
        viewport: [i32; 2],
        clip: Option<Clip>,
    ) -> Self {
        Self {
            form: Hit::Frame,
            position: graphics,
            viewport,
            parents: Vec::new(),
            initial: [0.0; 2],
            shape: Shape::Text {
                local,
                size,
                measured_height,
            },
            clip,
            alpha: None,
        }
    }

    pub(super) fn rectangle(
        position: [i32; 2],
        size: [i32; 2],
        viewport: [i32; 2],
        clip: Option<Clip>,
    ) -> Self {
        Self {
            form: Hit::Frame,
            position,
            viewport,
            parents: Vec::new(),
            initial: [0.0; 2],
            shape: Shape::Rectangle(size),
            clip,
            alpha: None,
        }
    }


    pub(super) fn with_alpha(
        mut self,
        mask: Option<AlphaMask>,
        scale: f32,
        offset: [i32; 2],
    ) -> Self {
        self.alpha = Some(AlphaHit {
            mask,
            scale,
            offset,
        });
        self
    }

    pub(super) fn inherit(&mut self, scale: f32, position: [i32; 2]) {
        self.parents.insert(0, (scale, position));
    }

    pub(super) fn placed(&self, holder: &Holder, place: [i32; 2], clip: Option<Clip>) -> Self {
        let mut hit = self.clone();
        hit.translate([0, 1].map(|axis| holder.logical[axis].wrapping_add(place[axis])));
        if let Some(parents) = &holder.hit_scales {
            let mut outer = parents.clone();
            outer.append(&mut hit.parents);
            hit.parents = outer;
        } else {
            hit.parents.insert(0, (holder.scale, holder.logical));
            hit.initial = [0, 1]
                .map(|axis| hit.initial[axis] + holder.origin[axis] - holder.logical[axis] as f32);
        }
        hit.clip = clip;
        hit
    }

    fn translate(&mut self, offset: [i32; 2]) {
        self.position = [0, 1].map(|axis| self.position[axis].wrapping_add(offset[axis]));
        for (_, position) in &mut self.parents {
            *position = [0, 1].map(|axis| position[axis].wrapping_add(offset[axis]));
        }
    }

    pub fn shifted(&self, origin: [i32; 2]) -> Self {
        let mut hit = self.clone();
        hit.translate(origin);
        hit.clip = hit.clip.map(|clip| {
            [
                clip[0].wrapping_add(origin[0]),
                clip[1].wrapping_add(origin[1]),
                clip[2].wrapping_add(origin[0]),
                clip[3].wrapping_add(origin[1]),
            ]
        });
        hit
    }

    fn wrapper_local(&self, position: [i32; 2]) -> [f32; 2] {
        let half = self.viewport.map(|v| v as f32 * 0.5);
        let at = [0, 1].map(|axis| {
            position[axis].wrapping_add((self.viewport[axis] as f64 * 0.5) as i32) as f32
        });
        [at[0] + -(self.viewport[0] as f32) * 0.5, half[1] - at[1]]
    }

    fn world(&self) -> ([f32; 2], [f32; 2], f32) {
        let mut logical = [0; 2];
        let mut translation = [self.initial[0], -self.initial[1]];
        let mut scale = 1.0f32;
        for &(own, at) in &self.parents {
            let relative = [0, 1].map(|axis| at[axis].wrapping_sub(logical[axis]));
            advance(
                &mut translation,
                &mut scale,
                self.wrapper_local(relative),
                own,
                None,
            );
            logical = at;
        }
        let relative = [0, 1].map(|axis| self.position[axis].wrapping_sub(logical[axis]));
        let (world, pivot) = match self.shape {
            Shape::Sprite { size, physical, .. } => {
                let half = physical.map(|v| v as f32 * 0.5);
                let local = [
                    relative[0] as f32 + -(physical[0] as f32) * 0.5,
                    (half[1] - size[1] as f32) - relative[1] as f32,
                ];
                advance(&mut translation, &mut scale, local, 1.0, Some(half));
                let world = [
                    half[0] + translation[0],
                    -((translation[1] - half[1]) + size[1] as f32),
                ];
                (world, [world[0], world[1] + size[1] as f32])
            }
            Shape::Text {
                local,
                measured_height,
                ..
            } => {
                advance(
                    &mut translation,
                    &mut scale,
                    [relative[0] as f32, -(relative[1] as f32)],
                    1.0,
                    None,
                );
                let world = [
                    local[0] as f32 + translation[0],
                    local[1] as f32 - translation[1],
                ];
                (world, [world[0], world[1] + measured_height as f32])
            }
            Shape::Rectangle(size) => {
                advance(
                    &mut translation,
                    &mut scale,
                    self.wrapper_local(relative),
                    1.0,
                    None,
                );
                let half = self.viewport.map(|v| v as f32 * 0.5);
                let pivot = [
                    half[0] + translation[0],
                    -((translation[1] - half[1]) + size[1] as f32),
                ];
                ([translation[0], -translation[1]], pivot)
            }
        };
        (world, pivot, scale)
    }

    pub fn bounds(&self) -> Option<Rect> {
        let (world, pivot, inherited) = self.world();
        let at = world.map(truncate_f32);
        let size = match self.shape {
            Shape::Sprite { frame, .. } => frame,
            Shape::Text { size, .. } | Shape::Rectangle(size) => size.map(|v| v as f32),
        };
        let scale = if scaled(inherited) { inherited } else { 1.0 };
        let low = [0, 1].map(|axis| ((at[axis] as f32 - 1.0) - pivot[axis]) * scale + pivot[axis]);
        let high = [0, 1]
            .map(|axis| ((at[axis] as f32 + size[axis] + 1.0) - pivot[axis]) * scale + pivot[axis]);
        let mut rect = [
            low[0].min(high[0]),
            low[1].min(high[1]),
            (high[0] - low[0]).abs(),
            (high[1] - low[1]).abs(),
        ];
        if let Some([left, top, right, bottom]) = self.clip {
            let end = [
                (rect[0] + rect[2]).min(right as f32),
                (rect[1] + rect[3]).min(bottom as f32),
            ];
            rect[0] = rect[0].max(left as f32);
            rect[1] = rect[1].max(top as f32);
            rect[2] = end[0] - rect[0];
            rect[3] = end[1] - rect[1];
        }
        (rect.iter().all(|v| v.is_finite()) && rect[2] >= 0.0 && rect[3] >= 0.0).then_some(rect)
    }

    pub fn contains(&self, point: [f32; 2]) -> bool {
        if self.clip.is_some_and(|[left, top, right, bottom]| {
            point[0] < left as f32
                || (right as f32) < point[0]
                || point[1] < top as f32
                || (bottom as f32) < point[1]
        }) {
            return false;
        }
        self.contains_unclipped(point)
    }

    pub(super) fn contains_unclipped(&self, point: [f32; 2]) -> bool {
        if self.form == Hit::Through {
            return false;
        }
        let (world, pivot, inherited) = self.world();
        let point = if scaled(inherited) {
            [0, 1].map(|axis| (point[axis] - pivot[axis]) / inherited + pivot[axis])
        } else {
            point
        };
        let at = world.map(truncate_f32);
        let inside = match self.shape {
            Shape::Text { size, .. } => {
                let point = point.map(truncate_f32);
                (0..2).all(|axis| {
                    at[axis] < point[axis] && point[axis] < at[axis].wrapping_add(size[axis])
                })
            }
            Shape::Sprite { frame, .. } => {
                let point = point.map(truncate_f32);
                (0..2).all(|axis| {
                    at[axis] <= point[axis] && (point[axis] as f32) < frame[axis] + at[axis] as f32
                })
            }
            Shape::Rectangle(size) => (0..2).all(|axis| {
                at[axis] as f32 <= point[axis]
                    && point[axis] < at[axis].wrapping_add(size[axis]) as f32
            }),
        };
        if !inside {
            return false;
        }
        if self.form != Hit::Alpha {
            return true;
        }
        let Some(AlphaHit {
            mask: Some(mask),
            scale,
            offset,
        }) = &self.alpha
        else {
            return true;
        };
        let [x, y] = [0, 1].map(|axis| {
            truncate_f32(truncate_f32(point[axis] - world[axis]) as f32 / scale)
                .wrapping_add(offset[axis])
        });
        let index = y.wrapping_mul(mask.width).wrapping_add(x);
        usize::try_from(index)
            .ok()
            .and_then(|index| mask.transparent.get(index))
            .is_none_or(|&transparent| transparent == 0)
    }
}

fn scaled(value: f32) -> bool {
    (value - 1.0).abs() > 0.001
}

fn advance(
    translation: &mut [f32; 2],
    scale: &mut f32,
    local: [f32; 2],
    own: f32,
    half: Option<[f32; 2]>,
) {
    let incoming = *scale;
    if own.abs() > 0.001 {
        *scale = own * incoming;
    }
    let delta = incoming - 1.0;
    let added = [translation[0] + local[0], local[1] + translation[1]];
    *translation = if delta.abs() > 0.001 {
        let correction = half.map_or(local, |half| [half[0] + local[0], local[1] - half[1]]);
        [
            correction[0] * delta + added[0],
            correction[1] * delta + added[1],
        ]
    } else {
        added
    };
}
