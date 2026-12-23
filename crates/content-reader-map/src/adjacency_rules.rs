use std::io;

use content_reader_layers::ResolvedLayers;
use content_reader_parser::{crt, fields::{self, block, boolean, invalid}, parser::{Item, Kind, Value}};
use content_reader_script::{key_names::KeyNamesSource, native::{self, Shape}, triggers::{self, Triggers}};
use crate::terrain::DefaultMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Contested = 0,
    Enemy = 1,
    Friend = 2,
    Neutral = 3,
}

pub const ARMY: u8 = 1;
pub const NAVY: u8 = 2;
pub const SUBMARINE: u8 = 4;
pub const TRADE: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconPlacement {
    pub province: u32,
    pub offset: [f32; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct AdjacencyRule {
    pub name: String,
    pub(crate) identity: Vec<u8>,
    pub permissions: [u8; 4],
    pub required_provinces: Vec<u32>,
    pub is_disabled: Triggers,
    pub disabled_reason: Result<Vec<u8>, String>,
    pub is_enemy: Triggers,
    pub is_friend: Triggers,
    pub is_neutral: Triggers,
    pub unsupported: Option<String>,
    pub icon: Result<Option<IconPlacement>, String>,
}

impl AdjacencyRule {
    pub fn permits(&self, verdict: Option<Verdict>, bit: u8) -> bool {
        verdict.is_some_and(|verdict| self.permissions[verdict as usize] & bit != 0)
    }
}

fn last<'a>(items: &'a [Item], key: &str) -> Option<&'a Value> {
    items
        .iter()
        .rev()
        .find(|item| item.keyword_is(key))
        .map(|item| &item.value)
}

fn permissions(value: &Value, what: &str) -> io::Result<u8> {
    let mut bits = 0x0f;
    for item in block(value, what)? {
        let bit = match item.keyword().map(|key| key.folded()).as_deref() {
            Some(b"army") => ARMY,
            Some(b"navy") => NAVY,
            Some(b"submarine") => SUBMARINE,
            Some(b"trade") => TRADE,
            _ => {
                return Err(invalid(format!(
                    "{what} has unknown permission {}",
                    item.key.as_deref().unwrap_or_default().escape_ascii()
                )));
            }
        };
        if boolean(&item.value, what)? {
            bits |= bit;
        } else {
            bits &= !bit;
        }
    }
    Ok(bits)
}

fn trigger(value: &Value, what: &str) -> io::Result<Triggers> {
    triggers::body(value).ok_or_else(|| invalid(format!("{what} is not a block")))
}

fn rule(items: &[Item]) -> AdjacencyRule {
    let identity = last(items, "name")
        .and_then(Value::read_string)
        .unwrap_or_default()
        .to_vec();
    let (name, unheld) = match std::str::from_utf8(&identity) {
        Ok(name) => (name.to_owned(), None),
        Err(_) => (
            identity.escape_ascii().to_string(),
            Some(format!(
                "its name {} is not UTF-8, which the port's text cannot hold",
                identity.escape_ascii()
            )),
        ),
    };
    let icon = icon(items, &name).map_err(|error| error.to_string());
    let read = match unheld {
        Some(why) => Err(why),
        None => read_rule(items, &name).map_err(|error| error.to_string()),
    };
    let mut rule = read.unwrap_or_else(|why| AdjacencyRule {
        name: String::new(),
        identity: Vec::new(),
        permissions: [0; 4],
        required_provinces: Vec::new(),
        is_disabled: Triggers::default(),
        disabled_reason: Ok(Vec::new()),
        is_enemy: Triggers::default(),
        is_friend: Triggers::default(),
        is_neutral: Triggers::default(),
        unsupported: Some(why),
        icon: Ok(None),
    });
    rule.name = name;
    rule.identity = identity;
    rule.icon = icon;
    rule
}

fn icon(items: &[Item], name: &str) -> io::Result<Option<IconPlacement>> {
    let what = |key: &str| format!("adjacency_rule {name:?} {key}");
    let Some(province) = last(items, "icon") else {
        return Ok(None);
    };
    let scalar = province
        .scalar()
        .ok_or_else(|| invalid(format!("{} is not a scalar", what("icon"))))?;
    let province = crt::scan_i32(scalar)
        .stored()
        .and_then(|province| u32::try_from(province).ok())
        .ok_or_else(|| invalid(format!("{} is not a province id", what("icon"))))?;
    let offset = match last(items, "offset") {
        None => [0.0; 3],
        Some(value) => {
            let what = what("offset");
            let numbers = block(value, &what)?
                .iter()
                .map(|item| {
                    if item.key.is_some() {
                        return Err(invalid(format!("{what} holds a keyed entry")));
                    }
                    fields::number(&item.value, &what)
                })
                .collect::<io::Result<Vec<f32>>>()?;
            <[f32; 3]>::try_from(numbers.as_slice())
                .map_err(|_| invalid(format!("{what} holds {} numbers, not 3", numbers.len())))?
        }
    };
    Ok(Some(IconPlacement { province, offset }))
}

fn read_rule(items: &[Item], name: &str) -> io::Result<AdjacencyRule> {
    let mut rule = AdjacencyRule {
        name: name.to_owned(),
        identity: Vec::new(),
        permissions: [0x0f; 4],
        required_provinces: Vec::new(),
        is_disabled: Triggers::default(),
        disabled_reason: Ok(Vec::new()),
        is_enemy: Triggers::default(),
        is_friend: Triggers::default(),
        is_neutral: Triggers::default(),
        unsupported: None,
        icon: Ok(None),
    };
    for item in items {
        let Some(key) = item.keyword().map(|key| key.folded()) else {
            continue;
        };
        let what = format!("adjacency_rule {name:?} {}", key.escape_ascii());
        match key.as_slice() {
            b"contested" => rule.permissions[0] = permissions(&item.value, &what)?,
            b"enemy" => rule.permissions[1] = permissions(&item.value, &what)?,
            b"friend" => rule.permissions[2] = permissions(&item.value, &what)?,
            b"neutral" => rule.permissions[3] = permissions(&item.value, &what)?,
            b"required_provinces" => {
                rule.required_provinces = fields::scalar_list(&item.value, &what)?;
            }
            b"is_disabled" => {
                let mut triggers = trigger(&item.value, &what)?;
                rule.disabled_reason = disabled_reason(&triggers, &what);
                triggers.retain(|trigger| !trigger.keyword_is("tooltip") && !trigger.keyword_is("not_tooltip"));
                rule.is_disabled = triggers;
            }
            b"is_enemy" => rule.is_enemy = trigger(&item.value, &what)?,
            b"is_friend" => rule.is_friend = trigger(&item.value, &what)?,
            b"is_neutral" => rule.is_neutral = trigger(&item.value, &what)?,
            _ => {}
        }
    }
    Ok(rule)
}

fn disabled_reason(items: &[Item], what: &str) -> Result<Vec<u8>, String> {
    let key = |name: &str| -> Result<Option<Vec<u8>>, String> {
        let Some(value) = last(items, name) else {
            return Ok(None);
        };
        value
            .read_string()
            .map(|key| Some(key.to_vec()))
            .ok_or_else(|| format!("{what} {name} is not a plain localisation key, which the port does not read"))
    };
    if let Some(key) = key("not_tooltip")? {
        return Ok(key);
    }
    Ok(match key("tooltip")? {
        Some(mut key) if !key.is_empty() => {
            key.extend_from_slice(b"_NOT");
            key
        }
        _ => Vec::new(),
    })
}

fn shape_mismatch(key: &[u8]) -> String {
    format!(
        "field {} has another shape than its reader takes, so the game reads the rest of the file out of step with this reader",
        key.escape_ascii()
    )
}

#[derive(Clone, Copy)]
enum Node {
    File,
    Rule,
    Permissions,
    DisabledTrigger,
    TriggerBody,
    BoundLocalization,
    Trigger(content_reader_script::trigger_grammar::Node),
}

enum TriggerNames<'a> {
    None,
    Lazy(&'a ResolvedLayers, KeyNamesSource<'a, ResolvedLayers>),
}

fn trigger_registry_status() -> Option<Result<(), String>> {
    let tables = engine_executable::executable_tables::current()?;
    Some(
        tables
            .registries
            .as_ref()
            .map(|_| ())
            .map_err(|withheld| withheld.to_string()),
    )
}

fn key_names_tables_status() -> Result<(), String> {
    let Some(tables) = engine_executable::executable_tables::current() else {
        return Ok(());
    };
    if let Err(withheld) = &tables.keywords {
        return Err(withheld.to_string());
    }
    if let Err(withheld) = &tables.registries {
        return Err(withheld.to_string());
    }
    let auxiliary = tables.auxiliary.as_ref().map_err(ToString::to_string)?;
    if let Some(withheld) = [
        auxiliary.category_names.as_ref().err(),
        auxiliary.stat_metadata.as_ref().err(),
        auxiliary.equipment_missions.as_ref().err(),
        auxiliary.equipment_categories.as_ref().err(),
    ]
    .into_iter()
    .flatten()
    .next()
    {
        return Err(withheld.to_string());
    }
    Ok(())
}

fn parse_inner(input: &[u8], names: TriggerNames<'_>) -> io::Result<Vec<AdjacencyRule>> {
    let lazy_names = std::cell::OnceCell::new();
    let mut key_names_error: Option<io::Error> = None;
    let mut unsettled_by_read_error = false;
    let mut shaper: Option<content_reader_script::trigger_grammar::Shaper<'_>> = None;
    let document = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::Persistent(Node::File),
        None,
        &mut |node, field| {
            let mut trigger_shape = |target: content_reader_script::trigger_grammar::Node| {
                let Some(registry) = trigger_registry_status() else {
                    return native::untraced(field);
                };
                if let Err(withheld) = registry {
                    return Shape::Unsettled(withheld);
                }
                match names {
                    TriggerNames::Lazy(layers, source) => {
                        let shaper = shaper
                            .get_or_insert_with(|| content_reader_script::trigger_grammar::Shaper::new(None));
                        if shaper.needs_names(target, field) {
                            let loaded = lazy_names.get_or_init(|| {
                                key_names_tables_status()?;
                                match source(layers) {
                                    Ok(names) => Ok(names),
                                    Err(error)
                                        if !content_reader_parser::fields::is_content_error(
                                            &error,
                                        ) =>
                                    {
                                        let reason = error.to_string();
                                        key_names_error = Some(error);
                                        Err(reason)
                                    }
                                    Err(error) => Err(error.to_string()),
                                }
                            });
                            match loaded {
                                Ok(names) => shaper.set_names(names),
                                Err(why)
                                    if key_names_error.as_ref().is_some_and(|error| {
                                        error.kind() == io::ErrorKind::Interrupted
                                    }) =>
                                {
                                    return Shape::Unsettled(why.clone());
                                }
                                Err(_) => {}
                            }
                        }
                        match shaper.shape(target, field).map(Node::Trigger) {
                            Shape::Unsettled(reason) => match lazy_names.get() {
                                Some(Err(why)) => {
                                    unsettled_by_read_error = key_names_error.is_some();
                                    Shape::Unsettled(format!("{reason} ({why})"))
                                }
                                _ => Shape::Unsettled(reason),
                            },
                            other => other,
                        }
                    }
                    TriggerNames::None => shaper
                        .get_or_insert_with(|| content_reader_script::trigger_grammar::Shaper::new(None))
                        .shape(target, field)
                        .map(Node::Trigger),
                }
            };
            match node {
                Node::File => {
                    if !field.fresh {
                        return Shape::Unsettled(
                            "the adjacency rules hold an entry without a key and value, which the game's file loop reads out of step with this reader".into(),
                        );
                    }
                    if field.keyword_is("adjacency_rule") {
                        if field.opens() {
                            Shape::Object(Node::Rule)
                        } else {
                            Shape::Unsettled(
                                "an adjacency_rule is not a block: the game reads the fields after it as the rule's, which this reader cannot follow".into(),
                            )
                        }
                    } else {
                        Shape::One
                    }
                }
                Node::Rule => {
                    if !field.fresh {
                        return Shape::Unsettled(
                            "an entry without a key, so the game reads the rest of the file out of step with this reader".into(),
                        );
                    }
                    match field.keyword().as_deref() {
                        Some(b"name" | b"icon") => {
                            if field.opens() {
                                Shape::Unsettled(shape_mismatch(&field.key.text))
                            } else {
                                Shape::One
                            }
                        }
                        Some(b"contested" | b"enemy" | b"friend" | b"neutral") => {
                            if field.opens() {
                                Shape::Object(Node::Permissions)
                            } else {
                                Shape::Unsettled(shape_mismatch(&field.key.text))
                            }
                        }
                        Some(b"required_provinces" | b"offset") => {
                            if field.opens() {
                                Shape::List
                            } else {
                                Shape::Unsettled(shape_mismatch(&field.key.text))
                            }
                        }
                        Some(b"is_disabled") => {
                            if field.opens() {
                                Shape::Object(Node::DisabledTrigger)
                            } else {
                                Shape::Unsettled(shape_mismatch(&field.key.text))
                            }
                        }
                        Some(b"is_enemy" | b"is_friend" | b"is_neutral") => {
                            if field.opens() {
                                Shape::Object(Node::TriggerBody)
                            } else {
                                Shape::Unsettled(shape_mismatch(&field.key.text))
                            }
                        }
                        _ => Shape::Skip,
                    }
                }
                Node::Permissions => {
                    if !field.fresh || field.opens() {
                        Shape::Unsettled(shape_mismatch(&field.key.text))
                    } else {
                        Shape::One
                    }
                }
                Node::DisabledTrigger => {
                    if matches!(
                        field.keyword().as_deref(),
                        Some(b"tooltip" | b"not_tooltip")
                    ) {
                        Shape::ObjectIfOpen(Node::BoundLocalization)
                    } else {
                        trigger_shape(content_reader_script::trigger_grammar::Node::Trigger)
                    }
                }
                Node::TriggerBody => trigger_shape(content_reader_script::trigger_grammar::Node::Trigger),
                Node::BoundLocalization => {
                    if field.keyword_is("localization_key") {
                        Shape::One
                    } else {
                        Shape::ObjectIfOpen(Node::BoundLocalization)
                    }
                }
                Node::Trigger(node) => trigger_shape(node),
            }
        },
    );
    if key_names_error
        .as_ref()
        .is_some_and(|error| error.kind() == io::ErrorKind::Interrupted)
    {
        return Err(key_names_error.expect("interrupted error present"));
    }
    if let Some(cause) = document.unsettled {
        if unsettled_by_read_error
            && let Some(error) = key_names_error
        {
            return Err(io::Error::new(error.kind(), cause.to_string()));
        }
        return Err(invalid(cause.to_string()));
    }
    let mut rules = Vec::new();
    for item in &document.items {
        if !item.keyword_is("adjacency_rule") {
            continue;
        }
        let Some(fields) = item.value.items() else {
            return Err(invalid(
                "an adjacency_rule is not a block: the game reads the fields after it as the rule's, which this reader cannot follow",
            ));
        };
        for field in fields {
            if (field.keyword_is("required_provinces") || field.keyword_is("offset"))
                && field
                    .value
                    .items()
                    .is_some_and(|entries| entries.iter().any(|entry| entry.kind == Kind::Open))
            {
                return Err(invalid(format!(
                    "adjacency_rule {}: {}",
                    last(fields, "name")
                        .and_then(Value::scalar)
                        .unwrap_or_default()
                        .escape_ascii(),
                    shape_mismatch(field.key.as_deref().unwrap_or_default())
                )));
            }
        }
        rules.push(rule(fields));
    }
    Ok(rules)
}

pub fn parse(input: &[u8]) -> io::Result<Vec<AdjacencyRule>> {
    parse_inner(input, TriggerNames::None)
}


pub(crate) fn map_file(map: &DefaultMap, key: &str) -> io::Result<String> {
    map.file(key).map_err(|_| {
        invalid(format!(
            "map/default.map names no {key}; the game would load none, which is not supported"
        ))
    })
}

pub fn read(layers: &ResolvedLayers, names: KeyNamesSource<'_, ResolvedLayers>) -> io::Result<Vec<AdjacencyRule>> {
    read_map(layers, &crate::terrain::read_default_map(layers)?, names)
}

pub fn read_map(layers: &ResolvedLayers, map: &DefaultMap, names: KeyNamesSource<'_, ResolvedLayers>) -> io::Result<Vec<AdjacencyRule>> {
    let path = map_file(map, "adjacency_rules")?;
    let bytes = layers
        .read(&path)
        .map_err(|error| io::Error::new(error.kind(), format!("{path}: {error}")))?;
    parse_inner(&bytes, TriggerNames::Lazy(layers, names)).map_err(|error| {
        if content_reader_parser::fields::is_content_error(&error) {
            invalid(format!("{path}: {error}"))
        } else if error.kind() == io::ErrorKind::Interrupted {
            error
        } else {
            io::Error::new(error.kind(), format!("{path}: {error}"))
        }
    })
}

pub fn find<'a>(rules: &'a [AdjacencyRule], name: &str) -> Option<&'a AdjacencyRule> {
    rules.iter().find(|rule| rule.name == name)
}
