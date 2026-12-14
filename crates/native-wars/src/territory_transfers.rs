use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, Identities, NAME, PAINT, Shape, Shown, State, TAG};
use game_model::peace::{
    ConferenceSpan, Identity, Joins, Outcome, PeaceGovernment, PeaceWarning, SettledAction, SettledSubject, SettledTransfer, Settlement, Tally, TallyRead, TallyStep,
};
use replay_data::rows::{SettledPeaceAction, SettledPeaceSubject, SettledPeaceTransfer, TableId};
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

use crate::casualty_totals::{hour_of, number_of, one_record, put_why, why_of};

pub const PARTIAL: &str = "Peace deals or ownership were not recorded for part of the campaign before this date, so only the transfers seen are counted";
pub const VP_NOT_RECORDED: &str = "Victory points of a transferred state are not recorded by this date";
const NO_TAG: &str = "The recording holds no tag for this country";

const UNKNOWN: u32 = u32::MAX;
const NONE: u32 = u32::MAX;

pub const READ_HOUR: ColumnSpec = ColumnSpec::new(
    "read-hour",
    CellKind::Value,
    "The game hour of the country's latest peace transfer read, at which its tag and identity were read",
)
.label("Read Hour");

pub const GAINED: ColumnSpec = ColumnSpec::new(
    "gained",
    CellKind::Value,
    "States gained by this country in peace settlements observed through the hour; marked at least after any unobserved settlement, ownership or holder hour",
)
.label("States Gained");

pub const LOST: ColumnSpec = ColumnSpec::new(
    "lost",
    CellKind::Value,
    "States lost by this country in peace settlements observed through the hour; marked at least after any unobserved settlement, ownership or holder hour",
)
.label("States Lost");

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
.label("Victory Points");

pub static TERRITORY_TRANSFERS: Descriptor = Descriptor {
    name: "wars.territory-transfers",
    version: 2,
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

fn put_hour(hour: i32, w: &mut Writer) {
    w.i64(i64::from(hour));
}

fn put_number(number: u32, w: &mut Writer) {
    w.u64(u64::from(number));
}

fn put_opt_hour(hour: &Option<i32>, w: &mut Writer) {
    w.opt(hour, |w, &hour| put_hour(hour, w));
}

fn opt_hour_of(r: &mut Reader<'_>) -> Result<Option<i32>, CodecError> {
    r.opt(hour_of)
}

fn put_tag(tag: &Arc<str>, w: &mut Writer) {
    w.str(tag);
}

fn tag_of(r: &mut Reader<'_>) -> Result<Arc<str>, CodecError> {
    r.str()
}

fn put_unit(_: &(), _: &mut Writer) {}

fn unit_of(_: &mut Reader<'_>) -> Result<(), CodecError> {
    Ok(())
}

fn put_open_row(row: &(u32, u32, Arc<str>, i32), w: &mut Writer) {
    put_number(row.0, w);
    put_number(row.1, w);
    w.str(&row.2);
    put_hour(row.3, w);
}

fn open_row_of(r: &mut Reader<'_>) -> Result<(u32, u32, Arc<str>, i32), CodecError> {
    Ok((number_of(r)?, number_of(r)?, r.str()?, hour_of(r)?))
}

fn put_open_tags(tags: &BTreeMap<Arc<str>, i32>, w: &mut Writer) {
    w.usize(tags.len());
    for (tag, &first) in tags {
        w.str(tag);
        put_hour(first, w);
    }
}

fn open_tags_of(r: &mut Reader<'_>) -> Result<BTreeMap<Arc<str>, i32>, CodecError> {
    let mut tags = BTreeMap::new();
    for _ in 0..r.usize()? {
        let tag = r.str()?;
        tags.insert(tag, hour_of(r)?);
    }
    Ok(tags)
}

fn put_open_holders(holders: &BTreeMap<(Arc<str>, u32), i32>, w: &mut Writer) {
    w.usize(holders.len());
    for ((tag, id), &first) in holders {
        w.str(tag);
        put_number(*id, w);
        put_hour(first, w);
    }
}

fn open_holders_of(r: &mut Reader<'_>) -> Result<BTreeMap<(Arc<str>, u32), i32>, CodecError> {
    let mut holders = BTreeMap::new();
    for _ in 0..r.usize()? {
        let held = (r.str()?, number_of(r)?);
        holders.insert(held, hour_of(r)?);
    }
    Ok(holders)
}

fn put_tag_runs(runs: &Vec<(Arc<str>, i32, i32)>, w: &mut Writer) {
    w.list(runs, |w, (tag, first, last)| {
        w.str(tag);
        put_hour(*first, w);
        put_hour(*last, w);
    });
}

fn tag_runs_of(r: &mut Reader<'_>) -> Result<Vec<(Arc<str>, i32, i32)>, CodecError> {
    r.list(|r| Ok((r.str()?, hour_of(r)?, hour_of(r)?)))
}

fn put_holder_runs(runs: &Vec<(u32, Arc<str>, i32, i32)>, w: &mut Writer) {
    w.list(runs, |w, (id, tag, first, last)| {
        put_number(*id, w);
        w.str(tag);
        put_hour(*first, w);
        put_hour(*last, w);
    });
}

fn holder_runs_of(r: &mut Reader<'_>) -> Result<Vec<(u32, Arc<str>, i32, i32)>, CodecError> {
    r.list(|r| Ok((number_of(r)?, r.str()?, hour_of(r)?, hour_of(r)?)))
}

fn put_open_link(link: &(u32, i32), w: &mut Writer) {
    put_number(link.0, w);
    put_hour(link.1, w);
}

fn open_link_of(r: &mut Reader<'_>) -> Result<(u32, i32), CodecError> {
    Ok((number_of(r)?, hour_of(r)?))
}

fn put_link_runs(runs: &Vec<(u32, i32, i32)>, w: &mut Writer) {
    w.list(runs, |w, &(slot, first, last)| {
        put_number(slot, w);
        put_hour(first, w);
        put_hour(last, w);
    });
}

fn link_runs_of(r: &mut Reader<'_>) -> Result<Vec<(u32, i32, i32)>, CodecError> {
    r.list(|r| Ok((number_of(r)?, hour_of(r)?, hour_of(r)?)))
}

fn put_span(span: &ConferenceSpan, w: &mut Writer) {
    w.u64(span.conference);
    put_hour(span.hour, w);
    put_hour(span.first_observed_hour, w);
    put_hour(span.last_observed_hour, w);
    put_opt_hour(&span.first_finalized_hour, w);
    put_opt_hour(&span.first_absent_hour, w);
    w.u8(span.comparison);
    put_opt_hour(&span.compared_hour, w);
}

fn span_of(r: &mut Reader<'_>) -> Result<ConferenceSpan, CodecError> {
    Ok(ConferenceSpan {
        conference: r.u64()?,
        hour: hour_of(r)?,
        first_observed_hour: hour_of(r)?,
        last_observed_hour: hour_of(r)?,
        first_finalized_hour: opt_hour_of(r)?,
        first_absent_hour: opt_hour_of(r)?,
        comparison: r.u8()?,
        compared_hour: opt_hour_of(r)?,
    })
}

fn put_outcome(outcome: &Outcome, w: &mut Writer) {
    put_hour(outcome.after, w);
    put_number(outcome.ordinal, w);
    w.u8(outcome.observation);
    w.opt(&outcome.conference, |w, &conference| w.u64(conference));
    put_hour(outcome.before, w);
    w.u8(outcome.change);
    put_number(outcome.group, w);
    put_number(outcome.state, w);
    put_number(outcome.from.0, w);
    put_number(outcome.from.1, w);
    put_number(outcome.to.0, w);
    put_number(outcome.to.1, w);
    w.opt(&outcome.victory_points, |w, &points| w.i64(points));
}

fn outcome_of(r: &mut Reader<'_>) -> Result<Outcome, CodecError> {
    Ok(Outcome {
        after: hour_of(r)?,
        ordinal: number_of(r)?,
        observation: r.u8()?,
        conference: r.opt(|r| r.u64())?,
        before: hour_of(r)?,
        change: r.u8()?,
        group: number_of(r)?,
        state: number_of(r)?,
        from: (number_of(r)?, number_of(r)?),
        to: (number_of(r)?, number_of(r)?),
        victory_points: r.opt(|r| r.i64())?,
    })
}

fn put_numbers(numbers: &[u32], w: &mut Writer) {
    w.list(numbers, |w, &number| put_number(number, w));
}

fn numbers_of(r: &mut Reader<'_>) -> Result<Vec<u32>, CodecError> {
    r.list(number_of)
}

fn put_settlement(settled: &Settlement, w: &mut Writer) {
    put_hour(settled.publication_hour, w);
    w.u64(settled.sequence);
    w.opt(&settled.conference, |w, &conference| w.u64(conference));
    put_opt_hour(&settled.hour, w);
    put_numbers(&settled.winners, w);
    put_numbers(&settled.losers, w);
    w.list(&settled.actions, |w, action| {
        put_number(action.country, w);
        put_number(action.turn, w);
        put_number(action.ordinal, w);
        put_number(action.taker, w);
        put_number(action.giver, w);
        w.u8(action.form);
        put_opt_hour(&action.state, w);
        w.opt(&action.country_operand, |w, &country| put_number(country, w));
        w.opt(&action.ship, |w, &ship| w.u64(ship));
    });
    w.list(&settled.transfers, |w, transfer| {
        put_hour(transfer.state, w);
        put_number(transfer.taker, w);
        w.bool(transfer.automatic);
    });
    w.list(&settled.subjects, |w, subject| {
        put_number(subject.overlord, w);
        put_number(subject.subject, w);
    });
    w.opt(&settled.failure, |w, failure| w.list(failure, |w, &byte| w.u8(byte)));
    w.u64(settled.omitted);
}

fn settlement_of(r: &mut Reader<'_>) -> Result<Settlement, CodecError> {
    Ok(Settlement {
        publication_hour: hour_of(r)?,
        sequence: r.u64()?,
        conference: r.opt(|r| r.u64())?,
        hour: opt_hour_of(r)?,
        winners: numbers_of(r)?,
        losers: numbers_of(r)?,
        actions: r.list(|r| {
            Ok(SettledAction {
                country: number_of(r)?,
                turn: number_of(r)?,
                ordinal: number_of(r)?,
                taker: number_of(r)?,
                giver: number_of(r)?,
                form: r.u8()?,
                state: opt_hour_of(r)?,
                country_operand: r.opt(number_of)?,
                ship: r.opt(|r| r.u64())?,
            })
        })?,
        transfers: r.list(|r| Ok(SettledTransfer { state: hour_of(r)?, taker: number_of(r)?, automatic: r.bool()? }))?,
        subjects: r.list(|r| Ok(SettledSubject { overlord: number_of(r)?, subject: number_of(r)? }))?,
        failure: r.opt(|r| r.list(|r| r.u8()))?,
        omitted: r.u64()?,
    })
}

fn put_warning(warning: &PeaceWarning, w: &mut Writer) {
    put_opt_hour(&warning.hour, w);
    w.str(&warning.text);
}

fn warning_of(r: &mut Reader<'_>) -> Result<PeaceWarning, CodecError> {
    Ok(PeaceWarning { hour: opt_hour_of(r)?, text: r.str()?.to_string() })
}

fn put_tally(tally: &Tally, w: &mut Writer) {
    put_number(tally.identity.0, w);
    put_number(tally.identity.1, w);
    w.list(&tally.names, |w, (tag, hour)| {
        w.str(tag);
        put_hour(*hour, w);
    });
    w.list(&tally.steps, |w, step| {
        put_hour(step.hour, w);
        put_number(step.gained, w);
        put_number(step.lost, w);
        w.usize(step.named);
    });
    w.list(&tally.reads, |w, read| {
        put_hour(read.hour, w);
        w.i128(read.points);
    });
}

fn tally_of(r: &mut Reader<'_>) -> Result<Tally, CodecError> {
    Ok(Tally {
        identity: (number_of(r)?, number_of(r)?),
        names: r.list(|r| Ok((r.str()?.to_string(), hour_of(r)?)))?,
        steps: r.list(|r| Ok(TallyStep { hour: hour_of(r)?, gained: number_of(r)?, lost: number_of(r)?, named: r.usize()? }))?,
        reads: r.list(|r| Ok(TallyRead { hour: hour_of(r)?, points: r.i128()? }))?,
    })
}

struct Appended<T> {
    items: Vec<T>,
    told: Option<usize>,
}

impl<T> Appended<T> {
    fn new() -> Self {
        Self { items: Vec::new(), told: None }
    }

    fn push(&mut self, item: T) {
        self.items.push(item);
    }

    fn export(&self, part: u8, out: &mut dyn FnMut(u128, &[u8]), put: impl Fn(&T, &mut Writer)) {
        for (at, item) in self.items.iter().enumerate() {
            out(handover::key(part, at as u128 + 1), handover::bytes(|w| put(item, w)).as_slice());
        }
    }

    fn import(&mut self, part: u8, records: &[(u128, Vec<u8>)], what: &str, take: impl Fn(&mut Reader<'_>) -> Result<T, CodecError>) -> Result<(), String> {
        let mut held: BTreeMap<u128, T> = BTreeMap::new();
        for (low, bytes) in handover::of(records, part) {
            held.insert(low, handover::read(what, bytes, &take)?);
        }
        if held.keys().enumerate().any(|(at, &low)| low != at as u128 + 1) {
            return Err(format!("the handed-over {what} are not numbered from one without a gap"));
        }
        self.items = held.into_values().collect();
        self.told = None;
        Ok(())
    }

    fn changed(&mut self, part: u8, out: &mut dyn FnMut(u128, Option<&[u8]>), put: impl Fn(&T, &mut Writer)) -> bool {
        let Some(told) = self.told.replace(self.items.len()) else {
            return false;
        };
        for (at, item) in self.items.iter().enumerate().skip(told) {
            out(handover::key(part, at as u128 + 1), Some(handover::bytes(|w| put(item, w)).as_slice()));
        }
        true
    }
}

fn replace_all<V: Clone + PartialEq>(kept: &mut Kept<u32, V>, next: Vec<V>) {
    let len = next.len();
    let gone: Vec<u32> = kept.keys().filter(|&&at| at as usize >= len).copied().collect();
    for at in gone {
        kept.remove(&at);
    }
    for (at, value) in next.into_iter().enumerate() {
        let at = at as u32;
        if kept.get(&at) != Some(&value) {
            kept.insert(at, value);
        }
    }
}

const JOINS: u8 = handover::OWN + 1;

#[derive(Default)]
struct HistoricalJoins {
    tag_col: usize,
    name_col: usize,
    canonical_col: usize,
    tags: Kept<u32, Arc<str>>,
    open_rows: Kept<u128, (u32, u32, Arc<str>, i32)>,
    open_identity: Kept<Identity, BTreeMap<Arc<str>, i32>>,
    open_slot: Kept<u32, BTreeMap<(Arc<str>, u32), i32>>,
    closed_identity: Kept<Identity, Vec<(Arc<str>, i32, i32)>>,
    closed_slot: Kept<u32, Vec<(u32, Arc<str>, i32, i32)>>,
    last_holder_hour: Option<i32>,
    open_links: Kept<u32, (u32, i32)>,
    closed_links: Kept<u32, Vec<(u32, i32, i32)>>,
    last_link_hour: Option<i32>,
    told: Scalars,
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
        if !self.open_identity.get(&(slot, id)).is_some_and(|tags| tags.contains_key(&tag)) {
            self.open_identity.get_or_insert_with((slot, id), BTreeMap::new).insert(Arc::clone(&tag), hour);
        }
        let held = (tag, id);
        if !self.open_slot.get(&slot).is_some_and(|holders| holders.contains_key(&held)) {
            self.open_slot.get_or_insert_with(slot, BTreeMap::new).insert(held, hour);
        }
    }

    fn close_holder_entry(&mut self, slot: u32, id: u32, tag: Arc<str>, first: i32, last: i32) {
        if self.open_identity.get(&(slot, id)).is_some_and(|tags| tags.contains_key(&tag))
            && let Some(map) = self.open_identity.get_mut(&(slot, id))
        {
            map.remove(&tag);
            if map.is_empty() {
                self.open_identity.remove(&(slot, id));
            }
        }
        let held = (Arc::clone(&tag), id);
        if self.open_slot.get(&slot).is_some_and(|holders| holders.contains_key(&held))
            && let Some(map) = self.open_slot.get_mut(&slot)
        {
            map.remove(&held);
            if map.is_empty() {
                self.open_slot.remove(&slot);
            }
        }
        if first <= last {
            self.closed_identity.get_or_insert_with((slot, id), Vec::new).push((Arc::clone(&tag), first, last));
            self.closed_slot.get_or_insert_with(slot, Vec::new).push((id, tag, first, last));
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
        let drained: Vec<(u32, u32, Arc<str>, i32)> = self.open_rows.iter().map(|(_, v)| v.clone()).collect();
        self.open_rows.clear();
        self.open_identity.clear();
        self.open_slot.clear();
        for (slot, id, tag, first) in drained {
            if first <= last {
                self.closed_identity.get_or_insert_with((slot, id), Vec::new).push((Arc::clone(&tag), first, last));
                self.closed_slot.get_or_insert_with(slot, Vec::new).push((id, tag, first, last));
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
            let rows = holders.rows();
            let spelled = crate::casualty_totals::own_spellings(holders, self.tag_col, &rows);
            for (_, key) in rows {
                let (number, slot, id) = ((key >> 96) as u32, (key >> 32) as u32, key as u32);
                if number == UNKNOWN || slot == NONE {
                    continue;
                }
                if let Some(tag) = self.resolve_tag(number, spelled.get(&number).copied(), names) {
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
        let mut deleted: Vec<u128> = holders.deleted().iter().map(|&(_, key)| key).collect();
        deleted.sort_unstable();
        for key in deleted {
            self.close_holder_key(key);
        }
        let touched = holders.touched();
        let spelled = crate::casualty_totals::own_spellings(holders, self.tag_col, &touched);
        for (_, key) in touched {
            if self.open_rows.contains_key(&key) {
                continue;
            }
            let (number, slot, id) = ((key >> 96) as u32, (key >> 32) as u32, key as u32);
            if number == UNKNOWN || slot == NONE {
                continue;
            }
            if let Some(tag) = self.resolve_tag(number, spelled.get(&number).copied(), names) {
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
            self.closed_links.get_or_insert_with(raw, Vec::new).push((slot, first, last));
        }
    }

    fn close_all_links(&mut self) {
        let Some(last) = self.last_link_hour.take() else { return };
        let drained: Vec<(u32, (u32, i32))> = self.open_links.iter().map(|(&raw, &link)| (raw, link)).collect();
        self.open_links.clear();
        for (raw, (slot, first)) in drained {
            if first <= last {
                self.closed_links.get_or_insert_with(raw, Vec::new).push((slot, first, last));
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
                if !self.open_links.contains_key(&raw) {
                    self.open_links.insert(raw, (slot, hour));
                }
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
                    if !self.open_links.contains_key(&raw) {
                        self.open_links.insert(raw, (slot, hour));
                    }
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

    fn parts() -> [u8; 9] {
        std::array::from_fn(|at| JOINS + at as u8)
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            put_opt_hour(&self.last_holder_hour, w);
            put_opt_hour(&self.last_link_hour, w);
        })
    }

    fn settle(&mut self) {
        self.tags.settle();
        self.open_rows.settle();
        self.open_identity.settle();
        self.open_slot.settle();
        self.closed_identity.settle();
        self.closed_slot.settle();
        self.open_links.settle();
        self.closed_links.settle();
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let [fields, tags, open_rows, open_identity, open_slot, closed_identity, closed_slot, open_links, closed_links] = Self::parts();
        out(handover::key(fields, 0), self.scalars().as_slice());
        self.tags.export(tags, out, put_tag)
            && self.open_rows.export(open_rows, out, put_open_row)
            && self.open_identity.export(open_identity, out, put_open_tags)
            && self.open_slot.export(open_slot, out, put_open_holders)
            && self.closed_identity.export(closed_identity, out, put_tag_runs)
            && self.closed_slot.export(closed_slot, out, put_holder_runs)
            && self.open_links.export(open_links, out, put_open_link)
            && self.closed_links.export(closed_links, out, put_link_runs)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let [fields, tags, open_rows, open_identity, open_slot, closed_identity, closed_slot, open_links, closed_links] = Self::parts();
        (self.last_holder_hour, self.last_link_hour) = one_record(records, fields, "territory joins' fields", |r| Ok((opt_hour_of(r)?, opt_hour_of(r)?)))?;
        self.told.import();
        self.tags.import(tags, records, tag_of)?;
        self.open_rows.import(open_rows, records, open_row_of)?;
        self.open_identity.import(open_identity, records, open_tags_of)?;
        self.open_slot.import(open_slot, records, open_holders_of)?;
        self.closed_identity.import(closed_identity, records, tag_runs_of)?;
        self.closed_slot.import(closed_slot, records, holder_runs_of)?;
        self.open_links.import(open_links, records, open_link_of)?;
        self.closed_links.import(closed_links, records, link_runs_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let [fields, tags, open_rows, open_identity, open_slot, closed_identity, closed_slot, open_links, closed_links] = Self::parts();
        let scalars = self.told.changed(handover::key(fields, 0), self.scalars(), out);
        let tags = self.tags.changed(tags, out, put_tag);
        let open_rows = self.open_rows.changed(open_rows, out, put_open_row);
        let open_identity = self.open_identity.changed(open_identity, out, put_open_tags);
        let open_slot = self.open_slot.changed(open_slot, out, put_open_holders);
        let closed_identity = self.closed_identity.changed(closed_identity, out, put_tag_runs);
        let closed_slot = self.closed_slot.changed(closed_slot, out, put_holder_runs);
        let open_links = self.open_links.changed(open_links, out, put_open_link);
        let closed_links = self.closed_links.changed(closed_links, out, put_link_runs);
        scalars && tags && open_rows && open_identity && open_slot && closed_identity && closed_slot && open_links && closed_links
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
    seen_spans: Kept<u128, ()>,
    seen_outcomes: Kept<u128, ()>,
    seen_settlements: Kept<u64, ()>,
    spans: Appended<ConferenceSpan>,
    outcomes: Appended<Outcome>,
    settled: Appended<Settlement>,
    read_warnings: Appended<PeaceWarning>,
    fold_warnings: Kept<u32, PeaceWarning>,
    tallies: Kept<u32, Tally>,
    partial: bool,
    refused: Option<String>,
    next_change: Option<i32>,
    told: Scalars,
}

const FIELDS_PART: u8 = handover::OWN;
const SEEN_SPANS_PART: u8 = handover::OWN + 10;
const SEEN_OUTCOMES_PART: u8 = handover::OWN + 11;
const SEEN_SETTLEMENTS_PART: u8 = handover::OWN + 12;
const SPANS_PART: u8 = handover::OWN + 13;
const OUTCOMES_PART: u8 = handover::OWN + 14;
const SETTLED_PART: u8 = handover::OWN + 15;
const READ_WARNINGS_PART: u8 = handover::OWN + 16;
const FOLD_WARNINGS_PART: u8 = handover::OWN + 17;
const TALLIES_PART: u8 = handover::OWN + 18;

impl TerritoryTransfers {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::new(table_columns()),
            identities: Arc::clone(&facts.identities),
            joins: HistoricalJoins::new(),
            span_cols: SPAN_COLUMNS.map(|name| fold::column(TableId::PeaceConferenceSpans, name)),
            outcome_cols: OUTCOME_COLUMNS.map(|name| fold::column(TableId::PeaceOutcomes, name)),
            settlement_cols: SETTLEMENT_COLUMNS.map(|name| fold::column(TableId::PeaceSettlements, name)),
            seen_spans: Kept::new(),
            seen_outcomes: Kept::new(),
            seen_settlements: Kept::new(),
            spans: Appended::new(),
            outcomes: Appended::new(),
            settled: Appended::new(),
            read_warnings: Appended::new(),
            fold_warnings: Kept::new(),
            tallies: Kept::new(),
            partial: false,
            refused: None,
            next_change: None,
            told: Scalars::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.bool(self.partial);
            put_why(&self.refused, w);
            put_opt_hour(&self.next_change, w);
        })
    }

    fn settle_kept(&mut self) {
        self.joins.settle();
        self.seen_spans.settle();
        self.seen_outcomes.settle();
        self.seen_settlements.settle();
        self.fold_warnings.settle();
        self.tallies.settle();
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why.as_str())));
        self.refused = Some(why.to_string());
    }

    fn recompute(&mut self) {
        let listed = game_model::peace::listings(self.spans.items.iter().cloned());
        let (deals, warnings) = game_model::peace::fold(&listed, &self.outcomes.items, &self.settled.items, &self.joins);
        let moves = game_model::peace::moves(&deals);
        let mut tallies = game_model::peace::tallies(&moves);
        tallies.sort_by(|a, b| {
            let a_first = a.steps.first().map_or(i32::MAX, |s| s.hour);
            let b_first = b.steps.first().map_or(i32::MAX, |s| s.hour);
            let a_tag = a.names.first().map_or("", |(t, _)| t.as_str());
            let b_tag = b.names.first().map_or("", |(t, _)| t.as_str());
            a.identity.0.cmp(&b.identity.0).then(a_first.cmp(&b_first)).then_with(|| a_tag.cmp(b_tag)).then(a.identity.1.cmp(&b.identity.1))
        });
        replace_all(&mut self.tallies, tallies);
        replace_all(&mut self.fold_warnings, warnings);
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

        for (_, tally) in self.tallies.iter() {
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
            let [name, paint, art] = self.identities.at_slot(counted.tag, counted.identity.0, counted.hour.min(hour)).cells();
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
        for warning in self.read_warnings.items.iter().chain(self.fold_warnings.iter().map(|(_, warning)| warning)) {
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
            if !self.seen_spans.contains_key(&key) && self.seen_spans.insert(key, ()).is_none() {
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
            if !self.seen_outcomes.contains_key(&key) && self.seen_outcomes.insert(key, ()).is_none() {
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
            if !self.seen_settlements.contains_key(&sequence) && self.seen_settlements.insert(sequence, ()).is_none() {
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
        self.settle_kept();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.settle_kept();
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.settle_kept();
        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(FIELDS_PART, 0), self.scalars().as_slice());
        self.spans.export(SPANS_PART, out, put_span);
        self.outcomes.export(OUTCOMES_PART, out, put_outcome);
        self.settled.export(SETTLED_PART, out, put_settlement);
        self.read_warnings.export(READ_WARNINGS_PART, out, put_warning);
        self.shown.export(handover::SHOWN, out)
            && self.joins.export(out)
            && self.seen_spans.export(SEEN_SPANS_PART, out, put_unit)
            && self.seen_outcomes.export(SEEN_OUTCOMES_PART, out, put_unit)
            && self.seen_settlements.export(SEEN_SETTLEMENTS_PART, out, put_unit)
            && self.fold_warnings.export(FOLD_WARNINGS_PART, out, put_warning)
            && self.tallies.export(TALLIES_PART, out, put_tally)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let mut parts = vec![
            handover::SHOWN,
            FIELDS_PART,
            SEEN_SPANS_PART,
            SEEN_OUTCOMES_PART,
            SEEN_SETTLEMENTS_PART,
            SPANS_PART,
            OUTCOMES_PART,
            SETTLED_PART,
            READ_WARNINGS_PART,
            FOLD_WARNINGS_PART,
            TALLIES_PART,
        ];
        parts.extend(HistoricalJoins::parts());
        handover::claimed(records, &parts)?;
        (self.partial, self.refused, self.next_change) = one_record(records, FIELDS_PART, "territory transfers' fields", |r| Ok((r.bool()?, why_of(r)?, opt_hour_of(r)?)))?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.joins.import(records)?;
        self.seen_spans.import(SEEN_SPANS_PART, records, unit_of)?;
        self.seen_outcomes.import(SEEN_OUTCOMES_PART, records, unit_of)?;
        self.seen_settlements.import(SEEN_SETTLEMENTS_PART, records, unit_of)?;
        self.spans.import(SPANS_PART, records, "peace conference spans", span_of)?;
        self.outcomes.import(OUTCOMES_PART, records, "peace outcomes", outcome_of)?;
        self.settled.import(SETTLED_PART, records, "peace settlements", settlement_of)?;
        self.read_warnings.import(READ_WARNINGS_PART, records, "peace read warnings", warning_of)?;
        self.fold_warnings.import(FOLD_WARNINGS_PART, records, warning_of)?;
        self.tallies.import(TALLIES_PART, records, tally_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(FIELDS_PART, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let joins = self.joins.changed(out);
        let seen_spans = self.seen_spans.changed(SEEN_SPANS_PART, out, put_unit);
        let seen_outcomes = self.seen_outcomes.changed(SEEN_OUTCOMES_PART, out, put_unit);
        let seen_settlements = self.seen_settlements.changed(SEEN_SETTLEMENTS_PART, out, put_unit);
        let spans = self.spans.changed(SPANS_PART, out, put_span);
        let outcomes = self.outcomes.changed(OUTCOMES_PART, out, put_outcome);
        let settled = self.settled.changed(SETTLED_PART, out, put_settlement);
        let read_warnings = self.read_warnings.changed(READ_WARNINGS_PART, out, put_warning);
        let fold_warnings = self.fold_warnings.changed(FOLD_WARNINGS_PART, out, put_warning);
        let tallies = self.tallies.changed(TALLIES_PART, out, put_tally);
        scalars && shown && joins && seen_spans && seen_outcomes && seen_settlements && spans && outcomes && settled && read_warnings && fold_warnings && tallies
    }
}
