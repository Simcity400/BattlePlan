use std::io;

use content_reader_layers::ResolvedLayers;
use content_reader_parser::fields::invalid;

pub use content_reader_script::terrain::*;

pub(crate) fn definition_paths(
    layers: &ResolvedLayers,
) -> io::Result<Vec<content_reader_layers::script_files::ScriptPath>> {
    layers.directory_files(DEFINITIONS_DIRECTORY, ".txt")
}

pub fn read_definitions(layers: &ResolvedLayers) -> io::Result<TerrainDefinitions> {
    layers.retained_product("terrain database", 1, &[], read_terrain_definitions)
        .map(|definitions| definitions.as_ref().clone())
}

fn read_terrain_definitions(layers: &ResolvedLayers) -> io::Result<TerrainDefinitions> {
    let files = definition_paths(layers)?;
    if files.is_empty() {
        return Err(invalid("content has no common/terrain/*.txt file"));
    }
    let mut definitions = TerrainDefinitions::default();
    for path in files {
        let skipped = definitions.skipped.len();
        definitions
            .append(&path.read(layers)?)
            .map_err(|error| invalid(format!("{path}: {error}")))?;
        for reason in &mut definitions.skipped[skipped..] {
            *reason = format!("{path}: {reason}");
        }
    }
    if definitions.categories.is_empty() {
        return Err(invalid("no common/terrain file declares a category"));
    }
    Ok(definitions)
}

pub fn read(layers: &ResolvedLayers) -> io::Result<(TerrainDefinitions, DefaultMap)> {
    Ok((read_definitions(layers)?, read_default_map(layers)?))
}

pub fn read_default_map(layers: &ResolvedLayers) -> io::Result<DefaultMap> {
    layers.retained_product("default map", 1, &[], |layers| {
        parse_default_map(&layers.read("map/default.map")?)
            .map_err(|error| invalid(format!("map/default.map: {error}")))
    }).map(|map| map.as_ref().clone())
}
