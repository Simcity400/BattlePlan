use std::io;

use content_reader_localisation::localisation::{Localisation, plain_text};
use replay_data::rows::TableId;
use replay_frame::frame::{DecodedFrame, Metrics, not_selected};

use super::{EventObject, EventScope, EventScopes, Link, ScriptedContent, ScriptedText, TABLES, probe_unselected_tables};

const UNRECORDED_RANDOM_SEED: &str = "random seed is not recorded for this text";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope<'a> {
    Empty,
    Country(u32),
    Tag(&'a str),
    State(u32),
    Faction(u64),
}

impl Scope<'_> {
    pub fn root_and_scopes(self) -> (u32, EventScopes) {
        let (root_id, object) = match self {
            Self::Empty | Self::Tag(_) | Self::Faction(_) => return (0, EventScopes::new(Vec::new())),
            Self::Country(slot) => (slot, EventObject::Country(slot)),
            Self::State(state) => (0, EventObject::State(state)),
        };
        let mut scope = EventScope::of(object);
        scope.root = Link::Itself;
        scope.from = Link::Unknown;
        scope.prev = Link::Unknown;
        scope.random_seed_refusal = Some(UNRECORDED_RANDOM_SEED);
        (root_id, EventScopes::new(vec![scope]))
    }
}

pub fn unread(hour: i32) -> DecodedFrame {
    DecodedFrame { branch: 0, hour, tables: std::array::from_fn(|_| not_selected()), metrics: Metrics::default() }
}

pub type Expansion<'e> = dyn FnMut() -> Result<String, String> + 'e;

pub type Probe<'p> = dyn FnMut(&DecodedFrame, &mut Expansion<'_>) -> (Vec<TableId>, Result<String, String>) + 'p;

pub type Read<'r> = dyn FnMut(&[TableId], &mut DecodedFrame) -> io::Result<()> + 'r;

pub fn probe(frame: &DecodedFrame, expand: &mut Expansion<'_>) -> (Vec<TableId>, Result<String, String>) {
    let mut result = None;
    let needed = probe_unselected_tables(frame, || result = Some(expand()));
    (needed, result.expect("probe ran expansion"))
}

pub fn merge(frame: &mut DecodedFrame, needed: &[TableId], partial: &DecodedFrame) {
    frame.branch = partial.branch;
    for table in needed {
        frame.tables[table.index()] = partial.tables[table.index()].clone();
    }
}

pub fn unscripted(key: &str, text: &str) -> Option<Result<String, String>> {
    let Some(open) = text.find('[') else {
        return Some(plain_text(text).map_err(|reason| format!("localisation {key} holds {reason}")));
    };
    (!text[open + 1..].contains(']')).then(|| Ok(String::new()))
}

pub fn not_evaluated(key: &str, why: &str) -> String {
    format!("localisation {key}: {why}")
}

pub struct Evaluation<'a> {
    pub localisation: &'a Localisation,
    pub content: &'a ScriptedContent,
    pub scope: Scope<'a>,
    pub key: &'a str,
    pub text: &'a str,
}

pub fn expand(frame: &mut DecodedFrame, evaluation: Evaluation<'_>, probe: &mut Probe<'_>, read: &mut Read<'_>) -> io::Result<Result<String, String>> {
    let Evaluation { localisation, content, scope, key, text } = evaluation;
    if let Some(plain) = unscripted(key, text) {
        return Ok(plain);
    }
    let mut last: Result<String, String> = Err("scripted localisation did not resolve".to_owned());
    for _ in 0..=TABLES.len() {
        let needed = {
            let held = |root: u32| crate::triggers::inputs::unrecorded(|| ScriptedText::new(&*frame, localisation, content, root));
            let (needed, result) = probe(frame, &mut || {
                let scope = match scope {
                    Scope::Faction(faction) => return held(0).expand_faction(text, faction),
                    Scope::Tag(tag) => match held(0).recorded().country(tag) {
                        Some(slot) => Scope::Country(slot),
                        None => return Err(format!("no country holds the tag {tag} at this hour")),
                    },
                    scope => scope,
                };
                let (root, scopes) = scope.root_and_scopes();
                held(root).expand_in(text, &scopes)
            });
            last = result;
            needed
        };
        if needed.is_empty() {
            break;
        }
        read(&needed, frame)?;
    }
    let expanded = match last {
        Ok(expanded) => expanded,
        Err(why) => return Ok(Err(format!("localisation {key} holds {why}"))),
    };
    Ok(plain_text(&expanded).map_err(|reason| format!("localisation {key}: its name holds {reason}")))
}
