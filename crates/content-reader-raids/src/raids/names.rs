use crate::{ResolvedLayers, division_names};
use std::io;

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Groups {
    database: division_names::Database,
    pub warnings: Vec<crate::Diagnostic>,
}

const REFUSED: &str = "a name file that declares or could declare it was refused";

impl Groups {
    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        layers.cached_content(
            "raids",
            "unit_name_groups",
            1,
            |layers| {
                let (database, warnings) =
                    division_names::read_directories(layers, &division_names::DIRECTORIES, &content_reader_key_names::key_name_products::key_names_source(layers, content_reader_defines::defines::read))?;
                Ok(Self { database, warnings })
            },
        )
    }

    pub fn refused(&self) -> impl Iterator<Item = (&str, &str)> {
        self.database.refused().map(|name| {
            (
                std::str::from_utf8(name).unwrap_or("<non-UTF-8 name>"),
                REFUSED,
            )
        })
    }

    pub fn name(&self, key: &str, order: i32, ordered: bool) -> Result<String, String> {
        self.database
            .resolve_any(key, order, ordered)
            .map_err(|why| format!("name group {key}: {why}"))
    }
}
