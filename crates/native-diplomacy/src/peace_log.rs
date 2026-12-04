use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, HOLDER_TABLES, Holders, Hour, In, Input, Seed};
use dataset::log::{Birth, Child, LogOut};
use dataset::rows::{count, reason};
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset, handover};
use replay_data::rows::{NativeValue, SettledPeaceAction, SettledPeaceSubject, SettledPeaceTransfer, TableId};
use widget_core::model::Cell;
use widget_core::{Text, TextValue, Value};

use crate::places::{STATE_COLUMNS, state_name};

pub static PEACE_LOG: Descriptor = Descriptor {
    name: "diplomacy.peace-log",
    version: 1,
    title: "Peace deals",
    shape: Shape::Log,
    key: "One occurrence for every peace settlement the recording captured as the game finalised a peace conference, born at the hour it was read; its child rows are the settlement's terms, one for each thing handed to one country",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour the settlement was finalised; the hour it was read where the capture failed before recording one").label("Date"),
        ColumnSpec::new("kind", CellKind::Text, "Peace, White peace for a settlement that handed nothing over, or Not captured where the recording could not capture the settlement's terms; on a child row the term: State, Puppet, Release, Government, Ship or Other").label("Kind"),
        ColumnSpec::new("winner", CellKind::Text, "The first winner the settlement lists, named as the country holding it at the hour; on a child row the country the term was handed to").label("Winner"),
        ColumnSpec::new("winner-art", CellKind::Art, "That country's recorded flag chain; empty where no slot holds it"),
        ColumnSpec::new("loser", CellKind::Text, "The first loser the settlement lists, named as the country holding it at the hour; on a child row the country that gave the state, ship or term up, empty where the term names none").label("Loser"),
        ColumnSpec::new("loser-art", CellKind::Art, "That country's recorded flag chain; empty where no slot holds it"),
        ColumnSpec::new("terms", CellKind::Text, "How many of each term the settlement holds, joined with a dot; not recorded naming why where its terms were not captured; on a child row what was handed over: the state through the recording's own content and names, or the country released, puppeted or given a new government").label("Terms"),
        ColumnSpec::new("sides", CellKind::Value, "How many countries the settlement lists as winners and losers; not applicable on a child row").label("Countries"),
        ColumnSpec::new("country", CellKind::Value, "Every country the settlement lists as winner or loser, by holder slot at the hour: the column a view filters on").indexed(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose peace settlements are not complete (including a capture that read only part of them), or whose holders are not known, or that no session recorded, is dark: the log places it as a gap and its count becomes a lower bound; a settlement whose terms the capture could not read is listed with its terms not recorded, naming why; a country no slot holds at the hour is not recorded; peace conferences the capture did not record are not shown",
};

pub const DATE: usize = 0;
pub const KIND: usize = 1;
pub const WINNER: usize = 2;
pub const WINNER_ART: usize = 3;
pub const LOSER: usize = 4;
pub const LOSER_ART: usize = 5;
pub const TERMS: usize = 6;
pub const SIDES: usize = 7;
pub const COUNTRY: usize = 8;

pub const PEACE: &str = "Peace";
pub const WHITE_PEACE: &str = "White peace";
pub const NOT_CAPTURED: &str = "Not captured";
pub const UNHELD: &str = "No slot holds this country at the settlement's hour";
pub const NO_WINNER: &str = "The settlement lists no winner";
pub const NO_LOSER: &str = "The settlement lists no loser";
pub const NO_GIVER: &str = "The recording does not say which country gave this state up";
pub const SHIP_UNNAMED: &str = "The recording does not name the ship this term handed over";
pub const TERM_UNNAMED: &str = "The recording does not say what this term handed over";
pub const WHITE_PEACE_TERMS: &str = "A white peace hands nothing over";
pub const ONE_ROW: &str = "Not applicable to a single term";
pub const UNREADABLE: &str = "The settlement's row is not recorded in full";

const FIELDS: [&str; 8] = ["hour", "winners", "losers", "actions", "transfers", "subjects", "failure", "omitted"];
const SETTLEMENTS: usize = 2;
const STATES: usize = 3;

const INPUTS: [Input; 4] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::PeaceSettlements, columns: &FIELDS, keyed: false },
    Input { table: TableId::States, columns: &STATE_COLUMNS, keyed: true },
];

pub static DATASET: StreamDataset = StreamDataset { descriptor: &PEACE_LOG, inputs: &INPUTS, kind: Kind::Log, seed: Seed::HourBefore, open };

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(PeaceLog::new(facts))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Term {
    State,
    Puppet,
    Government,
    Release,
    Ship,
    Other,
}

impl Term {
    pub fn word(self) -> &'static str {
        match self {
            Term::State => "State",
            Term::Puppet => "Puppet",
            Term::Government => "Government",
            Term::Release => "Release",
            Term::Ship => "Ship",
            Term::Other => "Other",
        }
    }

    fn counted(self, n: usize) -> String {
        let (one, many) = match self {
            Term::State => ("state", "states"),
            Term::Puppet => ("puppet", "puppets"),
            Term::Government => ("government", "governments"),
            Term::Release => ("release", "releases"),
            Term::Ship => ("ship", "ships"),
            Term::Other => ("other term", "other terms"),
        };
        format!("{n} {}", if n == 1 { one } else { many })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    State(u32),
    Country(u32),
    Unnamed(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handed {
    pub term: Term,
    pub to: u32,
    pub from: Option<u32>,
    pub item: Item,
}

pub fn terms(actions: &[SettledPeaceAction], transfers: &[SettledPeaceTransfer], subjects: &[SettledPeaceSubject]) -> Vec<Handed> {
    let mut out: Vec<Handed> = Vec::new();
    let mut states: BTreeSet<u32> = BTreeSet::new();
    let mut seen: BTreeSet<(u32, Term, String)> = BTreeSet::new();
    let mut add = |out: &mut Vec<Handed>, handed: Handed, id: String| {
        if let Item::State(state) = handed.item
            && !states.insert(state)
        {
            return;
        }
        if seen.insert((handed.to, handed.term, id)) {
            out.push(handed);
        }
    };
    let giver = |state: i32| {
        let mut givers = actions.iter().filter(|a| a.state == Some(state)).map(|a| a.giver);
        let first = givers.next()?;
        givers.all(|g| g == first).then_some(first)
    };
    for transfer in transfers {
        let Ok(state) = u32::try_from(transfer.state) else { continue };
        let from = if transfer.automatic { None } else { giver(transfer.state) };
        add(&mut out, Handed { term: Term::State, to: transfer.taker, from, item: Item::State(state) }, state.to_string());
    }
    let transferred: BTreeSet<i32> = transfers.iter().map(|t| t.state).collect();
    for subject in subjects {
        add(&mut out, Handed { term: Term::Puppet, to: subject.overlord, from: None, item: Item::Country(subject.subject) }, subject.subject.to_string());
    }
    for action in actions {
        let ordinal = format!("{}:{}:{}", action.country, action.turn, action.ordinal);
        match action.form {
            0 if action.state.is_some_and(|state| transferred.contains(&state)) => {}
            2 => {}
            1 | 3 => {
                let term = if action.form == 1 { Term::Release } else { Term::Government };
                let item = action.country_operand.map_or(Item::Unnamed(TERM_UNNAMED), Item::Country);
                add(&mut out, Handed { term, to: action.taker, from: None, item }, action.country_operand.map_or(ordinal, |id| id.to_string()));
            }
            4 => add(&mut out, Handed { term: Term::Ship, to: action.taker, from: Some(action.giver), item: Item::Unnamed(SHIP_UNNAMED) }, action.ship.map_or_else(|| format!("{}:{}", action.turn, action.ordinal), |ship| ship.to_string())),
            _ => add(&mut out, Handed { term: Term::Other, to: action.taker, from: Some(action.giver), item: Item::Unnamed(TERM_UNNAMED) }, ordinal),
        }
    }
    out.sort_by_key(|handed| handed.term);
    out
}

fn summary(terms: &[Handed]) -> TextValue {
    let mut parts: Vec<String> = Vec::new();
    let mut at = 0;
    while at < terms.len() {
        let term = terms[at].term;
        let n = terms[at..].iter().take_while(|h| h.term == term).count();
        parts.push(term.counted(n));
        at += n;
    }
    text(&parts.join(" · "))
}

fn text(value: &str) -> TextValue {
    Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason(UNREADABLE)), TextValue::Known)
}

fn word(value: &str) -> Cell {
    Cell::Text(text(value))
}

fn not_recorded(why: &str) -> Cell {
    Cell::Text(TextValue::NotRecorded(reason(why)))
}

struct Settlement {
    hour: Option<i64>,
    winners: Vec<u32>,
    losers: Vec<u32>,
    terms: Result<Vec<Handed>, String>,
}

pub struct PeaceLog {
    out: LogOut,
    fields: [usize; 8],
    states: [usize; 2],
    names: Arc<Names>,
    definitions: Arc<Definitions>,
}

impl PeaceLog {
    pub fn new(facts: &Facts) -> Self {
        Self {
            out: LogOut::new(&PEACE_LOG),
            fields: FIELDS.map(|name| fold::column(TableId::PeaceSettlements, name)),
            states: STATE_COLUMNS.map(|name| fold::column(TableId::States, name)),
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
        }
    }

    fn read(&self, rows: &In<'_>, slot: u32) -> Option<Settlement> {
        let [hour, winners, losers, actions, transfers, subjects, failure, omitted] = self.fields;
        let ids = |column| match rows.u32s(column, slot) {
            None => Some(Vec::new()),
            Some(read) => read.ok(),
        };
        let winners = ids(winners)?;
        let losers = ids(losers)?;
        let failure = match rows.opaque::<Option<Vec<u8>>>(failure, slot) {
            None | Some(Ok(None)) => None,
            Some(Ok(Some(why))) => Some(String::from_utf8_lossy(&why).into_owned()),
            Some(Err(_)) => return None,
        };
        let omitted = rows.number(omitted, slot)?;
        let hour = rows.number(hour, slot);
        let terms = if failure.is_some() || omitted != 0 || hour.is_none() {
            let why = failure.unwrap_or_else(|| if hour.is_none() { "its hour was not recorded".to_owned() } else { "the capture's capacity was exceeded".to_owned() });
            Err(format!("The settlement's terms were not captured (at least {omitted} parts unread): {why}"))
        } else {
            fn listed<T: NativeValue + Default>(rows: &In<'_>, column: usize, slot: u32) -> Result<T, String> {
                match rows.opaque::<T>(column, slot) {
                    None => Ok(T::default()),
                    Some(read) => read.map_err(|e| format!("The settlement's terms are not readable: {e}")),
                }
            }
            listed::<Vec<SettledPeaceAction>>(rows, actions, slot)
                .and_then(|a| Ok((a, listed::<Vec<SettledPeaceTransfer>>(rows, transfers, slot)?)))
                .and_then(|(a, t)| Ok(terms(&a, &t, &listed::<Vec<SettledPeaceSubject>>(rows, subjects, slot)?)))
        };
        Some(Settlement { hour, winners, losers, terms })
    }

    fn country(holders: &Holders, id: u32) -> Option<(u32, Cell, Cell)> {
        let slot = holders.holding().slots_of_id(id).find(|&slot| holders.country(slot).is_some())?;
        let country = holders.country(slot)?;
        Some((slot, country.cells[0].clone(), country.cells[2].clone()))
    }

    fn named(holders: &Holders, id: Option<u32>, none: &str) -> (Cell, Cell) {
        match id {
            None => (not_recorded(none), Cell::Empty),
            Some(id) => match Self::country(holders, id) {
                Some((_, name, art)) => (name, art),
                None => (not_recorded(UNHELD), Cell::Empty),
            },
        }
    }

    fn item(&self, holders: &Holders, states: &In<'_>, item: Item) -> Cell {
        match item {
            Item::State(state) => Cell::Text(state_name(states, self.states, &self.definitions, &self.names, state)),
            Item::Country(id) => Self::named(holders, Some(id), UNHELD).0,
            Item::Unnamed(why) => not_recorded(why),
        }
    }

    fn birth(&self, holders: &Holders, states: &In<'_>, key: u128, hour: i32, settlement: Settlement) -> Birth {
        let date = settlement.hour.and_then(|h| i32::try_from(h).ok()).unwrap_or(hour);
        let (winner, winner_art) = Self::named(holders, settlement.winners.first().copied(), NO_WINNER);
        let (loser, loser_art) = Self::named(holders, settlement.losers.first().copied(), NO_LOSER);
        let index: BTreeSet<u32> = settlement.winners.iter().chain(&settlement.losers).filter_map(|&id| Self::country(holders, id).map(|(slot, ..)| slot)).collect();
        let sides = i64::try_from(settlement.winners.len() + settlement.losers.len()).ok();
        let (kind, summary, children) = match &settlement.terms {
            Err(why) => (word(NOT_CAPTURED), not_recorded(why), Vec::new()),
            Ok(terms) if terms.is_empty() => (word(WHITE_PEACE), Cell::Text(TextValue::NotApplicable(reason(WHITE_PEACE_TERMS))), Vec::new()),
            Ok(terms) => {
                let children = terms
                    .iter()
                    .map(|handed| {
                        let (to, to_art) = Self::named(holders, Some(handed.to), UNHELD);
                        let (from, from_art) = match (handed.term, handed.from) {
                            (_, Some(id)) => Self::named(holders, Some(id), UNHELD),
                            (Term::State, None) => (not_recorded(NO_GIVER), Cell::Empty),
                            _ => (Cell::Empty, Cell::Empty),
                        };
                        let cells = vec![Cell::Int(i64::from(date)), word(handed.term.word()), to, to_art, from, from_art, self.item(holders, states, handed.item), Cell::Value(Value::NotApplicable(reason(ONE_ROW))), Cell::Empty];
                        Child { hour: date, cells, named: None }
                    })
                    .collect();
                (word(PEACE), Cell::Text(summary(terms)), children)
            }
        };
        let cells = vec![Cell::Int(i64::from(date)), kind, winner, winner_art, loser, loser_art, summary, count(sides, None, None), Cell::Empty];
        Birth { id: key as u64, index: index.into_iter().map(|slot| (COUNTRY as u8, u64::from(slot))).collect(), cells, children }
    }
}

impl Stream for PeaceLog {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let rows = at.input(SETTLEMENTS);
        if !rows.complete() {
            self.out.dark(Dark::Blind(Arc::from(format!("Peace settlements are not known at this hour: {}", rows.refusal(TableId::PeaceSettlements)))));
            return;
        }
        let holders = at.holders();
        if let Some(why) = holders.holding().refused() {
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        self.out.lit();
        let states = at.input(STATES);
        let mut listed = if rows.whole { rows.rows() } else { rows.touched() };
        listed.sort_unstable_by_key(|&(_, key)| key);
        for (slot, key) in listed {
            let birth = match self.read(&rows, slot) {
                Some(settlement) => self.birth(holders, &states, key, at.hour, settlement),
                None => {
                    let cells = vec![Cell::Int(i64::from(at.hour)), word(NOT_CAPTURED), not_recorded(UNREADABLE), Cell::Empty, not_recorded(UNREADABLE), Cell::Empty, not_recorded(UNREADABLE), Cell::Value(Value::NotRecorded(reason(UNREADABLE))), Cell::Empty];
                    Birth { id: key as u64, index: Vec::new(), cells, children: Vec::new() }
                }
            };
            self.out.born_closed(birth);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::LOG, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::LOG])?;
        self.out.import(handover::LOG, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::LOG, out)
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }
}
