use crate::{ResolvedLayers, province_geometry::land_areas::LandAreas};
use std::{
    io,
    
};

#[derive(Clone, Debug, Default)]
pub struct ProvinceAreas {
    pub land: Vec<i64>,
}

impl ProvinceAreas {
    pub const UNIT: &'static str = "map cells";

    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        Self::read_checked(layers, &mut || Ok(()))
    }


    fn read_checked(
        layers: &ResolvedLayers,
        check: &mut impl FnMut() -> io::Result<()>,
    ) -> io::Result<Self> {
        check()?;
        let files = crate::terrain::read_default_map(layers)?;
        let definition = files.file("definitions")?;
        let provinces = files.file("provinces")?;
        check()?;
        let definitions = layers.read(&definition)?;
        check()?;
        Self::stream_checked(definitions, |piece| layers.read_pieces(&provinces, piece), check).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("Map area from {definition} and {provinces}: {error}"),
            )
        })
    }

    fn stream_checked(
        definitions: content_reader_layers::content::Bytes,
        raster: impl FnOnce(&mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()>,
        check: &mut impl FnMut() -> io::Result<()>,
    ) -> io::Result<Self> {
        check()?;
        let mut counted = LandAreas::new(&definitions)?;
        drop(definitions);
        raster(&mut |piece: &[u8]| {
            check()?;
            counted.piece(piece)
        })?;
        check()?;
        Ok(Self { land: counted.finish()? })
    }




}
