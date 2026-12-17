
use viewer_gpu::camera::Camera;
use viewer_gpu::camera::frustum::{OBJECT_TOP, TERRAIN_TOP};

use viewer_scene_base::line_lod::MARGIN;
use super::terrain_shader::SIDE;
use super::terrain_shader::{Block, Cover};

const LOD_DISTANCES: [f32; 4] = [150.0, 350.0, 750.0, 1600.0];

pub const UNTILED_MAP: &str =
    "the terrain needs the map's width and height in whole 64-pixel terrain blocks";

pub fn cover_for(camera: Camera, viewport: [u32; 2]) -> Cover {
    let map = [camera.map.width, camera.map.height];
    if map.contains(&0) || !map.iter().all(|side| side.is_multiple_of(SIDE)) {
        return Cover::Refused(UNTILED_MAP);
    }
    Cover::Blocks(blocks(camera, viewport))
}

pub fn wrap_copies(camera: Camera, viewport: [u32; 2]) -> Vec<f32> {
    let Some(free) = camera.free() else {
        return viewer_scene_base::line_lod::wrap_offsets(
            camera.visible_ground(viewport, MARGIN),
            camera.map.x(),
        );
    };
    let map = [camera.map.x(), camera.map.y()];
    let planes = camera.frustum_planes(viewport);
    let copies: Vec<f32> = viewer_scene_base::line_lod::free_wrap_offsets(
        camera.reach(viewport, free.lens.far, [0.0, OBJECT_TOP]),
        camera.map.x(),
    )
    .into_iter()
    .filter(|offset| in_view(*offset, map, &planes))
    .collect();
    if copies.is_empty() { vec![0.0] } else { copies }
}

fn in_view(offset: f32, map: [f32; 2], planes: &[[f32; 4]; 6]) -> bool {
    let bounds = [
        [offset, 0.0, 0.0],
        [map[0] + offset, OBJECT_TOP, map[1]],
    ];
    !planes.iter().any(|plane| outside(*plane, bounds))
}

pub fn blocks(camera: Camera, viewport: [u32; 2]) -> Vec<Block> {
    let map = [camera.map.width, camera.map.height];
    let (columns, rows) = ((map[0] / SIDE) as usize, (map[1] / SIDE) as usize);
    if columns == 0 || rows == 0 {
        return Vec::new();
    }
    let copies = wrap_copies(camera, viewport);
    let planes = camera.frustum_planes(viewport);
    let steps = steps([columns, rows], camera.eye(), &copies);
    let level = |row: usize, column: usize| steps[row * columns + column];
    let mut out = Vec::new();
    for offset in copies {
        let copy_start = out.len();
        for row in 0..rows {
            for column in 0..columns {
                let at = level(row, column);
                let span = 1usize << at;
                if !row.is_multiple_of(span) || !column.is_multiple_of(span) {
                    continue;
                }
                let origin = [(column as u32) * SIDE, (row as u32) * SIDE];
                let step = span as u32;
                if outside_view(origin, step, offset, map, &planes) {
                    continue;
                }
                out.push(Block {
                    origin,
                    step,
                    offset,
                    snap: [
                        row >= span && level(row - span, column) > at,
                        row + span + 1 < rows && level(row + span, column) > at,
                        column >= span && level(row, column - span) > at,
                        column + span + 1 < columns && level(row, column + span) > at,
                    ],
                });
            }
        }
        out[copy_start..].sort_by_key(|block| block.step);
    }
    out
}

fn steps(blocks: [usize; 2], eye: [f32; 3], copies: &[f32]) -> Vec<u8> {
    steps_with_distances(blocks, eye, copies, &LOD_DISTANCES[..levels(blocks)])
}

fn levels(blocks: [usize; 2]) -> usize {
    blocks
        .into_iter()
        .map(|count| match count {
            _ if count.is_multiple_of(16) => 4,
            _ if count.is_multiple_of(8) => 3,
            _ if count.is_multiple_of(4) => 2,
            _ => 1,
        })
        .min()
        .unwrap_or(1)
}

fn steps_with_distances(blocks: [usize; 2], eye: [f32; 3], copies: &[f32], distances: &[f32]) -> Vec<u8> {
    let [columns, rows] = blocks;
    let side = SIDE as f32;
    let high = TERRAIN_TOP - eye[1];
    let nearest_square = |edges: [f32; 2], eye: f32| {
        edges
            .into_iter()
            .map(|edge| (edge - eye) * (edge - eye))
            .fold(f32::MAX, f32::min)
    };
    let across: Vec<f32> = (0..columns)
        .map(|column| {
            let x = column as f32 * side;
            copies
                .iter()
                .map(|offset| nearest_square([x + offset, x + side + offset], eye[0]))
                .fold(f32::MAX, f32::min)
        })
        .collect();
    let along: Vec<f32> = (0..rows)
        .map(|row| {
            let z = row as f32 * side;
            nearest_square([z, z + side], eye[2])
        })
        .collect();
    let mut nearest = Vec::with_capacity(columns * rows);
    for row in &along {
        nearest.extend(across.iter().map(|across| across + row + high * high));
    }
    let mut pyramid: Vec<(usize, Vec<f32>)> = vec![(columns, nearest)];
    for level in 1..=distances.len() {
        let (below_columns, below) = &pyramid[level - 1];
        let below_rows = below.len() / below_columns;
        let (wide, tall) = (below_columns.div_ceil(2), below_rows.div_ceil(2));
        let mut least = vec![f32::MAX; wide * tall];
        for row in 0..below_rows {
            for column in 0..*below_columns {
                let at = (row / 2) * wide + column / 2;
                least[at] = least[at].min(below[row * below_columns + column]);
            }
        }
        pyramid.push((wide, least));
    }
    (0..rows * columns)
        .map(|at| {
            let (row, column) = (at / columns, at % columns);
            for (level, distance) in distances.iter().enumerate().rev() {
                let (wide, least) = &pyramid[level + 1];
                if least[(row >> (level + 1)) * wide + (column >> (level + 1))]
                    > distance * distance
                {
                    return level as u8 + 1;
                }
            }
            0
        })
        .collect()
}

fn outside_view(origin: [u32; 2], step: u32, offset: f32, map: [u32; 2], planes: &[[f32; 4]; 6]) -> bool {
    let extent = SIDE * step;
    let end = [
        (origin[0] + extent).min(map[0]),
        (origin[1] + extent).min(map[1]),
    ];
    let bounds = [
        [origin[0] as f32 + offset, 0.0, origin[1] as f32],
        [end[0] as f32 + offset, TERRAIN_TOP, end[1] as f32],
    ];
    planes.iter().any(|plane| outside(*plane, bounds))
}

fn outside([a, b, c, d]: [f32; 4], [min, max]: [[f32; 3]; 2]) -> bool {
    let x = if a > 0.0 { max[0] } else { min[0] };
    let y = if b > 0.0 { max[1] } else { min[1] };
    let z = if c > 0.0 { max[2] } else { min[2] };
    a * x + b * y + c * z + d < 0.0
}
