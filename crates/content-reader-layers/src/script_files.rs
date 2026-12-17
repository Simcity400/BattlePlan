
use content_reader_parser::{DiagnosticKind, DiagnosticMessage, parser::Document};
use crate::{ResolvedLayers, content::LayerPath};
use std::{borrow::Cow, fmt, io};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct ScriptPath(std::sync::Arc<LayerPath>);

impl ScriptPath {
    pub fn new(path: LayerPath) -> Self {
        Self(std::sync::Arc::new(path))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.0)
    }

    pub fn to_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }

    pub fn folder_text(&self) -> Option<&str> {
        let end = self.0.iter().rposition(|&byte| byte == b'/').unwrap_or(0);
        std::str::from_utf8(&self.0[..end]).ok()
    }

    pub fn read(&self, layers: &ResolvedLayers) -> io::Result<crate::content::Bytes> {
        layers.read_path(&self.0)
    }

    pub fn read_uncovered(&self, layers: &ResolvedLayers) -> io::Result<crate::content::Bytes> {
        layers.read_uncovered_path(&self.0)
    }
}

impl fmt::Display for ScriptPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text())
    }
}

impl fmt::Debug for ScriptPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.to_str() {
            Some(text) => fmt::Debug::fmt(text, f),
            None => write!(f, "b\"{}\"", self.0.escape_ascii()),
        }
    }
}

impl PartialEq<&str> for ScriptPath {
    fn eq(&self, other: &&str) -> bool {
        self.0.as_slice() == other.as_bytes()
    }
}

impl From<&str> for ScriptPath {
    fn from(path: &str) -> Self {
        Self::new(path.as_bytes().to_vec())
    }
}

impl AsRef<[u8]> for ScriptPath {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

pub fn paths(
    layers: &ResolvedLayers,
    folder: &str,
    filter: Option<&str>,
) -> io::Result<Vec<ScriptPath>> {
    let mut files: Vec<(LayerPath, LayerPath)> = layers
        .listed_layer_paths(folder.as_bytes())?
        .into_iter()
        .filter_map(|path| {
            let name = path.get(folder.len()..)?.to_vec();
            (!name.is_empty()
                && !name.contains(&b'/')
                && filter.is_none_or(|filter| name.ends_with(filter.as_bytes())))
            .then_some((name, path))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files.into_iter().map(|(_, path)| ScriptPath::new(path)).collect())
}

pub fn is_database_file(path: &[u8], folder: &str) -> bool {
    path.to_ascii_lowercase()
        .strip_prefix(folder.as_bytes())
        .is_some_and(|name| !name.contains(&b'/') && name.ends_with(b".txt"))
}

pub fn database_paths(layers: &ResolvedLayers, folder: &str) -> io::Result<Vec<ScriptPath>> {
    let mut paths: Vec<ScriptPath> = layers
        .paths()?
        .filter(|path| is_database_file(path, folder))
        .map(|path| ScriptPath::new(path.to_vec()))
        .collect();
    paths.sort_by(|a, b| a.0[folder.len()..].cmp(&b.0[folder.len()..]));
    Ok(paths)
}

pub fn documents<D: DiagnosticMessage>(
    layers: &ResolvedLayers,
    folder: &str,
    what: &str,
    warnings: &mut Vec<D>,
) -> io::Result<Vec<(String, Document)>> {
    let mut result = Vec::new();
    for path in paths(layers, folder, Some(".txt"))? {
        match content_reader_parser::parser::parse_unclosed(&path.read(layers)?) {
            Ok((document, repaired)) => {
                if repaired {
                    warnings.push(D::from_diagnostic((
                        DiagnosticKind::Warning,
                        format!(
                            "{path} ends inside an open block; it was closed as the game closes it."
                        ),
                    )));
                }
                result.push((path.to_string(), document));
            }
            Err(error) => warnings.push(D::from_diagnostic((
                DiagnosticKind::ParseFailure,
                format!("{what} unavailable in {path}: {error}"),
            ))),
        }
    }
    Ok(result)
}

pub fn trigger_files(
    layers: &ResolvedLayers,
    folder: &str,
) -> io::Result<Vec<ScriptPath>> {
    layers.directory_files(folder, ".txt")
}
