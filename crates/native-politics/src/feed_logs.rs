use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, HOLDER_TABLES, Holder, Holding, Hour, In, Input, Seed};
use dataset::handover::{self, Kept, KeptSet, Scalars};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::log::{Amendment, Birth, Child, LogOut};
use dataset::rows::{label, reason};
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Scripted, Shape, Stream, StreamDataset};
use game_model::decisions::{
    self, CardStatus, CostAccumulator, CostReading, CurrencyCost, EndKind, Lifecycle,
};
use replay_data::codec::Decoder;
use replay_data::event_feed_rows::{
    EventFeedCoverage, EventFeedEvent, EventFeedHistoryRow, EventFeedScope, EventFeedScriptChange, EventFeedSource, EventPresentation, WindowVerdict, columns as history_columns,
    decisions::Operation,
};
use replay_data::rows::{FeedEventRow, Recorded, TableId, TagHolderRow};
use widget_data::date::format_date_time;
use widget_data::model::{Cell, Codec, CodecError, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Reason, Text, TextValue, Value};

use crate::occurrence::{self, Aim, DecisionScope, Naming};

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
pub const TIMEOUT_EFFECT: u8 = 22;
pub const DURATION_CHANGED: u8 = 23;

pub const NO_TOKEN: &str = "The recording names no decision or event for this occurrence";
pub const NO_COUNTRY: &str = "The recording names no country for this occurrence";
pub const NO_TARGET: &str = "The decision has no target country";
pub const NO_SENDER: &str = "The event has no separate sender";
pub const NO_DESCRIPTION: &str = "The event has no description in the recording's content";
pub const OPENED_BEFORE: &str = "The occurrence opened before its first recorded event";
pub const NOT_AN_OCCURRENCE: &str = "Not applicable to one of the occurrence's events";
pub const NO_CHOICE: &str = "No choice was recorded by this date";
pub const AWAITING: &str = "Awaiting choice";
pub const EXPIRED: &str = "Expired without a choice";
pub const NO_OPTIONS: &str = "The event offers no choice";
pub const UNSEEN: &str = "The recording does not show whether this event waited for a choice";
pub const NOT_WRITTEN: &str = "The game writes this description only when it shows the event to a player";
const WINDOW_UNKNOWN: u8 = 0;
const WINDOW_NOT_SHOWN: u8 = 1;
pub const STOPPED: &str = "The recording stopped following this event before it was answered or expired";
pub const UNSEEN_END: &str = "The recording did not see this event answered or expire";

pub fn past_due(due: i64, hour: i64) -> bool {
    due.div_euclid(24) < hour.div_euclid(24)
}
pub const NO_OPTION: &str = "The chosen option was not recorded";
pub const NO_PLACE: &str = "No target state";
pub const PLACE_NOT_RECORDED: &str = "Target state not recorded";

pub const TAKEN: &str = "Taken";
pub const ACTIVE: &str = "Active";
pub const AVAILABLE_WORD: &str = "Available";
pub const DONE: &str = "Completed";
pub const FAILED_WORD: &str = "Failed";
pub const ABORTED_WORD: &str = "Aborted";
pub const CANCELLED_WORD: &str = "Cancelled";
pub const TIMED_OUT_WORD: &str = "Timed out";
pub const REMOVED_WORD: &str = "Removed";
pub const REENABLE_COOLDOWN_WORD: &str = "Re-enable cooldown";
pub const CHOSEN: &str = "Chosen";
pub const FIRED_AGAIN: &str = "Fired again \u{b7} the event awaiting choice was kept";

const FEED_FIELDS: [&str; 21] = [
    "hour",
    "read_hour",
    "kind",
    "actor_id",
    "actor_slot",
    "target_id",
    "target_slot",
    "token",
    "days",
    "opener",
    "option",
    "country_target",
    "instance",
    "lifecycle",
    "political_power",
    "command_power",
    "coverage",
    "numeric_target",
    "scopes",
    "window",
    "presentation",
];
pub(crate) const APPEARANCE_FIELDS: [&str; 1] = ["cosmetic_tag"];
pub(crate) const PARTY_FIELDS: [&str; 2] = ["is_ruling", "token"];
pub(crate) const HISTORY_FIELDS: [&str; 5] = ["generation", "read_hour", "coverage", "events", "script_refusals"];
const CHOICE_HISTORY_FIELDS: [&str; 6] = ["generation", "read_hour", "coverage", "events", "script_refusals", "script_tokens"];

const OWN: usize = HOLDER_TABLES.len();
const APPEARANCE: usize = OWN + 1;
const PARTIES: usize = OWN + 2;
const HISTORY: usize = OWN + 3;

const DECISION_INPUTS: [Input; 6] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::FeedEvents, columns: &FEED_FIELDS, keyed: false },
    Input { table: TableId::CountryAppearance, columns: &APPEARANCE_FIELDS, keyed: true },
    Input { table: TableId::PoliticalParties, columns: &PARTY_FIELDS, keyed: false },
    Input { table: TableId::EventFeedHistory, columns: &HISTORY_FIELDS, keyed: true },
];

const CHOICE_HISTORY: usize = OWN + 1;

const CHOICE_INPUTS: [Input; 4] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::FeedEvents, columns: &FEED_FIELDS, keyed: false },
    Input { table: TableId::EventFeedHistory, columns: &CHOICE_HISTORY_FIELDS, keyed: true },
];

pub static DECISIONS: Descriptor = Descriptor {
    name: "politics.decisions",
    version: 9,
    title: "Decisions",
    shape: Shape::Log,
    key: "One occurrence for every decision the recording saw taken or activated, born at its first recorded event; its child rows are the decision's dated events, linked by the recording's opener",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour of the decision's first recorded event; on a child row, the event's hour").label("Date"),
        ColumnSpec::new("decision", CellKind::Text, "The decision's localised name from the recording's own content using the deciding country's tag, cosmetic tag and ruling group at the hour, or partial naming why; on a child row, what happened").label("Decision"),
        ColumnSpec::new("category", CellKind::Text, "The localised name of the decision's category from the recording's own decision definitions; not recorded naming why").label("Category"),
        ColumnSpec::new("actor", CellKind::Value, "The deciding country's holder slot when the decision opened; not recorded naming why").label("Country"),
        ColumnSpec::new("target", CellKind::Value, "The target country's holder slot; not applicable for a decision without one").label("Target"),
        ColumnSpec::new("status", CellKind::Text, "Taken, Active, Available, Completed, Failed, Aborted, Cancelled, Timed out, Removed or Unsupported by its latest recorded event and event-feed-history lifecycle; not recorded naming the hours while an active decision's events were not recorded since").label("Status"),
        ColumnSpec::new("timer", CellKind::Value, "The decision's timer in days from its latest timed event; not applicable without one").label("Timer").unit("Days"),
        ColumnSpec::new("timer-from", CellKind::Value, "The game hour the timer was read from").label("Timer From"),
        ColumnSpec::new("country", CellKind::Value, "The deciding country's holder slot: the column a view filters on").indexed(),
        ColumnSpec::new("pp-cost", CellKind::Value, "The political power spent on this decision from its recorded balance deltas, in hundred-thousandths of a point; not applicable when no political power was charged; not recorded or partial naming why").label("PP Cost").unit("PP").decimals(5),
        ColumnSpec::new("cp-cost", CellKind::Value, "The command power spent on this decision from its recorded balance deltas, in hundred-thousandths of a point; not applicable when no command power was charged; not recorded or partial naming why").label("CP Cost").unit("CP").decimals(5),
        ColumnSpec::new("art", CellKind::Art, "The decision's sprite handle from the recording's decision and sprite definitions; empty when absent or refused").label("Icon"),
        ColumnSpec::new("place", CellKind::Text, "The localised name of the state the decision targets, from the state target of the event that opened it through the recording's state definitions; not applicable when it targets a country or no state; not recorded when its state target was not recorded").label("Place"),
        ColumnSpec::new("token", CellKind::Text, "The decision's recorded token; not recorded naming why").label("Token"),
        ColumnSpec::new("price", CellKind::Value, "The political power the decision costs to take, from the recording's own decision definitions; not applicable when it defines no cost").label("Price").unit("PP").decimals(5).parent_only(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose feed events are not complete, or that no session recorded, is dark: the log places it as a gap and an active decision's status becomes not recorded until its next event; a decision whose opening came before the stretch is begun at its first recorded event, saying so; when country appearance or political parties are unavailable at the hour, decision names are marked partial because overrides could not be checked; when event feed history is absent, incomplete or refused, mission lifecycle states are not recorded naming why; on a partial feed read, costs are withheld",
};

pub static DECISIONS_DATASET: StreamDataset = StreamDataset { descriptor: &DECISIONS, inputs: &DECISION_INPUTS, kind: Kind::Log, seed: Seed::RunStart, open: open_decisions };

pub static CHOICES: Descriptor = Descriptor {
    name: "politics.event-choices",
    version: 18,
    title: "Event choices",
    shape: Shape::Log,
    key: "One occurrence for every pending event the recording saw fire for a country, born at its firing; the option chosen is its child row, linked by the game's instance of the pending event",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour the event fired; on a child row, the hour the option was chosen").label("Date"),
        ColumnSpec::new("event", CellKind::Text, "The event's localised title from the recording's own event definitions, or partial naming why; on a child row, what happened").label("Event"),
        ColumnSpec::new("kind", CellKind::Text, "Country event or News event").label("Kind"),
        ColumnSpec::new("receiver", CellKind::Value, "The receiving country's holder slot; not recorded naming why").label("Country"),
        ColumnSpec::new("option", CellKind::Text, "The chosen option's localised text from the recording's own event definitions, or partial naming why; not applicable while the game holds the event awaiting a choice, after it expired without one, or for an event that offers none; not recorded naming why when the recording cannot tell").label("Choice"),
        ColumnSpec::new("resolved", CellKind::Value, "The game hour the option was chosen, or the hour the game removed the event unanswered when it expired; not applicable while awaiting or for an event that offers no choice; not recorded naming why").label("Resolved"),
        ColumnSpec::new("country", CellKind::Value, "The receiving country's holder slot: the column a view filters on").indexed(),
        ColumnSpec::new("sender", CellKind::Value, "The sending country's holder slot when distinct from the receiver; not applicable when none").label("Sender"),
        ColumnSpec::new("description", CellKind::Text, "The event's localised description from the recording's own event definitions; not applicable when none; not recorded or partial naming why").label("Description"),
        ColumnSpec::new("art", CellKind::Art, "The event's picture sprite handle from the recording's event and sprite definitions; empty when absent or refused").label("Icon"),
        ColumnSpec::new("letter", CellKind::Text, "The chosen option's letter from its recorded ordinal (A for the first option); not applicable while awaiting a choice; not recorded when the ordinal was not recorded").label("Option"),
        ColumnSpec::new("token", CellKind::Text, "The event's recorded token; not recorded naming why").label("Token"),
        ColumnSpec::new("expires", CellKind::Value, "The game hour the game's pending event falls due, from the game's pending-event registry when it fired; the game removes an unanswered event at its first daily check after that hour; not applicable for an event that offers no choice; not recorded naming why").label("Expires"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose feed events are not complete, or that no session recorded, is dark: the log places it as a gap, and an event still awaiting a choice has its choice not recorded from then until its next recorded event; an event still awaiting when a session joins the one before it goes on in the joining session when the game it took up still holds the same pending event, and is not recorded, naming the join, when it does not; an option chosen for an event fired before the branch is begun as its own occurrence, saying so; an event the recording never saw the game hold for a choice has its choice not recorded naming why; when an event definition, title, description or option text is absent, ambiguous or uses unexpanded scripted text, the cell is partial or not recorded naming why",
};

pub static CHOICES_DATASET: StreamDataset = StreamDataset { descriptor: &CHOICES, inputs: &CHOICE_INPUTS, kind: Kind::Log, seed: Seed::BranchStart, open: open_choices };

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
    pub const PP_COST: usize = 9;
    pub const CP_COST: usize = 10;
    pub const ART: usize = 11;
    pub const PLACE: usize = 12;
    pub const TOKEN: usize = 13;
    pub const PRICE: usize = 14;
}

pub mod choice {
    pub const DATE: usize = 0;
    pub const NAME: usize = 1;
    pub const KIND: usize = 2;
    pub const RECEIVER: usize = 3;
    pub const OPTION: usize = 4;
    pub const RESOLVED: usize = 5;
    pub const COUNTRY: usize = 6;
    pub const SENDER: usize = 7;
    pub const DESCRIPTION: usize = 8;
    pub const ART: usize = 9;
    pub const LETTER: usize = 10;
    pub const TOKEN: usize = 11;
    pub const EXPIRES: usize = 12;
}

fn open_decisions(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(FeedLog::new(Which::Decisions, facts))
}

fn open_choices(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(FeedLog::new(Which::Choices, facts))
}

pub(crate) struct LookTracker {
    cosmetic: usize,
    party_ruling: usize,
    party_token: usize,
    ruling_parties: HashMap<u32, BTreeMap<u32, String>>,
    parties_synced: bool,
}

impl LookTracker {
    pub(crate) fn new() -> Self {
        Self {
            cosmetic: fold::column(TableId::CountryAppearance, "cosmetic_tag"),
            party_ruling: fold::column(TableId::PoliticalParties, "is_ruling"),
            party_token: fold::column(TableId::PoliticalParties, "token"),
            ruling_parties: HashMap::new(),
            parties_synced: false,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.ruling_parties.clear();
        self.parties_synced = false;
    }

    pub(crate) fn update_parties(&mut self, parties: &In<'_>) {
        if !parties.complete() {
            self.ruling_parties.clear();
            self.parties_synced = false;
            return;
        }
        let put = |map: &mut HashMap<u32, BTreeMap<u32, String>>, key: u128, token: Option<String>| {
            let country = (key >> 32) as u32;
            let party = key as u32;
            match token {
                Some(token) => {
                    map.entry(country).or_default().insert(party, token);
                }
                None => {
                    if let Some(entries) = map.get_mut(&country) {
                        entries.remove(&party);
                        if entries.is_empty() {
                            map.remove(&country);
                        }
                    }
                }
            }
        };
        let read_ruling = |slot: u32| {
            (parties.number(self.party_ruling, slot).unwrap_or(0) != 0)
                .then(|| parties.text(self.party_token, slot).and_then(utf8_nonempty).map(str::to_owned))
                .flatten()
        };
        if parties.whole || parties.moved || !self.parties_synced {
            self.ruling_parties.clear();
            for (slot, key) in parties.rows() {
                if let Some(token) = read_ruling(slot) {
                    put(&mut self.ruling_parties, key, Some(token));
                }
            }
            self.parties_synced = true;
        } else {
            for &(_, key) in parties.deleted() {
                put(&mut self.ruling_parties, key, None);
            }
            for (slot, key) in parties.touched() {
                put(&mut self.ruling_parties, key, read_ruling(slot));
            }
        }
    }

    pub(crate) fn decision_look(&self, holding: &Holding, appearance: &In<'_>, parties: &In<'_>, slot: Option<u32>, actor_id: Option<u32>) -> DecisionLook {
        let tag = slot.and_then(|s| match holding.holder(s)? {
            Holder::One { tag, .. } => Some(tag),
            Holder::Many(_) => None,
        });
        let missing = if tag.is_none() {
            Some("Decision country identity is unavailable at this hour".to_owned())
        } else if !appearance.complete() {
            Some(format!("Country appearance is unavailable ({})", appearance.refusal()))
        } else if !parties.complete() {
            Some(format!("Political parties are unavailable ({})", parties.refusal()))
        } else {
            None
        };
        let mut cosmetic = "";
        let mut ruling = "";
        if let (Some(_), None) = (tag, &missing) {
            let ids = actor_id.into_iter().chain(slot.into_iter().flat_map(|s| holding.ids_of_slot(s)));
            for id in ids {
                if cosmetic.is_empty()
                    && let Some(row) = appearance.find(u128::from(id))
                    && let Some(text) = appearance.text(self.cosmetic, row).and_then(utf8_nonempty)
                {
                    cosmetic = text;
                }
                if ruling.is_empty()
                    && let Some(group) = self.ruling_parties.get(&id).and_then(|entries| entries.values().next())
                {
                    ruling = group.as_str();
                }
                if !cosmetic.is_empty() && !ruling.is_empty() {
                    break;
                }
            }
        }
        DecisionLook { tag: tag.map(str::to_owned), missing, cosmetic: cosmetic.to_owned(), ruling: ruling.to_owned() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DecisionLook {
    tag: Option<String>,
    missing: Option<String>,
    cosmetic: String,
    ruling: String,
}

const KEY_NONE: u8 = 0;
const KEY_NO_TOKEN: u8 = 1;
const KEY_UNOPENED: u8 = 2;
const KEY_LOOKED: u8 = 3;
const KEY_AWAITING: u8 = 4;
const KEY_CHOICE: u8 = 5;
const KEY_PLACE_UNRECORDED: u8 = 6;
const KEY_STATE: u8 = 7;
const CHILD_OPTION: &[&str] = &["option"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unanswered {
    Awaiting,
    Expired,
    NoOptions,
    Unseen,
}

impl Unanswered {
    const ALL: [Self; 4] = [Self::Awaiting, Self::Expired, Self::NoOptions, Self::Unseen];

    fn why(self) -> Reason {
        match self {
            Self::Awaiting => label(AWAITING),
            Self::Expired => reason(EXPIRED),
            Self::NoOptions => reason(NO_OPTIONS),
            Self::Unseen => reason(UNSEEN),
        }
    }

    fn value(self) -> TextValue {
        match self {
            Self::Unseen => TextValue::NotRecorded(self.why()),
            _ => TextValue::NotApplicable(self.why()),
        }
    }

    fn key(self) -> NameKey {
        NameKey::List(vec![NameKey::Code(KEY_STATE), NameKey::Code(self as u8)])
    }

    fn hour(self) -> Cell {
        Cell::Value(match self {
            Self::Unseen => Value::NotRecorded(self.why()),
            _ => Value::NotApplicable(self.why()),
        })
    }
}

fn unanswered_cells(occurrence: &mut Occurrence) {
    let state = match occurrence.card_status {
        Some(CardStatus::Active) => Unanswered::Awaiting,
        Some(CardStatus::TimedOut) => Unanswered::Expired,
        _ => return,
    };
    let lost = occurrence.unread.as_deref().filter(|why| *why != OPENED_BEFORE && state == Unanswered::Awaiting);
    let key = lost.map_or_else(|| state.key(), unread_key);
    if state == Unanswered::Awaiting {
        occurrence.cells[choice::RESOLVED] = Cell::Value(lost.map_or_else(|| Value::NotApplicable(label(AWAITING)), |why| Value::NotRecorded(reason(why))));
    }
    occurrence.cells[choice::OPTION] = Cell::Text(unanswered_value(&key).expect("a state key reads"));
    occurrence.cells[choice::LETTER] = Cell::Text(unanswered_value(&key).expect("a state key reads"));
    if let NameKey::List(named) = &mut occurrence.named
        && let Some(option) = named.get_mut(1)
    {
        *option = key;
    }
}

fn unread_key(why: &str) -> NameKey {
    NameKey::List(vec![NameKey::Code(KEY_STATE), NameKey::Recorded(Arc::from(why))])
}

fn unanswered_value(key: &NameKey) -> Option<TextValue> {
    match key.list() {
        [NameKey::Code(KEY_AWAITING)] => Some(TextValue::NotApplicable(reason(NO_CHOICE))),
        [NameKey::Code(KEY_STATE), NameKey::Code(code)] => Unanswered::ALL.get(usize::from(*code)).map(|state| state.value()),
        [NameKey::Code(KEY_STATE), why] => Some(TextValue::NotRecorded(reason(why.text()?))),
        _ => None,
    }
}

pub fn child_columns(_: &NameKey) -> Option<&'static [&'static str]> {
    Some(CHILD_OPTION)
}

pub fn child_named(facts: &Facts, key: &NameKey) -> Option<Vec<Cell>> {
    let (option, fired) = match key.list() {
        [token, ordinal, fired] => (std::borrow::Cow::Owned(NameKey::List(vec![token.clone(), ordinal.clone()])), occurrence::fired_ref(fired)?),
        _ => (std::borrow::Cow::Borrowed(key), None),
    };
    Some(vec![option_cell(&facts.definitions, Naming::fired(&facts.names, &facts.scripted, fired), &option)?])
}
const UNOPENED: &str = "Decision names were not read";

fn optional_text(text: Option<&str>) -> NameKey {
    text.map_or(NameKey::Code(KEY_NONE), |text| NameKey::Recorded(Arc::from(text)))
}

fn text_of_key(key: &NameKey) -> Option<Option<&str>> {
    match key {
        NameKey::Code(KEY_NONE) => Some(None),
        other => other.text().map(Some),
    }
}

impl DecisionLook {
    fn key(&self) -> [NameKey; 4] {
        [optional_text(self.tag.as_deref()), optional_text(self.missing.as_deref()), NameKey::Recorded(Arc::from(self.cosmetic.as_str())), NameKey::Recorded(Arc::from(self.ruling.as_str()))]
    }

    fn of_key(key: &[NameKey]) -> Option<DecisionLook> {
        let [tag, missing, cosmetic, ruling] = key else { return None };
        Some(DecisionLook {
            tag: text_of_key(tag)?.map(str::to_owned),
            missing: text_of_key(missing)?.map(str::to_owned),
            cosmetic: cosmetic.text()?.to_owned(),
            ruling: ruling.text()?.to_owned(),
        })
    }

    fn text(&self, definitions: &Definitions, naming: Naming<'_>, token: &str) -> TextValue {
        if let (Some(tag), None) = (&self.tag, &self.missing) {
            return match definitions.decision_name_key(token, tag, &self.cosmetic, &self.ruling) {
                Ok(Some(key)) => naming.text(&key),
                Ok(None) => TextValue::NotRecorded(reason("The decision is not defined in the recording's content")),
                Err(why) => TextValue::NotRecorded(reason(&why)),
            };
        }
        let missing_why = self.missing.as_deref().unwrap_or("Decision naming inputs were unavailable at this hour");
        match definitions.decision_name_key(token, self.tag.as_deref().unwrap_or(""), "", "") {
            Ok(Some(key)) => match naming.text(&key) {
                TextValue::Known(text) => TextValue::Partial {
                    text,
                    reason: reason(&format!("{missing_why}; decision name overrides could not be checked")),
                    bound: Bound::Partial,
                },
                other => other,
            },
            Ok(None) => TextValue::NotRecorded(reason("The decision is not defined in the recording's content")),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        }
    }
}

pub(crate) fn decision_category(definitions: &Definitions, naming: Naming<'_>, token: &str) -> Cell {
    Cell::Text(match definitions.decision(token) {
        Ok(Some(decision)) => naming.text(&decision.category),
        Ok(None) => TextValue::NotRecorded(reason("The decision is not defined in the recording's content")),
        Err(why) => TextValue::NotRecorded(reason(&why)),
    })
}

pub(crate) fn decision_key(token: Option<&str>, look: Option<&DecisionLook>) -> NameKey {
    match (token, look) {
        (Some(token), Some(look)) => {
            let mut key = vec![NameKey::Code(KEY_LOOKED), NameKey::Spelling(Arc::from(token))];
            key.extend(look.key());
            NameKey::List(key)
        }
        (Some(token), None) => NameKey::List(vec![NameKey::Code(KEY_UNOPENED), NameKey::Spelling(Arc::from(token))]),
        (None, _) => NameKey::Code(KEY_NO_TOKEN),
    }
}

fn token_cell(token: Option<&str>) -> Cell {
    Cell::Text(token.and_then(|token| Text::new(token).ok()).map_or_else(|| TextValue::NotRecorded(reason(NO_TOKEN)), TextValue::Known))
}

fn place_key(edge: &Edge) -> NameKey {
    match (edge.country_target, edge.numeric_target) {
        (Some(_), _) | (None, None) => NameKey::Code(KEY_NONE),
        (None, Some(state)) => u64::try_from(state).ok().filter(|&state| state > 0).map_or(NameKey::Code(KEY_PLACE_UNRECORDED), NameKey::Id),
    }
}

fn place_cell(definitions: &Definitions, names: &Names, key: &NameKey) -> Option<Cell> {
    Some(Cell::Text(match key {
        NameKey::Code(KEY_NONE) => TextValue::NotApplicable(label(NO_PLACE)),
        NameKey::Code(KEY_PLACE_UNRECORDED) => TextValue::NotRecorded(reason(PLACE_NOT_RECORDED)),
        NameKey::Id(state) => dataset::definitions::state_template_name(u32::try_from(*state).ok()?, names, definitions),
        _ => return None,
    }))
}

fn decision_key_token(key: &NameKey) -> Option<Option<&str>> {
    match key.list() {
        [NameKey::Code(KEY_NO_TOKEN)] => Some(None),
        [NameKey::Code(KEY_UNOPENED | KEY_LOOKED), token, ..] => token.text().map(Some),
        _ => None,
    }
}

pub(crate) fn decision_name_and_art(definitions: &Definitions, naming: Naming<'_>, key: &NameKey) -> Option<(TextValue, Cell)> {
    let (token, name) = match key.list() {
        [NameKey::Code(KEY_NO_TOKEN)] => return Some((TextValue::NotRecorded(reason(NO_TOKEN)), Cell::Empty)),
        [NameKey::Code(KEY_UNOPENED), token] => (token.text()?, TextValue::NotRecorded(reason(UNOPENED))),
        [NameKey::Code(KEY_LOOKED), token, look @ ..] => {
            let token = token.text()?;
            (token, DecisionLook::of_key(look)?.text(definitions, naming, token))
        }
        _ => return None,
    };
    let art = decision_art(definitions, token, &name);
    Some((name, art))
}

pub(crate) fn decision_cells(definitions: &Definitions, naming: Naming<'_>, owner: Naming<'_>, key: &NameKey) -> Option<(TextValue, Cell, Cell)> {
    let (token, name) = match key.list() {
        [NameKey::Code(KEY_NO_TOKEN)] => return Some((TextValue::NotRecorded(reason(NO_TOKEN)), Cell::Text(TextValue::NotRecorded(reason(NO_TOKEN))), Cell::Empty)),
        [NameKey::Code(KEY_UNOPENED), token] => (token.text()?, TextValue::NotRecorded(reason(UNOPENED))),
        [NameKey::Code(KEY_LOOKED), token, look @ ..] => {
            let token = token.text()?;
            (token, DecisionLook::of_key(look)?.text(definitions, naming, token))
        }
        _ => return None,
    };
    let art = decision_art(definitions, token, &name);
    Some((name, decision_category(definitions, owner, token), art))
}

pub(crate) fn highlights(definitions: &Definitions, token: Option<&str>) -> bool {
    !token.is_some_and(|token| matches!(definitions.decision(token), Ok(Some(decision)) if !decision.state_in_title))
}

pub(crate) fn decision_scope(definitions: &Definitions, token: Option<&str>, actor: Option<u32>, country: Option<Option<u32>>, state: Option<i64>) -> DecisionScope {
    let aim = match (country, state.and_then(|state| u32::try_from(state).ok()).filter(|&state| state > 0)) {
        (Some(target), _) => Aim::Country(target),
        (None, Some(state)) => Aim::State(state),
        (None, None) => Aim::Untargeted,
    };
    DecisionScope { actor, aim, highlights: highlights(definitions, token) }
}

fn price_cell(definitions: &Definitions, token: Option<&str>) -> Cell {
    match token.and_then(|token| definitions.decision(token).ok().flatten()).and_then(|decision| decision.cost) {
        Some(cost) if cost.is_zero() => Cell::Value(Value::Zero),
        Some(cost) => Cell::Value(Value::known(cost)),
        None => Cell::Value(Value::NotApplicable(label(decisions::NO_SELECTION_COST))),
    }
}

fn decision_named_cells(definitions: &Definitions, names: &Names, scripted: &Scripted, key: &NameKey) -> Option<[Cell; 6]> {
    let (decision, place, fired, owner) = match key.list() {
        [decision, place] => (decision, place, None, None),
        [decision, place, fired, owner] => (decision, place, occurrence::fired_ref(fired)?, occurrence::fired_ref(owner)?),
        _ => return None,
    };
    let (name, category, art) = decision_cells(definitions, Naming::fired(names, scripted, fired), Naming::fired(names, scripted, owner), decision)?;
    let token = decision_key_token(decision)?;
    Some([Cell::Text(name), category, art, place_cell(definitions, names, place)?, token_cell(token), price_cell(definitions, token)])
}

pub fn decisions_named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    Some(Named::Cells(decision_named_cells(&facts.definitions, &facts.names, &facts.scripted, key?)?.into()))
}

fn event_cells(definitions: &Definitions, naming: Naming<'_>, token: Option<&str>) -> (Cell, Cell, Cell) {
    match token {
        Some(token) => {
            let (title, description, art) = resolve_event_title_description_art(definitions, naming, token);
            let description = description.map_or_else(|| Cell::Text(TextValue::NotApplicable(reason(NO_DESCRIPTION))), Cell::Text);
            (Cell::Text(title), description, art)
        }
        None => (Cell::Text(TextValue::NotRecorded(reason(NO_TOKEN))), Cell::Text(TextValue::NotRecorded(reason(NO_TOKEN))), Cell::Empty),
    }
}

pub(crate) const WINDOW_UNSEEN: NameKey = NameKey::Code(WINDOW_UNKNOWN);

pub(crate) fn window_decided(verdict: Option<u32>) -> NameKey {
    let Some(verdict) = verdict.and_then(WindowVerdict::from_code) else { return WINDOW_UNSEEN };
    match verdict {
        WindowVerdict::Requested | WindowVerdict::ExistingInstance | WindowVerdict::AlreadyOpen => WINDOW_UNSEEN,
        WindowVerdict::AiControlled
        | WindowVerdict::HiddenOrAiControlled
        | WindowVerdict::NotViewingCountry
        | WindowVerdict::SenderExcluded
        | WindowVerdict::PlayerRestrictedNotMajor
        | WindowVerdict::PlayerRestrictedOptionTrigger => NameKey::Code(WINDOW_NOT_SHOWN),
    }
}

pub(crate) fn window_shown(shown: &EventPresentation, token: Option<&str>) -> Option<NameKey> {
    if token.is_some_and(|token| shown.token != Recorded::Value(token.as_bytes().to_vec())) {
        return None;
    }
    let Recorded::Value(bytes) = &shown.description else { return None };
    let text = std::str::from_utf8(bytes).ok().map(str::trim).filter(|text| !text.is_empty())?;
    Some(NameKey::Recorded(Arc::from(text)))
}

pub(crate) fn described(definitions: &Definitions, token: Option<&str>, description: TextValue, window: &NameKey) -> TextValue {
    match window {
        NameKey::Recorded(text) => Text::new(text.trim()).map_or(description, TextValue::Known),
        NameKey::Code(WINDOW_NOT_SHOWN) if token.is_some_and(|token| matches!(definitions.event(token), Ok(Some(event)) if event.description_key.is_err())) => TextValue::NotApplicable(reason(NOT_WRITTEN)),
        _ => description,
    }
}

fn described_cell(definitions: &Definitions, token: Option<&str>, description: Cell, window: &NameKey) -> Cell {
    match description {
        Cell::Text(text) => Cell::Text(described(definitions, token, text, window)),
        other => other,
    }
}

fn opened_before_title(title: &Cell) -> Cell {
    match title {
        Cell::Text(TextValue::Known(text)) => Cell::Text(TextValue::Partial { text: text.clone(), reason: reason(OPENED_BEFORE), bound: Bound::Partial }),
        Cell::Text(TextValue::Partial { text, reason: why, bound }) => Cell::Text(TextValue::Partial { text: text.clone(), reason: reason(&format!("{}; {OPENED_BEFORE}", why.as_str())), bound: *bound }),
        other => other.clone(),
    }
}

pub(crate) fn option_key(token: Option<&str>, ordinal: Option<i64>) -> NameKey {
    let ordinal = ordinal.and_then(|ordinal| u64::try_from(ordinal).ok()).map_or(NameKey::Code(KEY_NONE), NameKey::Id);
    NameKey::List(vec![optional_text(token), ordinal])
}

pub fn option_letter(ordinal: u64) -> String {
    let mut letters = Vec::new();
    let mut at = ordinal.saturating_add(1);
    while at > 0 {
        letters.push(char::from(b'A' + u8::try_from((at - 1) % 26).unwrap_or(0)));
        at = (at - 1) / 26;
    }
    letters.iter().rev().collect()
}

fn letter_cell(key: &NameKey) -> Option<Cell> {
    if let Some(value) = unanswered_value(key) {
        return Some(Cell::Text(value));
    }
    Some(Cell::Text(match key.list() {
        [_, NameKey::Code(KEY_NONE)] => TextValue::NotRecorded(reason(NO_OPTION)),
        [_, NameKey::Id(ordinal)] => text_known(&option_letter(*ordinal)),
        _ => return None,
    }))
}

pub(crate) fn option_cell(definitions: &Definitions, naming: Naming<'_>, key: &NameKey) -> Option<Cell> {
    if let Some(value) = unanswered_value(key) {
        return Some(Cell::Text(value));
    }
    Some(match key.list() {
        [token, ordinal] => {
            let ordinal = match ordinal {
                NameKey::Code(KEY_NONE) => None,
                NameKey::Id(ordinal) => Some(i64::try_from(*ordinal).ok()?),
                _ => return None,
            };
            Cell::Text(resolve_event_option(definitions, naming, text_of_key(token)?, ordinal))
        }
        _ => return None,
    })
}

pub(crate) fn event_hidden(definitions: &Definitions, token: &str) -> bool {
    definitions.event_hidden(token)
}

pub fn choice_hidden(facts: &Facts, key: &NameKey) -> bool {
    match key.list() {
        [NameKey::Code(KEY_CHOICE), event, ..] => text_of_key(event).flatten().is_some_and(|token| event_hidden(&facts.definitions, token)),
        _ => false,
    }
}

pub fn choices_named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let (event, opened, option, fired, window) = match key?.list() {
        [NameKey::Code(KEY_CHOICE), event, NameKey::Code(opened), option] => (event, opened, option, None, &WINDOW_UNSEEN),
        [NameKey::Code(KEY_CHOICE), event, NameKey::Code(opened), option, fired] => (event, opened, option, occurrence::fired_ref(fired)?, &WINDOW_UNSEEN),
        [NameKey::Code(KEY_CHOICE), event, NameKey::Code(opened), option, fired, window] => (event, opened, option, occurrence::fired_ref(fired)?, window),
        _ => return None,
    };
    let naming = Naming::fired(&facts.names, &facts.scripted, fired);
    let (title, description, art) = event_cells(&facts.definitions, naming, text_of_key(event)?);
    let description = described_cell(&facts.definitions, text_of_key(event)?, description, window);
    let title = if *opened == 0 { title } else { opened_before_title(&title) };
    Some(Named::Cells(vec![title, option_cell(&facts.definitions, naming, option)?, description, art, letter_cell(option)?, token_cell(text_of_key(event)?)]))
}

pub(crate) struct HistoryReader {
    generation: usize,
    read_hour: usize,
    coverage: usize,
    events: usize,
    script_refusals: usize,
    script_tokens: usize,
}

pub(crate) struct DecodedHistory {
    generation: u64,
    read_hour: i32,
    coverage: EventFeedCoverage,
    script_refusals: u8,
    refused_actors: HashSet<(u64, u32)>,
    by_seq: HashMap<(u64, u64), Option<usize>>,
    events: Vec<EventFeedEvent>,
}

impl HistoryReader {
    pub(crate) fn new() -> Self {
        Self {
            generation: fold::column(TableId::EventFeedHistory, "generation"),
            read_hour: fold::column(TableId::EventFeedHistory, "read_hour"),
            coverage: fold::column(TableId::EventFeedHistory, "coverage"),
            events: fold::column(TableId::EventFeedHistory, "events"),
            script_refusals: fold::column(TableId::EventFeedHistory, "script_refusals"),
            script_tokens: fold::column(TableId::EventFeedHistory, "script_tokens"),
        }
    }

    fn tokens<'h>(&self, history: &In<'h>) -> &'h [u8] {
        history.find(0).and_then(|row| history.text(self.script_tokens, row)).unwrap_or_default()
    }

    pub(crate) fn unread(history: &In<'_>) -> bool {
        !history.complete() || history.find(0).is_none()
    }

    fn decode_pack(&self, history: &In<'_>) -> Result<DecodedHistory, &'static str> {
        let Some(row) = history.find(0).filter(|_| !Self::unread(history)) else {
            return Err(decisions::EVENT_FEED_HISTORY_NOT_RECORDED);
        };
        let generation = history.number(self.generation, row).map(|n| n as u64).ok_or(decisions::EVENT_FEED_HISTORY_INCOMPLETE)?;
        let read_hour = history.number(self.read_hour, row).and_then(|n| i32::try_from(n).ok()).ok_or(decisions::EVENT_FEED_HISTORY_INCOMPLETE)?;
        let coverage = history
            .opaque::<EventFeedCoverage>(self.coverage, row)
            .and_then(Result::ok)
            .ok_or(decisions::EVENT_FEED_HISTORY_INCOMPLETE)?;
        let script_refusals = history.number(self.script_refusals, row).and_then(|n| u8::try_from(n).ok()).ok_or(decisions::EVENT_FEED_HISTORY_INCOMPLETE)?;
        let bytes = history.list(self.events, row).ok_or(decisions::EVENT_FEED_HISTORY_INCOMPLETE)?;
        let stub = EventFeedHistoryRow { generation, read_hour, ..EventFeedHistoryRow::default() };
        let mut decoder = Decoder::new(bytes);
        let events = history_columns::decode(&stub, &mut decoder).map_err(|_| decisions::EVENT_FEED_HISTORY_INCOMPLETE)?;
        decoder.finish().map_err(|_| decisions::EVENT_FEED_HISTORY_INCOMPLETE)?;
        let mut refused_actors = HashSet::new();
        let mut by_seq: HashMap<(u64, u64), Option<usize>> = HashMap::with_capacity(events.len());
        for (idx, ev) in events.iter().enumerate() {
            if matches!(
                ev.script.and_then(|script| script.change),
                Some(EventFeedScriptChange::Decision(change))
                    if matches!(change.operation, Operation::Refused | Operation::Invalidate)
            ) {
                refused_actors.insert((ev.generation, ev.actor.id));
            }
            by_seq
                .entry((ev.generation, ev.sequence))
                .and_modify(|slot| *slot = None)
                .or_insert(Some(idx));
        }
        Ok(DecodedHistory { generation, read_hour, coverage, script_refusals, refused_actors, by_seq, events })
    }

    #[expect(clippy::too_many_arguments, reason = "Decision lifecycle lookup checks the event's generation, sequence, read hour, actor, instance and lifecycle against the history pack")]
    pub(crate) fn resolve(
        &self,
        history: &In<'_>,
        cache: &mut Option<Result<DecodedHistory, &'static str>>,
        generation: u64,
        sequence: u64,
        read_hour: i32,
        kind: u8,
        actor_id: Option<u32>,
        event_instance: Option<u32>,
        event_lifecycle: Option<i32>,
    ) -> Lifecycle {
        let Some(actor_id) = actor_id else {
            return Lifecycle::NotRecorded { reason: decisions::DECISION_OCCURRENCE_NOT_FOUND };
        };
        let pack = match cache.get_or_insert_with(|| self.decode_pack(history)) {
            Ok(pack) => pack,
            Err(why) => return Lifecycle::NotRecorded { reason: why },
        };
        if pack.generation != generation
            || pack.read_hour != read_hour
            || pack.coverage != EventFeedCoverage::Complete
            || pack.script_refusals != 0
        {
            return Lifecycle::NotRecorded { reason: decisions::EVENT_FEED_HISTORY_INCOMPLETE };
        }
        if pack.refused_actors.contains(&(generation, actor_id)) {
            return Lifecycle::NotRecorded { reason: decisions::COUNTRY_DECISION_STATE_REFUSED };
        }
        let Some(&Some(idx)) = pack.by_seq.get(&(generation, sequence)) else {
            return Lifecycle::NotRecorded { reason: decisions::DECISION_OCCURRENCE_NOT_FOUND };
        };
        let ev = &pack.events[idx];
        if ev.source as u8 != kind || ev.actor.id != actor_id {
            return Lifecycle::NotRecorded { reason: decisions::DECISION_OCCURRENCE_NOT_FOUND };
        }
        let Some(script) = ev.script else {
            return Lifecycle::NotRecorded { reason: decisions::DECISION_CONTAINER_NOT_RECORDED };
        };
        let change = match script.change {
            Some(EventFeedScriptChange::Decision(change)) => Some(change),
            Some(_) => return Lifecycle::NotRecorded { reason: decisions::DECISION_CONTAINER_NOT_RECORDED },
            None => None,
        };
        let expects_lifecycle = matches!(kind, TIMED_OUT | COMPLETED | ACTIVATED | DURATION_CHANGED);
        decisions::resolve_lifecycle_change(
            change.map(|c| c.container),
            change.is_some_and(|c| matches!(c.operation, Operation::Store | Operation::Update | Operation::PassCut)),
            expects_lifecycle,
            event_instance,
            script.instance,
            event_lifecycle,
            script.lifecycle,
            read_hour,
        )
    }
}

fn event_art(picture: Result<Option<String>, String>, short: &str) -> Cell {
    match picture {
        Ok(Some(pic)) => Cell::Art(dataset::art::sprite(&pic, short)),
        Ok(None) => Cell::Empty,
        Err(why) => Cell::Art(dataset::art::unknown(dataset::art::EVENT_UNKNOWN, short, &why)),
    }
}

fn event_title(title_key: Result<Option<String>, String>, naming: Naming<'_>, token: &str) -> TextValue {
    match title_key {
        Ok(Some(key)) => naming.text(&key),
        Ok(None) => keyed(token),
        Err(why) => partial(token, &why),
    }
}

fn event_description(description_key: Result<Option<String>, String>, naming: Naming<'_>) -> Option<TextValue> {
    match description_key {
        Ok(Some(key)) => Some(naming.text(&key)),
        Ok(None) => None,
        Err(why) => Some(TextValue::NotRecorded(reason(&why))),
    }
}

pub(crate) fn resolve_event_title_art(definitions: &Definitions, naming: Naming<'_>, token: &str) -> (TextValue, Cell) {
    match definitions.event(token) {
        Ok(Some(ev)) => {
            let title = event_title(ev.title_key, naming, token);
            let short = title.text().map_or(token, |t| t.as_str());
            let art = event_art(ev.picture, short);
            (title, art)
        }
        Ok(None) => (partial(token, "This event is not in the recording's game content"), Cell::Empty),
        Err(why) => (partial(token, &why), Cell::Empty),
    }
}

pub(crate) fn resolve_event_description(definitions: &Definitions, naming: Naming<'_>, token: &str) -> Option<TextValue> {
    match definitions.event(token) {
        Ok(Some(ev)) => event_description(ev.description_key, naming),
        Ok(None) => Some(TextValue::NotRecorded(reason("This event is not in the recording's game content"))),
        Err(why) => Some(TextValue::NotRecorded(reason(&why))),
    }
}

pub(crate) fn resolve_event_title_description_art(definitions: &Definitions, naming: Naming<'_>, token: &str) -> (TextValue, Option<TextValue>, Cell) {
    match definitions.event(token) {
        Ok(Some(ev)) => {
            let title = event_title(ev.title_key, naming, token);
            let description = event_description(ev.description_key, naming);
            let short = title.text().map_or(token, |t| t.as_str());
            let art = event_art(ev.picture, short);
            (title, description, art)
        }
        Ok(None) => {
            let why = "This event is not in the recording's game content";
            (partial(token, why), Some(TextValue::NotRecorded(reason(why))), Cell::Empty)
        }
        Err(why) => (partial(token, &why), Some(TextValue::NotRecorded(reason(&why))), Cell::Empty),
    }
}

pub(crate) fn resolve_event_option_at(definitions: &Definitions, naming: Naming<'_>, token: &str, ordinal: u64, count: u64) -> Option<TextValue> {
    Some(match definitions.event(token) {
        Ok(Some(ev)) if ev.option_keys.len() as u64 == count => {
            let index = usize::try_from(ordinal).ok()?;
            let key = ev.option_keys.get(index)?;
            let fallback = format!("Option {}", index + 1);
            match key {
                Ok(Some(key)) => naming.text(key),
                Ok(None) => partial(&fallback, "This event option has no name in the recording's game content"),
                Err(why) => partial(&fallback, why),
            }
        }
        Ok(Some(ev)) => TextValue::NotRecorded(reason(&format!("The recording's content gives this event {} options where its window was built with {count}", ev.option_keys.len()))),
        Ok(None) => TextValue::NotRecorded(reason("This event is not in the recording's game content")),
        Err(why) => TextValue::NotRecorded(reason(&why)),
    })
}

pub(crate) fn resolve_event_option(definitions: &Definitions, naming: Naming<'_>, token: Option<&str>, ordinal: Option<i64>) -> TextValue {
    let Some(ord) = ordinal.filter(|&o| o >= 0) else {
        return TextValue::NotRecorded(reason(NO_OPTION));
    };
    let fallback = format!("Option {}", ord + 1);
    let Some(token) = token else {
        return partial(&fallback, NO_TOKEN);
    };
    let Ok(index) = usize::try_from(ord) else {
        return partial(&fallback, "The recorded option ordinal is out of range");
    };
    match definitions.event(token) {
        Ok(Some(ev)) => match ev.option_keys.get(index) {
            Some(Ok(Some(key))) => naming.text(key),
            Some(Ok(None)) => partial(&fallback, "This event option has no name in the recording's game content"),
            Some(Err(why)) => partial(&fallback, why),
            None => partial(&fallback, "This event option is not in the recording's game content"),
        },
        Ok(None) => partial(&fallback, "This event is not in the recording's game content"),
        Err(why) => partial(&fallback, &why),
    }
}

pub(crate) fn decision_art(definitions: &Definitions, token: &str, name: &TextValue) -> Cell {
    let short = name.text().map_or(token, |t| t.as_str());
    match definitions.decision_icon(token) {
        Ok(Some(sprite)) => Cell::Art(dataset::art::standing_in(dataset::art::DECISION_UNKNOWN, dataset::art::sprite(&sprite, short))),
        Ok(None) => Cell::Art(dataset::art::sprite(dataset::art::DECISION_UNKNOWN, short)),
        Err(why) => Cell::Art(dataset::art::unknown(dataset::art::DECISION_UNKNOWN, short, &why)),
    }
}

pub(crate) fn read_optional_i64(rows: &In<'_>, column: usize, slot: u32) -> Option<Option<i64>> {
    if !rows.recorded(column, slot) {
        None
    } else {
        Some(rows.number(column, slot))
    }
}

pub(crate) fn cost_cell(cost: CurrencyCost) -> Cell {
    match cost {
        CurrencyCost::NoSelectionCost => Cell::Value(Value::NotApplicable(label(decisions::NO_SELECTION_COST))),
        CurrencyCost::NotApplicable(why) => Cell::Value(Value::NotApplicable(reason(why))),
        CurrencyCost::NotRecorded(why) => Cell::Value(Value::NotRecorded(reason(why))),
        CurrencyCost::Known(raw) => Fixed::new(raw, 5).map_or_else(
            |_| Cell::Value(Value::NotRecorded(reason("The recorded decision power cost is out of range"))),
            |fixed| Cell::Value(Value::known(fixed)),
        ),
        CurrencyCost::Partial { spent_raw, reason: why } => Fixed::new(spent_raw, 5).map_or_else(
            |_| Cell::Value(Value::NotRecorded(reason(why))),
            |fixed| Cell::Value(Value::partial(fixed, reason(why), Bound::Partial)),
        ),
    }
}

pub(crate) fn lifecycle_text(state: Lifecycle) -> Option<TextValue> {
    match state {
        Lifecycle::Active => Some(text_known(ACTIVE)),
        Lifecycle::Available => Some(text_known(AVAILABLE_WORD)),
        Lifecycle::Completed => Some(text_known(DONE)),
        Lifecycle::Failed { .. } => Some(text_known(FAILED_WORD)),
        Lifecycle::Aborted => Some(text_known(ABORTED_WORD)),
        Lifecycle::ReEnableCooldown => Some(text_known(REENABLE_COOLDOWN_WORD)),
        Lifecycle::Unsupported { raw } => Some(partial(&format!("Unsupported (state {raw})"), "The decision's native lifecycle state is unsupported")),
        Lifecycle::NotApplicable { .. } => None,
        Lifecycle::NotRecorded { reason: why } => Some(TextValue::NotRecorded(reason(why))),
    }
}

fn utf8_nonempty(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes).ok().filter(|text| !text.is_empty())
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
    actor_slot: Option<u32>,
    target: Option<u32>,
    target_slot: Option<u32>,
    token: Option<String>,
    days: Option<i64>,
    opener: Option<u64>,
    option: Option<i64>,
    country_target: Option<u32>,
    numeric_target: Option<i64>,
    instance: Option<u32>,
    lifecycle: Option<i32>,
    political_power: Option<Option<i64>>,
    command_power: Option<Option<i64>>,
    scopes: Option<Vec<EventFeedScope>>,
    window: Option<u32>,
    presentation: Option<EventPresentation>,
}

#[derive(Clone, PartialEq)]
struct Occurrence {
    born: i32,
    cells: Vec<Cell>,
    children: Vec<Child>,
    token: Option<String>,
    card_status: Option<CardStatus>,
    latest_end: Option<EndKind>,
    has_timer: bool,
    has_active_edge: bool,
    has_selected_edge: bool,
    first_instance: Option<u32>,
    instance_mismatch: bool,
    end_lifecycle: Option<Lifecycle>,
    latest_lifecycle: Option<Lifecycle>,
    costs: CostAccumulator,
    readings: Vec<CostReading>,
    unread: Option<String>,
    touched: bool,
    index: Option<Vec<(u8, u64)>>,
    named: NameKey,
}

pub struct FeedLog {
    which: Which,
    out: LogOut,
    names: Arc<Names>,
    scripted: Arc<Scripted>,
    definitions: Arc<Definitions>,
    holding: Holding,
    look: LookTracker,
    history: HistoryReader,
    fields: [usize; 21],
    seen: KeptSet<u128>,
    partial_reads: Kept<i32, ()>,
    open: Kept<(u64, u64), u64>,
    occurrences: Kept<u64, Occurrence>,
    next: u64,
    first: Option<i32>,
    dark: Option<i32>,
    joined: Option<dataset::fold::Seam>,
    told: Scalars,
    keyed: Keyed,
}

const SCALARS: u8 = handover::OWN;
const SEEN: u8 = handover::OWN + 1;
const PARTIAL_READS: u8 = handover::OWN + 2;
const OPEN: u8 = handover::OWN + 3;
const OCCURRENCES: u8 = handover::OWN + 4;

const LIFECYCLE_REASONS: [&str; 7] = [
    decisions::EVENT_FEED_HISTORY_NOT_RECORDED,
    decisions::EVENT_FEED_HISTORY_INCOMPLETE,
    decisions::COUNTRY_DECISION_STATE_REFUSED,
    decisions::DECISION_OCCURRENCE_NOT_FOUND,
    decisions::DECISION_CONTAINER_NOT_RECORDED,
    decisions::DECISION_INSTANCE_MISMATCH,
    decisions::DECISION_NO_MISSION_LIFECYCLE,
];

fn put_unit(_: &(), _: &mut Writer) {}

fn unit_of(_: &mut Reader<'_>) -> Result<(), CodecError> {
    Ok(())
}

fn put_id(id: &u64, w: &mut Writer) {
    w.u64(*id);
}

fn id_of(r: &mut Reader<'_>) -> Result<u64, CodecError> {
    r.u64()
}

fn put_reason(why: &str, w: &mut Writer) {
    w.u8(LIFECYCLE_REASONS.iter().position(|known| *known == why).and_then(|at| u8::try_from(at).ok()).unwrap_or(u8::MAX));
}

fn reason_of(r: &mut Reader<'_>) -> Result<&'static str, CodecError> {
    let tag = r.u8()?;
    LIFECYCLE_REASONS.get(usize::from(tag)).copied().ok_or(CodecError::BadTag(tag))
}

fn put_lifecycle(lifecycle: &Lifecycle, w: &mut Writer) {
    match *lifecycle {
        Lifecycle::Active => w.u8(0),
        Lifecycle::Available => w.u8(1),
        Lifecycle::Completed => w.u8(2),
        Lifecycle::Failed { observed_hour } => {
            w.u8(3);
            w.i64(i64::from(observed_hour));
        }
        Lifecycle::Aborted => w.u8(4),
        Lifecycle::ReEnableCooldown => w.u8(5),
        Lifecycle::Unsupported { raw } => {
            w.u8(6);
            w.i64(i64::from(raw));
        }
        Lifecycle::NotApplicable { reason } => {
            w.u8(7);
            put_reason(reason, w);
        }
        Lifecycle::NotRecorded { reason } => {
            w.u8(8);
            put_reason(reason, w);
        }
    }
}

fn i32_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn lifecycle_of(r: &mut Reader<'_>) -> Result<Lifecycle, CodecError> {
    Ok(match r.u8()? {
        0 => Lifecycle::Active,
        1 => Lifecycle::Available,
        2 => Lifecycle::Completed,
        3 => Lifecycle::Failed { observed_hour: i32_of(r)? },
        4 => Lifecycle::Aborted,
        5 => Lifecycle::ReEnableCooldown,
        6 => Lifecycle::Unsupported { raw: i32_of(r)? },
        7 => Lifecycle::NotApplicable { reason: reason_of(r)? },
        8 => Lifecycle::NotRecorded { reason: reason_of(r)? },
        tag => return Err(CodecError::BadTag(tag)),
    })
}

fn put_status(status: &CardStatus, w: &mut Writer) {
    match *status {
        CardStatus::Active => w.u8(0),
        CardStatus::Available => w.u8(1),
        CardStatus::Taken => w.u8(2),
        CardStatus::Completed => w.u8(3),
        CardStatus::Failed => w.u8(4),
        CardStatus::Aborted => w.u8(5),
        CardStatus::Cancelled => w.u8(6),
        CardStatus::TimedOut => w.u8(7),
        CardStatus::Removed => w.u8(8),
        CardStatus::Unsupported(raw) => {
            w.u8(9);
            w.i64(i64::from(raw));
        }
    }
}

fn status_of(r: &mut Reader<'_>) -> Result<CardStatus, CodecError> {
    Ok(match r.u8()? {
        0 => CardStatus::Active,
        1 => CardStatus::Available,
        2 => CardStatus::Taken,
        3 => CardStatus::Completed,
        4 => CardStatus::Failed,
        5 => CardStatus::Aborted,
        6 => CardStatus::Cancelled,
        7 => CardStatus::TimedOut,
        8 => CardStatus::Removed,
        9 => CardStatus::Unsupported(i32_of(r)?),
        tag => return Err(CodecError::BadTag(tag)),
    })
}

fn put_end(end: &EndKind, w: &mut Writer) {
    w.u8(match end {
        EndKind::Completed => 0,
        EndKind::Cancelled => 1,
        EndKind::TimedOut => 2,
        EndKind::Removed => 3,
    });
}

fn end_of(r: &mut Reader<'_>) -> Result<EndKind, CodecError> {
    Ok(match r.u8()? {
        0 => EndKind::Completed,
        1 => EndKind::Cancelled,
        2 => EndKind::TimedOut,
        3 => EndKind::Removed,
        tag => return Err(CodecError::BadTag(tag)),
    })
}

fn put_power(power: Option<Option<i64>>, w: &mut Writer) {
    w.opt(&power, |w, value| w.opt(value, |w, value| w.i64(*value)));
}

fn power_of(r: &mut Reader<'_>) -> Result<Option<Option<i64>>, CodecError> {
    r.opt(|r| r.opt(|r| r.i64()))
}

fn put_cells(cells: &[Cell], w: &mut Writer) {
    w.list(cells, |w, cell| cell.encode(w));
}

fn text_of(r: &mut Reader<'_>) -> Result<String, CodecError> {
    Ok(r.str()?.to_string())
}

fn put_occurrence(occurrence: &Occurrence, w: &mut Writer) {
    w.i64(i64::from(occurrence.born));
    put_cells(&occurrence.cells, w);
    w.list(&occurrence.children, |w, child| {
        w.i64(i64::from(child.hour));
        put_cells(&child.cells, w);
        w.opt(&child.named, |w, key| key.put(w));
    });
    w.opt(&occurrence.token, |w, token| w.str(token));
    w.opt(&occurrence.card_status, |w, status| put_status(status, w));
    w.opt(&occurrence.latest_end, |w, end| put_end(end, w));
    w.bool(occurrence.has_timer);
    w.bool(occurrence.has_active_edge);
    w.bool(occurrence.has_selected_edge);
    w.opt(&occurrence.first_instance, |w, instance| w.u64(u64::from(*instance)));
    w.bool(occurrence.instance_mismatch);
    w.opt(&occurrence.end_lifecycle, |w, lifecycle| put_lifecycle(lifecycle, w));
    w.opt(&occurrence.latest_lifecycle, |w, lifecycle| put_lifecycle(lifecycle, w));
    w.list(&occurrence.readings, |w, reading| {
        w.bool(reading.chargeable);
        w.bool(reading.partial_read);
        put_power(reading.political, w);
        put_power(reading.command, w);
    });
    w.opt(&occurrence.unread, |w, why| w.str(why));
    w.bool(occurrence.touched);
    w.opt(&occurrence.index, |w, index| {
        w.list(index, |w, &(column, value)| {
            w.u8(column);
            w.u64(value);
        });
    });
    occurrence.named.put(w);
}

fn occurrence_of(r: &mut Reader<'_>) -> Result<Occurrence, CodecError> {
    let born = i32_of(r)?;
    let cells = r.list(Cell::decode)?;
    let children = r.list(|r| Ok(Child { hour: i32_of(r)?, cells: r.list(Cell::decode)?, named: r.opt(NameKey::take)? }))?;
    let token = r.opt(text_of)?;
    let card_status = r.opt(status_of)?;
    let latest_end = r.opt(end_of)?;
    let has_timer = r.bool()?;
    let has_active_edge = r.bool()?;
    let has_selected_edge = r.bool()?;
    let first_instance = r.opt(|r| u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber))?;
    let instance_mismatch = r.bool()?;
    let end_lifecycle = r.opt(lifecycle_of)?;
    let latest_lifecycle = r.opt(lifecycle_of)?;
    let readings = r.list(|r| Ok(CostReading { chargeable: r.bool()?, partial_read: r.bool()?, political: power_of(r)?, command: power_of(r)? }))?;
    let mut costs = CostAccumulator::default();
    for reading in &readings {
        costs.push(*reading);
    }
    Ok(Occurrence {
        born,
        cells,
        children,
        token,
        card_status,
        latest_end,
        has_timer,
        has_active_edge,
        has_selected_edge,
        first_instance,
        instance_mismatch,
        end_lifecycle,
        latest_lifecycle,
        costs,
        readings,
        unread: r.opt(text_of)?,
        touched: r.bool()?,
        index: r.opt(|r| r.list(|r| Ok((r.u8()?, r.u64()?))))?,
        named: NameKey::take(r)?,
    })
}

fn int(n: i64) -> Cell {
    Cell::Int(n)
}

fn text_known(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(NO_TOKEN)), TextValue::Known)
}

fn words(text: &str) -> Cell {
    Cell::Text(text_known(text))
}

fn absent(why: &str) -> Cell {
    Cell::Value(Value::NotApplicable(reason(why)))
}

fn keyed(key: &str) -> TextValue {
    Text::new(key).map_or_else(|_| TextValue::NotRecorded(reason(NO_TOKEN)), TextValue::Known)
}

fn partial(text: &str, why: &str) -> TextValue {
    match Text::new(text) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

fn end_kind(kind: u8) -> Option<EndKind> {
    match kind {
        COMPLETED => Some(EndKind::Completed),
        CANCELLED => Some(EndKind::Cancelled),
        TIMED_OUT => Some(EndKind::TimedOut),
        REMOVED => Some(EndKind::Removed),
        _ => None,
    }
}

fn card_status_text(status: CardStatus) -> TextValue {
    match status {
        CardStatus::Active => text_known(ACTIVE),
        CardStatus::Available => text_known(AVAILABLE_WORD),
        CardStatus::Taken => text_known(TAKEN),
        CardStatus::Completed => text_known(DONE),
        CardStatus::Failed => text_known(FAILED_WORD),
        CardStatus::Aborted => text_known(ABORTED_WORD),
        CardStatus::Cancelled => text_known(CANCELLED_WORD),
        CardStatus::TimedOut => text_known(TIMED_OUT_WORD),
        CardStatus::Removed => text_known(REMOVED_WORD),
        CardStatus::Unsupported(raw) => partial(&format!("Unsupported (state {raw})"), "The decision's native lifecycle state is unsupported"),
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
        TIMEOUT_EFFECT => "Timeout effect",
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
            scripted: Arc::clone(&facts.scripted),
            definitions: Arc::clone(&facts.definitions),
            holding: Holding::default(),
            look: LookTracker::new(),
            history: HistoryReader::new(),
            fields: FEED_FIELDS.map(|name| fold::column(TableId::FeedEvents, name)),
            seen: KeptSet::new(),
            partial_reads: Kept::new(),
            open: Kept::new(),
            occurrences: Kept::new(),
            next: 0,
            first: None,
            dark: None,
            joined: None,
            told: Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.u64(self.next);
            w.opt(&self.first, |w, first| w.i64(i64::from(*first)));
            w.opt(&self.dark, |w, dark| w.i64(i64::from(*dark)));
            w.opt(&self.joined, |w, seam| {
                w.i64(i64::from(seam.last));
                w.i64(i64::from(seam.first));
                w.i64(i64::from(seam.handed));
            });
        })
    }

    fn reset(&mut self) {
        self.holding = Holding::default();
        self.look.reset();
        for (&id, occurrence) in self.occurrences.iter() {
            self.out.close(occurrence.born, id);
        }
        self.seen.clear();
        self.partial_reads.clear();
        self.open.clear();
        self.occurrences.clear();
        self.next = 0;
        self.first = None;
        self.dark = None;
        self.joined = None;
    }

    fn read(&self, rows: &In<'_>, at: u32, key: u128) -> Option<Edge> {
        let [hour, read, kind, actor, actor_slot, target, target_slot, token, days, opener, option, country_target, instance, lifecycle, pp, cp, _, numeric_target, scopes, window, presentation] = self.fields;
        let n = |column: usize| rows.number(column, at);
        let id = |column: usize| n(column).and_then(|raw| u32::try_from(raw).ok()).filter(|&id| id != 0);
        let slot_of = |column: usize| n(column).and_then(|raw| u32::try_from(raw).ok()).filter(|&s| s != TagHolderRow::NONE);
        Some(Edge {
            key,
            hour: i32::try_from(n(hour)?).ok()?,
            read: i32::try_from(n(read)?).ok()?,
            kind: u8::try_from(n(kind)?).ok()?,
            actor: id(actor),
            actor_slot: slot_of(actor_slot),
            target: id(target),
            target_slot: slot_of(target_slot),
            token: rows.text(token, at).filter(|bytes| !bytes.is_empty()).map(|bytes| String::from_utf8_lossy(bytes).into_owned()),
            days: n(days),
            opener: n(opener).and_then(|raw| u64::try_from(raw).ok()),
            option: n(option),
            country_target: id(country_target),
            numeric_target: n(numeric_target),
            instance: n(instance).and_then(|raw| u32::try_from(raw).ok()),
            lifecycle: n(lifecycle).and_then(|raw| i32::try_from(raw).ok()),
            political_power: read_optional_i64(rows, pp, at),
            command_power: read_optional_i64(rows, cp, at),
            scopes: occurrence::scopes(rows, scopes, at),
            window: n(window).and_then(|code| u32::try_from(code).ok()),
            presentation: rows.recorded(presentation, at).then(|| rows.opaque::<Option<EventPresentation>>(presentation, at)).flatten().and_then(Result::ok).flatten(),
        })
    }

    fn wanted(&self, kind: u8) -> bool {
        match self.which {
            Which::Decisions => matches!(kind, 11..=16 | 18..=23),
            Which::Choices => matches!(kind, SCRIPT_EVENT | NEWS_EVENT | EVENT_OPTION | FeedEventRow::WINDOW_PRESENTED),
        }
    }

    fn slot(&self, recorded_slot: Option<u32>, id: Option<u32>, none: &str) -> (Cell, Option<u64>) {
        if let Some(slot) = recorded_slot
            && self.holding.held(slot)
        {
            return (int(i64::from(slot)), Some(u64::from(slot)));
        }
        let Some(id) = id else {
            return match recorded_slot {
                Some(_) => (Cell::Text(TextValue::NotRecorded(reason("This country was not held at this hour"))), None),
                None => (Cell::Text(TextValue::NotRecorded(reason(none))), None),
            };
        };
        match self.holding.slots_of_id(id).find(|&slot| self.holding.held(slot)) {
            Some(slot) => (int(i64::from(slot)), Some(u64::from(slot))),
            None => (Cell::Text(TextValue::NotRecorded(reason("This country was not held at this hour"))), None),
        }
    }

    fn birth(&mut self, at: i32, edge: &Edge, opened_before: bool, appearance: Option<&In<'_>>, parties: Option<&In<'_>>) -> u64 {
        let id = self.next;
        self.next += 1;
        let (cells, slot, named) = match self.which {
            Which::Decisions => {
                let (actor, slot) = self.slot(edge.actor_slot, edge.actor, NO_COUNTRY);
                let actor_u32 = slot.and_then(|s| u32::try_from(s).ok());
                let look = match (&edge.token, appearance, parties) {
                    (Some(_), Some(appearance), Some(parties)) => Some(self.look.decision_look(&self.holding, appearance, parties, actor_u32, edge.actor)),
                    _ => None,
                };
                let aimed = edge.country_target.map(|id| self.slot(None, Some(id), NO_TARGET).1.and_then(|slot| u32::try_from(slot).ok()));
                let scope = decision_scope(&self.definitions, edge.token.as_deref(), actor_u32, aimed, edge.numeric_target);
                let named = NameKey::List(vec![decision_key(edge.token.as_deref(), look.as_ref()), place_key(edge), occurrence::decision_key(edge.hour, scope), occurrence::country_key(edge.hour, actor_u32)]);
                let [name, category, art, place, token, price] = decision_named_cells(&self.definitions, &self.names, &self.scripted, &named).expect("a decision key the fold just made reads");
                let target = match edge.country_target {
                    Some(target_id) if Some(target_id) != edge.actor => self.slot(None, Some(target_id), NO_TARGET).0,
                    _ => match (edge.target_slot, edge.target) {
                        (Some(ts), _) if Some(u64::from(ts)) != slot => self.slot(Some(ts), edge.target, NO_TARGET).0,
                        (None, Some(tid)) if Some(tid) != edge.actor => self.slot(None, Some(tid), NO_TARGET).0,
                        _ => absent(NO_TARGET),
                    },
                };
                (
                    vec![
                        int(i64::from(edge.hour)),
                        name,
                        category,
                        actor,
                        target,
                        Cell::Empty,
                        absent("The decision has no timer"),
                        Cell::Empty,
                        Cell::Empty,
                        cost_cell(CurrencyCost::NoSelectionCost),
                        cost_cell(CurrencyCost::NoSelectionCost),
                        art,
                        place,
                        token,
                        price,
                    ],
                    slot,
                    named,
                )
            }
            Which::Choices => {
                let (recv_slot, recv_id, send_slot, send_id) = if edge.kind == EVENT_OPTION {
                    (edge.target_slot, edge.target, None, None)
                } else if edge.target_slot.is_some() || edge.target.is_some() {
                    (edge.target_slot, edge.target, edge.actor_slot, edge.actor)
                } else {
                    (edge.actor_slot, edge.actor, None, None)
                };
                let (receiver, slot) = self.slot(recv_slot, recv_id, NO_COUNTRY);
                let sender = if send_slot.is_some() || send_id.is_some() {
                    let (sender_cell, sender_slot) = self.slot(send_slot, send_id, NO_SENDER);
                    if sender_slot.is_some() && sender_slot == slot {
                        absent(NO_SENDER)
                    } else {
                        sender_cell
                    }
                } else {
                    absent(NO_SENDER)
                };
                let fired = occurrence::event_key(edge.hour, edge.scopes.as_deref(), &self.holding);
                let held = occurrence::fired_ref(&fired).flatten();
                let naming = Naming::fired(&self.names, &self.scripted, held);
                let (name, description, art) = event_cells(&self.definitions, naming, edge.token.as_deref());
                let window = window_decided(edge.window);
                let description = described_cell(&self.definitions, edge.token.as_deref(), description, &window);
                let offers = edge.token.as_deref().is_none_or(|token| !matches!(self.definitions.event(token), Ok(Some(event)) if event.option_keys.is_empty()));
                let state = if offers { Unanswered::Unseen } else { Unanswered::NoOptions };
                let unanswered = state.key();
                let option = option_cell(&self.definitions, naming, &unanswered).expect("a state key reads");
                let letter = letter_cell(&unanswered).expect("a state key reads");
                let kind = words(if edge.kind == NEWS_EVENT { "News event" } else { "Country event" });
                (
                    vec![
                        int(i64::from(edge.hour)),
                        name,
                        kind,
                        receiver,
                        option,
                        state.hour(),
                        Cell::Empty,
                        sender,
                        description,
                        art,
                        letter,
                        token_cell(edge.token.as_deref()),
                        state.hour(),
                    ],
                    slot,
                    NameKey::List(vec![optional_text(edge.token.as_deref()), unanswered, fired, window]),
                )
            }
        };
        let mut occurrence = Occurrence {
            born: at,
            cells,
            children: Vec::new(),
            token: edge.token.clone(),
            card_status: None,
            latest_end: None,
            has_timer: false,
            has_active_edge: false,
            has_selected_edge: false,
            first_instance: None,
            instance_mismatch: false,
            end_lifecycle: None,
            latest_lifecycle: None,
            costs: CostAccumulator::default(),
            readings: Vec::new(),
            unread: None,
            touched: true,
            index: Some(slot.map(|slot| vec![(self.country_column(), slot)]).unwrap_or_default()),
            named,
        };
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

    fn apply(&mut self, id: u64, edge: &Edge, lifecycle: Option<Lifecycle>, refired: bool) {
        let which = self.which;
        let partial_read = self.partial_reads.contains_key(&edge.read);
        let Some(occurrence) = self.occurrences.get_mut(&id) else { return };
        occurrence.touched = true;
        occurrence.unread = occurrence.unread.take().filter(|why| why == OPENED_BEFORE);
        if occurrence.token.is_none() && edge.token.is_some() {
            occurrence.token.clone_from(&edge.token);
        }
        match which {
            Which::Decisions => {
                if let Some(instance) = edge.instance {
                    match occurrence.first_instance {
                        None => occurrence.first_instance = Some(instance),
                        Some(first) if first != instance => occurrence.instance_mismatch = true,
                        Some(_) => {}
                    }
                }
                if let Some(end) = end_kind(edge.kind) {
                    occurrence.latest_end = Some(end);
                    occurrence.end_lifecycle = lifecycle.filter(|s| s.is_applicable());
                } else if edge.kind == ACTIVATED {
                    occurrence.latest_end = None;
                    occurrence.end_lifecycle = None;
                    occurrence.has_active_edge = true;
                } else if edge.kind == DURATION_CHANGED {
                    occurrence.has_active_edge = true;
                }
                if edge.kind == SELECTED {
                    occurrence.has_selected_edge = true;
                }
                if matches!(edge.kind, SELECTED | ACTIVATED | DURATION_CHANGED)
                    && let Some(days) = edge.days.filter(|&days| days > 0)
                {
                    occurrence.has_timer = true;
                    occurrence.cells[decision::TIMER] = Cell::Value(Value::known(Fixed::from(days)));
                    occurrence.cells[decision::TIMER_FROM] = int(i64::from(edge.hour));
                }
                if let Some(state) = lifecycle.filter(|s| s.is_applicable()) {
                    occurrence.latest_lifecycle = Some(state);
                }
                let effective_lifecycle = if occurrence.instance_mismatch {
                    Some(Lifecycle::NotRecorded { reason: decisions::DECISION_INSTANCE_MISMATCH })
                } else {
                    occurrence.end_lifecycle.or(occurrence.latest_lifecycle)
                };
                occurrence.card_status = Some(decisions::resolve_card_status(
                    occurrence.latest_end,
                    occurrence.has_timer,
                    occurrence.has_active_edge,
                    occurrence.has_selected_edge,
                    effective_lifecycle,
                ));
                let reading = CostReading {
                    chargeable: matches!(edge.kind, SELECTED | TIMEOUT_EFFECT),
                    partial_read,
                    political: edge.political_power,
                    command: edge.command_power,
                };
                occurrence.costs.push(reading);
                occurrence.readings.push(reading);
                let mut edge_cost = CostAccumulator::default();
                edge_cost.push(reading);
                let child_status = if occurrence.instance_mismatch {
                    Cell::Text(TextValue::NotRecorded(reason(decisions::DECISION_INSTANCE_MISMATCH)))
                } else {
                    match lifecycle.and_then(lifecycle_text) {
                        Some(text) if !matches!(text, TextValue::NotRecorded(_)) => Cell::Text(text),
                        _ => words(edge_word(edge.kind)),
                    }
                };
                let blank = || absent(NOT_AN_OCCURRENCE);
                occurrence.children.push(Child {
                    hour: edge.hour,
                    cells: vec![
                        int(i64::from(edge.hour)),
                        words(edge_word(edge.kind)),
                        blank(),
                        blank(),
                        blank(),
                        child_status,
                        edge.days.map_or_else(blank, |days| Cell::Value(Value::known(Fixed::from(days)))),
                        blank(),
                        Cell::Empty,
                        cost_cell(edge_cost.political()),
                        cost_cell(edge_cost.command()),
                        Cell::Empty,
                        blank(),
                        blank(),
                        Cell::Empty,
                    ],
                    named: None,
                });
            }
            Which::Choices => {
                let token = edge.token.as_deref().or(occurrence.token.as_deref());
                let (child_option, child_key) = if edge.kind == EVENT_OPTION {
                    let key = option_key(token, edge.option);
                    let fired = match occurrence.named.list() {
                        [_, _, fired, ..] => fired.clone(),
                        _ => occurrence::event_key(edge.hour, edge.scopes.as_deref(), &self.holding),
                    };
                    let held = occurrence::fired_ref(&fired).flatten();
                    let chosen = option_cell(&self.definitions, Naming::fired(&self.names, &self.scripted, held), &key).expect("an option key the fold just made reads");
                    occurrence.cells[choice::LETTER] = letter_cell(&key).expect("an option key the fold just made reads");
                    let child_key = NameKey::List(key.list().iter().cloned().chain([fired]).collect());
                    if let NameKey::List(named) = &mut occurrence.named
                        && let Some(option) = named.get_mut(1)
                    {
                        *option = key;
                    }
                    occurrence.cells[choice::OPTION] = chosen.clone();
                    occurrence.cells[choice::RESOLVED] = int(i64::from(edge.hour));
                    occurrence.card_status = Some(CardStatus::Completed);
                    (chosen, Some(child_key))
                } else {
                    (absent(NOT_AN_OCCURRENCE), None)
                };
                let blank = || absent(NOT_AN_OCCURRENCE);
                occurrence.children.push(Child {
                    hour: edge.hour,
                    cells: vec![
                        int(i64::from(edge.hour)),
                        words(if refired { FIRED_AGAIN } else { edge_word(edge.kind) }),
                        blank(),
                        blank(),
                        child_option,
                        blank(),
                        Cell::Empty,
                        blank(),
                        blank(),
                        Cell::Empty,
                        blank(),
                        blank(),
                        blank(),
                    ],
                    named: child_key,
                });
            }
        }
    }

    fn edge(
        &mut self,
        at: i32,
        edge: &Edge,
        appearance: Option<&In<'_>>,
        parties: Option<&In<'_>>,
        history: Option<&In<'_>>,
        history_cache: &mut Option<Result<DecodedHistory, &'static str>>,
    ) {
        let generation = (edge.key >> 64) as u64;
        let sequence = edge.key as u64;
        if edge.kind == FeedEventRow::WINDOW_PRESENTED {
            self.presented(edge);
            return;
        }
        let mut refired = false;
        let id = match self.which {
            Which::Decisions => {
                let opens = edge.opener.is_none();
                match edge.opener.and_then(|opener| self.open.get(&(generation, opener)).copied()).filter(|_| !opens) {
                    Some(id) => id,
                    None => {
                        let id = self.birth(at, edge, !opens, appearance, parties);
                        self.open.insert((generation, edge.opener.unwrap_or(sequence)), id);
                        id
                    }
                }
            }
            Which::Choices => {
                let pending = edge.instance.map(|instance| (generation, u64::from(instance)));
                let held = pending.and_then(|pending| self.open.get(&pending).copied());
                refired = matches!(edge.kind, SCRIPT_EVENT | NEWS_EVENT) && (held.is_some() || edge.window.and_then(WindowVerdict::from_code) == Some(WindowVerdict::ExistingInstance));
                match held {
                    Some(id) => id,
                    None => {
                        let id = self.birth(at, edge, edge.kind == EVENT_OPTION, appearance, parties);
                        if let Some(pending) = pending {
                            self.open.insert(pending, id);
                        }
                        id
                    }
                }
            }
        };
        let lifecycle = if self.which == Which::Decisions {
            history.map(|history| self.history.resolve(history, history_cache, generation, sequence, edge.read, edge.kind, edge.actor, edge.instance, edge.lifecycle))
        } else {
            None
        };
        self.apply(id, edge, lifecycle, refired);
    }

    fn darken(&mut self, hour: i32, dark: Dark) {
        self.out.dark(dark);
        if self.dark.is_some() {
            return;
        }
        self.dark = Some(hour);
        let why = format!("Feed events were not recorded from {}", format_date_time(hour));
        let active: Vec<u64> = self.occurrences.iter().filter(|(_, o)| o.card_status == Some(CardStatus::Active)).map(|(&id, _)| id).collect();
        for id in active {
            if let Some(occurrence) = self.occurrences.get_mut(&id) {
                occurrence.unread = Some(why.clone());
                occurrence.touched = true;
            }
        }
    }

    fn light(&mut self, hour: i32) {
        self.out.lit();
        let Some(first) = self.dark.take() else { return };
        let why = format!("Feed events were not recorded from {} to {}", format_date_time(first), format_date_time(hour - 1));
        let unread: Vec<u64> = self.occurrences.iter().filter(|(_, o)| o.unread.is_some() && o.card_status == Some(CardStatus::Active)).map(|(&id, _)| id).collect();
        for id in unread {
            if let Some(occurrence) = self.occurrences.get_mut(&id) {
                occurrence.unread = Some(why.clone());
                occurrence.touched = true;
            }
        }
    }

    fn settle(&mut self) {
        let which = self.which;
        let touched: Vec<u64> = self.occurrences.iter().filter(|(_, o)| o.touched).map(|(&id, _)| id).collect();
        let mut ended_any = false;
        let held: HashSet<u64> = if which == Which::Choices { self.open.iter().map(|(_, &id)| id).collect() } else { HashSet::new() };
        for id in touched {
            let Some(occurrence) = self.occurrences.get_mut(&id) else { continue };
            occurrence.touched = false;
            if which == Which::Choices {
                unanswered_cells(occurrence);
            }
            let mut cells = occurrence.cells.clone();
            if which == Which::Decisions {
                cells[decision::PP_COST] = cost_cell(occurrence.costs.political());
                cells[decision::CP_COST] = cost_cell(occurrence.costs.command());
                cells[decision::STATUS] = match (&occurrence.unread, occurrence.card_status) {
                    (Some(why), Some(CardStatus::Active)) if why != OPENED_BEFORE => Cell::Text(TextValue::NotRecorded(reason(why))),
                    (Some(why), Some(status)) if why == OPENED_BEFORE => match card_status_text(status) {
                        TextValue::Known(text) => Cell::Text(TextValue::Partial { text, reason: reason(OPENED_BEFORE), bound: Bound::Partial }),
                        TextValue::Partial { text, reason: prev, bound } => Cell::Text(TextValue::Partial { text, reason: reason(&format!("{}; {OPENED_BEFORE}", prev.as_str())), bound }),
                        other => Cell::Text(other),
                    },
                    (_, Some(status)) => Cell::Text(card_status_text(status)),
                    (_, None) => Cell::Text(TextValue::NotRecorded(reason(OPENED_BEFORE))),
                };
            } else if occurrence.unread.as_deref() == Some(OPENED_BEFORE) {
                cells[choice::NAME] = opened_before_title(&cells[choice::NAME]);
            }
            let named = match (which, occurrence.named.list()) {
                (Which::Choices, [event, option, fired, rest @ ..]) => NameKey::List(
                    [NameKey::Code(KEY_CHOICE), event.clone(), NameKey::Code(u8::from(occurrence.unread.as_deref() == Some(OPENED_BEFORE))), option.clone(), fired.clone()].into_iter().chain(rest.iter().cloned()).collect(),
                ),
                _ => occurrence.named.clone(),
            };
            self.keyed.set(&RowKey::new(id.to_string()), named);
            let children = std::mem::take(&mut occurrence.children);
            let born = occurrence.born;
            let ended = match which {
                Which::Decisions => occurrence.latest_end.is_some(),
                Which::Choices => matches!(occurrence.card_status, Some(CardStatus::Completed | CardStatus::TimedOut)) || (occurrence.card_status == Some(CardStatus::Active) && !held.contains(&id)),
            };
            match occurrence.index.take() {
                Some(index) => self.out.born(Birth { id, index, cells, children }),
                None => self.out.amend(Amendment { index: Vec::new(), born, id, cells, children }),
            }
            if ended {
                self.occurrences.remove(&id);
                self.out.close(born, id);
                ended_any = true;
            }
        }
        if ended_any {
            let occurrences = &self.occurrences;
            self.open.retain(|_, id| occurrences.contains_key(id));
        }
    }
}

impl FeedLog {
    fn presented(&mut self, edge: &Edge) {
        let Some(shown) = &edge.presentation else { return };
        let found = self.open.iter().filter(|(key, _)| key.1 == u64::from(shown.instance)).map(|(_, id)| *id).max();
        let Some(occurrence) = found.and_then(|id| self.occurrences.get_mut(&id)) else { return };
        let NameKey::List(parts) = &occurrence.named else { return };
        if parts.len() != 4 {
            return;
        }
        let Some(window) = window_shown(shown, occurrence.token.as_deref()) else { return };
        let description = described_cell(&self.definitions, occurrence.token.as_deref(), occurrence.cells[choice::DESCRIPTION].clone(), &window);
        let mut parts = parts.clone();
        parts[3] = window;
        occurrence.named = NameKey::List(parts);
        occurrence.cells[choice::DESCRIPTION] = description;
        occurrence.touched = true;
    }

    fn awaiting(&self) -> Vec<u64> {
        self.occurrences.iter().filter(|(_, o)| o.card_status == Some(CardStatus::Active) && o.unread.is_none()).map(|(&id, _)| id).collect()
    }

    fn lose_track(&mut self, why: &str) {
        if self.which != Which::Choices {
            return;
        }
        for id in self.awaiting() {
            if let Some(occurrence) = self.occurrences.get_mut(&id) {
                occurrence.unread = Some(why.to_owned());
                occurrence.touched = true;
            }
        }
        self.settle();
    }

    fn overdue(&mut self, hour: i32) {
        let lost: Vec<u64> = self
            .occurrences
            .iter()
            .filter(|(_, o)| o.card_status == Some(CardStatus::Active) && o.unread.is_none() && matches!(o.cells[choice::EXPIRES], Cell::Int(due) if past_due(due, i64::from(hour))))
            .map(|(&id, _)| id)
            .collect();
        for id in lost {
            if let Some(occurrence) = self.occurrences.get_mut(&id) {
                occurrence.unread = Some(UNSEEN_END.to_owned());
                occurrence.touched = true;
            }
        }
    }

    fn pending(&mut self, hour: i32, history: &In<'_>) {
        if history.complete() && history.touched().is_empty() && !(history.whole && !history.resumed) {
            return;
        }
        let pack = self.history.decode_pack(history);
        let lost = match &pack {
            Ok(pack) => pack.coverage != EventFeedCoverage::Complete || pack.script_refusals != 0,
            Err(_) => true,
        };
        let mut answered = HashSet::new();
        for event in pack.iter().flat_map(|pack| &pack.events) {
            let Some(script) = event.script else { continue };
            let Some(instance) = script.instance else { continue };
            let pending = (event.generation, u64::from(instance));
            if event.source == EventFeedSource::EventOption {
                answered.insert(pending);
                continue;
            }
            let Some(occurrence) = self.open.get(&pending).copied().and_then(|id| self.occurrences.get_mut(&id)) else { continue };
            match script.change {
                Some(EventFeedScriptChange::PendingStored { due_hour }) => {
                    occurrence.cells[choice::EXPIRES] = int(i64::from(due_hour));
                    if occurrence.card_status.is_none() {
                        occurrence.card_status = Some(CardStatus::Active);
                    }
                    occurrence.touched = true;
                }
                Some(EventFeedScriptChange::PendingRemoved) if !answered.contains(&pending) && matches!(occurrence.card_status, None | Some(CardStatus::Active)) => {
                    occurrence.card_status = Some(CardStatus::TimedOut);
                    occurrence.unread = occurrence.unread.take().filter(|why| why == OPENED_BEFORE);
                    occurrence.cells[choice::RESOLVED] = int(i64::from(event.hour));
                    let blank = || absent(NOT_AN_OCCURRENCE);
                    occurrence.children.push(Child {
                        hour: event.hour,
                        cells: vec![int(i64::from(event.hour)), words("Expired"), blank(), blank(), Cell::Text(Unanswered::Expired.value()), blank(), Cell::Empty, blank(), blank(), Cell::Empty, blank(), blank(), blank()],
                        named: None,
                    });
                    occurrence.touched = true;
                }
                _ => {}
            }
        }
        if lost {
            let why = format!("Feed events were not recorded in full from {}", format_date_time(hour));
            let awaiting: Vec<u64> = self.occurrences.iter().filter(|(_, o)| o.card_status == Some(CardStatus::Active) && o.unread.is_none()).map(|(&id, _)| id).collect();
            for id in awaiting {
                if let Some(occurrence) = self.occurrences.get_mut(&id) {
                    occurrence.unread = Some(why.clone());
                    occurrence.touched = true;
                }
            }
        }
        if let (Ok(pack), Some(seam)) = (&pack, self.joined) {
            self.take_up(seam, self.history.tokens(history), pack);
        }
    }
}

impl FeedLog {
    fn take_up(&mut self, seam: dataset::fold::Seam, tokens: &[u8], pack: &DecodedHistory) {
        let mut sampled: Option<HashMap<u32, (i32, &[u8])>> = None;
        let mut held = None;
        for event in &pack.events {
            let Some(script) = event.script else { continue };
            match script.change {
                Some(EventFeedScriptChange::PendingBaseline) => sampled = Some(HashMap::new()),
                Some(EventFeedScriptChange::PendingStored { due_hour }) => {
                    if let (Some(sampled), Some(instance)) = (sampled.as_mut(), script.instance) {
                        let start = script.token_start as usize;
                        let token = tokens.get(start..start.saturating_add(script.token_len as usize)).unwrap_or_default();
                        sampled.insert(instance, (due_hour, token));
                    }
                }
                Some(EventFeedScriptChange::PendingReady) => held = sampled.take(),
                _ => {}
            }
        }
        let Some(held) = held else { return };
        self.joined = None;
        let why = seam.unseen("Answered or expired");
        let open: Vec<((u64, u64), u64)> = self.open.iter().map(|(&key, &id)| (key, id)).collect();
        for ((generation, instance), id) in open {
            let Some(occurrence) = self.occurrences.get_mut(&id).filter(|o| o.card_status == Some(CardStatus::Active)) else { continue };
            let still = u32::try_from(instance).ok().and_then(|instance| held.get(&instance)).is_some_and(|&(due, token)| {
                occurrence.cells[choice::EXPIRES] == int(i64::from(due)) && (token.is_empty() || occurrence.token.as_deref().is_none_or(|own| own.as_bytes() == token))
            });
            if still {
                if generation != pack.generation {
                    self.open.remove(&(generation, instance));
                    self.open.insert((pack.generation, instance), id);
                }
                if occurrence.unread.as_deref().is_some_and(|why| why != OPENED_BEFORE) {
                    occurrence.unread = None;
                    occurrence.touched = true;
                }
            } else {
                self.open.remove(&(generation, instance));
                if occurrence.unread.is_none() {
                    occurrence.unread = Some(why.clone());
                    occurrence.touched = true;
                } else if !occurrence.touched {
                    let born = occurrence.born;
                    self.occurrences.remove(&id);
                    self.out.close(born, id);
                }
            }
        }
    }
}

impl Stream for FeedLog {
    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn hour(&mut self, at: &Hour<'_>) {
        self.keyed.clear();
        self.out.begin(at.hour);
        if at.fresh {
            match self.which {
                Which::Decisions => self.reset(),
                Which::Choices => self.holding = Holding::default(),
            }
        }
        self.first.get_or_insert(at.hour);
        self.holding.update(&at.input(0), &at.input(1));
        let appearance = (self.which == Which::Decisions).then(|| at.input(APPEARANCE));
        let parties = (self.which == Which::Decisions).then(|| at.input(PARTIES));
        let history = (self.which == Which::Decisions).then(|| at.input(HISTORY));
        if let Some(parties) = &parties {
            self.look.update_parties(parties);
        }
        let events = at.input(OWN);
        if !events.complete() && self.holding.refused().is_none() && self.joined.is_some_and(|seam| seam.rereads(at.hour)) {
            self.light(at.hour);
            self.settle();
            return;
        }
        let why = self.holding.refused().map(str::to_owned).or_else(|| (!events.complete()).then(|| events.refused("Events are")));
        if let Some(why) = why {
            self.darken(at.hour, Dark::Blind(Arc::from(why)));
            self.settle();
            return;
        }
        self.light(at.hour);
        if self.which == Which::Choices
            && let Some(seam) = self.joined
        {
            let history = at.input(CHOICE_HISTORY);
            if let Ok(pack) = self.history.decode_pack(&history)
                && pack.coverage == EventFeedCoverage::Complete
                && pack.script_refusals == 0
            {
                self.take_up(seam, self.history.tokens(&history), &pack);
            }
        }
        let first = self.first.unwrap_or(at.hour);
        let mut rows = if events.whole && !events.resumed {
            let rows = events.rows();
            if !self.seen.is_empty() {
                let live: HashSet<u128> = rows.iter().map(|&(_, key)| key).collect();
                self.seen.retain(|key, _| live.contains(key));
            }
            rows
        } else {
            for &(_, key) in events.deleted() {
                self.seen.remove(&key);
            }
            events.touched()
        };
        rows.sort_unstable_by_key(|&(_, key)| key);
        let [_, read_col, kind_col, .., coverage_col, _, _, _, _] = self.fields;
        let complete_code = i64::from(EventFeedCoverage::Complete as u32);
        let mut edges = Vec::new();
        for (slot, key) in rows {
            if self.seen.contains_key(&key) {
                continue;
            }
            if events.number(kind_col, slot) == Some(i64::from(FeedEventRow::READ_INCOMPLETE)) {
                if events.number(coverage_col, slot) != Some(complete_code)
                    && let Some(read) = events.number(read_col, slot).and_then(|r| i32::try_from(r).ok())
                    && !self.partial_reads.contains_key(&read)
                {
                    self.partial_reads.insert(read, ());
                }
                continue;
            }
            let Some(edge) = self.read(&events, slot, key) else { continue };
            if edge.read < first || !self.wanted(edge.kind) {
                continue;
            }
            self.seen.insert(key, ());
            edges.push(edge);
        }
        let mut history_cache = None;
        for edge in edges {
            self.edge(at.hour, &edge, appearance.as_ref(), parties.as_ref(), history.as_ref(), &mut history_cache);
        }
        if self.which == Which::Choices {
            self.pending(at.hour, &at.input(CHOICE_HISTORY));
            self.overdue(at.hour);
        }
        self.settle();
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.lose_track(&format!("Feed events were not recorded from {}", format_date_time(hour)));
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.seen.settle();
        self.partial_reads.settle();
        self.open.settle();
        self.occurrences.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.out.export(handover::LOG, out)
            && self.seen.export(SEEN, out, put_unit)
            && self.partial_reads.export(PARTIAL_READS, out, put_unit)
            && self.open.export(OPEN, out, put_id)
            && self.occurrences.export(OCCURRENCES, out, put_occurrence)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, SEEN, PARTIAL_READS, OPEN, OCCURRENCES])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the feed log's loose fields are not one record".to_owned());
        };
        let (next, first, dark, joined) = handover::read("feed log's fields", bytes, |r| {
            Ok((r.u64()?, r.opt(i32_of)?, r.opt(i32_of)?, r.opt(|r| Ok(dataset::fold::Seam { last: i32_of(r)?, first: i32_of(r)?, handed: i32_of(r)? }))?))
        })?;
        self.next = next;
        self.first = first;
        self.dark = dark;
        self.joined = joined;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.seen.import(SEEN, records, unit_of)?;
        self.partial_reads.import(PARTIAL_READS, records, unit_of)?;
        self.open.import(OPEN, records, id_of)?;
        self.occurrences.import(OCCURRENCES, records, occurrence_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let seen = self.seen.changed(SEEN, out, put_unit);
        let partial_reads = self.partial_reads.changed(PARTIAL_READS, out, put_unit);
        let open = self.open.changed(OPEN, out, put_id);
        let occurrences = self.occurrences.changed(OCCURRENCES, out, put_occurrence);
        scalars && log && seen && partial_reads && open && occurrences
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }

    fn shed(&mut self) {
        self.seen.freeze_cold();
    }

    fn next_wake(&self) -> Option<i32> {
        if self.first.is_none() || self.joined.is_some() {
            return Some(i32::MIN);
        }
        if self.which != Which::Choices {
            return None;
        }
        self.occurrences
            .iter()
            .filter(|(_, o)| o.card_status == Some(CardStatus::Active) && o.unread.is_none())
            .filter_map(|(_, o)| match o.cells[choice::EXPIRES] {
                Cell::Int(due) => (due.div_euclid(24) + 1).checked_mul(24).and_then(|hour| i32::try_from(hour).ok()),
                _ => None,
            })
            .min()
    }

    fn ended(&mut self, hour: i32) -> bool {
        if self.which != Which::Choices || self.awaiting().is_empty() {
            return false;
        }
        self.keyed.clear();
        self.out.begin(hour);
        self.lose_track(STOPPED);
        true
    }

    fn takes_up_load_hour(&self) -> bool {
        self.which == Which::Choices
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.out.joined(seam);
        if self.which != Which::Choices {
            return;
        }
        self.joined = Some(seam);
        if seam.missed() {
            return;
        }
        let stopped: Vec<u64> = self.occurrences.iter().filter(|(_, o)| o.card_status == Some(CardStatus::Active) && o.unread.as_deref() == Some(STOPPED)).map(|(&id, _)| id).collect();
        for id in stopped {
            if let Some(occurrence) = self.occurrences.get_mut(&id) {
                occurrence.unread = None;
                occurrence.touched = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::definitions::{self, DefinitionSource, Definitions, Hasher, TokenOf};
    use dataset::Names;
    use widget_data::{Text, TextValue};

    struct Untitled;

    impl DefinitionSource for Untitled {
        fn idea(&self, _: &str) -> Result<Option<definitions::Idea>, String> {
            Ok(None)
        }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn decision(&self, _: &str) -> Result<Option<definitions::Decision>, String> {
            Ok(None)
        }
        fn focus(&self, _: &str) -> Result<Option<definitions::Focus>, String> {
            Ok(None)
        }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<definitions::Goal>, String> {
            Ok(None)
        }
        fn leader_trait(&self, _: u32) -> Result<Option<definitions::LeaderTrait>, String> {
            Ok(None)
        }
        fn operation(&self, _: &str) -> Result<Option<definitions::Operation>, String> {
            Ok(None)
        }
        fn event(&self, token: &str) -> Result<Option<definitions::Event>, String> {
            match token {
                "zz_untitled.1" => Ok(Some(definitions::Event { title_key: Ok(None), description_key: Ok(None), picture: Ok(None), option_keys: Vec::new(), hidden: false })),
                "zz_unnamed.2" => Ok(Some(definitions::Event { title_key: Ok(Some("zz_unnamed.2.t".to_owned())), description_key: Ok(None), picture: Ok(None), option_keys: Vec::new(), hidden: false })),
                _ => Ok(None),
            }
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"untitled");
        }
    }

    fn awaiting(log: &mut super::FeedLog, id: u64, due: i64) {
        let unanswered = super::Unanswered::Awaiting;
        let mut cells = vec![widget_data::model::Cell::Empty; super::CHOICES.columns.len()];
        cells[super::choice::EXPIRES] = widget_data::model::Cell::Int(due);
        log.open.insert((0, id), id);
        log.occurrences.insert(
            id,
            super::Occurrence {
                born: 1,
                cells,
                children: Vec::new(),
                token: None,
                card_status: Some(game_model::decisions::CardStatus::Active),
                latest_end: None,
                has_timer: false,
                has_active_edge: false,
                has_selected_edge: false,
                first_instance: None,
                instance_mismatch: false,
                end_lifecycle: None,
                latest_lifecycle: None,
                costs: Default::default(),
                readings: Vec::new(),
                unread: None,
                touched: true,
                index: None,
                named: dataset::keyed::NameKey::List(vec![dataset::keyed::NameKey::Code(0), unanswered.key(), dataset::keyed::NameKey::Code(0)]),
            },
        );
    }

    fn option(log: &super::FeedLog, id: u64) -> TextValue {
        match &log.occurrences.get(&id).expect("the occurrence").cells[super::choice::OPTION] {
            widget_data::model::Cell::Text(text) => text.clone(),
            other => panic!("the choice is text: {other:?}"),
        }
    }

    #[test]
    fn an_awaiting_event_the_recording_stops_following_is_not_recorded_and_a_contiguous_carried_run_follows_it_again() {
        use dataset::Stream;
        let facts = dataset::Facts::default();
        let mut log = super::FeedLog::new(super::Which::Choices, &facts);
        awaiting(&mut log, 0, 1_000);
        awaiting(&mut log, 1, 1_000);
        assert!(log.ended(10));
        let mut bytes = Vec::new();
        assert!(log.take(&mut bytes), "the run's end writes what it can no longer follow");
        let amended: Vec<u64> = dataset::log::decode(10, &bytes).unwrap().into_iter().filter_map(|entry| match entry {
            dataset::log::Entry::Amend(amendment) => Some(amendment.id),
            _ => None,
        }).collect();
        assert_eq!(amended, [0, 1]);
        assert!(matches!(option(&log, 0), TextValue::NotRecorded(why) if why.as_str() == super::STOPPED), "{:?}", option(&log, 0));
        log.joined(dataset::fold::Seam { last: 10, first: 11, handed: 10 });
        log.settle();
        assert!(matches!(option(&log, 0), TextValue::NotApplicable(why) if why.as_str() == super::AWAITING), "a carried run with no hour missed follows it again");
        assert!(log.ended(20));
        assert!(!log.ended(21), "nothing left to follow, nothing written");
        log.joined(dataset::fold::Seam { last: 20, first: 40, handed: 20 });
        log.settle();
        assert!(matches!(option(&log, 0), TextValue::NotRecorded(why) if why.as_str() == super::STOPPED), "hours missed between the runs: it may have been answered unseen");
    }

    #[test]
    fn an_awaiting_event_still_held_on_a_day_after_its_due_day_is_not_recorded() {
        let facts = dataset::Facts::default();
        let mut log = super::FeedLog::new(super::Which::Choices, &facts);
        awaiting(&mut log, 0, 30);
        log.overdue(47);
        log.settle();
        assert!(matches!(option(&log, 0), TextValue::NotApplicable(why) if why.as_str() == super::AWAITING), "the game removes it at its first daily check after the due day");
        log.overdue(48);
        log.settle();
        assert!(matches!(option(&log, 0), TextValue::NotRecorded(why) if why.as_str() == super::UNSEEN_END));
    }

    #[test]
    fn an_event_without_localisation_shows_its_title_key_and_one_without_a_title_its_event_id() {
        let definitions = Definitions::with_source(Arc::new(Untitled));
        let mut names = Names::default();
        names.insert("zz_other.t", "Other");
        let known = |text: &str| TextValue::Known(Text::new(text).unwrap());
        assert_eq!(super::resolve_event_title_art(&definitions, crate::occurrence::Naming::fired(&names, &dataset::Scripted::default(), None), "zz_unnamed.2").0, known("zz_unnamed.2.t"), "a title key the localisation lacks is shown as the key");
        assert_eq!(super::resolve_event_title_art(&definitions, crate::occurrence::Naming::fired(&names, &dataset::Scripted::default(), None), "zz_untitled.1").0, known("zz_untitled.1"), "an event with no title key is shown by its event id");
        assert_eq!(super::resolve_event_title_art(&definitions, crate::occurrence::Naming::fired(&names, &dataset::Scripted::default(), None), "zz_gone.3").0.text().map(Text::as_str), Some("zz_gone.3"), "an event the content lacks is shown by its event id");
    }
}
