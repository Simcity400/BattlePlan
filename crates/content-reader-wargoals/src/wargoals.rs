use content_reader_script::native::{self, Shape};
use crate::{
    ResolvedLayers,
    fields::invalid,
    key_names::KeyNames,
    parser::{
        self, c_string,
    },
    script_files,
    tokens::Token,
};
use std::{collections::BTreeMap, io};

#[derive(Default)]
pub struct Database {
    pub names: Vec<Vec<u8>>,
    pub notes: Vec<String>,
    gap: Option<String>,
    prefixes: Vec<(Vec<u8>, Result<String, String>)>,
    terms: Vec<Terms>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terms {
    pub annex: bool,
    pub allowed: Vec<parser::Item>,
    pub available: Vec<parser::Item>,
    pub limits: [i32; 4],
    pub cost_factors: [i64; 4],
    pub threat_factors: [i64; 4],
    pub conditions: [Vec<parser::Item>; 4],
    pub generate_base_cost: i32,
    pub generate_per_state_cost: i32,
    pub expiry_days: i32,
    pub threat: i64,
}
impl Default for Terms {
    fn default() -> Self {
        Self {
            annex: false,
            allowed: Vec::new(),
            available: Vec::new(),
            limits: [0; 4],
            cost_factors: [100_000; 4],
            threat_factors: [100_000; 4],
            conditions: Default::default(),
            generate_base_cost: 0,
            generate_per_state_cost: 0,
            expiry_days: 0,
            threat: 0,
        }
    }
}
impl Terms {
    fn read(items: &[parser::Item]) -> Self {
        let mut out = Self::default();
        for item in items {
            let Some(key) = item.keyword() else { continue };
            let key = key.folded();
            let key = key.as_slice();
            if key == b"allowed" {
                out.allowed
                    .extend_from_slice(item.value.items().unwrap_or_default());
            } else if key == b"available" {
                out.available
                    .extend_from_slice(item.value.items().unwrap_or_default());
            } else if key == b"annex" {
                out.annex = item
                    .value
                    .scalar()
                    .and_then(parser::read_bool)
                    .unwrap_or(out.annex);
            } else if key == b"threat" {
                out.threat = content_reader_script::modifiers::read_fixed5(item).unwrap_or(out.threat);
            } else if let Some(index) = [
                b"take_states".as_slice(),
                b"liberate",
                b"puppet",
                b"force_government",
            ]
            .iter()
            .position(|k| *k == key)
            {
                out.conditions[index].extend_from_slice(item.value.items().unwrap_or_default());
            } else if let Some(index) = [
                b"take_states_limit".as_slice(),
                b"liberate_limit",
                b"puppet_limit",
                b"force_government_limit",
            ]
            .iter()
            .position(|k| *k == key)
            {
                if let Some(value) = item
                    .value
                    .scalar()
                    .and_then(|v| content_reader_parser::crt::scan_i32(v).stored())
                {
                    out.limits[index] = value;
                }
            } else if let Some(index) = [
                b"take_states_cost".as_slice(),
                b"liberate_cost",
                b"puppet_cost",
                b"force_government_cost",
                b"take_states_threat_factor",
                b"liberate_threat_factor",
                b"puppet_threat_factor",
                b"force_government_threat_factor",
            ]
            .iter()
            .position(|k| *k == key)
            {
                let factor = if index < 4 {
                    &mut out.cost_factors[index]
                } else {
                    &mut out.threat_factors[index - 4]
                };
                let value = content_reader_script::modifiers::read_fixed5(item).unwrap_or(*factor);
                *factor = value
                    .wrapping_mul(1000)
                    .wrapping_div(100_000)
                    .wrapping_add(100_000);
            } else {
                let field = match key {
                    b"generate_base_cost" => &mut out.generate_base_cost,
                    b"generate_per_state_cost" => &mut out.generate_per_state_cost,
                    b"expire" => &mut out.expiry_days,
                    _ => continue,
                };
                if let Some(value) = item
                    .value
                    .scalar()
                    .and_then(|v| content_reader_parser::crt::scan_i32(v).stored())
                {
                    *field = value;
                }
            }
        }
        out
    }
}

#[derive(Default)]
pub struct Names {
    names: BTreeMap<Token, Result<String, String>>,
}

impl Names {
    pub fn prefix(&self, token: &str) -> Result<&str, String> {
        self.names
            .get(&Token::c_str(token.as_bytes()))
            .ok_or_else(|| format!("war goal type {token:?} is absent from the recorded content"))?
            .as_deref()
            .map_err(Clone::clone)
    }

    fn append(&mut self, name: &[u8], prefix: Result<String, String>) {
        let token = Token::c_str(name);
        match self.names.get(&token) {
            Some(Ok(old)) if prefix.as_ref().is_ok_and(|new| old == new) => (),
            Some(_) => {
                self.names.insert(
                    token,
                    Err(format!(
                        "war goal type {:?} has differing naming overrides in repeated definitions",
                        String::from_utf8_lossy(name)
                    )),
                );
            }
            None => {
                self.names.insert(token, prefix);
            }
        }
    }
}

impl Database {
    pub fn terms(&self, name: &[u8]) -> Result<&Terms, String> {
        self.find(name)?
            .ok_or_else(|| "war-goal definition is absent from recorded content".to_string())?;
        let mut matches = self
            .names
            .iter()
            .zip(&self.terms)
            .filter(|(n, _)| Token::c_str(n) == Token::c_str(name))
            .map(|(_, t)| t);
        let first = matches
            .next()
            .ok_or_else(|| "war-goal terms are unavailable".to_string())?;
        if matches.any(|other| other != first) {
            return Err("war-goal definition occurrence has differing terms".into());
        }
        Ok(first)
    }
    pub fn find(&self, name: &[u8]) -> Result<Option<&[u8]>, String> {
        if let Some(why) = &self.gap {
            return Err(format!("wargoal definitions uncertain: {why}"));
        }
        let token = Token::c_str(name);
        Ok(self
            .names
            .iter()
            .find(|entry| Token::c_str(entry) == token)
            .map(Vec::as_slice))
    }
}

pub fn parse(input: &[u8], names: &KeyNames) -> io::Result<Database> {
    #[derive(Clone, Copy)]
    enum Node {
        File,
        Types,
        Type,
    }
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(Node::File),
        Some(names),
        &mut |node, field| match node {
            Node::File if field.keyword_is("wargoal_types") => Shape::Object(Node::Types),
            Node::File => Shape::Skip,
            Node::Types => Shape::Object(Node::Type),
            Node::Type => match field.keyword().as_deref() {
                Some(
                    b"allowed" | b"available" | b"take_states" | b"liberate" | b"puppet"
                    | b"force_government",
                ) => Shape::Trigger,
                Some(b"instant_reward") => Shape::EffectIn(4),
                Some(
                    b"annex"
                    | b"war_name"
                    | b"expire"
                    | b"threat"
                    | b"take_states_limit"
                    | b"liberate_limit"
                    | b"puppet_limit"
                    | b"force_government_limit"
                    | b"take_states_cost"
                    | b"liberate_cost"
                    | b"puppet_cost"
                    | b"force_government_cost"
                    | b"take_states_threat_factor"
                    | b"liberate_threat_factor"
                    | b"puppet_threat_factor"
                    | b"force_government_threat_factor"
                    | b"generate_base_cost"
                    | b"generate_per_state_cost",
                ) => Shape::One,
                _ => Shape::Skip,
            },
        },
    );
    if let Some(cause) = read.unsettled {
        return Err(invalid(format!("wargoals: {cause}")));
    }
    Ok(Database {
        terms: read
            .items
            .iter()
            .filter(|item| item.keyword_is("wargoal_types"))
            .flat_map(|item| item.value.items().unwrap_or_default())
            .map(|item| Terms::read(item.value.items().unwrap_or_default()))
            .collect(),
        prefixes: read
            .items
            .iter()
            .filter(|item| item.keyword_is("wargoal_types"))
            .flat_map(|item| item.value.items().unwrap_or_default())
            .map(|item| {
                let prefix = item
                    .value
                    .items()
                    .unwrap_or_default()
                    .iter()
                    .filter(|field| field.keyword_is("war_name"))
                    .map(|field| {
                        field
                            .value
                            .read_str()
                            .map(str::to_owned)
                            .map_err(|error| error.to_string())
                    })
                    .next_back()
                    .unwrap_or_else(|| Ok(String::new()));
                (
                    c_string(item.key.as_deref().unwrap_or_default()).to_vec(),
                    prefix,
                )
            })
            .collect(),
        names: read
            .items
            .iter()
            .filter(|item| item.keyword_is("wargoal_types"))
            .flat_map(|item| item.value.items().unwrap_or_default())
            .map(|item| c_string(item.key.as_deref().unwrap_or_default()).to_vec())
            .collect(),
        notes: read.misreads.iter().map(ToString::to_string).collect(),
        gap: None,
    })
}

pub fn read(layers: &ResolvedLayers, names: content_reader_script::key_names::KeyNamesSource<'_, ResolvedLayers>) -> io::Result<Database> {
    let names = names(layers)?;
    let mut database = Database::default();
    for path in script_files::paths(layers, "common/wargoals/", Some(".txt"))? {
        match parse(&path.read(layers)?, &names) {
            Ok(parsed) => {
                database.prefixes.extend(parsed.prefixes);
                database.terms.extend(parsed.terms);
                database.names.extend(parsed.names);
                database.notes.extend(parsed.notes);
            }
            Err(why) => {
                let why = format!("Wargoals unavailable in {path}: {why}");
                database.gap.get_or_insert_with(|| why.clone());
                database.notes.push(why);
            }
        }
    }
    Ok(database)
}

pub fn read_names(layers: &ResolvedLayers, names: content_reader_script::key_names::KeyNamesSource<'_, ResolvedLayers>) -> io::Result<Names> {
    let database = read(layers, names)?;
    if let Some(why) = database.gap {
        return Err(invalid(why));
    }
    let mut names = Names::default();
    for (name, prefix) in database.prefixes {
        names.append(&name, prefix);
    }
    Ok(names)
}
