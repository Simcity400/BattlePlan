use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use game_model::air_losses::cause_name;
use replay_data::rows::{AirLossTotalRow, TableId};
use views::series::part_key;
use widget_core::model::{Cell, Column, Paint};
use widget_core::{Bound, Fixed, Format, NumberFormat, Value};

pub const TAKEN_PART: u32 = 0;
pub const DEALT_PART: u32 = 1;
pub const CAUSE_PREFIX: &str = "cause:";

pub const TAKEN_COL: ColumnSpec = ColumnSpec::new(
    "taken",
    CellKind::Value,
    "Own aircraft lost across all regions and causes, in hundred-thousandths of an aircraft",
)
.label("Own losses")
.unit("aircraft")
.decimals(5);

pub const DEALT_COL: ColumnSpec = ColumnSpec::new(
    "dealt",
    CellKind::Value,
    "Enemy aircraft destroyed across all regions and causes, in hundred-thousandths of an aircraft",
)
.label("Enemy losses")
.unit("aircraft")
.decimals(5);

pub const CAUSE_COL: ColumnSpec = ColumnSpec::new(
    CAUSE_PREFIX,
    CellKind::Value,
    "Own aircraft lost to one recorded cause, labelled with its proved name or unproved cause id, in hundred-thousandths of an aircraft",
)
.unit("aircraft")
.decimals(5)
.family();

pub static LOSSES: Descriptor = Descriptor {
    name: "air.losses",
    version: 2,
    title: "Air kills & losses by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row per country with recorded air losses at the hour; the series is keyed by (slot << 32) | part (0 own losses, 1 enemy losses)",
    columns: &[NAME, PAINT, ART, TAG, TAKEN_COL, DEALT_COL, CAUSE_COL],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused (and the series dark) while TagHolders or AirLossTotals is not complete; unattributed losses (slot = u32::MAX) mark every country's affected totals as at-least lower bounds in the table (with Population.refused) and as at-least lower bounds with the same reason in the series; an overflowed or unrecorded total cell is not recorded; countries with no air loss rows are absent, never zero",
};

const FIELDS: [&str; 4] = ["dealt_known", "dealt_unknown", "taken_known", "taken_unknown"];

pub static DATASET: Dataset = Dataset {
    descriptor: &LOSSES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::AirLossTotals, columns: &FIELDS, keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: true,
    open: |_, facts| fold::lent(AirLosses::new(), facts, DATASET.inputs),
};

pub const ABSENT: &str = "AirLossTotals holds no air losses for this country at this hour";
pub const UNATTRIBUTED: &str = "Some events since the totals' start have no recorded country; this country's share of them is not known";
pub const OVERFLOW_WHY: &str = "Air loss total overflowed or was not recorded at this hour";
const UNPLACED_WHY: &str = "Some air loss totals could not be placed on a country because who holds a tag is not known at this hour";

const PROVED_CAUSES: [u32; 6] = [1, 2, 3, 4, 5, 6];

fn format_aircraft() -> Format {
    Format::Number(NumberFormat::new(0))
}

fn cause_column(cause: u32, ordinal: u8) -> Column {
    let label = match cause_name(cause) {
        Some(name) => name.to_owned(),
        None => format!("Cause {cause} (unproved)"),
    };
    Column::new(format!("{CAUSE_PREFIX}{cause}"), label).format(format_aircraft()).paint(Paint::Series(ordinal % 10))
}

fn build_columns(causes: &[u32]) -> Vec<Column> {
    let mut cols = Vec::with_capacity(6 + causes.len());
    cols.push(Column::new(NAME.key, NAME.label));
    cols.push(Column::new(PAINT.key, PAINT.label));
    cols.push(Column::new(ART.key, ART.label));
    cols.push(Column::new(TAG.key, TAG.label));
    cols.push(Column::new(TAKEN_COL.key, TAKEN_COL.label).format(format_aircraft()));
    cols.push(Column::new(DEALT_COL.key, DEALT_COL.label).format(format_aircraft()));
    for (index, &cause) in causes.iter().enumerate() {
        cols.push(cause_column(cause, u8::try_from(index).unwrap_or(0)));
    }
    cols
}

fn fixed5(raw: i128, missing: u32, unattributed: bool) -> Value {
    if missing > 0 {
        return Value::NotRecorded(reason(OVERFLOW_WHY));
    }
    match Fixed::new(raw, 5) {
        Ok(fixed) if unattributed => Value::partial(fixed, reason(UNATTRIBUTED), Bound::AtLeast),
        Ok(fixed) => Value::known(fixed),
        Err(_) => Value::NotRecorded(reason(OVERFLOW_WHY)),
    }
}

fn series_reading(raw: i128, missing: u32, unattributed: bool) -> Reading {
    if missing > 0 {
        return Reading::Missing(Arc::from(OVERFLOW_WHY));
    }
    match i64::try_from(raw) {
        Ok(value) if unattributed => Reading::AtLeast(value, Arc::from(UNATTRIBUTED)),
        Ok(value) => Reading::Value(value),
        Err(_) => Reading::Missing(Arc::from(OVERFLOW_WHY)),
    }
}

fn decode_key(key: u128) -> (u32, u32, u32, u32) {
    ((key >> 96) as u32, (key >> 64) as u32, (key >> 32) as u32, key as u32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawEntry {
    dealt: Option<i128>,
    taken: Option<i128>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct HolderTotals {
    dealt_sum: i128,
    dealt_missing: u32,
    taken_sum: i128,
    taken_missing: u32,
    by_cause: BTreeMap<u32, (i128, u32)>,
    row_count: u32,
}

impl HolderTotals {
    fn apply(&mut self, cause: u32, entry: RawEntry, sign: i128) {
        if sign > 0 {
            self.row_count = self.row_count.saturating_add(1);
        } else {
            self.row_count = self.row_count.saturating_sub(1);
        }
        match entry.dealt {
            Some(v) => self.dealt_sum += sign * v,
            None if sign > 0 => self.dealt_missing = self.dealt_missing.saturating_add(1),
            None => self.dealt_missing = self.dealt_missing.saturating_sub(1),
        }
        match entry.taken {
            Some(v) => {
                self.taken_sum += sign * v;
                let cell = self.by_cause.entry(cause).or_default();
                cell.0 += sign * v;
                if cell.0 == 0 && cell.1 == 0 {
                    self.by_cause.remove(&cause);
                }
            }
            None if sign > 0 => {
                self.taken_missing = self.taken_missing.saturating_add(1);
                let cell = self.by_cause.entry(cause).or_default();
                cell.1 = cell.1.saturating_add(1);
            }
            None => {
                self.taken_missing = self.taken_missing.saturating_sub(1);
                if let Some(cell) = self.by_cause.get_mut(&cause) {
                    cell.1 = cell.1.saturating_sub(1);
                    if cell.0 == 0 && cell.1 == 0 {
                        self.by_cause.remove(&cause);
                    }
                }
            }
        }
    }
}

pub struct AirLosses {
    shown: Shown<u32>,
    causes: Vec<u32>,
    extra_causes: BTreeMap<u32, u32>,
    raw_rows: HashMap<(u32, u32, u32, u32), RawEntry>,
    by_holder: HashMap<(u32, u32), HolderTotals>,
    fields: [usize; 4],
    seen_holders: u64,
    unattributed_flags: (bool, bool),
    stale: bool,
    refused: bool,
    series: SeriesOut,
}

impl Default for AirLosses {
    fn default() -> Self {
        Self::new()
    }
}

impl AirLosses {
    pub fn new() -> Self {
        let causes = PROVED_CAUSES.to_vec();
        Self {
            shown: Shown::new(build_columns(&causes)),
            causes,
            extra_causes: BTreeMap::new(),
            raw_rows: HashMap::new(),
            by_holder: HashMap::new(),
            fields: FIELDS.map(|f| fold::column(TableId::AirLossTotals, f)),
            seen_holders: u64::MAX,
            unattributed_flags: (false, false),
            stale: true,
            refused: false,
            series: SeriesOut::new(ABSENT),
        }
    }

    fn read_entry(&self, input: &In<'_>, slot: u32) -> RawEntry {
        let dealt = input.number(self.fields[0], slot).zip(input.number(self.fields[1], slot)).map(|(a, b)| i128::from(a) + i128::from(b));
        let taken = input.number(self.fields[2], slot).zip(input.number(self.fields[3], slot)).map(|(a, b)| i128::from(a) + i128::from(b));
        RawEntry { dealt, taken }
    }

    fn bump_extra_cause(&mut self, cause: u32, up: bool) {
        if cause_name(cause).is_some() {
            return;
        }
        if up {
            *self.extra_causes.entry(cause).or_default() += 1;
        } else if let Some(count) = self.extra_causes.get_mut(&cause) {
            *count -= 1;
            if *count == 0 {
                self.extra_causes.remove(&cause);
            }
        }
    }

    fn insert_raw(&mut self, key: (u32, u32, u32, u32), entry: RawEntry) -> bool {
        let (slot, id, _, cause) = key;
        if let Some(old) = self.raw_rows.insert(key, entry) {
            if old == entry {
                return false;
            }
            if let Some(holder) = self.by_holder.get_mut(&(slot, id)) {
                holder.apply(cause, old, -1);
            }
        } else {
            self.bump_extra_cause(cause, true);
        }
        self.by_holder.entry((slot, id)).or_default().apply(cause, entry, 1);
        true
    }

    fn remove_raw(&mut self, key: (u32, u32, u32, u32)) -> bool {
        let Some(old) = self.raw_rows.remove(&key) else {
            return false;
        };
        let (slot, id, _, cause) = key;
        self.bump_extra_cause(cause, false);
        if let Some(holder) = self.by_holder.get_mut(&(slot, id)) {
            holder.apply(cause, old, -1);
            if holder.row_count == 0 {
                self.by_holder.remove(&(slot, id));
            }
        }
        true
    }

    fn active_totals(&self, holders: &Holders, slot: u32) -> Option<&HolderTotals> {
        holders.holding().ids_of_slot(slot).find_map(|id| self.by_holder.get(&(slot, id)))
    }

    fn unattributed_state(&self) -> (bool, bool) {
        let mut taken = false;
        let mut dealt = false;
        for (&(slot, _), totals) in &self.by_holder {
            if slot == AirLossTotalRow::NONE {
                taken |= totals.taken_missing > 0 || totals.taken_sum != 0;
                dealt |= totals.dealt_missing > 0 || totals.dealt_sum != 0;
            }
        }
        (taken, dealt)
    }

    fn desired_causes(&self) -> Vec<u32> {
        let mut causes = PROVED_CAUSES.to_vec();
        for &cause in self.extra_causes.keys() {
            causes.push(cause);
        }
        causes
    }

    fn emit_row(&mut self, slot: u32, holders: &Holders, unattributed: (bool, bool)) {
        let (Some(totals), Some(country)) = (self.active_totals(holders, slot), holders.country(slot)) else {
            self.shown.remove(slot);
            return;
        };
        let mut cells = Vec::with_capacity(6 + self.causes.len());
        cells.extend(country.cells.iter().cloned());
        cells.push(Cell::Value(fixed5(totals.taken_sum, totals.taken_missing, unattributed.0)));
        cells.push(Cell::Value(fixed5(totals.dealt_sum, totals.dealt_missing, unattributed.1)));
        for &cause in &self.causes {
            let (sum, missing) = totals.by_cause.get(&cause).copied().unwrap_or((0, 0));
            cells.push(Cell::Value(fixed5(sum, missing, unattributed.0)));
        }
        self.shown.set(slot, country.key.clone(), cells);
    }

    fn emit_series_slot(&mut self, slot: u32, holders: &Holders, unattributed: (bool, bool)) {
        let taken_key = part_key(u64::from(slot), TAKEN_PART);
        let dealt_key = part_key(u64::from(slot), DEALT_PART);
        let readings = self.shown.has(slot).then(|| self.active_totals(holders, slot)).flatten().map(|totals| {
            (
                series_reading(totals.taken_sum, totals.taken_missing, unattributed.0),
                series_reading(totals.dealt_sum, totals.dealt_missing, unattributed.1),
            )
        });
        match readings {
            Some((taken, dealt)) => {
                self.series.set(taken_key, taken);
                self.series.set(dealt_key, dealt);
            }
            None => {
                self.series.gone(taken_key);
                self.series.gone(dealt_key);
            }
        }
    }

    fn emit_series(&mut self, holders: &Holders, all: bool, touched: &[u32], unattributed: (bool, bool)) {
        if self.series.lit() || all {
            let shown: BTreeSet<u32> = self.shown.ids().chain(touched.iter().copied()).filter(|&slot| self.shown.has(slot)).collect();
            let live: BTreeSet<u64> = shown
                .iter()
                .flat_map(|&slot| [part_key(u64::from(slot), TAKEN_PART), part_key(u64::from(slot), DEALT_PART)])
                .collect();
            let gone: Vec<u64> = self.series.keys().filter(|key| !live.contains(key)).collect();
            for key in gone {
                self.series.gone(key);
            }
            for slot in shown {
                self.emit_series_slot(slot, holders, unattributed);
            }
            return;
        }
        for &slot in touched {
            self.emit_series_slot(slot, holders, unattributed);
        }
    }

    fn unplaced(&self, holders: &Holders, unattributed: (bool, bool)) -> Population {
        let holding = holders.holding();
        let mut count = 0_u32;
        for &(slot, id) in self.by_holder.keys() {
            if slot == AirLossTotalRow::NONE {
                continue;
            }
            let matched = holding.held(slot) && holding.ids_of_slot(slot).any(|held_id| held_id == id);
            if !matched {
                count = count.saturating_add(1);
            }
        }
        let refused = if unattributed.0 || unattributed.1 {
            Some(reason(UNATTRIBUTED))
        } else if count > 0 {
            Some(reason(UNPLACED_WHY))
        } else {
            holding.unresolved().map(|why| reason(&why))
        };
        Population { refused, unplaced: count, breakdown: None }
    }
}

impl Fold for AirLosses {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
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
            self.extra_causes.clear();
            self.stale = true;
        } else if table.whole || self.stale {
            self.raw_rows.clear();
            self.by_holder.clear();
            self.extra_causes.clear();
            for (row_slot, raw_key) in table.rows() {
                let key = decode_key(raw_key);
                let entry = self.read_entry(&table, row_slot);
                self.insert_raw(key, entry);
            }
            self.stale = false;
            all = true;
        } else {
            for &(_, raw_key) in table.deleted() {
                let key = decode_key(raw_key);
                if self.remove_raw(key) && key.0 != AirLossTotalRow::NONE {
                    touched.insert(key.0);
                }
            }
            for (row_slot, raw_key) in table.touched() {
                let key = decode_key(raw_key);
                let entry = self.read_entry(&table, row_slot);
                if self.insert_raw(key, entry) && key.0 != AirLossTotalRow::NONE {
                    touched.insert(key.0);
                }
            }
        }

        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!table.complete()).then(|| format!("Air losses are not known at this hour: {}", table.refusal(TableId::AirLossTotals))));
        if let Some(why) = why {
            let dark: Arc<str> = if table.complete() { Arc::from(why.as_str()) } else { Arc::from(table.refusal(TableId::AirLossTotals)) };
            self.series.dark(Dark::Blind(dark));
            if !self.refused || table.moved || holders_in.moved {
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

        let next_causes = self.desired_causes();
        if next_causes != self.causes {
            self.causes = next_causes;
            self.shown.reset(build_columns(&self.causes));
            all = true;
        }

        let unattributed = self.unattributed_state();
        if unattributed != self.unattributed_flags {
            self.unattributed_flags = unattributed;
            all = true;
        }

        if all {
            touched.extend(self.shown.ids());
            touched.extend(self.by_holder.keys().filter_map(|&(slot, _)| (slot != AirLossTotalRow::NONE).then_some(slot)));
        }
        touched.extend(rekeyed);
        let touched: Vec<u32> = touched.into_iter().collect();

        if !touched.is_empty() || holders_moved || all || self.series.lit() {
            for &slot in &touched {
                self.emit_row(slot, held, unattributed);
            }
            self.emit_series(held, all, &touched, unattributed);
            let population = self.unplaced(held, unattributed);
            self.shown.populate(population);
        }
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        let mut series = std::mem::replace(&mut self.series, SeriesOut::new(ABSENT));
        self.gap(why);
        series.begin(hour);
        series.dark(Dark::Gap(Arc::from(why)));
        self.series = series;
    }

    fn series(&mut self) -> Option<&mut SeriesOut> {
        Some(&mut self.series)
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = AirLosses::new();
        shown.clear();
        shown.reset(build_columns(&PROVED_CAUSES));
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
}
