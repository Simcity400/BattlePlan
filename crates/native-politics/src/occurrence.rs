use std::sync::Arc;

use dataset::fold::{Holding, In};
use dataset::keyed::NameKey;
use dataset::{Holds, Names, Occurrence, OccurrenceScope, Scripted};
use replay_data::event_feed_rows::EventFeedScope;
use widget_data::TextValue;

const UNSCOPED: u8 = 0;

const OBJECTS: [&str; 9] = ["a character", "an operation", "an ace", "a unit", "an industrial organisation", "a purchase contract", "a raid", "a project", "a faction"];
const NO_IDENTITY: &str = "its country's identity was not recorded";
const NO_NAMES: &str = "its country's names were not recorded: unreadable, too long or possibly mid-rename";
const NOT_UTF8: &str = "its country's recorded names are not UTF-8";
const EMPTY: &str = "it holds no country or state";
const DECISION_STATE: &str = "a state can join this decision's title scope, and the recording does not hold which";
const NO_ACTOR: &str = "no country held the deciding country at this hour";
const NO_TARGET: &str = "no country held the decision's target at this hour";
const NO_AIM: &str = "this record does not keep what the decision was taken on";
const NO_SCOPES: &str = "this row does not keep the scopes its event fired with";

pub(crate) fn scopes(rows: &In<'_>, column: usize, at: u32) -> Option<Vec<EventFeedScope>> {
    if !rows.recorded(column, at) {
        return None;
    }
    rows.opaque::<Vec<EventFeedScope>>(column, at)?.ok().filter(|scopes| !scopes.is_empty())
}

fn held_slot(holding: &Holding, id: u32) -> Option<u32> {
    let mut held = holding.slots_of_id(id).filter(|&slot| holding.held(slot));
    let slot = held.next()?;
    held.next().is_none().then_some(slot)
}

fn unproven(why: impl Into<Arc<str>>) -> (Holds, Option<[Arc<str>; 3]>) {
    (Holds::Unproven(why.into()), None)
}

fn node(holding: &Holding, recorded: &EventFeedScope) -> (Holds, Option<[Arc<str>; 3]>) {
    let carried: Vec<&str> = OBJECTS
        .iter()
        .zip(recorded.references)
        .filter(|(_, reference)| *reference != 0)
        .map(|(kind, _)| *kind)
        .chain(recorded.strategic_region.map(|_| "a strategic region"))
        .chain(recorded.combat_context_unrecorded.then_some("a combat"))
        .collect();
    let state = u32::try_from(recorded.state).ok().filter(|&state| state > 0);
    if let [character] = carried.as_slice()
        && *character == OBJECTS[0]
        && state.is_none()
        && recorded.country as i32 <= 0
    {
        return (Holds::Character((recorded.references[0] >> 32) as u32), None);
    }
    if !carried.is_empty() {
        return unproven(format!("it carries {}", carried.join(" and ")));
    }
    if recorded.country as i32 <= 0 {
        return state.map_or_else(|| unproven(EMPTY), |state| (Holds::State(state), None));
    }
    let Some(id) = recorded.country_id else { return unproven(NO_IDENTITY) };
    let Some(slot) = held_slot(holding, id) else { return unproven(format!("no single country held its country {id} at this hour")) };
    let names = match recorded.country_names {
        Some(texts) => {
            let mut names = texts.iter().map(|text| std::str::from_utf8(text.as_bytes()).map(Arc::<str>::from));
            match (names.next(), names.next(), names.next()) {
                (Some(Ok(name)), Some(Ok(definite)), Some(Ok(adjective))) => Some([name, definite, adjective]),
                _ => return unproven(NOT_UTF8),
            }
        }
        None if recorded.country_attempted => return unproven(NO_NAMES),
        None => None,
    };
    let holds = state.map_or(Holds::Country(slot), |state| Holds::CountryState { country: slot, state });
    (holds, names)
}

pub(crate) fn event_key(hour: i32, recorded: Option<&[EventFeedScope]>, holding: &Holding) -> NameKey {
    let Some(recorded) = recorded else { return NameKey::Code(UNSCOPED) };
    let scopes = recorded
        .iter()
        .map(|scope| {
            let (holds, names) = node(holding, scope);
            let [root, from, prev] = scope.bindings;
            OccurrenceScope { holds, root, from, prev, names }
        })
        .collect();
    key(hour, &Occurrence { scopes })
}

pub(crate) enum Aim {
    Untargeted,
    Unkept,
    Country(Option<u32>),
    State(u32),
}

pub(crate) struct DecisionScope {
    pub(crate) actor: Option<u32>,
    pub(crate) aim: Aim,
    pub(crate) highlights: bool,
}

pub(crate) fn decision_key(hour: i32, decision: DecisionScope) -> NameKey {
    key(hour, &decision_title(decision))
}

pub(crate) fn decision_title(decision: DecisionScope) -> Occurrence {
    let country = |slot: Option<u32>, why: &str| slot.map_or_else(|| Holds::Unproven(Arc::from(why)), Holds::Country);
    let scope = |holds: Holds, at: u32, from: u32| OccurrenceScope { holds, root: at, from, prev: at, names: None };
    let highlighted = |at: u32| scope(Holds::Unproven(Arc::from(DECISION_STATE)), at, at);
    let owner = country(decision.actor, NO_ACTOR);
    let target = match decision.aim {
        Aim::Untargeted if decision.highlights => return Occurrence { scopes: vec![scope(owner, 0, 1), highlighted(1)] },
        Aim::Untargeted => return Occurrence { scopes: vec![scope(owner, 0, 0)] },
        Aim::Unkept => Holds::Unproven(Arc::from(NO_AIM)),
        Aim::Country(target) => country(target, NO_TARGET),
        Aim::State(state) => Holds::State(state),
    };
    let scopes = if decision.highlights { vec![scope(owner, 0, 1), scope(target, 1, 2), highlighted(2)] } else { vec![scope(owner, 0, 1), scope(target, 1, 1)] };
    Occurrence { scopes }
}

pub(crate) fn unscoped_key(hour: i32) -> NameKey {
    key(hour, &Occurrence { scopes: vec![OccurrenceScope { holds: Holds::Unproven(Arc::from(NO_SCOPES)), root: 0, from: 0, prev: 0, names: None }] })
}

pub(crate) fn country_key(hour: i32, slot: Option<u32>) -> NameKey {
    key(hour, &country(slot))
}

pub(crate) fn country(slot: Option<u32>) -> Occurrence {
    let holds = slot.map_or_else(|| Holds::Unproven(Arc::from(NO_ACTOR)), Holds::Country);
    Occurrence { scopes: vec![OccurrenceScope { holds, root: 0, from: 0, prev: 0, names: None }] }
}

fn key(hour: i32, occurrence: &Occurrence) -> NameKey {
    NameKey::List(vec![NameKey::Hour(hour), NameKey::Bytes(Arc::from(occurrence.bytes()))])
}

pub(crate) fn fired_ref(key: &NameKey) -> Option<Option<(i32, &[u8])>> {
    match key {
        NameKey::Code(UNSCOPED) => Some(None),
        NameKey::List(parts) => match parts.as_slice() {
            [NameKey::Hour(hour), NameKey::Bytes(bytes)] => Some(Some((*hour, bytes))),
            _ => None,
        },
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Naming<'a> {
    pub(crate) names: &'a Names,
    scripted: &'a Scripted,
    fired: Option<(i32, &'a [u8])>,
}

impl<'a> Naming<'a> {
    pub(crate) fn fired(names: &'a Names, scripted: &'a Scripted, fired: Option<(i32, &'a [u8])>) -> Self {
        Self { names, scripted, fired }
    }

    pub(crate) fn text(&self, key: &str) -> TextValue {
        match self.fired {
            Some((hour, bytes)) => self.names.text_in_occurrence(key, self.scripted, hour, || Occurrence::of(bytes).ok()),
            None => self.names.text(key),
        }
    }
}
