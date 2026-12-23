use super::terrain_shader::{Patch, SIDE, TILES, every_patch, tile_place};
use content_reader_gui::pdxshader::program::Program;
use content_reader_image::{Bytes, dds};
use content_reader_layers::stop;
use shader_pipeline::library::Effect;
use std::{collections::BTreeMap, io, sync::Arc};
use viewer_runtime::deferred::Deferred;

const CELL: usize = 8;
const REACH: f32 = 8.0;
const FILTER: usize = 2;

pub type ReadTint = Box<dyn FnOnce() -> io::Result<dds::Texture> + Send>;
pub type Refine<'a> = &'a dyn Fn(&'static str, Box<dyn FnOnce() + Send>);

pub struct Sources {
    pub heights: Bytes,
    pub map: [u32; 2],
    pub tint: ReadTint,
    pub terrain: Arc<Effect>,
    pub water: Arc<Effect>,
}

pub struct SeaCover {
    terrain: Arc<Program>,
    water: Arc<Program>,
    covered: Deferred<Result<Covered, String>>,
}

pub(super) type Tiles = BTreeMap<Patch, u64>;

struct Covered {
    surface: f32,
    depth: f32,
    tiles: Arc<Tiles>,
}

pub(super) fn refined<T: Send + Sync + 'static>(refine: Refine<'_>, name: &'static str, make: impl FnOnce() -> T + Send + 'static) -> Deferred<T> {
    let made = Deferred::lazy(make);
    let job = made.clone();
    refine(name, Box::new(move || {
        job.get();
    }));
    made
}

pub(super) fn stays_lit(why: &str) {
    if !stop::requested() {
        eprintln!("map: land under the sea stays lit: {why}");
    }
}

impl SeaCover {
    pub fn start(sources: Sources, refine: Refine<'_>) -> Self {
        let (terrain, water) = (Arc::clone(&sources.terrain.source), Arc::clone(&sources.water.source));
        let known = [&terrain, &water].into_iter().all(|program| viewer_gpu::zero_work::checked(program));
        let covered = if known {
            refined(refine, "map sea cover", move || Covered::new(sources).inspect_err(|why| stays_lit(why)))
        } else {
            Deferred::ready(Err("the land or water program is not the one this was checked with".into()))
        };
        Self { terrain, water, covered }
    }

    pub(super) fn under_way(&self) -> bool {
        self.covered.try_get().is_none_or(Result::is_ok)
    }

    pub(super) fn tiles(&self, terrain: &Arc<Effect>) -> Option<Arc<Tiles>> {
        self.of(terrain).map(|covered| Arc::clone(&covered.tiles))
    }

    pub(super) fn hides(&self, terrain: &Arc<Effect>, water: &Arc<Effect>, inverse: &[[f32; 4]; 4], size: [u32; 2]) -> bool {
        self.of(terrain).is_some_and(|covered| Arc::ptr_eq(&self.water, &water.source) && covered.hides(inverse, size))
    }

    fn of(&self, terrain: &Arc<Effect>) -> Option<&Covered> {
        self.covered.try_get()?.as_ref().ok().filter(|_| Arc::ptr_eq(&self.terrain, &terrain.source))
    }
}

impl Covered {
    fn new(sources: Sources) -> Result<Self, String> {
        let wanted = || stop::check().map_err(|error| error.to_string());
        wanted()?;
        let surface = super::terrain_shader::water_height(&sources.water)?;
        let map = sources.map.map(|side| side as usize);
        let tint = (sources.tint)().map_err(|error| error.to_string())?;
        wanted()?;
        let lit = lit_cells(&tint, map)?;
        drop(tint);
        wanted()?;
        let (open, depth) = open_cells(&sources.heights, map, surface, &lit)?;
        wanted()?;
        let shut = Shut::new(&open, map.map(|side| side / CELL));
        wanted()?;
        let tiles = every_patch(sources.map)
            .filter_map(|patch| {
                let covered = shut.tiles(patch);
                (covered != 0).then_some((patch, covered))
            })
            .collect();
        Ok(Self { surface, depth, tiles: Arc::new(tiles) })
    }

    fn hides(&self, inverse: &[[f32; 4]; 4], size: [u32; 2]) -> bool {
        let world = |clip: [f32; 2], depth: f32| {
            let clip = [clip[0], clip[1], depth, 1.0];
            let at: [f32; 4] = std::array::from_fn(|column| (0..4).map(|row| clip[row] * inverse[row][column]).sum());
            [at[0] / at[3], at[1] / at[3], at[2] / at[3]]
        };
        let surface = |clip: [f32; 2]| {
            let (near, far) = (world(clip, 0.0), world(clip, 1.0));
            let along: [f32; 3] = std::array::from_fn(|axis| far[axis] - near[axis]);
            let share = (self.surface - near[1]) / along[1];
            (near[1] > self.surface && along[1] < 0.0).then(|| ([near[0] + along[0] * share, near[2] + along[2] * share], along[0].hypot(along[2]) / -along[1]))
        };
        let pixel = size.map(|side| 2.0 / side.max(1) as f32);
        [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]].into_iter().all(|corner: [f32; 2]| {
            let inward = |axis: usize| {
                let mut at = corner;
                at[axis] -= corner[axis] * pixel[axis];
                surface(at)
            };
            let (Some((here, slant)), Some((beside, _)), Some((above, _))) = (surface(corner), inward(0), inward(1)) else {
                return false;
            };
            let apart = |other: [f32; 2]| (here[0] - other[0]).hypot(here[1] - other[1]);
            self.depth * slant + (apart(beside) + apart(above)) / 2.0 <= REACH
        })
    }
}

fn lit_cells(tint: &dds::Texture, [width, height]: [usize; 2]) -> Result<Vec<bool>, String> {
    let [mip] = tint.mips.as_slice() else {
        return Err("the terrain tint is not one image".into());
    };
    let [image] = mip.as_slice() else {
        return Err("the terrain tint has smaller copies".into());
    };
    let (columns, rows) = (image.width as usize, image.height as usize);
    if tint.format != dds::TextureFormat::Rgba8
        || columns == 0
        || rows == 0
        || !width.is_multiple_of(columns)
        || !height.is_multiple_of(rows)
        || image.data.len() != columns * rows * 4
    {
        return Err("the terrain tint is not plain pixels over whole map pixels".into());
    }
    let (across, down) = (width / columns, height / rows);
    let wide = width.div_ceil(CELL);
    let mut lit = vec![false; wide * height.div_ceil(CELL)];
    for (row, line) in image.data.chunks_exact(columns * 4).enumerate() {
        for (column, _) in line.chunks_exact(4).enumerate().filter(|(_, texel)| texel[3] != 0) {
            for (up, right) in (0..3).flat_map(|up| (0..3).map(move |right| (up, right))) {
                let bottom = height - ((row + rows + up - 1) % rows + 1) * down;
                let left = (column + columns + right - 1) % columns * across;
                for z in bottom / CELL..=(bottom + down - 1) / CELL {
                    lit[z * wide + left / CELL..=z * wide + (left + across - 1) / CELL].fill(true);
                }
            }
        }
    }
    Ok(lit)
}

fn open_cells(heights: &[u8], [width, height]: [usize; 2], water: f32, lit: &[bool]) -> Result<(Vec<bool>, f32), String> {
    let whole = |side: usize| side != 0 && side.is_multiple_of(CELL);
    if !whole(width) || !whole(height) || heights.len() != width * height {
        return Err(format!("the {width}x{height} map is not in whole {CELL}-pixel cells of its heightmap"));
    }
    let (columns, rows) = (width / CELL, height / CELL);
    if lit.len() != columns * rows {
        return Err("the terrain tint belongs to another map size".into());
    }
    let scale = viewer_gpu::province_map::HEIGHT_SCALE;
    let deepest_shore = (0..=u8::MAX)
        .rev()
        .find(|&byte| f32::from(byte) / 95.7 < 0.953 && f32::from(byte) * scale < water)
        .ok_or("no height is under the shore")?;
    let mut open: Vec<bool> = lit.iter().map(|lit| !lit).collect();
    let mut lowest = u8::MAX;
    for (row, line) in heights.chunks_exact(width).enumerate() {
        let cells = &mut open[(height - 1 - row) / CELL * columns..][..columns];
        for (cell, texels) in cells.iter_mut().zip(line.chunks_exact(CELL)) {
            let highest = texels.iter().fold(0, |most, &byte| most.max(byte));
            *cell &= highest <= deepest_shore;
            if *cell {
                lowest = texels.iter().fold(lowest, |least, &byte| least.min(byte));
            }
        }
    }
    Ok((open, water - f32::from(lowest) * scale))
}

struct Shut {
    sums: Vec<u32>,
    columns: usize,
    rows: usize,
}

impl Shut {
    fn new(open: &[bool], [columns, rows]: [usize; 2]) -> Self {
        let wide = columns + 1;
        let mut sums = vec![0u32; wide * (rows + 1)];
        for (z, line) in open.chunks_exact(columns).enumerate() {
            let mut along = 0;
            for (x, open) in line.iter().enumerate() {
                along += u32::from(!open);
                sums[(z + 1) * wide + x + 1] = sums[z * wide + x + 1] + along;
            }
        }
        Self { sums, columns, rows }
    }

    fn none_in(&self, x: [usize; 2], z: [usize; 2]) -> bool {
        let at = |x: usize, z: usize| self.sums[z * (self.columns + 1) + x];
        at(x[1], z[1]) + at(x[0], z[0]) == at(x[0], z[1]) + at(x[1], z[0])
    }

    fn tiles(&self, patch: Patch) -> u64 {
        let step = patch.step as usize;
        let (tile, margin) = (SIDE as usize / TILES * step, REACH as usize + FILTER + step);
        let span = |origin: u32, index: usize, cells: usize| {
            let start = origin as usize + index * tile;
            let end = (start + tile + margin).div_ceil(CELL);
            (end <= cells).then_some([start.checked_sub(margin)? / CELL, end])
        };
        (0..TILES * TILES)
            .filter(|&at| {
                let [column, row] = tile_place(at);
                span(patch.origin[0], column, self.columns)
                    .zip(span(patch.origin[1], row, self.rows))
                    .is_some_and(|(x, z)| self.none_in(x, z))
            })
            .fold(0, |tiles, at| tiles | 1 << at)
    }
}
