use content_reader_key_names::key_name_products::KeyNamesExt as _;
use content_reader_key_names::autonomy_definitions::read_definitions;

use content_reader_parser::{Diagnostic, DiagnosticKind, coverage::{Coverage, Gap}, fixed5, parser::{Item, Value}};
use content_reader_layers::{ResolvedLayers, script_files};
use content_reader_script::{key_names::KeyNames, };
use std::io;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutonomyState {
    pub id: String,
    pub min_freedom_level: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutonomyStates {
    pub states: Vec<AutonomyState>,
    levels: Coverage,
    places: Coverage,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Order<'a> {
    pub placed: Vec<&'a AutonomyState>,
    pub unplaced: Vec<&'a AutonomyState>,
}

impl AutonomyStates {
    pub fn new(states: Vec<AutonomyState>) -> Self {
        Self {
            states,
            ..Self::default()
        }
    }

    pub fn get(&self, id: &str) -> Result<Option<&AutonomyState>, &Gap> {
        match self.levels.unknown(id) {
            Some(gap) => Err(gap),
            None => Ok(self.states.iter().find(|state| state.id == id)),
        }
    }

    pub fn gap(&self) -> Option<&Gap> {
        self.levels.any_gap()
    }

    pub fn ordered(&self) -> Order<'_> {
        let mut placed: Vec<(usize, &AutonomyState, i64)> = Vec::new();
        let mut unplaced = vec![false; self.states.len()];
        for (index, state) in self.states.iter().enumerate() {
            match state.min_freedom_level {
                Some(level) if self.levels.unknown(&state.id).is_none() => {
                    placed.push((index, state, level));
                }
                _ => unplaced[index] = true,
            }
        }
        placed.sort_by_key(|&(index, _, level)| (level, index));
        for group in placed.chunk_by(|a, b| a.2 == b.2) {
            if let Some(from) = group
                .iter()
                .position(|(_, state, _)| self.places.before_first(&state.id).is_some())
                && group.len() - from > 1
            {
                for &(index, _, _) in &group[from..] {
                    unplaced[index] = true;
                }
            }
        }
        Order {
            placed: placed
                .into_iter()
                .filter(|&(index, _, _)| !unplaced[index])
                .map(|(_, state, _)| state)
                .collect(),
            unplaced: self
                .states
                .iter()
                .zip(unplaced)
                .filter_map(|(state, unplaced)| unplaced.then_some(state))
                .collect(),
        }
    }
}

fn last<'a>(items: &'a [Item], key: &str) -> Option<&'a Value> {
    items
        .iter()
        .rev()
        .find(|item| item.keyword_is(key))
        .map(|item| &item.value)
}

fn plain_number(bytes: &[u8]) -> bool {
    let digits = bytes
        .strip_prefix(b"-")
        .or_else(|| bytes.strip_prefix(b"+"))
        .unwrap_or(bytes);
    let mut parts = digits.splitn(2, |byte| *byte == b'.');
    let whole = parts.next().unwrap_or_default();
    let fraction = parts.next();
    !whole.is_empty()
        && whole.iter().all(u8::is_ascii_digit)
        && fraction.is_none_or(|part| part.iter().all(u8::is_ascii_digit))
}

fn from_definitions(
    definitions: &[Item],
    path: &str,
    warnings: &mut Vec<Diagnostic>,
) -> Vec<AutonomyState> {
    let mut states = Vec::new();
    for definition in definitions {
        let Some(items) = definition.value.items() else {
            warnings.push((
                DiagnosticKind::Refused,
                format!("{path}: an autonomy_state is not a block and is left out."),
            ));
            continue;
        };
        let id = match last(items, "id").map(Value::read_str) {
            Some(Ok(id)) if !id.is_empty() => id,
            Some(Err(why)) => {
                warnings.push((
                    DiagnosticKind::Refused,
                    format!("{path}: an autonomy_state id is {why}; the state is left out."),
                ));
                continue;
            }
            _ => {
                warnings.push((
                    DiagnosticKind::Refused,
                    format!("{path}: an autonomy_state has no id and is left out."),
                ));
                continue;
            }
        };
        let level = last(items, "min_freedom_level");
        let min_freedom_level = level
            .and_then(Value::scalar)
            .filter(|bytes| plain_number(bytes))
            .and_then(fixed5::script_fixed5);
        if min_freedom_level.is_none() {
            warnings.push((DiagnosticKind::Refused, format!(
                "{path}: autonomy state {id} has {}; its place in the level order is not known.",
                if level.is_some() {
                    "a min_freedom_level that is not a plain number"
                } else {
                    "no min_freedom_level"
                }
            )));
        }
        states.push(AutonomyState {
            id: id.to_owned(),
            min_freedom_level,
        });
    }
    states
}

pub fn read(layers: &ResolvedLayers) -> io::Result<(AutonomyStates, Vec<Diagnostic>)> {
    let names = layers.key_names(content_reader_defines::defines::read)?;
    let mut reading = Reading::default();
    for path in script_files::paths(layers, "common/autonomous_states/", Some(".txt"))? {
        reading.file(&path.to_string(), &path.read(layers)?, &names);
    }
    Ok((reading.result, reading.warnings))
}

#[derive(Default)]
struct Reading {
    result: AutonomyStates,
    warnings: Vec<Diagnostic>,
}

impl Reading {
    fn file(&mut self, path: &str, input: &[u8], names: &KeyNames) {
        let (definitions, stop) = read_definitions(input, names);
        for state in from_definitions(&definitions, path, &mut self.warnings) {
            self.merge(state, path);
        }
        if let Some(cause) = stop {
            self.warnings.push((
                DiagnosticKind::ParseFailure,
                format!(
                    "Autonomy states in {path} are unknown from {cause}; a level it could define or redefine is not ordered."
                ),
            ));
            self.result.levels.gap(path, cause.as_str());
            self.result.places.gap(path, cause);
        }
        self.result.levels.next_file();
        self.result.places.next_file();
    }

    fn merge(&mut self, state: AutonomyState, path: &str) {
        self.result.levels.replace(&state.id);
        self.result.places.add(&state.id);
        match self
            .result
            .states
            .iter_mut()
            .find(|existing| existing.id == state.id)
        {
            Some(existing) => {
                self.warnings.push((
                    DiagnosticKind::Warning,
                    format!(
                        "{path}: autonomy state {} is defined again; the later definition is used.",
                        state.id
                    ),
                ));
                *existing = state;
            }
            None => self.result.states.push(state),
        }
    }
}
