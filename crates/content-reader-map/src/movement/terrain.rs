
use std::{borrow::Cow, io};

use content_reader_layers::ResolvedLayers;
use crate::terrain::TerrainDefinitions;

#[derive(Debug, Default)]
pub struct TerrainDatabase<'a> {
    definitions: Cow<'a, TerrainDefinitions>,
}

impl<'a> TerrainDatabase<'a> {
    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        Ok(Self {
            definitions: Cow::Owned(crate::terrain::read_definitions(layers)?),
        })
    }

    pub fn from_definitions(definitions: &'a TerrainDefinitions) -> Self {
        Self {
            definitions: Cow::Borrowed(definitions),
        }
    }

    pub fn ordinal(&self, name: &[u8]) -> i32 {
        self.definitions
            .category(name)
            .map_or(0, |position| position as i32 + 1)
    }

    pub fn costs(&self) -> [i64; 256] {
        std::array::from_fn(|index| self.cost(index as u8))
    }

    fn cost(&self, index: u8) -> i64 {
        match self
            .definitions
            .palette
            .get(&index)
            .and_then(|entry| entry.category)
        {
            Some(at) => self.definitions.categories[at].movement_cost,
            None => 0,
        }
    }
}
