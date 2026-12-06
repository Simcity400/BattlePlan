use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Holding, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::{ProducedValueRow, TableId, TerritoryTotalRow};
use widget_core::model::{Cell, Column};
use widget_core::{Fixed, Format, Value};

pub const MANPOWER: ColumnSpec = ColumnSpec::new("manpower", CellKind::Value, "Manpower in the field, attributed to each division's owner").label("Fielded Manpower").unit("Manpower");
pub const STATES: ColumnSpec = ColumnSpec::new("states", CellKind::Value, "States the country owns").label("States").unit("States");
pub const PLANES: ColumnSpec = ColumnSpec::new("planes", CellKind::Value, "Aircraft on the country's roster").label("Aircraft").unit("Planes");
pub const SHIPS: ColumnSpec = ColumnSpec::new("ships", CellKind::Value, "Ships on the country's roster").label("Ships").unit("Ships");
pub const PRODUCED: ColumnSpec = ColumnSpec::new(
    "produced",
    CellKind::Value,
    "Equipment units produced since the recording began, refits excluded (ProducedValues.units_without_refits on the country's WHOLE row, summed over the ids its slot holds)",
)
.label("Equipment Produced")
.unit("Units");
pub const POLITICAL_POWER: ColumnSpec = ColumnSpec::new("political-power", CellKind::Value, "The country's political power in points; the recording holds hundred-thousandths of a point").label("Political Power").unit("Points").decimals(5);
pub const COMMAND_POWER: ColumnSpec = ColumnSpec::new("command-power", CellKind::Value, "The country's command power in points; the recording holds hundred-thousandths of a point").label("Command Power").unit("Points").decimals(5);
pub const STABILITY: ColumnSpec = ColumnSpec::new("stability", CellKind::Value, "The country's stability in percent; the recording holds thousandths of a percent").label("Stability").unit("%").decimals(3);
pub const WAR_SUPPORT: ColumnSpec = ColumnSpec::new("war-support", CellKind::Value, "The country's war support in percent; the recording holds thousandths of a percent").label("War Support").unit("%").decimals(3);
pub const NUKES: ColumnSpec = ColumnSpec::new("nukes", CellKind::Value, "Nuclear weapons the country holds").label("Nukes").unit("Nukes");

pub const MEASURES: [ColumnSpec; 10] = [MANPOWER, STATES, PLANES, SHIPS, PRODUCED, POLITICAL_POWER, COMMAND_POWER, STABILITY, WAR_SUPPORT, NUKES];

pub static SCOREBOARD: Descriptor = Descriptor {
    name: "wars.scoreboard",
    version: 2,
    title: "Scoreboard measures by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot a country holds that ArmyTotals, TerritoryTotals, AirForceTotals or NavyTotals has a row for at the hour, each keyed by the holder slot",
    columns: &[NAME, PAINT, ART, TAG, MANPOWER, STATES, PLANES, SHIPS, PRODUCED, POLITICAL_POWER, COMMAND_POWER, STABILITY, WAR_SUPPORT, NUKES],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while who holds each tag is not known, or while none of ArmyTotals, TerritoryTotals, AirForceTotals and NavyTotals is complete; a table not complete at the hour makes its columns not recorded with that table's reason in every row; a count the recording does not hold is not recorded; a country with no row in a table has that cell empty (absent), never zero; ProducedValues, Countries, CountryStability and CountryNukeTotals are keyed by country id and read through the ids the row's slot holds; the recording's whole-world territory row is not a country and is never shown",
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    Slot,
    Id,
    Whole,
}

struct Source {
    input: usize,
    table: TableId,
    field: &'static str,
    missing: &'static str,
    by: By,
    decimals: u8,
}

const fn source(input: usize, table: TableId, field: &'static str, missing: &'static str, by: By, decimals: u8) -> Source {
    Source { input, table, field, missing, by, decimals }
}

const LISTING: usize = 4;

static SOURCES: [Source; 10] = [
    source(2, TableId::ArmyTotals, "owner_manpower", "The fielded manpower was not recorded at this hour", By::Slot, 0),
    source(3, TableId::TerritoryTotals, "owned_states", "The count of states owned was not recorded at this hour", By::Slot, 0),
    source(4, TableId::AirForceTotals, "roster_planes", "The count of aircraft was not recorded at this hour", By::Slot, 0),
    source(5, TableId::NavyTotals, "roster_ships", "The count of ships was not recorded at this hour", By::Slot, 0),
    source(6, TableId::ProducedValues, "units_without_refits", "The count of equipment produced was not recorded at this hour", By::Whole, 0),
    source(7, TableId::Countries, "political_power_raw", "Political power was not recorded at this hour", By::Id, 5),
    source(7, TableId::Countries, "command_power_raw", "Command power was not recorded at this hour", By::Id, 5),
    source(8, TableId::CountryStability, "stability", "Stability was not recorded at this hour", By::Id, 3),
    source(8, TableId::CountryStability, "war_support", "War support was not recorded at this hour", By::Id, 3),
    source(9, TableId::CountryNukeTotals, "total", "The nuclear weapon count was not recorded at this hour", By::Id, 0),
];

const UNSCALED: &str = "The recorded figure does not fit a number the table can show";

pub static DATASET: Dataset = Dataset {
    descriptor: &SCOREBOARD,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::ArmyTotals, columns: &["owner_manpower"], keyed: false },
        Input { table: TableId::TerritoryTotals, columns: &["owned_states"], keyed: false },
        Input { table: TableId::AirForceTotals, columns: &["roster_planes"], keyed: false },
        Input { table: TableId::NavyTotals, columns: &["roster_ships"], keyed: false },
        Input { table: TableId::ProducedValues, columns: &["units_without_refits"], keyed: false },
        Input { table: TableId::Countries, columns: &["political_power_raw", "command_power_raw"], keyed: false },
        Input { table: TableId::CountryStability, columns: &["stability", "war_support"], keyed: false },
        Input { table: TableId::CountryNukeTotals, columns: &["total"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Scoreboard::default(), facts, DATASET.inputs),
};

pub fn format(column: &ColumnSpec) -> Format {
    match (column.decimals, column.unit) {
        (0, _) => Format::Integer,
        (_, Some("%")) => Format::RecordedPercent,
        _ => Format::Decimal1,
    }
}

pub fn table_columns() -> Vec<Column> {
    let mut columns: Vec<Column> = [NAME, PAINT, ART, TAG].iter().map(|c| Column::new(c.key, c.label)).collect();
    columns.extend(MEASURES.iter().map(|c| Column::new(c.key, c.label).format(format(c))));
    columns
}

struct Measure {
    source: &'static Source,
    column: usize,
    values: HashMap<u32, Option<i64>>,
    refusal: Option<String>,
}

impl Measure {
    fn new(source: &'static Source) -> Self {
        Self { source, column: fold::column(source.table, source.field), values: HashMap::new(), refusal: None }
    }

    fn owner(&self, key: u128) -> Option<u32> {
        match self.source.by {
            By::Slot => {
                let slot = u32::try_from(key).ok()?;
                (!(self.source.table == TableId::TerritoryTotals && slot == TerritoryTotalRow::WORLD)).then_some(slot)
            }
            By::Id => Some(key as u32),
            By::Whole => {
                let (country, archetype) = ((key >> 32) as u32, key as u32);
                (country != ProducedValueRow::CLOCK && archetype == ProducedValueRow::WHOLE).then_some(country)
            }
        }
    }

    fn mark(&self, owner: u32, holding: &Holding, dirty: &mut BTreeSet<u32>) {
        match self.source.by {
            By::Slot => {
                dirty.insert(owner);
            }
            By::Id | By::Whole => dirty.extend(holding.slots_of_id(owner)),
        }
    }

    fn mark_all(&self, holding: &Holding, dirty: &mut BTreeSet<u32>) {
        for &owner in self.values.keys() {
            self.mark(owner, holding, dirty);
        }
    }

    fn update(&mut self, input: &In<'_>, recovering: bool, holding: &Holding, dirty: &mut BTreeSet<u32>) -> bool {
        if !input.complete() {
            let why = input.refusal(self.source.table);
            let flipped = self.refusal.as_deref() != Some(why.as_str());
            if flipped {
                self.mark_all(holding, dirty);
                self.values.clear();
                self.refusal = Some(why);
            }
            return flipped;
        }
        if input.whole || input.moved || recovering || self.refusal.is_some() {
            self.mark_all(holding, dirty);
            self.values.clear();
            self.refusal = None;
            for (slot, key) in input.rows() {
                if let Some(owner) = self.owner(key) {
                    self.values.insert(owner, input.number(self.column, slot));
                    self.mark(owner, holding, dirty);
                }
            }
            return true;
        }
        if input.quiet() {
            return false;
        }
        for &(_, key) in input.deleted() {
            if let Some(owner) = self.owner(key) {
                self.values.remove(&owner);
                self.mark(owner, holding, dirty);
            }
        }
        for (slot, key) in input.touched() {
            if let Some(owner) = self.owner(key) {
                let value = input.number(self.column, slot);
                if self.values.insert(owner, value) != Some(value) {
                    self.mark(owner, holding, dirty);
                }
            }
        }
        false
    }

    fn held(&self, slot: u32, holding: &Holding) -> Option<Option<i64>> {
        match self.source.by {
            By::Slot => self.values.get(&slot).copied(),
            By::Id => holding.ids_of_slot(slot).find_map(|id| self.values.get(&id).copied()),
            By::Whole => {
                let mut sum: Option<i128> = None;
                for id in holding.ids_of_slot(slot) {
                    match self.values.get(&id) {
                        Some(Some(v)) => sum = Some(sum.unwrap_or(0) + i128::from(*v)),
                        Some(None) => return Some(None),
                        None => {}
                    }
                }
                sum.map(|total| i64::try_from(total).ok())
            }
        }
    }

    fn lists(&self, slot: u32) -> bool {
        self.source.by == By::Slot && self.values.contains_key(&slot)
    }

    fn cell(&self, slot: u32, holding: &Holding) -> Cell {
        if let Some(why) = &self.refusal {
            return Cell::Value(Value::NotRecorded(reason(why)));
        }
        Cell::Value(match self.held(slot, holding) {
            None => return Cell::Empty,
            Some(None) => Value::NotRecorded(reason(self.source.missing)),
            Some(Some(raw)) => Fixed::new(i128::from(raw), self.source.decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        })
    }
}

fn measures() -> [Measure; 10] {
    let mut sources = SOURCES.iter();
    std::array::from_fn(|_| Measure::new(sources.next().expect("one source a measure")))
}

pub struct Scoreboard {
    shown: Shown<u32>,
    measures: [Measure; 10],
    refused: Option<String>,
    seen: u64,
}

impl Default for Scoreboard {
    fn default() -> Self {
        Self { shown: Shown::new(table_columns()), measures: measures(), refused: None, seen: u64::MAX }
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
        let listed = self.measures.iter().any(|m| m.lists(slot));
        let (true, Some(country)) = (listed, holders.country(slot)) else {
            self.shown.remove(slot);
            return;
        };
        let holding = holders.holding();
        let mut cells = Vec::with_capacity(4 + MEASURES.len());
        cells.extend(country.cells.iter().cloned());
        cells.extend(self.measures.iter().map(|m| m.cell(slot, holding)));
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
        for measure in &mut self.measures {
            all |= measure.update(&at.input(measure.source.input), recovering, holding, &mut dirty);
        }
        let listing = &self.measures[..LISTING];
        let why = holding.refused().map(str::to_owned).or_else(|| {
            listing.iter().all(|m| m.refusal.is_some()).then(|| {
                let reasons: Vec<&str> = listing.iter().filter_map(|m| m.refusal.as_deref()).collect();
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
                measure.mark_all(holding, &mut dirty);
            }
            self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
        }
        dirty.extend(held.changed().iter().copied());
        for slot in dirty {
            self.row(slot, held);
        }
    }

    fn gap(&mut self, why: &str) {
        self.measures = measures();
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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
