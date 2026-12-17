
use std::collections::BTreeMap;

use crate::{trigger_grammar::Node, key_names::KeyNames, native::{self, Shape}};
use content_reader_parser::parser::{Item, Value, c_string};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Template {
    pub name: Vec<u8>,
    pub body: Result<Vec<Item>, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScriptedTriggers {
    pub templates: BTreeMap<Vec<u8>, Template>,
    pub logged: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lookup<'a> {
    Template(&'a Template),
    Missing,
}

impl ScriptedTriggers {
    pub fn lookup(&self, text: &[u8]) -> Lookup<'_> {
        match self.templates.get(&c_string(text).to_ascii_lowercase()) {
            Some(template) => Lookup::Template(template),
            None => Lookup::Missing,
        }
    }

    pub fn parse_names(bytes: &[u8]) -> native::Read {
        native::read(
            bytes,
            native::Mode::KeepMark,
            native::Top::File(()),
            None,
            &mut |(), _| Shape::SkipIfOpen,
        )
    }

    pub fn apply_names(&mut self, path: &str, read: &native::Read) {
        self.note(path, read);
        for item in &read.items {
            let key = c_string(item.key.as_deref().unwrap_or_default()).to_vec();
            self.templates
                .entry(key.to_ascii_lowercase())
                .or_insert(Template {
                    name: key,
                    body: Ok(Vec::new()),
                });
        }
    }

    pub fn read_names(&mut self, bytes: &[u8], path: &str) {
        let read = Self::parse_names(bytes);
        self.apply_names(path, &read);
    }

    pub fn parse_bodies(&self, bytes: &[u8], names: &KeyNames) -> native::Read {
        let templates = &self.templates;
        let mut shaper = crate::trigger_grammar::Shaper::new(Some(names));
        native::read(
            bytes,
            native::Mode::KeepMark,
            native::Top::File(Node::Top),
            Some(names),
            &mut |node, field| match node {
                Node::Top
                    if templates.contains_key(&c_string(&field.key.text).to_ascii_lowercase()) =>
                {
                    Shape::Body(Node::Trigger)
                }
                Node::Top => Shape::One,
                node => shaper.shape(node, field),
            },
        )
    }

    pub fn parse_bodies_for_known(
        known: &std::collections::BTreeSet<Vec<u8>>,
        bytes: &[u8],
        names: &KeyNames,
    ) -> native::Read {
        Self::parse_bodies_for_known_opt(known, bytes, Some(names)).0
    }

    pub fn parse_bodies_for_known_opt(
        known: &std::collections::BTreeSet<Vec<u8>>,
        bytes: &[u8],
        names: Option<&KeyNames>,
    ) -> (native::Read, bool) {
        let mut shaper = crate::trigger_grammar::Shaper::new(names);
        let mut needs_names = false;
        let read = native::read(
            bytes,
            native::Mode::KeepMark,
            native::Top::File(Node::Top),
            names,
            &mut |node, field| match node {
                Node::Top
                    if known.contains(&c_string(&field.key.text).to_ascii_lowercase()) =>
                {
                    Shape::Body(Node::Trigger)
                }
                Node::Top => Shape::One,
                node => {
                    if names.is_none() && shaper.needs_names(node, field) {
                        needs_names = true;
                    }
                    shaper.shape(node, field)
                }
            },
        );
        (read, needs_names)
    }

    pub fn apply_bodies(&mut self, path: &str, read: native::Read, tooltip_bindings: bool) {
        self.note(path, &read);
        for item in read.items {
            let key = c_string(&item.key.unwrap_or_default()).to_vec();
            let name = String::from_utf8_lossy(&key).into_owned();
            let folded = key.to_ascii_lowercase();
            if !self.templates.contains_key(&folded) {
                self.logged.push(format!(
                    "{path}: scripted trigger {name}: the body pass logs a mismatch for a key the name pass did not register"
                ));
                continue;
            }
            let children = match item.value {
                Value::Block(mut children) => {
                    let place = format!("{path}: scripted trigger {name}");
                    crate::trigger_grammar::normalise_trigger_body(
                        &place,
                        &mut children,
                        &mut self.logged,
                        tooltip_bindings,
                    );
                    children
                }
                Value::Scalar(text) => {
                    self.logged.push(format!(
                        "{path}: scripted trigger {name} = {} is not a block: the trigger-body reader logs an error and the template holds no condition",
                        String::from_utf8_lossy(&text)
                    ));
                    Vec::new()
                }
                Value::Tagged { .. } => Vec::new(),
            };
            if let Some(template) = self.templates.get_mut(&folded) {
                template.body = Ok(children);
            }
        }
        if let Some(unsettled) = read.unsettled {
            let reason = format!(
                "the scripted-trigger body pass over {path} cannot be followed from {unsettled}"
            );
            for template in self.templates.values_mut() {
                template.body = Err(reason.clone());
            }
            self.logged.push(reason);
        }
    }

    pub fn read_bodies(&mut self, bytes: &[u8], path: &str, names: &KeyNames, tooltip_bindings: bool) {
        let read = self.parse_bodies(bytes, names);
        self.apply_bodies(path, read, tooltip_bindings);
    }

    fn note(&mut self, path: &str, read: &native::Read) {
        self.logged.extend(
            read.misreads
                .iter()
                .map(|misread| format!("{path} {misread}; read as the game reads it")),
        );
    }
}

impl ScriptedTriggers {
    pub fn parse(files: &[(&str, &[u8])], names: &KeyNames) -> Self {
        let mut triggers = Self::default();
        for (path, text) in files {
            triggers.read_names(text, path);
        }
        let names = KeyNames {
            scripted: triggers.templates.keys().cloned().collect(),
            ..names.clone()
        };
        for (path, text) in files {
            triggers.read_bodies(text, path, &names, false);
        }
        triggers
    }
}
