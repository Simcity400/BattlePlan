
use std::collections::BTreeMap;

use content_reader_map::map::MapData;
use replay_data::rows::ProvinceRow;

use super::fixed::{self, Point, SCALE, Smoothing};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    pub source: u32,
    pub target: u32,
    pub units: u8,
}

pub struct ChainWorld<'a> {
    pub borders: &'a viewer_gpu::province_geometry::BorderPixels,
    pub border_target: &'a dyn Fn(u32, u32) -> Option<u32>,
    pub raster: Option<&'a Raster<'a>>,
}

pub struct Raster<'a> {
    pub map: &'a MapData,
    pub controllers: Controllers<'a>,
    pub links: &'a BTreeMap<u32, u32>,
}

#[derive(Clone, Copy)]
pub struct Controllers<'a>(&'a [ProvinceRow]);

impl<'a> Controllers<'a> {
    pub fn of(rows: &'a [ProvinceRow]) -> Self {
        Self(rows)
    }

    fn get(self, province: u32) -> Option<u32> {
        let at = self.0.binary_search_by_key(&province, |row| row.id).ok()?;
        Some(self.0[at].controller)
    }
}

impl Raster<'_> {
    pub fn at(&self, x: i64, z: i64) -> u32 {
        if x < 0 || z < 0 || x >= i64::from(self.map.width) || z >= i64::from(self.map.height) {
            return 0;
        }
        let row = self.map.height as usize - 1 - z as usize;
        self.map.province_ids[row * self.map.width as usize + x as usize]
    }

    fn same_controller(&self, source: u32, point: Point) -> bool {
        let [x, z] = point.map(|value| value / SCALE);
        let target = self.at(x, z);
        if target == 0 {
            return false;
        }
        let (Some(a), Some(b)) = (self.controllers.get(source), self.controllers.get(target))
        else {
            return false;
        };
        (a as i32) > 0
            && (b as i32) > 0
            && (a == b
                || self.links.get(&a).copied().unwrap_or(a)
                    == self.links.get(&b).copied().unwrap_or(b))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ChainParams {
    pub subdivided: bool,
    pub smoothing: Smoothing,
    pub extra_units: u8,
    pub offset: i64,
    pub max_intersection_tests: i32,
    pub probe_teeth: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chain {
    pub points: Vec<Point>,
    pub side: Option<i32>,
    pub offset: bool,
}

fn manhattan(a: [i32; 2], b: [i32; 2]) -> i32 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).abs()
}

pub fn build(pairs: &[Pair], world: &ChainWorld<'_>, params: ChainParams) -> Option<Chain> {
    let mut chain = Chain::default();
    let mut out: Vec<Point> = Vec::new();
    let mut previous_ends: Option<([i32; 2], [i32; 2])> = None;
    let mut oriented = false;
    for pair in pairs {
        let Some(border_target) = (world.border_target)(pair.source, pair.target) else {
            continue;
        };
        let Some(raw) = world.borders.get(&(pair.source, border_target)) else {
            continue;
        };
        if raw.is_empty() {
            continue;
        }
        let first = [i32::from(raw[0][0]), i32::from(raw[0][1])];
        let last = [
            i32::from(raw[raw.len() - 1][0]),
            i32::from(raw[raw.len() - 1][1]),
        ];
        let mut reverse = false;
        if !out.is_empty()
            && let Some((start, end)) = previous_ends
        {
            let ds = manhattan(start, first).min(manhattan(start, last));
            let de = manhattan(end, first).min(manhattan(end, last));
            reverse = if ds < de {
                ds == manhattan(start, last)
            } else {
                de == manhattan(end, last)
            };
            if !oriented {
                oriented = true;
                if ds < de {
                    out.reverse();
                }
            }
        }
        let ordered: Vec<[i32; 2]> = if reverse {
            raw.iter().rev().map(|&[x, z]| [i32::from(x), i32::from(z)]).collect()
        } else {
            raw.iter().map(|&[x, z]| [i32::from(x), i32::from(z)]).collect()
        };
        previous_ends = Some((ordered[0], ordered[ordered.len() - 1]));
        let mut kept = Vec::with_capacity(ordered.len());
        let mut previous = ordered[0];
        kept.push(previous);
        for &p in &ordered[1..] {
            if (p[0] - previous[0]).abs() < 4 && (p[1] - previous[1]).abs() < 4 {
                kept.push(p);
                previous = p;
            }
        }
        if params.probe_teeth
            && chain.side.is_none()
            && kept.len() > 1
            && (pairs.len() == 1 || oriented)
            && let Some(raster) = world.raster
        {
            chain.side = teeth_side(raster, &kept, pair.source, pair.target);
        }
        let units = i32::from(pair.units) + i32::from(params.extra_units);
        if units == 0 || kept.len() < 2 {
            out.extend(kept.iter().map(|&p| fixed::from_pixel(p)));
        } else {
            chain.offset = true;
            let raster = world.raster?;
            out.extend(offset_points(
                &kept,
                pair.source,
                units,
                params.offset,
                raster,
            ));
        }
    }
    if !out.is_empty() {
        fixed::curve(&mut out, params.smoothing, params.subdivided);
        if chain.offset {
            out = super::submit::controls(&out, Some(params.max_intersection_tests));
        }
    }
    chain.points = out;
    Some(chain)
}

fn rotate_back(x: f32, z: f32) -> (f32, f32) {
    let angle = f32::from_bits(0xbfc9_0fdb);
    let (sine, cosine) = (angle.sin(), angle.cos());
    (x * cosine - sine * z, x * sine + cosine * z)
}

fn teeth_side(raster: &Raster<'_>, kept: &[[i32; 2]], source: u32, target: u32) -> Option<i32> {
    for window in kept.windows(2) {
        let [x, z] = window[0];
        if raster.at(i64::from(x), i64::from(z)) != source {
            continue;
        }
        let (dx, dz) = rotate_back((window[1][0] - x) as f32, (window[1][1] - z) as f32);
        let (dx, dz) = (dx as i64, dz as i64);
        let plus = raster.at(i64::from(x) + dx, i64::from(z) + dz);
        let minus = raster.at(i64::from(x) - dx, i64::from(z) - dz);
        if plus == source && minus == target {
            return Some(-1);
        }
        if minus == source && plus == target {
            return Some(1);
        }
    }
    None
}

fn offset_points(
    kept: &[[i32; 2]],
    source: u32,
    units: i32,
    offset: i64,
    raster: &Raster<'_>,
) -> Vec<Point> {
    let points: Vec<Point> = kept.iter().map(|&p| fixed::from_pixel(p)).collect();
    let probe = offset * 150_000 / SCALE;
    let distance = i64::from(units) * SCALE * offset / SCALE;
    let mut hits = 0;
    let mut normals = Vec::with_capacity(points.len());
    for (index, &point) in points.iter().enumerate() {
        let incoming = index.checked_sub(1).map(|previous| {
            [
                point[0] - points[previous][0],
                point[1] - points[previous][1],
            ]
        });
        let outgoing = points
            .get(index + 1)
            .map(|next| [next[0] - point[0], next[1] - point[1]]);
        let tangent = match (incoming, outgoing) {
            (Some(a), Some(b)) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2],
            (Some(value), None) | (None, Some(value)) => value,
            (None, None) => [0, 0],
        };
        let [dx, dz] = fixed::normalize(tangent);
        let normal = [-dz, dx];
        if raster.same_controller(
            source,
            [
                point[0] + normal[0] * probe / SCALE,
                point[1] + normal[1] * probe / SCALE,
            ],
        ) {
            hits += 1;
        }
        normals.push(normal);
    }
    let signed = if hits > points.len() / 2 {
        distance
    } else {
        -distance
    };
    points
        .into_iter()
        .zip(normals)
        .map(|(point, normal)| {
            [
                point[0] + normal[0] * signed / SCALE,
                point[1] + normal[1] * signed / SCALE,
            ]
        })
        .collect()
}
