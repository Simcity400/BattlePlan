
use std::collections::BTreeMap;

use super::camera::{Camera, Slack, frustum::{self, OBJECT_TOP}};
use crate::province_map::ProvinceMap;

const BOX_HEIGHT: f32 = OBJECT_TOP;

const SIDE_MARGIN: f32 = 10.0;

pub const OPEN: [f32; 4] = [0.0, 0.0, 0.0, f32::MIN];

pub type Planes = [[f32; 4]; 6];

#[derive(Clone, Debug)]
pub struct Admission {
    views: Vec<Planes>,
    eyes: Vec<[f32; 3]>,
    turn: f32,
}

impl Admission {
    pub fn new(camera: Camera, viewport: [u32; 2]) -> Self {
        Self::held(camera, viewport, Slack::NONE)
    }

    pub fn padded(camera: Camera, viewport: [u32; 2], pad: f32) -> Self {
        Self::held(camera, viewport, Slack { pad, turn: 0.0 })
    }

    pub fn held(camera: Camera, viewport: [u32; 2], slack: Slack) -> Self {
        let views = views_out(camera, viewport, slack);
        Self {
            eyes: views.iter().map(Camera::eye).collect(),
            views: views
                .into_iter()
                .map(|view| planes_out(view, viewport, SIDE_MARGIN + slack.pad))
                .collect(),
            turn: slack.turn,
        }
    }

    pub fn admits(&self, bounds: [f32; 4]) -> bool {
        self.admits_box([
            [bounds[0], 0.0, bounds[1]],
            [bounds[2], BOX_HEIGHT, bounds[3]],
        ])
    }

    pub fn admits_box(&self, bounds: [[f32; 3]; 2]) -> bool {
        self.views.iter().zip(&self.eyes).any(|(planes, eye)| {
            let reach = if self.turn > 0.0 { self.turn * furthest(bounds, *eye) } else { 0.0 };
            !planes.iter().any(|&plane| outside(plane, bounds, 0.0, reach))
        })
    }

    pub fn admits_province(&self, boxes: &BTreeMap<u32, [f32; 4]>, province: u32) -> bool {
        boxes
            .get(&province)
            .is_some_and(|bounds| self.admits(*bounds))
    }
}

pub fn views(camera: Camera, viewport: [u32; 2]) -> Vec<Camera> {
    views_out(camera, viewport, Slack::NONE)
}

fn views_out(mut camera: Camera, viewport: [u32; 2], slack: Slack) -> Vec<Camera> {
    if camera.free().is_some() {
        return free_views(camera, viewport, slack);
    }
    let pad = slack.pad;
    let width = camera.map.x();
    let corners = footprint(camera, viewport);
    let [west_top, east_top, west_bottom, east_bottom] = corners;
    let [orig_east, orig_west] = reaches([west_top - pad, east_top + pad, west_bottom - pad, east_bottom + pad], width);
    let shift = crossed(corners, width);
    camera.center[0] += shift;
    let [next_east, next_west] = reaches(
        [west_top + shift - pad, east_top + shift + pad, west_bottom + shift - pad, east_bottom + shift + pad],
        width,
    );
    let [east, west] = [orig_east || next_east, orig_west || next_west];
    let mut views = vec![camera];
    for (shift, reached) in [(-width, east), (width, west)] {
        if reached {
            let mut view = camera;
            view.center[0] += shift;
            views.push(view);
        }
    }
    views
}

pub fn seam_shift(camera: Camera, viewport: [u32; 2]) -> f32 {
    if camera.free().is_some() {
        return 0.0;
    }
    crossed(footprint(camera, viewport), camera.map.x())
}

fn crossed([west_top, east_top, west_bottom, east_bottom]: [f32; 4], width: f32) -> f32 {
    let min_x = west_top.min(west_bottom);
    let max_x = east_top.max(east_bottom);
    let mid = 0.5 * (min_x + max_x);
    let mut shift = 0.0;
    if (east_top < 0.0 && east_bottom < 0.0) || (min_x < -width && mid < 0.0) {
        shift += width;
    }
    if (width < west_top && width < west_bottom) || (max_x > 2.0 * width && mid > width) {
        shift -= width;
    }
    shift
}

fn free_views(camera: Camera, viewport: [u32; 2], slack: Slack) -> Vec<Camera> {
    let mut views = vec![camera];
    let width = camera.map.x();
    if width.is_nan() || width <= 0.0 {
        return views;
    }
    let shift = (camera.center[0] / width).floor() * width;
    views[0].center[0] -= shift;
    let main = views[0];
    let range = main.object_range();
    let reach = if slack.turn > 0.0 {
        frustum::turned_corners(&main, viewport, main.lens().near, range, slack.turn)
            .and_then(|corners| frustum::bounds(&frustum::in_band(&corners, 0.0, BOX_HEIGHT)))
    } else {
        main.reach(viewport, range, [0.0, BOX_HEIGHT])
    };
    let Some([x0, _, x1, _]) = reach else {
        return views;
    };
    let [x0, x1] = [x0 - SIDE_MARGIN - slack.pad, x1 + SIDE_MARGIN + slack.pad];
    for copies in seam_copies(x0, x1, width) {
        let mut view = main;
        view.center[0] -= copies as f32 * width;
        views.push(view);
    }
    views
}

pub(crate) fn seam_copies(x0: f32, x1: f32, width: f32) -> Vec<i32> {
    if !(width > 0.0 && x0.is_finite() && x1.is_finite()) {
        return Vec::new();
    }
    let first = (x0 / width).floor() as i32;
    let last = ((x1 / width).ceil() as i32 - 1).max(first);
    let reach = first.unsigned_abs().max(last.unsigned_abs()) as i32;
    (1..=reach)
        .flat_map(|distance| [distance, -distance])
        .filter(|copy| (first..=last).contains(copy))
        .collect()
}

pub(super) fn footprint(camera: Camera, viewport: [u32; 2]) -> [f32; 4] {
    let [top_left, top_right, bottom_left, bottom_right, _] = water_footprint(camera, viewport);
    [top_left[0], top_right[0], bottom_left[0], bottom_right[0]]
}

pub fn water_footprint(camera: Camera, viewport: [u32; 2]) -> [[f32; 2]; 5] {
    let [width, height] = viewport.map(|size| size.max(1) as f32);
    let eye = camera.eye();
    let point = |screen| {
        let [a, b, c] = camera.ray(screen, viewport);
        let length = (a * a + b * b + c * c).sqrt();
        let [a, b, c] = if length == 0.0 {
            [0.0; 3]
        } else {
            [a / length, b / length, c / length]
        };
        let cap = eye[1] * 5.0;
        let distance = if b < -0.001 {
            let water = (eye[1] - super::camera::WATER_HEIGHT) / b.abs();
            if water >= 0.0 {
                if water <= cap { water } else { cap }
            } else {
                0.0
            }
        } else {
            cap
        };
        [a * distance + eye[0], c * distance + eye[2]]
    };
    [
        point([0.0, 0.0]),
        point([width, 0.0]),
        point([0.0, height]),
        point([width, height]),
        point([width * 0.5, height * 0.5]),
    ]
}

pub(super) fn reaches(
    [west_top, east_top, west_bottom, east_bottom]: [f32; 4],
    width: f32,
) -> [bool; 2] {
    let [mut east, mut west] = [false; 2];
    if west_top < 0.0 || west_bottom < 0.0 {
        west = true;
    } else if width < west_top || width < west_bottom {
        east = true;
    }
    if width < east_top || width < east_bottom {
        east = true;
    } else if east_top < 0.0 || east_bottom < 0.0 {
        west = true;
    }
    [east, west]
}

pub fn side_planes(camera: Camera, viewport: [u32; 2]) -> Planes {
    planes_out(camera, viewport, SIDE_MARGIN)
}

fn planes_out(camera: Camera, viewport: [u32; 2], margin: f32) -> Planes {
    let m = camera.view_projection(viewport);
    let plane =
        |column: usize, sign: f32| std::array::from_fn(|row| m[row][3] + sign * m[row][column]);
    let [left, right, top, bottom] = [plane(0, 1.0), plane(0, -1.0), plane(1, -1.0), plane(1, 1.0)]
        .map(|plane| {
            let [a, b, c, d] = normalize(plane);
            [-a, -b, -c, -d - margin]
        });
    let [near, far] = match camera.free() {
        None => [OPEN; 2],
        Some(free) => {
            let [fx, fy, fz] = camera.look_direction();
            let eye = camera.eye();
            let depth = fx * eye[0] + fy * eye[1] + fz * eye[2];
            let range = camera.object_range();
            [
                [-fx, -fy, -fz, depth + free.lens.near - margin],
                [fx, fy, fz, -depth - range - margin],
            ]
        }
    };
    [left, right, top, bottom, near, far]
}

fn normalize([a, b, c, d]: [f32; 4]) -> [f32; 4] {
    let length = (a * a + b * b + c * c).sqrt();
    if length == 0.0 {
        return [a, b, c, d];
    }
    let scale = 1.0 / length;
    [a * scale, b * scale, c * scale, scale * d]
}

pub fn admits_box(bounds: [[f32; 3]; 2], offset: f32, planes: &Planes) -> bool {
    !planes.iter().any(|&plane| outside(plane, bounds, offset, 0.0))
}

fn outside([a, b, c, d]: [f32; 4], bounds: [[f32; 3]; 2], offset: f32, reach: f32) -> bool {
    let x = if a > 0.0 { bounds[0][0] } else { bounds[1][0] } + offset;
    let y = if b > 0.0 { bounds[0][1] } else { bounds[1][1] };
    let z = if c > 0.0 { bounds[0][2] } else { bounds[1][2] };
    x * a + b * y + c * z + d > reach
}

fn furthest(bounds: [[f32; 3]; 2], eye: [f32; 3]) -> f32 {
    let span = |axis: usize| (bounds[0][axis] - eye[axis]).abs().max((bounds[1][axis] - eye[axis]).abs());
    let [x, y, z] = [span(0), span(1), span(2)];
    (x * x + y * y + z * z).sqrt()
}

pub fn province_boxes(map: &ProvinceMap<'_>) -> BTreeMap<u32, [f32; 4]> {
    let mut boxes: BTreeMap<u32, [i32; 4]> = BTreeMap::new();
    if map.width == 0 {
        return BTreeMap::new();
    }
    for (row, ids) in map.ids.chunks(map.width as usize).enumerate() {
        let z = map.height as i32 - 1 - row as i32;
        let mut start = 0;
        while start < ids.len() {
            let id = ids[start];
            let end = start + ids[start..].iter().take_while(|next| **next == id).count();
            if id != 0 {
                let entry = boxes
                    .entry(id)
                    .or_insert([start as i32, z, end as i32 - 1, z]);
                entry[0] = entry[0].min(start as i32);
                entry[1] = entry[1].min(z);
                entry[2] = entry[2].max(end as i32 - 1);
                entry[3] = entry[3].max(z);
            }
            start = end;
        }
    }
    boxes
        .into_iter()
        .map(|(id, b)| {
            let even = |value: i32| (value & !1) as f32;
            (id, [even(b[0]), even(b[1]), even(b[2] + 2), even(b[3] + 2)])
        })
        .collect()
}

