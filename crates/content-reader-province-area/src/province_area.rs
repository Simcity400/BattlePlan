use crate::{ResolvedLayers, province_geometry::land_areas::LandAreas};
use std::io;

#[derive(Clone, Debug, Default)]
pub struct ProvinceAreas {
    pub land: Vec<i64>,
}

impl ProvinceAreas {
    pub const UNIT: &'static str = "map cells";

    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        let files = crate::terrain::read_default_map(layers)?;
        let definition = files.file("definitions")?;
        let provinces = files.file("provinces")?;
        let definitions = layers.read(&definition)?;
        Self::stream(definitions, |piece| layers.read_pieces(&provinces, piece)).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("Map area from {definition} and {provinces}: {error}"),
            )
        })
    }

    fn stream(
        definitions: content_reader_layers::content::Bytes,
        raster: impl FnOnce(&mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()>,
    ) -> io::Result<Self> {
        let mut counted = LandAreas::new(&definitions)?;
        drop(definitions);
        raster(&mut |piece: &[u8]| counted.piece(piece))?;
        Ok(Self { land: counted.finish()? })
    }
}
