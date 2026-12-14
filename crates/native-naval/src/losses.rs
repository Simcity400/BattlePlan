use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::banked::Banked;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::uncounted::Uncounted;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, ParamSpec, Shape, Shown, State, TAG};
use game_model::naval_losses::{
    CONVOYS, SHIPS, counting_from, month_delta, month_opening, month_partial_note, month_start, partial_note,
};
use replay_data::rows::{NavalLossTotalRow, TableId};
use views::series::part_key;
use widget_data::model::{Cell, CodecError, Column, Reader, Writer};
use widget_data::{Bound, Fixed, Format, Value};

pub const LOST: u8 = NavalLossTotalRow::LOST;
pub const SUNK_BY: u8 = NavalLossTotalRow::SUNK_BY;
pub const BOTH: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Running,
    Month,
}

impl Period {
    pub fn from_param(value: &str) -> Self {
        match value {
            "month" => Self::Month,
            _ => Self::Running,
        }
    }
}

pub const PERIOD_PARAM: ParamSpec = ParamSpec {
    name: "period",
    choices: &["running", "month"],
    default: "running",
    meaning: "Whether to count cumulative naval losses since counting began in the branch, across loads (running), or losses within the current calendar month (month)",
};

pub fn part(attribution: u8, kind: u8) -> u32 {
    u32::from(attribution) * 3 + u32::from(kind)
}

pub const LOST_COL: ColumnSpec = ColumnSpec::new("lost", CellKind::Value, "Ships and convoys the country lost in the selected period").label("Lost").unit("Ships And Convoys");
pub const SUNK_COL: ColumnSpec = ColumnSpec::new("sunk", CellKind::Value, "Enemy ships and convoys the country sank in the selected period").label("Sunk By").unit("Ships And Convoys");
pub const LOST_PARTS: ColumnSpec = ColumnSpec::new("lost:", CellKind::Value, "The country's losses of one kind, lost:ships or lost:convoys, in the selected period").family().words(part_words);
pub const SUNK_PARTS: ColumnSpec = ColumnSpec::new("sunk:", CellKind::Value, "Enemy losses of one kind the country inflicted, sunk:ships or sunk:convoys, in the selected period").family().words(part_words);

fn part_words(key: &str) -> Option<String> {
    COLUMN_KEYS.iter().find(|(column, _)| *column == key).map(|(_, label)| (*label).to_owned())
}

pub static LOSSES: Descriptor = Descriptor {
    name: "naval.losses",
    version: 7,
    title: "Naval losses by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row per country held at the hour, or with recorded naval loss totals; the series is keyed by (slot << 32) | part, part = attribution * 3 + kind (attribution 0 lost, 1 sunk by; kind 0 ships, 1 convoys, 2 both)",
    columns: &[NAME, PAINT, ART, TAG, LOST_COL, SUNK_COL, LOST_PARTS, SUNK_PARTS],
    cadence: Cadence::Hourly,
    content: false,
    params: &[PERIOD_PARAM],
    missing: "The hour is refused (and the series dark) while TagHolders or NavalLossTotals is not complete, or while neither ships nor convoys are being counted; a kind whose counting has not begun is not recorded with its reason, and so is the sum of both kinds; in month mode a kind whose month opening count was not recorded is not recorded with its reason; a total the recording could not keep or that is negative is not recorded; sinkings the game may have forgotten, or could not list, make the count a lower bound, at least that many, in the table and in the series (cleared for a clean calendar month when reads are continuous from its opening); a held country with no naval loss rows lost and sank nothing since the counting began, so each kind being counted is zero for it. The recorder counts each run from zero; a carried join hands this fold the branch's totals so far and the running count adds the new run's to them, at least, naming the hours, when the join missed hours or the run's first hour; a month that began before a load counts only the losses since it, at least that many",
};

pub(crate) const FIELDS: [&str; 5] = ["total", "unknown", "counted_from", "known", "lost_from"];

pub static DATASET: Dataset = Dataset {
    descriptor: &LOSSES,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::NavalLossTotals, columns: &FIELDS, keyed: false }],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: true,
    open: |instance, facts| {
        let period = Period::from_param(instance.params.get(PERIOD_PARAM.name).unwrap_or(PERIOD_PARAM.default));
        fold::lent(NavalLosses::with_period(period), facts, DATASET.inputs)
    },
};

pub const ABSENT: &str = "Naval losses were not recorded for this country at this hour";
pub const MISSED_AT_LOAD: &str = "Sinkings in hours the recording missed at a load are not counted";
pub const MONTH_BEFORE_LOAD: &str = "Losses this month before the last load are not counted";
pub const NOT_COUNTING: &str = "Naval losses are not known at this hour because they were not read in full after counting began.";
pub const SHIPS_NOT_COUNTING: &str = "Ships sunk are not known at this hour: their losses were not read whole after the counting began";
pub const CONVOYS_NOT_COUNTING: &str = "Convoys sunk are not known at this hour: their losses were not read whole after the counting began";
pub const TOTAL_LOST: &str = "The recording could not keep this naval loss total at this hour";
pub const MONTH_OPENING_MISSING: &str = "The month's opening count was not recorded";
pub const NEGATIVE_TOTAL: &str = "The recorded naval loss total is negative at this hour";
pub(crate) const UNPLACED_WHY: &str = "Some naval losses could not be placed on a country at this hour";

const COLUMN_KEYS: [(&str, &str); 6] = [("lost", "Lost"), ("sunk", "Sunk By"), ("lost:ships", "Ships"), ("lost:convoys", "Convoys"), ("sunk:ships", "Ships"), ("sunk:convoys", "Convoys")];
const COLUMN_PARTS: [(u8, u8); 6] = [(LOST, BOTH), (SUNK_BY, BOTH), (LOST, SHIPS), (LOST, CONVOYS), (SUNK_BY, SHIPS), (SUNK_BY, CONVOYS)];

fn columns() -> Vec<Column> {
    let mut cols = vec![Column::new(NAME.key, NAME.label), Column::new(PAINT.key, PAINT.label), Column::new(ART.key, ART.label), Column::new(TAG.key, TAG.label)];
    cols.extend(COLUMN_KEYS.iter().map(|&(key, label)| Column::new(key, label).format(Format::Integer)));
    cols
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) total: Option<i64>,
    pub(crate) unknown: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) known: bool,
    pub(crate) counted_from: Option<i32>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Count {
    Known(i64, Option<String>),
    Missing(String),
}

impl Count {
    pub(crate) fn add(self, other: Count) -> Count {
        match (self, other) {
            (Count::Missing(why), _) | (_, Count::Missing(why)) => Count::Missing(why),
            (Count::Known(a, ra), Count::Known(b, rb)) => match a.checked_add(b) {
                None => Count::Missing(TOTAL_LOST.to_owned()),
                Some(sum) => Count::Known(
                    sum,
                    match (ra, rb) {
                        (Some(a), Some(b)) => Some(format!("{a} {b}")),
                        (a, b) => a.or(b),
                    },
                ),
            },
        }
    }

    pub(crate) fn value(&self) -> Value {
        match self {
            Count::Missing(why) => Value::NotRecorded(reason(why)),
            Count::Known(n, None) => Value::known(Fixed::integer(i128::from(*n))),
            Count::Known(n, Some(why)) => Value::partial(Fixed::integer(i128::from(*n)), reason(why), Bound::AtLeast),
        }
    }

    pub(crate) fn reading(&self) -> Reading {
        match self {
            Count::Missing(why) => Reading::Missing(Arc::from(why.as_str())),
            Count::Known(n, Some(why)) => Reading::AtLeast(*n, Arc::from(why.as_str())),
            Count::Known(n, None) => Reading::Value(*n),
        }
    }
}

pub(crate) type Holder = (u32, u32);
pub(crate) type Entries = [[Option<Entry>; 2]; 2];

#[derive(Default)]
struct MonthBase {
    opening_hour: Option<i32>,
    continuous_known: bool,
    opening: Kept<Holder, [Option<Entry>; 2]>,
}

fn put_i32(w: &mut Writer, value: &i32) {
    w.i64(i64::from(*value));
}

fn i32_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn put_entry(w: &mut Writer, entry: &Option<Entry>) {
    w.opt(entry, |w, entry| {
        w.opt(&entry.total, |w, total| w.i64(*total));
        w.opt(&entry.unknown, |w, unknown| w.i64(*unknown));
    });
}

fn entry_of(r: &mut Reader<'_>) -> Result<Option<Entry>, CodecError> {
    r.opt(|r| Ok(Entry { total: r.opt(|r| r.i64())?, unknown: r.opt(|r| r.i64())? }))
}

fn put_entries(entries: &Entries, w: &mut Writer) {
    for entry in entries.iter().flatten() {
        put_entry(w, entry);
    }
}

fn entries_of(r: &mut Reader<'_>) -> Result<Entries, CodecError> {
    Ok([[entry_of(r)?, entry_of(r)?], [entry_of(r)?, entry_of(r)?]])
}

fn put_pair(pair: &[Option<Entry>; 2], w: &mut Writer) {
    put_entry(w, &pair[0]);
    put_entry(w, &pair[1]);
}

fn pair_of(r: &mut Reader<'_>) -> Result<[Option<Entry>; 2], CodecError> {
    Ok([entry_of(r)?, entry_of(r)?])
}

impl MonthBase {
    fn clear(&mut self) {
        self.opening_hour = None;
        self.continuous_known = false;
        self.opening.clear();
    }

    fn snapshot(&mut self, hour: i32, kind: usize, entries: &Kept<Holder, Entries>) {
        self.opening_hour = Some(hour);
        self.continuous_known = true;
        let mut next: BTreeMap<Holder, [Option<Entry>; 2]> = BTreeMap::new();
        for (&holder, entry) in entries.iter() {
            let pair = [entry[usize::from(LOST)][kind], entry[usize::from(SUNK_BY)][kind]];
            if pair[0].is_some() || pair[1].is_some() {
                next.insert(holder, pair);
            }
        }
        self.opening.retain(|holder, _| next.contains_key(holder));
        for (holder, pair) in next {
            if self.opening.get(&holder) != Some(&pair) {
                self.opening.insert(holder, pair);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MonthRoll {
    pub(crate) rolled: bool,
    pub(crate) snapshotted_ships_from_prev: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MonthAfter {
    pub(crate) changed: bool,
    pub(crate) snapshotted_ships_now: bool,
}

pub(crate) struct LossTracker {
    period: Period,
    pub(crate) entries: Kept<Holder, Entries>,
    runs: [Option<Run>; 2],
    lost_from: [Option<i32>; 2],
    counting: [bool; 2],
    fields: [usize; 5],
    stale: bool,
    month: Option<i32>,
    month_bases: [MonthBase; 2],
    last_hour: Option<i32>,
    last_complete: bool,
    bank: Banked<(u32, u32, u8), 3>,
    pub(crate) uncounted: Uncounted,
    pending_join: bool,
    joined_at: Option<i32>,
}

fn with_note(note: Option<String>, more: Option<&str>) -> Option<String> {
    match (note, more) {
        (Some(note), Some(more)) => Some(format!("{note} {more}")),
        (note, more) => note.or_else(|| more.map(str::to_owned)),
    }
}

fn key_parts(key: u128) -> (u32, u32, u8, u8) {
    ((key >> 48) as u32, (key >> 16) as u32, (key >> 8) as u8, key as u8)
}

impl LossTracker {
    pub(crate) fn new(period: Period) -> Self {
        Self {
            period,
            entries: Kept::new(),
            runs: [None, None],
            lost_from: [None, None],
            counting: [false, false],
            fields: FIELDS.map(|f| fold::column(TableId::NavalLossTotals, f)),
            stale: true,
            month: None,
            month_bases: [MonthBase::default(), MonthBase::default()],
            last_hour: None,
            last_complete: false,
            bank: Banked::default(),
            uncounted: Uncounted::new(),
            pending_join: false,
            joined_at: None,
        }
    }

    pub(crate) fn period(&self) -> Period {
        self.period
    }

    pub(crate) fn settle(&mut self) {
        self.entries.settle();
        self.month_bases[0].opening.settle();
        self.month_bases[1].opening.settle();
        self.bank.settle();
        self.uncounted.settle();
    }

    pub(crate) fn parts(first: u8) -> [u8; 6] {
        [first, first + 1, first + 2, first + 3, first + 4, first + 5]
    }

    fn mirror(&mut self) {
        self.bank.fresh();
        self.bank.hold_all(self.entries.iter().flat_map(|(&(slot, country), entries)| {
            (0..2).flat_map(move |a| (0..2).filter_map(move |k| entries[a][k].map(|entry| ((slot, country, (a * 2 + k) as u8), [entry.total.unwrap_or(0), entry.unknown.unwrap_or(0), i64::from(entry.total.is_none())]))))
        }));
    }

    pub(crate) fn joined(&mut self, seam: dataset::fold::Seam) -> bool {
        let lost = self.uncounted.restarted(seam, self.bank.is_stale());
        self.bank.joined(lost);
        self.pending_join = true;
        lost
    }

    pub(crate) fn slots(&self) -> BTreeSet<u32> {
        self.entries.keys().map(|&(slot, _)| slot).chain(self.bank.banked_keys().map(|&(slot, _, _)| slot)).collect()
    }

    pub(crate) fn put_scalars(&self, w: &mut Writer) {
        for (run, lost_from) in self.runs.iter().zip(&self.lost_from) {
            w.opt(run, |w, run| {
                w.bool(run.known);
                w.opt(&run.counted_from, put_i32);
            });
            w.opt(lost_from, put_i32);
        }
        w.bool(self.counting[0]);
        w.bool(self.counting[1]);
        w.bool(self.stale);
        w.opt(&self.month, put_i32);
        for base in &self.month_bases {
            w.opt(&base.opening_hour, put_i32);
            w.bool(base.continuous_known);
        }
        w.opt(&self.last_hour, put_i32);
        w.bool(self.last_complete);
        w.bool(self.pending_join);
        w.opt(&self.joined_at, put_i32);
    }

    pub(crate) fn take_scalars(&mut self, r: &mut Reader<'_>) -> Result<(), CodecError> {
        for (run, lost_from) in self.runs.iter_mut().zip(&mut self.lost_from) {
            *run = r.opt(|r| Ok(Run { known: r.bool()?, counted_from: r.opt(i32_of)? }))?;
            *lost_from = r.opt(i32_of)?;
        }
        self.counting = [r.bool()?, r.bool()?];
        self.stale = r.bool()?;
        self.month = r.opt(i32_of)?;
        for base in &mut self.month_bases {
            base.opening_hour = r.opt(i32_of)?;
            base.continuous_known = r.bool()?;
        }
        self.last_hour = r.opt(i32_of)?;
        self.last_complete = r.bool()?;
        self.pending_join = r.bool()?;
        self.joined_at = r.opt(i32_of)?;
        Ok(())
    }

    pub(crate) fn export(&self, first: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let [entries, ships, convoys, bank, ..] = Self::parts(first);
        self.entries.export(entries, out, put_entries)
            && self.month_bases[0].opening.export(ships, out, put_pair)
            && self.month_bases[1].opening.export(convoys, out, put_pair)
            && self.bank.export(bank, out)
    }

    pub(crate) fn import(&mut self, first: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let [entries, ships, convoys, bank, ..] = Self::parts(first);
        self.entries.import(entries, records, entries_of)?;
        self.month_bases[0].opening.import(ships, records, pair_of)?;
        self.month_bases[1].opening.import(convoys, records, pair_of)?;
        self.bank.import(bank, records)
    }

    pub(crate) fn changed(&mut self, first: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let [entries, ships, convoys, bank, ..] = Self::parts(first);
        let held = self.entries.changed(entries, out, put_entries);
        let ships = self.month_bases[0].opening.changed(ships, out, put_pair);
        let convoys = self.month_bases[1].opening.changed(convoys, out, put_pair);
        let bank = self.bank.changed(bank, out);
        held && ships && convoys && bank
    }

    pub(crate) fn reset(&mut self) {
        self.entries.clear();
        self.runs = [None, None];
        self.counting = [false, false];
        self.stale = true;
        self.month = None;
        self.month_bases[0].clear();
        self.month_bases[1].clear();
        self.last_hour = None;
        self.last_complete = false;
    }

    pub(crate) fn advance_month_before(&mut self, hour: i32, fresh: bool) -> MonthRoll {
        if fresh {
            self.reset();
            if std::mem::take(&mut self.pending_join) {
                self.joined_at = Some(hour);
            }
        }
        if self.period != Period::Month {
            return MonthRoll::default();
        }
        let month = month_start(hour);
        if self.month == Some(month) {
            return MonthRoll::default();
        }
        let mut snapshotted_ships_from_prev = false;
        let can_snapshot = !fresh && self.last_hour == Some(month - 1) && self.last_complete;
        for kind in [SHIPS, CONVOYS] {
            let k = usize::from(kind);
            if can_snapshot {
                let prev_run = self.runs[k].unwrap_or_default();
                if counting_from(prev_run.known, prev_run.counted_from, month - 1).is_some() {
                    self.month_bases[k].snapshot(month - 1, k, &self.entries);
                    if kind == SHIPS {
                        snapshotted_ships_from_prev = true;
                    }
                    continue;
                }
            }
            self.month_bases[k].clear();
        }
        self.month = Some(month);
        MonthRoll { rolled: true, snapshotted_ships_from_prev }
    }

    fn put(&mut self, table: &In<'_>, row: Option<u32>, key: u128) {
        let (slot, country, attribution, kind) = key_parts(key);
        if attribution > SUNK_BY || kind > CONVOYS {
            return;
        }
        let (a, k) = (usize::from(attribution), usize::from(kind));
        if slot == NavalLossTotalRow::RUN && country == NavalLossTotalRow::RUN {
            self.runs[k] = row.map(|row| Run {
                known: table.number(self.fields[3], row) == Some(1),
                counted_from: table.number(self.fields[2], row).and_then(|from| i32::try_from(from).ok()),
            });
            let lost_from = row.and_then(|row| table.number(self.fields[4], row)).and_then(|from| i32::try_from(from).ok());
            self.lost_from[k] = match self.period {
                Period::Running => self.lost_from[k].or(lost_from),
                Period::Month => lost_from,
            };
            return;
        }
        match row {
            Some(row) => {
                let entry = Entry { total: table.number(self.fields[0], row), unknown: table.number(self.fields[1], row) };
                if self.entries.get(&(slot, country)).map(|entries| entries[a][k]) != Some(Some(entry)) {
                    self.entries.get_or_insert_with((slot, country), Default::default)[a][k] = Some(entry);
                }
            }
            None => {
                if self.entries.get(&(slot, country)).is_some_and(|entries| entries[a][k].is_some())
                    && let Some(entries) = self.entries.get_mut(&(slot, country))
                {
                    entries[a][k] = None;
                    if entries.iter().flatten().all(Option::is_none) {
                        self.entries.remove(&(slot, country));
                    }
                }
            }
        }
    }

    pub(crate) fn ingest(&mut self, table: &In<'_>) -> bool {
        if !table.complete() {
            self.entries.clear();
            self.runs = [None, None];
            self.stale = true;
            self.bank.stale();
            false
        } else if table.whole || self.stale {
            self.runs = [None, None];
            let mut next: BTreeMap<Holder, Entries> = BTreeMap::new();
            for (row, key) in table.rows() {
                let (slot, country, attribution, kind) = key_parts(key);
                if attribution > SUNK_BY || kind > CONVOYS {
                    continue;
                }
                if slot == NavalLossTotalRow::RUN && country == NavalLossTotalRow::RUN {
                    self.put(table, Some(row), key);
                    continue;
                }
                let entry = Entry { total: table.number(self.fields[0], row), unknown: table.number(self.fields[1], row) };
                next.entry((slot, country)).or_default()[usize::from(attribution)][usize::from(kind)] = Some(entry);
            }
            self.entries.retain(|holder, _| next.contains_key(holder));
            for (holder, entries) in next {
                if self.entries.get(&holder) != Some(&entries) {
                    self.entries.insert(holder, entries);
                }
            }
            self.stale = false;
            self.mirror();
            true
        } else if !table.quiet() {
            for &(_, key) in table.deleted() {
                self.put(table, None, key);
            }
            for (row, key) in table.touched() {
                self.put(table, Some(row), key);
            }
            self.mirror();
            true
        } else {
            false
        }
    }

    pub(crate) fn update_after(&mut self, hour: i32, complete: bool) -> MonthAfter {
        let mut changed = false;
        let mut snapshotted_ships_now = false;
        let contiguous = self.last_hour.is_none_or(|prev| prev + 1 == hour);
        let now = [SHIPS, CONVOYS].map(|kind| complete && self.counting(kind, hour).is_ok());
        if now != self.counting {
            self.counting = now;
            changed = true;
        }
        if self.period == Period::Month {
            for kind in [SHIPS, CONVOYS] {
                let k = usize::from(kind);
                let run = self.runs[k].unwrap_or_default();
                let baseline = complete.then(|| counting_from(run.known, run.counted_from, hour)).flatten();
                let prev_cont = self.month_bases[k].continuous_known;
                let prev_open = self.month_bases[k].opening_hour;
                match baseline {
                    Some(bl) => {
                        let base = month_opening(bl, hour);
                        if base == hour {
                            self.month_bases[k].snapshot(hour, k, &self.entries);
                            if kind == SHIPS {
                                snapshotted_ships_now = true;
                            }
                        } else if !contiguous {
                            self.month_bases[k].continuous_known = false;
                        }
                    }
                    None => {
                        self.month_bases[k].continuous_known = false;
                    }
                }
                if self.month_bases[k].continuous_known != prev_cont || self.month_bases[k].opening_hour != prev_open {
                    changed = true;
                }
            }
        }
        self.last_hour = Some(hour);
        self.last_complete = complete;
        MonthAfter { changed, snapshotted_ships_now }
    }

    pub(crate) fn run_counted_from(&self, kind: u8) -> Option<i32> {
        self.runs[usize::from(kind)].and_then(|run| run.counted_from)
    }

    pub(crate) fn counting(&self, kind: u8, hour: i32) -> Result<i32, &'static str> {
        let run = self.runs[usize::from(kind)].unwrap_or_default();
        match counting_from(run.known, run.counted_from, hour) {
            Some(from) => Ok(from),
            None if kind == SHIPS => Err(SHIPS_NOT_COUNTING),
            None => Err(CONVOYS_NOT_COUNTING),
        }
    }

    pub(crate) fn any_counting(&self) -> bool {
        self.counting.contains(&true)
    }

    pub(crate) fn month_base_for(&self, kind: u8, hour: i32) -> Option<i32> {
        if self.period != Period::Month {
            return None;
        }
        let baseline = self.counting(kind, hour).ok()?;
        Some(month_opening(baseline, hour))
    }

    pub(crate) fn count(&self, holder: Holder, entries: &Entries, attribution: u8, kind: u8, hour: i32) -> Count {
        if kind == BOTH {
            return self.count(holder, entries, attribution, SHIPS, hour).add(self.count(holder, entries, attribution, CONVOYS, hour));
        }
        let baseline = match self.counting(kind, hour) {
            Ok(from) => from,
            Err(why) => return Count::Missing(why.to_owned()),
        };
        let a = usize::from(attribution);
        let k = usize::from(kind);
        let entry = entries[a][k].unwrap_or(Entry { total: Some(0), unknown: Some(0) });
        let Some(total) = entry.total else {
            return Count::Missing(TOTAL_LOST.to_owned());
        };
        let lost_from = self.lost_from[k];
        let unknown_now = entry.unknown.unwrap_or(0);
        match self.period {
            Period::Running => {
                if total < 0 {
                    return Count::Missing(NEGATIVE_TOTAL.to_owned());
                }
                let [before, unknown_before, lost] = self.bank.banked(&(holder.0, holder.1, (a * 2 + k) as u8)).copied().unwrap_or([0; 3]);
                let Some(total) = total.checked_add(before).filter(|_| lost == 0) else {
                    return Count::Missing(TOTAL_LOST.to_owned());
                };
                let note = partial_note(kind, lost_from, unknown_now.saturating_add(unknown_before));
                let missed = self.bank.missed().then(|| self.uncounted.reason().unwrap_or_else(|| MISSED_AT_LOAD.to_owned()));
                Count::Known(total, with_note(note, missed.as_deref()))
            }
            Period::Month => {
                let base = month_opening(baseline, hour);
                let month_base = &self.month_bases[k];
                let (opening_total, opening_unknown) = if base >= hour {
                    (Some(0), 0)
                } else if month_base.opening_hour == Some(base) {
                    let prev = month_base.opening.get(&holder).and_then(|pair| pair[a]).unwrap_or(Entry { total: Some(0), unknown: Some(0) });
                    (prev.total, prev.unknown.unwrap_or(0))
                } else {
                    (None, 0)
                };
                let Some(value) = month_delta(total, opening_total, base, hour) else {
                    return Count::Missing(MONTH_OPENING_MISSING.to_owned());
                };
                if value < 0 {
                    return Count::Missing(NEGATIVE_TOTAL.to_owned());
                }
                let note = month_partial_note(kind, lost_from.map(i64::from), base, month_base.continuous_known, unknown_now, opening_unknown);
                let loaded = self.joined_at.is_some_and(|joined| month_start(hour) < joined);
                Count::Known(value, with_note(note, loaded.then_some(MONTH_BEFORE_LOAD)))
            }
        }
    }

    pub(crate) fn recorded(&self, holders: &Holders, slot: u32) -> Option<(u32, Entries)> {
        let ids: Vec<u32> = holders.holding().ids_of_slot(slot).collect();
        ids.iter()
            .find_map(|&id| self.entries.get(&(slot, id)).map(|entries| (id, *entries)))
            .or_else(|| ids.iter().copied().find(|&id| self.bank.banked_keys().any(|&(held, country, _)| held == slot && country == id)).map(|id| (id, Entries::default())))
    }

    pub(crate) fn held(&self, holders: &Holders, slot: u32) -> Option<(u32, Entries)> {
        self.recorded(holders, slot)
            .or_else(|| holders.holding().held(slot).then(|| (holders.holding().ids_of_slot(slot).next().unwrap_or(NavalLossTotalRow::NONE), Entries::default())))
    }

    pub(crate) fn unplaced(&self, holders: &Holders) -> Population {
        let holding = holders.holding();
        let count = self.entries.keys().filter(|&&(slot, id)| !(holding.held(slot) && holding.ids_of_slot(slot).any(|held| held == id))).count();
        let unplaced = u32::try_from(count).unwrap_or(u32::MAX);
        let refused = if unplaced > 0 { Some(reason(UNPLACED_WHY)) } else { holding.unresolved().map(|why| reason(&why)) };
        Population { refused, unplaced, breakdown: None }
    }
}

pub struct NavalLosses {
    shown: Shown<u32>,
    series: SeriesOut,
    tracker: LossTracker,
    seen_holders: u64,
    refused: bool,
    told: handover::Scalars,
}

const SCALARS: u8 = handover::OWN;
const TRACKER: u8 = handover::OWN + 1;
const UNCOUNTED: u8 = TRACKER + 6;

impl Default for NavalLosses {
    fn default() -> Self {
        Self::new()
    }
}

impl NavalLosses {
    pub fn new() -> Self {
        Self::with_period(Period::Running)
    }

    pub fn with_period(period: Period) -> Self {
        Self {
            shown: Shown::new(columns()),
            series: SeriesOut::new(ABSENT),
            tracker: LossTracker::new(period),
            seen_holders: u64::MAX,
            refused: false,
            told: handover::Scalars::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.bool(self.refused);
            self.tracker.put_scalars(w);
        })
    }

    fn emit(&mut self, holders: &Holders, hour: i32) {
        let slots: BTreeSet<u32> = self.tracker.slots().into_iter().chain(self.shown.ids()).chain(holders.slots()).collect();
        let mut live: BTreeSet<u64> = BTreeSet::new();
        for slot in slots {
            let row = self.tracker.held(holders, slot).zip(holders.country(slot).cloned());
            let Some(((id, entries), country)) = row else {
                self.shown.remove(slot);
                continue;
            };
            let counts: Vec<Count> = COLUMN_PARTS.iter().map(|&(a, k)| self.tracker.count((slot, id), &entries, a, k, hour)).collect();
            let mut cells: Vec<Cell> = country.cells.to_vec();
            cells.extend(counts.iter().map(|count| Cell::Value(count.value())));
            self.shown.set(slot, country.key, cells);
            for attribution in [LOST, SUNK_BY] {
                for kind in [SHIPS, CONVOYS, BOTH] {
                    let key = part_key(u64::from(slot), part(attribution, kind));
                    let reading = match COLUMN_PARTS.iter().position(|&p| p == (attribution, kind)) {
                        Some(at) => counts[at].reading(),
                        None => self.tracker.count((slot, id), &entries, attribution, kind, hour).reading(),
                    };
                    self.series.set(key, reading);
                    live.insert(key);
                }
            }
        }
        let gone: Vec<u64> = self.series.keys().filter(|key| !live.contains(key)).collect();
        for key in gone {
            self.series.gone(key);
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

impl Fold for NavalLosses {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let held = at.holders();
        let holding = held.holding();
        let holders_in = at.input(0);
        let table = at.input(2);
        let mut changed = held.renamed() || held.whole() || !held.changed().is_empty() || holding.version() != self.seen_holders;
        self.seen_holders = holding.version();
        let roll = self.tracker.advance_month_before(at.hour, at.fresh);
        if roll.rolled {
            changed = true;
        }
        if self.tracker.ingest(&table) {
            changed = true;
        }
        let after = self.tracker.update_after(at.hour, table.complete());
        if after.changed || after.snapshotted_ships_now {
            changed = true;
        }
        let counting = self.tracker.any_counting();
        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!table.complete()).then(|| table.refused("Naval losses are")))
            .or_else(|| ((!counting).then(|| NOT_COUNTING.to_owned())).map(widget_data::missing::Missing::from));
        if let Some(why) = why {
            let dark: Arc<str> = if table.complete() || holding.refused().is_some() { Arc::from(why.as_str()) } else { Arc::from(table.refusal()) };
            self.series.dark(Dark::Blind(dark));
            if !self.refused || table.moved || holders_in.moved || changed {
                self.refuse(&why);
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            changed = true;
        }
        if self.series.lit() {
            changed = true;
        }
        if changed {
            self.emit(held, at.hour);
            let population = self.tracker.unplaced(held);
            self.shown.populate(population);
        }
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        self.gap(why);
        self.series.begin(hour);
        self.series.dark(Dark::Gap(Arc::from(why)));
    }

    fn gap(&mut self, why: &str) {
        self.tracker.reset();
        self.seen_holders = u64::MAX;
        self.refuse(why);
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.tracker.joined(seam);
    }

    fn series(&mut self) -> Option<&mut SeriesOut> {
        Some(&mut self.series)
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.tracker.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.tracker.settle();
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.tracker.settle();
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
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.series.export(handover::SERIES, out) && self.tracker.export(TRACKER, out) && self.tracker.uncounted.export(UNCOUNTED, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let tracker = LossTracker::parts(TRACKER);
        handover::claimed(records, &[&[SCALARS, handover::SHOWN, handover::SERIES, UNCOUNTED, UNCOUNTED + 1][..], &tracker[..]].concat())?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the naval losses' loose fields are not one record".to_owned());
        };
        let tracker = &mut self.tracker;
        self.refused = handover::read("naval losses' fields", bytes, |r| {
            let refused = r.bool()?;
            tracker.take_scalars(r)?;
            Ok(refused)
        })?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.series.import(handover::SERIES, records)?;
        self.tracker.import(TRACKER, records)?;
        self.tracker.uncounted.import(UNCOUNTED, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let series = self.series.changed(handover::SERIES, out);
        let tracker = self.tracker.changed(TRACKER, out);
        let uncounted = self.tracker.uncounted.changed(UNCOUNTED, out);
        scalars && shown && series && tracker && uncounted
    }
}
