use content_reader_key_names::key_name_products::KeyNamesExt as _;

use content_reader_layers::{ResolvedLayers, script_files};
use content_reader_parser::{coverage::Coverage, parser::Unheld, tokens::Token};
use content_reader_script::{key_names::KeyNames, modifiers::{self, Modifiers}, native::{self, Shape}};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScientistTrait {
    pub token: String,
    pub name: Option<String>,
    pub modifiers: Modifiers,
    pub name_refusal: Option<String>,
    pub refusal: Option<String>,
}

impl ScientistTrait {
    pub fn display_key(&self) -> Result<&str, String> {
        if let Some(why) = &self.name_refusal {
            return Err(why.clone());
        }
        Ok(self
            .name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.token))
    }
}

#[derive(Default)]
pub struct ScientistTraits {
    definitions: BTreeMap<Token, ScientistTrait>,
    coverage: Coverage,
}

fn key(token: &Token) -> String {
    match token {
        Token::Rejected => "\0".to_owned(),
        Token::Name(name) => String::from_utf8_lossy(name).into_owned(),
    }
}

impl ScientistTraits {
    pub fn get(&self, token: &str) -> Result<Option<&ScientistTrait>, String> {
        let token = Token::c_str(token.as_bytes());
        if let Some(gap) = self.coverage.before_first(&key(&token)) {
            return Err(gap.to_string());
        }
        Ok(self.definitions.get(&token))
    }
}

#[derive(Clone, Copy)]
enum Node {
    File,
    Trait,
    Modifier(modifiers::Node),
}

struct TraitFile {
    traits: Vec<ScientistTrait>,
    notes: Vec<content_reader_parser::Diagnostic>,
    gap: Option<String>,
}

fn parse(input: &[u8], names: &KeyNames, earlier: &BTreeSet<Token>) -> TraitFile {
    let mut seen = earlier.clone();
    let mut entries = 0usize;
    let mut undecided = Vec::new();
    let mut stop = None;
    let registry = |key: &[u8]| modifiers::registered(key, Some(names));
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::Persistent(Node::File),
        Some(names),
        &mut |node, field| {
            let shape = match node {
                Node::File => {
                    if seen.insert(Token::c_str(field.key.c_str())) {
                        entries += 1;
                        Shape::Object(Node::Trait)
                    } else {
                        Shape::Skip
                    }
                }
                Node::Trait => match field.keyword().as_deref() {
                    Some(b"name" | b"icon") => Shape::One,
                    Some(b"specialization") => Shape::List,
                    Some(b"modifier") => Shape::Object(Node::Modifier(modifiers::Node::Modifier)),
                    Some(b"available") => Shape::Trigger,
                    _ => Shape::Skip,
                },
                Node::Modifier(node) => {
                    modifiers::shape(node, field, &registry, &mut undecided).map(Node::Modifier)
                }
            };
            if stop.is_none()
                && let Some(why) = undecided.first()
            {
                stop = Some((entries.saturating_sub(1), why.to_string()));
            }
            shape
        },
    );
    if stop.is_none()
        && let Some(why) = read.unsettled
    {
        stop = Some((entries.saturating_sub(1), why.to_string()));
    }
    let mut result = TraitFile {
        traits: Vec::new(),
        notes: read
            .misreads
            .iter()
            .map(|note| (note.kind, note.to_string()))
            .collect(),
        gap: None,
    };
    let mut projected = earlier.clone();
    for item in read.items {
        let Some(fields) = item.value.items() else {
            continue;
        };
        let token = match item.key_str() {
            Ok(token) => token.to_owned(),
            Err(why) => {
                result.gap = Some(format!("scientist trait token: {why}"));
                break;
            }
        };
        if !projected.insert(Token::c_str(token.as_bytes())) {
            continue;
        }
        let mut found = ScientistTrait {
            token,
            ..ScientistTrait::default()
        };
        let mut unheld = Unheld::default();
        for field in fields {
            if field.keyword_is("name") {
                found.name = unheld
                    .keep("scientist trait name", field.value.read_str())
                    .map(str::to_owned);
            } else if field.keyword_is("modifier") {
                found
                    .modifiers
                    .read_all(field.value.items().unwrap_or_default());
            }
        }
        let stream_refusal = || {
            stop.as_ref()
                .filter(|(at, _)| *at == result.traits.len())
                .map(|(_, why)| why.clone())
        };
        found.name_refusal = unheld.cause().map(str::to_owned).or_else(stream_refusal);
        unheld.absorb(&found.modifiers.unheld);
        found.refusal = unheld.cause().map(str::to_owned).or_else(stream_refusal);
        let refused = found.refusal.clone();
        result.traits.push(found);
        if let Some(why) = refused {
            result.gap = Some(why);
            break;
        }
    }
    result
}

pub fn read(layers: &ResolvedLayers) -> io::Result<(ScientistTraits, Vec<content_reader_parser::Diagnostic>)> {
    let names = layers.key_names()?;
    let mut result = ScientistTraits::default();
    let mut notes = Vec::new();
    let mut earlier = BTreeSet::new();
    for path in script_files::paths(layers, "common/scientist_traits/", Some(".txt"))? {
        result.coverage.next_file();
        let file = parse(&path.read(layers)?, &names, &earlier);
        notes.extend(
            file.notes
                .into_iter()
                .map(|(kind, why)| (kind, format!("Scientist traits in {path}: {why}"))),
        );
        for found in file.traits {
            let token = Token::c_str(found.token.as_bytes());
            result.coverage.add(&key(&token));
            earlier.insert(token.clone());
            result.definitions.entry(token).or_insert(found);
        }
        if let Some(why) = file.gap {
            result.coverage.gap(&path.text(), why.clone());
            notes.push((
                content_reader_parser::DiagnosticKind::Unsettled,
                format!("Scientist traits in {path}: {why}; unread definitions are unknown"),
            ));
        }
    }
    Ok((result, notes))
}
