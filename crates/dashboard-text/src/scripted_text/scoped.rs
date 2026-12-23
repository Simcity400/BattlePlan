use std::io;

use content_reader_localisation::localisation::{Localisation, plain_text};
use content_reader_script::scripted_keys::ScriptedKey;
use replay_data::rows::TableId;
use replay_frame::frame::{DecodedFrame, Metrics, not_selected};

use super::{
    EventObject, EventScope, EventScopes, Link, ScopeName, ScriptedContent, ScriptedText, TABLES,
    probe_unselected_tables, probe_unselected_tables_with_inputs,
};

const UNRECORDED_RANDOM_SEED: &str = "random seed is not recorded for this text";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope<'a> {
    Empty,
    Country(u32),
    Tag(&'a str),
    State(u32),
    Faction(u64),
    Occurrence(&'a EventScopes),
}

impl Scope<'_> {
    pub(crate) fn root_and_scopes(self) -> (u32, EventScopes) {
        let (root_id, object) = match self {
            Self::Empty | Self::Tag(_) | Self::Faction(_) => return (0, EventScopes::new(Vec::new())),
            Self::Occurrence(scopes) => return (occurrence_root(scopes), scopes.clone()),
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

fn occurrence_root(scopes: &EventScopes) -> u32 {
    let Some(first) = scopes.scopes.first() else { return 0 };
    let at = match first.root {
        Link::Itself => 0,
        Link::Scope(at) => at,
        Link::Unknown => return 0,
    };
    let proven = !matches!(scopes.occurrence.as_ref().and_then(|names| names.get(at)), Some(ScopeName::Unproven(_)));
    match scopes.scopes.get(at).map(|scope| scope.this) {
        Some(EventObject::Country(slot) | EventObject::CountryState { country: slot, .. }) if proven => slot,
        _ => 0,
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

pub fn evict(frame: &mut DecodedFrame, table: TableId) {
    frame.tables[table.index()] = not_selected();
}

pub fn probe_unread(hour: i32, evaluation: Evaluation<'_>) -> (Vec<TableId>, Result<String, String>) {
    let Evaluation { localisation, content, scope, key, text } = evaluation;
    if let Some(plain) = unscripted(key, text) {
        return (Vec::new(), plain);
    }
    let frame = unread(hour);
    let mut result = None;
    let needed = probe_unselected_tables(&frame, || {
        result = Some(run_in(&frame, localisation, content, scope, text));
    });
    if !needed.is_empty() {
        return (needed, Err(String::new()));
    }
    let final_result = match result.expect("probe ran expansion") {
        Ok(expanded) => plain_text(&expanded).map_err(|reason| format!("localisation {key}: its name holds {reason}")),
        Err(why) => Err(format!("localisation {key} holds {why}")),
    };
    (Vec::new(), final_result)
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

#[derive(Clone, Copy)]
pub struct Evaluation<'a> {
    pub localisation: &'a Localisation,
    pub content: &'a ScriptedContent,
    pub scope: Scope<'a>,
    pub key: &'a str,
    pub text: &'a str,
}

fn run_in(frame: &DecodedFrame, localisation: &Localisation, content: &ScriptedContent, scope: Scope<'_>, text: &str) -> Result<String, String> {
    let base = crate::triggers::inputs::unrecorded(|| ScriptedText::new(frame, localisation, content, 0));
    let scope = match scope {
        Scope::Faction(faction) => return base.expand_faction(text, faction),
        Scope::Tag(tag) => match base.recorded().country(tag) {
            Some(slot) => Scope::Country(slot),
            None => return Err(format!("no country holds the tag {tag} at this hour")),
        },
        scope => scope,
    };
    let (root, scopes) = scope.root_and_scopes();
    if root == 0 {
        base.expand_in(text, &scopes)
    } else {
        base.for_root(root).expand_in(text, &scopes)
    }
}

pub fn expand(frame: &mut DecodedFrame, evaluation: Evaluation<'_>, probe: &mut Probe<'_>, read: &mut Read<'_>) -> io::Result<Result<String, String>> {
    let Evaluation { localisation, content, scope, key, text } = evaluation;
    if let Some(plain) = unscripted(key, text) {
        return Ok(plain);
    }
    let mut last: Result<String, String> = Err("scripted localisation did not resolve".to_owned());
    for _ in 0..=TABLES.len() {
        let needed = {
            let (needed, result) = probe(frame, &mut || run_in(frame, localisation, content, scope, text));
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

#[derive(Clone, Copy)]
pub enum Request<'a> {
    Text(Evaluation<'a>),
    FocusIcon { localisation: &'a Localisation, content: &'a ScriptedContent, tag: &'a str, icons: &'a ScriptedKey },
}

impl Request<'_> {
    fn run(self, frame: &DecodedFrame) -> Result<String, String> {
        match self {
            Self::Text(Evaluation { localisation, content, scope, text, .. }) => run_in(frame, localisation, content, scope, text),
            Self::FocusIcon { localisation, content, tag, icons } => {
                let base = crate::triggers::inputs::unrecorded(|| ScriptedText::new(frame, localisation, content, 0));
                let slot = base.recorded().country(tag).ok_or_else(|| format!("no country holds the tag {tag} at this hour"))?;
                let scopes = crate::triggers::Scopes::of(crate::triggers::Scope::Country(slot));
                let world = base.trigger_world()?;
                icons.select(|trigger| world.evaluate(trigger, scopes).decided())?
                    .map(str::to_owned)
                    .ok_or_else(|| "no focus icon applies at this hour".to_owned())
            }
        }
    }
}

pub fn expand_captured(
    frame: &mut DecodedFrame,
    request: Request<'_>,
    read: &mut Read<'_>,
) -> io::Result<(Result<String, String>, Option<crate::triggers::inputs::Inputs>)> {
    if let Request::Text(Evaluation { key, text, .. }) = request
        && let Some(plain) = unscripted(key, text)
    {
        return Ok((plain, None));
    }
    let mut last: Result<String, String> = Err("scripted content did not resolve".to_owned());
    let mut captured: Option<crate::triggers::inputs::Inputs> = None;
    for _ in 0..=TABLES.len() {
        let mut result = None;
        let (needed, inputs) = probe_unselected_tables_with_inputs(frame, || {
            result = Some(request.run(frame));
        });
        last = result.expect("probe ran expansion");
        if needed.is_empty() {
            captured = Some(inputs);
            break;
        }
        read(&needed, frame)?;
    }
    let Request::Text(Evaluation { key, .. }) = request else {
        return Ok((last, captured));
    };
    let expanded = match last {
        Ok(expanded) => expanded,
        Err(why) => return Ok((Err(format!("localisation {key} holds {why}")), captured)),
    };
    let final_result = plain_text(&expanded).map_err(|reason| format!("localisation {key}: its name holds {reason}"));
    Ok((final_result, captured))
}
