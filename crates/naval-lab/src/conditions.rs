use content_reader_defines::defines;
use content_reader_key_names::{country_tags, scripted_triggers};
use content_reader_layers::ResolvedLayers;
use content_reader_layers::parallel;
use content_reader_layers::script_files;
use content_reader_parser::fields::invalid;
use content_reader_parser::parser::{self, Item};
use content_reader_script::scripted_trigger_grammar::{Lookup, ScriptedTriggers};
use std::collections::BTreeSet;
use std::io;
use std::sync::Arc;

const NESTING: usize = 64;

pub(crate) struct Conditions {
    dlc: BTreeSet<String>,
    triggers: ScriptedTriggers,
    pub tags: Vec<String>,
    pub ideologies: Vec<String>,
}

pub(crate) fn field<'a>(items: &'a [Item], key: &str) -> Option<&'a Item> {
    items.iter().rev().find(|item| item.keyword_is(key))
}

pub(crate) fn block(item: &Item) -> &[Item] {
    item.value.items().unwrap_or_default()
}

pub(crate) fn word(item: &Item) -> Option<String> {
    item.value.read_string().map(|text| String::from_utf8_lossy(text).into_owned())
}

pub(crate) fn words(items: &[Item]) -> impl Iterator<Item = String> + '_ {
    items.iter().filter(|item| item.key.is_none()).filter_map(word)
}

pub(crate) fn definitions(layers: &ResolvedLayers, folder: &str) -> io::Result<Vec<Item>> {
    let paths = script_files::paths(layers, folder, Some(".txt"))?;
    let files = parallel::map(&paths, |path| -> io::Result<Vec<Item>> {
        let (document, _) =
            parser::parse_unclosed(&path.read(layers)?).map_err(|error| invalid(format!("{path}: {error}")))?;
        Ok(document.items)
    });
    let mut items = Vec::new();
    for file in files {
        items.extend(file?);
    }
    Ok(items)
}

fn names_a_country(items: &[Item]) -> bool {
    items.iter().any(|item| item.keyword_is("tag") || item.keyword_is("original_tag") || names_a_country(block(item)))
}

impl Conditions {
    pub fn shared(layers: &ResolvedLayers) -> io::Result<Arc<Self>> {
        layers.retained_product("naval lab conditions", 2, b"", |layers| {
            Ok(Self {
                dlc: layers.dlc_names()?,
                triggers: scripted_triggers::read(layers, defines::read)?,
                tags: country_tags::read_definitions(layers)?
                    .into_iter()
                    .filter(|(_, held)| !held.dynamic)
                    .map(|(tag, _)| tag)
                    .collect(),
                ideologies: definitions(layers, "common/ideologies/")
                    .unwrap_or_default()
                    .iter()
                    .filter(|root| root.keyword_is("ideologies"))
                    .flat_map(block)
                    .filter_map(|held| held.key_str().ok().map(str::to_owned))
                    .collect(),
            })
        })
    }

    pub fn owns(&self, dlc: &str) -> bool {
        self.dlc.contains(dlc)
    }

    pub fn holds(&self, items: &[Item], tag: Option<&str>) -> Option<bool> {
        self.all(items, NESTING, tag)
    }

    pub fn countries(&self, items: &[Item]) -> Option<Vec<String>> {
        if !names_a_country(items) {
            return (self.holds(items, None) != Some(false)).then(Vec::new);
        }
        let able: Vec<String> =
            self.tags.iter().filter(|tag| self.holds(items, Some(tag)) != Some(false)).cloned().collect();
        match able.len() {
            0 => None,
            count if count == self.tags.len() => Some(Vec::new()),
            _ => Some(able),
        }
    }

    fn all(&self, items: &[Item], depth: usize, tag: Option<&str>) -> Option<bool> {
        let mut held = Some(true);
        for item in items {
            match self.one(item, depth, tag) {
                Some(true) => {}
                Some(false) => return Some(false),
                None => held = None,
            }
        }
        held
    }

    fn any(&self, items: &[Item], depth: usize, tag: Option<&str>) -> Option<bool> {
        let mut held = Some(false);
        for item in items {
            match self.one(item, depth, tag) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => held = None,
            }
        }
        held
    }

    fn one(&self, item: &Item, depth: usize, tag: Option<&str>) -> Option<bool> {
        let depth = depth.checked_sub(1)?;
        let key = item.keyword()?.folded();
        let yes = || parser::read_bool(item.value.scalar()?);
        match key.as_slice() {
            b"and" | b"hidden_trigger" => self.all(item.value.items()?, depth, tag),
            b"or" => self.any(item.value.items()?, depth, tag),
            b"not" => self.any(item.value.items()?, depth, tag).map(|held| !held),
            b"always" => yes(),
            b"has_dlc" => word(item).map(|name| self.dlc.contains(&name)),
            b"tag" | b"original_tag" => word(item).zip(tag).map(|(name, tag)| name.eq_ignore_ascii_case(tag)),
            _ => match self.triggers.lookup(&key) {
                Lookup::Template(template) => {
                    let held = self.all(template.body.as_deref().ok()?, depth, tag)?;
                    yes().map(|wanted| held == wanted)
                }
                Lookup::Missing => None,
            },
        }
    }
}
