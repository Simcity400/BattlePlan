
use std::{borrow::Cow, io};

use content_reader_layers::ResolvedLayers;
use content_reader_key_names::terrain::TerrainDefinitions;

#[derive(Debug, Default)]
pub struct TerrainDatabase<'a> {
    definitions: Cow<'a, TerrainDefinitions>,
}

impl<'a> TerrainDatabase<'a> {
    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        Ok(Self {
            definitions: Cow::Owned(content_reader_key_names::terrain::read_definitions(layers)?),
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

    pub fn cost(&self, index: u8) -> i64 {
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
