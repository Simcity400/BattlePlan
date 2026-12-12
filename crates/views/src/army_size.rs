use std::sync::Arc;

use dataset::State;
use dataset::catalogue::PART;
use widget_models::bars::{Bind, Parts};
use widget_data::model::Valid;
use widget_data::{Direction, Format, NumberFormat};
use widget_models::table::TableModel;

use crate::common::{COUNTRIES, FOLLOW, TOP, countries};
use crate::table::{Shown, TableLook, table};
use crate::{Family, OptionKind, OptionSpec, Options, Param, Program, Read, View, When};

pub const DETAIL: &str = "army:size";

pub const COUNT_FOR: OptionSpec = OptionSpec {
    name: "countFor",
    label: "Expeditionary Forces Count For",
    kind: OptionKind::Choice { choices: &[("owner", "Owner"), ("host", "Host")], default: "owner" },
};
pub const MEASURES: &[(&str, &str)] = &[
    ("manpower", "Fielded Manpower"),
    ("divisions", "Divisions"),
    ("battalions", "Line Battalions"),
    ("support", "Support Companies"),
    ("strength", "Strength"),
    ("equipment", "Equipment Value"),
];
pub const MEASURE: OptionSpec = OptionSpec { name: "measure", label: crate::MEASURE, kind: OptionKind::Choice { choices: MEASURES, default: "manpower" } };
pub const WITH_PARTS: &[&str] = &["battalions", "support", "equipment"];
pub const HAS_PARTS: When = When::one_of(MEASURE.name, WITH_PARTS);
const BY_TYPE: OptionSpec = OptionSpec { name: "byType", label: "Split Bars Into Parts", kind: OptionKind::Toggle { default: false }.shown_when(HAS_PARTS) };
const OPTIONS: &[OptionSpec] = &[MEASURE, COUNT_FOR, TOP, FOLLOW, COUNTRIES];
const MIX_MEASURE: OptionSpec = OptionSpec { kind: OptionKind::Choice { choices: MEASURES, default: "battalions" }, ..MEASURE };
const MIX_OPTIONS: &[OptionSpec] = &[MIX_MEASURE, COUNT_FOR, TOP, FOLLOW, COUNTRIES, crate::chart::MIX_CHART[0], crate::chart::MIX_CHART[1], crate::chart::LEGEND, crate::chart::HIDDEN];
const RACE_OPTIONS: &[OptionSpec] = &[MEASURE, COUNT_FOR, BY_TYPE, TOP, FOLLOW, COUNTRIES, crate::chart::legend_with(BY_TYPE.name), crate::chart::HIDDEN];
pub const READ: Read = Read {
    dataset: &dataset::catalogue::ARMY,
    params: &[("count", Param::Option("countFor")), ("parts", Param::Choice { option: "measure", map: dataset::army::PARTS_OF, otherwise: "none" })],
};
const READS: &[Read] = &[READ];
const TABLE_READS: &[Read] = &[READ, crate::series::LABELS];

pub fn has_parts(options: &Options) -> bool {
    WITH_PARTS.contains(&options.choice(MEASURE.name))
}

pub const NO_BREAKDOWN: &str = "No Breakdown";

pub const SHOW_BATTALIONS: &str = "Show Line Battalions";

pub fn broken_down() -> widget_data::body::Pick {
    widget_data::body::Pick::new(MEASURE.name, WITH_PARTS[0], SHOW_BATTALIONS)
}

pub fn no_breakdown(measure: &str) -> String {
    format!("{measure} has no breakdown: it is recorded per division, not per unit group or equipment type.")
}

pub struct Measured {
    pub column: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
    pub format: Format,
    pub decimals: u8,
    pub part: u32,
}

pub fn measured(options: &Options) -> Measured {
    let plain = |column, label, unit, part| Measured { column, label, unit, format: Format::Integer, decimals: 0, part };
    match options.choice(MEASURE.name) {
        "divisions" => plain("divisions", "Divisions", "Divisions", dataset::army::PART_DIVISIONS),
        "battalions" => plain("battalions", "Line Battalions", "Battalions", dataset::army::PART_BATTALIONS),
        "support" => plain("support", "Support Companies", "Companies", dataset::army::PART_SUPPORT),
        "strength" => Measured { format: Format::Number(NumberFormat::new(2)), decimals: 5, ..plain("strength", "Strength", "Strength", dataset::army::PART_STRENGTH) },
        "equipment" => Measured { decimals: dataset::army::EQUIPMENT_DECIMALS, ..plain("equipment", "Equipment Value", "IC", dataset::army::PART_EQUIPMENT) },
        _ => plain("manpower", "Fielded Manpower", "Manpower", dataset::army::PART_MANPOWER),
    }
}

fn labelled(base: Bind, measured: &Measured, o: &Options) -> Bind {
    Bind { label: Some(Arc::from(measured.label)), unit: Some(Arc::from(measured.unit)), format: Some(measured.format.clone()), detail: Some(Arc::from(DETAIL)), ..countries(base, o) }
}

fn race(o: &Options) -> Bind {
    let measured = measured(o);
    let base = if o.toggle(BY_TYPE.name) { Bind::race_with_parts(measured.column, Parts::Prefix(Arc::from(PART))) } else { Bind::race(measured.column) };
    Bind { ranks: true, summed: true, ..labelled(base, &measured, o) }
}

fn mix(o: &Options) -> Bind {
    let measured = measured(o);
    let nothing = (!has_parts(o)).then(|| widget_data::body::Empty::because(NO_BREAKDOWN, &no_breakdown(measured.label)).offering(Some(broken_down())));
    Bind { nothing, summed: true, ..crate::common::mixed(labelled(Bind::shares(measured.column, Parts::Prefix(Arc::from(PART))), &measured, o), o) }
}

pub static RACE: View = View {
    kind: "army-size",
    view: "race",
    title: "Army Size",
    group: "Army",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: RACE_OPTIONS,
    choose: None,
    program: Program::Bars(race),
};

pub static MIX: View = View {
    kind: "army-size",
    view: "mix",
    title: "Army Size",
    group: "Army",
    label: "Mix",
    family: Family::Bars,
    reads: READS,
    options: MIX_OPTIONS,
    choose: None,
    program: Program::Bars(mix),
};

const fn look(shown: &'static [Shown], sort: &'static str, missing: &'static str) -> TableLook {
    TableLook {
        who: "Country",
        countries: true,
        shown,
        sort: Some((sort, Direction::Descending)),
        ranked: true,
        absent: "The recording holds no army totals for this country at this hour.",
        missing,
        empty: "No Armies",
    hints: &[],
    noun: None,
        words: &[],
        why: None,
    }
}

fn table_look(options: &Options) -> TableLook {
    match options.choice(MEASURE.name) {
        "divisions" => look(&[Shown::Figure("divisions"), Shown::Family(PART)], "divisions", "Division counts were not recorded"),
        "battalions" => look(&[Shown::Figure("battalions"), Shown::Family(PART)], "battalions", "Line battalion counts were not recorded"),
        "support" => look(&[Shown::Figure("support"), Shown::Family(PART)], "support", "Support company counts were not recorded"),
        "strength" => look(&[Shown::Figure("strength"), Shown::Family(PART)], "strength", "Army strength was not recorded"),
        "equipment" => look(&[Shown::Figure("equipment"), Shown::Family(PART)], "equipment", "Equipment value was not recorded"),
        _ => look(&[Shown::Figure("manpower"), Shown::Family(PART)], "manpower", "Fielded manpower was not recorded"),
    }
}

fn army_table(options: &Options, state: &State, population: &crate::Population, beside: &crate::Beside<'_>, hour: i32) -> Result<Valid<TableModel>, crate::Blocked> {
    let model = table(&table_look(options), options, state, population, beside, hour)?;
    let measured = measured(options);
    let total = crate::table::column_total(state, measured.column, measured.format, measured.unit);
    Valid::new(model.into_model().totalled(total)).map_err(crate::not_built)
}

pub static TABLE: View = View {
    kind: "army-size",
    view: "table",
    title: "Army Size",
    group: "Army",
    label: "Table",
    family: Family::Table,
    reads: TABLE_READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(crate::Stamped::Table(army_table)),
};
