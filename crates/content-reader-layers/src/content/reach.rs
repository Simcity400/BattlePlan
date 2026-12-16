use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use content_reader_parser::parser::{self, Item};

use super::{LayerPath, ResolvedLayers, below, display, replaced_by};

struct Reached {
    path: LayerPath,
    layer: usize,
    keys: Result<BTreeSet<String>, String>,
}

#[derive(Default)]
pub struct Reach {
    files: Vec<Reached>,
    replaced: Vec<(LayerPath, usize)>,
    reasons: BTreeMap<usize, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalogue {
    whole: Option<String>,
    keys: BTreeMap<String, String>,
}

impl Catalogue {
    pub fn key(&self, key: &str) -> Result<(), String> {
        if let Some(why) = &self.whole {
            return Err(why.clone());
        }
        match self.keys.get(&key.to_ascii_lowercase()) {
            Some(why) => Err(format!("{key} is withheld: {why}")),
            None => Ok(()),
        }
    }

    pub fn whole(&self) -> Result<(), String> {
        if let Some(why) = &self.whole {
            return Err(why.clone());
        }
        match self.keys.values().next() {
            Some(why) => Err(format!("this catalogue is withheld: {why}")),
            None => Ok(()),
        }
    }

    pub fn keys(&self) -> impl Iterator<Item = (&String, &String)> {
        self.keys.iter()
    }

    pub fn is_clear(&self) -> bool {
        self.whole.is_none() && self.keys.is_empty()
    }
}

const SCRIPT: [&str; 5] = [".txt", ".gfx", ".gui", ".asset", ".lua"];

fn keys_of(path: &[u8], bytes: &[u8]) -> Result<BTreeSet<String>, String> {
    let mut keys = BTreeSet::new();
    if path.to_ascii_lowercase().ends_with(b".lua") {
        lua_keys(bytes, &mut keys);
        return Ok(keys);
    }
    let document = parser::parse(bytes).map_err(|error| format!("{} cannot be read: {error}", display(path)))?;
    fn walk(items: &[Item], depth: usize, keys: &mut BTreeSet<String>) {
        for item in items {
            if let Some(key) = item.key.as_deref() {
                keys.insert(String::from_utf8_lossy(key).to_ascii_lowercase());
                if matches!(key.to_ascii_lowercase().as_slice(), b"name" | b"id" | b"token")
                    && let Some(value) = item.value.scalar()
                {
                    keys.insert(String::from_utf8_lossy(parser::read_string(value)).to_ascii_lowercase());
                }
            }
            if depth < 4
                && let Some(children) = item.value.items()
            {
                walk(children, depth + 1, keys);
            }
        }
    }
    walk(&document.items, 1, &mut keys);
    Ok(keys)
}

fn lua_keys(bytes: &[u8], keys: &mut BTreeSet<String>) {
    let mut at = 0;
    while at < bytes.len() {
        if !(bytes[at].is_ascii_alphabetic() || bytes[at] == b'_') {
            at += 1;
            continue;
        }
        let start = at;
        while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
            at += 1;
        }
        let word = &bytes[start..at];
        let mut next = at;
        while next < bytes.len() && bytes[next].is_ascii_whitespace() {
            next += 1;
        }
        if bytes.get(next) == Some(&b'=') && bytes.get(next + 1) != Some(&b'=') {
            keys.insert(String::from_utf8_lossy(word).to_ascii_lowercase());
        }
    }
}

impl Reach {
    fn build(layers: &ResolvedLayers) -> Self {
        let mut reach = Reach::default();
        for (index, layer) in layers.layers.iter().enumerate() {
            let Some(why) = layers.unproven_layer(index) else { continue };
            let name = layer.display_name().unwrap_or(&layer.id).to_owned();
            reach.reasons.insert(index, format!("{name} could change it, and {why}"));
            for replaced in &layer.replace_paths {
                reach.replaced.push((replaced.to_ascii_lowercase(), index));
            }
            for path in layer.listed_keys().map(<[u8]>::to_vec).collect::<Vec<_>>() {
                let lower = path.to_ascii_lowercase();
                let keys = if SCRIPT.iter().any(|suffix| lower.ends_with(suffix.as_bytes())) && layer.unproven_fact(&path).is_some() {
                    layers
                        .read_unproven(index, &path)
                        .map_err(|error| format!("{} cannot be read: {error}", display(&path)))
                        .and_then(|bytes| keys_of(&path, &bytes))
                } else {
                    Ok(BTreeSet::new())
                };
                reach.files.push(Reached { path: lower, layer: index, keys });
            }
        }
        reach
    }

    pub fn is_empty(&self) -> bool {
        self.reasons.is_empty()
    }

    pub fn path_layer(&self, path: &[u8]) -> Option<(usize, &str)> {
        if self.is_empty() {
            return None;
        }
        let lower = path.to_ascii_lowercase();
        let layer = self
            .files
            .iter()
            .find(|file| file.path == lower)
            .map(|file| file.layer)
            .or_else(|| self.replaced.iter().find(|(root, _)| replaced_by(&lower, root)).map(|(_, layer)| *layer))?;
        Some((layer, self.reasons.get(&layer)?.as_str()))
    }

    pub fn path(&self, path: &[u8]) -> Option<&str> {
        if self.is_empty() {
            return None;
        }
        let lower = path.to_ascii_lowercase();
        let layer = self
            .files
            .iter()
            .find(|file| file.path == lower)
            .map(|file| file.layer)
            .or_else(|| self.replaced.iter().find(|(root, _)| replaced_by(&lower, root)).map(|(_, layer)| *layer))?;
        self.reasons.get(&layer).map(String::as_str)
    }

    pub fn catalogue(&self, folders: &[&str]) -> Catalogue {
        let mut catalogue = Catalogue::default();
        if self.is_empty() {
            return catalogue;
        }
        let under = |path: &[u8]| folders.iter().any(|folder| below(path, folder.trim_end_matches('/').as_bytes()));
        let covers = |root: &[u8]| folders.iter().any(|folder| {
            let folder = folder.trim_end_matches('/').as_bytes();
            below(folder, root) || below(root, folder)
        });
        if let Some((_, layer)) = self.replaced.iter().find(|(root, _)| covers(root)) {
            catalogue.whole = Some(format!("the whole catalogue is withheld: {}", self.reasons[layer]));
            return catalogue;
        }
        for file in self.files.iter().filter(|file| under(&file.path)) {
            let why = &self.reasons[&file.layer];
            match &file.keys {
                Ok(keys) => {
                    for key in keys {
                        catalogue.keys.entry(key.clone()).or_insert_with(|| why.clone());
                    }
                }
                Err(unreadable) => {
                    catalogue.whole = Some(format!("the whole catalogue is withheld: {unreadable}, and {why}"));
                    return catalogue;
                }
            }
        }
        catalogue
    }
}

impl ResolvedLayers {
    pub fn unproven_reach(&self) -> Arc<Reach> {
        let held = self.derived::<OnceLock<Arc<Reach>>>();
        Arc::clone(held.get_or_init(|| Arc::new(Reach::build(self))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_keys_lua_defines_and_unreadable_files_are_told_apart() {
        let keys = keys_of(b"common/scripted_effects/a.txt", b"my_effect = { add_stability = 0.1 } other = { name = \"GFX_x\" }").unwrap();
        assert!(keys.contains("my_effect") && keys.contains("other") && keys.contains("gfx_x"), "{keys:?}");
        let mut defines = BTreeSet::new();
        lua_keys(b"NDefines.NMilitary.MAX_ARMY_EXPERIENCE = 600\nif a == b then end", &mut defines);
        assert!(defines.contains("max_army_experience") && !defines.contains("a"), "{defines:?}");
    }
}
