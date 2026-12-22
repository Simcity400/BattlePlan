
use std::io;

use content_reader_layers::ResolvedLayers;
use content_reader_parser::{fields::invalid, fixed5::decimal_i32};
use content_reader_script::native::{self, Reader};

use crate::{
    map::{self, MapData},
    movement::adjacency,
    raster::ProvinceRuns,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Railway {
    pub level: i32,
    pub provinces: Vec<i32>,
}

fn next(reader: &mut Reader) -> (bool, i32) {
    let read = reader.advance();
    reader.current = reader.resolve(reader.current.clone());
    (read, decimal_i32(&reader.current.text))
}

pub fn parse(input: &[u8]) -> Vec<Railway> {
    let mut reader = Reader::new(native::lex(input, native::Mode::KeepMark));
    let mut out = Vec::new();
    loop {
        let (read, level) = next(&mut reader);
        if !read {
            break;
        }
        let (_, count) = next(&mut reader);
        let provinces: Vec<i32> = (0..count.max(0)).map(|_| next(&mut reader).1).collect();
        if provinces.len() >= 2 {
            out.push(Railway { level, provinces });
        }
    }
    out
}

pub fn read(layers: &ResolvedLayers) -> io::Result<Vec<Railway>> {
    match layers.read("map/railways.txt") {
        Ok(bytes) => Ok(parse(&bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(invalid(format!("map/railways.txt: {error}"))),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RailwayAdjacency {
    neighbors: Vec<Vec<u32>>,
}

impl RailwayAdjacency {
    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        Self::read_cached(layers, |layers| {
            let (definitions, raster) = map::read_provinces(layers)?;
            debug_assert_eq!(definitions.len(), raster.count);
            Ok(raster.neighbours().to_vec())
        })
    }

    pub fn read_with_map(layers: &ResolvedLayers, map: &MapData) -> io::Result<Self> {
        Self::read_cached(layers, |_| {
            let runs = ProvinceRuns::of(map.width as usize, map.height as usize, &map.province_ids)?;
            if runs.largest() as usize >= map.definitions.len() {
                return Err(invalid("adjacency raster dimensions or province identities are invalid"));
            }
            Ok(runs.neighbours(map.definitions.len()))
        })
    }

    fn read_cached(
        layers: &ResolvedLayers,
        neighbours: impl FnOnce(&ResolvedLayers) -> io::Result<Vec<Vec<u32>>>,
    ) -> io::Result<Self> {
        layers
            .recorded_product("railway adjacency", 1, &[], |layers| {
                let neighbors: Vec<Vec<u32>> = layers.cached_content(
                    "map",
                    "railway_adjacency",
                    1,
                    |layers| {
                        let files = crate::terrain::read_default_map(layers)?;
                        let authored = adjacency::read_authored(layers, &files)?;
                        let mut lists = neighbours(layers)?;
                        adjacency::append_authored(&mut lists, &mut Default::default(), authored.as_deref().unwrap_or_default())?;
                        Ok(lists)
                    },
                )?;
                Ok(Self { neighbors })
            })
            .map(|value| value.as_ref().clone())
    }

    pub fn neighbors(&self, province: u32) -> Option<&[u32]> {
        (province != 0)
            .then(|| self.neighbors.get(province as usize).map(Vec::as_slice))
            .flatten()
    }
}
