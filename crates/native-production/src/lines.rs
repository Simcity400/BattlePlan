use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::campaign::Start;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Scripted, Shape, Shown, categories};
use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::uncounted::Uncounted;
use dataset::rows::{Population, label, reason};
use replay_data::rows::TableId;
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, TextValue, Value};

use crate::designs::{DESIGN_ART, DESIGN_NAME, EQUIPMENT};
use crate::organisations::{OrgColumns, lookup_organisation, no_org_key, org_of_key, stirred, warm_org_name};

pub const ACTIVE: ColumnSpec = ColumnSpec::new("active", CellKind::Value, "Factories assigned to this production line (ProductionLines.active_factories)").label("Factories");
pub const MAX: ColumnSpec = ColumnSpec::new("max", CellKind::Value, "Maximum factories assignable to this production line (ProductionLines.max_factories)").label("Max Factories");
pub const REQUESTED: ColumnSpec = ColumnSpec::new("requested", CellKind::Value, "Factories requested for this production line (ProductionLines.requested_factories)").label("Requested");
pub const EFFICIENCY: ColumnSpec = ColumnSpec::new("efficiency", CellKind::Value, "Production efficiency rounded to whole percent ((efficiency_raw + 16384) >> 15)").label("Efficiency").unit("%");
pub const OUTPUT: ColumnSpec = ColumnSpec::new("output", CellKind::Value, "Weekly output in units (speed_raw * 700,000 / cost_raw, five decimals)").label("Output Per Week At Line Speed").unit("Units").decimals(5);
pub const PRODUCED: ColumnSpec = ColumnSpec::new("produced", CellKind::Value, "Units delivered by active runs of this line (ProductionLineOutput.units), added up over the runs of the branch the line lived through").label("Produced").unit("Units");
pub const PRIORITY: ColumnSpec = ColumnSpec::new("priority", CellKind::Value, "One-based queue priority (ProductionLines.priority + 1)").label("Priority");
pub const COST: ColumnSpec = ColumnSpec::new("cost", CellKind::Value, "Industrial capacity cost per unit in hundred-thousandths (ProductionLines.cost_raw)").label("IC Per Unit").decimals(5).unit("IC");
pub const MIO: ColumnSpec = ColumnSpec::new("mio", CellKind::Text, "Assigned military industrial organisation name, or not applicable when none is assigned").label("MIO");
pub(crate) const MIO_ART: ColumnSpec = ColumnSpec::new("mio-art", CellKind::Art, "Assigned military industrial organisation sprite handle").label("MIO Icon");

const COLUMNS: [ColumnSpec; 17] = [DESIGN_NAME, DESIGN_ART, EQUIPMENT, categories::FACTORY, categories::CATEGORY, categories::CATEGORY_ART, categories::CATEGORY_KEY, ACTIVE, MAX, REQUESTED, EFFICIENCY, OUTPUT, PRODUCED, PRIORITY, COST, MIO, MIO_ART];

pub static LINES: Descriptor = Descriptor {
    name: "production.lines",
    version: 13,
    title: "Production lines",
    shape: Shape::Countries(dataset::Unplaced::OfNoCountry),
    key: "Owner tag, holder slot and line handle (TAG#slot/handle); one row for every production line running for a country at the hour",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag, CountryLinks or ProductionLines is not complete. A line whose country has no recorded link or held tag is left out and counted in the population refusal. When ProductionLineOutput is incomplete, has no active rows for a line, or marks a row inexact, Produced is not recorded with that reason; when a line was not observed since creation, Produced is marked partial with the start date, unless it was counted from the campaign's first hour (Campaign.start, or NGame.START_DATE in a recording made before that was recorded or whose start the collector refused), before which nothing was made. The recorder counts each line's output again from zero after a load, so a line alive at a carried join keeps the units its earlier runs delivered; when the join missed hours or the run's first hour they are at least that many, naming the hours. Weekly output is not recorded when IC cost is not positive. Design names, icons and equipment types come from dataset::designs, LexicalTokens and the recording's localisation, as production.designs reads them; organisation names from IndustrialOrganisations",
};

const FIRST: usize = HOLDER_TABLES.len();
const DEFINITIONS: usize = FIRST;
const LEXICAL: usize = FIRST + 1;
const LINKS: usize = FIRST + 3;
const PROD_LINES: usize = FIRST + designs::INPUTS.len();
const LINE_OUTPUT: usize = PROD_LINES + 1;
const ORGS: usize = PROD_LINES + 2;
const CAMPAIGN: usize = PROD_LINES + 3;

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

const INPUTS: [Input; 18] = [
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
    dataset::campaign::INPUT,
];

pub static DATASET: Dataset = Dataset {
    descriptor: &LINES,
    inputs: &INPUTS,
    stored: Stored::Nothing,
    seed: Seed::RunCarried,
    series: false,
    open: |instance, facts| fold::lent(ProductionLines::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), Arc::clone(&facts.scripted), instance.rows().map(str::to_owned)), facts, DATASET.inputs),
};

pub const MISSED_AT_LOAD: &str = "Units delivered in hours the recording missed at a load are not counted";

const EQUIPMENT_UNKEYED: &str = "The design's equipment type is not kept with its name";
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
        Some(_) => format!("Counted since {}; earlier output was not recorded", widget_data::date::format_day(hour)),
        None => format!("Counted since hour {hour}; earlier output was not recorded"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OutputSummary {
    units: i128,
    since_hour: i32,
    whole_life: bool,
    exact: bool,
}

impl OutputSummary {
    fn then(self, later: OutputSummary) -> OutputSummary {
        OutputSummary { units: self.units + later.units, since_hour: self.since_hour.min(later.since_hour), whole_life: self.whole_life, exact: self.exact && later.exact }
    }
}

fn put_summary(summary: &OutputSummary, w: &mut Writer) {
    w.i128(summary.units);
    w.i64(i64::from(summary.since_hour));
    w.bool(summary.whole_life);
    w.bool(summary.exact);
}

fn summary_of(r: &mut Reader<'_>) -> Result<OutputSummary, CodecError> {
    Ok(OutputSummary { units: r.i128()?, since_hour: i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?, whole_life: r.bool()?, exact: r.bool()? })
}

const HELD: u8 = handover::OWN;
const BANKED: u8 = handover::OWN + 1;
const SCALARS: u8 = handover::OWN + 2;
const UNCOUNTED: u8 = handover::OWN + 3;
const START: u8 = UNCOUNTED + Uncounted::PARTS;

pub fn warm_mio_keys(facts: &Facts, keys: &[NameKey], hour: i32) {
    if keys.is_empty() {
        return;
    }
    for key in keys {
        warm_org_name(&facts.names, (&facts.scripted, hour), key);
    }
}

pub fn resolve_line(facts: &Facts, key: &NameKey, hour: i32) -> Option<(Vec<Cell>, bool)> {
    let [design, mio] = key.list() else { return None };
    let (design, equipment) = designs::design_and_equipment_of_key(&facts.names, &facts.definitions, design)?;
    let org = org_of_key(&facts.names, &facts.definitions, (&facts.scripted, hour), mio)?;
    let mut cells = vec![design.name_cell(), design.art_cell(), Cell::Text(equipment)];
    cells.extend(design.category_cells(&facts.names));
    cells.push(org.art.map_or(Cell::Empty, Cell::Art));
    cells.extend(org.name.map(Cell::Text));
    Some((cells, org.scripted))
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, hour: i32) -> Option<Named> {
    let (cells, _) = resolve_line(facts, key?, hour)?;
    Some(Named::Cells(cells))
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
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LineRow {
    country: u32,
    variant: u64,
    mio: u64,
    active: Option<i64>,
    requested: Option<i64>,
    cost: Option<i64>,
    speed: Option<i64>,
    priority: Option<i64>,
    max: Option<i64>,
    efficiency: Option<i64>,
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
    held: Kept<u64, OutputSummary>,
    banked: Kept<u64, OutputSummary>,
    uncounted: Uncounted,
    stale: bool,
    missed: bool,
    kept_held: bool,
    told: Scalars,
    keyed: Keyed,
    start: Start,
    seeded: bool,
    had_output_refusal: bool,
    outputs: HashMap<u64, BTreeMap<u128, OutputSummary>>,
    line_rows: HashMap<u64, LineRow>,
    emitted: HashMap<u64, (u32, RowKey)>,
    unplaced: BTreeSet<u64>,
    has_scripted: bool,
    only_prefix: Option<String>,
}

impl ProductionLines {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>, scripted: Arc<Scripted>, only_prefix: Option<String>) -> Self {
        Self {
            start: Start::new(&definitions),
            scripted,
            hour: 0,
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            names,
            definitions,
            cols: LineColumns::new(),
            org_cols: OrgColumns::new(),
            shown: Shown::new(table_columns()),
            refused: true,
            held: Kept::new(),
            banked: Kept::new(),
            uncounted: Uncounted::new(),
            stale: false,
            missed: false,
            kept_held: false,
            told: Scalars::default(),
            keyed: Keyed::default(),
            seeded: false,
            had_output_refusal: false,
            outputs: HashMap::new(),
            line_rows: HashMap::new(),
            emitted: HashMap::new(),
            unplaced: BTreeSet::new(),
            has_scripted: false,
            only_prefix,
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.bool(self.stale);
            w.bool(self.missed);
        })
    }

    fn settle_kept(&mut self) {
        self.held.settle();
        self.banked.settle();
        self.uncounted.settle();
        self.keyed.settle();
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.designs.forget();
        self.seeded = false;
        self.outputs.clear();
        self.line_rows.clear();
        self.emitted.clear();
        self.unplaced.clear();
        self.has_scripted = false;
        self.refused = true;
    }

    fn read_output_row(&self, output: &In<'_>, slot_row: u32, hour: i32) -> Option<OutputSummary> {
        if output.number(self.cols.out_ended, slot_row).is_some_and(|v| v != 0) {
            return None;
        }
        let units = output.number(self.cols.out_units, slot_row);
        let since = output.number(self.cols.out_since, slot_row).and_then(|h| i32::try_from(h).ok()).unwrap_or(hour);
        let from_game_start = self.start.began_by(i64::from(since));
        let whole_life = from_game_start || output.number(self.cols.out_observed, slot_row).is_some_and(|v| v != 0);
        let exact = units.is_some() && output.number(self.cols.out_exact, slot_row).is_some_and(|v| v != 0);
        Some(OutputSummary { units: i128::from(units.unwrap_or(0)), since_hour: since, whole_life, exact })
    }

    fn read_line_row(&self, lines: &In<'_>, slot_row: u32) -> LineRow {
        LineRow {
            country: lines.number(self.cols.country, slot_row).unwrap_or(0) as u32,
            variant: lines.number(self.cols.variant, slot_row).unwrap_or(0) as u64,
            mio: lines.number(self.cols.mio, slot_row).unwrap_or(0) as u64,
            active: lines.number(self.cols.active, slot_row),
            requested: lines.number(self.cols.requested, slot_row),
            cost: lines.number(self.cols.cost, slot_row),
            speed: lines.number(self.cols.speed, slot_row),
            priority: lines.number(self.cols.priority, slot_row),
            max: lines.number(self.cols.max, slot_row),
            efficiency: lines.number(self.cols.efficiency, slot_row),
        }
    }

    fn summarize_handle(&self, handle: u64) -> Option<OutputSummary> {
        let rows = self.outputs.get(&handle)?;
        let mut iter = rows.values().copied();
        let mut summary = iter.next()?;
        for row in iter {
            summary.units += row.units;
            summary.since_hour = summary.since_hour.min(row.since_hour);
            summary.whole_life &= row.whole_life;
            summary.exact &= row.exact;
        }
        Some(summary)
    }

    fn build_line(
        &mut self,
        at: &Hour<'_>,
        handle: u64,
        row: LineRow,
        output_refusal: Option<&str>,
        summary_now: Option<OutputSummary>,
        lost: Option<&str>,
    ) -> Option<(u32, RowKey, Vec<Cell>, NameKey)> {
        let holders = at.holders();
        let (orgs, links, lexical) = (at.input(ORGS), at.input(LINKS), at.input(LEXICAL));
        let Ok(country_slot) = self.designs.slot(at, row.country) else {
            return None;
        };
        let country = holders.country(country_slot)?;
        let (design, design_key) = self.designs.design_keyed(at, holders, row.variant);
        let equipment = designs::equipment_of_key(&self.names, &design_key).unwrap_or_else(|| TextValue::NotRecorded(reason(EQUIPMENT_UNKEYED)));
        let active = row.active.map_or_else(|| Value::NotRecorded(reason(ACTIVE_MISSING)), |v| Value::known(Fixed::from(v)));
        let max = row.max.map_or_else(|| Value::NotRecorded(reason(MAX_MISSING)), |v| Value::known(Fixed::from(v)));
        let requested = row.requested.map_or_else(|| Value::NotRecorded(reason(REQUESTED_MISSING)), |v| Value::known(Fixed::from(v)));
        let efficiency = match row.efficiency {
            Some(raw) => {
                let pct = (i128::from(raw) + 0x4000) >> 15;
                Fixed::new(pct, 0).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known)
            }
            None => Value::NotRecorded(label(EFFICIENCY_MISSING)),
        };
        let weekly = match (row.speed, row.cost) {
            (Some(speed), Some(cost)) if cost > 0 => {
                let raw = i128::from(speed) * 700_000 / i128::from(cost);
                Fixed::new(raw, 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known)
            }
            (Some(_), Some(_)) => Value::NotRecorded(reason(NON_POSITIVE_COST)),
            _ => Value::NotRecorded(reason(WEEKLY_MISSING)),
        };
        let produced = if let Some(why) = output_refusal {
            Value::NotRecorded(reason(why))
        } else if let Some(summary) = match (self.banked.get(&handle), summary_now) {
            (Some(&before), Some(now)) => Some(before.then(now)),
            (Some(&only), None) | (None, Some(only)) => Some(only),
            (None, None) => None,
        } {
            if !summary.exact {
                Value::NotRecorded(label(OUTPUT_INEXACT))
            } else {
                let lost = lost.filter(|_| self.banked.get(&handle).is_some());
                match (Fixed::new(summary.units, 0), summary.whole_life, lost) {
                    (Ok(fixed), true, None) => Value::known(fixed),
                    (Ok(fixed), true, Some(why)) => Value::partial(fixed, reason(why), Bound::AtLeast),
                    (Ok(fixed), false, None) => Value::partial(fixed, reason(&format_since(summary.since_hour)), Bound::Partial),
                    (Ok(fixed), false, Some(why)) => Value::partial(fixed, reason(&format!("{}; {why}", format_since(summary.since_hour))), Bound::AtLeast),
                    (Err(_), ..) => Value::NotRecorded(reason(TOO_LARGE)),
                }
            }
        } else {
            Value::NotRecorded(reason(OUTPUT_ABSENT))
        };
        let priority = match row.priority {
            Some(p) => Fixed::new(i128::from(p) + 1, 0).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known),
            None => Value::NotRecorded(label(PRIORITY_MISSING)),
        };
        let cost = match row.cost {
            Some(c) => Fixed::new(i128::from(c), 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known),
            None => Value::NotRecorded(reason(COST_MISSING)),
        };
        let (mio_name, mio_art, mio_key) = if row.mio == 0 {
            (TextValue::NotApplicable(label(NO_MIO)), Cell::Empty, no_org_key())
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
                row.mio,
            );
            self.has_scripted |= id.scripted;
            (id.name, id.art.map_or(Cell::Empty, Cell::Art), id.key)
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
        Some((country_slot, row_key, cells, NameKey::List(vec![design_key, mio_key])))
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (lines, output) = (at.input(PROD_LINES), at.input(LINE_OUTPUT));
        let output_refusal = (!output.complete()).then(|| output.refused("Units made are"));
        self.stale = output_refusal.is_some();
        self.had_output_refusal = output_refusal.is_some();
        self.outputs.clear();
        let mut by_line: BTreeMap<u64, OutputSummary> = BTreeMap::new();
        if output_refusal.is_none() {
            for (slot_row, key) in output.rows() {
                let Some(row) = self.read_output_row(&output, slot_row, at.hour) else { continue };
                let handle = (key >> 32) as u64;
                self.outputs.entry(handle).or_default().insert(key, row);
                let entry = by_line.entry(handle).or_insert(OutputSummary { units: 0, since_hour: row.since_hour, whole_life: true, exact: true });
                entry.units += row.units;
                entry.since_hour = entry.since_hour.min(row.since_hour);
                entry.whole_life &= row.whole_life;
                entry.exact &= row.exact;
            }
            let gone: Vec<u64> = self.held.iter().map(|(&handle, _)| handle).filter(|handle| !by_line.contains_key(handle)).collect();
            for handle in gone {
                self.held.remove(&handle);
            }
            for (&handle, &summary) in &by_line {
                if self.held.get(&handle) != Some(&summary) {
                    self.held.insert(handle, summary);
                }
            }
        }
        self.line_rows.clear();
        for (slot_row, key) in lines.rows() {
            let handle = key as u64;
            let row = self.read_line_row(&lines, slot_row);
            self.line_rows.insert(handle, row);
        }
        let mut by_key: BTreeMap<(u32, u64), (RowKey, Vec<Cell>, NameKey)> = BTreeMap::new();
        self.unplaced.clear();
        self.emitted.clear();
        self.has_scripted = false;
        let lost = self.missed.then(|| self.uncounted.reason().unwrap_or_else(|| MISSED_AT_LOAD.to_owned()));
        let entries: Vec<(u64, LineRow)> = self.line_rows.iter().map(|(&h, &r)| (h, r)).collect();
        for (handle, row) in entries {
            if self.only_prefix.is_some() {
                match self.designs.slot(at, row.country).ok().filter(|&slot| holders.country(slot).is_some()) {
                    Some(slot) if !holders.shows(slot, self.only_prefix.as_deref()) => continue,
                    None => {
                        self.unplaced.insert(handle);
                        continue;
                    }
                    Some(_) => {}
                }
            }
            let summary_now = by_line.get(&handle).copied();
            match self.build_line(at, handle, row, output_refusal.as_deref(), summary_now, lost.as_deref()) {
                Some((country_slot, row_key, cells, name_key)) => {
                    self.emitted.insert(handle, (country_slot, row_key.clone()));
                    by_key.insert((country_slot, handle), (row_key, cells, name_key));
                }
                None => {
                    self.unplaced.insert(handle);
                }
            }
        }
        let stale: Vec<(u32, u64)> = self.shown.ids().filter(|id| !by_key.contains_key(id)).collect();
        for id in stale {
            self.shown.remove(id);
        }
        let rows: BTreeSet<&str> = by_key.values().map(|(row_key, ..)| row_key.as_str()).collect();
        self.keyed.retain(|row| rows.contains(row));
        for (id, (row_key, cells, name_key)) in by_key {
            if !self.keyed.matches(&row_key, &name_key) {
                self.keyed.set(&row_key, name_key);
            }
            self.shown.set(id, row_key, cells);
        }
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
        self.seeded = true;
    }

    fn update_incremental(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (lines, output) = (at.input(PROD_LINES), at.input(LINE_OUTPUT));
        let output_refusal = (!output.complete()).then(|| output.refused("Units made are"));
        self.stale = output_refusal.is_some();
        let mut dirty_handles: BTreeSet<u64> = BTreeSet::new();
        if output_refusal.is_none() && !output.quiet() {
            let mut out_dirty: BTreeSet<u64> = BTreeSet::new();
            for &(_, key) in output.deleted() {
                let handle = (key >> 32) as u64;
                if let Some(map) = self.outputs.get_mut(&handle)
                    && map.remove(&key).is_some()
                {
                    if map.is_empty() {
                        self.outputs.remove(&handle);
                    }
                    out_dirty.insert(handle);
                }
            }
            for (slot_row, key) in output.touched() {
                let handle = (key >> 32) as u64;
                match self.read_output_row(&output, slot_row, at.hour) {
                    Some(row) => {
                        let map = self.outputs.entry(handle).or_default();
                        if map.get(&key) != Some(&row) {
                            map.insert(key, row);
                            out_dirty.insert(handle);
                        }
                    }
                    None => {
                        if let Some(map) = self.outputs.get_mut(&handle)
                            && map.remove(&key).is_some()
                        {
                            if map.is_empty() {
                                self.outputs.remove(&handle);
                            }
                            out_dirty.insert(handle);
                        }
                    }
                }
            }
            for handle in out_dirty {
                match self.summarize_handle(handle) {
                    Some(summary) => {
                        if self.held.get(&handle) != Some(&summary) {
                            self.held.insert(handle, summary);
                            dirty_handles.insert(handle);
                        }
                    }
                    None => {
                        if self.held.remove(&handle).is_some() {
                            dirty_handles.insert(handle);
                        }
                    }
                }
            }
        }
        if !lines.quiet() {
            for &(_, key) in lines.deleted() {
                let handle = key as u64;
                if self.line_rows.remove(&handle).is_some() {
                    self.banked.remove(&handle);
                    dirty_handles.insert(handle);
                }
            }
            for (slot_row, key) in lines.touched() {
                let handle = key as u64;
                let row = self.read_line_row(&lines, slot_row);
                if self.line_rows.get(&handle) != Some(&row) {
                    self.line_rows.insert(handle, row);
                    dirty_handles.insert(handle);
                }
            }
        }
        if dirty_handles.is_empty() {
            return;
        }
        let lost = self.missed.then(|| self.uncounted.reason().unwrap_or_else(|| MISSED_AT_LOAD.to_owned()));
        let mut unplaced_changed = false;
        for handle in dirty_handles {
            if let Some(&row) = self.line_rows.get(&handle) {
                let elsewhere = self.designs.slot(at, row.country).is_ok_and(|slot| holders.country(slot).is_some() && !holders.shows(slot, self.only_prefix.as_deref()));
                if elsewhere {
                    if let Some((old_slot, old_key)) = self.emitted.remove(&handle) {
                        self.shown.remove((old_slot, handle));
                        self.keyed.forget(&old_key);
                    }
                    continue;
                }
                let summary_now = if output_refusal.is_none() { self.held.get(&handle).copied() } else { None };
                match self.build_line(at, handle, row, output_refusal.as_deref(), summary_now, lost.as_deref()) {
                    Some((country_slot, row_key, cells, name_key)) => {
                        unplaced_changed |= self.unplaced.remove(&handle);
                        if let Some((old_slot, old_key)) = self.emitted.insert(handle, (country_slot, row_key.clone()))
                            && (old_slot != country_slot || old_key != row_key)
                        {
                            self.shown.remove((old_slot, handle));
                            self.keyed.forget(&old_key);
                        }
                        if !self.keyed.matches(&row_key, &name_key) {
                            self.keyed.set(&row_key, name_key);
                        }
                        self.shown.set((country_slot, handle), row_key, cells);
                    }
                    None => {
                        unplaced_changed |= self.unplaced.insert(handle);
                        if let Some((old_slot, old_key)) = self.emitted.remove(&handle) {
                            self.shown.remove((old_slot, handle));
                            self.keyed.forget(&old_key);
                        }
                    }
                }
            } else {
                unplaced_changed |= self.unplaced.remove(&handle);
                if let Some((old_slot, old_key)) = self.emitted.remove(&handle) {
                    self.shown.remove((old_slot, handle));
                    self.keyed.forget(&old_key);
                }
            }
        }
        if unplaced_changed {
            let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
            let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
            self.shown.populate(Population { unplaced, refused, ..Population::default() });
        }
    }
}

impl Fold for ProductionLines {
    fn hour(&mut self, at: &Hour<'_>) {
        let scripted_step = self.has_scripted && self.hour != at.hour;
        self.hour = at.hour;
        let started = self.start.read(&at.input(CAMPAIGN));
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = self.designs.changes(at, held);
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            return self.refuse(&why);
        }
        for input in [LINKS, PROD_LINES] {
            let read = at.input(input);
            if !read.complete() {
                let why = read.refusal();
                return self.refuse(&why);
            }
        }
        let (lines, output) = (at.input(PROD_LINES), at.input(LINE_OUTPUT));
        let other_moved = [ORGS, LEXICAL, LINKS, DEFINITIONS].iter().any(|&i| stirred(&at.input(i)));
        let moved = other_moved || stirred(&lines) || stirred(&output);
        if !(self.refused || at.fresh || held || started || changed.all || !changed.variants.is_empty() || moved || scripted_step) {
            return;
        }
        let output_refused = !output.complete();
        let full = !self.seeded
            || self.refused
            || at.fresh
            || held
            || started
            || changed.all
            || !changed.variants.is_empty()
            || other_moved
            || lines.whole
            || lines.moved
            || scripted_step
            || output.whole
            || output.moved
            || output_refused != self.had_output_refusal;
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if full {
            self.rebuild(at);
        } else {
            self.update_incremental(at);
        }
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.settle_kept();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.settle_kept();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.settle_kept();
        self.shown.settle()
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        let held: BTreeMap<u64, OutputSummary> = self.held.iter().map(|(&handle, &now)| (handle, now)).collect();
        let ended: Vec<u64> = self.banked.iter().map(|(&handle, _)| handle).filter(|handle| !held.contains_key(handle)).collect();
        for handle in ended {
            self.banked.remove(&handle);
        }
        for (handle, now) in held {
            let total = self.banked.get(&handle).map_or(now, |&before| before.then(now));
            self.banked.insert(handle, total);
        }
        self.held.clear();
        let stale = std::mem::take(&mut self.stale);
        self.missed |= self.uncounted.restarted(seam, stale);
        self.seeded = false;
        self.refused = true;
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.start.export(START, out);
        self.shown.export(handover::SHOWN, out) && self.held.export(HELD, out, put_summary) && self.banked.export(BANKED, out, put_summary) && self.uncounted.export(UNCOUNTED, out) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, handover::KEYS, HELD, BANKED, SCALARS, UNCOUNTED, UNCOUNTED + 1, START])?;
        let bytes = handover::scalars(records, SCALARS, "the production lines' loose fields are not one record")?;
        let (stale, missed) = handover::read("production lines' fields", bytes, |r| Ok((r.bool()?, r.bool()?)))?;
        self.stale = stale;
        self.missed = missed;
        self.told.import();
        self.start.import(START, records)?;
        self.shown.import(handover::SHOWN, records)?;
        self.held.import(HELD, records, summary_of)?;
        self.banked.import(BANKED, records, summary_of)?;
        self.uncounted.import(UNCOUNTED, records)?;
        self.seeded = false;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let own = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let start = self.start.changed(START, out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let held = self.held.changed(HELD, out, put_summary);
        let banked = self.banked.changed(BANKED, out, put_summary);
        let uncounted = self.uncounted.changed(UNCOUNTED, out);
        let keyed = self.keyed.changed(out);
        own && start && shown && held && banked && uncounted && keyed
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.start.export(START, out);
        let need_held = self.stale || self.refused;
        self.banked.export_packed(BANKED, out, put_summary) && self.uncounted.export_packed(UNCOUNTED, out) && (!need_held || self.held.export_packed(HELD, out, put_summary))
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, BANKED, HELD, UNCOUNTED, UNCOUNTED + 1, START])?;
        let bytes = handover::scalars(records, SCALARS, "the production lines' loose fields are not one record")?;
        let (stale, missed) = handover::read("production lines' fields", bytes, |r| Ok((r.bool()?, r.bool()?)))?;
        self.stale = stale;
        self.missed = missed;
        self.banked.import_packed(BANKED, records, summary_of)?;
        self.uncounted.import_packed(UNCOUNTED, records)?;
        let has_held = handover::of(records, HELD).next().is_some();
        if has_held {
            self.held.import_packed(HELD, records, summary_of)?;
        }
        self.kept_held = has_held;
        self.told.import();
        self.start.import(START, records)?;
        self.seeded = false;
        self.refused = true;
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let own = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let start = self.start.changed_kept(START, out);
        let banked = self.banked.changed_packed(BANKED, out, put_summary);
        let uncounted = self.uncounted.changed_packed(UNCOUNTED, out);
        let need_held = self.stale || self.refused;
        let held = if need_held {
            if self.kept_held {
                self.held.changed_packed(HELD, out, put_summary)
            } else {
                self.kept_held = true;
                let _ = self.held.changed_packed(HELD, &mut |_, _| {}, put_summary);
                self.held.export_packed(HELD, &mut |k, v| out(k, Some(v)), put_summary)
            }
        } else {
            let _ = self.held.changed_packed(HELD, &mut |_, _| {}, put_summary);
            if self.kept_held {
                self.kept_held = false;
                out(handover::key(HELD, 0), None);
            }
            true
        };
        own && start && banked && uncounted && held
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn next_wake(&self) -> Option<i32> {
        None
    }

    fn direct_snapshot(&self) -> bool {
        true
    }

    fn pure_snapshot(&self) -> bool {
        !self.has_scripted
    }
}
