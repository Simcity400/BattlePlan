use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holding, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::stream::Dark;
use dataset::stream_out::HistoryOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Shown, State, Stream, StreamDataset};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Bound, Fixed, Format, Text, TextValue, Value};

pub const LAW: &str = "Law";
pub const ADVISOR: &str = "Advisor";
pub const SLOTTED: &str = "Idea";
pub const SPIRIT: &str = "National spirit";

pub const SPIRIT_TYPE_UNREAD: &str = "The recording's content definitions do not give an idea category's type yet; this idea is no law, no advisor and fills no slot, so it is listed as a national spirit";
pub const NOT_IN_CONTENT: &str = "The idea is not defined in the recording's content, so its category is not known";
pub const NAMED_BY_COUNTRY: &str = "An idea without a name of its own is named through the holding country's tag and look, which is not ported yet; shown by its key";
pub const ADVISOR_NAME: &str = "An advisor is named by the character holding the seat, which the recording's definitions do not give yet; shown by the idea's key";
pub const NO_SLOT: &str = "The idea fills no slot";
pub const UNCATEGORISED: &str = "No idea category of the recording's content holds this slot";
pub const SHARED_KEY: &str = "Two idea tokens share one key in this dataset, so neither is named";
pub const NOT_UTF8: &str = "A held idea's token is not valid UTF-8";

const IDEA_FIELDS: [&str; 1] = ["token"];
const ADVISOR_FIELDS: [&str; 2] = ["idea", "slot"];

const INPUTS: [Input; 4] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::ActiveIdeas, columns: &IDEA_FIELDS, keyed: false },
    Input { table: TableId::HiredAdvisors, columns: &ADVISOR_FIELDS, keyed: false },
];
const IDEAS_IN: usize = 2;
const ADVISORS_IN: usize = 3;

pub static IDEAS: Descriptor = Descriptor {
    name: "politics.ideas",
    version: 1,
    title: "Ideas held over time",
    shape: Shape::History,
    key: "A run for every idea a holder slot held: key (slot << 32) | idea, the idea being the deterministic hash of its token that keys politics.idea-names; lane the holder slot; the ideas are the country's active ideas (laws, national spirits and other ideas) and the ideas of its hired advisors",
    columns: &[],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour is dark, naming why, while who holds each tag, ActiveIdeas or HiredAdvisors is not complete, and through hours no session recorded; a run open on both sides of a dark stretch is ended and begun again, the second as held before; an idea whose start was not seen is held before",
};

pub static DATASET: StreamDataset = StreamDataset { descriptor: &IDEAS, inputs: &INPUTS, kind: Kind::History, seed: Seed::HourBefore, open: open_runs };

pub const KIND: ColumnSpec = ColumnSpec::new("kind", CellKind::Text, "Law, Advisor, Idea (an idea filling a slot of an idea category) or National spirit; National spirit is partial naming why while the recording's definitions do not give a category's type; not recorded naming why where the recording's content does not define the idea").label("Kind");
pub const CATEGORY: ColumnSpec = ColumnSpec::new("category", CellKind::Text, "The localised name of the idea category holding the idea's slot or advisor seat; not applicable for an idea filling no slot; not recorded naming why").label("Category");
pub const SLOT: ColumnSpec = ColumnSpec::new("slot", CellKind::Text, "The localised name of the slot or advisor seat the idea fills, as the recording's content names the idea's group or the recording names the seat; not applicable for an idea filling no slot").label("Slot");

pub static NAMES: Descriptor = Descriptor {
    name: "politics.idea-names",
    version: 1,
    title: "Idea names",
    shape: Shape::Table,
    key: "#<idea>, the deterministic hash of the idea's token: one row for every idea any country held since the stretch began",
    columns: &[
        ColumnSpec::new("name", CellKind::Text, "The idea's name from the recording's own content and localisation: its own name key, else its token where the content does not define it; partial with the key naming why where the name depends on the holder's tag and look or on the advisor's character, which are not ported yet"),
        KIND,
        CATEGORY,
        SLOT,
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Rows only gather within a stretch, so an hour whose ideas are not complete adds none and keeps every name read before it; an idea held only in an earlier stretch is not named; two tokens sharing one key are both not recorded naming why",
};

pub static NAMES_DATASET: Dataset = Dataset {
    descriptor: &NAMES,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: |_, facts| fold::lent(IdeaTable::new(Mode::Names, facts), facts, NAMES_DATASET.inputs),
};

pub const SINCE: ColumnSpec = ColumnSpec::new("since", CellKind::Value, "The game hour the country was first seen holding the idea, unbroken by a session gap").label("Since");
pub const HELD_BEFORE: ColumnSpec = ColumnSpec::new("held-before", CellKind::Value, "1 where the holding's start was not seen, because the country already held the idea at the stretch's first hour or when its ideas were first read after hours they were not, so it was held before its since hour; else 0").label("Held before");

pub static ACTIVE: Descriptor = Descriptor {
    name: "politics.active-ideas",
    version: 1,
    title: "Ideas held",
    shape: Shape::Table,
    key: "The holder's TAG#slot, then /<idea>, the deterministic hash of the idea's token that keys politics.idea-names: one row for every idea the country holds at the hour",
    columns: &[NAMES.columns[0], KIND, CATEGORY, SLOT, SINCE, HELD_BEFORE],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, ActiveIdeas or HiredAdvisors is not complete; an idea held across such hours keeps its since hour, as the game does not end it unseen; a session gap begins every holding again as held before",
};

pub static ACTIVE_DATASET: Dataset = Dataset {
    descriptor: &ACTIVE,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: |_, facts| fold::lent(IdeaTable::new(Mode::Held, facts), facts, ACTIVE_DATASET.inputs),
};

pub const NAME_AT: usize = 0;
pub const KIND_AT: usize = 1;
pub const CATEGORY_AT: usize = 2;
pub const SLOT_AT: usize = 3;
pub const SINCE_AT: usize = 4;
pub const HELD_BEFORE_AT: usize = 5;

pub fn idea_of(token: &str) -> u32 {
    crate::parties::part_of(token.as_bytes())
}

pub const fn run_key(slot: u32, idea: u32) -> u64 {
    (slot as u64) << 32 | idea as u64
}

pub const fn run_slot(key: u64) -> u32 {
    (key >> 32) as u32
}

pub const fn run_idea(key: u64) -> u32 {
    key as u32
}

pub fn is_spirit(kind: &TextValue) -> bool {
    match kind {
        TextValue::Known(text) | TextValue::Partial { text, .. } => text.as_str() == SPIRIT,
        TextValue::NotRecorded(_) | TextValue::NotApplicable(_) | TextValue::Pending(_) => true,
    }
}

fn known(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(NOT_UTF8)), TextValue::Known)
}

fn partial(text: &str, why: &str) -> TextValue {
    match Text::new(text) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub name: TextValue,
    pub kind: TextValue,
    pub category: TextValue,
    pub slot: TextValue,
}

pub fn look(names: &Names, definitions: &Definitions, token: &str, seat: Option<&str>) -> Look {
    let category_of = |slot: &str| match definitions.idea_category(slot) {
        Ok(Some(key)) => names.text(&key),
        Ok(None) => TextValue::NotRecorded(reason(UNCATEGORISED)),
        Err(why) => TextValue::NotRecorded(reason(&why)),
    };
    if let Some(seat) = seat {
        return Look { name: partial(token, ADVISOR_NAME), kind: known(ADVISOR), category: category_of(seat), slot: names.text(seat) };
    }
    match definitions.idea(token) {
        Ok(Some(idea)) => {
            let name = match idea.name_key.as_deref() {
                Some(key) => names.text(key),
                None => partial(token, NAMED_BY_COUNTRY),
            };
            let slotted = !idea.slot.is_empty() && matches!(definitions.idea_category(&idea.slot), Ok(Some(_)));
            let (kind, category, slot) = if idea.law {
                (known(LAW), category_of(&idea.slot), names.text(&idea.slot))
            } else if slotted {
                (known(SLOTTED), category_of(&idea.slot), names.text(&idea.slot))
            } else {
                (partial(SPIRIT, SPIRIT_TYPE_UNREAD), TextValue::NotApplicable(reason(NO_SLOT)), TextValue::NotApplicable(reason(NO_SLOT)))
            };
            Look { name, kind, category, slot }
        }
        Ok(None) => Look { name: names.text(token), kind: TextValue::NotRecorded(reason(NOT_IN_CONTENT)), category: TextValue::NotRecorded(reason(NOT_IN_CONTENT)), slot: TextValue::NotRecorded(reason(NOT_IN_CONTENT)) },
        Err(why) => {
            let why = reason(&why);
            Look { name: names.text(token), kind: TextValue::NotRecorded(why.clone()), category: TextValue::NotRecorded(why.clone()), slot: TextValue::NotRecorded(why) }
        }
    }
}

fn token_of(rows: &In<'_>, column: usize, slot: u32) -> Option<String> {
    let raw = rows.text(column, slot)?;
    if raw.is_empty() {
        return None;
    }
    Some(String::from_utf8_lossy(raw).into_owned())
}

#[derive(Default)]
struct Changed {
    all: bool,
    countries: BTreeSet<u32>,
}

impl Changed {
    fn any(&self) -> bool {
        self.all || !self.countries.is_empty()
    }
}

pub struct Book {
    fields: [usize; 3],
    ideas: BTreeMap<u128, String>,
    advisors: BTreeMap<u128, (String, String)>,
    stale: bool,
}

impl Default for Book {
    fn default() -> Self {
        Self::new()
    }
}

impl Book {
    pub fn new() -> Self {
        Self {
            fields: [fold::column(TableId::ActiveIdeas, IDEA_FIELDS[0]), fold::column(TableId::HiredAdvisors, ADVISOR_FIELDS[0]), fold::column(TableId::HiredAdvisors, ADVISOR_FIELDS[1])],
            ideas: BTreeMap::new(),
            advisors: BTreeMap::new(),
            stale: true,
        }
    }

    fn forget(&mut self) {
        self.ideas.clear();
        self.advisors.clear();
        self.stale = true;
    }

    fn refusal(ideas: &In<'_>, advisors: &In<'_>) -> Option<String> {
        if !ideas.complete() {
            return Some(format!("Ideas are not known at this hour: {}", ideas.refusal(TableId::ActiveIdeas)));
        }
        if !advisors.complete() {
            return Some(format!("Hired advisors are not known at this hour: {}", advisors.refusal(TableId::HiredAdvisors)));
        }
        None
    }

    fn read(&mut self, ideas: &In<'_>, advisors: &In<'_>) -> Changed {
        let mut changed = Changed::default();
        let [token, idea, seat] = self.fields;
        if self.stale || ideas.whole {
            let next: BTreeMap<u128, String> = ideas.rows().into_iter().filter_map(|(at, key)| Some((key, token_of(ideas, token, at)?))).collect();
            changed.all |= next != self.ideas;
            self.ideas = next;
        } else {
            for &(_, key) in ideas.deleted() {
                if self.ideas.remove(&key).is_some() {
                    changed.countries.insert((key >> 32) as u32);
                }
            }
            for (at, key) in ideas.touched() {
                let next = token_of(ideas, token, at);
                let same = match next {
                    Some(next) => self.ideas.insert(key, next.clone()).is_some_and(|was| was == next),
                    None => self.ideas.remove(&key).is_none(),
                };
                if !same {
                    changed.countries.insert((key >> 32) as u32);
                }
            }
        }
        if self.stale || advisors.whole {
            let next: BTreeMap<u128, (String, String)> = advisors.rows().into_iter().filter_map(|(at, key)| Some((key, (token_of(advisors, idea, at)?, token_of(advisors, seat, at)?)))).collect();
            changed.all |= next != self.advisors;
            self.advisors = next;
        } else {
            for &(_, key) in advisors.deleted() {
                if self.advisors.remove(&key).is_some() {
                    changed.countries.insert((key >> 32) as u32);
                }
            }
            for (at, key) in advisors.touched() {
                let next = token_of(advisors, idea, at).zip(token_of(advisors, seat, at));
                let same = match next {
                    Some(next) => self.advisors.insert(key, next.clone()).is_some_and(|was| was == next),
                    None => self.advisors.remove(&key).is_none(),
                };
                if !same {
                    changed.countries.insert((key >> 32) as u32);
                }
            }
        }
        if std::mem::take(&mut self.stale) {
            changed.all = true;
        }
        changed
    }

    pub fn held(&self, country: u32) -> BTreeMap<&str, Option<&str>> {
        let range = (u128::from(country) << 32)..(u128::from(country) + 1) << 32;
        let mut held: BTreeMap<&str, Option<&str>> = self.ideas.range(range.clone()).map(|(_, token)| (token.as_str(), None)).collect();
        for (_, (token, seat)) in self.advisors.range(range) {
            held.insert(token.as_str(), Some(seat.as_str()));
        }
        held
    }

    fn countries(&self) -> BTreeSet<u32> {
        self.ideas.keys().chain(self.advisors.keys()).map(|key| (key >> 32) as u32).collect()
    }
}

fn affected(holding: &Holding, book: &Book, changed: &Changed, all: bool) -> BTreeSet<u32> {
    if all || changed.all {
        return book.countries().into_iter().flat_map(|id| holding.slots_of_id(id).collect::<Vec<_>>()).chain(holding.slots()).collect();
    }
    changed.countries.iter().flat_map(|&id| holding.slots_of_id(id).collect::<Vec<_>>()).collect()
}

fn ideas_of_slot(holding: &Holding, book: &Book, slot: u32) -> BTreeSet<u64> {
    if !holding.held(slot) {
        return BTreeSet::new();
    }
    holding.ids_of_slot(slot).flat_map(|id| book.held(id).into_keys().map(|token| run_key(slot, idea_of(token))).collect::<Vec<_>>()).collect()
}

fn open_runs(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(IdeaRuns::default())
}

#[derive(Default)]
pub struct IdeaRuns {
    out: HistoryOut,
    holding: Holding,
    book: Book,
    seen: u64,
    placed: BTreeMap<u32, BTreeSet<u64>>,
}

impl IdeaRuns {
    fn dark(&mut self, dark: Dark) {
        self.placed.clear();
        self.book.stale = true;
        self.out.dark(dark);
    }
}

impl Stream for IdeaRuns {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.holding = Holding::default();
            self.book.forget();
            self.placed.clear();
            self.seen = u64::MAX;
        }
        self.holding.update(&at.input(0), &at.input(1));
        if let Some(why) = self.holding.refused() {
            let why = Arc::from(why);
            self.dark(Dark::Blind(why));
            return;
        }
        let (ideas, advisors) = (at.input(IDEAS_IN), at.input(ADVISORS_IN));
        if let Some(why) = Book::refusal(&ideas, &advisors) {
            self.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        let changed = self.book.read(&ideas, &advisors);
        let was_dark = self.out.lit();
        let holders_changed = self.holding.version() != self.seen;
        self.seen = self.holding.version();
        if !was_dark && !holders_changed && !changed.any() {
            return;
        }
        let slots = affected(&self.holding, &self.book, &changed, was_dark || holders_changed);
        let slots: BTreeSet<u32> = if was_dark || holders_changed { slots.into_iter().chain(self.placed.keys().copied()).collect() } else { slots };
        for slot in slots {
            let next = ideas_of_slot(&self.holding, &self.book, slot);
            let before = self.placed.remove(&slot).unwrap_or_default();
            for &gone in before.difference(&next) {
                self.out.absent(gone);
            }
            for &key in &next {
                self.out.present(key, u64::from(slot), 0, !was_dark && !before.contains(&key));
            }
            if !next.is_empty() {
                self.placed.insert(slot, next);
            }
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.holding = Holding::default();
        self.book.forget();
        self.seen = u64::MAX;
        self.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Names,
    Held,
}

struct Holdings {
    since: i32,
    before: bool,
}

pub struct IdeaTable {
    mode: Mode,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown_names: Shown<u32>,
    shown_held: Shown<(u32, u32)>,
    book: Book,
    looks: HashMap<(String, Option<String>), Look>,
    tokens: HashMap<u32, String>,
    shared: BTreeSet<u32>,
    since: HashMap<(u32, String), Holdings>,
    opening: bool,
    refused: Option<String>,
    seen: u64,
    rows: BTreeMap<u32, BTreeSet<u32>>,
}

fn columns(descriptor: &Descriptor) -> Vec<Column> {
    descriptor
        .columns
        .iter()
        .map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

impl IdeaTable {
    fn new(mode: Mode, facts: &Facts) -> Self {
        Self {
            mode,
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            shown_names: Shown::new(columns(&NAMES)),
            shown_held: Shown::new(columns(&ACTIVE)),
            book: Book::new(),
            looks: HashMap::new(),
            tokens: HashMap::new(),
            shared: BTreeSet::new(),
            since: HashMap::new(),
            opening: true,
            refused: None,
            seen: u64::MAX,
            rows: BTreeMap::new(),
        }
    }

    fn reset(&mut self) {
        let mode = self.mode;
        self.shown_names.clear();
        self.shown_held.clear();
        self.shown_held.refuse(None);
        self.book.forget();
        self.tokens.clear();
        self.shared.clear();
        self.since.clear();
        self.opening = true;
        self.refused = None;
        self.seen = u64::MAX;
        self.rows.clear();
        self.mode = mode;
    }

    fn look_of(&mut self, token: &str, seat: Option<&str>) -> Look {
        let key = (token.to_owned(), seat.map(str::to_owned));
        if let Some(found) = self.looks.get(&key) {
            return found.clone();
        }
        let found = look(&self.names, &self.definitions, token, seat);
        self.looks.insert(key, found.clone());
        found
    }

    fn name_of(&self, idea: u32, look: &Look) -> TextValue {
        if self.shared.contains(&idea) { TextValue::NotRecorded(reason(SHARED_KEY)) } else { look.name.clone() }
    }

    fn note(&mut self, token: &str, seat: Option<&str>) {
        let idea = idea_of(token);
        let look = self.look_of(token, seat);
        match self.tokens.get(&idea) {
            Some(held) if held != token => {
                self.shared.insert(idea);
            }
            Some(_) if seat.is_none() => return,
            _ => {
                self.tokens.insert(idea, token.to_owned());
            }
        }
        let cells = vec![Cell::Text(self.name_of(idea, &look)), Cell::Text(look.kind), Cell::Text(look.category), Cell::Text(look.slot)];
        self.shown_names.set(idea, RowKey::new(format!("#{idea}")), cells);
    }

    fn refuse(&mut self, why: String) {
        if self.mode == Mode::Names {
            return;
        }
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown_held.clear();
        self.rows.clear();
        self.shown_held.populate(Population::default());
        self.shown_held.refuse(Some(Arc::from(why.as_str())));
        self.opening = true;
        self.refused = Some(why);
    }

    fn held_rows(&mut self, holders: &fold::Holders, slots: BTreeSet<u32>, hour: i32) {
        let holding = holders.holding();
        for slot in slots {
            let mut next: BTreeSet<u32> = BTreeSet::new();
            if let Some(country) = holders.country(slot).filter(|_| holding.held(slot)).cloned() {
                let ids: Vec<u32> = holding.ids_of_slot(slot).collect();
                for id in ids {
                    let held: Vec<(String, Option<String>)> = self.book.held(id).into_iter().map(|(t, s)| (t.to_owned(), s.map(str::to_owned))).collect();
                    for (token, seat) in held {
                        let idea = idea_of(&token);
                        let look = self.look_of(&token, seat.as_deref());
                        let opening = self.opening;
                        let held_since = self.since.entry((id, token.clone())).or_insert(Holdings { since: hour, before: opening });
                        let (since, before) = (held_since.since, held_since.before);
                        let cells = vec![
                            Cell::Text(self.name_of(idea, &look)),
                            Cell::Text(look.kind),
                            Cell::Text(look.category),
                            Cell::Text(look.slot),
                            Cell::Value(Value::known(Fixed::from(i64::from(since)))),
                            Cell::Value(Value::known(Fixed::from(i64::from(before)))),
                        ];
                        next.insert(idea);
                        self.shown_held.set((slot, idea), RowKey::new(format!("{}/{idea}", country.key.as_str())), cells);
                    }
                }
            }
            for &gone in self.rows.get(&slot).map(|before| before.difference(&next).copied().collect::<Vec<_>>()).unwrap_or_default().iter() {
                self.shown_held.remove((slot, gone));
            }
            if next.is_empty() {
                self.rows.remove(&slot);
            } else {
                self.rows.insert(slot, next);
            }
        }
    }

    fn drop_ended(&mut self) {
        let book = &self.book;
        self.since.retain(|(id, token), _| book.held(*id).contains_key(token.as_str()));
    }
}

impl Fold for IdeaTable {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.reset();
        }
        let holders = at.holders();
        let holding = holders.holding();
        if let Some(why) = holding.refused() {
            self.book.stale = true;
            self.refuse(why.to_owned());
            return;
        }
        let (ideas, advisors) = (at.input(IDEAS_IN), at.input(ADVISORS_IN));
        if let Some(why) = Book::refusal(&ideas, &advisors) {
            self.book.stale = true;
            self.refuse(why);
            return;
        }
        let changed = self.book.read(&ideas, &advisors);
        let was_refused = self.refused.take().is_some();
        if was_refused && self.mode == Mode::Held {
            self.shown_held.refuse(None);
        }
        let holders_changed = holding.version() != self.seen || holders.renamed() || holders.whole();
        self.seen = holding.version();
        if !changed.any() && !holders_changed && !was_refused {
            return;
        }
        match self.mode {
            Mode::Names => {
                let countries: Vec<u32> = if changed.all { self.book.countries().into_iter().collect() } else { changed.countries.iter().copied().collect() };
                for id in countries {
                    let held: Vec<(String, Option<String>)> = self.book.held(id).into_iter().map(|(t, s)| (t.to_owned(), s.map(str::to_owned))).collect();
                    for (token, seat) in held {
                        self.note(&token, seat.as_deref());
                    }
                }
            }
            Mode::Held => {
                self.drop_ended();
                let mut slots = affected(holding, &self.book, &changed, holders_changed || was_refused);
                if holders_changed || was_refused || changed.all {
                    slots.extend(self.rows.keys().copied());
                }
                slots.extend(holders.changed().iter().copied());
                self.held_rows(holders, slots, at.hour);
                let unplaced = self.book.countries().into_iter().filter(|&id| holding.slots_of_id(id).all(|slot| !holding.held(slot))).count();
                let unplaced = u32::try_from(unplaced).unwrap_or(u32::MAX);
                let refused = holding.unresolved().map(|why| reason(&why)).or_else(|| (unplaced > 0).then(|| reason("Some countries' ideas could not be placed on a holder slot at this hour")));
                self.shown_held.populate(Population { refused, unplaced, breakdown: None });
                self.opening = false;
            }
        }
    }

    fn gap(&mut self, why: &str) {
        self.reset();
        if self.mode == Mode::Held {
            self.refuse(why.to_owned());
        }
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        match self.mode {
            Mode::Names => self.shown_names.take(out),
            Mode::Held => self.shown_held.take(out),
        }
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        match self.mode {
            Mode::Names => self.shown_names.take_day(out),
            Mode::Held => self.shown_held.take_day(out),
        }
    }

    fn fault(&self) -> Option<&str> {
        match self.mode {
            Mode::Names => self.shown_names.fault(),
            Mode::Held => self.shown_held.fault(),
        }
    }

    fn shown(&self) -> &State {
        match self.mode {
            Mode::Names => self.shown_names.shown(),
            Mode::Held => self.shown_held.shown(),
        }
    }
}
