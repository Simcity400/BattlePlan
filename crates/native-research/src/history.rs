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
use widget_core::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_core::{Text, TextValue};

use crate::slots::{COL_FOLDER_KEY, COL_FOLDER_NAME, PaintedTech, folder_ordinals, resolve_technology};

pub const COL_TOKEN: &str = "token";

pub static HISTORY: Descriptor = Descriptor {
    name: "research.history",
    version: 1,
    title: "Research history",
    shape: Shape::History,
    key: "Active research assignment keyed by (holder_slot << 32 | slot_index) with identical lane and run id (first_observed_hour << 32 | tech_id)",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers with ResearchAssignments or ResearchCoverage not complete, ends every run unseen and is a gap in the history",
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
        ColumnSpec::new(COL_FOLDER_KEY, CellKind::Text, "The authored research folder key from the recording's content definitions").label("Folder key"),
        ColumnSpec::new(COL_FOLDER_NAME, CellKind::Text, "The localised research folder name from the recording's content definitions").label("Folder"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while ResearchAssignments is not complete; technologies whose localisation key is absent from the recording's names are marked partial with the key",
};

const HISTORY_ASSIGNMENT_FIELDS: [&str; 6] = [
    "technology_handle",
    "database_index",
    "first_observed_hour",
    "started_after_hour",
    "ended_by_hour",
    "outcome",
];
const COVERAGE_FIELDS: [&str; 1] = ["since"];
const TECH_ASSIGNMENT_FIELDS: [&str; 3] = ["technology_handle", "database_index", "token"];

const HISTORY_INPUTS: [Input; 2] = [
    Input { table: TableId::ResearchAssignments, columns: &HISTORY_ASSIGNMENT_FIELDS, keyed: false },
    Input { table: TableId::ResearchCoverage, columns: &COVERAGE_FIELDS, keyed: false },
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveEntry {
    lane: u64,
    tech: u32,
    first_observed: i32,
    started_after: Option<i32>,
}

pub struct ResearchHistory {
    out: HistoryOut,
    cols: [usize; 6],
    active: BTreeMap<u128, ActiveEntry>,
    placed: BTreeSet<u64>,
}

impl Default for ResearchHistory {
    fn default() -> Self {
        Self {
            out: HistoryOut::new(),
            cols: HISTORY_ASSIGNMENT_FIELDS.map(|f| fold::column(TableId::ResearchAssignments, f)),
            active: BTreeMap::new(),
            placed: BTreeSet::new(),
        }
    }
}

impl ResearchHistory {
    fn read_row(&self, table: &In<'_>, slot: u32, key: u128) -> Option<ActiveEntry> {
        let lane_num = key as u16;
        if lane_num != 0 {
            return None;
        }
        let outcome = table.number(self.cols[5], slot)? as u8;
        let ended = table.number(self.cols[4], slot);
        if outcome != ResearchAssignmentRow::ACTIVE || ended.is_some() {
            return None;
        }
        let handle = table.number(self.cols[0], slot).and_then(|v| u32::try_from(v).ok())?;
        let db_idx = table.number(self.cols[1], slot).and_then(|v| i32::try_from(v).ok())?;
        let first_observed = table.number(self.cols[2], slot).and_then(|v| i32::try_from(v).ok())?;
        let started_after = table.number(self.cols[3], slot).and_then(|v| i32::try_from(v).ok());
        let holder_slot = (key >> 80) as u32;
        let slot_index = (key >> 16) as u32;
        Some(ActiveEntry { lane: research_lane(holder_slot, slot_index), tech: tech_id(db_idx, handle), first_observed, started_after })
    }

    fn dark(&mut self, dark: Dark) {
        self.active.clear();
        self.placed.clear();
        self.out.dark(dark);
    }

    fn place(&mut self, hour: i32) {
        let mut next: BTreeMap<u64, ActiveEntry> = BTreeMap::new();
        for entry in self.active.values() {
            next.entry(entry.lane)
                .and_modify(|held| {
                    if entry.first_observed > held.first_observed {
                        *held = *entry;
                    }
                })
                .or_insert(*entry);
        }
        for &gone in self.placed.iter().filter(|k| !next.contains_key(k)) {
            self.out.absent(gone);
        }
        for (&lane, entry) in &next {
            let id = pack_run_id(entry.first_observed, entry.tech);
            let began = entry.started_after.is_some() && entry.first_observed == hour;
            self.out.present(lane, lane, id, began);
        }
        self.placed = next.into_keys().collect();
    }
}

impl Stream for ResearchHistory {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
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
        let was_dark = self.out.lit();
        let listing = was_dark || assignments.whole;
        if !listing && assignments.quiet() {
            return;
        }
        let mut changed = false;
        if listing {
            let mut next = BTreeMap::new();
            for (slot, key) in assignments.rows() {
                if let Some(entry) = self.read_row(&assignments, slot, key) {
                    next.insert(key, entry);
                }
            }
            if next != self.active {
                self.active = next;
                changed = true;
            }
        } else {
            for &(_, key) in assignments.deleted() {
                changed |= self.active.remove(&key).is_some();
            }
            for (slot, key) in assignments.touched() {
                match self.read_row(&assignments, slot, key) {
                    Some(entry) => changed |= self.active.insert(key, entry) != Some(entry),
                    None => changed |= self.active.remove(&key).is_some(),
                }
            }
        }
        if was_dark || changed {
            self.place(at.hour);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.dark(Dark::Gap(Arc::from(reason)));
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
        self.placed = self.out.open().map(|(key, _)| key).collect();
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

    fn settle(&mut self) -> bool {
        self.seen.settle();
        self.keyed.settle();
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
    use replay_data::rows::{ResearchAssignmentRow, ResearchCoverageRow, TableId, TagNameRow};
    use timeline::Span;

    use super::*;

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
            snapshot(
                s,
                TableId::ResearchCoverage,
                &[
                    ResearchCoverageRow { holder_slot: 7, holder_id: 100, member: ResearchCoverageRow::HOLDER, since: 0 },
                    ResearchCoverageRow { holder_slot: 3, holder_id: 200, member: ResearchCoverageRow::HOLDER, since: 0 },
                    ResearchCoverageRow { holder_slot: 3, holder_id: 100, member: ResearchCoverageRow::HOLDER, since: 15 },
                ],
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
        let states = bake::testing::states(&campaign, dataset::Registration::Chain(&TECHNOLOGIES_DATASET), &TECHNOLOGIES.instance(TECHNOLOGIES.defaults()));
        let s20 = &states[&20];
        let name_col = s20.table.column(NAME.key).unwrap();
        let r22 = s20.table.position(&RowKey::from("#22")).expect("tech 22 retained after finishing");
        let r33 = s20.table.position(&RowKey::from("#33")).expect("tech 33 recorded");
        assert_eq!(s20.table.cell(r22, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Optic Relay"));
        assert_eq!(s20.table.cell(r33, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Coil Lattice"));
        assert!(states[&28].missing.is_some());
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
