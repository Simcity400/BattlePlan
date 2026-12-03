use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holding, Hour, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Fixed, Format, NumberFormat, Value};

pub const COL_FROM: &str = "from";
pub const COL_TO: &str = "to";
pub const COL_OPINION: &str = "opinion";

pub const NOT_READ: &str = "This country's opinions have not been read";
pub const OPINION_NOT_RECORDED: &str = "This pair's opinion was not recorded at this hour";

const OPINIONS_TABLE: u32 = TableId::RelationOpinions.index() as u32;

pub static RELATIONS: Descriptor = Descriptor {
    name: "diplomacy.relations",
    version: 1,
    title: "Diplomatic relations",
    shape: Shape::Table,
    key: "An owner country's canonical slot (from) for its coverage row, or from>to for a witnessed directed opinion pair between distinct held slots",
    columns: &[
        ColumnSpec::new(COL_FROM, CellKind::Value, "The owning country's canonical holder slot, matching the #slot suffix in world.countries").label("From"),
        ColumnSpec::new(COL_TO, CellKind::Value, "The target country's canonical holder slot on a pair row; empty on an owner's coverage row").label("To"),
        ColumnSpec::new(COL_OPINION, CellKind::Value, "The owning country's recorded opinion of the target on a pair row; on an owner's coverage row, zero when its opinions were read whole and not recorded with the reason otherwise").label("Opinion"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused while who holds each tag or RelationOpinions is not complete; an owner neither listed in RelationOpinions nor in SliceReads has its absent pairs marked not recorded with the SliceReads refusal or that its opinions have not been read",
};

const INPUTS: [Input; 5] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
    Input { table: TableId::RelationOpinions, columns: &["opinion"], keyed: false },
    Input { table: TableId::SliceReads, columns: &["sample_hour"], keyed: false },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &RELATIONS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Relations::new(), facts, DATASET.inputs),
};

pub fn table_columns() -> Vec<Column> {
    vec![
        Column::new(COL_FROM, "From").format(Format::Integer),
        Column::new(COL_TO, "To").format(Format::Integer),
        Column::new(COL_OPINION, "Opinion").format(Format::Number(NumberFormat::new(0).signed())),
    ]
}

fn owner_key(slot: u32) -> u64 {
    (u64::from(slot) << 32) | u64::from(u32::MAX)
}

fn pair_key(from: u32, to: u32) -> u64 {
    (u64::from(from) << 32) | u64::from(to)
}

pub struct Relations {
    shown: Shown<u64>,
    link_col: usize,
    opinion_col: usize,
    links: HashMap<u32, u32>,
    links_complete: bool,
    opinions: BTreeMap<(u32, u32), Option<i32>>,
    opinions_complete: bool,
    slice_owners: BTreeSet<u32>,
    slice_refusal: Option<String>,
    keys: BTreeSet<u64>,
    refused: Option<String>,
    seen_holding: u64,
}

impl Default for Relations {
    fn default() -> Self {
        Self::new()
    }
}

impl Relations {
    pub fn new() -> Self {
        Self {
            shown: Shown::new(table_columns()),
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            opinion_col: fold::column(TableId::RelationOpinions, "opinion"),
            links: HashMap::new(),
            links_complete: false,
            opinions: BTreeMap::new(),
            opinions_complete: false,
            slice_owners: BTreeSet::new(),
            slice_refusal: None,
            keys: BTreeSet::new(),
            refused: None,
            seen_holding: u64::MAX,
        }
    }

    fn resolve(&self, holding: &Holding, id: u32) -> Option<u32> {
        let linked = self.links_complete.then(|| self.links.get(&id).copied().filter(|&s| holding.held(s))).flatten();
        linked.or_else(|| holding.slots_of_id(id).find(|&s| holding.held(s)))
    }

    fn refuse(&mut self, why: String) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.keys.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }

    fn update_links(&mut self, links_in: &fold::In<'_>) -> bool {
        if !links_in.complete() {
            let changed = self.links_complete;
            self.links.clear();
            self.links_complete = false;
            return changed;
        }
        if links_in.whole || !self.links_complete {
            self.links.clear();
            for (slot, key) in links_in.rows() {
                if let Some(canonical) = links_in.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                    self.links.insert(key as u32, canonical);
                }
            }
            self.links_complete = true;
            return true;
        }
        if links_in.quiet() {
            return false;
        }
        let mut changed = false;
        for &(_, key) in links_in.deleted() {
            changed |= self.links.remove(&(key as u32)).is_some();
        }
        for (slot, key) in links_in.touched() {
            let id = key as u32;
            match links_in.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                Some(canonical) => changed |= self.links.insert(id, canonical) != Some(canonical),
                None => changed |= self.links.remove(&id).is_some(),
            }
        }
        changed
    }

    fn update_opinions(&mut self, opinions_in: &fold::In<'_>) -> bool {
        if !opinions_in.complete() {
            let changed = self.opinions_complete;
            self.opinions.clear();
            self.opinions_complete = false;
            return changed;
        }
        if opinions_in.whole || !self.opinions_complete {
            self.opinions.clear();
            for (slot, key) in opinions_in.rows() {
                let pair = ((key >> 32) as u32, key as u32);
                let val = opinions_in.number(self.opinion_col, slot).and_then(|v| i32::try_from(v).ok());
                self.opinions.insert(pair, val);
            }
            self.opinions_complete = true;
            return true;
        }
        if opinions_in.quiet() {
            return false;
        }
        let mut changed = false;
        for &(_, key) in opinions_in.deleted() {
            changed |= self.opinions.remove(&((key >> 32) as u32, key as u32)).is_some();
        }
        for (slot, key) in opinions_in.touched() {
            let pair = ((key >> 32) as u32, key as u32);
            let val = opinions_in.number(self.opinion_col, slot).and_then(|v| i32::try_from(v).ok());
            changed |= self.opinions.insert(pair, val) != Some(val);
        }
        changed
    }

    fn update_reads(&mut self, reads_in: &fold::In<'_>) -> bool {
        if !reads_in.complete() {
            let why = reads_in.refusal(TableId::SliceReads);
            let changed = self.slice_refusal.as_deref() != Some(why.as_str()) || !self.slice_owners.is_empty();
            self.slice_owners.clear();
            self.slice_refusal = Some(why);
            return changed;
        }
        if reads_in.whole || self.slice_refusal.is_some() {
            self.slice_owners.clear();
            for (_, key) in reads_in.rows() {
                if (key >> 32) as u32 == OPINIONS_TABLE {
                    self.slice_owners.insert(key as u32);
                }
            }
            self.slice_refusal = None;
            return true;
        }
        if reads_in.quiet() {
            return false;
        }
        let mut changed = false;
        for &(_, key) in reads_in.deleted() {
            if (key >> 32) as u32 == OPINIONS_TABLE {
                changed |= self.slice_owners.remove(&(key as u32));
            }
        }
        for (_, key) in reads_in.touched() {
            if (key >> 32) as u32 == OPINIONS_TABLE {
                changed |= self.slice_owners.insert(key as u32);
            }
        }
        changed
    }
}

impl Fold for Relations {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let holders_changed = holding.version() != self.seen_holding || held.whole();
        self.seen_holding = holding.version();

        let links_changed = self.update_links(&at.input(2));
        let opinions_in = at.input(3);
        let opinions_changed = self.update_opinions(&opinions_in);
        let reads_changed = self.update_reads(&at.input(4));

        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!opinions_in.complete()).then(|| format!("Diplomatic opinions are not known at this hour: {}", opinions_in.refusal(TableId::RelationOpinions))));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }

        let was_refused = self.refused.is_some();
        if was_refused {
            self.shown.refuse(None);
            self.refused = None;
        } else if !holders_changed && !links_changed && !opinions_changed && !reads_changed {
            return;
        }

        let mut listed_slots: BTreeSet<u32> = BTreeSet::new();
        let mut read_slots: BTreeSet<u32> = BTreeSet::new();
        for &owner_id in &self.slice_owners {
            if let Some(slot) = self.resolve(holding, owner_id) {
                read_slots.insert(slot);
            }
        }

        let mut pairs: BTreeMap<(u32, u32), Option<i32>> = BTreeMap::new();
        let mut unplaced: u32 = 0;
        for (&(raw_owner, raw_target), &val) in &self.opinions {
            match (self.resolve(holding, raw_owner), self.resolve(holding, raw_target)) {
                (Some(from), Some(to)) => {
                    listed_slots.insert(from);
                    if from != to {
                        pairs.insert((from, to), val);
                    }
                }
                _ => unplaced = unplaced.saturating_add(1),
            }
        }

        let mut slots: Vec<u32> = held.slots().collect();
        slots.sort_unstable();
        let mut next_keys: BTreeSet<u64> = BTreeSet::new();
        let missing_why = self.slice_refusal.as_deref().unwrap_or(NOT_READ);
        for slot in slots {
            let key = owner_key(slot);
            next_keys.insert(key);
            let opinion_cell = if listed_slots.contains(&slot) || read_slots.contains(&slot) {
                Cell::Value(Value::Zero)
            } else {
                Cell::Value(Value::NotRecorded(reason(missing_why)))
            };
            self.shown.set(key, RowKey::new(slot.to_string()), vec![count(Some(i64::from(slot)), None, None), Cell::Empty, opinion_cell]);
        }
        for ((from, to), val) in pairs {
            let key = pair_key(from, to);
            next_keys.insert(key);
            let opinion_cell = match val {
                Some(v) => Cell::Value(Value::known(Fixed::integer(i128::from(v)))),
                None => Cell::Value(Value::NotRecorded(reason(OPINION_NOT_RECORDED))),
            };
            self.shown.set(
                key,
                RowKey::new(format!("{from}>{to}")),
                vec![count(Some(i64::from(from)), None, None), count(Some(i64::from(to)), None, None), opinion_cell],
            );
        }
        for &old in self.keys.difference(&next_keys) {
            self.shown.remove(old);
        }
        self.keys = next_keys;
        self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.links.clear();
        self.links_complete = false;
        self.opinions.clear();
        self.opinions_complete = false;
        self.slice_owners.clear();
        self.slice_refusal = None;
        self.seen_holding = u64::MAX;
        self.refused = None;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make_campaign;
    use crate::test_support::capture_states;
    use dataset::Facts;
    use dataset::testing::{holder, snapshot};
    use replay_data::rows::{CountryLinkRow, RelationOpinionRow, SliceReadRow, TableId, TagNameRow};
    use widget_core::model::{Cell, RowKey};
    use widget_core::{Fixed, Value};

    fn cell<'a>(state: &'a State, key: &str, col: &str) -> &'a Cell {
        let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("missing row {key:?}"));
        let column = state.table.column(col).unwrap_or_else(|| panic!("missing column {col:?}"));
        state.table.cell(row, column)
    }

    #[test]
    fn relations_records_pairs_owner_coverage_aliases_refusals_and_gaps() {
        let opinions_table = TableId::RelationOpinions.index() as u32;
        let campaign = make_campaign!(Facts::default(), 6, vec![(0, 0, 3), (0, 5, 5)], |s, h| {
            let tags = [
                TagNameRow { number: 1, tag: b"KQA".to_vec() },
                TagNameRow { number: 2, tag: b"KQB".to_vec() },
                TagNameRow { number: 3, tag: b"KQC".to_vec() },
            ];
            snapshot(s, TableId::TagNames, &tags);
            if h == 3 {
                return;
            }
            let holders = if h >= 5 {
                vec![holder("KQA", 1, 0, 101), holder("KQB", 2, 1, 202), holder("KQC", 3, 2, 303)]
            } else {
                vec![holder("KQA", 1, 0, 100), holder("KQB", 2, 1, 200), holder("KQC", 3, 2, 300)]
            };
            snapshot(s, TableId::TagHolders, &holders);
            let links = [
                CountryLinkRow { id: 100, canonical_slot: 0 },
                CountryLinkRow { id: 101, canonical_slot: 0 },
                CountryLinkRow { id: 200, canonical_slot: 1 },
                CountryLinkRow { id: 202, canonical_slot: 1 },
                CountryLinkRow { id: 300, canonical_slot: 2 },
                CountryLinkRow { id: 303, canonical_slot: 2 },
            ];
            snapshot(s, TableId::CountryLinks, &links);
            if h == 2 {
                return;
            }
            let opinions = vec![
                RelationOpinionRow { owner_country: 100, target_country: 200, opinion: 45 },
                RelationOpinionRow { owner_country: 100, target_country: 100, opinion: 10 },
                RelationOpinionRow { owner_country: 200, target_country: 100, opinion: -30 },
            ];
            snapshot(s, TableId::RelationOpinions, &opinions);
            if h != 1 {
                snapshot(s, TableId::SliceReads, &[SliceReadRow { table: opinions_table, owner: 300, sample_hour: h as i32 }]);
            }
        });

        let instance = RELATIONS.instance(RELATIONS.defaults());
        let states = capture_states(&campaign, &DATASET, &instance);

        assert_eq!(states[0].missing, None);
        assert_eq!(cell(&states[0], "0>1", COL_OPINION), &Cell::Value(Value::known(Fixed::integer(45))));
        assert_eq!(cell(&states[0], "1>0", COL_OPINION), &Cell::Value(Value::known(Fixed::integer(-30))));
        assert!(states[0].table.position(&RowKey::from("0>0")).is_none(), "self-pair is omitted");
        assert_eq!(cell(&states[0], "0", COL_OPINION), &Cell::Value(Value::Zero));
        assert_eq!(cell(&states[0], "1", COL_OPINION), &Cell::Value(Value::Zero));
        assert_eq!(cell(&states[0], "2", COL_OPINION), &Cell::Value(Value::Zero));

        assert_eq!(states[1].missing, None);
        assert_eq!(cell(&states[1], "0", COL_OPINION), &Cell::Value(Value::Zero));
        let slot2 = cell(&states[1], "2", COL_OPINION).value().expect("coverage value");
        assert!(matches!(slot2, Value::NotRecorded(r) if r.as_str().contains("Slice reads not recorded")), "got {slot2:?}");

        assert!(states[2].missing.as_deref().is_some_and(|m| m.contains("Relation opinions not recorded")), "got {:?}", states[2].missing);
        assert!(states[3].missing.as_deref().is_some_and(|m| m.contains("Tag holders not recorded")), "got {:?}", states[3].missing);
        assert!(states[4].missing.is_some(), "gap hour is refused");

        assert_eq!(states[5].missing, None);
        assert_eq!(cell(&states[5], "0>1", COL_OPINION), &Cell::Value(Value::known(Fixed::integer(45))));
        assert_eq!(cell(&states[5], "2", COL_OPINION), &Cell::Value(Value::Zero));

        bake::testing::check_dataset(&campaign, dataset::Registration::Chain(&DATASET), &instance, &[2, 4]).unwrap();
    }
}
