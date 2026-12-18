
use std::io;

use content_reader_layers::ResolvedLayers;
use content_reader_parser::{fields::invalid, fixed5::decimal_i32};
use content_reader_script::native::{self, Reader};

use crate::{
    map::{self, MapData},
    movement::adjacency,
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
            let files = crate::terrain::read_default_map(layers)?;
            let definitions = layers.read(&files.file("definitions")?)?;
            let bitmap = layers.read(&files.file("provinces")?)?;
            let authored = adjacency::read_authored(layers, &files)?;
            Self::parse(&definitions, &bitmap, authored.as_deref())
        })
    }

    pub fn read_with_map(layers: &ResolvedLayers, map: &MapData) -> io::Result<Self> {
        Self::read_cached(layers, |layers| {
            let files = crate::terrain::read_default_map(layers)?;
            let authored = adjacency::read_authored(layers, &files)?;
            Self::derive_slice(
                map.width as usize,
                map.height as usize,
                &map.province_ids,
                map.definitions.len(),
                authored.as_deref().unwrap_or_default(),
            )
        })
    }

    fn read_cached(
        layers: &ResolvedLayers,
        build: impl FnOnce(&ResolvedLayers) -> io::Result<Self>,
    ) -> io::Result<Self> {
        layers
            .recorded_product("railway adjacency", 1, &[], |layers| {
                let neighbors: Vec<Vec<u32>> = layers.cached_content(
                    "map",
                    "railway_adjacency",
                    1,
                    |layers| Ok(build(layers)?.neighbors),
                )?;
                Ok(Self { neighbors })
            })
            .map(|value| value.as_ref().clone())
    }

    pub fn parse(definitions: &[u8], bitmap: &[u8], authored: Option<&[u8]>) -> io::Result<Self> {
        let mut definitions = map::read_definitions(definitions)?;
        let image = map::decode_provinces_bmp(bitmap, &mut definitions)?;
        Self::derive_slice(
            image.width as usize,
            image.height as usize,
            &image.province_ids,
            definitions.provinces.len(),
            authored.unwrap_or_default(),
        )
    }

    pub fn neighbors(&self, province: u32) -> Option<&[u32]> {
        (province != 0)
            .then(|| self.neighbors.get(province as usize).map(Vec::as_slice))
            .flatten()
    }

    fn derive_slice(
        width: usize,
        height: usize,
        province_ids: &[u32],
        count: usize,
        authored: &[u8],
    ) -> io::Result<Self> {
        let ids: Vec<u32> = province_ids
            .chunks(width.max(1))
            .rev()
            .flatten()
            .copied()
            .collect();
        let mut neighbors = adjacency::raster(width, height, &ids, count)?;
        adjacency::append_authored(&mut neighbors, &mut Default::default(), authored)?;
        Ok(Self { neighbors })
    }
}
