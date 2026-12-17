use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use content_reader_parser::parser::{self, Item};

use super::{LayerPath, ResolvedLayers, below, display, fact_class, replaced_by};

struct Reached {
    path: LayerPath,
    layer: usize,
    keys: Result<BTreeSet<String>, String>,
}

#[derive(Default)]
pub struct Reach {
    files: Vec<Reached>,
    replaced: Vec<(LayerPath, usize)>,
    hidden: Vec<(LayerPath, usize)>,
    uncarried: Vec<(LayerPath, usize)>,
    uncopied: Vec<(LayerPath, usize, String)>,
    uncopied_roots: Vec<(LayerPath, usize, String)>,
    copies: Vec<(usize, usize, LayerPath)>,
    carried: BTreeMap<LayerPath, usize>,
    reasons: BTreeMap<usize, String>,
}

pub enum TextMiss<'a> {
    File { path: &'a [u8], layer: usize, why: &'a str },
    Folder { why: &'a str },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalogue {
    whole: Option<String>,
    keys: BTreeMap<String, String>,
    misses: Option<String>,
}

impl Catalogue {
    #[cfg(any(test, feature = "test-support"))]
    pub fn withholding<'a>(keys: impl IntoIterator<Item = &'a str>, why: &str) -> Self {
        Self { whole: None, keys: keys.into_iter().map(|key| (key.to_ascii_lowercase(), why.to_owned())).collect(), misses: None }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn missing(why: &str) -> Self {
        Self { misses: Some(why.to_owned()), ..Self::default() }
    }

    pub fn key(&self, key: &str) -> Result<(), String> {
        if let Some(why) = &self.whole {
            return Err(why.clone());
        }
        match self.keys.get(&key.to_ascii_lowercase()) {
            Some(why) => Err(format!("{key} is withheld: {why}")),
            None => Ok(()),
        }
    }

    pub fn miss(&self) -> Result<(), String> {
        match self.whole.as_ref().or(self.misses.as_ref()) {
            Some(why) => Err(why.clone()),
            None => Ok(()),
        }
    }

    pub fn whole(&self) -> Result<(), String> {
        self.miss()?;
        match self.keys.values().next() {
            Some(why) => Err(format!("this catalogue is withheld: {why}")),
            None => Ok(()),
        }
    }

    pub fn keys(&self) -> impl Iterator<Item = (&String, &String)> {
        self.keys.iter()
    }

    pub fn is_clear(&self) -> bool {
        self.whole.is_none() && self.keys.is_empty() && self.misses.is_none()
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
                if matches!(key.to_ascii_lowercase().as_slice(), b"name" | b"id" | b"token" | b"alias") {
                    let listed = item.value.items().into_iter().flatten().filter(|entry| entry.key.is_none()).filter_map(|entry| entry.value.scalar());
                    for value in item.value.scalar().into_iter().chain(listed) {
                        keys.insert(String::from_utf8_lossy(parser::read_string(value)).to_ascii_lowercase());
                    }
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

fn script(path: &[u8]) -> bool {
    SCRIPT.iter().any(|suffix| path.ends_with(suffix.as_bytes()))
}

fn text(path: &[u8]) -> bool {
    below(path, b"localisation") && path.ends_with(b".yml")
}

impl Reach {
    fn build(layers: &ResolvedLayers) -> Self {
        let mut reach = Reach::default();
        if (0..layers.layers.len()).all(|index| layers.unproven_layer(index).is_none()) {
            return reach;
        }
        let mut listed_at: BTreeMap<LayerPath, Vec<(usize, LayerPath)>> = BTreeMap::new();
        for (index, layer) in layers.layers.iter().enumerate() {
            if layers.unproven_layer(index).is_none() {
                for path in layer.listed_keys().filter(|path| {
                    let lower = path.to_ascii_lowercase();
                    script(&lower) || text(&lower)
                }) {
                    listed_at.entry(path.to_ascii_lowercase()).or_default().push((index, path.to_vec()));
                }
            }
        }
        for (index, layer) in layers.layers.iter().enumerate() {
            let Some(why) = layers.unproven_layer(index) else { continue };
            let after_packing = why == super::UNPROVEN_AFTER_PACKING;
            let name = layer.display_name().unwrap_or(&layer.id).to_owned();
            reach.reasons.insert(index, format!("{name} could change it, and {why}"));
            for replaced in &layer.replace_paths {
                let root = replaced.to_ascii_lowercase();
                let mut listed = false;
                let mut texts = false;
                for (below, lower) in layers.layers[..index].iter().enumerate() {
                    for original in lower.listed_keys() {
                        let path = original.to_ascii_lowercase();
                        if replaced_by(&path, &root) && !super::facts::is_art(&path) {
                            listed = true;
                            if script(&path) {
                                reach.hidden.push((path, index));
                            } else if text(&path) {
                                texts = true;
                                reach.copies.push((index, below, original.to_vec()));
                            }
                        }
                    }
                }
                if after_packing && !texts && below(&root, b"localisation") {
                    reach.uncopied_roots.push((root.clone(), index, format!("{name} replaced {}, and what it hid is not recorded: {why}", display(&root))));
                }
                let records_definitions = SCRIPT.iter().any(|suffix| fact_class(&[root.as_slice(), b"/definitions", suffix.as_bytes()].concat()));
                if !listed && records_definitions {
                    reach.uncarried.push((root.clone(), index));
                }
                reach.replaced.push((root, index));
            }
            for path in layer.listed_keys().map(<[u8]>::to_vec).collect::<Vec<_>>() {
                let lower = path.to_ascii_lowercase();
                let tracked = (script(&lower) || text(&lower)) && layer.unproven_fact(&path).is_some();
                let replaced: Vec<&(usize, LayerPath)> = if tracked { listed_at.get(&lower).into_iter().flatten().filter(|(below, _)| *below < index).collect() } else { Vec::new() };
                if tracked && after_packing && replaced.is_empty() {
                    reach.uncopied.push((lower.clone(), index, format!("{name} replaced {}, and what it dropped is not recorded: {why}", display(&lower))));
                }
                if text(&lower) {
                    reach.copies.extend(replaced.iter().map(|(below, path)| (index, *below, path.clone())));
                }
                let keys = if tracked && script(&lower) {
                    let replaced = replaced.into_iter();
                    std::iter::once((index, path)).chain(replaced.cloned()).try_fold(BTreeSet::new(), |mut keys, (at, path)| {
                        let bytes = ResolvedLayers::read_in(&layers.layers[at], &path).map_err(|error| format!("{} cannot be read: {error}", display(&path)))?;
                        keys.extend(keys_of(&path, &bytes)?);
                        Ok::<_, String>(keys)
                    })
                } else {
                    Ok(BTreeSet::new())
                };
                reach.carried.insert(lower.clone(), index);
                reach.files.push(Reached { path: lower, layer: index, keys });
            }
        }
        reach
    }

    pub fn is_empty(&self) -> bool {
        self.reasons.is_empty()
    }

    pub fn text_copies(&self) -> &[(usize, usize, LayerPath)] {
        &self.copies
    }

    pub fn text_misses(&self) -> impl Iterator<Item = TextMiss<'_>> {
        let files = self.uncopied.iter().filter(|(path, _, _)| text(path)).map(|(path, layer, why)| TextMiss::File { path, layer: *layer, why });
        let roots = self.uncopied_roots.iter().map(|(_, _, why)| TextMiss::Folder { why });
        files.chain(roots)
    }

    pub fn answer(&self, path: &[u8]) -> Option<(usize, &str)> {
        if self.is_empty() {
            return None;
        }
        let lower = path.to_ascii_lowercase();
        let carried = self.carried.get(&lower).copied();
        let replaced = self.replaced.iter().filter(|(root, _)| replaced_by(&lower, root)).map(|(_, layer)| *layer).max();
        let layer = carried.max(replaced)?;
        Some((layer, self.reasons.get(&layer)?.as_str()))
    }

    pub fn catalogue(&self, folders: &[&str]) -> Catalogue {
        let mut catalogue = Catalogue::default();
        if self.is_empty() {
            return catalogue;
        }
        let under = |path: &[u8]| {
            folders.iter().any(|folder| match folder.strip_suffix("/*") {
                Some(direct) => replaced_by(path, direct.as_bytes()),
                None => below(path, folder.trim_end_matches('/').as_bytes()),
            })
        };
        let covers = |root: &[u8]| {
            folders.iter().any(|folder| match folder.strip_suffix("/*") {
                Some(direct) => root == direct.as_bytes(),
                None => below(root, folder.trim_end_matches('/').as_bytes()),
            })
        };
        if let Some((root, layer)) = self.uncarried.iter().find(|(root, _)| covers(root)) {
            catalogue.whole = Some(format!("the whole catalogue is withheld: it replaces {}, whose earlier files the recording does not carry, and {}", display(root), self.reasons[layer]));
            return catalogue;
        }
        catalogue.misses = self.uncopied.iter().find(|(path, _, _)| under(path)).map(|(_, _, why)| why.clone());
        if let Some((path, layer)) = self.hidden.iter().find(|(path, _)| under(path)) {
            catalogue.whole = Some(format!("the whole catalogue is withheld: it replaces the folder holding {}, and {}", display(path), self.reasons[layer]));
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
        let aliases = keys_of(b"common/units/equipment/a.txt", b"equipments = { other = { alias = one_alias } more = { alias = { two_alias three_alias } } }").unwrap();
        assert!(["one_alias", "two_alias", "three_alias"].iter().all(|alias| aliases.contains(*alias)), "an alias a definition registers is a key it defines: {aliases:?}");
        let mut defines = BTreeSet::new();
        lua_keys(b"NDefines.NMilitary.MAX_ARMY_EXPERIENCE = 600\nif a == b then end", &mut defines);
        assert!(defines.contains("max_army_experience") && !defines.contains("a"), "{defines:?}");
    }

    #[test]
    fn a_replaced_folder_withholds_a_catalogue_only_where_it_hides_definitions() {
        use super::super::{LayerRole, fixtures::folder_of};
        let root = std::env::temp_dir().join(format!("hoi4_reach_replaced_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let unproven = replay_identity::Loaded {
            unproven: replay_identity::Roster { dlc: Vec::new(), mods: vec!["utility".into()] },
            ..Default::default()
        };
        let stack = |replaced: &str| {
            let mut vanilla = folder_of("vanilla", &root.join("vanilla"), &[
                ("interface/base.gfx", b"spriteTypes = { spriteType = { name = \"GFX_base\" } }"),
                ("gfx/loadingscreens/load_1.dds", b"art"),
                ("interface/icons/icon.dds", b"art"),
            ]);
            vanilla.role = LayerRole::Vanilla;
            let mut utility = folder_of("utility", &root.join(replaced.replace('/', "_")), &[("gfx/loadingscreens/load_2.dds", b"art")]);
            utility.role = LayerRole::Mod;
            utility.replace_paths = vec![replaced.as_bytes().to_vec()];
            ResolvedLayers::from_test_layers(vec![vanilla, utility]).unwrap().as_loaded(&unproven).unwrap()
        };
        let sprites = ["interface", "gfx"];
        let screens = stack("gfx/loadingscreens");
        assert!(screens.unproven_reach().catalogue(&sprites).is_clear(), "replacing loading screens hides no sprite definition");
        assert!(screens.unproven_reach().answer(b"gfx/loadingscreens/load_1.dds").is_some(), "the art it replaces is still withheld");
        let ideas = stack("common/ideas");
        let unknown = ideas.unproven_reach().catalogue(&["common/ideas"]).key("base_idea").unwrap_err();
        assert!(unknown.contains("does not carry") && unknown.contains("utility could change it"), "a replaced folder whose earlier files a pack left out withholds its catalogue: {unknown}");
        let icons = stack("interface/icons");
        assert!(icons.layers[0].listed_keys().any(|path| path == b"interface/icons/icon.dds"), "the installed art is listed beneath the replaced folder");
        let unknown = icons.unproven_reach().catalogue(&sprites).key("GFX_base").unwrap_err();
        assert!(unknown.contains("does not carry"), "installed art is no evidence that the folder's definitions were carried: {unknown}");
        let mut vanilla = folder_of("vanilla", &root.join("copied_vanilla"), &[("common/ideas/ger.txt", b"ideas = { country = { kept = { } dropped = { } } }")]);
        vanilla.role = LayerRole::Vanilla;
        let mut utility = folder_of("utility", &root.join("copied_utility"), &[("common/ideas/ger.txt", b"ideas = { country = { kept = { } } }")]);
        utility.role = LayerRole::Mod;
        let copied = ResolvedLayers::from_test_layers(vec![vanilla, utility]).unwrap().as_loaded(&unproven).unwrap();
        let dropped = copied.unproven_reach().catalogue(&["common/ideas"]).key("dropped").unwrap_err();
        assert!(dropped.contains("utility could change it"), "a key the base file defines and the mod's copy of that file drops is withheld too: {dropped}");
        let units = ["common/units/*"];
        let equipment = stack("common/units/equipment");
        assert!(equipment.unproven_reach().catalogue(&units).is_clear(), "a catalogue of direct files ignores a folder replaced beneath it");
        let interface = stack("interface");
        let whole = interface.unproven_reach().catalogue(&sprites).key("GFX_base").unwrap_err();
        assert!(whole.contains("interface/base.gfx") && whole.contains("utility could change it"), "{whole}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
