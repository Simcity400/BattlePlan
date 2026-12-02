use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::log::{Amendment, Birth, Child, LogOut};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset};
use replay_data::rows::TableId;
use widget_core::model::Cell;
use widget_core::{Bound, Fixed, Text, TextValue, Value};

pub const SCRIPT_EVENT: u8 = 8;
pub const NEWS_EVENT: u8 = 9;
pub const EVENT_OPTION: u8 = 10;
pub const SELECTED: u8 = 11;
pub const REMOVED: u8 = 12;
pub const CANCELLED: u8 = 13;
pub const TIMED_OUT: u8 = 14;
pub const ACTIVATED: u8 = 15;
pub const COMPLETED: u8 = 16;
pub const REENABLED: u8 = 18;
pub const DURATION_CHANGED: u8 = 23;

pub const DECISION_NAME: &str = "A decision's name depends on the deciding country's tag, look and ruling group, which is not ported yet; shown by its key";
pub const EVENT_NAME: &str = "An event's title comes from the recording's event definitions, which the folds cannot read yet; shown by its key";
pub const NO_TOKEN: &str = "The recording names no decision or event for this occurrence";
pub const NO_COUNTRY: &str = "The recording names no country for this occurrence";
pub const NO_TARGET: &str = "The decision has no target country";
pub const OPENED_BEFORE: &str = "The occurrence opened before its first recorded event";
pub const NOT_AN_OCCURRENCE: &str = "Not applicable to one of the occurrence's events";
pub const AWAITING: &str = "Awaiting choice";
pub const NO_OPTION: &str = "The chosen option was not recorded";

pub const TAKEN: &str = "Taken";
pub const ACTIVE: &str = "Active";
pub const DONE: &str = "Completed";
pub const CANCELLED_WORD: &str = "Cancelled";
pub const TIMED_OUT_WORD: &str = "Timed out";
pub const REMOVED_WORD: &str = "Removed";
pub const CHOSEN: &str = "Chosen";

const FEED_FIELDS: [&str; 10] = ["hour", "read_hour", "kind", "actor_id", "target_id", "token", "days", "opener", "option", "country_target"];
const OWN: usize = HOLDER_TABLES.len();

const INPUTS: [Input; 3] = [HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::FeedEvents, columns: &FEED_FIELDS, keyed: false }];

pub static DECISIONS: Descriptor = Descriptor {
    name: "politics.decisions",
    version: 1,
    title: "Decisions",
    shape: Shape::Log,
    key: "One occurrence for every decision the recording saw taken or activated, born at its first recorded event; its child rows are the decision's dated events, linked by the recording's opener",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour of the decision's first recorded event; on a child row, the event's hour").label("Date"),
        ColumnSpec::new("decision", CellKind::Text, "The decision's key, partial naming why while its localised name is not ported; on a child row, what happened").label("Decision"),
        ColumnSpec::new("category", CellKind::Text, "The localised name of the decision's category from the recording's own decision definitions; not recorded naming why").label("Category"),
        ColumnSpec::new("actor", CellKind::Value, "The deciding country's holder slot when the decision opened; not recorded naming why").label("Country"),
        ColumnSpec::new("target", CellKind::Value, "The target country's holder slot; not applicable for a decision without one").label("Target"),
        ColumnSpec::new("status", CellKind::Text, "Taken, Active, Completed, Cancelled, Timed out or Removed by its latest recorded event; not recorded naming the hours while an active decision's events were not recorded since").label("Status"),
        ColumnSpec::new("timer", CellKind::Value, "The decision's timer in days from its latest timed event; not applicable without one").label("Timer").unit("days"),
        ColumnSpec::new("timer-from", CellKind::Value, "The game hour the timer was read from").label("Timer from"),
        ColumnSpec::new("country", CellKind::Value, "The deciding country's holder slot: the column a view filters on").indexed(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose feed events are not complete, or that no session recorded, is dark: the log places it as a gap and an active decision's status becomes not recorded until its next event; a decision whose opening came before the stretch is begun at its first recorded event, saying so; whether a mission failed or was aborted is read from the event feed history, which is not ported, so such a decision keeps its latest event's status",
};

pub static DECISIONS_DATASET: StreamDataset = StreamDataset { descriptor: &DECISIONS, inputs: &INPUTS, kind: Kind::Log, seed: Seed::RunStart, open: open_decisions };

pub static CHOICES: Descriptor = Descriptor {
    name: "politics.event-choices",
    version: 1,
    title: "Event choices",
    shape: Shape::Log,
    key: "One occurrence for every country or news event the recording saw fire, born at its firing; the option chosen is its child row, linked by the recording's opener",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour the event fired; on a child row, the hour the option was chosen").label("Date"),
        ColumnSpec::new("event", CellKind::Text, "The event's key, partial naming why while event titles are not read; on a child row, what happened").label("Event"),
        ColumnSpec::new("kind", CellKind::Text, "Country event or News event").label("Kind"),
        ColumnSpec::new("receiver", CellKind::Value, "The receiving country's holder slot; not recorded naming why").label("Country"),
        ColumnSpec::new("option", CellKind::Text, "The chosen option by its recorded ordinal, as Option n; not applicable while awaiting a choice").label("Choice"),
        ColumnSpec::new("resolved", CellKind::Value, "The game hour the option was chosen; not applicable while awaiting").label("Resolved"),
        ColumnSpec::new("country", CellKind::Value, "The receiving country's holder slot: the column a view filters on").indexed(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose feed events are not complete, or that no session recorded, is dark: the log places it as a gap; an option chosen for an event fired before the stretch is begun as its own occurrence, saying so; option texts come from the event definitions, which are not read, so an option is shown by its ordinal",
};

pub static CHOICES_DATASET: StreamDataset = StreamDataset { descriptor: &CHOICES, inputs: &INPUTS, kind: Kind::Log, seed: Seed::RunStart, open: open_choices };

pub mod decision {
    pub const DATE: usize = 0;
    pub const NAME: usize = 1;
    pub const CATEGORY: usize = 2;
    pub const ACTOR: usize = 3;
    pub const TARGET: usize = 4;
    pub const STATUS: usize = 5;
    pub const TIMER: usize = 6;
    pub const TIMER_FROM: usize = 7;
    pub const COUNTRY: usize = 8;
}

pub mod choice {
    pub const DATE: usize = 0;
    pub const NAME: usize = 1;
    pub const KIND: usize = 2;
    pub const RECEIVER: usize = 3;
    pub const OPTION: usize = 4;
    pub const RESOLVED: usize = 5;
    pub const COUNTRY: usize = 6;
}

fn open_decisions(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(FeedLog::new(Which::Decisions, facts))
}

fn open_choices(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(FeedLog::new(Which::Choices, facts))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    Decisions,
    Choices,
}

struct Edge {
    key: u128,
    hour: i32,
    read: i32,
    kind: u8,
    actor: Option<u32>,
    target: Option<u32>,
    token: Option<String>,
    days: Option<i64>,
    opener: Option<u64>,
    option: Option<i64>,
    country_target: Option<u32>,
}

struct Occurrence {
    born: i32,
    cells: Vec<Cell>,
    children: Vec<Child>,
    status: Option<&'static str>,
    unread: Option<String>,
    touched: bool,
    index: Option<Vec<(u8, u64)>>,
}

pub struct FeedLog {
    which: Which,
    out: LogOut,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    holding: Holding,
    fields: [usize; 10],
    seen: HashSet<u128>,
    open: HashMap<(u64, u64), u64>,
    occurrences: BTreeMap<u64, Occurrence>,
    next: u64,
    first: Option<i32>,
    dark: Option<i32>,
}

fn int(n: i64) -> Cell {
    Cell::Int(n)
}

fn words(text: &str) -> Cell {
    Cell::Text(Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(NO_TOKEN)), TextValue::Known))
}

fn absent(why: &str) -> Cell {
    Cell::Value(Value::NotApplicable(reason(why)))
}

fn partial(text: &str, why: &str) -> TextValue {
    match Text::new(text) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

fn status_word(kind: u8) -> Option<&'static str> {
    match kind {
        COMPLETED => Some(DONE),
        CANCELLED => Some(CANCELLED_WORD),
        TIMED_OUT => Some(TIMED_OUT_WORD),
        REMOVED => Some(REMOVED_WORD),
        _ => None,
    }
}

fn edge_word(kind: u8) -> &'static str {
    match kind {
        SELECTED => "Selected",
        ACTIVATED => "Activated",
        DURATION_CHANGED => "Duration changed",
        REENABLED => "Re-enabled",
        COMPLETED => DONE,
        CANCELLED => CANCELLED_WORD,
        TIMED_OUT => TIMED_OUT_WORD,
        REMOVED => REMOVED_WORD,
        19 => "Removal effect",
        20 => "Cancellation effect",
        21 => "Completion effect",
        22 => "Timeout effect",
        SCRIPT_EVENT => "Country event fired",
        NEWS_EVENT => "News event fired",
        EVENT_OPTION => CHOSEN,
        _ => "Recorded event",
    }
}

impl FeedLog {
    fn new(which: Which, facts: &Facts) -> Self {
        Self {
            which,
            out: LogOut::new(match which {
                Which::Decisions => &DECISIONS,
                Which::Choices => &CHOICES,
            }),
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            holding: Holding::default(),
            fields: FEED_FIELDS.map(|name| fold::column(TableId::FeedEvents, name)),
            seen: HashSet::new(),
            open: HashMap::new(),
            occurrences: BTreeMap::new(),
            next: 0,
            first: None,
            dark: None,
        }
    }

    fn reset(&mut self) {
        self.holding = Holding::default();
        self.seen.clear();
        self.open.clear();
        self.occurrences.clear();
        self.next = 0;
        self.first = None;
        self.dark = None;
    }

    fn read(&self, rows: &In<'_>, at: u32, key: u128) -> Option<Edge> {
        let [hour, read, kind, actor, target, token, days, opener, option, country_target] = self.fields;
        let n = |column: usize| rows.number(column, at);
        let id = |column: usize| n(column).and_then(|raw| u32::try_from(raw).ok()).filter(|&id| id != 0);
        Some(Edge {
            key,
            hour: i32::try_from(n(hour)?).ok()?,
            read: i32::try_from(n(read)?).ok()?,
            kind: u8::try_from(n(kind)?).ok()?,
            actor: id(actor),
            target: id(target),
            token: rows.text(token, at).filter(|bytes| !bytes.is_empty()).map(|bytes| String::from_utf8_lossy(bytes).into_owned()),
            days: n(days),
            opener: n(opener).and_then(|raw| u64::try_from(raw).ok()),
            option: n(option),
            country_target: id(country_target),
        })
    }

    fn wanted(&self, kind: u8) -> bool {
        match self.which {
            Which::Decisions => matches!(kind, 11..=16 | 18..=23),
            Which::Choices => matches!(kind, SCRIPT_EVENT | NEWS_EVENT | EVENT_OPTION),
        }
    }

    fn slot(&self, id: Option<u32>, none: &str) -> (Cell, Option<u64>) {
        let Some(id) = id else { return (Cell::Text(TextValue::NotRecorded(reason(none))), None) };
        match self.holding.slots_of_id(id).find(|&slot| self.holding.held(slot)) {
            Some(slot) => (int(i64::from(slot)), Some(u64::from(slot))),
            None => (Cell::Text(TextValue::NotRecorded(reason(&format!("No country held the recorded country {id} at this hour")))), None),
        }
    }

    fn category(&self, token: &str) -> Cell {
        Cell::Text(match self.definitions.decision(token) {
            Ok(Some(decision)) => self.names.text(&decision.category),
            Ok(None) => TextValue::NotRecorded(reason("The decision is not defined in the recording's content")),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        })
    }

    fn birth(&mut self, at: i32, edge: &Edge, opened_before: bool) -> u64 {
        let id = self.next;
        self.next += 1;
        let name = match (&edge.token, self.which) {
            (Some(token), Which::Decisions) => Cell::Text(partial(token, DECISION_NAME)),
            (Some(token), Which::Choices) => Cell::Text(partial(token, EVENT_NAME)),
            (None, _) => Cell::Text(TextValue::NotRecorded(reason(NO_TOKEN))),
        };
        let (cells, slot) = match self.which {
            Which::Decisions => {
                let (actor, slot) = self.slot(edge.actor, NO_COUNTRY);
                let target = match edge.country_target.or(edge.target).filter(|&target| Some(target) != edge.actor) {
                    Some(target) => self.slot(Some(target), NO_TARGET).0,
                    None => absent(NO_TARGET),
                };
                let category = edge.token.as_deref().map_or_else(|| Cell::Text(TextValue::NotRecorded(reason(NO_TOKEN))), |token| self.category(token));
                (vec![int(i64::from(edge.hour)), name, category, actor, target, Cell::Empty, absent("The decision has no timer"), Cell::Empty, Cell::Empty], slot)
            }
            Which::Choices => {
                let receiver = if edge.kind == EVENT_OPTION { edge.actor } else { edge.target.or(edge.actor) };
                let (receiver, slot) = self.slot(receiver, NO_COUNTRY);
                let kind = words(if edge.kind == NEWS_EVENT { "News event" } else { "Country event" });
                (vec![int(i64::from(edge.hour)), name, kind, receiver, Cell::Text(TextValue::NotApplicable(reason(AWAITING))), absent(AWAITING), Cell::Empty], slot)
            }
        };
        let mut occurrence = Occurrence { born: at, cells, children: Vec::new(), status: None, unread: None, touched: true, index: Some(slot.map(|slot| vec![(self.country_column(), slot)]).unwrap_or_default()) };
        if opened_before {
            occurrence.unread = Some(OPENED_BEFORE.to_owned());
        }
        self.occurrences.insert(id, occurrence);
        id
    }

    fn country_column(&self) -> u8 {
        match self.which {
            Which::Decisions => decision::COUNTRY as u8,
            Which::Choices => choice::COUNTRY as u8,
        }
    }

    fn apply(&mut self, id: u64, edge: &Edge) {
        let which = self.which;
        let Some(occurrence) = self.occurrences.get_mut(&id) else { return };
        occurrence.touched = true;
        occurrence.unread = occurrence.unread.take().filter(|why| why == OPENED_BEFORE);
        match which {
            Which::Decisions => {
                if let Some(word) = status_word(edge.kind) {
                    occurrence.status = Some(word);
                } else if matches!(edge.kind, ACTIVATED | DURATION_CHANGED) || edge.days.is_some_and(|days| days > 0) {
                    occurrence.status = occurrence.status.filter(|word| status_word_is_end(word)).or(Some(ACTIVE));
                } else if occurrence.status.is_none() {
                    occurrence.status = Some(TAKEN);
                }
                if matches!(edge.kind, SELECTED | ACTIVATED | DURATION_CHANGED)
                    && let Some(days) = edge.days.filter(|&days| days > 0)
                {
                    occurrence.cells[decision::TIMER] = Cell::Value(Value::known(Fixed::from(days)));
                    occurrence.cells[decision::TIMER_FROM] = int(i64::from(edge.hour));
                }
                let blank = || absent(NOT_AN_OCCURRENCE);
                occurrence.children.push(Child { hour: edge.hour, cells: vec![int(i64::from(edge.hour)), words(edge_word(edge.kind)), blank(), blank(), blank(), words(edge_word(edge.kind)), edge.days.map_or_else(blank, |days| Cell::Value(Value::known(Fixed::from(days)))), blank(), Cell::Empty] });
            }
            Which::Choices => {
                if edge.kind == EVENT_OPTION {
                    occurrence.cells[choice::OPTION] = match edge.option.filter(|&option| option >= 0) {
                        Some(option) => words(&format!("Option {}", option + 1)),
                        None => Cell::Text(TextValue::NotRecorded(reason(NO_OPTION))),
                    };
                    occurrence.cells[choice::RESOLVED] = int(i64::from(edge.hour));
                    occurrence.status = Some(CHOSEN);
                }
                let blank = || absent(NOT_AN_OCCURRENCE);
                occurrence.children.push(Child { hour: edge.hour, cells: vec![int(i64::from(edge.hour)), words(edge_word(edge.kind)), blank(), blank(), blank(), blank(), Cell::Empty] });
            }
        }
    }

    fn edge(&mut self, at: i32, edge: &Edge) {
        let generation = (edge.key >> 64) as u64;
        let sequence = edge.key as u64;
        let opens = match self.which {
            Which::Decisions => edge.opener.is_none(),
            Which::Choices => matches!(edge.kind, SCRIPT_EVENT | NEWS_EVENT),
        };
        let id = match edge.opener.and_then(|opener| self.open.get(&(generation, opener)).copied()).filter(|_| !opens) {
            Some(id) => id,
            None => {
                let id = self.birth(at, edge, !opens);
                let link = if opens { sequence } else { edge.opener.unwrap_or(sequence) };
                self.open.insert((generation, link), id);
                id
            }
        };
        self.apply(id, edge);
    }

    fn darken(&mut self, hour: i32, dark: Dark) {
        self.out.dark(dark);
        if self.dark.is_some() {
            return;
        }
        self.dark = Some(hour);
        let why = format!("Feed events were not recorded from {hour}");
        for occurrence in self.occurrences.values_mut().filter(|o| o.status == Some(ACTIVE)) {
            occurrence.unread = Some(why.clone());
            occurrence.touched = true;
        }
    }

    fn light(&mut self, hour: i32) {
        self.out.lit();
        let Some(first) = self.dark.take() else { return };
        let why = format!("Feed events were not recorded from {first} to {}", hour - 1);
        for occurrence in self.occurrences.values_mut().filter(|o| o.unread.is_some() && o.status == Some(ACTIVE)) {
            occurrence.unread = Some(why.clone());
            occurrence.touched = true;
        }
    }

    fn settle(&mut self) {
        let which = self.which;
        for (&id, occurrence) in self.occurrences.iter_mut().filter(|(_, o)| o.touched) {
            occurrence.touched = false;
            let mut cells = occurrence.cells.clone();
            if which == Which::Decisions {
                cells[decision::STATUS] = match (&occurrence.unread, occurrence.status) {
                    (Some(why), Some(ACTIVE)) if why != OPENED_BEFORE => Cell::Text(TextValue::NotRecorded(reason(why))),
                    (Some(why), Some(word)) if why == OPENED_BEFORE => Cell::Text(partial(word, OPENED_BEFORE)),
                    (_, Some(word)) => words(word),
                    (_, None) => Cell::Text(TextValue::NotRecorded(reason(OPENED_BEFORE))),
                };
            } else if occurrence.unread.as_deref() == Some(OPENED_BEFORE) {
                cells[choice::NAME] = match &cells[choice::NAME] {
                    Cell::Text(TextValue::Partial { text, reason: why, bound }) => Cell::Text(TextValue::Partial { text: text.clone(), reason: reason(&format!("{}; {OPENED_BEFORE}", why.as_str())), bound: *bound }),
                    other => other.clone(),
                };
            }
            let children = std::mem::take(&mut occurrence.children);
            match occurrence.index.take() {
                Some(index) => self.out.born(Birth { id, index, cells, children }),
                None => self.out.amend(Amendment { index: Vec::new(), born: occurrence.born, id, cells, children }),
            }
        }
    }
}

fn status_word_is_end(word: &str) -> bool {
    matches!(word, DONE | CANCELLED_WORD | TIMED_OUT_WORD | REMOVED_WORD)
}

impl Stream for FeedLog {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.reset();
        }
        self.first.get_or_insert(at.hour);
        self.holding.update(&at.input(0), &at.input(1));
        let events = at.input(OWN);
        let why = self.holding.refused().map(|why| format!("Who holds each tag is not known at this hour: {why}")).or_else(|| (!events.complete()).then(|| format!("Feed events are not known at this hour: {}", events.refusal(TableId::FeedEvents))));
        if let Some(why) = why {
            self.darken(at.hour, Dark::Blind(Arc::from(why)));
            self.settle();
            return;
        }
        self.light(at.hour);
        let first = self.first.unwrap_or(at.hour);
        let mut rows = if events.whole { events.rows() } else { events.touched() };
        rows.sort_unstable_by_key(|&(_, key)| key);
        for (slot, key) in rows {
            if !self.seen.insert(key) {
                continue;
            }
            let Some(edge) = self.read(&events, slot, key) else { continue };
            if edge.read < first || !self.wanted(edge.kind) {
                continue;
            }
            self.edge(at.hour, &edge);
        }
        self.settle();
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}
