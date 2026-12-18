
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

pub fn load_order<'a>(
    root: &str,
    filter: &str,
    paths: impl IntoIterator<Item = &'a ScriptPath>,
) -> Vec<ScriptPath> {
    load_order_paths(
        root.as_bytes(),
        filter.as_bytes(),
        paths.into_iter().map(ScriptPath::as_bytes),
    )
    .into_iter()
    .map(ScriptPath::new)
    .collect()
}

pub fn load_order_paths<'a>(
    root: &[u8],
    filter: &[u8],
    paths: impl Iterator<Item = &'a [u8]>,
) -> Vec<Vec<u8>> {
    let mut paths: Vec<&[u8]> = paths
        .filter(|path| {
            path.len() > root.len()
                && path[..root.len()].eq_ignore_ascii_case(root)
                && path.ends_with(filter)
        })
        .map(|path| &path[root.len()..])
        .collect();
    paths.sort_by(|a, b| {
        let (a, b) = (
            a.split(|byte| *byte == b'/').collect::<Vec<_>>(),
            b.split(|byte| *byte == b'/').collect::<Vec<_>>(),
        );
        for (index, (x, y)) in a.iter().zip(&b).enumerate() {
            let (x_file, y_file) = (index + 1 == a.len(), index + 1 == b.len());
            if x != y || x_file != y_file {
                return y_file.cmp(&x_file).then_with(|| x.cmp(y));
            }
        }
        a.len().cmp(&b.len())
    });
    paths
        .into_iter()
        .map(|path| [root, path].concat())
        .collect()
}
