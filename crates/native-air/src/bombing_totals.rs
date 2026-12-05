use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::{BombingTotalRow, BuildingBombingDamageCause, TableId};
use widget_core::model::{Cell, Column};
use widget_core::{Bound, Fixed, Format, NumberFormat, Value};

pub const TAKEN_COL: ColumnSpec = ColumnSpec::new(
    "taken",
    CellKind::Value,
    "Cumulative applied aircraft bombing damage suffered across all buildings and states, in ten-millionths of a building level",
)
.label("Damage suffered")
.unit("building levels")
.decimals(7);

pub const DEALT_COL: ColumnSpec = ColumnSpec::new(
    "dealt",
    CellKind::Value,
    "Cumulative applied aircraft bombing damage inflicted across all buildings and states, in ten-millionths of a building level",
)
.label("Damage inflicted")
.unit("building levels")
.decimals(7);

pub const TOTAL_COL: ColumnSpec = ColumnSpec::new(
    "total",
    CellKind::Value,
    "Sum of aircraft bombing damage suffered and inflicted, in ten-millionths of a building level",
)
.label("Total damage")
.unit("building levels")
.decimals(7);

pub static BOMBING_TOTALS: Descriptor = Descriptor {
    name: "air.bombing-totals",
    version: 1,
    title: "Bombing damage totals by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row per country with recorded aircraft bombing totals at the hour",
    columns: &[NAME, PAINT, ART, TAG, TAKEN_COL, DEALT_COL, TOTAL_COL],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused while TagHolders or BombingTotals is not complete; unattributed bombing totals (slot = u32::MAX) mark every country's affected totals as at-least lower bounds (with Population.refused); an unsupported bombing cause marks affected totals as at-least lower bounds with its named reason; an overflowed or unrecorded total cell is not recorded; countries with no aircraft bombing totals are absent, never zero",
};

const FIELDS: [&str; 2] = ["dealt", "taken"];

pub static DATASET: Dataset = Dataset {
    descriptor: &BOMBING_TOTALS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::BombingTotals, columns: &FIELDS, keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(BombingTotals::new(), facts, DATASET.inputs),
};

pub const ABSENT: &str = "BombingTotals holds no aircraft bombing damage for this country at this hour";
pub const UNATTRIBUTED_TAKEN: &str = "Some bombing damage since the totals' start has no recorded victim; this country's share of it is not known";
pub const UNATTRIBUTED_DEALT: &str = "Some bombing damage since the totals' start has no recorded attacker; this country's share of it is not known";
pub const UNATTRIBUTED_BOTH: &str = "Some bombing damage since the totals' start has no recorded country; this country's share of it is not known";
pub const UNSUPPORTED_CAUSE: &str = "Some bombing totals carry an unsupported damage cause; whether it is aircraft bombing is not known";
pub const OVERFLOW_WHY: &str = "Bombing damage total overflowed or was not recorded at this hour";
const UNPLACED_WHY: &str = "Some bombing totals could not be placed on a country because who holds a tag is not known at this hour";

fn format_levels() -> Format {
    Format::Number(NumberFormat::new(2))
}

fn build_columns() -> Vec<Column> {
    vec![
        Column::new(NAME.key, NAME.label),
        Column::new(PAINT.key, PAINT.label),
        Column::new(ART.key, ART.label),
        Column::new(TAG.key, TAG.label),
        Column::new(TAKEN_COL.key, TAKEN_COL.label).format(format_levels()),
        Column::new(DEALT_COL.key, DEALT_COL.label).format(format_levels()),
        Column::new(TOTAL_COL.key, TOTAL_COL.label).format(format_levels()),
    ]
}

fn fixed7(raw: i128, missing: u32, partial: Option<&str>) -> Value {
    if missing > 0 {
        return Value::NotRecorded(reason(OVERFLOW_WHY));
    }
    match Fixed::new(raw, 7) {
        Ok(fixed) => match partial {
            Some(why) => Value::partial(fixed, reason(why), Bound::AtLeast),
            None => Value::known(fixed),
        },
        Err(_) => Value::NotRecorded(reason(OVERFLOW_WHY)),
    }
}

fn fixed7_sum(a: i128, b: i128, missing: u32, partial: Option<&str>) -> Value {
    if missing > 0 {
        return Value::NotRecorded(reason(OVERFLOW_WHY));
    }
    match a.checked_add(b) {
        Some(total) => fixed7(total, 0, partial),
        None => Value::NotRecorded(reason(OVERFLOW_WHY)),
    }
}

fn join_reasons(first: Option<&'static str>, second: Option<&'static str>) -> Option<String> {
    match (first, second) {
        (Some(a), Some(b)) => Some(format!("{a}; {b}")),
        (Some(a), None) => Some(a.to_owned()),
        (None, Some(b)) => Some(b.to_owned()),
        (None, None) => None,
    }
}

fn decode_key(key: u128) -> (u32, u32, u8) {
    ((key >> 40) as u32, (key >> 8) as u32, key as u8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CauseKind {
    Air,
    Unsupported,
    Ignored,
}

fn classify_cause(cause: u8) -> CauseKind {
    match BuildingBombingDamageCause::try_from(cause) {
        Ok(BuildingBombingDamageCause::AirMission | BuildingBombingDamageCause::AirNaval) => CauseKind::Air,
        Ok(BuildingBombingDamageCause::Unknown) | Err(_) => CauseKind::Unsupported,
        Ok(_) => CauseKind::Ignored,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawEntry {
    dealt: Option<i128>,
    taken: Option<i128>,
    kind: CauseKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct HolderTotals {
    dealt_sum: i128,
    dealt_missing: u32,
    taken_sum: i128,
    taken_missing: u32,
    air_rows: u32,
    unsupported_rows: u32,
}

impl HolderTotals {
    fn is_empty(&self) -> bool {
        self.air_rows == 0 && self.unsupported_rows == 0
    }

    fn apply(&mut self, entry: RawEntry, sign: i128) {
        match entry.kind {
            CauseKind::Ignored => {}
            CauseKind::Unsupported => {
                if sign > 0 {
                    self.unsupported_rows = self.unsupported_rows.saturating_add(1);
                } else {
                    self.unsupported_rows = self.unsupported_rows.saturating_sub(1);
                }
            }
            CauseKind::Air => {
                if sign > 0 {
                    self.air_rows = self.air_rows.saturating_add(1);
                } else {
                    self.air_rows = self.air_rows.saturating_sub(1);
                }
                match entry.dealt {
                    Some(v) => self.dealt_sum += sign * v,
                    None if sign > 0 => self.dealt_missing = self.dealt_missing.saturating_add(1),
                    None => self.dealt_missing = self.dealt_missing.saturating_sub(1),
                }
                match entry.taken {
                    Some(v) => self.taken_sum += sign * v,
                    None if sign > 0 => self.taken_missing = self.taken_missing.saturating_add(1),
                    None => self.taken_missing = self.taken_missing.saturating_sub(1),
                }
            }
        }
    }
}

pub struct BombingTotals {
    shown: Shown<u32>,
    raw_rows: HashMap<(u32, u32, u8), RawEntry>,
    by_holder: HashMap<(u32, u32), HolderTotals>,
    fields: [usize; 2],
    seen_holders: u64,
    global_flags: (bool, bool, bool),
    stale: bool,
    refused: bool,
}

impl Default for BombingTotals {
    fn default() -> Self {
        Self::new()
    }
}

impl BombingTotals {
    pub fn new() -> Self {
        Self {
            shown: Shown::new(build_columns()),
            raw_rows: HashMap::new(),
            by_holder: HashMap::new(),
            fields: FIELDS.map(|f| fold::column(TableId::BombingTotals, f)),
            seen_holders: u64::MAX,
            global_flags: (false, false, false),
            stale: true,
            refused: false,
        }
    }

    fn read_entry(&self, input: &In<'_>, row_slot: u32, kind: CauseKind) -> RawEntry {
        RawEntry {
            dealt: input.number(self.fields[0], row_slot).map(i128::from),
            taken: input.number(self.fields[1], row_slot).map(i128::from),
            kind,
        }
    }

    fn insert_raw(&mut self, key: (u32, u32, u8), entry: RawEntry) -> bool {
        if entry.kind == CauseKind::Ignored {
            return false;
        }
        let (slot, id, _) = key;
        if let Some(old) = self.raw_rows.insert(key, entry) {
            if old == entry {
                return false;
            }
            if let Some(holder) = self.by_holder.get_mut(&(slot, id)) {
                holder.apply(old, -1);
            }
        }
        self.by_holder.entry((slot, id)).or_default().apply(entry, 1);
        true
    }

    fn remove_raw(&mut self, key: (u32, u32, u8)) -> bool {
        let Some(old) = self.raw_rows.remove(&key) else {
            return false;
        };
        let (slot, id, _) = key;
        if let Some(holder) = self.by_holder.get_mut(&(slot, id)) {
            holder.apply(old, -1);
            if holder.is_empty() {
                self.by_holder.remove(&(slot, id));
            }
        }
        true
    }

    fn active_totals(&self, holders: &Holders, slot: u32) -> Option<&HolderTotals> {
        holders.holding().ids_of_slot(slot).find_map(|id| self.by_holder.get(&(slot, id)))
    }

    fn global_state(&self) -> (bool, bool, bool) {
        let mut taken = false;
        let mut dealt = false;
        let mut unsupported = false;
        for (&(slot, _), totals) in &self.by_holder {
            if slot == BombingTotalRow::NONE {
                taken |= totals.taken_missing > 0 || totals.taken_sum != 0;
                dealt |= totals.dealt_missing > 0 || totals.dealt_sum != 0;
                unsupported |= totals.unsupported_rows > 0;
            }
        }
        (taken, dealt, unsupported)
    }

    fn emit_row(&mut self, slot: u32, holders: &Holders, global: (bool, bool, bool)) {
        let (Some(totals), Some(country)) = (self.active_totals(holders, slot), holders.country(slot)) else {
            self.shown.remove(slot);
            return;
        };
        let unsupported = global.2 || totals.unsupported_rows > 0;
        let taken_why = join_reasons(global.0.then_some(UNATTRIBUTED_TAKEN), unsupported.then_some(UNSUPPORTED_CAUSE));
        let dealt_why = join_reasons(global.1.then_some(UNATTRIBUTED_DEALT), unsupported.then_some(UNSUPPORTED_CAUSE));
        let total_unattr = match (global.0, global.1) {
            (true, true) => Some(UNATTRIBUTED_BOTH),
            (true, false) => Some(UNATTRIBUTED_TAKEN),
            (false, true) => Some(UNATTRIBUTED_DEALT),
            (false, false) => None,
        };
        let total_why = join_reasons(total_unattr, unsupported.then_some(UNSUPPORTED_CAUSE));
        let mut cells = Vec::with_capacity(7);
        cells.extend(country.cells.iter().cloned());
        cells.push(Cell::Value(fixed7(totals.taken_sum, totals.taken_missing, taken_why.as_deref())));
        cells.push(Cell::Value(fixed7(totals.dealt_sum, totals.dealt_missing, dealt_why.as_deref())));
        cells.push(Cell::Value(fixed7_sum(
            totals.taken_sum,
            totals.dealt_sum,
            totals.taken_missing.saturating_add(totals.dealt_missing),
            total_why.as_deref(),
        )));
        self.shown.set(slot, country.key.clone(), cells);
    }

    fn population(&self, holders: &Holders, global: (bool, bool, bool)) -> Population {
        let holding = holders.holding();
        let mut count = 0_u32;
        let mut any_unsupported = global.2;
        for (&(slot, id), totals) in &self.by_holder {
            any_unsupported |= totals.unsupported_rows > 0;
            if slot == BombingTotalRow::NONE {
                continue;
            }
            let matched = holding.held(slot) && holding.ids_of_slot(slot).any(|held_id| held_id == id);
            if !matched {
                count = count.saturating_add(1);
            }
        }
        let unattr = match (global.0, global.1) {
            (true, true) => Some(UNATTRIBUTED_BOTH),
            (true, false) => Some(UNATTRIBUTED_TAKEN),
            (false, true) => Some(UNATTRIBUTED_DEALT),
            (false, false) => None,
        };
        let refused = join_reasons(unattr, any_unsupported.then_some(UNSUPPORTED_CAUSE))
            .map(|why| reason(&why))
            .or_else(|| (count > 0).then(|| reason(UNPLACED_WHY)))
            .or_else(|| holding.unresolved().map(|why| reason(&why)));
        Population { refused, unplaced: count, breakdown: None }
    }
}

impl Fold for BombingTotals {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let holders_in = at.input(0);
        let table = at.input(2);

        let rekeyed = held.changed();
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        let holders_moved = holding.version() != self.seen_holders;
        self.seen_holders = holding.version();

        let mut all = table.whole || table.moved || held.renamed() || held.whole();
        if !table.complete() {
            self.raw_rows.clear();
            self.by_holder.clear();
            self.stale = true;
        } else if table.whole || self.stale {
            self.raw_rows.clear();
            self.by_holder.clear();
            for (row_slot, raw_key) in table.rows() {
                let key = decode_key(raw_key);
                let kind = classify_cause(key.2);
                if kind == CauseKind::Ignored {
                    continue;
                }
                let entry = self.read_entry(&table, row_slot, kind);
                self.insert_raw(key, entry);
            }
            self.stale = false;
            all = true;
        } else {
            for &(_, raw_key) in table.deleted() {
                let key = decode_key(raw_key);
                if self.remove_raw(key) && key.0 != BombingTotalRow::NONE {
                    touched.insert(key.0);
                }
            }
            for (row_slot, raw_key) in table.touched() {
                let key = decode_key(raw_key);
                let kind = classify_cause(key.2);
                if kind == CauseKind::Ignored {
                    continue;
                }
                let entry = self.read_entry(&table, row_slot, kind);
                if self.insert_raw(key, entry) && key.0 != BombingTotalRow::NONE {
                    touched.insert(key.0);
                }
            }
        }

        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!table.complete()).then(|| format!("Bombing totals are not known at this hour: {}", table.refusal(TableId::BombingTotals))));
        if let Some(why) = why {
            if !self.refused || at.fresh || table.moved || holders_in.moved {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(Arc::from(why)));
                self.refused = true;
            }
            return;
        }

        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all = true;
        }

        let global = self.global_state();
        if global != self.global_flags {
            self.global_flags = global;
            all = true;
        }

        if all {
            touched.extend(self.shown.ids());
            touched.extend(self.by_holder.keys().filter_map(|&(slot, _)| (slot != BombingTotalRow::NONE).then_some(slot)));
        }
        touched.extend(rekeyed);
        let touched: Vec<u32> = touched.into_iter().collect();

        if !touched.is_empty() || holders_moved || all {
            for &slot in &touched {
                self.emit_row(slot, held, global);
            }
            let population = self.population(held, global);
            self.shown.populate(population);
        }
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = BombingTotals::new();
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(Arc::from(why)));
        self.shown = shown;
        self.refused = true;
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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
