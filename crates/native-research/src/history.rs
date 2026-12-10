use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Facts, Fold, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::rows::reason;
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, Instance, NAME, Names, PAINT, Shape, Shown, State};
use replay_data::rows::{ResearchAssignmentRow, TableId};
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Text, TextValue};

use crate::slots::{COL_FOLDER_KEY, COL_FOLDER_NAME, PaintedTech, base_cost, folder_ordinals, progress_thousandths, resolve_technology};

pub const COL_TOKEN: &str = "token";

pub static HISTORY: Descriptor = Descriptor {
    name: "research.history",
    version: 2,
    title: "Research history",
    shape: Shape::History,
    key: "Active research assignment keyed by (holder_slot << 32 | slot_index) with identical lane and run id (first_observed_hour << 32 | tech_id); an ended assignment's row while ResearchAssignments holds it, keyed by (1 << 63 | holder_slot << 32 | row lane << 16 | slot_index) with the run's id and its outcome and start and end exactness packed in the lane; a ResearchCoverage row keyed by (1 << 62 | holder_slot << 32 | member) with the lane (holder_slot << 32 | member), run id since, and a known start when a slot opened while its holder was covered; a ResearchInputs slot read keyed by (3 << 62 | holder_slot << 32 | slot_index) with its reading packed in the lane (1 << 60 | progress in thousandths of a percent while researching, 2 << 60 | saved days in fixed5 while idle, 3 << 60 when the progress is not recorded), a new run where the reading changes, known to start when it changed while recorded",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers with ResearchAssignments or ResearchCoverage not complete, ends every run unseen and is a gap in the history; while CountryLinks, SliceReads or ResearchInputs is not complete no slot read is carried; across a load that missed no hour, an assignment the game kept in the same slot and a slot it kept open go on as the same run, though the recorder observes them afresh from the load",
};

pub static TECHNOLOGIES: Descriptor = Descriptor {
    name: "research.technologies",
    version: 1,
    title: "Research technologies",
    shape: Shape::Table,
    key: "#{tech_id} for every technology observed in ResearchAssignments from the stretch's first hour through the hour",
    columns: &[
        NAME,
        PAINT,
        ART,
        ColumnSpec::new(COL_TOKEN, CellKind::Text, "The raw recorded technology token").label("Token"),
        ColumnSpec::new(COL_FOLDER_KEY, CellKind::Text, "The authored research folder key from the recording's content definitions").label("Folder Key"),
        ColumnSpec::new(COL_FOLDER_NAME, CellKind::Text, "The localised research folder name from the recording's content definitions").label("Folder"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while ResearchAssignments is not complete; technologies whose localisation key is absent from the recording's names are marked partial with the key",
};

const HISTORY_ASSIGNMENT_FIELDS: [&str; 7] = [
    "technology_handle",
    "database_index",
    "first_observed_hour",
    "started_after_hour",
    "ended_by_hour",
    "outcome",
    "last_observed_hour",
];
const COVERAGE_FIELDS: [&str; 1] = ["since"];
const LINK_FIELDS: [&str; 1] = ["canonical_slot"];
const SLICE_FIELDS: [&str; 1] = ["sample_hour"];
const INPUT_FIELDS: [&str; 6] = ["technology_present", "progress_raw", "cost_raw", "cost_scale_raw", "cost_debug", "banked_days_raw"];
const INPUTS_TABLE: u32 = TableId::ResearchInputs.index() as u32;
const TECH_ASSIGNMENT_FIELDS: [&str; 3] = ["technology_handle", "database_index", "token"];

const HISTORY_INPUTS: [Input; 5] = [
    Input { table: TableId::ResearchAssignments, columns: &HISTORY_ASSIGNMENT_FIELDS, keyed: false },
    Input { table: TableId::ResearchCoverage, columns: &COVERAGE_FIELDS, keyed: false },
    Input { table: TableId::CountryLinks, columns: &LINK_FIELDS, keyed: false },
    Input { table: TableId::SliceReads, columns: &SLICE_FIELDS, keyed: true },
    Input { table: TableId::ResearchInputs, columns: &INPUT_FIELDS, keyed: false },
];

const TECH_INPUTS: [Input; 1] = [Input { table: TableId::ResearchAssignments, columns: &TECH_ASSIGNMENT_FIELDS, keyed: false }];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &HISTORY,
    inputs: &HISTORY_INPUTS,
    kind: Kind::History,
    seed: Seed::HourBefore,
    open: open_history,
};

pub static TECHNOLOGIES_DATASET: Dataset = Dataset {
    descriptor: &TECHNOLOGIES,
    inputs: &TECH_INPUTS,
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: |_, facts| Box::new(Technologies::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

fn open_history(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(ResearchHistory::default())
}

pub const fn research_lane(holder_slot: u32, slot_index: u32) -> u64 {
    ((holder_slot as u64) << 32) | (slot_index as u64)
}

pub const fn lane_holder_slot(lane: u64) -> u32 {
    (lane >> 32) as u32
}

pub const fn lane_slot_index(lane: u64) -> u32 {
    lane as u32
}

pub const fn tech_id(database_index: i32, technology_handle: u32) -> u32 {
    if database_index > 0 { database_index as u32 } else { technology_handle }
}

pub const fn pack_run_id(first_observed_hour: i32, tech: u32) -> i64 {
    ((first_observed_hour as i64) << 32) | (tech as i64)
}

pub const fn run_tech_id(id: i64) -> u64 {
    (id as u32) as u64
}

pub fn technologies_columns() -> Vec<Column> {
    TECHNOLOGIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect()
}

const ENDED: u64 = 1 << 63;
const COVERED: u64 = 1 << 62;
const READ: u64 = ENDED | COVERED;
const SLOT_ROOM: u32 = 1 << 30;
pub const HOLDER_MEMBER: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Run { lane: u64 },
    Ended { lane: u64 },
    Covered { holder_slot: u32, member: u32 },
    Read { lane: u64 },
}

pub const fn spot(key: u64) -> Spot {
    if key & READ == READ {
        Spot::Read { lane: key & !READ }
    } else if key & ENDED != 0 {
        let low = key & !ENDED;
        Spot::Ended { lane: research_lane((low >> 32) as u32, (low as u16) as u32) }
    } else if key & COVERED != 0 {
        let low = key & !COVERED;
        Spot::Covered { holder_slot: (low >> 32) as u32, member: low as u32 }
    } else {
        Spot::Run { lane: key }
    }
}

pub const fn spot_holder_slot(key: u64) -> u32 {
    match spot(key) {
        Spot::Run { lane } | Spot::Ended { lane } | Spot::Read { lane } => lane_holder_slot(lane),
        Spot::Covered { holder_slot, .. } => holder_slot,
    }
}

pub fn ended_key(holder_slot: u32, row_lane: u16, slot_index: u32) -> Option<u64> {
    let index = u16::try_from(slot_index).ok()?;
    (holder_slot < SLOT_ROOM).then(|| ENDED | (u64::from(holder_slot) << 32) | (u64::from(row_lane) << 16) | u64::from(index))
}

pub fn covered_key(holder_slot: u32, member: u32) -> Option<u64> {
    (holder_slot < SLOT_ROOM).then(|| COVERED | research_lane(holder_slot, member))
}

pub fn read_key(holder_slot: u32, slot_index: u32) -> Option<u64> {
    (holder_slot < SLOT_ROOM).then(|| READ | research_lane(holder_slot, slot_index))
}

const VALUE_ROOM: u64 = (1 << 60) - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotReading {
    Progress(i64),
    Saved(i64),
    ProgressNotRecorded,
}

impl SlotReading {
    pub fn pack(self) -> u64 {
        let (kind, raw) = match self {
            SlotReading::Progress(thousandths) => (1, thousandths),
            SlotReading::Saved(raw) => (2, raw),
            SlotReading::ProgressNotRecorded => (3, 0),
        };
        match u64::try_from(raw).ok().filter(|&raw| raw <= VALUE_ROOM) {
            Some(raw) => (kind << 60) | raw,
            None => 3 << 60,
        }
    }

    pub fn unpack(lane: u64) -> Option<Self> {
        let raw = i64::try_from(lane & VALUE_ROOM).ok()?;
        match lane >> 60 {
            1 => Some(SlotReading::Progress(raw)),
            2 => Some(SlotReading::Saved(raw)),
            3 => Some(SlotReading::ProgressNotRecorded),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SlotInput {
    present: bool,
    progress_raw: i64,
    cost_raw: i64,
    cost_scale_raw: i64,
    cost_debug: u8,
    banked_days_raw: i64,
}

impl SlotInput {
    fn reading(&self) -> SlotReading {
        if self.present {
            return base_cost(self.cost_debug, self.cost_raw, self.cost_scale_raw)
                .and_then(|cost| progress_thousandths(self.progress_raw, cost))
                .map_or(SlotReading::ProgressNotRecorded, SlotReading::Progress);
        }
        SlotReading::Saved(self.banked_days_raw)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    Switched,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ending {
    pub outcome: Outcome,
    pub start_exact: bool,
    pub end_exact: bool,
}

impl Ending {
    pub const fn pack(self) -> u64 {
        let outcome = match self.outcome {
            Outcome::Completed => ResearchAssignmentRow::COMPLETED,
            Outcome::Switched => ResearchAssignmentRow::SWITCHED,
            Outcome::Unknown => ResearchAssignmentRow::UNKNOWN,
        };
        (outcome as u64) | ((self.start_exact as u64) << 2) | ((self.end_exact as u64) << 3)
    }

    pub const fn unpack(lane: u64) -> Option<Self> {
        let outcome = match (lane & 3) as u8 {
            ResearchAssignmentRow::COMPLETED => Outcome::Completed,
            ResearchAssignmentRow::SWITCHED => Outcome::Switched,
            ResearchAssignmentRow::UNKNOWN => Outcome::Unknown,
            _ => return None,
        };
        Some(Self { outcome, start_exact: lane & 4 != 0, end_exact: lane & 8 != 0 })
    }
}

const fn day(hour: i32) -> i32 {
    hour.div_euclid(24)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveEntry {
    lane: u64,
    tech: u32,
    first_observed: i32,
    started_after: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EndedEntry {
    key: u64,
    id: i64,
    ending: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Active(ActiveEntry),
    Ended(EndedEntry),
}

pub struct ResearchHistory {
    out: HistoryOut,
    cols: [usize; 7],
    since_col: usize,
    link_col: usize,
    slice_col: usize,
    input_cols: [usize; 6],
    entries: BTreeMap<u128, Entry>,
    coverage: BTreeMap<u128, i32>,
    links: BTreeMap<u32, u32>,
    inputs: BTreeMap<u128, SlotInput>,
    readable: bool,
    next_due: Option<i32>,
    placed_entries: BTreeSet<u64>,
    placed_covered: BTreeSet<u64>,
    placed_read: BTreeMap<u64, u64>,
    sync_all: bool,
    handed: BTreeMap<u64, i64>,
    handing: BTreeMap<u64, i64>,
    kept: BTreeMap<u64, (i64, i64)>,
}

impl Default for ResearchHistory {
    fn default() -> Self {
        Self {
            out: HistoryOut::new(),
            cols: HISTORY_ASSIGNMENT_FIELDS.map(|f| fold::column(TableId::ResearchAssignments, f)),
            since_col: fold::column(TableId::ResearchCoverage, COVERAGE_FIELDS[0]),
            link_col: fold::column(TableId::CountryLinks, LINK_FIELDS[0]),
            slice_col: fold::column(TableId::SliceReads, SLICE_FIELDS[0]),
            input_cols: INPUT_FIELDS.map(|f| fold::column(TableId::ResearchInputs, f)),
            entries: BTreeMap::new(),
            coverage: BTreeMap::new(),
            links: BTreeMap::new(),
            inputs: BTreeMap::new(),
            readable: false,
            next_due: None,
            placed_entries: BTreeSet::new(),
            placed_covered: BTreeSet::new(),
            placed_read: BTreeMap::new(),
            sync_all: true,
            handed: BTreeMap::new(),
            handing: BTreeMap::new(),
            kept: BTreeMap::new(),
        }
    }
}

const fn coverage_row(holder_slot: u32, holder_id: u32, member: u32) -> u128 {
    ((holder_slot as u128) << 64) | ((holder_id as u128) << 32) | (member as u128)
}

impl ResearchHistory {
    fn read_row(&self, table: &In<'_>, slot: u32, key: u128) -> Option<Entry> {
        let row_lane = key as u16;
        let outcome = table.number(self.cols[5], slot)? as u8;
        let ended = table.number(self.cols[4], slot).and_then(|v| i32::try_from(v).ok());
        let handle = table.number(self.cols[0], slot).and_then(|v| u32::try_from(v).ok())?;
        let db_idx = table.number(self.cols[1], slot).and_then(|v| i32::try_from(v).ok())?;
        let first_observed = table.number(self.cols[2], slot).and_then(|v| i32::try_from(v).ok())?;
        let started_after = table.number(self.cols[3], slot).and_then(|v| i32::try_from(v).ok());
        let holder_slot = (key >> 80) as u32;
        let slot_index = (key >> 16) as u32;
        let tech = tech_id(db_idx, handle);
        if outcome == ResearchAssignmentRow::ACTIVE && ended.is_none() {
            return (row_lane == 0 && holder_slot < SLOT_ROOM).then_some(Entry::Active(ActiveEntry { lane: research_lane(holder_slot, slot_index), tech, first_observed, started_after }));
        }
        let outcome = match outcome {
            ResearchAssignmentRow::COMPLETED => Outcome::Completed,
            ResearchAssignmentRow::SWITCHED => Outcome::Switched,
            _ => Outcome::Unknown,
        };
        let last_observed = table.number(self.cols[6], slot).and_then(|v| i32::try_from(v).ok());
        let start_exact = started_after.is_some_and(|after| day(after.saturating_add(1)) == day(first_observed));
        let end_exact = outcome != Outcome::Unknown && matches!((ended, last_observed), (Some(end), Some(last)) if day(last.saturating_add(1)) == day(end));
        let ending = Ending { outcome, start_exact, end_exact }.pack();
        let key = ended_key(holder_slot, row_lane, slot_index)?;
        Some(Entry::Ended(EndedEntry { key, id: pack_run_id(first_observed, tech), ending }))
    }

    fn hand_over(&mut self) {
        self.handed = self.out.open().filter(|(key, _)| matches!(spot(*key), Spot::Run { .. } | Spot::Covered { .. })).map(|(key, presence)| (key, presence.id)).collect();
        self.kept.clear();
    }

    fn carried(&mut self, key: u64, fresh: i64, same: impl Fn(i64) -> bool) -> i64 {
        if let Some(&(new, old)) = self.kept.get(&key) {
            if new == fresh {
                return old;
            }
            self.kept.remove(&key);
        }
        match self.handing.get(&key) {
            Some(&old) if old != fresh && same(old) => {
                self.kept.insert(key, (fresh, old));
                old
            }
            _ => fresh,
        }
    }

    fn dark(&mut self, dark: Dark) {
        self.handing.clear();
        self.kept.clear();
        self.entries.clear();
        self.coverage.clear();
        self.links.clear();
        self.inputs.clear();
        self.readable = false;
        self.next_due = None;
        self.placed_entries.clear();
        self.placed_covered.clear();
        self.placed_read.clear();
        self.sync_all = true;
        self.out.dark(dark);
    }

    fn read_input(&self, table: &In<'_>, slot: u32) -> SlotInput {
        let num = |i: usize| table.number(self.input_cols[i], slot).unwrap_or(0);
        SlotInput { present: num(0) != 0, progress_raw: num(1), cost_raw: num(2), cost_scale_raw: num(3), cost_debug: u8::try_from(num(4)).unwrap_or(1), banked_days_raw: num(5) }
    }

    fn readings(&mut self, slices: &In<'_>, hour: i32) -> BTreeMap<u64, u64> {
        self.next_due = None;
        let mut next: BTreeMap<u64, (u64, i32)> = BTreeMap::new();
        if !self.readable {
            return BTreeMap::new();
        }
        for (&key, input) in &self.inputs {
            let (country, index) = ((key >> 32) as u32, key as u32);
            let Some(&holder_slot) = self.links.get(&country) else { continue };
            let Some(key) = read_key(holder_slot, index) else { continue };
            let read = slices.find((u128::from(INPUTS_TABLE) << 32) | u128::from(country)).and_then(|at| slices.number(self.slice_col, at)).and_then(|v| i32::try_from(v).ok());
            let Some(read) = read else { continue };
            if read > hour {
                self.next_due = Some(self.next_due.map_or(read, |prev| prev.min(read)));
                continue;
            }
            let lane = input.reading().pack();
            if next.get(&key).is_some_and(|held| held.1 >= read) {
                continue;
            }
            next.insert(key, (lane, read));
        }
        next.into_iter().map(|(key, (lane, _))| (key, lane)).collect()
    }

    fn place_entries(&mut self, hour: i32) {
        let mut runs: BTreeMap<u64, ActiveEntry> = BTreeMap::new();
        let mut ended: BTreeMap<u64, (u64, i64)> = BTreeMap::new();
        for entry in self.entries.values() {
            match *entry {
                Entry::Active(entry) => {
                    runs.entry(entry.lane)
                        .and_modify(|held| {
                            if entry.first_observed > held.first_observed {
                                *held = entry;
                            }
                        })
                        .or_insert(entry);
                }
                Entry::Ended(entry) => {
                    ended.entry(entry.key)
                        .and_modify(|held| {
                            if entry.id > held.1 {
                                *held = (entry.ending, entry.id);
                            }
                        })
                        .or_insert((entry.ending, entry.id));
                }
            }
        }
        let next: BTreeSet<u64> = runs.keys().chain(ended.keys()).copied().collect();
        for &gone in self.placed_entries.difference(&next) {
            self.out.absent(gone);
        }
        for (&lane, entry) in &runs {
            let fresh = pack_run_id(entry.first_observed, entry.tech);
            let id = self.carried(lane, fresh, |old| run_tech_id(old) == u64::from(entry.tech));
            let began = id == fresh && entry.started_after.is_some() && entry.first_observed == hour;
            self.out.present(lane, lane, id, began);
        }
        for (&key, &(ending, id)) in &ended {
            self.out.present(key, ending, id, false);
        }
        self.placed_entries = next;
    }

    fn place_covered(&mut self, hour: i32) {
        let mut covered: BTreeMap<u64, (u64, i32, bool)> = BTreeMap::new();
        for (&row, &since) in &self.coverage {
            let (holder_slot, holder_id, member) = ((row >> 64) as u32, (row >> 32) as u32, row as u32);
            let Some(key) = covered_key(holder_slot, member) else { continue };
            let held_since = self.coverage.get(&coverage_row(holder_slot, holder_id, HOLDER_MEMBER)).copied();
            let began = member != HOLDER_MEMBER && since == hour && held_since.is_some_and(|held| held < since);
            covered
                .entry(key)
                .and_modify(|held| {
                    if since > held.1 {
                        *held = (research_lane(holder_slot, member), since, began);
                    }
                })
                .or_insert((research_lane(holder_slot, member), since, began));
        }
        let next: BTreeSet<u64> = covered.keys().copied().collect();
        for &gone in self.placed_covered.difference(&next) {
            self.out.absent(gone);
        }
        for (&key, &(lane, since, began)) in &covered {
            let fresh = i64::from(since);
            let id = self.carried(key, fresh, |old| old <= fresh);
            self.out.present(key, lane, id, began && id == fresh);
        }
        self.placed_covered = next;
    }

    fn place_readings(&mut self, slices: &In<'_>, hour: i32, was_dark: bool, dirty_slots: Option<&BTreeSet<u32>>) {
        if let Some(dirty_slots) = dirty_slots
            && self.readable
        {
            if dirty_slots.is_empty() {
                return;
            }
            let mut next: BTreeMap<u64, (u64, i32)> = BTreeMap::new();
            for (&country, &holder_slot) in &self.links {
                if !dirty_slots.contains(&holder_slot) {
                    continue;
                }
                let start = u128::from(country) << 32;
                let end = u128::from(country + 1) << 32;
                let mut slice_read: Option<Option<i32>> = None;
                for (&key, input) in self.inputs.range(start..end) {
                    let index = key as u32;
                    let Some(rkey) = read_key(holder_slot, index) else { continue };
                    let read = *slice_read.get_or_insert_with(|| {
                        slices
                            .find((u128::from(INPUTS_TABLE) << 32) | u128::from(country))
                            .and_then(|at| slices.number(self.slice_col, at))
                            .and_then(|v| i32::try_from(v).ok())
                    });
                    let Some(read) = read else { continue };
                    if read > hour {
                        self.next_due = Some(self.next_due.map_or(read, |prev| prev.min(read)));
                        continue;
                    }
                    let lane = input.reading().pack();
                    if next.get(&rkey).is_some_and(|held| held.1 >= read) {
                        continue;
                    }
                    next.insert(rkey, (lane, read));
                }
            }
            for &holder_slot in dirty_slots {
                let lo = READ | research_lane(holder_slot, 0);
                let hi = READ | research_lane(holder_slot, u32::MAX);
                let gone: Vec<u64> = self
                    .placed_read
                    .range(lo..=hi)
                    .map(|(&k, _)| k)
                    .filter(|k| !next.contains_key(k))
                    .collect();
                for k in gone {
                    self.placed_read.remove(&k);
                    self.out.absent(k);
                }
            }
            for (key, (lane, _)) in next {
                let began = !was_dark && self.placed_read.get(&key) != Some(&lane);
                self.out.present(key, lane, 0, began);
                self.placed_read.insert(key, lane);
            }
            return;
        }
        let read = self.readings(slices, hour);
        for &gone in self.placed_read.keys().filter(|k| !read.contains_key(k)) {
            self.out.absent(gone);
        }
        for (&key, &lane) in &read {
            let began = !was_dark && self.placed_read.get(&key) != Some(&lane);
            self.out.present(key, lane, 0, began);
        }
        self.placed_read = read;
    }
}

impl Stream for ResearchHistory {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.handing = std::mem::take(&mut self.handed);
        let assignments = at.input(0);
        let coverage = at.input(1);
        if !assignments.complete() {
            self.dark(Dark::Blind(Arc::from(assignments.refusal(TableId::ResearchAssignments))));
            return;
        }
        if !coverage.complete() {
            self.dark(Dark::Blind(Arc::from(coverage.refusal(TableId::ResearchCoverage))));
            return;
        }
        let links = at.input(2);
        let slices = at.input(3);
        let inputs = at.input(4);
        let was_dark = self.out.lit();
        let sync_all = std::mem::take(&mut self.sync_all);
        let listing = was_dark || assignments.whole;
        let covering = was_dark || coverage.whole;
        let readable = links.complete() && slices.complete() && inputs.complete();
        let reading = readable && (was_dark || !self.readable || links.whole || inputs.whole);
        let due = self.next_due.is_some_and(|h| h <= at.hour);
        let slices_hit = slices.whole
            || (!slices.quiet()
                && slices
                    .deleted()
                    .iter()
                    .copied()
                    .chain(slices.touched())
                    .any(|(_, key)| (key >> 32) as u32 == INPUTS_TABLE));
        if !sync_all && !listing && !covering && !reading && readable == self.readable && !due && assignments.quiet() && coverage.quiet() && links.quiet() && !slices_hit && inputs.quiet() {
            return;
        }
        let mut readings_changed = readable != self.readable || due;
        let mut readings_full = was_dark || sync_all || readable != self.readable || due || reading || slices.whole;
        let mut dirty_slots: BTreeSet<u32> = BTreeSet::new();
        if !readable {
            self.links.clear();
            self.inputs.clear();
            self.next_due = None;
            readings_full = true;
        } else if reading {
            self.links = links.rows().into_iter().filter_map(|(slot, key)| Some((key as u32, u32::try_from(links.number(self.link_col, slot)?).ok()?))).collect();
            self.inputs = inputs.rows().into_iter().map(|(slot, key)| (key, self.read_input(&inputs, slot))).collect();
            readings_changed = true;
            readings_full = true;
        } else {
            for &(_, key) in links.deleted() {
                if let Some(old_slot) = self.links.remove(&(key as u32)) {
                    readings_changed = true;
                    dirty_slots.insert(old_slot);
                }
            }
            for (slot, key) in links.touched() {
                let country = key as u32;
                match links.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                    Some(canon) => {
                        let prev = self.links.insert(country, canon);
                        if prev != Some(canon) {
                            readings_changed = true;
                            dirty_slots.insert(canon);
                            if let Some(old_slot) = prev {
                                dirty_slots.insert(old_slot);
                            }
                        }
                    }
                    None => {
                        if let Some(old_slot) = self.links.remove(&country) {
                            readings_changed = true;
                            dirty_slots.insert(old_slot);
                        }
                    }
                }
            }
            for &(_, key) in inputs.deleted() {
                if self.inputs.remove(&key).is_some() {
                    readings_changed = true;
                    if let Some(&slot) = self.links.get(&((key >> 32) as u32)) {
                        dirty_slots.insert(slot);
                    }
                }
            }
            for (slot, key) in inputs.touched() {
                let input = self.read_input(&inputs, slot);
                if self.inputs.insert(key, input) != Some(input) {
                    readings_changed = true;
                    if let Some(&holder_slot) = self.links.get(&((key >> 32) as u32)) {
                        dirty_slots.insert(holder_slot);
                    }
                }
            }
            if slices_hit && !slices.whole {
                readings_changed = true;
                for (_, key) in slices.deleted().iter().copied().chain(slices.touched()) {
                    if (key >> 32) as u32 == INPUTS_TABLE
                        && let Some(&holder_slot) = self.links.get(&(key as u32))
                    {
                        dirty_slots.insert(holder_slot);
                    }
                }
            }
        }
        self.readable = readable;
        let mut entries_changed = false;
        if listing {
            let mut next = BTreeMap::new();
            for (slot, key) in assignments.rows() {
                if let Some(entry) = self.read_row(&assignments, slot, key) {
                    next.insert(key, entry);
                }
            }
            if next != self.entries {
                self.entries = next;
                entries_changed = true;
            }
        } else {
            for &(_, key) in assignments.deleted() {
                entries_changed |= self.entries.remove(&key).is_some();
            }
            for (slot, key) in assignments.touched() {
                match self.read_row(&assignments, slot, key) {
                    Some(entry) => entries_changed |= self.entries.insert(key, entry) != Some(entry),
                    None => entries_changed |= self.entries.remove(&key).is_some(),
                }
            }
        }
        let mut coverage_changed = false;
        let since = |slot: u32| coverage.number(self.since_col, slot).and_then(|v| i32::try_from(v).ok());
        if covering {
            let next: BTreeMap<u128, i32> = coverage.rows().into_iter().filter_map(|(slot, key)| Some((key, since(slot)?))).collect();
            if next != self.coverage {
                self.coverage = next;
                coverage_changed = true;
            }
        } else {
            for &(_, key) in coverage.deleted() {
                coverage_changed |= self.coverage.remove(&key).is_some();
            }
            for (slot, key) in coverage.touched() {
                match since(slot) {
                    Some(at) => coverage_changed |= self.coverage.insert(key, at) != Some(at),
                    None => coverage_changed |= self.coverage.remove(&key).is_some(),
                }
            }
        }
        if was_dark || sync_all || entries_changed {
            self.place_entries(at.hour);
        }
        if was_dark || sync_all || coverage_changed {
            self.place_covered(at.hour);
        }
        if was_dark || sync_all || readings_changed {
            self.place_readings(&slices, at.hour, was_dark, (!readings_full).then_some(&dirty_slots));
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.handed.clear();
        self.out.begin(hour);
        self.dark(Dark::Gap(Arc::from(reason)));
    }

    fn joined(&mut self, missed: bool) {
        if missed {
            self.handed.clear();
        } else {
            self.hand_over();
        }
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::HISTORY, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::HISTORY])?;
        self.out.import(handover::HISTORY, records)?;
        self.placed_entries.clear();
        self.placed_covered.clear();
        self.placed_read.clear();
        for (key, presence) in self.out.open() {
            match spot(key) {
                Spot::Run { .. } | Spot::Ended { .. } => {
                    self.placed_entries.insert(key);
                }
                Spot::Covered { .. } => {
                    self.placed_covered.insert(key);
                }
                Spot::Read { .. } => {
                    self.placed_read.insert(key, presence.lane);
                }
            }
        }
        self.sync_all = true;
        self.hand_over();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::HISTORY, out)
    }
}

fn known_text(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason("Text could not be formatted")), TextValue::Known)
}

pub struct Technologies {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    folder_order: HashMap<String, usize>,
    shown: Shown<u32>,
    cols: [usize; 3],
    seen: Kept<u32, (Option<u32>, String)>,
    refused: bool,
    told: Scalars,
    keyed: Keyed,
}

const SCALARS: u8 = handover::OWN;
const SEEN: u8 = handover::OWN + 1;
const NO_INDEX: u8 = 0;

fn technology_cells(names: &Names, definitions: &Definitions, folder_order: &HashMap<String, usize>, id: u32, token: &str, db_idx: Option<u32>) -> PaintedTech {
    resolve_technology(names, definitions, folder_order, token, db_idx).painted(id)
}

pub fn technologies_named(facts: &Facts, row: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let id: u32 = row.strip_prefix('#')?.parse().ok()?;
    let [NameKey::Spelling(token), index] = key?.list() else { return None };
    let db_idx = match index {
        NameKey::Id(index) => Some(u32::try_from(*index).ok()?),
        NameKey::Code(NO_INDEX) => None,
        _ => return None,
    };
    let folder_order = folder_ordinals(&facts.definitions);
    let tech = technology_cells(&facts.names, &facts.definitions, &folder_order, id, token, db_idx);
    Some(Named::Cells(vec![Cell::Text(tech.name), tech.paint, tech.art, tech.folder_name]))
}

fn put_seen((db_idx, token): &(Option<u32>, String), w: &mut Writer) {
    w.opt(db_idx, |w, db_idx| w.u64(u64::from(*db_idx)));
    w.str(token);
}

fn seen_of(r: &mut Reader<'_>) -> Result<(Option<u32>, String), CodecError> {
    let db_idx = r.opt(|r| u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber))?;
    Ok((db_idx, r.str()?.to_string()))
}

impl Technologies {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let folder_order = folder_ordinals(&definitions);
        Self {
            names,
            definitions,
            folder_order,
            shown: Shown::new(technologies_columns()),
            cols: TECH_ASSIGNMENT_FIELDS.map(|f| fold::column(TableId::ResearchAssignments, f)),
            seen: Kept::new(),
            refused: false,
            told: Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.refused))
    }

    fn record(&mut self, id: u32, db_idx: Option<u32>, token: &str) {
        if self.seen.get(&id).is_some_and(|(held_db, held_tok)| *held_db == db_idx && held_tok == token) {
            return;
        }
        self.seen.insert(id, (db_idx, token.to_owned()));
        let tech = technology_cells(&self.names, &self.definitions, &self.folder_order, id, token, db_idx);
        let token_cell = if token.is_empty() { Cell::Empty } else { Cell::Text(known_text(token)) };
        let row = RowKey::new(format!("#{id}"));
        let index = db_idx.map_or(NameKey::Code(NO_INDEX), |index| NameKey::Id(u64::from(index)));
        self.keyed.set(&row, NameKey::List(vec![NameKey::Spelling(Arc::from(token)), index]));
        self.shown.set(id, row, vec![Cell::Text(tech.name), tech.paint, tech.art, token_cell, tech.folder_key, tech.folder_name]);
    }
}

impl Fold for Technologies {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.seen.clear();
            self.keyed.retain(|_| false);
            self.shown.clear();
            self.shown.refuse(None);
            self.refused = false;
        }
        let assignments = at.input(0);
        if !assignments.complete() {
            let why = format!("Research assignments are not known at this hour: {}", assignments.refusal(TableId::ResearchAssignments));
            self.shown.refuse(Some(Arc::from(why)));
            self.refused = true;
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let source = if at.fresh || (assignments.whole && !assignments.resumed) { assignments.rows() } else { assignments.touched() };
        for (slot, _) in source {
            let Some(handle) = assignments.number(self.cols[0], slot).and_then(|v| u32::try_from(v).ok()) else { continue };
            let Some(db_idx) = assignments.number(self.cols[1], slot).and_then(|v| i32::try_from(v).ok()) else { continue };
            let token = assignments.text(self.cols[2], slot).and_then(|b| std::str::from_utf8(b).ok()).unwrap_or("");
            let id = tech_id(db_idx, handle);
            self.record(id, (db_idx > 0).then_some(db_idx as u32), token);
        }
    }

    fn gap(&mut self, reason: &str) {
        self.seen.clear();
        self.keyed.retain(|_| false);
        self.shown.clear();
        self.shown.refuse(Some(Arc::from(reason)));
        self.refused = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.seen.settle();
        self.keyed.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.seen.settle();
        self.keyed.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.seen.settle();
        self.keyed.settle();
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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.seen.export(SEEN, out, put_seen) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, SEEN, handover::KEYS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the research technologies' loose fields are not one record".to_owned());
        };
        self.refused = handover::read("research technologies' fields", bytes, |r| r.bool())?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.seen.import(SEEN, records, seen_of)?;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let seen = self.seen.changed(SEEN, out, put_seen);
        let keyed = self.keyed.changed(out);
        scalars && shown && seen && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::source::{Listings, StoreInputs};
    use dataset::testing::{Campaign, Covering, HourPlan, Plan, RunPlan, holder, recording, snapshot};
    use dataset::{Facts, Names};
    use replay_data::rows::{CountryLinkRow, ResearchAssignmentRow, ResearchCoverageRow, ResearchInputRow, SliceReadRow, TableId, TagNameRow};
    use timeline::Span;

    use super::*;

    fn open_slots(h: u32) -> Vec<ResearchCoverageRow> {
        let mut rows = vec![ResearchCoverageRow { holder_slot: 7, holder_id: 100, member: 0, since: 0 }];
        if h >= 6 {
            rows.push(ResearchCoverageRow { holder_slot: 7, holder_id: 100, member: 1, since: 6 });
        }
        if h >= 15 {
            rows.push(ResearchCoverageRow { holder_slot: 3, holder_id: 100, member: 1, since: 15 });
        }
        rows
    }

    pub(crate) fn history_campaign() -> Campaign {
        let mut names = Names::default();
        names.insert("zz_optic_relay", "Optic Relay");
        names.insert("zz_coil_lattice", "Coil Lattice");
        let rec = recording(30, |s, h| {
            let hour = h as i32;
            snapshot(
                s,
                TableId::TagNames,
                &[TagNameRow { number: 1, tag: b"KQA".to_vec() }, TagNameRow { number: 2, tag: b"KQB".to_vec() }],
            );
            if h < 15 {
                snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 7, 100), holder("KQB", 2, 3, 200)]);
            } else {
                snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 3, 100)]);
            }
            if h == 28 {
                return;
            }
            let sample = hour - hour % 4;
            snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 7 }]);
            snapshot(s, TableId::SliceReads, &[SliceReadRow { table: INPUTS_TABLE, owner: 100, sample_hour: sample }]);
            let researching = (2..=12).contains(&h);
            snapshot(
                s,
                TableId::ResearchInputs,
                &[
                    ResearchInputRow {
                        country: 100,
                        index: 0,
                        technology_present: u8::from(researching),
                        progress_raw: if researching { i64::from(sample) * 1_000 } else { 0 },
                        cost_raw: 100_000,
                        cost_scale_raw: 100_000,
                        banked_days_raw: if h >= 13 { 250_000 } else { 0 },
                        ..Default::default()
                    },
                    ResearchInputRow { country: 100, index: 1, ..Default::default() },
                ],
            );
            snapshot(
                s,
                TableId::ResearchCoverage,
                &[
                    ResearchCoverageRow { holder_slot: 7, holder_id: 100, member: ResearchCoverageRow::HOLDER, since: 0 },
                    ResearchCoverageRow { holder_slot: 3, holder_id: 200, member: ResearchCoverageRow::HOLDER, since: 0 },
                    ResearchCoverageRow { holder_slot: 3, holder_id: 100, member: ResearchCoverageRow::HOLDER, since: 15 },
                ]
                .into_iter()
                .chain(open_slots(h))
                .collect::<Vec<_>>(),
            );
            let mut rows = Vec::new();
            if (2..=12).contains(&h) {
                rows.push(ResearchAssignmentRow {
                    holder_slot: 7,
                    holder_id: 100,
                    index: 0,
                    lane: 0,
                    technology_handle: 22,
                    database_index: 22,
                    token: b"zz_optic_relay".to_vec(),
                    first_observed_hour: 2,
                    started_after_hour: Some(1),
                    outcome: ResearchAssignmentRow::ACTIVE,
                    ..Default::default()
                });
            }
            if (13..=20).contains(&h) {
                rows.push(ResearchAssignmentRow {
                    holder_slot: 7,
                    holder_id: 100,
                    index: 0,
                    lane: 0,
                    technology_handle: 22,
                    database_index: 22,
                    token: b"zz_optic_relay".to_vec(),
                    first_observed_hour: 2,
                    started_after_hour: Some(1),
                    last_observed_hour: Some(12),
                    ended_by_hour: Some(13),
                    outcome: ResearchAssignmentRow::COMPLETED,
                    outcome_observed_hour: Some(13),
                    ..Default::default()
                });
            }
            if (4..=10).contains(&h) {
                rows.push(ResearchAssignmentRow {
                    holder_slot: 3,
                    holder_id: 200,
                    index: 0,
                    lane: 0,
                    technology_handle: 33,
                    database_index: 33,
                    token: b"zz_coil_lattice".to_vec(),
                    first_observed_hour: 4,
                    started_after_hour: Some(3),
                    outcome: ResearchAssignmentRow::ACTIVE,
                    ..Default::default()
                });
            }
            if h >= 16 {
                rows.push(ResearchAssignmentRow {
                    holder_slot: 3,
                    holder_id: 100,
                    index: 1,
                    lane: 0,
                    technology_handle: 33,
                    database_index: 33,
                    token: b"zz_coil_lattice".to_vec(),
                    first_observed_hour: 16,
                    started_after_hour: Some(15),
                    outcome: ResearchAssignmentRow::ACTIVE,
                    ..Default::default()
                });
            }
            let _ = hour;
            snapshot(s, TableId::ResearchAssignments, &rows);
        });
        Campaign {
            facts: Facts { names: Arc::new(names), ..Facts::default() },
            recording: rec,
            stretches: vec![(0, 0, 29)],
            span: Span::new(0, 29).unwrap(),
            witnessed: BTreeMap::new(),
        }
    }

    #[test]
    fn research_history_and_technologies_record_runs_and_accumulate_names_across_hours() {
        let campaign = history_campaign();
        let states = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&TECHNOLOGIES_DATASET), &TECHNOLOGIES.instance(TECHNOLOGIES.defaults()));
        let s20 = &states[&20];
        let name_col = s20.table.column(NAME.key).unwrap();
        let r22 = s20.table.position(&RowKey::from("#22")).expect("tech 22 retained after finishing");
        let r33 = s20.table.position(&RowKey::from("#33")).expect("tech 33 recorded");
        assert_eq!(s20.table.cell(r22, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Optic Relay"));
        assert_eq!(s20.table.cell(r33, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Coil Lattice"));
        assert!(states[&28].missing.is_some());
    }

    #[test]
    fn research_history_carries_each_ended_assignments_outcome_and_when_each_slot_was_open() {
        let campaign = history_campaign();
        let baked = dataset_fixtures::history(&campaign, dataset::Registration::Stream(&DATASET), &HISTORY.instance(HISTORY.defaults()));
        let runs = baked.runs();
        let of = |want: fn(Spot) -> bool| runs.iter().filter(|run| want(spot(run.key))).copied().collect::<Vec<_>>();
        let assignment = of(|s| matches!(s, Spot::Run { .. }));
        let relay = assignment.iter().find(|run| run.id == pack_run_id(2, 22)).expect("the relay's assignment");
        assert_eq!((relay.start, relay.end, relay.held_before), (2, Some(12), false));

        let ended = of(|s| matches!(s, Spot::Ended { .. }));
        assert_eq!(ended.len(), 1, "one assignment ended while it was recorded: {ended:?}");
        assert_eq!(ended[0].id, relay.id, "the ending names the run it ends");
        assert_eq!(spot(ended[0].key), Spot::Ended { lane: research_lane(7, 0) });
        assert_eq!(ended[0].start, 13);
        assert_eq!(Ending::unpack(ended[0].lane), Some(Ending { outcome: Outcome::Completed, start_exact: true, end_exact: true }));

        let covered = of(|s| matches!(s, Spot::Covered { .. }));
        let slot = |holder_slot: u32, member: u32| covered.iter().filter(move |run| spot(run.key) == Spot::Covered { holder_slot, member }).copied().collect::<Vec<_>>();
        let first = slot(7, 0);
        assert_eq!(first.len(), 2, "slot 1 is open from the start, and again once the gap at hour 28 ends: {first:?}");
        assert_eq!((first[0].start, first[0].end, first[0].held_before), (0, Some(27), true), "a slot open when coverage began has no known opening");
        let second = slot(7, 1);
        assert_eq!((second[0].start, second[0].lane, second[0].held_before), (6, research_lane(7, 1), false), "a slot that opened while its holder was covered opened then");
        let moved = slot(3, 1);
        assert_eq!((moved[0].start, moved[0].held_before), (15, true), "a slot covered from its holder's first coverage did not open then");
        let holder = slot(3, HOLDER_MEMBER);
        assert_eq!(holder.iter().map(|run| (run.start, run.end)).collect::<Vec<_>>(), [(0, Some(27)), (29, None)], "the holder's own coverage is carried, and a gap ends it");
        assert!(baked.at(28).dark.is_some());

        let reads = of(|s| s == Spot::Read { lane: research_lane(7, 0) });
        let from = |start: i32| reads.iter().find(|run| run.start == start).copied().unwrap_or_else(|| panic!("a reading from hour {start}: {reads:?}"));
        assert_eq!((from(4).end, SlotReading::unpack(from(4).lane), from(4).held_before), (Some(7), Some(SlotReading::Progress(4_000)), false), "a researching slot's progress is read in thousandths of a percent, a run per reading from where it changed");
        assert_eq!((from(13).end, SlotReading::unpack(from(13).lane)), (Some(27), Some(SlotReading::Saved(250_000))), "an idle slot's saved days are one run however often they are read again");
        assert_eq!((SlotReading::unpack(from(0).lane), from(0).held_before), (Some(SlotReading::Saved(0)), true), "a reading already there when the recording began has no known start");
        let idle = of(|s| s == Spot::Read { lane: research_lane(7, 1) });
        assert_eq!(idle.iter().map(|run| (run.start, run.end)).collect::<Vec<_>>(), [(0, Some(27)), (29, None)], "an unchanged reading is one run until a gap");
    }

    fn loaded_campaign() -> Campaign {
        let rec = dataset::testing::recording_runs(&[(0, 10), (10, 10)], |s, run, ordinal| {
            let hour = i32::try_from(ordinal).unwrap() + if run == 0 { 0 } else { 10 };
            let restart = if run == 0 { 0 } else { 10 };
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 1, tag: b"KQA".to_vec() }]);
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 7, 100)]);
            snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 7 }]);
            snapshot(s, TableId::SliceReads, &[SliceReadRow { table: INPUTS_TABLE, owner: 100, sample_hour: hour }]);
            snapshot(s, TableId::ResearchInputs, &[ResearchInputRow { country: 100, index: 0, technology_present: 1, progress_raw: 5_000, cost_raw: 100_000, cost_scale_raw: 100_000, ..Default::default() }]);
            snapshot(
                s,
                TableId::ResearchCoverage,
                &[
                    ResearchCoverageRow { holder_slot: 7, holder_id: 100, member: ResearchCoverageRow::HOLDER, since: restart },
                    ResearchCoverageRow { holder_slot: 7, holder_id: 100, member: 0, since: restart },
                ],
            );
            let mut rows = Vec::new();
            if hour >= 2 {
                rows.push(ResearchAssignmentRow {
                    holder_slot: 7,
                    holder_id: 100,
                    index: 0,
                    lane: 0,
                    technology_handle: 22,
                    database_index: 22,
                    token: b"zz_optic_relay".to_vec(),
                    first_observed_hour: restart.max(2),
                    started_after_hour: (run == 0).then_some(1),
                    outcome: ResearchAssignmentRow::ACTIVE,
                    ..Default::default()
                });
            }
            snapshot(s, TableId::ResearchAssignments, &rows);
        });
        Campaign { facts: Facts::default(), recording: rec, stretches: vec![(0, 0, 9), (1, 10, 19)], span: Span::new(0, 19).unwrap(), witnessed: BTreeMap::new() }
    }

    #[test]
    fn research_that_carries_on_across_a_load_that_missed_no_hour_is_one_run() {
        let baked = dataset_fixtures::history(&loaded_campaign(), dataset::Registration::Stream(&DATASET), &HISTORY.instance(HISTORY.defaults()));
        let runs = baked.runs();
        let assignment: Vec<_> = runs.iter().filter(|run| matches!(spot(run.key), Spot::Run { .. })).map(|run| (run.id, run.start, run.end)).collect();
        assert_eq!(assignment, [(pack_run_id(2, 22), 2, None)], "the recorder counts the assignment again from the load, but the game's research went on: one run, no outcome");
        let covered: Vec<_> = runs.iter().filter(|run| spot(run.key) == Spot::Covered { holder_slot: 7, member: 0 }).map(|run| (run.id, run.start, run.end)).collect();
        assert_eq!(covered, [(0, 0, None)], "a slot open across the load stays open since the start");
    }

    fn technologies_taken_up_after(plan: &Plan, covering: &Covering, stop: Option<usize>) -> Vec<(i32, Vec<u8>)> {
        let facts = Facts::default();
        let instance = TECHNOLOGIES.instance(TECHNOLOGIES.defaults());
        let tables: Vec<(TableId, Vec<usize>, bool)> = TECHNOLOGIES_DATASET
            .inputs
            .iter()
            .map(|input| {
                let mut columns: Vec<usize> = input.columns.iter().map(|name| fold::column(input.table, name)).collect();
                columns.sort_unstable();
                (input.table, columns, input.keyed)
            })
            .collect();
        let map: Vec<usize> = (0..tables.len()).collect();
        let fields: Vec<Vec<usize>> = tables.iter().map(|(_, columns, _)| columns.clone()).collect();
        let mut technologies = (TECHNOLOGIES_DATASET.open)(&instance, &facts);
        let mut inputs: Option<StoreInputs> = None;
        let mut before = Vec::new();
        let mut held: Option<(Listings, Vec<_>)> = None;
        let mut open: Option<(u32, i32)> = None;
        let mut recorded = 0usize;
        let mut took = Vec::new();
        plan.write_seen_covering(covering, &mut |store, run, hour, seen| {
            if !seen {
                open = None;
                return;
            }
            let first = open != Some((run, hour - 1));
            open = Some((run, hour));
            if first {
                technologies = (TECHNOLOGIES_DATASET.open)(&instance, &facts);
                inputs = None;
                held = None;
            }
            let rebuilt = first || inputs.is_none();
            let mut resumed = false;
            if rebuilt {
                let mut fresh = StoreInputs::new(store, &tables);
                before = vec![None; tables.len()];
                if let Some((listings, statuses)) = held.take() {
                    fresh.restore(store, &listings).unwrap();
                    before = statuses;
                    resumed = true;
                }
                inputs = Some(fresh);
            }
            let held_inputs = inputs.as_mut().expect("inputs for the hour");
            if resumed {
                held_inputs.resumed_hour(store).unwrap();
            } else {
                held_inputs.hour(store, rebuilt).unwrap();
            }
            let at = Hour::stored(hour, first, held_inputs.inputs(), store, &map, &before).projecting(&fields);
            technologies.hour(&if resumed { at.resuming() } else { at });
            held_inputs.statuses(store, &mut before);
            let mut bytes = Vec::new();
            technologies.take(&mut bytes);
            if first || hour.rem_euclid(24) == 23 {
                technologies.take_day(&mut Vec::new());
            }
            took.push((hour, bytes));
            recorded += 1;
            if stop == Some(recorded) {
                let mut records = Vec::new();
                assert!(technologies.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "the technologies hand over their state");
                technologies = (TECHNOLOGIES_DATASET.open)(&instance, &facts);
                technologies.import(&records).unwrap_or_else(|why| panic!("hour {hour}: {why}"));
                held = Some((held_inputs.listings(), before.clone()));
                inputs = None;
            }
        });
        took
    }

    #[test]
    fn research_technologies_taken_up_at_any_hour_keep_the_spelling_the_unbroken_fold_last_recorded() {
        let plan = Plan::new(vec![RunPlan::new((0..12).map(|_| HourPlan::recorded(Vec::new())).collect())]);
        for seed in 0..24 {
            let covering = Covering::of([TableId::ResearchAssignments], seed);
            let unbroken = technologies_taken_up_after(&plan, &covering, None);
            for stop in 1..unbroken.len() {
                let resumed = technologies_taken_up_after(&plan, &covering, Some(stop));
                for (kept, continued) in unbroken.iter().zip(&resumed) {
                    assert!(kept == continued, "seed {seed}, taken up after {stop} recorded hours: the technologies differ at hour {}", kept.0);
                }
            }
        }
    }
}
