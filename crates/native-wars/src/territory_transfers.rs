use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, Identities, NAME, PAINT, Shape, Shown, State, TAG};
use game_model::peace::{
    ConferenceSpan, Identity, Joins, Outcome, PeaceGovernment, PeaceWarning, SettledAction, SettledSubject, SettledTransfer, Settlement, Tally,
};
use replay_data::rows::{SettledPeaceAction, SettledPeaceSubject, SettledPeaceTransfer, TableId};
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

pub const PARTIAL: &str = "Settlements or ownership were not recorded for part of the campaign before this date: only the transfers observed are counted";
pub const VP_NOT_RECORDED: &str = "Victory points of a transferred state are not recorded by this date";
const NO_TAG: &str = "The recording holds no tag for this country";

const UNKNOWN: u32 = u32::MAX;
const NONE: u32 = u32::MAX;

pub const READ_HOUR: ColumnSpec = ColumnSpec::new(
    "read-hour",
    CellKind::Value,
    "The game hour of the country's latest peace transfer read, at which its tag and identity were read",
)
.label("Read hour");

pub const GAINED: ColumnSpec = ColumnSpec::new(
    "gained",
    CellKind::Value,
    "States gained by this country in peace settlements observed through the hour; marked at least after any unobserved settlement, ownership or holder hour",
)
.label("States gained");

pub const LOST: ColumnSpec = ColumnSpec::new(
    "lost",
    CellKind::Value,
    "States lost by this country in peace settlements observed through the hour; marked at least after any unobserved settlement, ownership or holder hour",
)
.label("States lost");

pub const NET: ColumnSpec = ColumnSpec::new(
    "net",
    CellKind::Value,
    "Net states gained minus lost in peace settlements observed through the hour; not recorded after any unobserved settlement, ownership or holder hour",
)
.label("Net");

pub const VICTORY_POINTS: ColumnSpec = ColumnSpec::new(
    "victory-points",
    CellKind::Value,
    "Net victory points of transferred states when every counted transfer's victory points are known through the hour; not recorded otherwise or after an unobserved hour",
)
.label("Victory points");

pub static TERRITORY_TRANSFERS: Descriptor = Descriptor {
    name: "wars.territory-transfers",
    version: 1,
    title: "Territory transfers",
    shape: Shape::Table,
    key: "The country's tag at its latest transfer read and its slot (TAG#slot, or TAG#slot.N when more than one country identity held that tag and slot); one row for every country with at least one observed peace state transfer through the hour",
    columns: &[NAME, PAINT, ART, TAG, READ_HOUR, GAINED, LOST, NET, VICTORY_POINTS],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A recording gap hour is refused with the gap reason and marks every later hour partial; any hour where PeaceSettlements, PeaceOutcomes or TagHolders is not complete marks observed gained and lost counts as at least and leaves net and victory points not recorded naming why; a transferred state whose victory points are not recorded leaves that country's net victory points not recorded; an unreadable span, outcome or settlement row is left out with a warning",
};

const SPAN_COLUMNS: [&str; 9] = [
    "first_observed_hour",
    "last_observed_hour",
    "current_turn",
    "finalized",
    "first_finalized_hour",
    "first_absent_hour",
    "comparison",
    "before_hour",
    "compared_hour",
];

const OUTCOME_COLUMNS: [&str; 11] = [
    "observation",
    "conference",
    "before_hour",
    "change",
    "group",
    "state",
    "from_slot",
    "from_id",
    "to_slot",
    "to_id",
    "victory_points",
];

const SETTLEMENT_COLUMNS: [&str; 9] = [
    "conference",
    "hour",
    "winners",
    "losers",
    "actions",
    "transfers",
    "failure",
    "omitted",
    "subjects",
];

const HOLDERS_INPUT: usize = 0;
const NAMES_INPUT: usize = 1;
const LINKS_INPUT: usize = 2;
const SPANS_INPUT: usize = 3;
const OUTCOMES_INPUT: usize = 4;
const SETTLEMENTS_INPUT: usize = 5;

pub const INPUTS: [Input; 6] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
    Input { table: TableId::PeaceConferenceSpans, columns: &SPAN_COLUMNS, keyed: false },
    Input { table: TableId::PeaceOutcomes, columns: &OUTCOME_COLUMNS, keyed: false },
    Input { table: TableId::PeaceSettlements, columns: &SETTLEMENT_COLUMNS, keyed: false },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &TERRITORY_TRANSFERS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| Box::new(TerritoryTransfers::new(facts)),
};

fn table_columns() -> Vec<Column> {
    let signed = Format::Number(NumberFormat::new(0).signed());
    vec![
        Column::new(NAME.key, NAME.label),
        Column::new(PAINT.key, PAINT.label),
        Column::new(ART.key, ART.label),
        Column::new(TAG.key, TAG.label),
        Column::new(READ_HOUR.key, READ_HOUR.label).format(Format::Integer),
        Column::new(GAINED.key, GAINED.label).format(Format::Integer),
        Column::new(LOST.key, LOST.label).format(Format::Integer),
        Column::new(NET.key, NET.label).format(signed.clone()),
        Column::new(VICTORY_POINTS.key, VICTORY_POINTS.label).format(signed),
    ]
}

#[derive(Default)]
struct HistoricalJoins {
    tag_col: usize,
    name_col: usize,
    canonical_col: usize,
    tags: HashMap<u32, Arc<str>>,
    open_rows: HashMap<u128, (u32, u32, Arc<str>, i32)>,
    open_identity: HashMap<Identity, BTreeMap<Arc<str>, i32>>,
    open_slot: HashMap<u32, BTreeMap<(Arc<str>, u32), i32>>,
    closed_identity: HashMap<Identity, Vec<(Arc<str>, i32, i32)>>,
    closed_slot: HashMap<u32, Vec<(u32, Arc<str>, i32, i32)>>,
    last_holder_hour: Option<i32>,
    open_links: HashMap<u32, (u32, i32)>,
    closed_links: HashMap<u32, Vec<(u32, i32, i32)>>,
    last_link_hour: Option<i32>,
}

impl HistoricalJoins {
    fn new() -> Self {
        Self {
            tag_col: fold::column(TableId::TagHolders, "tag"),
            name_col: fold::column(TableId::TagNames, "tag"),
            canonical_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            ..Self::default()
        }
    }

    fn resolve_tag(&mut self, number: u32, own: Option<&[u8]>, names: &In<'_>) -> Option<Arc<str>> {
        if let Some(held) = self.tags.get(&number) {
            return Some(Arc::clone(held));
        }
        let bytes = own
            .filter(|t| !t.is_empty())
            .or_else(|| names.find(u128::from(number)).and_then(|s| names.text(self.name_col, s)))
            .filter(|t| !t.is_empty())?;
        let text: Arc<str> = Arc::from(String::from_utf8_lossy(bytes).as_ref());
        self.tags.insert(number, Arc::clone(&text));
        Some(text)
    }

    fn open_holder(&mut self, key: u128, slot: u32, id: u32, tag: Arc<str>, hour: i32) {
        self.open_rows.insert(key, (slot, id, Arc::clone(&tag), hour));
        self.open_identity.entry((slot, id)).or_default().entry(Arc::clone(&tag)).or_insert(hour);
        self.open_slot.entry(slot).or_default().entry((tag, id)).or_insert(hour);
    }

    fn close_holder_entry(&mut self, slot: u32, id: u32, tag: Arc<str>, first: i32, last: i32) {
        if let Some(map) = self.open_identity.get_mut(&(slot, id)) {
            map.remove(&tag);
            if map.is_empty() {
                self.open_identity.remove(&(slot, id));
            }
        }
        if let Some(map) = self.open_slot.get_mut(&slot) {
            map.remove(&(Arc::clone(&tag), id));
            if map.is_empty() {
                self.open_slot.remove(&slot);
            }
        }
        if first <= last {
            self.closed_identity.entry((slot, id)).or_default().push((Arc::clone(&tag), first, last));
            self.closed_slot.entry(slot).or_default().push((id, tag, first, last));
        }
    }

    fn close_holder_key(&mut self, key: u128) {
        let Some(last) = self.last_holder_hour else { return };
        if let Some((slot, id, tag, first)) = self.open_rows.remove(&key) {
            self.close_holder_entry(slot, id, tag, first, last);
        }
    }

    fn close_all_holders(&mut self) {
        let Some(last) = self.last_holder_hour.take() else { return };
        let drained: Vec<(u32, u32, Arc<str>, i32)> = self.open_rows.drain().map(|(_, v)| v).collect();
        self.open_identity.clear();
        self.open_slot.clear();
        for (slot, id, tag, first) in drained {
            if first <= last {
                self.closed_identity.entry((slot, id)).or_default().push((Arc::clone(&tag), first, last));
                self.closed_slot.entry(slot).or_default().push((id, tag, first, last));
            }
        }
    }

    fn update_holders(&mut self, holders: &In<'_>, names: &In<'_>, hour: i32) -> bool {
        if !holders.complete() {
            self.close_all_holders();
            return false;
        }
        if holders.quiet() && self.last_holder_hour.is_some() {
            self.last_holder_hour = Some(hour);
            return true;
        }
        if holders.whole || holders.moved || self.last_holder_hour.is_none() {
            let mut present: HashMap<u128, (u32, u32, Arc<str>)> = HashMap::new();
            for (row_slot, key) in holders.rows() {
                let (number, slot, id) = ((key >> 96) as u32, (key >> 32) as u32, key as u32);
                if number == UNKNOWN || slot == NONE {
                    continue;
                }
                if let Some(tag) = self.resolve_tag(number, holders.text(self.tag_col, row_slot), names) {
                    present.insert(key, (slot, id, tag));
                }
            }
            let gone: Vec<u128> = self
                .open_rows
                .iter()
                .filter(|(k, (slot, id, tag, _))| present.get(k).is_none_or(|(s, i, t)| s != slot || i != id || t != tag))
                .map(|(&k, _)| k)
                .collect();
            for key in gone {
                self.close_holder_key(key);
            }
            for (key, (slot, id, tag)) in present {
                if !self.open_rows.contains_key(&key) {
                    self.open_holder(key, slot, id, tag, hour);
                }
            }
            self.last_holder_hour = Some(hour);
            return true;
        }
        for &(_, key) in holders.deleted() {
            self.close_holder_key(key);
        }
        for (row_slot, key) in holders.touched() {
            if self.open_rows.contains_key(&key) {
                continue;
            }
            let (number, slot, id) = ((key >> 96) as u32, (key >> 32) as u32, key as u32);
            if number == UNKNOWN || slot == NONE {
                continue;
            }
            if let Some(tag) = self.resolve_tag(number, holders.text(self.tag_col, row_slot), names) {
                self.open_holder(key, slot, id, tag, hour);
            }
        }
        self.last_holder_hour = Some(hour);
        true
    }

    fn close_link(&mut self, raw: u32) {
        let Some(last) = self.last_link_hour else { return };
        if let Some((slot, first)) = self.open_links.remove(&raw)
            && first <= last
        {
            self.closed_links.entry(raw).or_default().push((slot, first, last));
        }
    }

    fn close_all_links(&mut self) {
        let Some(last) = self.last_link_hour.take() else { return };
        for (raw, (slot, first)) in self.open_links.drain() {
            if first <= last {
                self.closed_links.entry(raw).or_default().push((slot, first, last));
            }
        }
    }

    fn update_links(&mut self, links: &In<'_>, hour: i32) {
        if links.complete() && links.quiet() && self.last_link_hour.is_some() {
            self.last_link_hour = Some(hour);
            return;
        }
        if !links.complete() || links.whole || links.moved || self.last_link_hour.is_none() {
            let mut present: HashMap<u32, u32> = HashMap::new();
            for (row_slot, key) in links.rows() {
                if !links.witnessed(row_slot) {
                    continue;
                }
                if let Some(slot) = links.number(self.canonical_col, row_slot) {
                    present.insert(key as u32, slot as u32);
                }
            }
            let gone: Vec<u32> = self
                .open_links
                .iter()
                .filter(|&(raw, &(slot, _))| present.get(raw) != Some(&slot))
                .map(|(&raw, _)| raw)
                .collect();
            for raw in gone {
                self.close_link(raw);
            }
            for (raw, slot) in present {
                self.open_links.entry(raw).or_insert((slot, hour));
            }
            self.last_link_hour = if links.complete() || !self.open_links.is_empty() { Some(hour) } else { None };
            return;
        }
        for &(_, key) in links.deleted() {
            self.close_link(key as u32);
        }
        for (row_slot, key) in links.touched() {
            let raw = key as u32;
            match links.number(self.canonical_col, row_slot) {
                Some(slot) => {
                    let slot = slot as u32;
                    if self.open_links.get(&raw).is_some_and(|&(held, _)| held != slot) {
                        self.close_link(raw);
                    }
                    self.open_links.entry(raw).or_insert((slot, hour));
                }
                None => self.close_link(raw),
            }
        }
        self.last_link_hour = Some(hour);
    }

    fn gap(&mut self) {
        self.close_all_holders();
        self.close_all_links();
    }

    fn slot_at(&self, raw: u32, hour: i32) -> Option<u32> {
        if let Some(&(slot, first)) = self.open_links.get(&raw)
            && self.last_link_hour.is_some_and(|last| first <= hour && hour <= last)
        {
            return Some(slot);
        }
        self.closed_links
            .get(&raw)?
            .iter()
            .rev()
            .find(|&&(_, first, last)| first <= hour && hour <= last)
            .map(|&(slot, ..)| slot)
    }

    fn slot_holder(&self, slot: u32, hour: i32) -> Option<(u32, &str)> {
        let mut best: Option<(&str, u32)> = None;
        if let Some(open) = self.open_slot.get(&slot)
            && self.last_holder_hour.is_some_and(|last| hour <= last)
        {
            for ((tag, id), &first) in open {
                if first <= hour && best.is_none_or(|(held, _)| tag.as_ref() < held) {
                    best = Some((tag.as_ref(), *id));
                }
            }
        }
        if let Some(closed) = self.closed_slot.get(&slot) {
            for (id, tag, first, last) in closed {
                if *first <= hour && hour <= *last && best.is_none_or(|(held, _)| tag.as_ref() < held) {
                    best = Some((tag.as_ref(), *id));
                }
            }
        }
        best.map(|(tag, id)| (id, tag))
    }
}

impl Joins for HistoricalJoins {
    fn tag_at(&self, identity: Identity, hour: i32) -> Option<&str> {
        let mut best: Option<&str> = None;
        if let Some(open) = self.open_identity.get(&identity)
            && self.last_holder_hour.is_some_and(|last| hour <= last)
        {
            for (tag, &first) in open {
                if first <= hour && best.is_none_or(|held| tag.as_ref() < held) {
                    best = Some(tag.as_ref());
                }
            }
        }
        if let Some(closed) = self.closed_identity.get(&identity) {
            for (tag, first, last) in closed {
                if *first <= hour && hour <= *last && best.is_none_or(|held| tag.as_ref() < held) {
                    best = Some(tag.as_ref());
                }
            }
        }
        best
    }

    fn raw(&self, raw: u32, hour: i32) -> Option<(Identity, &str)> {
        let slot = self.slot_at(raw, hour)?;
        let (id, tag) = self.slot_holder(slot, hour)?;
        Some(((slot, id), tag))
    }

    fn subject(&self, _: Identity, _: Identity, _: i32) -> Option<&(i32, Option<String>)> {
        None
    }

    fn government(&self, _: Identity, _: i32) -> Option<&PeaceGovernment> {
        None
    }
}

fn listed(input: &In<'_>) -> Vec<(u32, u128)> {
    let mut rows = if input.whole || input.moved || !input.complete() { input.rows() } else { input.touched() };
    rows.retain(|&(slot, _)| input.witnessed(slot));
    rows.sort_unstable_by_key(|&(_, key)| key);
    rows
}

fn read_span(rows: &In<'_>, cols: &[usize; 9], slot: u32, key: u128) -> Option<ConferenceSpan> {
    let req = |i: usize| rows.number(cols[i], slot);
    let opt = |i: usize| -> Option<Option<i32>> {
        if !rows.recorded(cols[i], slot) {
            return None;
        }
        Some(rows.number(cols[i], slot).map(|v| v as i32))
    };
    let first_observed_hour = req(0)? as i32;
    let last_observed_hour = req(1)? as i32;
    let _current_turn = req(2)?;
    let _finalized = req(3)?;
    let first_finalized_hour = opt(4)?;
    let first_absent_hour = opt(5)?;
    let comparison = req(6)? as u8;
    let _before_hour = opt(7)?;
    let compared_hour = opt(8)?;
    Some(ConferenceSpan {
        conference: (key >> 32) as u64,
        hour: key as u32 as i32,
        first_observed_hour,
        last_observed_hour,
        first_finalized_hour,
        first_absent_hour,
        comparison,
        compared_hour,
    })
}

fn read_outcome(rows: &In<'_>, cols: &[usize; 11], slot: u32, key: u128) -> Option<Outcome> {
    let req = |i: usize| rows.number(cols[i], slot);
    Some(Outcome {
        after: (key >> 32) as u32 as i32,
        ordinal: key as u32,
        observation: req(0)? as u8,
        conference: rows.number(cols[1], slot).map(|v| v as u64),
        before: req(2)? as i32,
        change: req(3)? as u8,
        group: req(4)? as u32,
        state: req(5)? as u32,
        from: (req(6)? as u32, req(7)? as u32),
        to: (req(8)? as u32, req(9)? as u32),
        victory_points: rows.number(cols[10], slot),
    })
}

fn read_settlement(rows: &In<'_>, cols: &[usize; 9], slot: u32, key: u128, publication_hour: i32) -> Option<Settlement> {
    let opt = |i: usize| -> Option<Option<i64>> {
        if !rows.recorded(cols[i], slot) {
            return None;
        }
        Some(rows.number(cols[i], slot))
    };
    let u32s = |i: usize| -> Option<Vec<u32>> {
        if !rows.recorded(cols[i], slot) {
            return None;
        }
        match rows.u32s(cols[i], slot) {
            None => Some(Vec::new()),
            Some(read) => read.ok(),
        }
    };
    fn opaque_list<T: replay_data::rows::NativeValue + Default>(rows: &In<'_>, col: usize, slot: u32) -> Option<T> {
        if !rows.recorded(col, slot) {
            return None;
        }
        match rows.opaque::<T>(col, slot) {
            None => Some(T::default()),
            Some(read) => read.ok(),
        }
    }
    let conference = opt(0)?.map(|v| v as u64);
    let hour = opt(1)?.map(|v| v as i32);
    let winners = u32s(2)?;
    let losers = u32s(3)?;
    let raw_actions: Vec<SettledPeaceAction> = opaque_list(rows, cols[4], slot)?;
    let raw_transfers: Vec<SettledPeaceTransfer> = opaque_list(rows, cols[5], slot)?;
    let failure = if !rows.recorded(cols[6], slot) {
        return None;
    } else {
        match rows.opaque::<Option<Vec<u8>>>(cols[6], slot) {
            None | Some(Ok(None)) => None,
            Some(Ok(Some(why))) => Some(why),
            Some(Err(_)) => return None,
        }
    };
    let omitted = rows.number(cols[7], slot)? as u64;
    let raw_subjects: Vec<SettledPeaceSubject> = opaque_list(rows, cols[8], slot)?;
    let actions = raw_actions
        .into_iter()
        .map(|a| SettledAction {
            country: a.country,
            turn: a.turn,
            ordinal: a.ordinal,
            taker: a.taker,
            giver: a.giver,
            form: a.form,
            state: a.state,
            country_operand: a.country_operand,
            ship: a.ship,
        })
        .collect();
    let transfers = raw_transfers
        .into_iter()
        .map(|t| SettledTransfer { state: t.state, taker: t.taker, automatic: t.automatic })
        .collect();
    let subjects = raw_subjects
        .into_iter()
        .map(|s| SettledSubject { overlord: s.overlord, subject: s.subject })
        .collect();
    Some(Settlement { publication_hour, sequence: key as u64, conference, hour, winners, losers, actions, transfers, subjects, failure, omitted })
}

pub struct TerritoryTransfers {
    shown: Shown<u64>,
    identities: Arc<Identities>,
    joins: HistoricalJoins,
    span_cols: [usize; 9],
    outcome_cols: [usize; 11],
    settlement_cols: [usize; 9],
    seen_spans: HashSet<u128>,
    seen_outcomes: HashSet<u128>,
    seen_settlements: HashSet<u64>,
    spans: Vec<ConferenceSpan>,
    outcomes: Vec<Outcome>,
    settled: Vec<Settlement>,
    read_warnings: Vec<PeaceWarning>,
    fold_warnings: Vec<PeaceWarning>,
    tallies: Vec<Tally>,
    partial: bool,
    refused: Option<String>,
    next_change: Option<i32>,
}

impl TerritoryTransfers {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::new(table_columns()),
            identities: Arc::clone(&facts.identities),
            joins: HistoricalJoins::new(),
            span_cols: SPAN_COLUMNS.map(|name| fold::column(TableId::PeaceConferenceSpans, name)),
            outcome_cols: OUTCOME_COLUMNS.map(|name| fold::column(TableId::PeaceOutcomes, name)),
            settlement_cols: SETTLEMENT_COLUMNS.map(|name| fold::column(TableId::PeaceSettlements, name)),
            seen_spans: HashSet::new(),
            seen_outcomes: HashSet::new(),
            seen_settlements: HashSet::new(),
            spans: Vec::new(),
            outcomes: Vec::new(),
            settled: Vec::new(),
            read_warnings: Vec::new(),
            fold_warnings: Vec::new(),
            tallies: Vec::new(),
            partial: false,
            refused: None,
            next_change: None,
        }
    }

    fn refuse(&mut self, why: String) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }

    fn recompute(&mut self) {
        let listed = game_model::peace::listings(self.spans.iter().cloned());
        let (deals, warnings) = game_model::peace::fold(&listed, &self.outcomes, &self.settled, &self.joins);
        let moves = game_model::peace::moves(&deals);
        let mut tallies = game_model::peace::tallies(&moves);
        tallies.sort_by(|a, b| {
            let a_first = a.steps.first().map_or(i32::MAX, |s| s.hour);
            let b_first = b.steps.first().map_or(i32::MAX, |s| s.hour);
            let a_tag = a.names.first().map_or("", |(t, _)| t.as_str());
            let b_tag = b.names.first().map_or("", |(t, _)| t.as_str());
            a.identity.0.cmp(&b.identity.0).then(a_first.cmp(&b_first)).then_with(|| a_tag.cmp(b_tag)).then(a.identity.1.cmp(&b.identity.1))
        });
        self.tallies = tallies;
        self.fold_warnings = warnings;
    }

    fn sync(&mut self, hour: i32) {
        let mut slot_count: HashMap<u32, u32> = HashMap::new();
        let mut key_count: HashMap<(&str, u32), u32> = HashMap::new();
        let mut present: HashSet<u64> = HashSet::new();
        let mut next: Option<i32> = None;
        let bump = |next: &mut Option<i32>, candidate: i32| {
            if candidate > hour {
                *next = Some(next.map_or(candidate, |held| held.min(candidate)));
            }
        };

        for tally in &self.tallies {
            for step in &tally.steps {
                bump(&mut next, step.hour);
            }
            for read in &tally.reads {
                bump(&mut next, read.hour);
            }
            let Some(counted) = tally.at(hour) else { continue };
            let ordinal = *slot_count.entry(counted.identity.0).and_modify(|n| *n += 1).or_insert(0);
            let shown_id = (u64::from(counted.identity.0) << 32) | u64::from(ordinal);
            let dup = *key_count.entry((counted.tag, counted.identity.0)).and_modify(|n| *n += 1).or_insert(0);
            let row_key = if dup == 0 {
                RowKey::new(format!("{}#{}", counted.tag, counted.identity.0))
            } else {
                RowKey::new(format!("{}#{}.{}", counted.tag, counted.identity.0, dup + 1))
            };
            let [name, paint, art] = self.identities.at(counted.tag, counted.hour.min(hour)).cells();
            let tag = Cell::Text(Text::new(counted.tag).map_or_else(|_| TextValue::NotRecorded(reason(NO_TAG)), TextValue::Known));
            let read_hour = Cell::Value(Value::known(Fixed::integer(i128::from(counted.hour))));
            let (gained, lost, net, vp) = if self.partial {
                let why = reason(PARTIAL);
                (
                    Cell::Value(Value::partial(Fixed::from(i64::from(counted.gained)), why.clone(), Bound::AtLeast)),
                    Cell::Value(Value::partial(Fixed::from(i64::from(counted.lost)), why.clone(), Bound::AtLeast)),
                    Cell::Value(Value::NotRecorded(why.clone())),
                    Cell::Value(Value::NotRecorded(why)),
                )
            } else {
                let vp = match counted.net_victory_points {
                    Some(sum) => Value::known(Fixed::integer(sum)),
                    None => Value::NotRecorded(reason(VP_NOT_RECORDED)),
                };
                (
                    Cell::Value(Value::known(Fixed::from(i64::from(counted.gained)))),
                    Cell::Value(Value::known(Fixed::from(i64::from(counted.lost)))),
                    Cell::Value(Value::known(Fixed::from(counted.net))),
                    Cell::Value(vp),
                )
            };
            self.shown.set(shown_id, row_key, vec![name, paint, art, tag, read_hour, gained, lost, net, vp]);
            present.insert(shown_id);
        }

        let gone: Vec<u64> = self.shown.ids().filter(|id| !present.contains(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }

        let mut active_warnings: Vec<String> = Vec::new();
        for warning in self.read_warnings.iter().chain(&self.fold_warnings) {
            if let Some(at) = warning.hour
                && at > hour
            {
                bump(&mut next, at);
                continue;
            }
            if !active_warnings.contains(&warning.text) {
                active_warnings.push(warning.text.clone());
            }
        }
        let population_note = if self.partial {
            Some(reason(PARTIAL))
        } else if !active_warnings.is_empty() {
            Some(reason(&active_warnings.join(" ")))
        } else {
            None
        };
        self.shown.populate(Population { refused: population_note, unplaced: 0, breakdown: None });
        self.next_change = next;
    }
}

impl Fold for TerritoryTransfers {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders_complete = self.joins.update_holders(&at.input(HOLDERS_INPUT), &at.input(NAMES_INPUT), at.hour);
        self.joins.update_links(&at.input(LINKS_INPUT), at.hour);

        let span_rows = at.input(SPANS_INPUT);
        let outcome_rows = at.input(OUTCOMES_INPUT);
        let settlement_rows = at.input(SETTLEMENTS_INPUT);

        let mut needs_sync = false;
        if self.refused.take().is_some() {
            self.shown.refuse(None);
            needs_sync = true;
        }
        if !self.partial && (!settlement_rows.complete() || !outcome_rows.complete() || !holders_complete) {
            self.partial = true;
            needs_sync = true;
        }

        let mut peace_changed = false;
        for (slot, key) in listed(&span_rows) {
            if self.seen_spans.insert(key) {
                match read_span(&span_rows, &self.span_cols, slot, key) {
                    Some(span) => {
                        self.spans.push(span);
                        peace_changed = true;
                    }
                    None => {
                        self.read_warnings.push(PeaceWarning::at(at.hour, format!("A peace conference's span at hour {} is not recorded in full; it is not shown.", at.hour)));
                        needs_sync = true;
                    }
                }
            }
        }
        for (slot, key) in listed(&outcome_rows) {
            if self.seen_outcomes.insert(key) {
                match read_outcome(&outcome_rows, &self.outcome_cols, slot, key) {
                    Some(outcome) => {
                        self.outcomes.push(outcome);
                        peace_changed = true;
                    }
                    None => {
                        self.read_warnings.push(PeaceWarning::at(at.hour, format!("A peace outcome at hour {} is not recorded in full; it is not shown.", at.hour)));
                        needs_sync = true;
                    }
                }
            }
        }
        for (slot, key) in listed(&settlement_rows) {
            let sequence = key as u64;
            if self.seen_settlements.insert(sequence) {
                match read_settlement(&settlement_rows, &self.settlement_cols, slot, key, at.hour) {
                    Some(settlement) => {
                        self.settled.push(settlement);
                        peace_changed = true;
                    }
                    None => {
                        self.read_warnings.push(PeaceWarning::at(at.hour, format!("A peace settlement at hour {} is not recorded in full; it is not shown.", at.hour)));
                        needs_sync = true;
                    }
                }
            }
        }

        if peace_changed {
            self.recompute();
            needs_sync = true;
        }
        if self.next_change.is_some_and(|next| at.hour >= next) {
            needs_sync = true;
        }
        if needs_sync {
            self.sync(at.hour);
        }
    }

    fn gap(&mut self, why: &str) {
        self.joins.gap();
        self.partial = true;
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }
}
