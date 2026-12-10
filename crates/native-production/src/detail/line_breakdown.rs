use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Scripted, Shape, Shown, State};
use game_model::production_detail::{
    CountryModifiersInput, LineBreakdownInputs, LineModifiersInput, LineRunInput, ModifierNode, ModifierTree, decode_country_modifiers, decode_line_modifiers, encode_country_modifiers,
    encode_line_modifiers,
};
use replay_data::rows::{ProductionModifierTree, TableId};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Text, TextValue};

use crate::organisations::{OrgColumns, lookup_organisation, stirred};

pub const MIO: ColumnSpec = ColumnSpec::new("mio", CellKind::Text, "Assigned military industrial organisation name for a production line, or not applicable when none is assigned").label("MIO");
pub const PAYLOAD: ColumnSpec = ColumnSpec::new("payload", CellKind::Text, "Encoded country modifier trees or production line breakdown operands").label("Payload");

const COLUMNS: [ColumnSpec; 3] = [NAME, MIO, PAYLOAD];

pub static LINE_BREAKDOWN: Descriptor = Descriptor {
    name: "production.line-breakdown",
    version: 1,
    title: "Production line breakdown",
    shape: Shape::Table,
    key: "Country modifier rows C/TAG#slot and production line rows L/TAG#slot/handle for every active production line at the hour",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag, CountryLinks or ProductionLines is not complete. Missing ProductionLineModifiers or CountryProductionModifiers keeps each line's witnessed efficiency and daily output while recording the refusal reason for the remaining factor groups",
};

const FIRST: usize = HOLDER_TABLES.len();
const LEXICAL: usize = FIRST + 1;
const LINKS: usize = FIRST + 3;
const PROD_LINES: usize = FIRST + designs::INPUTS.len();
const LINE_MODS: usize = PROD_LINES + 1;
const COUNTRY_MODS: usize = PROD_LINES + 2;
const ORGS: usize = PROD_LINES + 3;

const LINE_FIELDS: [&str; 7] = ["country", "variant", "mio", "active_factories", "max_factories", "efficiency_raw", "speed_raw"];
const LINE_MOD_FIELDS: [&str; 10] = [
    "organisation",
    "resource_penalty_raw",
    "organisation_dirty",
    "bonuses",
    "factory_efficiencies",
    "naval_efficiency",
    "naval_output",
    "licensed",
    "conversion_output",
    "refit_output",
];
const COUNTRY_MOD_FIELDS: [&str; 9] = ["power_raw", "base_start", "base_cap", "gain_raw", "balance_raw", "factory_speed", "trees", "retention", "conversion_raw"];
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
    Input { table: TableId::ProductionLineModifiers, columns: &LINE_MOD_FIELDS, keyed: true },
    Input { table: TableId::CountryProductionModifiers, columns: &COUNTRY_MOD_FIELDS, keyed: true },
    Input { table: TableId::IndustrialOrganisations, columns: &ORG_FIELDS, keyed: true },
];

pub static QUERY: Dataset = Dataset {
    descriptor: &LINE_BREAKDOWN,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(LineBreakdownFold::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), Arc::clone(&facts.scripted)), facts, QUERY.inputs),
};

const NO_MIO: &str = "No MIO assigned";
const LINE_MODS_ABSENT: &str = "This line's production modifiers were not recorded at this hour";
const COUNTRY_MODS_ABSENT: &str = "The country's production modifiers were not recorded at this hour";
const UNPLACED: &str = "Some production lines could not be placed on a country because no tag holds their country at this hour";

fn table_columns() -> Vec<Column> {
    COLUMNS.iter().map(|spec| Column::new(spec.key, spec.label)).collect()
}

struct Fields {
    country: usize,
    variant: usize,
    mio: usize,
    active: usize,
    max: usize,
    efficiency: usize,
    speed: usize,
    lm_org: usize,
    lm_res: usize,
    lm_dirty: usize,
    lm_bonuses: usize,
    lm_effs: usize,
    lm_naval_eff: usize,
    lm_naval_out: usize,
    lm_licensed: usize,
    lm_conv_out: usize,
    lm_refit_out: usize,
    cm_power: usize,
    cm_start: usize,
    cm_cap: usize,
    cm_gain: usize,
    cm_balance: usize,
    cm_speed: usize,
    cm_trees: usize,
    cm_retention: usize,
    cm_conversion: usize,
    link: usize,
    literal: usize,
}

impl Fields {
    fn new() -> Self {
        let c = fold::column;
        Self {
            country: c(TableId::ProductionLines, "country"),
            variant: c(TableId::ProductionLines, "variant"),
            mio: c(TableId::ProductionLines, "mio"),
            active: c(TableId::ProductionLines, "active_factories"),
            max: c(TableId::ProductionLines, "max_factories"),
            efficiency: c(TableId::ProductionLines, "efficiency_raw"),
            speed: c(TableId::ProductionLines, "speed_raw"),
            lm_org: c(TableId::ProductionLineModifiers, "organisation"),
            lm_res: c(TableId::ProductionLineModifiers, "resource_penalty_raw"),
            lm_dirty: c(TableId::ProductionLineModifiers, "organisation_dirty"),
            lm_bonuses: c(TableId::ProductionLineModifiers, "bonuses"),
            lm_effs: c(TableId::ProductionLineModifiers, "factory_efficiencies"),
            lm_naval_eff: c(TableId::ProductionLineModifiers, "naval_efficiency"),
            lm_naval_out: c(TableId::ProductionLineModifiers, "naval_output"),
            lm_licensed: c(TableId::ProductionLineModifiers, "licensed"),
            lm_conv_out: c(TableId::ProductionLineModifiers, "conversion_output"),
            lm_refit_out: c(TableId::ProductionLineModifiers, "refit_output"),
            cm_power: c(TableId::CountryProductionModifiers, "power_raw"),
            cm_start: c(TableId::CountryProductionModifiers, "base_start"),
            cm_cap: c(TableId::CountryProductionModifiers, "base_cap"),
            cm_gain: c(TableId::CountryProductionModifiers, "gain_raw"),
            cm_balance: c(TableId::CountryProductionModifiers, "balance_raw"),
            cm_speed: c(TableId::CountryProductionModifiers, "factory_speed"),
            cm_trees: c(TableId::CountryProductionModifiers, "trees"),
            cm_retention: c(TableId::CountryProductionModifiers, "retention"),
            cm_conversion: c(TableId::CountryProductionModifiers, "conversion_raw"),
            link: c(TableId::CountryLinks, "canonical_slot"),
            literal: c(TableId::LexicalTokens, "literal"),
        }
    }
}

pub struct LineBreakdownFold {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    scripted: Arc<Scripted>,
    hour: i32,
    designs: Designs,
    fields: Fields,
    org_cols: OrgColumns,
    shown: Shown<(u8, u32, u64)>,
    refused: bool,
}

impl LineBreakdownFold {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>, scripted: Arc<Scripted>) -> Self {
        Self {
            scripted,
            hour: 0,
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            names,
            definitions,
            fields: Fields::new(),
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

    fn read_line_mods(&self, mods: &In<'_>, handle: u64) -> Result<LineModifiersInput, String> {
        if !mods.complete() {
            return Err(mods.refusal(TableId::ProductionLineModifiers));
        }
        let Some(slot) = mods.find(u128::from(handle)) else {
            return Err(LINE_MODS_ABSENT.to_owned());
        };
        let bonuses = mods
            .opaque::<[i64; 7]>(self.fields.lm_bonuses, slot)
            .ok_or_else(|| "Production line bonuses were not recorded".to_owned())?
            .map_err(|e| e.to_string())?;
        let factory_efficiencies = mods
            .opaque::<Vec<i64>>(self.fields.lm_effs, slot)
            .ok_or_else(|| "Factory efficiencies were not recorded".to_owned())?
            .map_err(|e| e.to_string())?;
        let flag = |col: usize| mods.number(col, slot).is_some_and(|v| v != 0);
        Ok(LineModifiersInput {
            organisation: mods.number(self.fields.lm_org, slot).unwrap_or(0) as u64,
            resource_penalty_raw: mods.number(self.fields.lm_res, slot).unwrap_or(0),
            organisation_dirty: flag(self.fields.lm_dirty),
            licensed: flag(self.fields.lm_licensed),
            conversion_output: flag(self.fields.lm_conv_out),
            refit_output: flag(self.fields.lm_refit_out),
            naval_efficiency: flag(self.fields.lm_naval_eff),
            naval_output: flag(self.fields.lm_naval_out),
            bonuses,
            factory_efficiencies,
        })
    }

    fn read_country_mods(&self, cmods: &In<'_>, raw_country: u32) -> Result<CountryModifiersInput, String> {
        if !cmods.complete() {
            return Err(cmods.refusal(TableId::CountryProductionModifiers));
        }
        let Some(slot) = cmods.find(u128::from(raw_country)) else {
            return Err(COUNTRY_MODS_ABSENT.to_owned());
        };
        let factory_speed = cmods
            .opaque::<[i64; 4]>(self.fields.cm_speed, slot)
            .ok_or_else(|| "Country factory speeds were not recorded".to_owned())?
            .map_err(|e| e.to_string())?;
        let retention = cmods
            .opaque::<[i64; 4]>(self.fields.cm_retention, slot)
            .ok_or_else(|| "Country switch retention parameters were not recorded".to_owned())?
            .map_err(|e| e.to_string())?;
        let raw_trees = cmods
            .opaque::<Vec<ProductionModifierTree>>(self.fields.cm_trees, slot)
            .ok_or_else(|| "Country production modifier trees were not recorded".to_owned())?
            .map_err(|e| e.to_string())?;
        let trees = raw_trees
            .into_iter()
            .map(|t| ModifierTree {
                key: t.key,
                failure: t.failure,
                nodes: t
                    .nodes
                    .into_iter()
                    .map(|n| {
                        let name = match std::str::from_utf8(&n.name).ok().and_then(|key| self.names.get(key).ok().flatten()) {
                            Some(resolved) => resolved.into_bytes(),
                            None => n.name,
                        };
                        ModifierNode { children: n.children, value: n.value, name }
                    })
                    .collect(),
            })
            .collect();
        Ok(CountryModifiersInput {
            power_raw: cmods.number(self.fields.cm_power, slot).unwrap_or(0),
            base_start: cmods.number(self.fields.cm_start, slot).unwrap_or(0) as i32,
            base_cap: cmods.number(self.fields.cm_cap, slot).unwrap_or(0) as i32,
            gain_raw: cmods.number(self.fields.cm_gain, slot).unwrap_or(0),
            balance_raw: cmods.number(self.fields.cm_balance, slot).unwrap_or(0),
            factory_speed,
            retention,
            conversion_raw: cmods.number(self.fields.cm_conversion, slot).unwrap_or(0),
            trees,
        })
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (lines, lmods, cmods, orgs, links, lexical) =
            (at.input(PROD_LINES), at.input(LINE_MODS), at.input(COUNTRY_MODS), at.input(ORGS), at.input(LINKS), at.input(LEXICAL));
        let mut country_raw_for_slot: BTreeMap<u32, u32> = BTreeMap::new();
        let mut by_line: BTreeMap<(u32, u64), (RowKey, Vec<Cell>)> = BTreeMap::new();
        let mut unplaced: BTreeSet<u64> = BTreeSet::new();

        for (slot_row, key) in lines.rows() {
            let handle = key as u64;
            let raw_country = lines.number(self.fields.country, slot_row).unwrap_or(0) as u32;
            let Ok(country_slot) = self.designs.slot(at, raw_country) else {
                unplaced.insert(handle);
                continue;
            };
            let Some(country) = holders.country(country_slot) else {
                unplaced.insert(handle);
                continue;
            };
            country_raw_for_slot.entry(country_slot).or_insert(raw_country);
            let variant = lines.number(self.fields.variant, slot_row).unwrap_or(0) as u64;
            let design = self.designs.design(at, holders, variant);
            let mio_id = lines.number(self.fields.mio, slot_row).unwrap_or(0) as u64;
            let mio_name = if mio_id == 0 {
                TextValue::NotApplicable(reason(NO_MIO))
            } else {
                lookup_organisation(
                    &self.names,
                    &self.definitions,
                    (&self.scripted, self.hour),
                    holders,
                    &links,
                    self.fields.link,
                    &lexical,
                    self.fields.literal,
                    &orgs,
                    &self.org_cols,
                    mio_id,
                )
                .name
            };
            let run = LineRunInput {
                active_factories: lines.number(self.fields.active, slot_row).unwrap_or(0) as i32,
                max_factories: lines.number(self.fields.max, slot_row).unwrap_or(0) as i32,
                efficiency_raw: lines.number(self.fields.efficiency, slot_row).unwrap_or(0),
                speed_raw: lines.number(self.fields.speed, slot_row).unwrap_or(0),
                mio: mio_id,
            };
            let payload_cell = match self.read_line_mods(&lmods, handle) {
                Ok(m) => {
                    let encoded = encode_line_modifiers(&run, Some(&m));
                    Cell::Text(Text::new(encoded.as_str()).map_or_else(|_| TextValue::NotRecorded(reason("Empty line breakdown payload")), TextValue::Known))
                }
                Err(why) => {
                    let encoded = encode_line_modifiers(&run, None);
                    Cell::Text(Text::new(encoded.as_str()).map_or_else(
                        |_| TextValue::NotRecorded(reason(&why)),
                        |text| TextValue::Partial { text, reason: reason(&why), bound: Bound::Partial },
                    ))
                }
            };
            let row_key = RowKey::new(format!("L/{}/{handle}", country.key.as_str()));
            by_line.insert((country_slot, handle), (row_key, vec![design.name_cell(), Cell::Text(mio_name), payload_cell]));
        }

        self.shown.clear();
        for (country_slot, raw_country) in country_raw_for_slot {
            let Some(country) = holders.country(country_slot) else { continue };
            let c_payload = match self.read_country_mods(&cmods, raw_country) {
                Ok(cm) => {
                    let encoded = encode_country_modifiers(&cm);
                    Cell::Text(Text::new(encoded.as_str()).map_or_else(|_| TextValue::NotRecorded(reason("Empty country modifiers payload")), TextValue::Known))
                }
                Err(why) => Cell::Text(TextValue::NotRecorded(reason(&why))),
            };
            let row_key = RowKey::new(format!("C/{}", country.key.as_str()));
            self.shown.set((0, country_slot, 0), row_key, vec![country.cells[0].clone(), Cell::Empty, c_payload]);
        }
        for ((country_slot, handle), (row_key, cells)) in by_line {
            self.shown.set((1, country_slot, handle), row_key, cells);
        }
        let unplaced = u32::try_from(unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }
}

impl Fold for LineBreakdownFold {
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
        let moved = [PROD_LINES, LINE_MODS, COUNTRY_MODS, ORGS, LEXICAL, LINKS].iter().any(|&i| stirred(&at.input(i)));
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

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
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
}

pub fn parse_line_subject(subject: &str) -> Option<(&str, u64)> {
    let (holder, handle_str) = subject.rsplit_once('/')?;
    let handle = handle_str.parse::<u64>().ok()?;
    (!holder.is_empty()).then_some((holder, handle))
}

pub fn read_line_breakdown_inputs(state: &State, subject: &str, hour: i32) -> Result<LineBreakdownInputs, String> {
    if let Some(why) = state.missing.as_deref() {
        return Err(why.to_owned());
    }
    let Some((holder, handle)) = parse_line_subject(subject) else {
        return Err("Invalid production line subject".to_owned());
    };
    let table = &state.table;
    let (Some(c_name), Some(c_mio), Some(c_payload)) = (table.column(NAME.key), table.column(MIO.key), table.column(PAYLOAD.key)) else {
        return Err("The production-line-breakdown table lacks expected columns".to_owned());
    };
    let line_key = RowKey::new(format!("L/{subject}"));
    let Some(l_idx) = table.position(&line_key) else {
        let suffix = format!("/{handle}");
        let owned_elsewhere = table.rows().iter().any(|row| row.key.as_str().starts_with("L/") && row.key.as_str().ends_with(&suffix));
        return Err(if owned_elsewhere {
            "This production line is not the country's at this hour".to_owned()
        } else {
            "This production line does not exist at this hour".to_owned()
        });
    };
    let (line_name, line_name_reason) = match table.cell(l_idx, c_name) {
        Cell::Text(TextValue::Known(t)) => (Some(t.as_str().to_owned()), None),
        Cell::Text(TextValue::Partial { text, reason, .. }) => (Some(text.as_str().to_owned()), Some(reason.as_str().to_owned())),
        Cell::Text(TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason)) => (None, Some(reason.as_str().to_owned())),
        _ => (None, None),
    };
    let organisation = match table.cell(l_idx, c_mio) {
        Cell::Text(TextValue::Known(t)) | Cell::Text(TextValue::Partial { text: t, .. }) => Some(t.as_str().to_owned()),
        _ => None,
    };
    let (run, line_modifiers) = match table.cell(l_idx, c_payload) {
        Cell::Text(TextValue::Known(t)) => {
            let (run, mods) = decode_line_modifiers(t.as_str())?;
            (run, mods.ok_or_else(|| LINE_MODS_ABSENT.to_owned()))
        }
        Cell::Text(TextValue::Partial { text, reason, .. }) => {
            let (run, _) = decode_line_modifiers(text.as_str())?;
            (run, Err(reason.as_str().to_owned()))
        }
        Cell::Text(TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason)) => {
            return Err(reason.as_str().to_owned());
        }
        _ => return Err(LINE_MODS_ABSENT.to_owned()),
    };
    let c_key = RowKey::new(format!("C/{holder}"));
    let country_modifiers = match table.position(&c_key).map(|idx| table.cell(idx, c_payload)) {
        Some(Cell::Text(TextValue::Known(t))) => decode_country_modifiers(t.as_str()),
        Some(Cell::Text(TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason))) => Err(reason.as_str().to_owned()),
        _ => Err(COUNTRY_MODS_ABSENT.to_owned()),
    };
    let country_tag = holder.split_once('#').map_or(holder, |(tag, _)| tag).to_owned();
    Ok(LineBreakdownInputs { line_name, line_name_reason, country_tag, handle, hour, run, organisation, line_modifiers, country_modifiers })
}
