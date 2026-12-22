use std::{io, time::Instant};

use content_reader_map::map::MapData;
use replay_data::{rows::Recorded, rows::TableId, rows::WeatherProvinceRow};
use replay_frame::frame::DecodedFrame;

use replay_data::rows::TableRows;
use replay_frame::frame::TableView;

pub mod winter;
pub use map_display_data::SNOW_MUD_BLOCK;

#[derive(Clone, Copy)]
struct ProvinceMap<'a> {
    width: u32,
    height: u32,
    ids: &'a [u32],
}
impl ProvinceMap<'_> {
    fn validate(&self) -> io::Result<()> {
        let count = (self.width as usize).checked_mul(self.height as usize);
        if self.width == 0 || self.height == 0 || count != Some(self.ids.len()) {
            return Err(invalid("province image dimensions differ from its pixels"));
        }
        Ok(())
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub use map_display_data::{Refresh, SnowMud, Summary};

pub fn grid_size(width: u32, height: u32) -> [u32; 2] {
    [width / SNOW_MUD_BLOCK, height / SNOW_MUD_BLOCK]
}

fn largest_province(map: &MapData) -> u32 {
    let drawn = map.province_ids.iter().copied().max().unwrap_or(0);
    map.definitions
        .last_key_value()
        .map_or(drawn, |(&defined, _)| drawn.max(defined))
}

pub fn grid_from_cells(cells: &SnowCells, frame: &DecodedFrame) -> io::Result<SnowMud> {
    grid_with(cells.largest, cells.dimensions(), frame, |bytes, known| {
        let (width, height, averaged) = cells.average(bytes);
        Ok((width, height, averaged, cells.unknown(known)))
    })
}

fn grid_with(
    largest: u32,
    dimensions: [u32; 2],
    frame: &DecodedFrame,
    average: impl FnOnce(&[[u8; 2]], &[bool]) -> io::Result<(u32, u32, Vec<u8>, Vec<u8>)>,
) -> io::Result<SnowMud> {
    let (recorded, complete): (&[WeatherProvinceRow], bool) =
        match &*frame.tables[TableId::WeatherProvinces.index()] {
            TableView::Complete(TableRows::WeatherProvinces(rows)) => (rows, true),
            TableView::Truncated {
                rows: TableRows::WeatherProvinces(rows),
                ..
            } => (rows, false),
            TableView::Unavailable { .. } | TableView::NotRecorded { .. } => (&[], false),
            _ => {
                return Err(invalid(format!(
                    "hour {} WeatherProvinces contains another table's rows",
                    frame.hour
                )));
            }
        };
    if let Some(row) = recorded.iter().find(|row| row.id > largest) {
        return Err(invalid(format!(
            "Snow/mud presentation: 1 refused weather province {} beyond the map's largest \
             province {largest}",
            row.id
        )));
    }
    let largest =
        usize::try_from(largest).map_err(|_| invalid("province id does not fit memory"))?;
    let provinces = largest
        .checked_add(1)
        .ok_or_else(|| invalid("province count overflow"))?;
    let cells = (dimensions[0] as usize)
        .checked_mul(dimensions[1] as usize)
        .ok_or_else(|| invalid("snow raster byte count overflow"))?;
    let texel_len = cells
        .checked_mul(4)
        .ok_or_else(|| invalid("snow raster byte count overflow"))?;
    let mut bytes = vec![[0_u8; 2]; provinces];
    let mut known = vec![complete; provinces];
    let mut province_snow = vec![None; provinces];
    let mut summary = Summary {
        provinces: recorded.len(),
        complete,
        ..Summary::default()
    };
    for &WeatherProvinceRow {
        id,
        snow,
        display_snow,
        display_mud,
        ..
    } in recorded
    {
        bytes[id as usize] = [display_snow, display_mud];
        known[id as usize] = true;
        province_snow[id as usize] = Some(snow);
        summary.with_snow += usize::from(snow > 0);
        summary.shown_snow += usize::from(display_snow != 0);
        summary.shown_mud += usize::from(display_mud != 0);
    }
    let start = Instant::now();
    let (width, height, mut cells, mut unknown) = average(&bytes, &known)?;
    let edge_cells = (width as usize)
        .checked_add(height as usize)
        .and_then(|count| count.checked_sub(1))
        .filter(|_| width > 0 && height > 0)
        .ok_or_else(|| invalid("Snow/mud presentation: 1 refused empty grid"))?;
    let display = recorded
        .iter()
        .find(|row| row.id == 0)
        .and_then(|row| match &row.display {
            Recorded::Value(Some(display)) => Some(display),
            _ => None,
        });
    let refresh = if let Some(display) = display {
        if [display.width, display.height] != [width, height]
            || display.edges.len() != edge_cells * 2
        {
            return Err(invalid(
                "Snow/mud presentation: 1 refused retained boundary size mismatch",
            ));
        }
        Some(Refresh {
            interval: display.refresh_interval,
            identity: display.refresh_identity,
        })
    } else {
        summary.missing_edges = edge_cells;
        None
    };
    for (edge, cell) in boundary(width, height).enumerate() {
        cells[cell as usize * 2..cell as usize * 2 + 2].copy_from_slice(
            &display.map_or([0; 2], |d| [d.edges[edge], d.edges[edge_cells + edge]]),
        );
        unknown[cell as usize] = 0;
    }
    let mut texels = Vec::new();
    texels
        .try_reserve_exact(texel_len)
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::OutOfMemory))?;
    texels.extend(
        cells
            .chunks_exact(2)
            .flat_map(|cell| [cell[1], cell[0], cell[0], cell[1]]),
    );
    Ok(SnowMud {
        width,
        height,
        texels: map_display_data::Paged::try_from_vec(texels)?,
        unknown: map_display_data::Paged::try_from_vec(unknown)?,
        province_snow: map_display_data::Paged::try_from_vec(province_snow)?,
        post_factors: None,
        build: start.elapsed(),
        summary,
        refresh,
    })
}

pub fn boundary(width: u32, height: u32) -> impl Iterator<Item = u32> {
    (0..height - 1)
        .map(move |z| z * width + width - 1)
        .chain((0..width).map(move |x| (height - 1) * width + x))
}

#[derive(Clone)]
pub struct SnowCells(map_display_data::retained::Retained<SnowComposition>);
impl std::ops::Deref for SnowCells {
    type Target = SnowComposition;
    fn deref(&self) -> &SnowComposition {
        &self.0
    }
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct SnowComposition {
    largest: u32,
    width: u32,
    height: u32,
    offsets: Vec<u32>,
    entries: Vec<(u32, u8, u8)>,
    perm: Vec<u8>,
    province_keys: Vec<u32>,
    province_ends: Vec<u32>,
    province_cells: Vec<u32>,
}

impl SnowComposition {
    pub fn encode_binary(&self) -> Option<Vec<u8>> {
        let offsets_len = u32::try_from(self.offsets.len()).ok()?;
        let entries_len = u32::try_from(self.entries.len()).ok()?;
        let perm_len = u32::try_from(self.perm.len()).ok()?;
        let prov_count = u32::try_from(self.province_keys.len()).ok()?;
        let cap = 28
            + self.offsets.len() * 4
            + self.entries.len() * 6
            + self.perm.len()
            + self.province_keys.len() * 8
            + self.province_cells.len() * 4;
        let mut out = Vec::with_capacity(cap);
        out.extend_from_slice(&self.largest.to_le_bytes());
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        out.extend_from_slice(&offsets_len.to_le_bytes());
        out.extend_from_slice(&entries_len.to_le_bytes());
        out.extend_from_slice(&perm_len.to_le_bytes());
        out.extend_from_slice(&prov_count.to_le_bytes());
        for &offset in &self.offsets {
            out.extend_from_slice(&offset.to_le_bytes());
        }
        for &(province, snow, mud) in &self.entries {
            out.extend_from_slice(&province.to_le_bytes());
            out.push(snow);
            out.push(mud);
        }
        out.extend_from_slice(&self.perm);
        let mut start = 0usize;
        for (&province, &end) in self.province_keys.iter().zip(&self.province_ends) {
            let end = end as usize;
            let cells = &self.province_cells[start..end];
            out.extend_from_slice(&province.to_le_bytes());
            out.extend_from_slice(&u32::try_from(cells.len()).ok()?.to_le_bytes());
            for &cell in cells {
                out.extend_from_slice(&cell.to_le_bytes());
            }
            start = end;
        }
        Some(out)
    }

    pub fn decode_binary(mut bytes: &[u8]) -> Option<Self> {
        let take_u32 = |buf: &mut &[u8]| -> Option<u32> {
            let (head, rest) = buf.split_at_checked(4)?;
            *buf = rest;
            Some(u32::from_le_bytes(head.try_into().ok()?))
        };
        let largest = take_u32(&mut bytes)?;
        let width = take_u32(&mut bytes)?;
        let height = take_u32(&mut bytes)?;
        let offsets_len = take_u32(&mut bytes)? as usize;
        let entries_len = take_u32(&mut bytes)? as usize;
        let perm_len = take_u32(&mut bytes)? as usize;
        let prov_count = take_u32(&mut bytes)? as usize;

        let (offsets_raw, rest) = bytes.split_at_checked(offsets_len.checked_mul(4)?)?;
        bytes = rest;
        let mut offsets = Vec::with_capacity(offsets_len);
        for chunk in offsets_raw.chunks_exact(4) {
            offsets.push(u32::from_le_bytes(chunk.try_into().ok()?));
        }

        let (entries_raw, rest) = bytes.split_at_checked(entries_len.checked_mul(6)?)?;
        bytes = rest;
        let mut entries = Vec::with_capacity(entries_len);
        for chunk in entries_raw.chunks_exact(6) {
            let province = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            entries.push((province, chunk[4], chunk[5]));
        }

        let (perm_raw, rest) = bytes.split_at_checked(perm_len)?;
        bytes = rest;
        let perm = perm_raw.to_vec();

        let mut province_keys = Vec::with_capacity(prov_count);
        let mut province_ends = Vec::with_capacity(prov_count);
        let mut province_cells = Vec::new();
        for _ in 0..prov_count {
            let province = take_u32(&mut bytes)?;
            let count = take_u32(&mut bytes)? as usize;
            let (cells_raw, rest) = bytes.split_at_checked(count.checked_mul(4)?)?;
            bytes = rest;
            province_keys.push(province);
            province_cells.reserve(count);
            for chunk in cells_raw.chunks_exact(4) {
                province_cells.push(u32::from_le_bytes(chunk.try_into().ok()?));
            }
            province_ends.push(u32::try_from(province_cells.len()).ok()?);
        }
        if !bytes.is_empty() {
            return None;
        }
        province_cells.shrink_to_fit();
        Some(Self {
            largest,
            width,
            height,
            offsets,
            entries,
            perm,
            province_keys,
            province_ends,
            province_cells,
        })
    }
}

impl SnowCells {
    pub fn from_composition(composition: SnowComposition) -> Self {
        Self(map_display_data::retained::Retained::new(composition))
    }

    pub fn write_identity(&self, out: &mut impl std::io::Write) -> io::Result<()> {
        let mut header = [0u8; 12];
        header[0..4].copy_from_slice(&self.largest.to_le_bytes());
        header[4..8].copy_from_slice(&self.width.to_le_bytes());
        header[8..12].copy_from_slice(&self.height.to_le_bytes());
        out.write_all(&header)?;
        const BUF_CAP: usize = 64 * 1024;
        let mut buf = Vec::with_capacity(BUF_CAP);
        for &value in &self.offsets {
            if buf.len() + 8 > BUF_CAP {
                out.write_all(&buf)?;
                buf.clear();
            }
            buf.extend_from_slice(&u64::from(value).to_le_bytes());
        }
        for &(province, snow, mud) in &self.entries {
            if buf.len() + 6 > BUF_CAP {
                out.write_all(&buf)?;
                buf.clear();
            }
            buf.extend_from_slice(&province.to_le_bytes());
            buf.push(snow);
            buf.push(mud);
        }
        if !buf.is_empty() {
            out.write_all(&buf)?;
        }
        out.write_all(&self.perm)
    }
    pub fn dimensions(&self) -> [u32; 2] {
        [self.width, self.height]
    }
    pub fn provinces(&self) -> usize {
        self.largest as usize + 1
    }

    pub fn new(map: &MapData, perm_snow: &[bool]) -> io::Result<Self> {
        let image = ProvinceMap {
            width: map.width,
            height: map.height,
            ids: &map.province_ids,
        };
        image.validate()?;
        if perm_snow.len() != image.ids.len() {
            return Err(invalid(format!(
                "the perm_snow mask holds {} flags for {} province pixels",
                perm_snow.len(),
                image.ids.len()
            )));
        }
        let [width, height] = grid_size(image.width, image.height);
        let count = (width as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| invalid("snow grid count overflow"))?;
        let mut offsets = Vec::with_capacity(count + 1);
        let mut entries: Vec<(u32, u8, u8)> = Vec::new();
        let mut perm = Vec::with_capacity(count);
        offsets.push(0);
        const SIDE: usize = SNOW_MUD_BLOCK as usize;
        let across = image.width as usize;
        for cell_z in 0..height as usize {
            let lowest = image.height as usize - 1 - cell_z * SIDE;
            let ids: [&[u32]; SIDE] = std::array::from_fn(|step| &image.ids[(lowest - step) * across..][..across]);
            let snows: [&[bool]; SIDE] = std::array::from_fn(|step| &perm_snow[(lowest - step) * across..][..across]);
            for column in (0..width as usize * SIDE).step_by(SIDE) {
                let columns = column..column + SIDE;
                let (first, bare) = (ids[0][column], [false; SIDE]);
                if ids.iter().all(|row| row[columns.clone()] == [first; SIDE])
                    && snows.iter().all(|row| row[columns.clone()] == bare)
                {
                    let pixels = (SIDE * SIDE) as u8;
                    entries.push((first, pixels, pixels));
                    perm.push(0);
                } else {
                    let start = entries.len();
                    let mut perm_pixels = 0u8;
                    for (ids, snows) in ids.iter().zip(&snows) {
                        for (&province, &permanent) in ids[columns.clone()].iter().zip(&snows[columns.clone()]) {
                            perm_pixels += u8::from(permanent);
                            let snow = u8::from(!permanent);
                            match entries[start..].iter_mut().find(|(id, _, _)| *id == province) {
                                Some(entry) => {
                                    entry.1 += snow;
                                    entry.2 += 1;
                                }
                                None => entries.push((province, snow, 1)),
                            }
                        }
                    }
                    perm.push(perm_pixels);
                }
                offsets.push(u32::try_from(entries.len()).map_err(|_| invalid("snow entries overflow"))?);
            }
        }
        entries.shrink_to_fit();
        let largest = largest_province(map);
        let mut ends = vec![0u32; largest as usize + 1];
        for &(province, _, _) in &entries {
            ends[province as usize] += 1;
        }
        let mut province_keys = Vec::new();
        let mut province_ends = Vec::new();
        let mut total = 0u32;
        for (province, end) in (0..).zip(&mut ends) {
            let cells = std::mem::replace(end, total);
            if cells != 0 {
                total += cells;
                province_keys.push(province);
                province_ends.push(total);
            }
        }
        let mut province_cells = vec![0u32; entries.len()];
        for (cell, span) in (0..).zip(offsets.windows(2)) {
            for &(province, _, _) in &entries[span[0] as usize..span[1] as usize] {
                let at = &mut ends[province as usize];
                province_cells[*at as usize] = cell;
                *at += 1;
            }
        }
        Ok(Self(map_display_data::retained::Retained::new(
            SnowComposition {
                province_keys,
                province_ends,
                province_cells,
                largest,
                width,
                height,
                offsets,
                entries,
                perm,
            },
        )))
    }

    pub fn largest(&self) -> u32 {
        self.largest
    }

    pub fn cells(&self) -> usize {
        self.perm.len()
    }

    pub fn offsets(&self) -> &[u32] {
        &self.offsets
    }

    pub fn entries(&self) -> &[(u32, u8, u8)] {
        &self.entries
    }

    pub fn perm(&self) -> &[u8] {
        &self.perm
    }

    pub fn province_cells(&self, province: u32) -> &[u32] {
        let Ok(index) = self.province_keys.binary_search(&province) else {
            return &[];
        };
        let start = index.checked_sub(1).map_or(0, |prev| self.province_ends[prev] as usize);
        let end = self.province_ends[index] as usize;
        &self.province_cells[start..end]
    }

    #[inline]
    pub fn cell_bytes(&self, cell: usize, bytes: impl Fn(u32) -> [u8; 2]) -> [u8; 2] {
        let mut snow = u32::from(self.perm[cell]) * u32::from(u8::MAX);
        let mut mud = 0u32;
        for &(province, snow_pixels, pixels) in &self.entries[self.offsets[cell] as usize..self.offsets[cell + 1] as usize] {
            let [province_snow, province_mud] = bytes(province);
            snow += u32::from(snow_pixels) * u32::from(province_snow);
            mud += u32::from(pixels) * u32::from(province_mud);
        }
        debug_assert_eq!(SNOW_MUD_BLOCK * SNOW_MUD_BLOCK, 16);
        [(snow >> 4) as u8, (mud >> 4) as u8]
    }

    #[inline]
    pub fn cell_bytes_slice(&self, cell: usize, display: &[[u8; 2]]) -> [u8; 2] {
        let perm = self.perm[cell];
        let start = self.offsets[cell] as usize;
        let end = self.offsets[cell + 1] as usize;
        if perm == 0 && end - start == 1 {
            let (province, snow_pixels, pixels) = self.entries[start];
            let [province_snow, province_mud] = display.get(province as usize).copied().unwrap_or([0; 2]);
            if snow_pixels == 16 && pixels == 16 {
                return [province_snow, province_mud];
            }
            return [
                ((u32::from(snow_pixels) * u32::from(province_snow)) >> 4) as u8,
                ((u32::from(pixels) * u32::from(province_mud)) >> 4) as u8,
            ];
        }
        let mut snow = u32::from(perm) * u32::from(u8::MAX);
        let mut mud = 0u32;
        for &(province, snow_pixels, pixels) in &self.entries[start..end] {
            let [province_snow, province_mud] = display.get(province as usize).copied().unwrap_or([0; 2]);
            snow += u32::from(snow_pixels) * u32::from(province_snow);
            mud += u32::from(pixels) * u32::from(province_mud);
        }
        debug_assert_eq!(SNOW_MUD_BLOCK * SNOW_MUD_BLOCK, 16);
        [(snow >> 4) as u8, (mud >> 4) as u8]
    }

    fn unknown(&self, known: &[bool]) -> Vec<u8> {
        let known = |province: u32| known.get(province as usize) == Some(&true);
        (0..self.perm.len())
            .map(|cell| self.cell_unknown(cell, known))
            .collect()
    }

    pub fn cell_unknown(&self, cell: usize, known: impl Fn(u32) -> bool) -> u8 {
        u8::from(
            self.entries[self.offsets[cell] as usize..self.offsets[cell + 1] as usize]
                .iter()
                .any(|&(province, _, _)| !known(province)),
        )
    }

    fn average(&self, bytes: &[[u8; 2]]) -> (u32, u32, Vec<u8>) {
        let mut cells = vec![0u8; self.perm.len() * 2];
        for (cell, out) in cells.chunks_exact_mut(2).enumerate() {
            out.copy_from_slice(&self.cell_bytes(cell, |province| bytes.get(province as usize).copied().unwrap_or([0; 2])));
        }
        (self.width, self.height, cells)
    }
}

pub fn permanent_mask(
    definitions: &content_reader_key_names::terrain::TerrainDefinitions,
    terrain: &content_reader_image::IndexedImage,
) -> Vec<bool> {
    let permanent: [bool; 256] = std::array::from_fn(|index| {
        definitions.palette.get(&(index as u8)).is_some_and(|kind| kind.perm_snow)
    });
    terrain.indices.iter().map(|&index| permanent[usize::from(index)]).collect()
}
