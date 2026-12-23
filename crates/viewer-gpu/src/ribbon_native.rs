use crate::ribbon_content::{ArrowType, OrderDraw, OrderVertex};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};
use crate::{
    camera::Camera,
    province_admission::{Planes, admits_box, side_planes},
    ribbon_content::{Mode, Vertex},
};

#[derive(Debug, PartialEq)]
pub struct Draw {
    pub index: usize,
    pub offsets: Vec<f32>,
}

#[derive(Default)]
pub struct View {
    pub buckets: Vec<Vec<Draw>>,
    pub labels: Vec<usize>,
}

fn offsets(bounds: [[f32; 3]; 2], width: f32, planes: &Planes) -> Vec<f32> {
    let seam = if bounds[0][0] < 0. {
        Some(width)
    } else if bounds[1][0] > width {
        Some(-width)
    } else {
        None
    };
    std::iter::once(0.)
        .chain(seam)
        .filter(|offset| admits_box(bounds, *offset, planes))
        .collect()
}

pub fn plans<'a>(
    draws: &[OrderDraw],
    camera: Camera,
    viewport: [u32; 2],
    wraps: &[f32],
    select: impl Fn(&OrderDraw, Mode) -> Option<&'a ArrowType>,
) -> BTreeMap<Mode, Vec<View>> {
    let mut seen = BTreeSet::new();
    [Mode::Shadow, Mode::Main, Mode::Seethrough, Mode::Late]
        .into_iter()
        .map(|mode| {
            if matches!(mode, Mode::Shadow | Mode::Main) {
                seen.clear();
            }
            let views = wraps
                .iter()
                .enumerate()
                .map(|(view, wrap)| {
                    let mut camera = camera;
                    camera.center[0] -= wrap;
                    let planes = side_planes(camera, viewport);
                    let mut result = View::default();
                    let mut base = 0;
                    for bucket in draws.chunk_by(|a, b| a.declaration_index == b.declaration_index)
                    {
                        let mut admitted = Vec::new();
                        for (local, draw) in bucket.iter().enumerate() {
                            let index = base + local;
                            if view != 0 && seen.contains(&index) {
                                continue;
                            }
                            let Some(arrow) = select(draw, mode) else {
                                continue;
                            };
                            let offsets = offsets(draw.bounds, camera.map.x(), &planes);
                            if offsets.is_empty() {
                                continue;
                            }
                            let inner = arrow.mask_inner != [0.; 3];
                            let outer = arrow.mask_outer != [0.; 3];
                            if inner || outer {
                                seen.insert(index);
                            }
                            if mode != Mode::Shadow
                                && inner
                                && result.labels.len() < 0x200
                                && let Some(label) = draw.label
                            {
                                result.labels.push(label);
                            }
                            admitted.push(Draw { index, offsets });
                        }
                        base += bucket.len();
                        if !admitted.is_empty() {
                            result.buckets.push(admitted);
                        }
                    }
                    result
                })
                .collect();
            (mode, views)
        })
        .collect()
}

pub fn bounds(vertices: &[OrderVertex]) -> [[f32; 3]; 2] {
    let mut bounds = [vertices[0].position; 2];
    for vertex in &vertices[1..] {
        extend_bounds(&mut bounds, [vertex.position; 2]);
    }
    bounds
}

pub(crate) fn extend_bounds(bounds: &mut [[f32; 3]; 2], other: [[f32; 3]; 2]) {
    for axis in 0..3 {
        bounds[0][axis] = bounds[0][axis].min(other[0][axis]);
        bounds[1][axis] = bounds[1][axis].max(other[1][axis]);
    }
}

pub fn vertices(
    source: &[OrderVertex],
    controls: usize,
    head: bool,
) -> (Vec<Vertex>, Vec<Range<u32>>) {
    let head_count = if head { 4 } else { 0 };
    let body = source.len() - head_count;
    let actual = controls * 2 + head_count;
    let capacity = (actual / 512 + 1) * 512;
    let mut vertices = Vec::with_capacity(capacity);
    let convert = |v: &OrderVertex| Vertex {
        position: v.position,
        padding: 0,
        uv: v.uv_head_variant,
    };
    vertices.extend(source[body..].iter().rev().map(convert));
    for _ in body / 2..controls {
        vertices.extend(source[body - 2..body].iter().rev().map(convert));
    }
    vertices.extend(source[..body].iter().rev().map(convert));
    vertices.resize(capacity, *vertices.last().expect("two controls"));
    let strips = if head {
        vec![0..4, 3..actual as u32]
    } else {
        std::iter::once(0..capacity as u32).collect()
    };
    (vertices, strips)
}
