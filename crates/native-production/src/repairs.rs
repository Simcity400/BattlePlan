use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, Input, Seed, Stored};
use dataset::parts;
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{DockyardRepairRateRow, TableId};
use widget_core::{Bound, Fixed, Value};

use crate::spending::{DEFINITIONS, DEFINITIONS_INPUT, FIRST, Kinds, LEXICAL, NOT_RECORDED, design_part};
use crate::tree::{self, Id, Part, Tree, Whole, not_recorded};

const REPAIRED: ColumnSpec = ColumnSpec::new(parts::VALUE, CellKind::Value, "Dockyard IC spent on repairs from the stretch's first hour: each hour's recorded repair rate (DockyardRepairRates.rate) summed over the hours, so a twenty-fourth of a daily rate per hour")
    .label("Used")
    .decimals(5)
    .unit("IC");

const COLUMNS: [ColumnSpec; 8] = parts::columns(REPAIRED);

pub static REPAIRS: Descriptor = Descriptor {
    name: "production.repairs",
    version: 1,
    title: "Dockyard repairs",
    shape: Shape::Table,
    key: "A parts table: the owner's whole (TAG#slot), the equipment type (TAG#slot/type) and the design under it (TAG#slot/type/design), with \"Unattributed\" for repair the recording did not split by design",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The sums start again at every stretch. A country is listed from the first hour its total repair rate is recorded in the stretch. An hour whose total rate is not recorded, whose row is missing or whose DockyardRepairRates is not complete is not counted, and from then on the country's repairs are partial with that reason and an \"Unrecorded hours\" part; repair the recording did not split by design is counted as unattributed and the designs are partial. A sum that is not a whole number of hundred-thousandths of an IC is shown to six decimals, partial with that reason",
};

const RATE_FIELDS: [&str; 2] = ["rate", "split_known"];
const RATES: usize = DEFINITIONS + 1;

pub static DATASET: Dataset = Dataset {
    descriptor: &REPAIRS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        designs::INPUTS[0],
        designs::INPUTS[1],
        designs::INPUTS[2],
        designs::INPUTS[3],
        designs::INPUTS[4],
        designs::INPUTS[5],
        designs::INPUTS[6],
        designs::INPUTS[7],
        designs::INPUTS[8],
        designs::INPUTS[9],
        designs::INPUTS[10],
        designs::INPUTS[11],
        DEFINITIONS_INPUT,
        Input { table: TableId::DockyardRepairRates, columns: &RATE_FIELDS, keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: |_, facts| fold::lent(Repairs::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const PER_IC: i128 = 24 * 100_000;
const SPLIT_INCOMPLETE: &str = "Some dockyard repair spending\u{2019}s split by design is not known";
const ROUNDED: &str = "Shown to six decimal places: the sum is not a whole number of hundred-thousandths of an IC";
const NOTHING: &str = "Nothing repaired yet";
const UNPLACED: &str = "Some dockyard repairs could not be placed on a country because no tag holds its country at this hour";

pub(crate) fn repair_ic(raw: i128) -> Value {
    if let Some(fixed) = Fixed::from_ratio(raw, PER_IC) {
        return Value::known(fixed);
    }
    let sixths = (raw * 1_000_000 * 2 + PER_IC * raw.signum()) / (PER_IC * 2);
    Fixed::new(sixths, 6).map_or_else(|_| not_recorded("The sum is too large to show"), |fixed| Value::partial(fixed, reason(ROUNDED), Bound::Partial))
}

#[derive(Default)]
struct Held {
    designs: BTreeMap<u64, i128>,
    unattributed: i128,
    gap: Option<String>,
    split_incomplete: bool,
}

pub struct Repairs {
    names: Arc<Names>,
    designs: Designs,
    kinds: Kinds,
    rate: usize,
    split: usize,
    held: BTreeMap<u32, Held>,
    shown: Shown<Id>,
}

impl Repairs {
    fn new(names: Arc<Names>, definitions: Arc<dataset::definitions::Definitions>) -> Self {
        Repairs {
            designs: Designs::new(Arc::clone(&names), definitions, FIRST),
            names,
            kinds: Kinds::new(),
            rate: fold::column(TableId::DockyardRepairRates, "rate"),
            split: fold::column(TableId::DockyardRepairRates, "split_known"),
            held: BTreeMap::new(),
            shown: Shown::new(tree::columns(&COLUMNS)),
        }
    }

    fn count(&mut self, at: &Hour<'_>) {
        let rates = at.input(RATES);
        if !rates.complete() {
            let why = rates.refusal(TableId::DockyardRepairRates);
            for held in self.held.values_mut() {
                held.gap.get_or_insert_with(|| why.clone());
            }
            return;
        }
        let mut totals: BTreeMap<u32, (Option<i64>, bool)> = BTreeMap::new();
        let mut split: BTreeMap<u32, Vec<(Option<u64>, Option<i64>)>> = BTreeMap::new();
        for (slot, key) in rates.rows() {
            let id = (key >> 72) as u32;
            let rate = rates.number(self.rate, slot);
            match (key >> 64) as u8 {
                DockyardRepairRateRow::TOTAL => {
                    totals.insert(id, (rate, rates.number(self.split, slot) == Some(1)));
                }
                DockyardRepairRateRow::DESIGN => split.entry(id).or_default().push((Some(key as u64), rate)),
                DockyardRepairRateRow::UNATTRIBUTED => split.entry(id).or_default().push((None, rate)),
                _ => {}
            }
        }
        for (id, held) in &mut self.held {
            if !totals.contains_key(id) {
                held.gap.get_or_insert_with(|| NOT_RECORDED.to_owned());
            }
        }
        for (id, (total, known)) in totals {
            let held = self.held.entry(id).or_default();
            let Some(total) = total else {
                held.gap.get_or_insert_with(|| "Spending is unavailable at this time".to_owned());
                continue;
            };
            let parts = split.remove(&id).unwrap_or_default();
            if known && parts.iter().all(|(_, rate)| rate.is_some()) {
                for (design, rate) in parts {
                    let rate = i128::from(rate.unwrap_or(0));
                    match design {
                        Some(design) => *held.designs.entry(design).or_default() += rate,
                        None => held.unattributed += rate,
                    }
                }
            } else {
                held.unattributed += i128::from(total);
                held.split_incomplete |= total != 0;
            }
        }
    }

    fn emit(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let lexical = at.input(LEXICAL);
        let mut by_slot: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        let mut unplaced = BTreeSet::new();
        for &id in self.held.keys() {
            let slots: Vec<u32> = holders.holding().slots_of_id(id).filter(|&slot| holders.country(slot).is_some()).collect();
            if slots.is_empty() {
                unplaced.insert(id);
            }
            for slot in slots {
                by_slot.entry(slot).or_default().push(id);
            }
        }
        self.shown.clear();
        let mut ids = Vec::new();
        for (slot, held_ids) in by_slot {
            let Some(country) = holders.country(slot) else { continue };
            let mut designs: BTreeMap<u64, i128> = BTreeMap::new();
            let (mut unattributed, mut gap, mut incomplete) = (0_i128, None, false);
            for id in &held_ids {
                let held = &self.held[id];
                for (&design, &raw) in &held.designs {
                    *designs.entry(design).or_default() += raw;
                }
                unattributed += held.unattributed;
                gap = gap.or(held.gap.clone());
                incomplete |= held.split_incomplete;
            }
            let qualified = |value: Value, split: bool| {
                let why = gap.as_deref().or(if split && incomplete { Some(SPLIT_INCOMPLETE) } else { None });
                match (why, value) {
                    (Some(why), Value::Known(v)) => Value::partial(v.get(), reason(why), Bound::Partial),
                    (_, value) => value,
                }
            };
            let mut tree = Tree::default();
            for (&design, &raw) in designs.iter().filter(|(_, raw)| **raw != 0) {
                let kind = self.kinds.part(&self.names, &lexical, self.kinds.archetype(&definitions, 0, design));
                let part = design_part(&mut self.designs, at, holders, design);
                tree.add(&[kind, part], &qualified(repair_ic(raw), true));
            }
            if unattributed != 0 {
                tree.add(&[Part::named(1, "~unattributed", "Unattributed", None)], &qualified(repair_ic(unattributed), false));
            }
            let whole = match &gap {
                Some(why) if tree.is_empty() => Whole { value: not_recorded(why), composition: Some(why.clone()) },
                Some(why) => {
                    tree.add(&[Part::named(2, "~unrecorded", "Unrecorded hours", None)], &not_recorded(why));
                    tree::whole_of(&tree, NOTHING)
                }
                None => tree::whole_of(&tree, NOTHING),
            };
            tree::emit(&mut self.shown, slot, country, whole, &tree, &mut ids);
        }
        let unplaced = u32::try_from(unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }
}

impl Fold for Repairs {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        self.designs.changes(at, holders.whole() || holders.renamed() || !holders.changed().is_empty());
        if at.fresh {
            self.held.clear();
        }
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            for held in self.held.values_mut() {
                held.gap.get_or_insert_with(|| why.clone());
            }
            self.shown.clear();
            self.shown.refuse(Some(Arc::from(why.as_str())));
            self.designs.forget();
            return;
        }
        self.shown.refuse(None);
        self.count(at);
        self.emit(at);
    }

    fn gap(&mut self, why: &str) {
        self.held.clear();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.designs.forget();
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
