use content_reader_key_names::key_name_products::KeyNamesExt as _;

use content_reader_layers::ResolvedLayers;
use content_reader_script::{key_names::KeyNames, modifiers, native::{self, Shape}};
use content_reader_parser::{fixed5::script_fixed5, parser::{self, Item}};
use std::{collections::{BTreeMap, BTreeSet}, io};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dynamic {
    pub name: String,
    pub modifiers: modifiers::Modifiers,
    pub scoped_modifiers: Vec<(String, Vec<u8>)>,
    pub scripted: Vec<String>,
    pub icon: Vec<u8>,
    pub unsupported_keys: BTreeSet<String>,
    pub literal_candidates: BTreeSet<String>,
}

impl Dynamic {
    pub fn check_description(
        &self,
        mut recorded: impl FnMut(&[u8]) -> Result<bool, String>,
    ) -> Result<(), String> {
        let mut unverified = self.unsupported_keys.clone();
        let mut recording_gap = None;
        for key in &self.literal_candidates {
            let key = key.as_bytes();
            let verified = recorded(key).unwrap_or_else(|why| {
                recording_gap.get_or_insert(why);
                false
            });
            if !verified {
                unverified.insert(key.escape_ascii().to_string());
            }
        }
        if unverified.is_empty() {
            return Ok(());
        }
        let keys: Vec<_> = unverified.iter().map(String::as_str).collect();
        let mut reason = format!(
            "dynamic modifier {}: modifier registry does not verify {}",
            self.name,
            keys.join(", "),
        );
        if let Some(gap) = recording_gap {
            reason.push_str(&format!(" ({gap})"));
        }
        Err(reason)
    }
}

#[derive(Default)]
pub struct Database {
    pub definitions: BTreeMap<String, Dynamic>,
    pub notes: Vec<String>,
    refused: BTreeMap<String, String>,
    gap: Option<String>,
}

impl Database {
    pub fn find(&self, name: &str) -> Result<Option<&Dynamic>, String> {
        let name = parser::text(parser::c_string(name.as_bytes())).map_err(|e| e.to_string())?;
        if let Some(reason) = self.refused.get(name) {
            return Err(reason.clone());
        }
        if let Some(found) = self.definitions.get(name) {
            return Ok(Some(found));
        }
        match &self.gap {
            Some(reason) => Err(format!("dynamic modifier {name}: {reason}")),
            None => Ok(None),
        }
    }
}

#[derive(Clone, Copy)]
enum Node {
    File,
    Dynamic,
    Modifier(modifiers::Node),
}

fn constant(text: &[u8]) -> bool {
    parser::c_string(text)
        .iter()
        .all(|byte| b"-+0123456789.".contains(byte))
}

fn native_literal(text: &[u8]) -> bool {
    script_fixed5(text).is_some()
        || parser::c_string(text)
            .iter()
            .all(|byte| byte.is_ascii_whitespace() || b"-+0123456789.".contains(byte))
}

pub fn parse(input: &[u8], names: &KeyNames) -> io::Result<Vec<Dynamic>> {
    parse_with_notes(input, names).map(|(definitions, _)| definitions)
}

fn parse_with_notes(input: &[u8], names: &KeyNames) -> io::Result<(Vec<Dynamic>, Vec<String>)> {
    let registry = |key: &[u8]| modifiers::registered(key, Some(names));
    let mut undecided = Vec::new();
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(Node::File),
        Some(names),
        &mut |node, field| match node {
            Node::File => Shape::Object(Node::Dynamic),
            Node::Dynamic => match field.keyword().as_deref() {
                Some(b"icon" | b"attacker_modifier") => Shape::One,
                Some(b"enable" | b"remove_trigger") => Shape::Trigger,
                Some(b"custom_modifier_tooltip" | b"hidden_modifier" | b"added_modifier") => {
                    modifiers::shape(modifiers::Node::Modifier, field, &registry, &mut undecided)
                        .map(Node::Modifier)
                }
                _ if constant(field.value.c_str()) => {
                    modifiers::shape(modifiers::Node::Modifier, field, &registry, &mut undecided)
                        .map(Node::Modifier)
                }
                _ if field.keyword().is_none() => Shape::Skip,
                _ => match registry(&field.key.text) {
                    Some(true) => Shape::One,
                    Some(false) => Shape::Skip,
                    None if !field.skips_block() && !field.opens() => Shape::Skip,
                    None => Shape::Unsettled(format!(
                        "dynamic modifier {}: modifier token registry unavailable",
                        String::from_utf8_lossy(&field.key.text)
                    )),
                },
            },
            Node::Modifier(node) => {
                modifiers::shape(node, field, &registry, &mut undecided).map(Node::Modifier)
            }
        },
    );
    if let Some(error) = read.unsettled {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            error.to_string(),
        ));
    }
    if let Some(error) = undecided.first() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            error.to_string(),
        ));
    }
    let notes = read.misreads.iter().map(ToString::to_string).collect();
    let definitions = read
        .items
        .iter()
        .map(|item| definition(item, names))
        .collect::<io::Result<_>>()?;
    Ok((definitions, notes))
}

fn definition(item: &Item, names: &KeyNames) -> io::Result<Dynamic> {
    let invalid = |error: String| io::Error::new(io::ErrorKind::InvalidData, error);
    let name = parser::text(parser::c_string(item.key.as_deref().unwrap_or_default()))
        .map_err(|e| invalid(e.to_string()))?
        .to_owned();
    let mut result = Dynamic {
        name,
        ..Dynamic::default()
    };
    for field in item.value.items().unwrap_or_default() {
        match field.keyword().map(|key| key.folded()).as_deref() {
            Some(b"icon") => {
                result.icon = parser::c_string(field.value.scalar().unwrap_or_default()).to_vec();
            }
            Some(b"attacker_modifier" | b"enable" | b"remove_trigger") => {}
            Some(b"custom_modifier_tooltip" | b"hidden_modifier" | b"added_modifier") => {
                result.modifiers.read(field)
            }
            _ => {
                let Some(value) = field.value.scalar() else {
                    continue;
                };
                let literal = constant(value);
                if field.keyword().is_none() && !(literal && field.key_quoted) {
                    continue;
                }
                let key = field.key.as_deref().unwrap_or_default();
                if literal && parser::text(key).is_ok() {
                    result.modifiers.read(field);
                    continue;
                }
                match modifiers::registered(key, Some(names)) {
                    Some(true) => {
                        if let Ok(key) = field.key_str() {
                            result.scoped_modifiers.push((
                                key.to_ascii_lowercase(),
                                parser::c_string(value).to_vec(),
                            ));
                        } else {
                            result.unsupported_keys.insert(key.escape_ascii().to_string());
                        }
                    }
                    Some(false) if field.keyword_is("name") || field.keyword_is("data") => {}
                    _ => {
                        result.unsupported_keys.insert(key.escape_ascii().to_string());
                    }
                }
            }
        }
    }
    verify_values(
        &mut result.modifiers,
        names,
        &mut result.unsupported_keys,
        &mut result.literal_candidates,
    );
    if let Some(error) = result.modifiers.unheld.cause() {
        return Err(invalid(format!(
            "dynamic modifier {}: {error}",
            result.name
        )));
    }
    Ok(result)
}

fn verify_values(
    block: &mut modifiers::Modifiers,
    names: &KeyNames,
    unsupported: &mut BTreeSet<String>,
    candidates: &mut BTreeSet<String>,
) {
    block.retain_values(|value, scalar| {
        let registered = modifiers::registered(value.name.as_bytes(), Some(names));
        if !scalar {
            return registered != Some(false);
        }
        match registered {
            Some(true) => true,
            None if native_literal(value.text.as_bytes()) => {
                candidates.insert(value.key.clone());
                true
            }
            _ => {
                unsupported.insert(value.key.as_bytes().escape_ascii().to_string());
                false
            }
        }
    });
    for child in &mut block.children {
        verify_values(child, names, unsupported, candidates);
    }
}

fn scripted(input: &[u8]) -> BTreeMap<String, Vec<String>> {
    const OTHERS: [&[u8]; 9] = [
        b"icon", b"attacker_modifier", b"enable", b"remove_trigger", b"custom_modifier_tooltip", b"hidden_modifier", b"added_modifier", b"name", b"data",
    ];
    let Ok((document, _)) = parser::parse_unclosed(input) else { return BTreeMap::new() };
    let keys = |item: &Item| -> Vec<String> {
        let fields = item.value.items().unwrap_or_default().iter();
        let given = fields.filter(|field| field.value.scalar().is_some_and(|value| !constant(value)));
        let folded = given.filter_map(|field| field.keyword().map(|key| key.folded()));
        folded.filter(|key| !OTHERS.contains(&key.as_slice())).map(|key| String::from_utf8_lossy(&key).into_owned()).collect()
    };
    document.items.iter().filter_map(|item| Some((item.key_str().ok()?.to_owned(), keys(item)))).collect()
}

pub fn read(layers: &ResolvedLayers) -> io::Result<Database> {
    let names = layers.key_names(content_reader_defines::defines::read)?;
    let mut database = Database::default();
    for path in layers.directory_files("common/dynamic_modifiers", ".txt")? {
        let input = path.read(layers)?;
        match parse_with_notes(&input, &names) {
            Ok((definitions, notes)) => {
                let mut scripted = scripted(&input);
                for mut definition in definitions {
                    definition.scripted = scripted.remove(&definition.name).unwrap_or_default();
                    database.refused.remove(&definition.name);
                    database
                        .definitions
                        .insert(definition.name.clone(), definition);
                }
                database
                    .notes
                    .extend(notes.into_iter().map(|note| format!("{path}: {note}")));
            }
            Err(error) => {
                let reason =
                    format!("{path}: {error}; unread definitions may replace earlier exact names");
                for name in database.definitions.keys() {
                    database.refused.insert(name.clone(), reason.clone());
                }
                database.notes.push(reason.clone());
                database.gap = Some(reason);
            }
        }
    }
    Ok(database)
}
