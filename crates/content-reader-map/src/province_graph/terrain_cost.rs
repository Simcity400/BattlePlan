
use std::io;

use content_reader_layers::{ResolvedLayers, content::normalize_relative};
use content_reader_parser::fields::invalid;
use crate::movement::terrain::TerrainDatabase;
use content_reader_key_names::terrain::DefaultMap;

pub(crate) struct TerrainCosts {
    width: i32,
    height: i32,
    components: usize,
    pitch: usize,
    bytes: Vec<u8>,
    costs: Vec<i64>,
}

impl TerrainCosts {
    pub fn read(layers: &ResolvedLayers, map: &DefaultMap) -> io::Result<Self> {
        let mut terrain = Self::decode(&layers.read(&terrain_path(map)?)?)?;
        terrain.costs = palette_costs(&TerrainDatabase::read(layers)?);
        Ok(terrain)
    }

    pub fn index(&self, x: i32, y: i32) -> io::Result<u8> {
        if x < 0 || y < 0 {
            return Err(invalid("terrain pixel is outside the written bitmap"));
        }
        if x >= self.width || y >= self.height {
            return Ok(0);
        }
        self.bytes
            .get(y as usize * self.pitch + x as usize * self.components)
            .copied()
            .ok_or_else(|| invalid("terrain pixel is outside the written bitmap"))
    }

    pub fn cost(&self, index: u8) -> i64 {
        self.costs.get(index as usize).copied().unwrap_or(0)
    }

    fn decode(data: &[u8]) -> io::Result<Self> {
        let head = data
            .get(..54)
            .ok_or_else(|| invalid("terrain BMP has a truncated header"))?;
        if &head[..2] != b"BM" {
            return Err(invalid("terrain BMP has no BM signature"));
        }
        let word = |at| i32::from_le_bytes(head[at..at + 4].try_into().unwrap());
        let width = word(18);
        let height = word(22);
        let bpp = u16::from_le_bytes(head[28..30].try_into().unwrap());
        let components = match bpp {
            1 | 8 => 1usize,
            16 => 2,
            24 => 3,
            _ => return Err(invalid("terrain BMP has unsupported pixel width")),
        };
        if width <= 0 || height <= 0 || word(30) != 0 {
            return Err(invalid(
                "terrain BMP has unsupported dimensions or compression",
            ));
        }
        let row = i64::from(width) * components as i64;
        let pitch = if bpp == 1 { row >> 3 } else { row };
        let padded = if bpp == 1 {
            (row + 3) >> 3
        } else {
            (row + 3) & !3
        };
        let advance = if pitch < 1 { padded } else { pitch };
        let allocation = pitch
            .checked_mul(i64::from(height))
            .and_then(|size| size.checked_add(7))
            .ok_or_else(|| invalid("terrain BMP allocation overflows"))?;
        let written = advance
            .checked_mul(i64::from(height - 1))
            .and_then(|size| size.checked_add(padded))
            .ok_or_else(|| invalid("terrain BMP rows overflow"))?;
        if allocation > i64::from(i32::MAX) || allocation < written || advance < 1 {
            return Err(invalid("terrain BMP exceeds native storage limits"));
        }
        let start = if bpp == 24 {
            54
        } else {
            u32::from_le_bytes(head[10..14].try_into().unwrap()) as usize
        };
        let source_len = (padded as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| invalid("terrain BMP source rows overflow"))?;
        let end = start
            .checked_add(source_len)
            .ok_or_else(|| invalid("terrain BMP source offset overflows"))?;
        if end > data.len() {
            return Err(invalid("terrain BMP has truncated pixel rows"));
        }
        let mut bytes = vec![0; written as usize];
        for y in 0..height as usize {
            let destination = y * advance as usize;
            let source = start + y * padded as usize;
            bytes[destination..destination + padded as usize]
                .copy_from_slice(&data[source..source + padded as usize]);
        }
        Ok(Self {
            width,
            height,
            components,
            pitch: advance as usize,
            bytes,
            costs: Vec::new(),
        })
    }
}

fn palette_costs(database: &TerrainDatabase<'_>) -> Vec<i64> {
    (0..=u8::MAX).map(|index| database.cost(index)).collect()
}

fn terrain_path(map: &DefaultMap) -> io::Result<String> {
    normalize_relative(&map.file("terrain")?)
}
