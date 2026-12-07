use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, Input, Seed, Stored};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::handover::{self, Kept};
use dataset::parts;
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{DockyardRepairRateRow, TableId};
use widget_core::model::{CodecError, Reader, Writer};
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

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    tree::part_cells(facts, key?).map(Named::Cells)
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
    designs: Designs,
    kinds: Kinds,
    rate: usize,
    split: usize,
    held: Kept<u32, Held>,
    shown: Shown<Id>,
    keyed: Keyed,
    emitted: HashMap<u32, Vec<Id>>,
    uses: HashMap<u64, BTreeSet<u32>>,
    used: HashMap<u32, Vec<u64>>,
    unplaced: BTreeSet<u32>,
    refused: bool,
    whole: bool,
    prune_keys: bool,
    rates_synced: bool,
    cached_totals: BTreeMap<u32, (Option<i64>, bool)>,
    cached_splits: BTreeMap<u32, Vec<(Option<u64>, Option<i64>)>>,
    cached_active: Vec<u32>,
    cached_unrecorded_checked: bool,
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

fn gap_all(held: &mut Kept<u32, Held>, why: &str) -> bool {
    let open: Vec<u32> = held.iter().filter(|(_, held)| held.gap.is_none()).map(|(&id, _)| id).collect();
    if open.is_empty() {
        return false;
    }
    for id in open {
        if let Some(held) = held.get_mut(&id) {
            held.gap = Some(why.to_owned());
        }
    }
    true
}

impl Repairs {
    fn new(names: Arc<Names>, definitions: Arc<dataset::definitions::Definitions>) -> Self {
        Repairs {
            designs: Designs::new(Arc::clone(&names), definitions, FIRST),
            names,
            kinds: Kinds::new(),
            rate: fold::column(TableId::DockyardRepairRates, "rate"),
            split: fold::column(TableId::DockyardRepairRates, "split_known"),
            held: Kept::new(),
            shown: Shown::new(tree::columns(&COLUMNS)),
            keyed: Keyed::default(),
            emitted: HashMap::new(),
            uses: HashMap::new(),
            used: HashMap::new(),
            unplaced: BTreeSet::new(),
            refused: true,
            whole: true,
            prune_keys: false,
            rates_synced: false,
            cached_totals: BTreeMap::new(),
            cached_splits: BTreeMap::new(),
            cached_active: Vec::new(),
            cached_unrecorded_checked: false,
        }
    }

    fn count(&mut self, at: &Hour<'_>) -> (bool, BTreeSet<u32>) {
        let rates = at.input(RATES);
        if !rates.complete() {
            self.rates_synced = false;
            let why = rates.refusal(TableId::DockyardRepairRates);
            return (gap_all(&mut self.held, &why), BTreeSet::new());
        }
        if !self.rates_synced || rates.whole || rates.moved || !rates.quiet() {
            self.cached_totals.clear();
            self.cached_splits.clear();
            let mut rows = rates.rows();
            rows.sort_unstable_by_key(|&(_, key)| key);
            for (slot, key) in rows {
                let id = (key >> 72) as u32;
                let rate = rates.number(self.rate, slot);
                match (key >> 64) as u8 {
                    DockyardRepairRateRow::TOTAL => {
                        self.cached_totals.entry(id).or_insert_with(|| (rate, rates.number(self.split, slot) == Some(1)));
                    }
                    DockyardRepairRateRow::DESIGN => self.cached_splits.entry(id).or_default().push((Some(key as u64), rate)),
                    DockyardRepairRateRow::UNATTRIBUTED => self.cached_splits.entry(id).or_default().push((None, rate)),
                    _ => {}
                }
            }
            self.cached_active.clear();
            for (&id, &(total, known)) in &self.cached_totals {
                let Some(total) = total else {
                    self.cached_active.push(id);
                    continue;
                };
                let parts = self.cached_splits.get(&id).map_or(&[][..], Vec::as_slice);
                let split_known = known && parts.iter().all(|(_, rate)| rate.is_some());
                let still = if split_known { parts.iter().all(|(_, rate)| *rate == Some(0)) } else { total == 0 };
                if !still || !self.held.contains_key(&id) {
                    self.cached_active.push(id);
                }
            }
            self.rates_synced = true;
            self.cached_unrecorded_checked = false;
        }
        let mut changed = BTreeSet::new();
        if !self.cached_unrecorded_checked {
            let unrecorded: Vec<u32> = self.held.iter().filter(|(id, held)| held.gap.is_none() && !self.cached_totals.contains_key(*id)).map(|(&id, _)| id).collect();
            for id in unrecorded {
                if let Some(held) = self.held.get_mut(&id) {
                    held.gap = Some(NOT_RECORDED.to_owned());
                    changed.insert(id);
                }
            }
            self.cached_unrecorded_checked = true;
        }
        let mut still_active = Vec::with_capacity(self.cached_active.len());
        for id in self.cached_active.iter().copied() {
            let Some(&(total, known)) = self.cached_totals.get(&id) else { continue };
            let Some(total) = total else {
                if self.held.get(&id).is_none_or(|held| held.gap.is_none()) {
                    self.held.get_or_insert_with(id, Held::default).gap = Some("Spending is unavailable at this time".to_owned());
                    changed.insert(id);
                }
                continue;
            };
            let parts = self.cached_splits.get(&id).map_or(&[][..], Vec::as_slice);
            let split_known = known && parts.iter().all(|(_, rate)| rate.is_some());
            let still = if split_known { parts.iter().all(|(_, rate)| *rate == Some(0)) } else { total == 0 };
            if still && self.held.contains_key(&id) {
                continue;
            }
            if !still {
                still_active.push(id);
            }
            let held = self.held.get_or_insert_with(id, Held::default);
            if split_known {
                for &(design, rate) in parts {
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
            changed.insert(id);
        }
        self.cached_active = still_active;
        (false, changed)
    }

    fn track(&mut self, slot: u32, mut variants: Vec<u64>) {
        variants.sort_unstable();
        variants.dedup();
        for variant in self.used.remove(&slot).unwrap_or_default() {
            if let Some(slots) = self.uses.get_mut(&variant) {
                slots.remove(&slot);
                if slots.is_empty() {
                    self.uses.remove(&variant);
                }
            }
        }
        for &variant in &variants {
            self.uses.entry(variant).or_default().insert(slot);
        }
        if !variants.is_empty() {
            self.used.insert(slot, variants);
        }
    }

    fn emit_slot(&mut self, at: &Hour<'_>, slot: u32) {
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let lexical = at.input(LEXICAL);
        let old = self.emitted.remove(&slot).unwrap_or_default();
        let mut shown_ids = Vec::new();
        let mut variants = Vec::new();
        if let Some(country) = holders.country(slot) {
            let held_ids: Vec<u32> = holders.holding().ids_of_slot(slot).filter(|id| self.held.contains_key(id)).collect();
            if !held_ids.is_empty() {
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
                let mut tree = Tree::default();
                for (&design, &raw) in designs.iter().filter(|(_, raw)| **raw != 0) {
                    variants.push(design);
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
                tree::emit(&mut self.shown, slot, country, whole, &tree, &mut shown_ids, Some(&mut self.keyed));
                shown_ids.sort_unstable();
            }
        }
        for id in old {
            if shown_ids.binary_search(&id).is_err() {
                self.shown.remove(id);
                self.prune_keys = true;
            }
        }
        if !shown_ids.is_empty() {
            self.emitted.insert(slot, shown_ids);
        }
        self.track(slot, variants);
    }

    fn emit_all(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let mut slots = BTreeSet::new();
        self.unplaced.clear();
        for &id in self.held.keys() {
            let mut placed = false;
            for slot in holders.holding().slots_of_id(id) {
                if holders.country(slot).is_some() {
                    slots.insert(slot);
                    placed = true;
                }
            }
            if !placed {
                self.unplaced.insert(id);
            }
        }
        self.shown.clear();
        self.prune_keys = true;
        self.emitted.clear();
        self.uses.clear();
        self.used.clear();
        for slot in slots {
            self.emit_slot(at, slot);
        }
        self.populate(holders);
    }

    fn populate(&mut self, holders: &dataset::fold::Holders) {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }
}

impl Fold for Repairs {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let held_changed = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let design_changes = self.designs.changes(at, held_changed);
        if at.fresh {
            self.held.clear();
            self.kinds.forget();
            self.whole = true;
            self.rates_synced = false;
        }
        let (kinds_all, kinds_variants) = self.kinds.touched(&at.input(DEFINITIONS), &at.input(LEXICAL));
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            gap_all(&mut self.held, &why);
            self.shown.clear();
            self.emitted.clear();
            self.uses.clear();
            self.used.clear();
            self.unplaced.clear();
            self.shown.refuse(Some(Arc::from(why.as_str())));
            self.designs.forget();
            self.keyed.clear();
            self.prune_keys = false;
            self.refused = true;
            return;
        }
        let (count_all, count_ids) = self.count(at);
        let holders_whole = holders.whole() || (holders.renamed() && holders.changed().is_empty());
        let whole = std::mem::take(&mut self.whole)
            || self.refused
            || at.fresh
            || holders_whole
            || design_changes.all
            || kinds_all
            || count_all;
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if whole {
            self.emit_all(at);
            return;
        }
        if !holders.changed().is_empty() {
            self.prune_keys = true;
        }
        let mut dirty_slots: BTreeSet<u32> = holders.changed().clone();
        let mut unplaced_dirty = !holders.changed().is_empty();
        for &id in &count_ids {
            let mut placed = false;
            for slot in holders.holding().slots_of_id(id) {
                if holders.country(slot).is_some() {
                    dirty_slots.insert(slot);
                    placed = true;
                }
            }
            if placed {
                unplaced_dirty |= self.unplaced.remove(&id);
            } else {
                unplaced_dirty |= self.unplaced.insert(id);
            }
        }
        if !holders.changed().is_empty() {
            self.unplaced.clear();
            for &id in self.held.keys() {
                if !holders.holding().slots_of_id(id).any(|slot| holders.country(slot).is_some()) {
                    self.unplaced.insert(id);
                }
            }
        }
        for variant in design_changes.variants.into_iter().chain(kinds_variants) {
            if let Some(slots) = self.uses.get(&variant) {
                dirty_slots.extend(slots.iter().copied());
            }
        }
        if dirty_slots.is_empty() && !unplaced_dirty {
            return;
        }
        for slot in dirty_slots {
            self.emit_slot(at, slot);
        }
        self.populate(holders);
    }

    fn gap(&mut self, why: &str) {
        self.held.clear();
        self.shown.clear();
        self.prune_keys = true;
        self.emitted.clear();
        self.uses.clear();
        self.used.clear();
        self.unplaced.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.designs.forget();
        self.kinds.forget();
        self.keyed.clear();
        self.prune_keys = false;
        self.rates_synced = false;
        self.refused = true;
        self.whole = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.held.settle();
        let taken = self.shown.take(out);
        if std::mem::take(&mut self.prune_keys) {
            tree::kept_to_shown(&mut self.keyed, &self.shown);
        }
        self.keyed.settle();
        taken
    }

    fn settle(&mut self) -> bool {
        self.held.settle();
        let settled = self.shown.settle();
        if std::mem::take(&mut self.prune_keys) {
            tree::kept_to_shown(&mut self.keyed, &self.shown);
        }
        self.keyed.settle();
        settled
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
        self.emitted.clear();
        self.uses.clear();
        self.used.clear();
        self.unplaced.clear();
        self.refused = false;
        self.whole = true;
        self.rates_synced = false;
        self.prune_keys = false;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let shown = self.shown.changed(handover::SHOWN, out);
        let held = self.held.changed(HELD, out, put_held);
        let keyed = self.keyed.changed(out);
        shown && held && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
