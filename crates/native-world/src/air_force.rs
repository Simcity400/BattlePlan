use std::sync::Arc;

use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::Input;
use dataset::stream::StreamDataset;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Instance, ParamSpec, Shape};
use replay_data::rows::TableId;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::{Family, OptionKind, OptionSpec, Options, Param, Program, Read, View, When};
use widget_models::bars::{Bind, Parts};

pub const ABSENT: &str = "Air force figures were not recorded for this country at this hour";

pub const PLANES: ColumnSpec = ColumnSpec::new("planes", CellKind::Value, "Aircraft in the country's air wings, or its air wings when the measure is wings, counted for the roster owner or for the country the wings fight for as the ownership param says").label("Aircraft").unit("Aircraft");

pub const MEASURE_PARAM: ParamSpec = ParamSpec { name: "measure", choices: &["planes", "wings"], default: "planes", meaning: "Whether the count is of aircraft in air wings or of air wings" };
pub(crate) const OWNERSHIP_PARAM: ParamSpec = ParamSpec {
    name: "ownership",
    choices: &["roster", "effective"],
    default: "roster",
    meaning: "Whether a wing counts for the country whose roster holds it or for the country it fights for",
};

pub const MEASURE: OptionSpec = OptionSpec {
    name: "measure",
    label: views::MEASURE,
    kind: OptionKind::Measure { choices: &[("planes", "Aircraft"), ("wings", "Air Wings"), ("manpower", "Manpower"), ("equipment", "Equipment Value")], default: "planes" },
};
pub const OWNERSHIP: OptionSpec = OptionSpec {
    name: "ownership",
    label: "Count For",
    kind: OptionKind::Choice { choices: &[("roster", "Roster Owner"), ("effective", "Country It Fights For")], default: "roster" },
};
pub const WITH_PARTS: &[&str] = views::AIR_WITH_PARTS;
pub const HAS_PARTS: When = When::one_of(MEASURE.name, WITH_PARTS);
pub const SPLIT: OptionSpec = OptionSpec { name: "split", label: "Split Bars By Aircraft Type", kind: OptionKind::Toggle { default: false }.shown_when(HAS_PARTS) };
pub(crate) const PARAMS: &[(&str, Param)] = &[("measure", Param::Option("measure")), ("ownership", Param::Option("ownership"))];
pub const OPTIONS: &[OptionSpec] = &[MEASURE, OWNERSHIP, TOP, FOLLOW, COUNTRIES];
pub const MIX_OPTIONS: &[OptionSpec] = &[MEASURE, OWNERSHIP, TOP, FOLLOW, COUNTRIES, views::chart::MIX_CHART[0], views::chart::MIX_CHART[1], views::chart::LEGEND, views::chart::HIDDEN];
pub const RACE_OPTIONS: &[OptionSpec] = &[MEASURE, OWNERSHIP, SPLIT, TOP, FOLLOW, COUNTRIES, views::chart::legend_with(SPLIT.name), views::chart::HIDDEN];

pub struct Counted {
    pub field: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
}

pub fn counted(measure: &str, ownership: &str) -> Counted {
    let wings = measure == "wings";
    let field = match (wings, ownership == "effective") {
        (false, false) => "roster_planes",
        (true, false) => "roster_wings",
        (false, true) => "effective_planes",
        (true, true) => "effective_wings",
    };
    match measure {
        "wings" => Counted { field, label: "Air Wings", unit: "Air Wings" },
        "manpower" => Counted { field, label: "Manpower", unit: "Manpower" },
        "equipment" => Counted { field, label: "Equipment Value", unit: "IC" },
        _ => Counted { field, label: "Aircraft", unit: "Aircraft" },
    }
}

pub(crate) fn counted_by(options: &Options) -> Counted {
    counted(options.choice(MEASURE.name), options.choice(OWNERSHIP.name))
}

pub const TOTAL_COLUMNS: [&str; 4] = ["roster_planes", "roster_wings", "effective_planes", "effective_wings"];

pub(crate) static AIR_FORCE: Descriptor = Descriptor {
    name: "air.force-size",
    version: 1,
    title: "Air force size by country",
    shape: Shape::Series,
    key: "The country's holder slot, as the recording keys its air force totals (the slot of world.countries' TAG#slot rows, which give its name, colour and flag)",
    columns: &[PLANES],
    cadence: Cadence::Hourly,
    content: false,
    params: &[MEASURE_PARAM, OWNERSHIP_PARAM],
    missing: "A count the recording does not hold is not recorded; a country without a row is absent from the hour, never zero; the hour is dark while AirForceTotals is not complete",
};

const INPUTS: &[Input] = &[Input { table: TableId::AirForceTotals, columns: &TOTAL_COLUMNS, keyed: false }];

static TOTAL_PARTS: [[Part; 1]; 4] = [
    [Part::new("roster_planes", "The aircraft count was not recorded")],
    [Part::new("roster_wings", "The air wing count was not recorded")],
    [Part::new("effective_planes", "The aircraft count was not recorded")],
    [Part::new("effective_wings", "The air wing count was not recorded")],
];

pub(crate) fn series_for(instance: &Instance) -> CountrySeries {
    let field = counted(instance.params.get(MEASURE_PARAM.name).unwrap_or("planes"), instance.params.get(OWNERSHIP_PARAM.name).unwrap_or("roster")).field;
    CountrySeries { parts: TOTAL_PARTS.iter().find(|parts| parts[0].value == field).unwrap_or(&TOTAL_PARTS[0]), ..SERIES }
}

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &AIR_FORCE,
    inputs: INPUTS,
    key: Key::Slot,
    parts: &TOTAL_PARTS[0],
    holders_first: false,
    absent: ABSENT,
    skip: &[],
};

pub static DATASET: StreamDataset = SERIES.dataset(|instance, _| series_for(instance).open(), series_for);

fn race(options: &Options) -> Bind {
    let counted = counted_by(options);
    let base = if options.toggle(SPLIT.name) {
        Bind::race_with_parts(PLANES.key, Parts::Prefix(Arc::from(dataset::catalogue::PART)))
    } else {
        Bind::race(PLANES.key)
    };
    Bind { ranks: true, summed: true, label: Some(Arc::from(counted.label)), unit: Some(Arc::from(counted.unit)), ..views::common::countries(base, options) }
}

pub static RACE: View = View {
    kind: "air-force-size",
    view: "race",
    title: "Air Force Size",
    label: "Race",
    family: Family::Bars,
    reads: &[Read { dataset: &crate::air_force_parts::AIR_FORCE_PARTS, params: PARAMS }],
    options: RACE_OPTIONS,
    choose: None,
    program: Program::Bars(race),
};
