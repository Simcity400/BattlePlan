use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::{TableId, TerritoryTotalRow};
use widget_core::model::{Cell, Column};
use widget_core::{Format, Value};

pub const MANPOWER: ColumnSpec = ColumnSpec::new("manpower", CellKind::Value, "Manpower in the field, attributed to each division's owner").label("Fielded manpower").unit("people");
pub const STATES: ColumnSpec = ColumnSpec::new("states", CellKind::Value, "States the country owns").label("States").unit("states");
pub const PLANES: ColumnSpec = ColumnSpec::new("planes", CellKind::Value, "Aircraft on the country's roster").label("Aircraft").unit("planes");
pub const SHIPS: ColumnSpec = ColumnSpec::new("ships", CellKind::Value, "Ships on the country's roster").label("Ships").unit("ships");

pub static SCOREBOARD: Descriptor = Descriptor {
    name: "wars.scoreboard",
    version: 1,
    title: "Scoreboard measures by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot a country holds that ArmyTotals, TerritoryTotals, AirForceTotals or NavyTotals has a row for at the hour, each keyed by the holder slot",
    columns: &[NAME, PAINT, ART, TAG, MANPOWER, STATES, PLANES, SHIPS],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while who holds each tag is not known, or while none of the four tables is complete; a table not complete at the hour makes its column not recorded with that table's reason in every row; a count the recording does not hold is not recorded; a country with no row in a table has that cell empty (absent), never zero; the recording's whole-world territory row is not a country and is never shown",
};

const SOURCES: [(TableId, &str, &str); 4] = [
    (TableId::ArmyTotals, "owner_manpower", "The fielded manpower was not recorded at this hour"),
    (TableId::TerritoryTotals, "owned_states", "The count of states owned was not recorded at this hour"),
    (TableId::AirForceTotals, "roster_planes", "The count of aircraft was not recorded at this hour"),
    (TableId::NavyTotals, "roster_ships", "The count of ships was not recorded at this hour"),
];

pub static DATASET: Dataset = Dataset {
    descriptor: &SCOREBOARD,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::ArmyTotals, columns: &["owner_manpower"], keyed: false },
        Input { table: TableId::TerritoryTotals, columns: &["owned_states"], keyed: false },
        Input { table: TableId::AirForceTotals, columns: &["roster_planes"], keyed: false },
        Input { table: TableId::NavyTotals, columns: &["roster_ships"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Scoreboard::default(), facts, DATASET.inputs),
};

pub fn table_columns() -> Vec<Column> {
    let mut columns: Vec<Column> = [NAME, PAINT, ART, TAG].iter().map(|c| Column::new(c.key, c.label)).collect();
    columns.extend([MANPOWER, STATES, PLANES, SHIPS].iter().map(|c| Column::new(c.key, c.label).format(Format::Integer)));
    columns
}

struct Measure {
    table: TableId,
    column: usize,
    missing: &'static str,
    values: HashMap<u32, Option<i64>>,
    refusal: Option<String>,
}

impl Measure {
    fn new((table, field, missing): (TableId, &'static str, &'static str)) -> Self {
        Self { table, column: fold::column(table, field), missing, values: HashMap::new(), refusal: None }
    }

    fn country(&self, key: u128) -> Option<u32> {
        let slot = u32::try_from(key).ok()?;
        (!(self.table == TableId::TerritoryTotals && slot == TerritoryTotalRow::WORLD)).then_some(slot)
    }

    fn update(&mut self, input: &In<'_>, recovering: bool, dirty: &mut BTreeSet<u32>) -> bool {
        if !input.complete() {
            let why = input.refusal(self.table);
            let flipped = self.refusal.as_deref() != Some(why.as_str());
            if flipped {
                dirty.extend(self.values.keys().copied());
                self.values.clear();
                self.refusal = Some(why);
            }
            return flipped;
        }
        if input.whole || input.moved || recovering || self.refusal.is_some() {
            dirty.extend(self.values.keys().copied());
            self.values.clear();
            self.refusal = None;
            for (slot, key) in input.rows() {
                if let Some(country) = self.country(key) {
                    self.values.insert(country, input.number(self.column, slot));
                    dirty.insert(country);
                }
            }
            return true;
        }
        if input.quiet() {
            return false;
        }
        for &(_, key) in input.deleted() {
            if let Some(country) = self.country(key) {
                self.values.remove(&country);
                dirty.insert(country);
            }
        }
        for (slot, key) in input.touched() {
            if let Some(country) = self.country(key) {
                let value = input.number(self.column, slot);
                if self.values.insert(country, value) != Some(value) {
                    dirty.insert(country);
                }
            }
        }
        false
    }

    fn cell(&self, slot: u32) -> Cell {
        if let Some(why) = &self.refusal {
            return Cell::Value(Value::NotRecorded(reason(why)));
        }
        match self.values.get(&slot) {
            Some(value) => count(*value, Some(self.missing), None),
            None => Cell::Empty,
        }
    }
}

pub struct Scoreboard {
    shown: Shown<u32>,
    measures: [Measure; 4],
    refused: Option<String>,
    seen: u64,
}

impl Default for Scoreboard {
    fn default() -> Self {
        Self { shown: Shown::new(table_columns()), measures: SOURCES.map(Measure::new), refused: None, seen: u64::MAX }
    }
}

impl Scoreboard {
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
        let listed = self.measures.iter().any(|m| m.values.contains_key(&slot));
        let (true, Some(country)) = (listed, holders.country(slot)) else {
            self.shown.remove(slot);
            return;
        };
        let mut cells = Vec::with_capacity(8);
        cells.extend(country.cells.iter().cloned());
        cells.extend(self.measures.iter().map(|m| m.cell(slot)));
        let key = country.key.clone();
        self.shown.set(slot, key, cells);
    }
}

impl Fold for Scoreboard {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let recovering = self.refused.is_some();
        let mut dirty: BTreeSet<u32> = BTreeSet::new();
        let mut all = false;
        for (at_input, measure) in (2..).zip(self.measures.iter_mut()) {
            all |= measure.update(&at.input(at_input), recovering, &mut dirty);
        }
        let why = holding.refused().map(str::to_owned).or_else(|| {
            self.measures.iter().all(|m| m.refusal.is_some()).then(|| {
                let reasons: Vec<&str> = self.measures.iter().filter_map(|m| m.refusal.as_deref()).collect();
                format!("No scoreboard measure is known at this hour: {}", reasons.join("; "))
            })
        });
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        all |= recovering || held.whole() || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if recovering {
            self.shown.refuse(None);
            self.refused = None;
        }
        if all {
            dirty.extend(self.shown.ids());
            for measure in &self.measures {
                dirty.extend(measure.values.keys().copied());
            }
            self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
        }
        dirty.extend(held.changed().iter().copied());
        for slot in dirty {
            self.row(slot, held);
        }
    }

    fn gap(&mut self, why: &str) {
        self.measures = SOURCES.map(Measure::new);
        self.seen = u64::MAX;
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
