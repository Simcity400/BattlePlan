use std::{collections::HashMap, io, sync::{Arc, OnceLock}};

use content_reader_layers::content::{Bytes, Generation};
use content_reader_parser::fields::invalid;

use crate::{map::{DefinitionRow, definition_rows}, movement::bitmap::NativeBitmap};

#[derive(Debug)]
struct ColourRuns {
    width: usize,
    height: usize,
    colours: Vec<u32>,
    rows: Vec<u32>,
    starts: Vec<u32>,
    colour: Vec<u32>,
}

struct ColourIndex {
    slots: Vec<(u32, u32)>,
    shift: u32,
}

impl ColourIndex {
    const EMPTY: u32 = u32::MAX;

    fn new(bits: u32) -> Self {
        Self { slots: vec![(Self::EMPTY, 0); 1 << bits], shift: 32 - bits }
    }

    fn slot(&self, colour: u32) -> usize {
        let mut at = (colour.wrapping_mul(0x9e37_79b1) >> self.shift) as usize;
        while self.slots[at].0 != Self::EMPTY && self.slots[at].0 != colour {
            at = (at + 1) & (self.slots.len() - 1);
        }
        at
    }

    fn index(&mut self, colour: u32, colours: &mut Vec<u32>) -> u32 {
        let at = self.slot(colour);
        if self.slots[at].0 == colour {
            return self.slots[at].1;
        }
        let index = colours.len() as u32;
        colours.push(colour);
        self.slots[at] = (colour, index);
        if colours.len() * 2 > self.slots.len() {
            let mut grown = Self::new(33 - self.shift);
            for (index, &colour) in colours.iter().enumerate() {
                let at = grown.slot(colour);
                grown.slots[at] = (colour, index as u32);
            }
            *self = grown;
        }
        index
    }
}

fn colour_at(row: &[u8], at: usize) -> u32 {
    u32::from(row[at + 2]) << 16 | u32::from(row[at + 1]) << 8 | u32::from(row[at])
}

impl ColourRuns {
    fn read(bitmap: &NativeBitmap<'_>) -> io::Result<Self> {
        bitmap.require_rgb()?;
        let (width, height, step) = (bitmap.width, bitmap.height, bitmap.components);
        let mut runs = Self {
            width,
            height,
            colours: Vec::new(),
            rows: Vec::with_capacity(height + 1),
            starts: Vec::new(),
            colour: Vec::new(),
        };
        let mut index = ColourIndex::new(16);
        runs.rows.push(0);
        for y in 0..height {
            let row = bitmap.row(y);
            let mut x = 0;
            while x < width {
                let colour = colour_at(row, x * step);
                runs.starts.push(x as u32);
                runs.colour.push(index.index(colour, &mut runs.colours));
                x += 1;
                if step == 3 {
                    while x + 8 <= width && row[x * 3..x * 3 + 24] == row[x * 3 - 3..x * 3 + 21] {
                        x += 8;
                    }
                }
                while x < width && colour_at(row, x * step) == colour {
                    x += 1;
                }
            }
            runs.rows.push(u32::try_from(runs.starts.len()).map_err(|_| invalid("province bitmap has more runs than u32 indexes"))?);
        }
        Ok(runs)
    }

    fn shared(provinces: &Bytes, bitmap: &NativeBitmap<'_>) -> io::Result<Arc<Self>> {
        Generation::derive(provinces, "province colour runs", 1, &[], || Self::read(bitmap).map(Arc::new))
    }

    fn invented(&self, rows: &[DefinitionRow]) -> (ProvinceRuns, usize, Vec<(u32, [u8; 3])>) {
        let defined = defined_colours(rows);
        let mut ids: Vec<u32> = self.colours.iter().map(|colour| defined.get(colour).copied().unwrap_or(0)).collect();
        let (mut count, mut added) = (rows.len(), Vec::new());
        let mut runs = ProvinceRuns { width: self.width, height: self.height, rows: vec![0], starts: Vec::new(), ids: Vec::new() };
        for y in 0..self.height {
            let span = self.rows[y] as usize..self.rows[y + 1] as usize;
            for run in span.clone() {
                let end = if run + 1 < span.end { self.starts[run + 1] } else { self.width as u32 };
                let (mut at, colour) = (self.starts[run], self.colour[run] as usize);
                while at < end {
                    if ids[colour] == 0 {
                        ids[colour] = u32::from(count as u16);
                        added.push((ids[colour], rgb(self.colours[colour])));
                        count += 1;
                    }
                    runs.starts.push(at);
                    runs.ids.push(ids[colour]);
                    at = if ids[colour] == 0 { at + 1 } else { end };
                }
            }
            runs.rows.push(runs.starts.len() as u32);
        }
        (runs, count, added)
    }

    fn numbered(&self, ids: &[u32]) -> ProvinceRuns {
        ProvinceRuns {
            width: self.width,
            height: self.height,
            rows: self.rows.clone(),
            starts: self.starts.clone(),
            ids: self.colour.iter().map(|&colour| ids[colour as usize]).collect(),
        }
    }
}

pub(crate) fn shared_rows(definitions: &Bytes) -> io::Result<Arc<Vec<DefinitionRow>>> {
    Generation::derive(definitions, "province definition rows", 1, &[], || definition_rows(definitions).map(Arc::new))
}

pub(crate) struct ProvinceRaster {
    pub runs: ProvinceRuns,
    pub count: usize,
    pub added: Vec<(u32, [u8; 3])>,
    neighbours: OnceLock<Vec<Vec<u32>>>,
    anchors: OnceLock<Vec<[i32; 2]>>,
    crossings: OnceLock<Vec<((u32, u32), [i32; 2])>>,
}

impl ProvinceRaster {
    pub fn shared(definitions: &Bytes, provinces: &Bytes, bitmap: &NativeBitmap<'_>) -> io::Result<Arc<Self>> {
        let rows = shared_rows(definitions)?;
        let colours = ColourRuns::shared(provinces, bitmap)?;
        Generation::derive(provinces, "province raster", 1, &definitions.digest(), || {
            let Numbering { ids, count, added } = numbering(&colours.colours, &rows);
            Ok(Arc::new(Self::of(colours.numbered(&ids), count, added)))
        })
    }

    pub fn for_geometry(definitions: &Bytes, provinces: &Bytes, bitmap: &NativeBitmap<'_>) -> io::Result<Arc<Self>> {
        let rows = shared_rows(definitions)?;
        let raster = Self::shared(definitions, provinces, bitmap)?;
        if !rows.is_empty() && raster.count <= 1 << 16 {
            return Ok(raster);
        }
        let (runs, count, added) = ColourRuns::shared(provinces, bitmap)?.invented(&rows);
        Ok(Arc::new(Self::of(runs, count, added)))
    }

    fn of(runs: ProvinceRuns, count: usize, added: Vec<(u32, [u8; 3])>) -> Self {
        Self { runs, count, added, neighbours: OnceLock::new(), anchors: OnceLock::new(), crossings: OnceLock::new() }
    }

    pub fn neighbours(&self) -> &[Vec<u32>] {
        self.neighbours.get_or_init(|| self.runs.neighbours(self.count))
    }

    pub fn anchors(&self) -> &[[i32; 2]] {
        self.anchors.get_or_init(|| {
            self.runs
                .sums(self.count)
                .into_iter()
                .map(|(x, y, pixels)| match pixels {
                    0 => [0, 0],
                    pixels => [x.wrapping_div(pixels as i32), y.wrapping_div(pixels as i32)],
                })
                .collect()
        })
    }

    pub fn crossing(&self, source: u32, target: u32) -> Option<[i32; 2]> {
        let crossings = self.crossings.get_or_init(|| self.runs.crossings());
        crossings.binary_search_by_key(&(source, target), |(pair, _)| *pair).ok().map(|at| crossings[at].1)
    }
}

struct Numbering {
    ids: Vec<u32>,
    count: usize,
    added: Vec<(u32, [u8; 3])>,
}

fn defined_colours(rows: &[DefinitionRow]) -> HashMap<u32, u32> {
    rows.iter()
        .filter(|row| row.id != 0)
        .map(|row| (u32::from(row.rgb[0]) << 16 | u32::from(row.rgb[1]) << 8 | u32::from(row.rgb[2]), u32::from(row.id)))
        .collect()
}

fn rgb(colour: u32) -> [u8; 3] {
    [(colour >> 16) as u8, (colour >> 8) as u8, colour as u8]
}

fn numbering(colours: &[u32], rows: &[DefinitionRow]) -> Numbering {
    let defined = defined_colours(rows);
    let mut count = rows.len();
    let mut added = Vec::new();
    let ids = colours
        .iter()
        .map(|colour| {
            defined.get(colour).copied().unwrap_or_else(|| {
                let id = count as u32;
                count += 1;
                added.push((id, rgb(*colour)));
                id
            })
        })
        .collect();
    Numbering { ids, count, added }
}

#[derive(Clone, Debug)]
pub struct ProvinceRuns {
    pub width: usize,
    pub height: usize,
    rows: Vec<u32>,
    starts: Vec<u32>,
    ids: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub id: u32,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy)]
pub(crate) struct NativeRun {
    pub id: u32,
    pub start: i32,
    pub length: i32,
    pub y: i32,
}

struct Cursor<'a> {
    starts: &'a [u32],
    ids: &'a [u32],
    at: usize,
    width: usize,
}

impl Cursor<'_> {
    fn end(&self) -> usize {
        self.starts.get(self.at + 1).map_or(self.width, |&start| start as usize)
    }

    fn id(&self) -> u32 {
        self.ids[self.at]
    }

    fn pass(&mut self, x: usize) {
        while self.at + 1 < self.starts.len() && self.end() <= x {
            self.at += 1;
        }
    }
}

impl ProvinceRuns {
    pub fn of(width: usize, height: usize, top_down: &[u32]) -> io::Result<Self> {
        if width == 0 || height == 0 || width.checked_mul(height) != Some(top_down.len()) {
            return Err(invalid("the province raster does not match its dimensions"));
        }
        let mut runs = Self { width, height, rows: Vec::with_capacity(height + 1), starts: Vec::new(), ids: Vec::new() };
        runs.rows.push(0);
        for row in top_down.chunks_exact(width).rev() {
            let mut x = 0;
            while x < width {
                let id = row[x];
                runs.starts.push(x as u32);
                runs.ids.push(id);
                x += 1;
                while x + 8 <= width && row[x..x + 8] == [id; 8] {
                    x += 8;
                }
                while x < width && row[x] == id {
                    x += 1;
                }
            }
            runs.rows.push(u32::try_from(runs.starts.len()).map_err(|_| invalid("the province raster has more runs than u32 indexes"))?);
        }
        Ok(runs)
    }

    fn span(&self, y: usize) -> std::ops::Range<usize> {
        self.rows[y] as usize..self.rows[y + 1] as usize
    }

    fn cursor(&self, y: usize) -> Cursor<'_> {
        let span = self.span(y);
        Cursor { starts: &self.starts[span.clone()], ids: &self.ids[span], at: 0, width: self.width }
    }

    pub fn row(&self, y: usize) -> impl Iterator<Item = Run> + '_ {
        let span = self.span(y);
        let (starts, ids) = (&self.starts[span.clone()], &self.ids[span]);
        ids.iter().enumerate().map(move |(at, &id)| Run {
            id,
            start: starts[at] as usize,
            end: starts.get(at + 1).map_or(self.width, |&start| start as usize),
        })
    }

    pub(crate) fn native_row(&self, y: usize) -> impl Iterator<Item = NativeRun> + '_ {
        let mut runs = self.row(y).peekable();
        std::iter::from_fn(move || {
            let Run { id, start, mut end } = runs.next()?;
            while let Some(next) = runs.next_if(|next| next.id == id) {
                end = next.end;
            }
            Some(NativeRun { id, start: i32::from(start as u16), length: i32::from((end - start) as u16), y: i32::from(y as u16) })
        })
    }

    pub fn largest(&self) -> u32 {
        self.ids.iter().copied().max().unwrap_or(0)
    }

    pub(crate) fn top_down(&self) -> io::Result<Vec<u32>> {
        let count = self.width.checked_mul(self.height).ok_or_else(|| invalid("BMP pixel count overflows"))?;
        let mut out = Vec::new();
        out.try_reserve_exact(count).map_err(|_| invalid("province image exceeds available memory"))?;
        for y in (0..self.height).rev() {
            for run in self.row(y) {
                out.resize(out.len() + run.end - run.start, run.id);
            }
        }
        Ok(out)
    }

    pub(crate) fn pixels(&self) -> Vec<u16> {
        let mut out = Vec::with_capacity(self.width * self.height);
        for y in 0..self.height {
            for run in self.row(y) {
                out.resize(out.len() + run.end - run.start, run.id as u16);
            }
        }
        out
    }

    pub(crate) fn sums(&self, count: usize) -> Vec<(i32, i32, u32)> {
        let mut sums = vec![(0_i32, 0_i32, 0_u32); count];
        for y in 0..self.height {
            for run in self.native_row(y) {
                let length = i64::from(run.length);
                let entry = &mut sums[run.id as usize];
                entry.0 = entry.0.wrapping_add((length * (2 * i64::from(run.start) + length - 1) / 2) as i32);
                entry.1 = entry.1.wrapping_add(run.y.wrapping_mul(run.length));
                entry.2 = entry.2.wrapping_add(run.length as u32);
            }
        }
        sums
    }

    fn stretches(&self, y: usize, mut visit: impl FnMut(Stretch)) {
        let mut here = self.cursor(y);
        let mut south = (y > 0).then(|| self.cursor(y - 1));
        let mut north = (y + 1 < self.height).then(|| self.cursor(y + 1));
        let (first, last) = (here.ids[0], here.ids[here.ids.len() - 1]);
        let north_first = north.as_ref().map_or(0, |north| north.ids[0]);
        let mut held: Option<Stretch> = None;
        let mut x = 0;
        while x < self.width {
            here.pass(x);
            let mut end = here.end();
            let mut beside = |row: &mut Option<Cursor<'_>>| {
                row.as_mut().map_or(0, |row| {
                    row.pass(x);
                    end = end.min(row.end());
                    row.id()
                })
            };
            let (south, north) = (beside(&mut south), beside(&mut north));
            let mut next = Stretch { id: here.id(), south, north, west: last, east: 0, north_east: 0, start: x, end };
            if let Some(mut before) = held.take() {
                next.west = before.id;
                (before.east, before.north_east) = (next.id, north);
                visit(before);
            }
            held = Some(next);
            x = end;
        }
        if let Some(mut before) = held {
            (before.east, before.north_east) = (first, north_first);
            visit(before);
        }
    }

    pub fn neighbours(&self, count: usize) -> Vec<Vec<u32>> {
        let mut met = Neighbours { lists: vec![Vec::new(); count], recent: vec![(0, 0); 1 << 14] };
        for y in 0..self.height {
            self.stretches(y, |at| {
                if at.id == 0 {
                    return;
                }
                if at.end - at.start == 1 {
                    met.meet(at.id, at.east);
                }
                for beside in [at.north, at.west, at.south, at.east] {
                    met.meet(at.id, beside);
                }
                let four = [at.id, at.east, at.north, at.north_east];
                if !four.contains(&0) && (0..4).all(|a| !four[a + 1..].contains(&four[a])) {
                    met.meet(at.id, at.north_east);
                }
            });
        }
        met.lists
    }

    fn crossings(&self) -> Vec<((u32, u32), [i32; 2])> {
        if native_side(self.width, self.height) {
            let mut stretches = Stretches::default();
            return self.borders().crossings(|border| stretches.middle(border));
        }
        self.narrowed_borders().crossings(narrowed_middle)
    }

    fn at(&self, x: i32, y: i32) -> u32 {
        if y < 0 || y as usize >= self.height {
            return 0;
        }
        let span = self.span(y as usize);
        self.ids[span.start + self.starts[span].partition_point(|&start| start <= x as u32) - 1]
    }

    fn narrowed_borders(&self) -> Borders {
        let width = self.width as i32;
        let mut touches = Touches::new();
        for y in 0..self.height {
            for NativeRun { id, start, length, y } in self.native_row(y) {
                for x in start..start + length {
                    let beside = |x: i32| self.at(x.rem_euclid(width), y);
                    touches.touch(id, [self.at(x.rem_euclid(width), y - 1), beside(x - 1), beside(x + 1), self.at(x.rem_euclid(width), y + 1)], x as usize, y as usize);
                }
            }
        }
        touches.sorted()
    }

    fn borders(&self) -> Borders {
        let mut touches = Touches::new();
        let mut touch = |id, around, x, y| touches.touch(id, around, x, y);
        for y in 0..self.height {
            self.stretches(y, |at| {
                let last = at.end - 1;
                if at.start == last {
                    touch(at.id, [at.south, at.west, at.east, at.north], last, y);
                    return;
                }
                touch(at.id, [at.south, at.west, at.id, at.north], at.start, y);
                if at.south > at.id || at.north > at.id {
                    for x in at.start + 1..last {
                        touch(at.id, [at.south, at.id, at.id, at.north], x, y);
                    }
                }
                touch(at.id, [at.south, at.id, at.east, at.north], last, y);
            });
        }
        touches.sorted()
    }
}

struct Touches {
    pairs: HashMap<u64, u32>,
    keys: Vec<(u32, u32)>,
    recent: Vec<(u64, u32)>,
    pixels: Vec<(u32, u32, u32)>,
}

impl Touches {
    fn new() -> Self {
        Self { pairs: HashMap::new(), keys: Vec::new(), recent: vec![(u64::MAX, 0); 1 << 12], pixels: Vec::new() }
    }

    fn touch(&mut self, id: u32, around: [u32; 4], x: usize, y: usize) {
        for (slot, &target) in around.iter().enumerate() {
            if target <= id || around[..slot].contains(&target) {
                continue;
            }
            let key = u64::from(id) << 32 | u64::from(target);
            let recent = &mut self.recent[(key.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 52) as usize];
            if recent.0 != key {
                let pair = *self.pairs.entry(key).or_insert_with(|| {
                    self.keys.push((id, target));
                    self.keys.len() as u32 - 1
                });
                *recent = (key, pair);
            }
            self.pixels.push((recent.1, x as u32, y as u32));
        }
    }

    fn sorted(&self) -> Borders {
        Borders::sorted(&self.keys, &self.pixels)
    }
}

struct Stretch {
    id: u32,
    south: u32,
    north: u32,
    west: u32,
    east: u32,
    north_east: u32,
    start: usize,
    end: usize,
}

struct Neighbours {
    lists: Vec<Vec<u32>>,
    recent: Vec<(u32, u32)>,
}

impl Neighbours {
    fn meet(&mut self, source: u32, target: u32) {
        if target == 0 || source == target {
            return;
        }
        let slot = (source.wrapping_mul(0x9e37_79b1) ^ target.wrapping_mul(0x85eb_ca77)) >> 18;
        if self.recent[slot as usize] == (source, target) {
            return;
        }
        self.recent[slot as usize] = (source, target);
        if !self.lists[source as usize].contains(&target) {
            for (from, to) in [(target, source), (source, target)] {
                let list = &mut self.lists[from as usize];
                if !list.contains(&to) {
                    list.push(to);
                }
            }
        }
    }
}

struct Borders {
    pairs: Vec<(u32, u32)>,
    ends: Vec<u32>,
    pixels: Vec<[i32; 2]>,
}

impl Borders {
    fn sorted(keys: &[(u32, u32)], pixels: &[(u32, u32, u32)]) -> Self {
        let mut order: Vec<u32> = (0..keys.len() as u32).collect();
        order.sort_unstable_by_key(|&pair| keys[pair as usize]);
        let mut held = vec![0_u32; keys.len()];
        for &(pair, _, _) in pixels {
            held[pair as usize] += 1;
        }
        let mut at = vec![0_u32; keys.len()];
        let mut ends = Vec::with_capacity(keys.len());
        let mut end = 0;
        for &pair in &order {
            at[pair as usize] = end;
            end += held[pair as usize];
            ends.push(end);
        }
        let mut sorted = vec![[0_i32; 2]; pixels.len()];
        for &(pair, x, y) in pixels {
            let slot = &mut at[pair as usize];
            sorted[*slot as usize] = [x as i32, y as i32];
            *slot += 1;
        }
        Self { pairs: order.iter().map(|&pair| keys[pair as usize]).collect(), ends, pixels: sorted }
    }

    fn crossings(&self, mut middle: impl FnMut(&[[i32; 2]]) -> [i32; 2]) -> Vec<((u32, u32), [i32; 2])> {
        let mut start = 0;
        self.pairs
            .iter()
            .zip(&self.ends)
            .map(|(&pair, &end)| {
                let border = &self.pixels[start..end as usize];
                start = end as usize;
                (pair, middle(border))
            })
            .collect()
    }
}

#[derive(Default)]
pub(crate) struct Stretches {
    parents: Vec<u32>,
    sizes: Vec<u32>,
}

impl Stretches {
    fn root(&mut self, mut at: u32) -> u32 {
        while self.parents[at as usize] != at {
            let above = self.parents[self.parents[at as usize] as usize];
            self.parents[at as usize] = above;
            at = above;
        }
        at
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a as u32), self.root(b as u32));
        self.parents[a.max(b) as usize] = a.min(b);
    }

    pub fn middle(&mut self, border: &[[i32; 2]]) -> [i32; 2] {
        self.first_largest(border, 0..border.len() as u32)
    }

    fn first_largest(&mut self, border: &[[i32; 2]], met: impl Iterator<Item = u32>) -> [i32; 2] {
        self.parents.clear();
        self.parents.extend(0..border.len() as u32);
        let mut below = 0;
        for at in 0..border.len() {
            let [x, y] = border[at];
            if at > 0 && border[at - 1][1] == y && border[at - 1][0] >= x - 1 {
                self.join(at - 1, at);
            }
            while border[below][1] < y - 1 || border[below][1] == y - 1 && border[below][0] < x - 1 {
                below += 1;
            }
            let mut near = below;
            while border[near][1] == y - 1 && border[near][0] <= x + 1 {
                self.join(near, at);
                near += 1;
            }
        }
        self.sizes.clear();
        self.sizes.resize(border.len(), 0);
        for at in 0..border.len() as u32 {
            let root = self.root(at);
            self.sizes[root as usize] += 1;
        }
        let (mut best, mut largest) = (0, 0);
        for at in met {
            let root = self.root(at);
            if self.sizes[root as usize] > largest {
                (best, largest) = (root, self.sizes[root as usize]);
            }
        }
        let divisor = i64::from(largest) * 100_000;
        let mut sums = [0_i64; 2];
        for (at, point) in border.iter().enumerate() {
            if self.root(at as u32) == best {
                for axis in 0..2 {
                    sums[axis] += i64::from(point[axis]) * 10_000_000_000 / divisor;
                }
            }
        }
        sums.map(|value| ((value + if value < 0 { -50_000 } else { 50_000 }) / 100_000) as i32)
    }
}

fn narrowed_middle(border: &[[i32; 2]]) -> [i32; 2] {
    let mut order: Vec<u32> = (0..border.len() as u32).collect();
    order.sort_by_key(|&met| (border[met as usize][1], border[met as usize][0]));
    let sorted: Vec<[i32; 2]> = order.iter().map(|&met| border[met as usize]).collect();
    let mut places = vec![0; border.len()];
    for (place, &met) in (0..).zip(&order) {
        places[met as usize] = place;
    }
    Stretches::default().first_largest(&sorted, places.into_iter())
}

fn native_side(width: usize, height: usize) -> bool {
    width <= usize::from(u16::MAX) && height <= usize::from(u16::MAX)
}

pub(crate) fn require_native_side(width: usize, height: usize) -> io::Result<()> {
    if !native_side(width, height) {
        return Err(invalid(format!("a {width}x{height} province bitmap exceeds the native u16 run fields")));
    }
    Ok(())
}

