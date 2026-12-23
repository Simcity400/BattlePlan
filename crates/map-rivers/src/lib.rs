use map_display_data::landscape::world_from_pixel;
use std::io;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub(crate) const SOURCE_INDEX: u8 = 0;
pub(crate) const JUNCTION_MAX_INDEX: u8 = 2;
pub(crate) const BODY_MIN_INDEX: u8 = 3;
pub(crate) const BODY_MAX_INDEX: u8 = 99;
pub const MIN_RIVER_POINTS: usize = 3;

pub(crate) const WIDTH_BASE: f32 = 0.60;
pub(crate) const WIDTH_PER_INDEX: f64 = 0.17;

pub fn width_for_index(index: u8) -> f32 {
    (f64::from(index) * (WIDTH_PER_INDEX / 2.0) + f64::from(WIDTH_BASE / 2.0)) as f32 * 2.0
}

pub(crate) fn is_body(index: u8) -> bool {
    (BODY_MIN_INDEX..=BODY_MAX_INDEX).contains(&index)
}

#[derive(Clone, Copy, Debug)]
pub struct RiverImage<'a> {
    pub width: u32,
    pub height: u32,
    pub indices: &'a [u8],
}

impl RiverImage<'_> {
    pub fn validate(&self) -> io::Result<()> {
        if self.width == 0 || self.height == 0 {
            return Err(invalid("the river bitmap needs a nonzero width and height"));
        }
        let count = (self.width as usize)
            .checked_mul(self.height as usize)
            .ok_or_else(|| invalid("the river bitmap's pixel count overflows"))?;
        if self.indices.len() != count {
            return Err(invalid(format!(
                "the river bitmap holds {} indices for {} x {} pixels",
                self.indices.len(),
                self.width,
                self.height
            )));
        }
        Ok(())
    }

    fn at(&self, x: u32, y: u32) -> u8 {
        self.indices
            .get(y as usize * self.width as usize + x as usize)
            .copied()
            .unwrap_or(u8::MAX)
    }

    fn offset(&self, x: u32, y: u32) -> usize {
        y as usize * self.width as usize + x as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    Source,
    Junction(u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct River {
    pub points: Vec<[f32; 2]>,
    pub widths: Vec<u8>,
    pub seed: Seed,
    pub seed_pixel: [u32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reported {
    pub x: u32,
    pub y: u32,
    pub points: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trace {
    pub rivers: Vec<River>,
    pub too_small: Vec<Reported>,
    pub circular: Vec<Reported>,
    pub junctions: u32,
    pub junctions_used: u32,
    pub sources: u32,
    pub unreachable: u32,
}

fn neighbours(x: u32, y: u32, width: u32, height: u32) -> [(u32, u32); 4] {
    let clamp = |value: i64, limit: u32| value.clamp(0, i64::from(limit) - 1) as u32;
    let (ix, iy) = (i64::from(x), i64::from(y));
    [
        (clamp(ix - 1, width), clamp(iy, height)),
        (clamp(ix + 1, width), clamp(iy, height)),
        (clamp(ix, width), clamp(iy + 1, height)),
        (clamp(ix, width), clamp(iy - 1, height)),
    ]
}

fn walk(
    image: &RiverImage<'_>,
    visited: &mut [bool],
    seed_pixel: (u32, u32),
    seed_index: u8,
    river: &mut River,
) -> Option<(u32, u32)> {
    let (x, y) = seed_pixel;
    let mut carried = seed_index;
    if seed_index != SOURCE_INDEX {
        for (nx, ny) in neighbours(x, y, image.width, image.height) {
            if (nx, ny) == (x, y) {
                continue;
            }
            let index = image.at(nx, ny);
            if !is_body(index) || !visited[image.offset(nx, ny)] {
                continue;
            }
            carried = index;
            river.points.push(point(image, nx, ny));
            river.widths.push(index);
            break;
        }
    }
    river.points.push(point(image, x, y));
    river.widths.push(carried);
    let mut guard = seed_index;
    let (mut previous, mut current) = ((x, y), (x, y));
    loop {
        let mut advanced = false;
        let mut remembered = current;
        for (nx, ny) in neighbours(current.0, current.1, image.width, image.height) {
            if (nx, ny) == previous {
                continue;
            }
            let index = image.at(nx, ny);
            if !is_body(index) {
                continue;
            }
            let offset = image.offset(nx, ny);
            previous = remembered;
            if !visited[offset] {
                visited[offset] = true;
                river.points.push(point(image, nx, ny));
                river.widths.push(index);
                current = (nx, ny);
                guard = index;
                advanced = true;
                break;
            }
            remembered = (nx, ny);
            if guard > JUNCTION_MAX_INDEX {
                return Some(current);
            }
        }
        if !advanced {
            return None;
        }
    }
}

fn point(image: &RiverImage<'_>, x: u32, y: u32) -> [f32; 2] {
    let (wx, wz) = world_from_pixel(image.height, x as f32, y as f32);
    [wx, wz]
}

pub fn trace(image: &RiverImage<'_>) -> io::Result<Trace> {
    image.validate()?;
    let mut visited = vec![false; image.indices.len()];
    let mut trace = Trace::default();
    let mut junctions: Vec<(u32, u32, u8)> = Vec::new();
    for y in (0..image.height).rev() {
        for x in 0..image.width {
            let index = image.at(x, y);
            if index == SOURCE_INDEX {
                trace.sources += 1;
                keep(
                    &mut trace,
                    walk_one(image, &mut visited, (x, y), SOURCE_INDEX, Seed::Source),
                );
            } else if index <= JUNCTION_MAX_INDEX {
                trace.junctions += 1;
                junctions.push((x, y, index));
            }
        }
    }
    sort_junctions(&mut junctions);
    let mut done = vec![false; junctions.len()];
    loop {
        let mut ready = Vec::new();
        for (slot, &(x, y, _)) in junctions.iter().enumerate() {
            if done[slot] {
                continue;
            }
            if neighbours(x, y, image.width, image.height)
                .into_iter()
                .any(|(nx, ny)| is_body(image.at(nx, ny)) && visited[image.offset(nx, ny)])
            {
                ready.push(slot);
            }
        }
        if ready.is_empty() {
            break;
        }
        for slot in ready {
            done[slot] = true;
            let (x, y, index) = junctions[slot];
            trace.junctions_used += 1;
            keep(
                &mut trace,
                walk_one(image, &mut visited, (x, y), index, Seed::Junction(index)),
            );
        }
    }
    trace.unreachable = image
        .indices
        .iter()
        .zip(&visited)
        .filter(|&(&index, &seen)| is_body(index) && !seen)
        .count() as u32;
    Ok(trace)
}

fn sort_junctions(items: &mut [(u32, u32, u8)]) {
    let count = items.len();
    if count <= 32 {
        for i in 1..count {
            let mut j = i;
            while j > 0 && items[j].2 < items[j - 1].2 {
                items.swap(j, j - 1);
                j -= 1;
            }
        }
        return;
    }
    let mid = count / 2;
    let last = count - 1;
    if last > 40 {
        let step = count / 8;
        median_junction(items, 0, step, step * 2);
        median_junction(items, mid - step, mid, mid + step);
        median_junction(items, last - step * 2, last - step, last);
        median_junction(items, step, mid, last - step);
    } else {
        median_junction(items, 0, mid, last);
    }
    let mut first_equal = mid;
    let mut after_equal = mid + 1;
    while first_equal > 0 && items[first_equal - 1].2 == items[first_equal].2 {
        first_equal -= 1;
    }
    while after_equal < count && items[after_equal].2 == items[first_equal].2 {
        after_equal += 1;
    }
    let mut right = after_equal;
    let mut left = first_equal;
    loop {
        while right < count {
            match items[right].2.cmp(&items[first_equal].2) {
                std::cmp::Ordering::Less => break,
                std::cmp::Ordering::Equal => {
                    items.swap(after_equal, right);
                    after_equal += 1;
                }
                std::cmp::Ordering::Greater => {}
            }
            right += 1;
        }
        while left > 0 {
            match items[left - 1].2.cmp(&items[first_equal].2) {
                std::cmp::Ordering::Greater => break,
                std::cmp::Ordering::Equal => {
                    first_equal -= 1;
                    items.swap(first_equal, left - 1);
                }
                std::cmp::Ordering::Less => {}
            }
            left -= 1;
        }
        if left == 0 && right == count {
            break;
        }
        if left == 0 {
            if after_equal != right {
                items.swap(first_equal, after_equal);
            }
            after_equal += 1;
            items.swap(first_equal, right);
            first_equal += 1;
            right += 1;
        } else if right == count {
            left -= 1;
            first_equal -= 1;
            items.swap(left, first_equal);
            after_equal -= 1;
            items.swap(first_equal, after_equal);
        } else {
            left -= 1;
            items.swap(right, left);
            right += 1;
        }
    }
    sort_junctions(&mut items[..first_equal]);
    sort_junctions(&mut items[after_equal..]);
}

fn median_junction(items: &mut [(u32, u32, u8)], first: usize, mid: usize, last: usize) {
    if items[mid].2 < items[first].2 {
        items.swap(first, mid);
    }
    if items[last].2 < items[mid].2 {
        items.swap(mid, last);
        if items[mid].2 < items[first].2 {
            items.swap(first, mid);
        }
    }
}

struct Walked {
    river: River,
    circular: Option<(u32, u32)>,
}

fn walk_one(
    image: &RiverImage<'_>,
    visited: &mut [bool],
    seed_pixel: (u32, u32),
    seed_index: u8,
    seed: Seed,
) -> Walked {
    let mut river = River {
        points: Vec::new(),
        widths: Vec::new(),
        seed,
        seed_pixel: [seed_pixel.0, seed_pixel.1],
    };
    let circular = walk(image, visited, seed_pixel, seed_index, &mut river);
    Walked { river, circular }
}

fn keep(trace: &mut Trace, walked: Walked) {
    let Walked { river, circular } = walked;
    let points = river.points.len() as u32;
    if let Some((x, y)) = circular {
        trace.circular.push(Reported { x, y, points });
    }
    if river.points.len() < MIN_RIVER_POINTS {
        trace.too_small.push(Reported {
            x: river.seed_pixel[0],
            y: river.seed_pixel[1],
            points,
        });
        return;
    }
    trace.rivers.push(river);
}
