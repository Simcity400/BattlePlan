use crate::history::{Library, field, script, word, words};
use content_reader_defines::defines;
use content_reader_key_names::characters::{self, AdvisorRole};
use content_reader_key_names::key_name_products::KeyNamesExt as _;
use content_reader_layers::{ResolvedLayers, parallel};
use content_reader_parser::{
    fixed5::decimal_i32,
    parser::{Item, Value},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, sync::Arc};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Admiral {
    pub token: String,
    pub name: String,
    pub portrait: Option<String>,
    pub skill: i32,
    pub attack: i32,
    pub defense: i32,
    pub maneuvering: i32,
    pub coordination: i32,
    pub traits: Vec<String>,
    pub conditions: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Official {
    pub role: AdvisorRole,
    pub portrait: Option<String>,
}

#[derive(Default)]
pub(crate) struct Roster {
    pub admirals: BTreeMap<String, Admiral>,
    pub officials: BTreeMap<String, Official>,
    pub unread: Vec<String>,
}

pub fn read(layers: &ResolvedLayers) -> io::Result<BTreeMap<String, Admiral>> {
    Ok(roster(layers)?.admirals.clone())
}

pub(crate) fn roster(layers: &ResolvedLayers) -> io::Result<Arc<Roster>> {
    layers.retained_recorded_product("naval admirals", 2, b"", |layers| {
        let names = layers.key_names(defines::read)?;
        let library = Library::shared(layers)?;
        let paths = characters::paths(layers)?;
        let files = parallel::map(&paths, |path| -> io::Result<_> {
            let bytes = path.read(layers).map_err(|error| io::Error::new(error.kind(), format!("{path}: {error}")))?;
            let (read, stop) = characters::read_file(&bytes, &names);
            let trusted = stop.as_ref().map_or(usize::MAX, |(index, _)| *index);
            let people: Vec<(Option<Admiral>, Vec<Official>)> = read
                .items
                .iter()
                .filter(|item| item.keyword_is("characters"))
                .flat_map(|item| item.value.items().unwrap_or_default())
                .take(trusted)
                .filter_map(|item| {
                    let token = String::from_utf8_lossy(item.key.as_deref()?).into_owned();
                    let (body, conditions) = allowed(&library, item.value.items()?)?;
                    Some((admiral(token.clone(), body, conditions), officials(&token, body)))
                })
                .collect();
            Ok((people, stop.map(|(_, why)| format!("{path}: {why}"))))
        });
        let mut roster = Roster::default();
        for file in files {
            let (people, unread) = file?;
            for (admiral, officials) in people {
                if let Some(admiral) = admiral {
                    roster.admirals.entry(admiral.token.clone()).or_insert(admiral);
                }
                for official in officials {
                    roster.officials.entry(official.role.idea_token.to_ascii_lowercase()).or_insert(official);
                }
            }
            roster.unread.extend(unread);
        }
        Ok(roster)
    })
}

pub(crate) fn character(library: &Library, token: String, body: &[Item]) -> Option<Admiral> {
    let (body, conditions) = allowed(library, body)?;
    admiral(token, body, conditions)
}

fn officials(token: &str, body: &[Item]) -> Vec<Official> {
    let roles = body.iter().filter(|item| item.keyword_is("advisor")).filter_map(|item| characters::advisor_role(token, item.value.items()?).ok());
    let portrait = portrait(body, ["small", "large"]);
    roles.filter(|role| !role.idea_token.is_empty()).map(|role| Official { role, portrait: portrait.clone() }).collect()
}

fn allowed<'a>(library: &Library, body: &'a [Item]) -> Option<(&'a [Item], Vec<String>)> {
    let mut conditions = Vec::new();
    let instances: Vec<&[Item]> =
        body.iter().filter(|item| item.keyword_is("instance")).filter_map(|item| item.value.items()).collect();
    let body = if instances.is_empty() {
        body
    } else {
        let (body, known) = instances.into_iter().find_map(|items| {
            let allowed = field(items, "allowed").and_then(Value::items).unwrap_or_default();
            match library.holds(allowed, &|_| None) {
                Some(false) => None,
                known => Some((items, known.is_some())),
            }
        })?;
        if !known {
            conditions.extend(field(body, "allowed").and_then(Value::items).map(script));
        }
        body
    };
    Some((body, conditions))
}

fn admiral(token: String, body: &[Item], mut conditions: Vec<String>) -> Option<Admiral> {
    let role = field(body, "navy_leader")?.items()?;
    conditions.extend(field(body, "available").and_then(Value::items).map(script));
    let mut admiral = commander(token, role);
    if let Some(name) = field(body, "name").and_then(word) {
        admiral.name = name;
    }
    admiral.portrait = portrait(body, ["large", "small"]);
    admiral.conditions.splice(0..0, conditions);
    Some(admiral)
}

pub(crate) fn commander(token: String, role: &[Item]) -> Admiral {
    let skill = |name: &str| field(role, name).and_then(Value::scalar).map_or(0, decimal_i32);
    Admiral {
        name: field(role, "name").and_then(word).unwrap_or_else(|| token.clone()),
        token,
        portrait: ["portrait_path", "picture", "gfx"].into_iter().find_map(|key| field(role, key).and_then(word)),
        skill: skill("skill"),
        attack: skill("attack_skill"),
        defense: skill("defense_skill"),
        maneuvering: skill("maneuvering_skill"),
        coordination: skill("coordination_skill"),
        traits: field(role, "traits").map(words).unwrap_or_default(),
        conditions: field(role, "visible").and_then(Value::items).map(script).into_iter().collect(),
    }
}

fn portrait(body: &[Item], sizes: [&str; 2]) -> Option<String> {
    let roles: Vec<&Item> = body
        .iter()
        .filter(|item| item.keyword_is("portraits"))
        .flat_map(|item| item.value.items().unwrap_or_default())
        .collect();
    let held = |size: &str, role: Option<&str>| {
        roles
            .iter()
            .filter(|item| role.is_none_or(|role| item.keyword_is(role)))
            .find_map(|item| field(item.value.items()?, size).and_then(word))
    };
    sizes
        .into_iter()
        .flat_map(|size| [Some("navy"), Some("army"), None].map(|role| (size, role)))
        .find_map(|(size, role)| held(size, role))
}
