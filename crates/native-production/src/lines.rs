use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::categories;
use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Scripted, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, TextValue, Value};

use crate::designs::{DESIGN_ART, DESIGN_NAME, EQUIPMENT, equipment_type};
use crate::organisations::{OrgColumns, lookup_organisation, no_org_art_key, org_art_of_key, stirred};

pub const ACTIVE: ColumnSpec = ColumnSpec::new("active", CellKind::Value, "Factories assigned to this production line (ProductionLines.active_factories)").label("Factories");
pub const MAX: ColumnSpec = ColumnSpec::new("max", CellKind::Value, "Maximum factories assignable to this production line (ProductionLines.max_factories)").label("Max Factories");
pub const REQUESTED: ColumnSpec = ColumnSpec::new("requested", CellKind::Value, "Factories requested for this production line (ProductionLines.requested_factories)").label("Requested");
pub const EFFICIENCY: ColumnSpec = ColumnSpec::new("efficiency", CellKind::Value, "Production efficiency rounded to whole percent ((efficiency_raw + 16384) >> 15)").label("Efficiency").unit("%");
pub const OUTPUT: ColumnSpec = ColumnSpec::new("output", CellKind::Value, "Weekly output in units (speed_raw * 700,000 / cost_raw, five decimals)").label("Output Per Week At Line Speed").unit("Units").decimals(5);
pub const PRODUCED: ColumnSpec = ColumnSpec::new("produced", CellKind::Value, "Units delivered by active runs of this line (ProductionLineOutput.units), added up over the runs of the branch the line lived through").label("Produced").unit("Units");
pub const PRIORITY: ColumnSpec = ColumnSpec::new("priority", CellKind::Value, "One-based queue priority (ProductionLines.priority + 1)").label("Priority");
pub const COST: ColumnSpec = ColumnSpec::new("cost", CellKind::Value, "Industrial capacity cost per unit in hundred-thousandths (ProductionLines.cost_raw)").label("IC Per Unit").decimals(5).unit("IC");
pub const MIO: ColumnSpec = ColumnSpec::new("mio", CellKind::Text, "Assigned military industrial organisation name, or not applicable when none is assigned").label("MIO");
pub const MIO_ART: ColumnSpec = ColumnSpec::new("mio-art", CellKind::Art, "Assigned military industrial organisation sprite handle").label("MIO Icon");

const COLUMNS: [ColumnSpec; 17] = [DESIGN_NAME, DESIGN_ART, EQUIPMENT, categories::FACTORY, categories::CATEGORY, categories::CATEGORY_ART, categories::CATEGORY_KEY, ACTIVE, MAX, REQUESTED, EFFICIENCY, OUTPUT, PRODUCED, PRIORITY, COST, MIO, MIO_ART];

pub static LINES: Descriptor = Descriptor {
    name: "production.lines",
    version: 1,
    title: "Production lines",
    shape: Shape::Table,
    key: "Owner tag, holder slot and line handle (TAG#slot/handle); one row for every production line running for a country at the hour",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag, CountryLinks or ProductionLines is not complete. A line whose country has no recorded link or held tag is left out and counted in the population refusal. When ProductionLineOutput is incomplete, has no active rows for a line, or marks a row inexact, Produced is not recorded with that reason; when a line was not observed since creation, Produced is marked partial with the start date. The recorder counts each line's output again from zero after a load, so a line alive at a carried join keeps the units its earlier runs delivered; when the join missed hours they are at least that many. Weekly output is not recorded when IC cost is not positive. Design names, icons and equipment types come from dataset::designs, LexicalTokens and the recording's localisation, as production.designs reads them; organisation names from IndustrialOrganisations",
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
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(ProductionLines::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), Arc::clone(&facts.scripted)), facts, DATASET.inputs),
};

pub const MISSED_AT_LOAD: &str = "Units delivered in hours the recording missed at a load are not counted";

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

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let [design, mio] = key?.list() else { return None };
    let design = designs::design_of_key(&facts.names, &facts.definitions, design)?;
    let mio_art = org_art_of_key(&facts.definitions, mio)?;
    let mut cells = vec![design.name_cell(), design.art_cell()];
    cells.extend(design.category_cells(&facts.names));
    cells.push(mio_art.map_or(Cell::Empty, Cell::Art));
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
    held: Kept<u64, OutputSummary>,
    banked: Kept<u64, OutputSummary>,
    stale: bool,
    missed: bool,
    kept_held: bool,
    told: Scalars,
    keyed: Keyed,
    synced: bool,
    output_was_complete: bool,
    output_rows: HashMap<u128, (u64, OutputSummary)>,
    output_by_line: HashMap<u64, Vec<u128>>,
    line_emitted: HashMap<u64, (u32, RowKey)>,
    unplaced_set: BTreeSet<u64>,
    design_cache: HashMap<u64, (Cell, Cell, Cell, Vec<Cell>, NameKey)>,
    mio_cache: HashMap<u64, (TextValue, Cell, NameKey)>,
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
            shown: Shown::compact(table_columns()),
            refused: true,
            held: Kept::new(),
            banked: Kept::new(),
            stale: false,
            missed: false,
            kept_held: false,
            told: Scalars::default(),
            keyed: Keyed::default(),
            synced: false,
            output_was_complete: false,
            output_rows: HashMap::new(),
            output_by_line: HashMap::new(),
            line_emitted: HashMap::new(),
            unplaced_set: BTreeSet::new(),
            design_cache: HashMap::new(),
            mio_cache: HashMap::new(),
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
        self.keyed.settle();
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.designs.forget();
        self.synced = false;
        self.output_rows.clear();
        self.output_by_line.clear();
        self.line_emitted.clear();
        self.unplaced_set.clear();
        self.design_cache.clear();
        self.mio_cache.clear();
        self.refused = true;
    }

    fn produced_value(&self, output_refusal: Option<&str>, handle: u64) -> Value {
        if let Some(why) = output_refusal {
            return Value::NotRecorded(reason(why));
        }
        let summary = match (self.banked.get(&handle), self.held.get(&handle)) {
            (Some(&before), Some(&now)) => Some(before.then(now)),
            (Some(&only), None) | (None, Some(&only)) => Some(only),
            (None, None) => None,
        };
        if let Some(summary) = summary {
            if !summary.exact {
                Value::NotRecorded(reason(OUTPUT_INEXACT))
            } else {
                match Fixed::new(summary.units, 0) {
                    Ok(fixed) if self.missed && self.banked.get(&handle).is_some() => Value::partial(fixed, reason(MISSED_AT_LOAD), Bound::AtLeast),
                    Ok(fixed) if summary.whole_life => Value::known(fixed),
                    Ok(fixed) => Value::partial(fixed, reason(&format_since(summary.since_hour)), Bound::Partial),
                    Err(_) => Value::NotRecorded(reason(TOO_LARGE)),
                }
            }
        } else {
            Value::NotRecorded(reason(OUTPUT_ABSENT))
        }
    }

    fn build_line_row(
        &mut self,
        at: &Hour<'_>,
        slot_row: u32,
        handle: u64,
        output_refusal: Option<&str>,
    ) -> Option<(u32, RowKey, Vec<Cell>, NameKey)> {
        let holders = at.holders();
        let (lines, orgs, links, lexical, definitions) = (at.input(PROD_LINES), at.input(ORGS), at.input(LINKS), at.input(LEXICAL), at.input(DEFINITIONS));
        let raw_country = lines.number(self.cols.country, slot_row).unwrap_or(0) as u32;
        let Ok(country_slot) = self.designs.slot(at, raw_country) else {
            return None;
        };
        let Some(country) = holders.country(country_slot) else {
            return None;
        };
        let variant = lines.number(self.cols.variant, slot_row).unwrap_or(0) as u64;
        let (d_name, d_art, equipment, cat_cells, design_key) = if let Some(cached) = self.design_cache.get(&variant) {
            cached.clone()
        } else {
            let (design, design_key) = self.designs.design_keyed(at, holders, variant);
            let token_id = definitions.find(u128::from(variant)).and_then(|slot| definitions.number(self.cols.equipment, slot)).unwrap_or(0) as u32;
            let equipment = Cell::Text(equipment_type(&self.names, &lexical, self.cols.literal, token_id));
            let entry = (design.name_cell(), design.art_cell(), equipment, design.category_cells(&self.names).to_vec(), design_key);
            self.design_cache.insert(variant, entry.clone());
            entry
        };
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
        let produced = self.produced_value(output_refusal, handle);
        let priority = match lines.number(self.cols.priority, slot_row) {
            Some(p) => Fixed::new(i128::from(p) + 1, 0).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known),
            None => Value::NotRecorded(reason(PRIORITY_MISSING)),
        };
        let cost = match cost_raw {
            Some(c) => Fixed::new(i128::from(c), 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known),
            None => Value::NotRecorded(reason(COST_MISSING)),
        };
        let mio_id = lines.number(self.cols.mio, slot_row).unwrap_or(0) as u64;
        let (mio_name, mio_art, mio_key) = if mio_id == 0 {
            (TextValue::NotApplicable(reason(NO_MIO)), Cell::Empty, no_org_art_key())
        } else if let Some(cached) = self.mio_cache.get(&mio_id) {
            cached.clone()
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
            let entry = (id.name, id.art.map_or(Cell::Empty, Cell::Art), id.art_key);
            self.mio_cache.insert(mio_id, entry.clone());
            entry
        };
        let row_key = RowKey::new(format!("{}/{handle}", country.key.as_str()));
        let mut cells = vec![d_name, d_art, equipment];
        cells.extend(cat_cells);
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

    fn update_delta(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (lines, output) = (at.input(PROD_LINES), at.input(LINE_OUTPUT));
        let output_refusal = (!output.complete()).then(|| format!("Units made are not recorded at this hour: {}", output.refusal(TableId::ProductionLineOutput)));
        self.stale = output_refusal.is_some();

        let mut dirty_output_handles: HashSet<u64> = HashSet::new();
        if output_refusal.is_none() {
            for &(_, key) in output.deleted() {
                if let Some((handle, _)) = self.output_rows.remove(&key) {
                    if let Some(keys) = self.output_by_line.get_mut(&handle) {
                        if let Some(pos) = keys.iter().position(|&k| k == key) {
                            keys.swap_remove(pos);
                        }
                        if keys.is_empty() {
                            self.output_by_line.remove(&handle);
                        }
                    }
                    dirty_output_handles.insert(handle);
                }
            }
            for (slot_row, key) in output.touched() {
                let ended = output.number(self.cols.out_ended, slot_row).is_some_and(|v| v != 0);
                if ended {
                    if let Some((handle, _)) = self.output_rows.remove(&key) {
                        if let Some(keys) = self.output_by_line.get_mut(&handle) {
                            if let Some(pos) = keys.iter().position(|&k| k == key) {
                                keys.swap_remove(pos);
                            }
                            if keys.is_empty() {
                                self.output_by_line.remove(&handle);
                            }
                        }
                        dirty_output_handles.insert(handle);
                    }
                    continue;
                }
                let handle = (key >> 32) as u64;
                let units = output.number(self.cols.out_units, slot_row);
                let since = output.number(self.cols.out_since, slot_row).and_then(|h| i32::try_from(h).ok()).unwrap_or(at.hour);
                let whole_life = output.number(self.cols.out_observed, slot_row).is_some_and(|v| v != 0);
                let exact = units.is_some() && output.number(self.cols.out_exact, slot_row).is_some_and(|v| v != 0);
                let summary = OutputSummary { units: i128::from(units.unwrap_or(0)), since_hour: since, whole_life, exact };
                match self.output_rows.insert(key, (handle, summary)) {
                    Some((old_handle, old_sum)) if old_handle == handle && old_sum == summary => continue,
                    Some((old_handle, _)) => {
                        if old_handle != handle {
                            if let Some(keys) = self.output_by_line.get_mut(&old_handle) {
                                if let Some(pos) = keys.iter().position(|&k| k == key) {
                                    keys.swap_remove(pos);
                                }
                                if keys.is_empty() {
                                    self.output_by_line.remove(&old_handle);
                                }
                            }
                            dirty_output_handles.insert(old_handle);
                            self.output_by_line.entry(handle).or_default().push(key);
                        }
                        dirty_output_handles.insert(handle);
                    }
                    None => {
                        self.output_by_line.entry(handle).or_default().push(key);
                        dirty_output_handles.insert(handle);
                    }
                }
            }
            for &handle in &dirty_output_handles {
                let next = self.output_by_line.get(&handle).and_then(|keys| {
                    let mut agg: Option<OutputSummary> = None;
                    for key in keys {
                        if let Some(&(_, row_sum)) = self.output_rows.get(key) {
                            agg = Some(match agg {
                                None => row_sum,
                                Some(mut cur) => {
                                    cur.units += row_sum.units;
                                    cur.since_hour = cur.since_hour.min(row_sum.since_hour);
                                    cur.whole_life &= row_sum.whole_life;
                                    cur.exact &= row_sum.exact;
                                    cur
                                }
                            });
                        }
                    }
                    agg
                });
                match next {
                    Some(summary) => {
                        if self.held.get(&handle) != Some(&summary) {
                            self.held.insert(handle, summary);
                        }
                    }
                    None => {
                        self.held.remove(&handle);
                    }
                }
            }
        }

        for &(_, key) in lines.deleted() {
            let handle = key as u64;
            self.banked.remove(&handle);
            self.unplaced_set.remove(&handle);
            if let Some((old_slot, old_rk)) = self.line_emitted.remove(&handle) {
                self.shown.remove((old_slot, handle));
                self.keyed.forget(&old_rk);
            }
        }

        let mut touched_handles: HashSet<u64> = HashSet::new();
        for (slot_row, key) in lines.touched() {
            let handle = key as u64;
            touched_handles.insert(handle);
            match self.build_line_row(at, slot_row, handle, output_refusal.as_deref()) {
                Some((country_slot, row_key, cells, name_key)) => {
                    self.unplaced_set.remove(&handle);
                    if let Some((old_slot, old_rk)) = self.line_emitted.get(&handle)
                        && (*old_slot != country_slot || *old_rk != row_key)
                    {
                        self.shown.remove((*old_slot, handle));
                        self.keyed.forget(old_rk);
                    }
                    self.keyed.set(&row_key, name_key);
                    self.shown.set((country_slot, handle), row_key.clone(), cells);
                    self.line_emitted.insert(handle, (country_slot, row_key));
                }
                None => {
                    self.unplaced_set.insert(handle);
                    if let Some((old_slot, old_rk)) = self.line_emitted.remove(&handle) {
                        self.shown.remove((old_slot, handle));
                        self.keyed.forget(&old_rk);
                    }
                }
            }
        }

        for handle in dirty_output_handles {
            if touched_handles.contains(&handle) {
                continue;
            }
            if let Some(&(country_slot, _)) = self.line_emitted.get(&handle) {
                let produced = self.produced_value(output_refusal.as_deref(), handle);
                self.shown.set_cell((country_slot, handle), 12, Cell::Value(produced));
            }
        }

        let unplaced = u32::try_from(self.unplaced_set.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (lines, output, orgs, links, lexical, definitions) = (at.input(PROD_LINES), at.input(LINE_OUTPUT), at.input(ORGS), at.input(LINKS), at.input(LEXICAL), at.input(DEFINITIONS));
        let output_refusal = (!output.complete()).then(|| format!("Units made are not recorded at this hour: {}", output.refusal(TableId::ProductionLineOutput)));
        self.stale = output_refusal.is_some();
        self.output_rows.clear();
        self.output_by_line.clear();
        self.line_emitted.clear();
        self.unplaced_set.clear();
        self.design_cache.clear();
        self.mio_cache.clear();
        self.output_was_complete = output_refusal.is_none();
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
                let row_sum = OutputSummary { units: i128::from(units.unwrap_or(0)), since_hour: since, whole_life, exact };
                self.output_rows.insert(key, (handle, row_sum));
                self.output_by_line.entry(handle).or_default().push(key);
                let entry = by_line.entry(handle).or_insert(OutputSummary { units: 0, since_hour: since, whole_life: true, exact: true });
                entry.units += row_sum.units;
                entry.since_hour = entry.since_hour.min(since);
                entry.whole_life &= whole_life;
                entry.exact &= exact;
            }
        }
        if output_refusal.is_none() {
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
        let live: BTreeSet<u64> = lines.rows().into_iter().map(|(_, key)| key as u64).collect();
        let ended: Vec<u64> = self.banked.iter().map(|(&handle, _)| handle).filter(|handle| !live.contains(handle)).collect();
        for handle in ended {
            self.banked.remove(&handle);
        }
        let mut by_key: BTreeMap<(u32, u64), (RowKey, Vec<Cell>, NameKey)> = BTreeMap::new();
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
            let (design, design_key) = self.designs.design_keyed(at, holders, variant);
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
            } else if let Some(summary) = match (self.banked.get(&handle), by_line.get(&handle)) {
                (Some(&before), Some(&now)) => Some(before.then(now)),
                (Some(&only), None) | (None, Some(&only)) => Some(only),
                (None, None) => None,
            } {
                if !summary.exact {
                    Value::NotRecorded(reason(OUTPUT_INEXACT))
                } else {
                    match Fixed::new(summary.units, 0) {
                        Ok(fixed) if self.missed && self.banked.get(&handle).is_some() => Value::partial(fixed, reason(MISSED_AT_LOAD), Bound::AtLeast),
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
            let (mio_name, mio_art, mio_key) = if mio_id == 0 {
                (TextValue::NotApplicable(reason(NO_MIO)), Cell::Empty, no_org_art_key())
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
                (id.name, id.art.map_or(Cell::Empty, Cell::Art), id.art_key)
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
            by_key.insert((country_slot, handle), (row_key, cells, NameKey::List(vec![design_key, mio_key])));
        }
        let stale: Vec<(u32, u64)> = self.shown.ids().filter(|id| !by_key.contains_key(id)).collect();
        for id in stale {
            self.shown.remove(id);
        }
        let rows: BTreeSet<&str> = by_key.values().map(|(row_key, ..)| row_key.as_str()).collect();
        self.keyed.retain(|row| rows.contains(row));
        for (id, (row_key, cells, name_key)) in by_key {
            self.line_emitted.insert(id.1, (id.0, row_key.clone()));
            self.keyed.set(&row_key, name_key);
            self.shown.set(id, row_key, cells);
        }
        self.unplaced_set = unplaced;
        self.synced = true;
        let unplaced = u32::try_from(self.unplaced_set.len()).unwrap_or(u32::MAX);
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
        let can_delta = self.synced
            && !self.refused
            && !at.fresh
            && !held
            && !changed.all
            && changed.variants.is_empty()
            && ![ORGS, LEXICAL, LINKS, DEFINITIONS].iter().any(|&i| stirred(&at.input(i)))
            && {
                let lines = at.input(PROD_LINES);
                let output = at.input(LINE_OUTPUT);
                !lines.whole
                    && !lines.moved
                    && output.complete() == self.output_was_complete
                    && (!output.complete() || (!output.whole && !output.moved))
            };
        if can_delta {
            self.update_delta(at);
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

    fn joined(&mut self, missed: bool) {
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
        self.missed |= missed || std::mem::take(&mut self.stale);
        self.synced = false;
        self.refused = true;
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.held.export(HELD, out, put_summary) && self.banked.export(BANKED, out, put_summary) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, handover::KEYS, HELD, BANKED, SCALARS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the production lines' loose fields are not one record".to_owned());
        };
        let (stale, missed) = handover::read("production lines' fields", bytes, |r| Ok((r.bool()?, r.bool()?)))?;
        self.stale = stale;
        self.missed = missed;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.refused = self.shown.is_missing();
        self.kept_held = self.stale || self.refused;
        self.held.import(HELD, records, summary_of)?;
        self.banked.import(BANKED, records, summary_of)?;
        self.synced = false;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let own = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let held = self.held.changed(HELD, out, put_summary);
        let banked = self.banked.changed(BANKED, out, put_summary);
        let keyed = self.keyed.changed(out);
        own && shown && held && banked && keyed
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        let need_held = self.stale || self.refused;
        self.banked.export_packed(BANKED, out, put_summary) && (!need_held || self.held.export_packed(HELD, out, put_summary))
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, BANKED, HELD])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the production lines' loose fields are not one record".to_owned());
        };
        let (stale, missed) = handover::read("production lines' fields", bytes, |r| Ok((r.bool()?, r.bool()?)))?;
        self.stale = stale;
        self.missed = missed;
        self.banked.import_packed(BANKED, records, summary_of)?;
        let has_held = handover::of(records, HELD).next().is_some();
        if has_held {
            self.held.import_packed(HELD, records, summary_of)?;
        }
        self.kept_held = has_held;
        self.told.import();
        self.synced = false;
        self.refused = true;
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let own = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let banked = self.banked.changed_packed(BANKED, out, put_summary);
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
        own && banked && held
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
