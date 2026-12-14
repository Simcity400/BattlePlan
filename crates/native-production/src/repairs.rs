use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, Input, Seed, Stored};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::handover::{self, Kept};
use dataset::parts;
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{DockyardRepairRateRow, TableId};
use widget_data::model::{CodecError, Reader, Writer};
use widget_data::{Bound, Fixed, Value};

use crate::spending::{DEFINITIONS, DEFINITIONS_INPUT, FIRST, Kinds, LEXICAL, LINKS, NOT_RECORDED, design_part, stirred};
use crate::tree::{self, Id, Part, Tree, Whole, not_recorded};

const REPAIRED: ColumnSpec = ColumnSpec::new(parts::VALUE, CellKind::Value, "Dockyard IC spent on repairs since the branch began, across loads: each recorded hour's repair rate (DockyardRepairRates.rate) summed over the hours, so a twenty-fourth of a daily rate per hour")
    .label("Used")
    .decimals(5)
    .unit("IC");

const COLUMNS: [ColumnSpec; 12] = tree::categorised(REPAIRED);

pub static REPAIRS: Descriptor = Descriptor {
    name: "production.repairs",
    version: 3,
    title: "Dockyard repairs",
    shape: Shape::Table,
    key: "A parts table: the owner's whole (TAG#slot), the equipment type (TAG#slot/type) and the design under it (TAG#slot/type/design), with \"Unattributed\" for repair the recording did not split by design",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The sums run from the branch's first hour, across loads. A country is listed from the first hour its total repair rate is recorded in the branch. An hour whose total rate is not recorded, whose row is missing, whose DockyardRepairRates is not complete or that the recording does not cover (a gap, or hours missed at a load) is not counted, and from then on the country's repairs are partial with that reason and an \"Unrecorded Hours\" part; repair the recording did not split by design is counted as unattributed and the designs are partial. A sum of hourly twenty-fourths that is not a whole number of hundred-thousandths of an IC is carried to the nearest millionth",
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
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(Repairs::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const PER_IC: i128 = 24 * 100_000;
const SPLIT_INCOMPLETE: &str = "Some dockyard repair spending\u{2019}s split by design is not known";
const NOTHING: &str = "Nothing repaired yet";
const UNPLACED: &str = "Some dockyard repairs could not be placed on a country because no tag holds its country at this hour";

pub(crate) fn repair_ic(raw: i128) -> Value {
    if let Some(fixed) = Fixed::from_ratio(raw, PER_IC) {
        return Value::known(fixed);
    }
    let millionths = (raw * 1_000_000 * 2 + PER_IC * raw.signum()) / (PER_IC * 2);
    Fixed::new(millionths, 6).map_or_else(|_| not_recorded("The sum is too large to show"), Value::known)
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    tree::categorised_cells(facts, key?).map(Named::Cells)
}

#[derive(Clone, Default, PartialEq)]
struct Held {
    designs: BTreeMap<u64, i128>,
    unattributed: i128,
    gap: Option<String>,
    split_incomplete: bool,
}

pub struct Repairs {
    names: Arc<Names>,
    definitions: Arc<dataset::definitions::Definitions>,
    designs: Designs,
    kinds: Kinds,
    rate: usize,
    split: usize,
    held: Kept<u32, Held>,
    shown: Shown<Id>,
    keyed: Keyed,
    emitted: HashMap<u32, Vec<Id>>,
    slot_ids: HashMap<u32, BTreeSet<u32>>,
    id_slots: HashMap<u32, Vec<u32>>,
    unplaced: BTreeSet<u32>,
    refused: bool,
    rebuilding: bool,
}

const HELD: u8 = handover::OWN;

fn put_held(held: &Held, w: &mut Writer) {
    w.usize(held.designs.len());
    for (&design, &raw) in &held.designs {
        w.u64(design);
        w.i128(raw);
    }
    w.i128(held.unattributed);
    w.opt(&held.gap, |w, why| w.str(why));
    w.bool(held.split_incomplete);
}

fn held_of(r: &mut Reader<'_>) -> Result<Held, CodecError> {
    let designs = r.list(|r| Ok((r.u64()?, r.i128()?)))?.into_iter().collect();
    Ok(Held { designs, unattributed: r.i128()?, gap: r.opt(|r| Ok(r.str()?.to_string()))?, split_incomplete: r.bool()? })
}

fn gap_all(held: &mut Kept<u32, Held>, why: &str) -> BTreeSet<u32> {
    let open: Vec<u32> = held.iter().filter(|(_, held)| held.gap.is_none()).map(|(&id, _)| id).collect();
    let mut dirty = BTreeSet::new();
    for id in open {
        if let Some(held) = held.get_mut(&id) {
            held.gap = Some(why.to_owned());
            dirty.insert(id);
        }
    }
    dirty
}

impl Repairs {
    fn new(names: Arc<Names>, definitions: Arc<dataset::definitions::Definitions>) -> Self {
        Repairs {
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            definitions,
            names,
            kinds: Kinds::new(),
            rate: fold::column(TableId::DockyardRepairRates, "rate"),
            split: fold::column(TableId::DockyardRepairRates, "split_known"),
            held: Kept::new(),
            shown: Shown::new(tree::columns(&COLUMNS)),
            keyed: Keyed::default(),
            emitted: HashMap::new(),
            slot_ids: HashMap::new(),
            id_slots: HashMap::new(),
            unplaced: BTreeSet::new(),
            refused: true,
            rebuilding: false,
        }
    }

    fn count(&mut self, at: &Hour<'_>) -> BTreeSet<u32> {
        let rates = at.input(RATES);
        if !rates.complete() {
            let why = rates.refusal();
            return gap_all(&mut self.held, &why);
        }
        let mut dirty = BTreeSet::new();
        let mut totals: BTreeMap<u32, (Option<i64>, bool)> = BTreeMap::new();
        let mut split: BTreeMap<u32, Vec<(Option<u64>, Option<i64>)>> = BTreeMap::new();
        let mut rows = rates.rows();
        rows.sort_unstable_by_key(|&(_, key)| key);
        for (slot, key) in rows {
            let id = (key >> 72) as u32;
            let rate = rates.number(self.rate, slot);
            match (key >> 64) as u8 {
                DockyardRepairRateRow::TOTAL => {
                    totals.entry(id).or_insert_with(|| (rate, rates.number(self.split, slot) == Some(1)));
                }
                DockyardRepairRateRow::DESIGN => split.entry(id).or_default().push((Some(key as u64), rate)),
                DockyardRepairRateRow::UNATTRIBUTED => split.entry(id).or_default().push((None, rate)),
                _ => {}
            }
        }
        let holding = at.holders().holding();
        let unrecorded: Vec<u32> = self.held.iter().filter(|(id, held)| held.gap.is_none() && !totals.contains_key(*id) && holding.slots_of_id(**id).next().is_some()).map(|(&id, _)| id).collect();
        for id in unrecorded {
            if let Some(held) = self.held.get_mut(&id) {
                held.gap = Some(NOT_RECORDED.to_owned());
                dirty.insert(id);
            }
        }
        for (id, (total, known)) in totals {
            let Some(total) = total else {
                if self.held.get(&id).is_none_or(|held| held.gap.is_none()) {
                    self.held.get_or_insert_with(id, Held::default).gap = Some("Spending is unavailable at this time".to_owned());
                    dirty.insert(id);
                }
                continue;
            };
            let parts = split.remove(&id).unwrap_or_default();
            let split_known = known && parts.iter().all(|(_, rate)| rate.is_some());
            let still = if split_known { parts.iter().all(|(_, rate)| *rate == Some(0)) } else { total == 0 };
            if still && self.held.contains_key(&id) {
                continue;
            }
            let held = self.held.get_or_insert_with(id, Held::default);
            if split_known {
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
            dirty.insert(id);
        }
        dirty
    }

    fn emit_slot(&mut self, at: &Hour<'_>, slot: u32) {
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let lexical = at.input(LEXICAL);
        let old = self.emitted.remove(&slot);
        let Some(country) = holders.country(slot) else {
            if let Some(old) = old {
                for id in old {
                    self.shown.remove(id);
                }
            }
            return;
        };
        let held_ids: Vec<u32> = self.slot_ids.get(&slot).into_iter().flatten().copied().filter(|id| self.held.contains_key(id)).collect();
        if held_ids.is_empty() {
            if let Some(old) = old {
                for id in old {
                    self.shown.remove(id);
                }
            }
            return;
        }
        let mut designs: BTreeMap<u64, i128> = BTreeMap::new();
        let (mut unattributed, mut gap, mut incomplete) = (0_i128, None, false);
        for id in &held_ids {
            let Some(held) = self.held.get(id) else { continue };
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
        let mut tree = Tree::categorised(Arc::clone(&self.names));
        for (&design, &raw) in designs.iter().filter(|(_, raw)| **raw != 0) {
            let kind = self.kinds.part(&self.names, &self.definitions, &lexical, self.kinds.archetype(&definitions, 0, design));
            let part = design_part(&mut self.designs, at, holders, design);
            tree.add(&[kind, part], &qualified(repair_ic(raw), true));
        }
        if unattributed != 0 {
            tree.add(&[Part::named(1, "~unattributed", "Unattributed", None)], &qualified(repair_ic(unattributed), false));
        }
        let whole = match &gap {
            Some(why) if tree.is_empty() => Whole { value: not_recorded(why), composition: Some(why.clone()) },
            Some(why) => {
                tree.add(&[Part::named(2, "~unrecorded", "Unrecorded Hours", None)], &not_recorded(why));
                tree::whole_of(&tree, NOTHING)
            }
            None => tree::whole_of(&tree, NOTHING),
        };
        let mut ids = Vec::new();
        tree::emit(&mut self.shown, slot, country, whole, &tree, &mut ids, Some(&mut self.keyed));
        if let Some(old) = old {
            let keep: HashSet<Id> = ids.iter().copied().collect();
            for id in old {
                if !keep.contains(&id) {
                    self.shown.remove(id);
                }
            }
        }
        self.emitted.insert(slot, ids);
    }

    fn populate_unplaced(&mut self, at: &Hour<'_>) {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&at.holders().holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }

    fn place_id(holders: &fold::Holders, links: &fold::In<'_>, id: u32) -> Vec<u32> {
        let mut slots: Vec<u32> = holders.holding().slots_of_id(id).filter(|&slot| holders.country(slot).is_some()).collect();
        if slots.is_empty() {
            slots.extend(holders.country_of(links, id));
        }
        slots
    }

    fn emit(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let links = at.input(LINKS);
        self.emitted.clear();
        self.slot_ids.clear();
        self.id_slots.clear();
        self.unplaced.clear();
        let before: Vec<Id> = self.shown.ids().collect();
        let mut slots: BTreeSet<u32> = BTreeSet::new();
        for &id in self.held.keys() {
            let placed = Self::place_id(holders, &links, id);
            if placed.is_empty() {
                if !holders.placeholder(id) {
                    self.unplaced.insert(id);
                }
                continue;
            }
            for &slot in &placed {
                self.slot_ids.entry(slot).or_default().insert(id);
                slots.insert(slot);
            }
            self.id_slots.insert(id, placed);
        }
        for slot in slots {
            self.emit_slot(at, slot);
        }
        let shown: HashSet<Id> = self.emitted.values().flatten().copied().collect();
        for id in before.into_iter().filter(|id| !shown.contains(id)) {
            self.shown.remove(id);
        }
        self.populate_unplaced(at);
    }
}

impl Fold for Repairs {
    fn hour(&mut self, at: &Hour<'_>) {
        let rebuilding = std::mem::take(&mut self.rebuilding);
        let holders = at.holders();
        let links = at.input(LINKS);
        let changed = self.designs.changes(at, holders.whole() || holders.renamed() || !holders.changed().is_empty());
        if at.fresh {
            self.kinds.forget();
        }
        let (kinds_all, kinds_variants) = self.kinds.touched(&at.input(DEFINITIONS), &at.input(LEXICAL));
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            if !rebuilding {
                gap_all(&mut self.held, &why);
            }
            self.shown.clear();
            self.emitted.clear();
            self.slot_ids.clear();
            self.id_slots.clear();
            self.unplaced.clear();
            self.shown.populate(Population::default());
            self.shown.refuse(Some(widget_data::missing::Missing::from(why.as_str())));
            self.designs.forget();
            self.keyed.clear();
            self.refused = true;
            return;
        }
        let rebuild_all = self.refused || rebuilding || at.fresh || holders.whole() || holders.renamed() || changed.all || kinds_all || stirred(&links);
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let mut dirty_ids = if rebuilding { BTreeSet::new() } else { self.count(at) };
        if rebuild_all {
            self.emit(at);
            return;
        }
        if !changed.variants.is_empty() || !kinds_variants.is_empty() {
            let vset: HashSet<u64> = changed.variants.iter().chain(&kinds_variants).copied().collect();
            for (&id, held) in self.held.iter() {
                if held.designs.keys().any(|v| vset.contains(v)) {
                    dirty_ids.insert(id);
                }
            }
        }
        let mut dirty_slots: BTreeSet<u32> = BTreeSet::new();
        for &slot in holders.changed() {
            dirty_slots.insert(slot);
            for id in holders.holding().ids_of_slot(slot) {
                if self.held.contains_key(&id) {
                    dirty_ids.insert(id);
                }
            }
            if let Some(ids) = self.slot_ids.get(&slot) {
                dirty_ids.extend(ids.iter().copied());
            }
        }
        if !holders.changed().is_empty() {
            for &id in self.held.keys() {
                if !self.id_slots.contains_key(&id) {
                    dirty_ids.insert(id);
                }
            }
        }
        if dirty_ids.is_empty() && dirty_slots.is_empty() {
            return;
        }
        for id in dirty_ids {
            if let Some(old_slots) = self.id_slots.remove(&id) {
                for slot in old_slots {
                    if let Some(ids) = self.slot_ids.get_mut(&slot) {
                        ids.remove(&id);
                        if ids.is_empty() {
                            self.slot_ids.remove(&slot);
                        }
                    }
                    dirty_slots.insert(slot);
                }
            }
            if !self.held.contains_key(&id) {
                self.unplaced.remove(&id);
                continue;
            }
            let placed = Self::place_id(holders, &links, id);
            if placed.is_empty() {
                if holders.placeholder(id) {
                    self.unplaced.remove(&id);
                } else {
                    self.unplaced.insert(id);
                }
            } else {
                self.unplaced.remove(&id);
                for &slot in &placed {
                    self.slot_ids.entry(slot).or_default().insert(id);
                    dirty_slots.insert(slot);
                }
                self.id_slots.insert(id, placed);
            }
        }
        for slot in dirty_slots {
            self.emit_slot(at, slot);
        }
        self.populate_unplaced(at);
    }

    fn gap(&mut self, why: &str) {
        self.rebuilding = false;
        gap_all(&mut self.held, why);
        self.shown.clear();
        self.emitted.clear();
        self.slot_ids.clear();
        self.id_slots.clear();
        self.unplaced.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.designs.forget();
        self.kinds.forget();
        self.keyed.clear();
        self.refused = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.held.settle();
        let taken = self.shown.take(out);
        tree::kept_to_shown(&mut self.keyed, &self.shown);
        self.keyed.settle();
        taken
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.held.settle();
        let taken = self.shown.take_changed(out);
        tree::kept_to_shown(&mut self.keyed, &self.shown);
        self.keyed.settle();
        taken
    }

    fn settle(&mut self) -> bool {
        self.held.settle();
        let settled = self.shown.settle();
        tree::kept_to_shown(&mut self.keyed, &self.shown);
        self.keyed.settle();
        settled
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
        self.shown.export(handover::SHOWN, out) && self.held.export(HELD, out, put_held) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, HELD, handover::KEYS])?;
        self.shown.import(handover::SHOWN, records)?;
        self.held.import(HELD, records, held_of)?;
        self.keyed.import(records)?;
        self.refused = true;
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let shown = self.shown.changed(handover::SHOWN, out);
        let held = self.held.changed(HELD, out, put_held);
        let keyed = self.keyed.changed(out);
        shown && held && keyed
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.held.export_by_key(HELD, out, put_held)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[HELD])?;
        self.held.import_by_key(HELD, records, held_of)?;
        self.rebuilding = true;
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.held.changed_by_key(HELD, out, put_held)
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
