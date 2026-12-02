use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column};
use widget_core::{Bound, Fixed, Format, Value};

pub const TAKEN: ColumnSpec = ColumnSpec::new(
    "taken",
    CellKind::Value,
    "Personnel casualties the country took from attackers the game recorded, land, naval and air, summed over every war relation it has been in",
)
.label("Casualties taken")
.unit("casualties");

pub const DEALT: ColumnSpec = ColumnSpec::new(
    "dealt",
    CellKind::Value,
    "Personnel casualties the country inflicted on its enemies, land, naval and air, summed over every war relation it has been in",
)
.label("Casualties dealt")
.unit("casualties");

pub const UNKNOWN: ColumnSpec = ColumnSpec::new("unknown", CellKind::Value, "Personnel casualties the country took with no recorded attacker").label("Casualties from unknown attackers").unit("casualties");

pub const TOTAL: ColumnSpec = ColumnSpec::new("total", CellKind::Value, "Casualties dealt and taken together").label("Casualties dealt and taken").unit("casualties");

pub static CASUALTY_TOTALS: Descriptor = Descriptor {
    name: "wars.casualty-totals",
    version: 1,
    title: "Casualties by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot whose current country holds a casualty total, read from the row of CasualtyTotals keyed by that country's slot and id",
    columns: &[NAME, PAINT, ART, TAG, TAKEN, DEALT, UNKNOWN, TOTAL],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while who holds each tag or CasualtyTotals is not complete; a total the recording could not sum is not recorded; a country part of whose war history fell in a recording gap shows its totals as at-least lower bounds; a country with no casualty total (never at war) is absent, never zero; the totals of a country that no longer holds its slot are not shown",
};

pub const FIELDS: [&str; 4] = ["dealt", "taken", "unknown", "partial"];

pub static DATASET: Dataset = Dataset {
    descriptor: &CASUALTY_TOTALS,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::CasualtyTotals, columns: &FIELDS, keyed: false }],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(CasualtyTotals::default(), facts, DATASET.inputs),
};

pub const PARTIAL: &str = "Part of this country's war history fell in a recording gap, so its casualties may be higher than shown";
pub const NOT_SUMMED: &str = "The recording could not sum this country's casualties at this hour";
pub const UNKNOWN_NOT_RECORDED: &str = "Casualties from unknown attackers could not be told apart from the war relations' counters at this hour";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Raw {
    pub dealt: Option<i64>,
    pub taken: Option<i64>,
    pub unknown: Option<i64>,
    pub partial: bool,
}

pub fn identity(key: u128) -> (u32, u32) {
    ((key >> 32) as u32, key as u32)
}

pub fn casualties(value: Option<i128>, partial: bool, missing: &str) -> Cell {
    Cell::Value(match value {
        None => Value::NotRecorded(reason(missing)),
        Some(v) if partial => Value::partial(Fixed::integer(v), reason(PARTIAL), Bound::AtLeast),
        Some(v) => Value::known(Fixed::integer(v)),
    })
}

#[derive(Default)]
pub struct Totals {
    columns: Option<[usize; 4]>,
    by_slot: HashMap<u32, BTreeMap<u32, Raw>>,
}

impl Totals {
    fn columns(&mut self) -> [usize; 4] {
        *self.columns.get_or_insert_with(|| FIELDS.map(|f| fold::column(TableId::CasualtyTotals, f)))
    }

    fn read(&mut self, input: &In<'_>, slot: u32) -> Raw {
        let [dealt, taken, unknown, partial] = self.columns();
        Raw {
            dealt: input.number(dealt, slot),
            taken: input.number(taken, slot),
            unknown: input.number(unknown, slot),
            partial: input.number(partial, slot).is_some_and(|p| p != 0),
        }
    }

    pub fn clear(&mut self) {
        self.by_slot.clear();
    }

    pub fn update(&mut self, input: &In<'_>, reload: bool) -> BTreeSet<u32> {
        let mut dirty = BTreeSet::new();
        if reload {
            dirty.extend(self.by_slot.keys().copied());
            self.by_slot.clear();
            for (slot, key) in input.rows() {
                let raw = self.read(input, slot);
                let (holder, id) = identity(key);
                self.by_slot.entry(holder).or_default().insert(id, raw);
                dirty.insert(holder);
            }
            return dirty;
        }
        if input.quiet() {
            return dirty;
        }
        for &(_, key) in input.deleted() {
            let (holder, id) = identity(key);
            if let Some(ids) = self.by_slot.get_mut(&holder) {
                ids.remove(&id);
                if ids.is_empty() {
                    self.by_slot.remove(&holder);
                }
            }
            dirty.insert(holder);
        }
        for (slot, key) in input.touched() {
            let raw = self.read(input, slot);
            let (holder, id) = identity(key);
            if self.by_slot.entry(holder).or_default().insert(id, raw) != Some(raw) {
                dirty.insert(holder);
            }
        }
        dirty
    }

    pub fn current(&self, holders: &Holders, slot: u32) -> Option<&Raw> {
        let ids = self.by_slot.get(&slot)?;
        holders.holding().ids_of_slot(slot).find_map(|id| ids.get(&id))
    }

    pub fn partial(&self, (slot, id): (u32, u32)) -> bool {
        self.by_slot.get(&slot).and_then(|ids| ids.get(&id)).is_some_and(|raw| raw.partial)
    }

    pub fn slots(&self) -> impl Iterator<Item = u32> + '_ {
        self.by_slot.keys().copied()
    }
}

pub fn total(raw: &Raw) -> Option<i128> {
    Some(i128::from(raw.dealt?) + i128::from(raw.taken?))
}

pub fn table_columns() -> Vec<Column> {
    let mut columns: Vec<Column> = [NAME, PAINT, ART, TAG].iter().map(|c| Column::new(c.key, c.label)).collect();
    columns.extend([TAKEN, DEALT, UNKNOWN, TOTAL].iter().map(|c| Column::new(c.key, c.label).format(Format::Integer)));
    columns
}

pub struct CasualtyTotals {
    shown: Shown<u32>,
    totals: Totals,
    refused: Option<String>,
    seen: u64,
}

impl Default for CasualtyTotals {
    fn default() -> Self {
        Self { shown: Shown::new(table_columns()), totals: Totals::default(), refused: None, seen: u64::MAX }
    }
}

impl CasualtyTotals {
    fn refuse(&mut self, why: String) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }

    fn row(&mut self, slot: u32, holders: &Holders) {
        let (Some(country), Some(raw)) = (holders.country(slot), self.totals.current(holders, slot)) else {
            self.shown.remove(slot);
            return;
        };
        let mut cells = Vec::with_capacity(8);
        cells.extend(country.cells.iter().cloned());
        cells.push(casualties(raw.taken.map(i128::from), raw.partial, NOT_SUMMED));
        cells.push(casualties(raw.dealt.map(i128::from), raw.partial, NOT_SUMMED));
        cells.push(casualties(raw.unknown.map(i128::from), false, UNKNOWN_NOT_RECORDED));
        cells.push(casualties(total(raw), raw.partial, NOT_SUMMED));
        let key = country.key.clone();
        self.shown.set(slot, key, cells);
    }
}

impl Fold for CasualtyTotals {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let input = at.input(2);
        let recovering = self.refused.is_some();
        let reload = input.whole || input.moved || recovering;
        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!input.complete()).then(|| format!("Casualties are not known at this hour: {}", input.refusal(TableId::CasualtyTotals))));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        let mut dirty = self.totals.update(&input, reload);
        let all = reload || held.whole() || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if recovering {
            self.shown.refuse(None);
            self.refused = None;
        }
        if all {
            dirty.extend(self.shown.ids());
            dirty.extend(self.totals.slots());
        }
        dirty.extend(held.changed().iter().copied());
        for slot in dirty {
            self.row(slot, held);
        }
        if all || recovering {
            self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
        }
    }

    fn gap(&mut self, why: &str) {
        self.totals.clear();
        self.seen = u64::MAX;
        self.refused = None;
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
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
