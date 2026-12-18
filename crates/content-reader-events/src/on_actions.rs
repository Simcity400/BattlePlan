use content_reader_key_names::key_name_products::KeyNamesExt as _;
use content_reader_script::native::{self, Shape};
use crate::{
    ResolvedLayers,
    key_names::KeyNames,
    parser::{Item, c_string},
    script_files,
};
use std::{collections::BTreeSet, io};

pub const ACE_HOOKS: [&str; 7] = [
    "on_ace_promoted",
    "on_ace_killed",
    "on_ace_killed_by_ace",
    "on_ace_killed_other_ace",
    "on_aces_killed_each_other",
    "on_ace_killed_on_accident",
    "on_non_ace_killed_other_ace",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AceEvents {
    pub ids: BTreeSet<Vec<u8>>,
    pub refusals: Vec<String>,
}

#[derive(Clone, Copy)]
enum Node {
    File,
    Hooks,
    Hook,
    Weights,
}

fn ace_hook(key: &[u8]) -> bool {
    ACE_HOOKS.iter().any(|hook| key.eq_ignore_ascii_case(hook.as_bytes()))
}

fn event_key(id: &[u8]) -> Vec<u8> {
    crate::events::identifier_key(id).unwrap_or_else(|_| c_string(id).to_ascii_lowercase())
}

fn is_event(id: &[u8]) -> bool {
    !matches!(c_string(id), b"" | b"0")
}

impl AceEvents {
    pub fn load(layers: &ResolvedLayers) -> io::Result<Self> {
        let names = layers.key_names(content_reader_defines::defines::read)?;
        let mut aces = Self::default();
        for path in script_files::paths(layers, "common/on_actions/", Some(".txt"))? {
            aces.read(&path.text(), &path.read(layers)?, &names);
        }
        Ok(aces)
    }

    pub fn holds(&self, token: &str) -> bool {
        self.ids.contains(&event_key(token.as_bytes()))
    }

    fn read(&mut self, path: &str, bytes: &[u8], names: &KeyNames) {
        let read = native::read(
            bytes,
            native::Mode::SkipMark,
            native::Top::File(Node::File),
            Some(names),
            &mut |node, field| match node {
                Node::File if field.keyword_is("on_actions") => Shape::Object(Node::Hooks),
                Node::Hooks if field.keyword_bytes().is_some_and(ace_hook) => Shape::Object(Node::Hook),
                Node::File | Node::Hooks => Shape::Skip,
                Node::Hook => match field.keyword().as_deref() {
                    Some(b"random_events") => Shape::Object(Node::Weights),
                    Some(b"effect") => Shape::Effect,
                    _ => Shape::Skip,
                },
                Node::Weights => Shape::One,
            },
        );
        if let Some(gap) = read.unsettled {
            self.refusals.push(format!("{path} line {}: {}", gap.line, gap.what));
        }
        let hooks = read.items.iter().filter(|root| root.keyword_is("on_actions")).flat_map(|root| root.value.items().unwrap_or_default());
        for hook in hooks.filter(|hook| hook.keyword().is_some_and(|key| ace_hook(key.text()))) {
            for field in hook.value.items().unwrap_or_default() {
                if field.keyword_is("random_events") {
                    let fired = field.value.items().unwrap_or_default().iter().filter_map(|weighted| weighted.value.scalar()).filter(|id| is_event(id));
                    self.ids.extend(fired.map(event_key));
                } else if field.keyword_is("effect") {
                    self.fired(field.value.items().unwrap_or_default());
                }
            }
        }
    }

    fn fired(&mut self, effects: &[Item]) {
        for effect in effects {
            if effect.keyword_is("country_event") {
                let id = effect.value.scalar().or_else(|| effect.value.items()?.iter().rfind(|field| field.keyword_is("id"))?.value.scalar());
                self.ids.extend(id.filter(|id| is_event(id)).map(event_key));
            } else if let Some(inner) = effect.value.items() {
                self.fired(inner);
            }
        }
    }
}
