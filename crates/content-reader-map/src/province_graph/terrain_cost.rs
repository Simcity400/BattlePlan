use std::io;

use content_reader_layers::ResolvedLayers;
use content_reader_parser::fields::invalid;

use crate::movement::{bitmap::NativeBitmap, terrain::TerrainDatabase};

pub(crate) struct TerrainCosts<'a> {
    bitmap: NativeBitmap<'a>,
    costs: [i64; 256],
}

impl<'a> TerrainCosts<'a> {
    pub fn read(layers: &ResolvedLayers, path: &str, bytes: &'a [u8]) -> io::Result<Self> {
        let bitmap = NativeBitmap::decode(bytes).map_err(|error| invalid(format!("{path}: {error}")))?;
        if !bitmap.stores_rows() {
            return Err(invalid(format!("{path}: a row of the bitmap is narrower than one stored byte")));
        }
        Ok(Self { bitmap, costs: TerrainDatabase::read(layers)?.costs() })
    }

    pub fn cost(&self, x: i32, y: i32) -> io::Result<i64> {
        if x < 0 || y < 0 {
            return Err(invalid("terrain pixel is outside the written bitmap"));
        }
        let index = if x as usize >= self.bitmap.width || y as usize >= self.bitmap.height {
            0
        } else {
            self.bitmap.byte(x as usize, y as usize).map_err(|_| invalid("terrain pixel is outside the written bitmap"))?
        };
        Ok(self.costs[usize::from(index)])
    }
}
