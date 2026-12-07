use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::categories;
use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Scripted, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Bound, Fixed, Format, TextValue, Value};

use crate::designs::{DESIGN_ART, DESIGN_NAME, EQUIPMENT, equipment_type};
use crate::organisations::{OrgColumns, lookup_organisation, stirred};

pub const ACTIVE: ColumnSpec = ColumnSpec::new("active", CellKind::Value, "Factories assigned to this production line (ProductionLines.active_factories)").label("Factories");
pub const MAX: ColumnSpec = ColumnSpec::new("max", CellKind::Value, "Maximum factories assignable to this production line (ProductionLines.max_factories)").label("Max Factories");
pub const REQUESTED: ColumnSpec = ColumnSpec::new("requested", CellKind::Value, "Factories requested for this production line (ProductionLines.requested_factories)").label("Requested");
pub const EFFICIENCY: ColumnSpec = ColumnSpec::new("efficiency", CellKind::Value, "Production efficiency rounded to whole percent ((efficiency_raw + 16384) >> 15)").label("Efficiency").unit("%");
pub const OUTPUT: ColumnSpec = ColumnSpec::new("output", CellKind::Value, "Weekly output in units (speed_raw * 700,000 / cost_raw, five decimals)").label("Output / Week").decimals(5);
pub const PRODUCED: ColumnSpec = ColumnSpec::new("produced", CellKind::Value, "Units delivered by active runs of this line (ProductionLineOutput.units)").label("Produced");
pub const PRIORITY: ColumnSpec = ColumnSpec::new("priority", CellKind::Value, "One-based queue priority (ProductionLines.priority + 1)").label("Priority");
pub const COST: ColumnSpec = ColumnSpec::new("cost", CellKind::Value, "Industrial capacity cost per unit in hundred-thousandths (ProductionLines.cost_raw)").label("IC").decimals(5).unit("IC");
pub const MIO: ColumnSpec = ColumnSpec::new("mio", CellKind::Text, "Assigned military industrial organisation name, or not applicable when none is assigned").label("MIO");
pub const MIO_ART: ColumnSpec = ColumnSpec::new("mio-art", CellKind::Art, "Assigned military industrial organisation sprite handle").label("MIO Icon");

const COLUMNS: [ColumnSpec; 17] = [DESIGN_NAME, DESIGN_ART, EQUIPMENT, categories::FACTORY, categories::CATEGORY, categories::CATEGORY_ART, categories::CATEGORY_KEY, ACTIVE, MAX, REQUESTED, EFFICIENCY, OUTPUT, PRODUCED, PRIORITY, COST, MIO, MIO_ART];

pub static LINES: Descriptor = Descriptor {
    name: "production.lines",
    version: 3,
    title: "Production lines",
    shape: Shape::Table,
    key: "Owner tag, holder slot and line handle (TAG#slot/handle); one row for every production line running for a country at the hour",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag, CountryLinks or ProductionLines is not complete. A line whose country has no recorded link or held tag is left out and counted in the population refusal. When ProductionLineOutput is incomplete, has no active rows for a line, or marks a row inexact, Produced is not recorded with that reason; when a line was not observed since creation, Produced is marked partial with the start date. Weekly output is not recorded when IC cost is not positive. Design names, icons and equipment types come from dataset::designs, LexicalTokens and the recording's localisation, as production.designs reads them; organisation names from IndustrialOrganisations",
};

const FIRST: usize = HOLDER_TABLES.len();
const DEFINITIONS: usize = FIRST;
const LEXICAL: usize = FIRST + 1;
const LINKS: usize = FIRST + 3;
const PROD_LINES: usize = FIRST + designs::INPUTS.len();
const LINE_OUTPUT: usize = PROD_LINES + 1;
const ORGS: usize = PROD_LINES + 2;

const LINE_FIELDS: [&str; 10] = [
    "country",
    "variant",
    "mio",
    "active_factories",
    "requested_factories",
    "cost_raw",
    "speed_raw",
    "priority",
    "max_factories",
    "efficiency_raw",
];
const OUTPUT_FIELDS: [&str; 5] = ["units", "since_hour", "observed_since_creation", "ended", "exact"];
const ORG_FIELDS: [&str; 4] = ["owner", "token", "name", "icon"];

const INPUTS: [Input; 17] = [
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
    Input { table: TableId::ProductionLines, columns: &LINE_FIELDS, keyed: false },
    Input { table: TableId::ProductionLineOutput, columns: &OUTPUT_FIELDS, keyed: false },
    Input { table: TableId::IndustrialOrganisations, columns: &ORG_FIELDS, keyed: true },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &LINES,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(ProductionLines::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), Arc::clone(&facts.scripted)), facts, DATASET.inputs),
};

const ACTIVE_MISSING: &str = "Active factories not recorded";
const MAX_MISSING: &str = "Maximum factories not recorded";
const REQUESTED_MISSING: &str = "Requested factories not recorded";
const EFFICIENCY_MISSING: &str = "Efficiency not recorded";
const COST_MISSING: &str = "IC cost not recorded";
const WEEKLY_MISSING: &str = "Weekly output not recorded";
const NON_POSITIVE_COST: &str = "IC cost is not positive, so weekly output is not defined";
const OUTPUT_ABSENT: &str = "Total output not recorded";
const OUTPUT_INEXACT: &str = "Inexact output history";
const PRIORITY_MISSING: &str = "Priority not recorded";
const NO_MIO: &str = "No MIO assigned";
const TOO_LARGE: &str = "The figure is too large to show";
const UNPLACED: &str = "Some production lines could not be placed on a country because no tag holds their country at this hour";

fn table_columns() -> Vec<Column> {
    COLUMNS
        .iter()
        .map(|spec| {
            let col = Column::new(spec.key, spec.label);
            match spec.key {
                "efficiency" => col.format(Format::WholePercent),
                "output" => col.format(Format::Decimal1),
                "cost" => col.format(Format::Amount),
                _ if spec.kind == CellKind::Value => col.format(Format::Integer),
                _ => col,
            }
        })
        .collect()
}

fn format_since(hour: i32) -> String {
    match game_model::calendar::game_date(hour) {
        Some(date) => format!("Counted since {:04}-{:02}-{:02}; earlier output was not recorded", date.year, date.month, date.day),
        None => format!("Counted since hour {hour}; earlier output was not recorded"),
    }
}

struct OutputSummary {
    units: i128,
    since_hour: i32,
    whole_life: bool,
    exact: bool,
}

struct LineColumns {
    country: usize,
    variant: usize,
    mio: usize,
    active: usize,
    requested: usize,
    cost: usize,
    speed: usize,
    priority: usize,
    max: usize,
    efficiency: usize,
    out_units: usize,
    out_since: usize,
    out_observed: usize,
    out_ended: usize,
    out_exact: usize,
    link: usize,
    literal: usize,
    equipment: usize,
}

impl LineColumns {
    fn new() -> Self {
        let c = fold::column;
        Self {
            country: c(TableId::ProductionLines, "country"),
            variant: c(TableId::ProductionLines, "variant"),
            mio: c(TableId::ProductionLines, "mio"),
            active: c(TableId::ProductionLines, "active_factories"),
            requested: c(TableId::ProductionLines, "requested_factories"),
            cost: c(TableId::ProductionLines, "cost_raw"),
            speed: c(TableId::ProductionLines, "speed_raw"),
            priority: c(TableId::ProductionLines, "priority"),
            max: c(TableId::ProductionLines, "max_factories"),
            efficiency: c(TableId::ProductionLines, "efficiency_raw"),
            out_units: c(TableId::ProductionLineOutput, "units"),
            out_since: c(TableId::ProductionLineOutput, "since_hour"),
            out_observed: c(TableId::ProductionLineOutput, "observed_since_creation"),
            out_ended: c(TableId::ProductionLineOutput, "ended"),
            out_exact: c(TableId::ProductionLineOutput, "exact"),
            link: c(TableId::CountryLinks, "canonical_slot"),
            literal: c(TableId::LexicalTokens, "literal"),
            equipment: c(TableId::VariantDefinitions, "equipment_token"),
        }
    }
}

pub struct ProductionLines {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    scripted: Arc<Scripted>,
    hour: i32,
    designs: Designs,
    cols: LineColumns,
    org_cols: OrgColumns,
    shown: Shown<(u32, u64)>,
    refused: bool,
}

impl ProductionLines {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>, scripted: Arc<Scripted>) -> Self {
        Self {
            scripted,
            hour: 0,
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            names,
            definitions,
            cols: LineColumns::new(),
            org_cols: OrgColumns::new(),
            shown: Shown::new(table_columns()),
            refused: true,
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.designs.forget();
        self.refused = true;
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (lines, output, orgs, links, lexical, definitions) = (at.input(PROD_LINES), at.input(LINE_OUTPUT), at.input(ORGS), at.input(LINKS), at.input(LEXICAL), at.input(DEFINITIONS));
        let output_refusal = (!output.complete()).then(|| format!("Units made are not recorded at this hour: {}", output.refusal(TableId::ProductionLineOutput)));
        let mut by_line: BTreeMap<u64, OutputSummary> = BTreeMap::new();
        if output_refusal.is_none() {
            for (slot_row, key) in output.rows() {
                if output.number(self.cols.out_ended, slot_row).is_some_and(|v| v != 0) {
                    continue;
                }
                let handle = (key >> 32) as u64;
                let units = output.number(self.cols.out_units, slot_row);
                let since = output.number(self.cols.out_since, slot_row).and_then(|h| i32::try_from(h).ok()).unwrap_or(at.hour);
                let whole_life = output.number(self.cols.out_observed, slot_row).is_some_and(|v| v != 0);
                let exact = units.is_some() && output.number(self.cols.out_exact, slot_row).is_some_and(|v| v != 0);
                let entry = by_line.entry(handle).or_insert(OutputSummary { units: 0, since_hour: since, whole_life: true, exact: true });
                entry.units += i128::from(units.unwrap_or(0));
                entry.since_hour = entry.since_hour.min(since);
                entry.whole_life &= whole_life;
                entry.exact &= exact;
            }
        }
        let mut by_key: BTreeMap<(u32, u64), (RowKey, Vec<Cell>)> = BTreeMap::new();
        let mut unplaced: BTreeSet<u64> = BTreeSet::new();
        for (slot_row, key) in lines.rows() {
            let handle = key as u64;
            let raw_country = lines.number(self.cols.country, slot_row).unwrap_or(0) as u32;
            let Ok(country_slot) = self.designs.slot(at, raw_country) else {
                unplaced.insert(handle);
                continue;
            };
            let Some(country) = holders.country(country_slot) else {
                unplaced.insert(handle);
                continue;
            };
            let variant = lines.number(self.cols.variant, slot_row).unwrap_or(0) as u64;
            let design = self.designs.design(at, holders, variant);
            let token_id = definitions.find(u128::from(variant)).and_then(|slot| definitions.number(self.cols.equipment, slot)).unwrap_or(0) as u32;
            let equipment = equipment_type(&self.names, &lexical, self.cols.literal, token_id);
            let active = lines.number(self.cols.active, slot_row).map_or_else(|| Value::NotRecorded(reason(ACTIVE_MISSING)), |v| Value::known(Fixed::from(v)));
            let max = lines.number(self.cols.max, slot_row).map_or_else(|| Value::NotRecorded(reason(MAX_MISSING)), |v| Value::known(Fixed::from(v)));
            let requested = lines.number(self.cols.requested, slot_row).map_or_else(|| Value::NotRecorded(reason(REQUESTED_MISSING)), |v| Value::known(Fixed::from(v)));
            let efficiency = match lines.number(self.cols.efficiency, slot_row) {
                Some(raw) => {
                    let pct = (i128::from(raw) + 0x4000) >> 15;
                    Fixed::new(pct, 0).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known)
                }
                None => Value::NotRecorded(reason(EFFICIENCY_MISSING)),
            };
            let cost_raw = lines.number(self.cols.cost, slot_row);
            let speed_raw = lines.number(self.cols.speed, slot_row);
            let weekly = match (speed_raw, cost_raw) {
                (Some(speed), Some(cost)) if cost > 0 => {
                    let raw = i128::from(speed) * 700_000 / i128::from(cost);
                    Fixed::new(raw, 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known)
                }
                (Some(_), Some(_)) => Value::NotRecorded(reason(NON_POSITIVE_COST)),
                _ => Value::NotRecorded(reason(WEEKLY_MISSING)),
            };
            let produced = if let Some(why) = output_refusal.as_deref() {
                Value::NotRecorded(reason(why))
            } else if let Some(summary) = by_line.get(&handle) {
                if !summary.exact {
                    Value::NotRecorded(reason(OUTPUT_INEXACT))
                } else {
                    match Fixed::new(summary.units, 0) {
                        Ok(fixed) if summary.whole_life => Value::known(fixed),
                        Ok(fixed) => Value::partial(fixed, reason(&format_since(summary.since_hour)), Bound::Partial),
                        Err(_) => Value::NotRecorded(reason(TOO_LARGE)),
                    }
                }
            } else {
                Value::NotRecorded(reason(OUTPUT_ABSENT))
            };
            let priority = match lines.number(self.cols.priority, slot_row) {
                Some(p) => Fixed::new(i128::from(p) + 1, 0).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known),
                None => Value::NotRecorded(reason(PRIORITY_MISSING)),
            };
            let cost = match cost_raw {
                Some(c) => Fixed::new(i128::from(c), 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known),
                None => Value::NotRecorded(reason(COST_MISSING)),
            };
            let mio_id = lines.number(self.cols.mio, slot_row).unwrap_or(0) as u64;
            let (mio_name, mio_art) = if mio_id == 0 {
                (TextValue::NotApplicable(reason(NO_MIO)), Cell::Empty)
            } else {
                let id = lookup_organisation(
                    &self.names,
                    &self.definitions,
                    (&self.scripted, self.hour),
                    holders,
                    &links,
                    self.cols.link,
                    &lexical,
                    self.cols.literal,
                    &orgs,
                    &self.org_cols,
                    mio_id,
                );
                (id.name, id.art.map_or(Cell::Empty, Cell::Art))
            };
            let row_key = RowKey::new(format!("{}/{handle}", country.key.as_str()));
            let mut cells = vec![design.name_cell(), design.art_cell(), Cell::Text(equipment)];
            cells.extend(design.category_cells(&self.names));
            cells.extend([
                Cell::Value(active),
                Cell::Value(max),
                Cell::Value(requested),
                Cell::Value(efficiency),
                Cell::Value(weekly),
                Cell::Value(produced),
                Cell::Value(priority),
                Cell::Value(cost),
                Cell::Text(mio_name),
                mio_art,
            ]);
            by_key.insert((country_slot, handle), (row_key, cells));
        }
        self.shown.clear();
        for (id, (row_key, cells)) in by_key {
            self.shown.set(id, row_key, cells);
        }
        let unplaced = u32::try_from(unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }
}

impl Fold for ProductionLines {
    fn hour(&mut self, at: &Hour<'_>) {
        self.hour = at.hour;
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = self.designs.changes(at, held);
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            return self.refuse(&why);
        }
        for (input, table) in [(LINKS, TableId::CountryLinks), (PROD_LINES, TableId::ProductionLines)] {
            let read = at.input(input);
            if !read.complete() {
                let why = read.refusal(table);
                return self.refuse(&why);
            }
        }
        let moved = [PROD_LINES, LINE_OUTPUT, ORGS, LEXICAL, LINKS, DEFINITIONS].iter().any(|&i| stirred(&at.input(i)));
        if !(self.refused || at.fresh || held || changed.all || !changed.variants.is_empty() || moved) {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        self.rebuild(at);
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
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
