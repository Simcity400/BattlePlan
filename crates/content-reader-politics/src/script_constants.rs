
use std::io;

use content_reader_layers::{ResolvedLayers, script_files};
pub use content_reader_script::script_constants::*;

pub fn read(layers: &ResolvedLayers) -> io::Result<Constants> {
    let mut files = Vec::new();
    for path in script_files::paths(layers, "common/script_constants/", Some(".txt"))? {
        files.push((path.to_string(), path.read(layers)?));
    }
    Ok(parse(
        &files
            .iter()
            .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
            .collect::<Vec<_>>(),
    ))
}
