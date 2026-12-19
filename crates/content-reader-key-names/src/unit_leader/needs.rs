
use std::{collections::BTreeMap, io};

use super::sub_units::sub_unit_files;
use content_reader_layers::ResolvedLayers;
use crate::equipment::Database;
use content_reader_parser::{fixed5::authored_fixed5, parser::{self, Document, Value, fold_token}};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubUnitNeeds {
    pub needs: BTreeMap<String, Vec<(String, i64)>>,
    pub dropped: Vec<String>,
}

/// A battalion whose own equipment or transport identifies this type.
#[derive(Clone, Debug)]
pub struct Counter {
    pub unit: String,
    pub sprite: String,
}

pub fn counter_sprites<'a>(unit: &'a str, sprite: &'a str) -> impl Iterator<Item = String> + 'a {
    let fallback = (!sprite.is_empty() && !sprite.eq_ignore_ascii_case(unit)).then_some(sprite);
    std::iter::once(unit).chain(fallback).map(|name| format!("GFX_unit_{name}_icon_medium"))
}

#[derive(Default)]
pub struct DesignerNeeds {
    pub requirements: SubUnitNeeds,
    counters: BTreeMap<String, Vec<Counter>>,
}

struct Authored {
    key: String,
    need: Vec<(String, i64)>,
    sprite: String,
    transport: Option<String>,
}

impl DesignerNeeds {
    pub fn read(layers: &ResolvedLayers, database: &Database) -> io::Result<Self> {
        if let Some(why) = crate::equipment_facts::unproven_unit_definitions(layers) {
            return Err(invalid(why));
        }
        let paths = sub_unit_files(layers)?;
        let parsed: Vec<io::Result<_>> = content_reader_layers::parallel::map(&paths, |path| {
            let shown = path.text().into_owned();
            let document = parser::parse(&path.read(layers)?)
                .map_err(|error| invalid(format!("{shown}: {error}")))?;
            Ok((shown, document))
        });
        let documents = parsed.into_iter().collect::<io::Result<Vec<_>>>()?;
        Self::from_documents(&documents, |name| archetype(database, name))
    }

    pub fn from_documents(documents: &[(String, Document)], archetype: impl Fn(&str) -> Option<io::Result<String>>) -> io::Result<Self> {
        let mut authored = BTreeMap::<String, Authored>::new();
        for (shown, document) in documents {
            for root in document.items.iter().filter(|root| root.keyword_is("sub_units")) {
                for item in root.value.items().unwrap_or_default() {
                    let (Some(key), Some(fields)) = (item.key.as_deref(), item.value.items()) else {
                        continue;
                    };
                    let spelling = text(key).map_err(|error| invalid(format!("{shown}: {error}")))?;
                    let mut need = Vec::new();
                    for field in fields.iter().filter(|field| field.keyword_is("need")) {
                        need.extend(entries(&field.value).map_err(|error| invalid(format!("{shown}: {error}")))?);
                    }
                    let identity = fold_token(spelling);
                    let key = authored.get(&identity).map_or_else(|| spelling.to_owned(), |previous| previous.key.clone());
                    let scalar = |name: &str| fields.iter().rev().find(|field| field.keyword_is(name)).and_then(|field| field.value.scalar_str()).map(str::to_owned);
                    authored.insert(identity, Authored {
                        key,
                        need,
                        sprite: scalar("sprite").unwrap_or_default(),
                        transport: scalar("transport"),
                    });
                }
            }
        }
        let mut out = Self::default();
        for (identity, unit) in authored {
            let needs = canonical(&unit.key, &unit.need, &archetype, &mut out.requirements.dropped)?;
            // Shared supplies do not identify a battalion. For a mixed loadout
            // only the explicitly assigned transport can represent the unit.
            let kind = match needs.as_slice() {
                [(name, amount)] if *amount > 0 && unit.need.len() == 1 => Some(name.as_str()),
                _ => unit.transport.as_deref().filter(|key| needs.iter().any(|(name, n)| name.eq_ignore_ascii_case(key) && *n > 0)),
            };
            if let Some(kind) = kind {
                let counter = Counter { unit: unit.key, sprite: unit.sprite };
                out.counters.entry(fold_token(kind)).or_default().push(counter);
            }
            out.requirements.needs.insert(identity, needs);
        }
        Ok(out)
    }

    pub fn counters_for(&self, key: &str) -> &[Counter] {
        self.counters.get(&fold_token(key)).map_or(&[], Vec::as_slice)
    }
}

impl SubUnitNeeds {
    pub fn read(layers: &ResolvedLayers, database: &Database) -> io::Result<Self> {
        DesignerNeeds::read(layers, database).map(|read| read.requirements)
    }

    pub fn from_documents(documents: &[(String, Document)], archetype: impl Fn(&str) -> Option<io::Result<String>>) -> io::Result<Self> {
        DesignerNeeds::from_documents(documents, archetype).map(|read| read.requirements)
    }

    pub fn get(&self, key: &str) -> Option<&[(String, i64)]> {
        self.needs.get(&fold_token(key)).map(Vec::as_slice)
    }
}

pub fn entries(value: &Value) -> io::Result<Vec<(String, i64)>> {
    let items = value.items().ok_or_else(|| invalid("model content field is not a block"))?;
    let mut out = Vec::with_capacity(items.len());
    for need in items {
        let name = need.key.as_deref().ok_or_else(|| invalid("unkeyed subunit equipment requirement"))?;
        let amount = need.value.scalar_str().ok_or_else(|| invalid("model content field is not a UTF8 scalar"))?;
        out.push((text(name)?.to_owned(), authored_fixed5(amount.as_bytes())?));
    }
    Ok(out)
}

pub fn canonical(key: &str, need: &[(String, i64)], archetype: &impl Fn(&str) -> Option<io::Result<String>>, dropped: &mut Vec<String>) -> io::Result<Vec<(String, i64)>> {
    let mut out = Vec::<(String, i64)>::new();
    for (name, amount) in need {
        let Some(archetype) = archetype(name) else {
            dropped.push(format!("sub-unit {key} needs {name}, which is no equipment"));
            continue;
        };
        let archetype = archetype?;
        match out.iter_mut().find(|(held, _)| *held == archetype) {
            Some((_, value)) => *value = *amount,
            None => out.push((archetype, *amount)),
        }
    }
    Ok(out)
}

pub fn archetype(database: &Database, name: &str) -> Option<io::Result<String>> {
    let equipment = database.named(name)?;
    Some(
        equipment
            .archetype
            .ok_or_else(|| invalid(format!("equipment {name} has no archetype in the content")))
            .and_then(|at| named(database, at)),
    )
}

fn named(database: &Database, at: usize) -> io::Result<String> {
    let equipment = &database.equipment[at];
    equipment
        .name_str()
        .map(str::to_owned)
        .map_err(|refused| invalid(format!("equipment {} cannot be named: {refused}", String::from_utf8_lossy(&equipment.name))))
}

fn text(bytes: &[u8]) -> io::Result<&str> {
    std::str::from_utf8(bytes).map_err(|_| invalid("non-UTF8 authored model key"))
}

use content_reader_parser::fields::invalid;
