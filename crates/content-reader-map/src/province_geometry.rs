
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

use content_reader_layers::{ResolvedLayers, content::Bytes};
use content_reader_parser::fields::invalid;
use crate::{map::ProvinceKind, movement::bitmap::NativeBitmap, raster::{self, ProvinceRaster}};

pub mod land_areas;

pub type Bounds = [i32; 4];

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProvinceGeometry {
    pub width: i32,
    pub height: i32,
    pub centroids: BTreeMap<u32, [i32; 2]>,
    pub bounds: BTreeMap<u32, Bounds>,
    pub land: BTreeSet<u32>,
    pub lake: BTreeSet<u32>,
    pub nonsea_indices: BTreeMap<u32, i32>,
}

impl ProvinceGeometry {
    pub fn kind_flags(&self, id: u32) -> Option<u8> {
        self.centroids
            .contains_key(&id)
            .then(|| u8::from(self.land.contains(&id)) | (u8::from(self.lake.contains(&id)) << 1))
    }

    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        let files = crate::terrain::read_default_map(layers)?;
        let map = engine_map(
            &layers.read(&files.file("definitions")?)?,
            &layers.read(&files.file("provinces")?)?,
        )?;
        Ok(Self::from_map(&map))
    }

    pub fn shared(layers: &ResolvedLayers) -> io::Result<Arc<Self>> {
        Self::keep(layers, || Self::read(layers))
    }

    pub(crate) fn keep(layers: &ResolvedLayers, load: impl FnOnce() -> io::Result<Self>) -> io::Result<Arc<Self>> {
        layers.product("province geometry", 1, &[], |_| load())
    }

    pub(crate) fn from_map(map: &EngineMap) -> Self {
        let mut boxes: Vec<Option<Bounds>> = vec![None; map.raster.count];
        for y in 0..map.raster.runs.height {
            for run in map.raster.runs.native_row(y) {
                let (start, end, y) = (run.start, run.start + run.length, run.y);
                let held = boxes[run.id as usize].get_or_insert([start, y, end, y]);
                *held = [held[0].min(start), held[1].min(y), held[2].max(end), held[3].max(y)];
            }
        }
        Self {
            width: map.raster.runs.width as i32,
            height: map.raster.runs.height as i32,
            centroids: map.raster.anchors().iter().enumerate().skip(1).map(|(id, &point)| (id as u32, point)).collect(),
            bounds: boxes
                .into_iter()
                .enumerate()
                .filter_map(|(id, held)| held.map(|[west, south, east, north]| (id as u32, [west, south, east - west, north + 1 - south])))
                .collect(),
            land: map.land.clone(),
            lake: map.lake.clone(),
            nonsea_indices: map.nonsea_indices.clone(),
        }
    }

    pub fn state_centre(&self, provinces: &[u32]) -> Option<[i32; 2]> {
        let half = self.width / 2;
        let mut plain: Option<Bounds> = None;
        let mut wrapped: Option<Bounds> = None;
        let grow = |slot: &mut Option<Bounds>, [x, y, w, h]: Bounds| match slot {
            None => *slot = Some([x, y, w, h]),
            Some([sx, sy, sw, sh]) => {
                if x < *sx {
                    *sw += *sx - x;
                    *sx = x;
                }
                if *sx + *sw < w + x {
                    *sw = w - *sx + x;
                }
                if y < *sy {
                    *sh += *sy - y;
                    *sy = y;
                }
                if *sh + *sy < h + y {
                    *sh = h - *sy + y;
                }
            }
        };
        for province in provinces {
            let [x, y, w, h] = self.bounds.get(province).copied().unwrap_or_default();
            grow(&mut plain, [x, y, w, h]);
            grow(
                &mut wrapped,
                [if x < half { self.width + x } else { x }, y, w, h],
            );
        }
        let (plain, wrapped) = (plain?, wrapped?);
        let [x, y, w, h] = if wrapped[2] < plain[2] {
            wrapped
        } else {
            plain
        };
        let mut centre_x = w / 2 + x;
        if centre_x < 0 {
            centre_x += self.width;
        } else if centre_x >= self.width {
            centre_x -= self.width;
        }
        Some([centre_x, h / 2 + y])
    }

    pub fn nearest_to_centre(&self, provinces: &[u32]) -> Option<u32> {
        let centre = self.state_centre(provinces)?;
        let distance = |province: &u32| {
            let [x, y] = self.centroids.get(province).copied().unwrap_or_default();
            let (dx, dy) = (x.wrapping_sub(centre[0]), y.wrapping_sub(centre[1]));
            dy.wrapping_mul(dy).wrapping_add(dx.wrapping_mul(dx))
        };
        let mut best = *provinces.first()?;
        for province in &provinces[1..] {
            if distance(province) < distance(&best) {
                best = *province;
            }
        }
        Some(best)
    }

    pub fn wrapped_distance(&self, from: u32, to: u32) -> Option<i64> {
        if from == to {
            return Some(0);
        }
        let a = self.centroids.get(&from)?;
        let b = self.centroids.get(&to)?;
        let dx = a[0].wrapping_sub(b[0]);
        let dy = a[1].wrapping_sub(b[1]);
        let wrapped = if dx.wrapping_abs() <= self.width / 2 {
            dx
        } else {
            self.width.wrapping_sub(dx.wrapping_abs())
        };
        Some(native_fixed_sqrt(
            dy.wrapping_mul(dy)
                .wrapping_add(wrapped.wrapping_mul(wrapped)) as u32,
        ))
    }
}

pub fn native_fixed_sqrt(squared: u32) -> i64 {
    if (squared as i32) < 1 {
        return 0;
    }
    let shifted = squared & 0xffe0_0000 != 0;
    let input = if shifted {
        i64::from((squared as i32) >> 10) * 100_000
    } else {
        i64::from(squared as i32) * 100_000
    };
    let root = native_fixed5_sqrt(input);
    if shifted { root << 5 } else { root }
}

pub fn native_fixed5_sqrt(mut input: i64) -> i64 {
    if input < 10_001 {
        return sqrt_newton(input.wrapping_mul(100)).wrapping_mul(10_000) / 100_000;
    }
    let mut decades = 0;
    while input > 2_999_999_999 {
        input = input.wrapping_mul(1_000) / 100_000;
        decades += 1;
    }
    let mut root = sqrt_newton(input);
    for _ in 0..decades {
        root = root.wrapping_mul(10);
    }
    root
}

fn sqrt_newton(input: i64) -> i64 {
    if input < 2 {
        return 0;
    }
    let mut root = input.wrapping_mul(100_000) / 200_000;
    let tolerance = input.wrapping_mul(1_000) / 100_000;
    loop {
        let error = (root.wrapping_mul(root) / 100_000).wrapping_sub(input);
        let denominator = root.wrapping_mul(2);
        let step = if denominator == 0
            || (error as u64).wrapping_add(0x7fff_ffff_ffff_fffe) > 0xffff_ffff_ffff_fffc
        {
            0xffff_ffff
        } else {
            error.wrapping_mul(100_000) / denominator
        };
        root = root.wrapping_sub(step);
        if (-tolerance..=tolerance).contains(&error) || step == 0 {
            return root;
        }
    }
}

pub(crate) struct EngineMap {
    pub raster: Arc<ProvinceRaster>,
    land: BTreeSet<u32>,
    lake: BTreeSet<u32>,
    nonsea_indices: BTreeMap<u32, i32>,
}

fn color_key(red: u8, green: u8, blue: u8) -> u32 {
    (u32::from(red) << 16) | (u32::from(green) << 8) | u32::from(blue)
}

pub(crate) fn engine_map(definition_csv: &Bytes, provinces_bmp: &Bytes) -> io::Result<EngineMap> {
    let rows = raster::shared_rows(definition_csv)?;
    if provinces_bmp.len() < raster_layout(provinces_bmp)?.file_end()? {
        return Err(invalid("provinces.bmp is short of its native decoded rows"));
    }
    let bitmap = NativeBitmap::decode(provinces_bmp).map_err(|error| invalid(format!("provinces.bmp: {error}")))?;
    let raster = ProvinceRaster::for_geometry(definition_csv, provinces_bmp, &bitmap)?;
    let count = raster.count;
    let highest = raster.runs.largest();
    if highest as usize >= count {
        return Err(invalid(format!(
            "provinces.bmp carries province {highest} outside the {count} native records"
        )));
    }
    if bitmap.width > usize::from(u16::MAX) {
        refuse_zero_length_runs(&raster.runs)?;
    }
    let kind = |ordinal: usize| rows.get(ordinal).map(|row| row.kind());
    let of_kind = |wanted: ProvinceKind| {
        (1..rows.len()).filter(move |&ordinal| kind(ordinal) == Some(Some(wanted))).map(|ordinal| ordinal as u32)
    };
    Ok(EngineMap {
        land: of_kind(ProvinceKind::Land).chain(raster.added.iter().map(|&(id, _)| id)).collect(),
        lake: of_kind(ProvinceKind::Lake).collect(),
        nonsea_indices: (0..count)
            .filter(|&ordinal| kind(ordinal) != Some(Some(ProvinceKind::Sea)))
            .enumerate()
            .map(|(index, province)| (province as u32, index as i32))
            .collect(),
        raster,
    })
}

fn refuse_zero_length_runs(runs: &raster::ProvinceRuns) -> io::Result<()> {
    let mut kept: BTreeMap<u32, (usize, bool)> = BTreeMap::new();
    for run in (0..runs.height).flat_map(|y| runs.native_row(y)) {
        let entry = kept.entry(run.id).or_default();
        *entry = (entry.0 + 1, entry.1 || run.length != 0);
    }
    match kept.iter().find(|(_, (_, kept))| !kept) {
        Some((id, (seen, _))) => Err(invalid(format!("all {seen} raster runs of province {id} narrow to zero length"))),
        None => Ok(()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RasterLayout {
    pub width: usize,
    pub height: usize,
    pub components: usize,
    pub pitch: usize,
    pub padded: usize,
    pub pixels: usize,
}

impl RasterLayout {
    pub fn file_end(&self) -> io::Result<usize> {
        self.padded
            .checked_mul(self.height)
            .and_then(|rows| rows.checked_add(self.pixels))
            .ok_or_else(|| invalid("BMP pixel extent overflows"))
    }

    pub fn colour(pixel: &[u8]) -> u32 {
        color_key(pixel[2], pixel[1], pixel[0])
    }
}

pub(crate) fn raster_layout(data: &[u8]) -> io::Result<RasterLayout> {
    let head = data
        .get(..54)
        .ok_or_else(|| invalid("provinces.bmp is shorter than the native 54-byte header"))?;
    if &head[..2] != b"BM" {
        return Err(invalid("provinces.bmp is not a BMP"));
    }
    let le32 = |at: usize| i32::from_le_bytes(head[at..at + 4].try_into().unwrap());
    let (width_raw, height_raw) = (le32(18), le32(22));
    let bpp = u16::from_le_bytes(head[28..30].try_into().unwrap());
    let components: i32 = match bpp {
        1 | 8 => 1,
        16 => 2,
        24 => 3,
        _ => {
            return Err(invalid(format!(
                "native province loader rejects {bpp}bpp BMP"
            )));
        }
    };
    if le32(30) != 0 {
        return Err(invalid("native province loader rejects a compressed BMP"));
    }
    if width_raw <= 0 || height_raw <= 0 {
        return Err(invalid("provinces.bmp has a nonpositive dimension"));
    }
    let pitch_raw = if bpp == 1 {
        components.wrapping_mul(width_raw) >> 3
    } else {
        components.wrapping_mul(width_raw)
    };
    let padded_raw = if bpp == 1 {
        components.wrapping_mul(width_raw).wrapping_add(3) >> 3
    } else {
        components.wrapping_mul(width_raw).wrapping_add(3) & !3
    };
    let advance_raw = if pitch_raw < 1 { padded_raw } else { pitch_raw };
    let exact_pitch = if bpp == 1 {
        (i128::from(components) * i128::from(width_raw)) >> 3
    } else {
        i128::from(components) * i128::from(width_raw)
    };
    let allocation = pitch_raw.wrapping_mul(height_raw).wrapping_add(7);
    let written_raw =
        (i128::from(height_raw) - 1) * i128::from(advance_raw) + i128::from(padded_raw);
    if i128::from(allocation) != exact_pitch * i128::from(height_raw) + 7
        || allocation < 1
        || i128::from(allocation) < written_raw
        || height_raw.wrapping_mul(width_raw) <= 0
    {
        return Err(invalid(format!(
            "native province BMP rows overflow for {width_raw}x{height_raw} at {bpp}bpp"
        )));
    }
    let pixels = if bpp == 24 {
        54
    } else {
        u32::from_le_bytes(head[10..14].try_into().unwrap()) as usize
    };
    Ok(RasterLayout {
        width: width_raw as usize,
        height: height_raw as usize,
        components: components as usize,
        pitch: advance_raw as usize,
        padded: padded_raw as usize,
        pixels,
    })
}
