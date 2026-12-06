use std::sync::Arc;

use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::Input;
use dataset::stream::StreamDataset;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Instance, ParamSpec, Shape};
use replay_data::rows::{TableId, TerritoryTotalRow};
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::{Family, OptionKind, OptionSpec, Options, Param, Program, Read, View};
use widget_bars::Bind;

pub const ABSENT: &str = "TerritoryTotals holds no row for this country at this hour";

pub const STATES: ColumnSpec = ColumnSpec::new("states", CellKind::Value, "Territory measure counted for the country").label("States Controlled").unit("States");

pub const MEASURE_PARAM: ParamSpec = ParamSpec {
    name: "measure",
    choices: &["states", "provinces", "victoryPoints", "area"],
    default: "states",
    meaning: "Which territorial measure to read: states, provinces, victory points or map area",
};

pub const RULE_PARAM: ParamSpec = ParamSpec {
    name: "rule",
    choices: &["controlled", "owned", "occupied"],
    default: "controlled",
    meaning: "Which territorial rule to count: controlled, owned or occupied",
};

pub const BREAKDOWN_RULE_PARAM: ParamSpec = ParamSpec {
    name: "rule",
    choices: &["controlled", "owned"],
    default: "controlled",
    meaning: "Which territorial rule to count: controlled or owned",
};

pub const MEASURE: OptionSpec = OptionSpec {
    name: "measure",
    label: "Measure",
    kind: OptionKind::Choice {
        choices: &[("states", "States"), ("provinces", "Provinces"), ("victoryPoints", "Victory Points"), ("area", "Map Area")],
        default: "states",
    },
};

pub const RULE: OptionSpec = OptionSpec {
    name: "rule",
    label: "Rule",
    kind: OptionKind::Choice {
        choices: &[("controlled", "Controlled"), ("owned", "Owned"), ("occupied", "Occupied")],
        default: "controlled",
    },
};

pub const BREAKDOWN_RULE: OptionSpec = OptionSpec {
    name: "rule",
    label: "Rule",
    kind: OptionKind::Choice { choices: &[("controlled", "Controlled"), ("owned", "Owned")], default: "controlled" },
};

#[derive(Clone, Copy, Debug)]
pub struct MeasureInfo {
    pub field: &'static str,
    pub label: &'static str,
    pub verb: &'static str,
    pub unit: &'static str,
    pub symbol: bool,
    pub missing: &'static str,
    pub not_recorded: &'static str,
    pub world_not_recorded: &'static str,
}

pub const fn info(measure: &str, rule: &str) -> MeasureInfo {
    let m = measure.as_bytes();
    let r = rule.as_bytes();
    match (m, r) {
        (b"states", b"owned") => MeasureInfo {
            field: "owned_states",
            label: "States Owned",
            verb: "Owned",
            unit: "States",
            symbol: false,
            missing: "The count of states owned was not recorded",
            not_recorded: "The count of states owned was not recorded at this hour",
            world_not_recorded: "The world's count of states owned was not recorded at this hour",
        },
        (b"states", b"occupied") => MeasureInfo {
            field: "occupied_states",
            label: "States Occupied",
            verb: "Occupied",
            unit: "States",
            symbol: false,
            missing: "The count of states occupied was not recorded",
            not_recorded: "The count of states occupied was not recorded at this hour",
            world_not_recorded: "The world's count of occupied states was not recorded at this hour",
        },
        (b"provinces", b"owned") => MeasureInfo {
            field: "owned_provinces",
            label: "Provinces Owned",
            verb: "Owned",
            unit: "Provinces",
            symbol: false,
            missing: "The count of provinces owned was not recorded",
            not_recorded: "The count of provinces owned was not recorded at this hour",
            world_not_recorded: "The world's count of provinces owned was not recorded at this hour",
        },
        (b"provinces", b"occupied") => MeasureInfo {
            field: "occupied_provinces",
            label: "Provinces Occupied",
            verb: "Occupied",
            unit: "Provinces",
            symbol: false,
            missing: "The count of provinces occupied was not recorded",
            not_recorded: "The count of provinces occupied was not recorded at this hour",
            world_not_recorded: "The world's count of occupied provinces was not recorded at this hour",
        },
        (b"provinces", _) => MeasureInfo {
            field: "controlled_provinces",
            label: "Provinces Controlled",
            verb: "Controlled",
            unit: "Provinces",
            symbol: false,
            missing: "The count of provinces controlled was not recorded",
            not_recorded: "The count of provinces controlled was not recorded at this hour",
            world_not_recorded: "The world's count of provinces controlled was not recorded at this hour",
        },
        (b"victoryPoints", b"owned") => MeasureInfo {
            field: "owned_victory_points",
            label: "Victory Points Owned",
            verb: "Owned",
            unit: "VP",
            symbol: true,
            missing: "The count of victory points owned was not recorded",
            not_recorded: "The count of victory points owned was not recorded at this hour",
            world_not_recorded: "The world's count of victory points owned was not recorded at this hour",
        },
        (b"victoryPoints", b"occupied") => MeasureInfo {
            field: "occupied_victory_points",
            label: "Victory Points Occupied",
            verb: "Occupied",
            unit: "VP",
            symbol: true,
            missing: "The count of victory points occupied was not recorded",
            not_recorded: "The count of victory points occupied was not recorded at this hour",
            world_not_recorded: "The world's count of occupied victory points was not recorded at this hour",
        },
        (b"victoryPoints", _) => MeasureInfo {
            field: "controlled_victory_points",
            label: "Victory Points Controlled",
            verb: "Controlled",
            unit: "VP",
            symbol: true,
            missing: "The count of victory points controlled was not recorded",
            not_recorded: "The count of victory points controlled was not recorded at this hour",
            world_not_recorded: "The world's count of victory points controlled was not recorded at this hour",
        },
        (b"area", b"owned") => MeasureInfo {
            field: "owned_area",
            label: "Map Area Owned",
            verb: "Owned",
            unit: "Map Cells",
            symbol: false,
            missing: "The owned map area was not recorded",
            not_recorded: "The owned map area was not recorded at this hour",
            world_not_recorded: "The world's owned map area was not recorded at this hour",
        },
        (b"area", b"occupied") => MeasureInfo {
            field: "occupied_area",
            label: "Map Area Occupied",
            verb: "Occupied",
            unit: "Map Cells",
            symbol: false,
            missing: "The occupied map area was not recorded",
            not_recorded: "The occupied map area was not recorded at this hour",
            world_not_recorded: "The world's occupied map area was not recorded at this hour",
        },
        (b"area", _) => MeasureInfo {
            field: "controlled_area",
            label: "Map Area Controlled",
            verb: "Controlled",
            unit: "Map Cells",
            symbol: false,
            missing: "The controlled map area was not recorded",
            not_recorded: "The controlled map area was not recorded at this hour",
            world_not_recorded: "The world's controlled map area was not recorded at this hour",
        },
        _ => MeasureInfo {
            field: "controlled_states",
            label: "States Controlled",
            verb: "Controlled",
            unit: "States",
            symbol: false,
            missing: "The count of states controlled was not recorded",
            not_recorded: "The count of states controlled was not recorded at this hour",
            world_not_recorded: "The world's count of states controlled was not recorded at this hour",
        },
    }
}

pub const ALL_TOTAL_COLUMNS: [&str; 12] = [
    "controlled_states",
    "owned_states",
    "occupied_states",
    "controlled_provinces",
    "owned_provinces",
    "occupied_provinces",
    "controlled_victory_points",
    "owned_victory_points",
    "occupied_victory_points",
    "controlled_area",
    "owned_area",
    "occupied_area",
];

const INPUTS: &[Input] = &[Input { table: TableId::TerritoryTotals, columns: &ALL_TOTAL_COLUMNS, keyed: false }];

pub static TERRITORY: Descriptor = Descriptor {
    name: "world.territory",
    version: 1,
    title: "Territory by country",
    shape: Shape::Series,
    key: "The country's holder slot, as the recording keys its territory totals (the slot of world.countries' TAG#slot rows, which give its name, colour and flag); the recording's whole-world row is not a country and is never shown",
    columns: &[STATES],
    cadence: Cadence::Hourly,
    content: false,
    params: &[MEASURE_PARAM, RULE_PARAM],
    missing: "A count the recording does not hold is not recorded; a country without a row is absent from the hour, never zero; the hour is dark while TerritoryTotals is not complete",
};

const fn part_of(measure: &str, rule: &str) -> [Part; 1] {
    let meta = info(measure, rule);
    [Part::new(meta.field, meta.missing)]
}

static PARTS: [[Part; 1]; 12] = [
    part_of("states", "owned"),
    part_of("states", "occupied"),
    part_of("provinces", "owned"),
    part_of("provinces", "occupied"),
    part_of("provinces", "controlled"),
    part_of("victoryPoints", "owned"),
    part_of("victoryPoints", "occupied"),
    part_of("victoryPoints", "controlled"),
    part_of("area", "owned"),
    part_of("area", "occupied"),
    part_of("area", "controlled"),
    part_of("states", "controlled"),
];

pub fn series_for(instance: &Instance) -> CountrySeries {
    let meta = info(instance.params.get(MEASURE_PARAM.name).unwrap_or("states"), instance.params.get(RULE_PARAM.name).unwrap_or("controlled"));
    CountrySeries {
        descriptor: &TERRITORY,
        inputs: INPUTS,
        key: Key::Slot,
        parts: PARTS.iter().find(|parts| parts[0].value == meta.field).unwrap_or(&PARTS[11]),
        holders_first: false,
        absent: ABSENT,
        skip: &[TerritoryTotalRow::WORLD as u64],
    }
}

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &TERRITORY,
    inputs: INPUTS,
    key: Key::Slot,
    parts: &[Part::new("controlled_states", "The count of states controlled was not recorded")],
    holders_first: false,
    absent: ABSENT,
    skip: &[TerritoryTotalRow::WORLD as u64],
};

pub static DATASET: StreamDataset = SERIES.dataset(|instance, _| series_for(instance).open());

const RACE_OPTIONS: &[OptionSpec] = &[MEASURE, RULE, TOP, FOLLOW, COUNTRIES];
pub const READS: &[Read] = &[
    Read { dataset: &TERRITORY, params: &[("measure", Param::Option("measure")), ("rule", Param::Option("rule"))] },
    views::series::LABELS,
];

fn race(o: &Options) -> Bind {
    let meta = info(o.choice(MEASURE.name), o.choice(RULE.name));
    Bind {
        ranks: true,
        label: Some(Arc::from(meta.label)),
        unit: Some(Arc::from(meta.unit)),
        ..views::common::countries(Bind::race(STATES.key), o)
    }
}

pub static RACE: View = View {
    kind: "territory",
    view: "race",
    title: "Territory",
    group: "World",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: RACE_OPTIONS,
    choose: None,
    program: Program::Bars(race),
};
