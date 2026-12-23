
use super::terrain_shader::{Patch, SIDE, heights_into, vertex_heights};

const STORED_PER_BYTE: i16 = 10;

pub(crate) struct Coast {
    cap: i16,
    levels: Vec<Level>,
}

struct Level {
    columns: u32,
    rows: u32,
    wet: Vec<u64>,
}

impl Level {
    fn wet(&self, column: u32, row: u32) -> bool {
        let bit = (row * self.columns + column) as usize;
        (self.wet[bit >> 6] >> (bit & 63)) & 1 != 0
    }

    fn near(&self, step: u32, x: u32, z: u32) -> bool {
        let [column, row] = [x / step, z / step];
        [column + self.columns - 1, column].into_iter().any(|column| {
            let column = column % self.columns;
            [row.checked_sub(1), Some(row)]
                .into_iter()
                .flatten()
                .filter(|&row| row < self.rows)
                .any(|row| self.wet(column, row))
        })
    }
}

impl Coast {
    pub fn new(bytes: &[u8], map: [u32; 2], water: f32, scale: f32, widest: u32) -> Self {
        let below = |byte: u8| f32::from(byte) * scale < water;
        let threshold = (0..=u8::MAX).rev().find(|&byte| below(byte));
        let cap = threshold.unwrap_or(0);
        let mut levels: Vec<Level> = Vec::new();
        let mut step = 2;
        while step <= widest.max(2) {
            let [columns, rows] = map.map(|side| side.div_ceil(step));
            let bits = columns as usize * rows as usize;
            let mut wet = vec![0u64; bits.div_ceil(64)];
            match levels.last() {
                None => {
                    if let Some(max_wet) = threshold {
                        let map_w = map[0] as usize;
                        let map_h = map[1] as usize;
                        let cols = columns as usize;
                        for row in 0..rows as usize {
                            let z0 = row * 2;
                            let z1 = z0 + 1;
                            let r0 = (z0 < map_h).then(|| (map_h - 1 - z0) * map_w);
                            let r1 = (z1 < map_h).then(|| (map_h - 1 - z1) * map_w);
                            let row_bit = row * cols;
                            for column in 0..cols {
                                let x0 = column * 2;
                                let x1 = x0 + 1;
                                let mut found = false;
                                if let Some(base) = r0 {
                                    if x0 < map_w && bytes[base + x0] <= max_wet {
                                        found = true;
                                    } else if x1 < map_w && bytes[base + x1] <= max_wet {
                                        found = true;
                                    }
                                }
                                if !found && let Some(base) = r1 {
                                    if x0 < map_w && bytes[base + x0] <= max_wet {
                                        found = true;
                                    } else if x1 < map_w && bytes[base + x1] <= max_wet {
                                        found = true;
                                    }
                                }
                                if found {
                                    let bit = row_bit + column;
                                    wet[bit >> 6] |= 1u64 << (bit & 63);
                                }
                            }
                        }
                    }
                }
                Some(finer) => {
                    let fcols = finer.columns;
                    let frows = finer.rows;
                    let cols = columns as usize;
                    for row in 0..rows as usize {
                        let z0 = (row * 2) as u32;
                        let z1 = z0 + 1;
                        let row_bit = row * cols;
                        for column in 0..cols {
                            let x0 = (column * 2) as u32;
                            let x1 = x0 + 1;
                            let mut found = false;
                            if z0 < frows {
                                found = (x0 < fcols && finer.wet(x0, z0))
                                    || (x1 < fcols && finer.wet(x1, z0));
                            }
                            if !found && z1 < frows {
                                found = (x0 < fcols && finer.wet(x0, z1))
                                    || (x1 < fcols && finer.wet(x1, z1));
                            }
                            if found {
                                let bit = row_bit + column;
                                wet[bit >> 6] |= 1u64 << (bit & 63);
                            }
                        }
                    }
                }
            }
            levels.push(Level { columns, rows, wet });
            step *= 2;
        }
        Self {
            cap: i16::from(cap) * STORED_PER_BYTE,
            levels,
        }
    }

    fn level(&self, step: u32) -> Option<&Level> {
        (step >= 2 && step.is_power_of_two())
            .then(|| self.levels.get(step.trailing_zeros() as usize - 1))
            .flatten()
    }

    fn capped(&self, height: i16, step: Option<u32>, x: u32, z: u32) -> i16 {
        match step.and_then(|step| Some((step, self.level(step)?))) {
            Some((step, level)) if height > self.cap && level.near(step, x, z) => self.cap,
            _ => height,
        }
    }

    fn patch_may_have_wet(&self, origin: [u32; 2], step: u32) -> bool {
        let Some(coarse) = step.checked_mul(SIDE) else {
            return true;
        };
        let Some(level) = self.level(coarse) else {
            return true;
        };
        let col = origin[0] / coarse;
        let row = origin[1] / coarse;
        let cols = level.columns;
        let rows = level.rows;
        let c_prev = if col == 0 { cols - 1 } else { col - 1 };
        let c_next = if col + 1 == cols { 0 } else { col + 1 };
        for r in [row.checked_sub(1), Some(row), (row + 1 < rows).then_some(row + 1)]
            .into_iter()
            .flatten()
        {
            for c in [c_prev, col, c_next] {
                if level.wet(c, r) {
                    return true;
                }
            }
        }
        false
    }

    pub fn cap(
        &self,
        positions: &[[i16; 4]],
        origin: [u32; 2],
        step: u32,
        heights: &mut [[i16; 2]],
    ) -> bool {
        let Some(level) = self.level(step) else {
            return false;
        };
        if !self.patch_may_have_wet(origin, step) {
            return false;
        }
        let patch = Patch { origin, step };
        let mut changed = false;
        for (&position, pair) in positions.iter().zip(heights) {
            let [at, alt] = samples(position);
            let [x0, z0] = world(patch, at);
            let h0 = if pair[0] > self.cap && level.near(step, x0, z0) {
                changed = true;
                self.cap
            } else {
                pair[0]
            };
            pair[0] = h0;
            if position[2] == 0 {
                pair[1] = h0;
            } else {
                let [x1, z1] = world(patch, alt);
                if pair[1] > self.cap && level.near(step, x1, z1) {
                    changed = true;
                    pair[1] = self.cap;
                }
            }
        }
        changed
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the block, where it stands, and the map it samples"
    )]
    pub(super) fn rim(
        &self,
        steps: &Steps,
        positions: &[[i16; 4]],
        bytes: &[u8],
        map: [u32; 2],
        patch: Patch,
        cells: [u32; 2],
        copy: i64,
        is_capped: bool,
    ) -> Option<Vec<[i16; 2]>> {
        if !is_capped && !self.patch_may_have_wet(patch.origin, patch.step) {
            let max_step = rim_vertices(cells)
                .filter_map(|at| steps.at_vertex(patch, cells, copy, at))
                .max()
                .unwrap_or(patch.step);
            if max_step <= patch.step || !self.patch_may_have_wet(patch.origin, max_step) {
                return None;
            }
        }
        let mut heights: Option<Vec<[i16; 2]>> = None;
        for at in rim_vertices(cells) {
            let index = (at[1] * (SIDE + 1) + at[0]) as usize;
            let position = positions[index];
            let sampled = vertex_heights(position, bytes, map, patch);
            let sample_pts = samples(position);
            let mut own = sampled;
            if is_capped {
                for (height, pt) in own.iter_mut().zip(sample_pts) {
                    let [x, z] = world(patch, pt);
                    *height = self.capped(*height, Some(patch.step), x, z);
                }
            }
            let mut pair = sampled;
            for (height, pt) in pair.iter_mut().zip(sample_pts) {
                let [x, z] = world(patch, pt);
                *height = self.capped(*height, steps.at_vertex(patch, cells, copy, pt), x, z);
            }
            if pair != own {
                let heights = heights.get_or_insert_with(|| {
                    let mut base = Vec::with_capacity(positions.len());
                    heights_into(positions, bytes, map, patch, &mut base);
                    if is_capped {
                        self.cap(positions, patch.origin, patch.step, &mut base);
                    }
                    base
                });
                heights[index] = pair;
            }
        }
        heights
    }
}

fn samples([x, z, edge, direction]: [i16; 4]) -> [[u32; 2]; 2] {
    let at = [x as u32, z as u32];
    let alternate = if edge == 0 {
        at
    } else {
        [
            at[0] + u32::from(direction == 0),
            at[1] + u32::from(direction == 1),
        ]
    };
    [at, alternate]
}

fn world(patch: Patch, [x, z]: [u32; 2]) -> [u32; 2] {
    [
        patch.origin[0] + x * patch.step,
        patch.origin[1] + z * patch.step,
    ]
}

fn on_rim(cells: [u32; 2], [x, z]: [u32; 2]) -> bool {
    x <= cells[0] && z <= cells[1] && (x == 0 || z == 0 || x == cells[0] || z == cells[1])
}

fn rim_vertices([wide, tall]: [u32; 2]) -> impl Iterator<Item = [u32; 2]> {
    (0..=tall).flat_map(move |z| {
        let whole = z == 0 || z == tall || wide == 0;
        let row = whole.then(|| (0..=wide).map(move |x| [x, z]));
        let ends = (!whole).then(|| [[0, z], [wide, z]]);
        row.into_iter().flatten().chain(ends.into_iter().flatten())
    })
}

pub(super) struct Steps {
    first: i64,
    columns: i64,
    map: [u32; 2],
    steps: Vec<u32>,
}

impl Steps {
    pub(super) fn new(blocks: &[(i64, u32, u32)], map: [u32; 2]) -> Self {
        let first = blocks.iter().map(|block| block.0).min().unwrap_or(0);
        let end = blocks
            .iter()
            .map(|block| block.0 + i64::from(block.2))
            .max()
            .unwrap_or(0);
        let columns = (end - first).max(0);
        let mut held = Self {
            first,
            columns,
            map,
            steps: vec![0; (columns * i64::from(map[1])) as usize],
        };
        for &(column, row, step) in blocks {
            let [wide, tall] = held.span(column, row, step).map(i64::from);
            for dz in 0..tall {
                for dx in 0..wide {
                    let at = (i64::from(row) + dz) * columns + column - first + dx;
                    held.steps[at as usize] = step;
                }
            }
        }
        held
    }

    fn span(&self, column: i64, row: u32, step: u32) -> [u32; 2] {
        let local = column.rem_euclid(i64::from(self.map[0])) as u32;
        [
            step.min(self.map[0].saturating_sub(local)),
            step.min(self.map[1].saturating_sub(row)),
        ]
    }

    fn at(&self, column: i64, row: i64) -> u32 {
        let x = column - self.first;
        if (0..self.columns).contains(&x) && (0..i64::from(self.map[1])).contains(&row) {
            self.steps[(row * self.columns + x) as usize]
        } else {
            0
        }
    }

    pub(super) fn alone(&self, column: i64, row: u32, step: u32) -> bool {
        let [wide, tall] = self.span(column, row, step).map(i64::from);
        let row = i64::from(row);
        let other = |column: i64, row: i64| ![0, step].contains(&self.at(column, row));
        !(column - 1..=column + wide).any(|x| other(x, row - 1) || other(x, row + tall))
            && !(row..row + tall).any(|z| other(column - 1, z) || other(column + wide, z))
    }

    pub(super) fn same_around(&self, other: &Self, column: i64, row: u32, step: u32) -> bool {
        let [wide, tall] = self.span(column, row, step).map(i64::from);
        let row = i64::from(row);
        let same = |column: i64, row: i64| self.at(column, row) == other.at(column, row);
        (column - 1..=column + wide).all(|x| same(x, row - 1) && same(x, row + tall))
            && (row..row + tall).all(|z| same(column - 1, z) && same(column + wide, z))
    }

    fn at_vertex(&self, patch: Patch, cells: [u32; 2], copy: i64, at: [u32; 2]) -> Option<u32> {
        if !on_rim(cells, at) {
            return Some(patch.step);
        }
        let [x, z] = world(patch, at);
        self.rule(
            copy * i64::from(self.map[0] * SIDE) + i64::from(x),
            i64::from(z),
        )
    }

    pub(super) fn rim(&self, patch: Patch, cells: [u32; 2], copy: i64, out: &mut Vec<u8>) -> bool {
        let code = |rule: Option<u32>| rule.map_or(0, |step| step.trailing_zeros() as u8);
        out.clear();
        out.extend(rim_vertices(cells).map(|at| code(self.at_vertex(patch, cells, copy, at))));
        out.iter().any(|&rule| rule != code(Some(patch.step)))
    }

    pub(super) fn rule(&self, x: i64, z: i64) -> Option<u32> {
        let side = i64::from(SIDE);
        if x.rem_euclid(i64::from(self.map[0]) * side) == 0 {
            return None;
        }
        let around = |at: i64| {
            let cell = at.div_euclid(side);
            if at.rem_euclid(side) == 0 {
                [cell - 1, cell]
            } else {
                [cell, cell]
            }
        };
        let mut coarsest = 0;
        for column in around(x) {
            for row in around(z) {
                match self.at(column, row) {
                    0 => {}
                    1 => return None,
                    step => coarsest = coarsest.max(step),
                }
            }
        }
        (coarsest >= 2).then_some(coarsest)
    }
}
