use std::sync::Arc;

use views::common::{COUNTRIES, FOLLOW, TOP, countries};
use views::series::{self, HOLDERS, Lines, Look};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Param, Program, Read, Slice, Stepping, View, When};
use widget_bars::{Bind, Parts};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::TimeChartModel;

use crate::losses::{ABSENT, BOTH, LOSSES, LOST, PERIOD_PARAM, SUNK_BY, part};
use crate::sunk_classes::{self, ATTRIBUTION_PARAM, SUNK_CLASSES};
use game_model::naval_losses::{CONVOYS, SHIPS};

pub const KIND: OptionSpec = OptionSpec {
    name: "kind",
    label: "Count",
    kind: OptionKind::Choice { choices: &[("ships", "Ships"), ("convoys", "Convoys"), ("both", "Ships and Convoys")], default: "both" },
};

pub const ATTRIBUTION: OptionSpec = OptionSpec {
    name: "attribution",
    label: "Count For",
    kind: OptionKind::Choice { choices: &[("lost", "Lost"), ("sunkBy", "Sunk By")], default: "lost" },
};

pub const PERIOD: OptionSpec = OptionSpec {
    name: "period",
    label: "Period",
    kind: OptionKind::Choice { choices: &[("running", "Running Total"), ("month", "Per Month")], default: "running" },
};

pub const NOTE: &str = "Counted when the game lists a sinking; a country is named as it was when the sinking was read.";

pub const SPLIT: OptionSpec = OptionSpec {
    name: "split",
    label: "Split Bars by Kind",
    kind: OptionKind::Toggle { default: false }.shown_when(When::equal(KIND.name, "both")),
};

const LINES_OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, KIND, ATTRIBUTION, PERIOD, views::chart::follow(true), views::chart::days(14), views::chart::END_LABELS, views::chart::FROM, views::chart::TO, views::chart::LOG];
const RACE_OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, KIND, ATTRIBUTION, PERIOD, SPLIT];
const MIX_OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, KIND, ATTRIBUTION, PERIOD, views::chart::MIX_CHART[0], views::chart::MIX_CHART[1]];

const LINES_READS: &[Read] = &[Read { dataset: &LOSSES, params: &[(PERIOD_PARAM.name, Param::Option(PERIOD.name))] }, HOLDERS];
const RACE_READS: &[Read] = &[Read { dataset: &LOSSES, params: &[(PERIOD_PARAM.name, Param::Option(PERIOD.name))] }];
const MIX_READS: &[Read] = &[Read {
    dataset: &SUNK_CLASSES,
    params: &[(ATTRIBUTION_PARAM.name, Param::Option(ATTRIBUTION.name)), (PERIOD_PARAM.name, Param::Option(PERIOD.name))],
}];

const fn look(measure: &'static str) -> Look {
    Look { measure, format: Format::Integer, decimals: 0, step: true, absent: ABSENT }
}

static LOOKS: [[Look; 3]; 2] = [
    [look("Ships Lost"), look("Convoys Lost"), look("Ships and Convoys Lost")],
    [look("Ships Sunk By"), look("Convoys Sunk By"), look("Ships and Convoys Sunk By")],
];

fn unit_of(kind: u8) -> &'static str {
    match kind {
        SHIPS => "Ships",
        CONVOYS => "Convoys",
        _ => "Ships and Convoys",
    }
}

pub fn selected(options: &Options) -> (&'static Look, u32) {
    let attribution = if options.choice(ATTRIBUTION.name) == "sunkBy" { SUNK_BY } else { LOST };
    let kind = match options.choice(KIND.name) {
        "ships" => SHIPS,
        "convoys" => CONVOYS,
        _ => BOTH,
    };
    (&LOOKS[usize::from(attribution)][usize::from(kind)], part(attribution, kind))
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let (look, part) = selected(options);
    series::chart(look, &Lines::part(options, beside, part), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let (look, part) = selected(options);
    series::step(look, &Lines::part(options, beside, part), slice, model, gains, hour)
}

fn race_bind(options: &Options) -> Bind {
    let attribution = if options.choice(ATTRIBUTION.name) == "sunkBy" { SUNK_BY } else { LOST };
    let kind = match options.choice(KIND.name) {
        "ships" => SHIPS,
        "convoys" => CONVOYS,
        _ => BOTH,
    };
    let split = options.toggle(SPLIT.name);
    let bind = match (attribution, kind, split) {
        (LOST, BOTH, true) => Bind::race_with_parts("lost", Parts::Prefix(Arc::from("lost:"))),
        (LOST, BOTH, false) => Bind::race("lost"),
        (LOST, SHIPS, _) => Bind::race("lost:ships"),
        (LOST, CONVOYS, _) => Bind::race("lost:convoys"),
        (SUNK_BY, BOTH, true) => Bind::race_with_parts("sunk", Parts::Prefix(Arc::from("sunk:"))),
        (SUNK_BY, BOTH, false) => Bind::race("sunk"),
        (SUNK_BY, SHIPS, _) => Bind::race("sunk:ships"),
        (SUNK_BY, CONVOYS, _) => Bind::race("sunk:convoys"),
        _ => Bind::race("lost"),
    };
    let measure = LOOKS[usize::from(attribution)][usize::from(kind)].measure;
    Bind {
        ranks: true,
        label: Some(Arc::from(measure)),
        unit: Some(Arc::from(unit_of(kind))),
        info: Some(Arc::from(NOTE)),
        ..countries(bind, options)
    }
}

fn mix_bind(options: &Options) -> Bind {
    let attribution = if options.choice(ATTRIBUTION.name) == "sunkBy" { SUNK_BY } else { LOST };
    let (kind, whole, parts) = match options.choice(KIND.name) {
        "ships" => (SHIPS, sunk_classes::SHIPS_COL.key, Parts::Prefix(Arc::from(sunk_classes::SHIP_PART_PREFIX))),
        "convoys" => (CONVOYS, sunk_classes::CONVOYS_COL.key, Parts::Columns(vec![Arc::from(sunk_classes::CONVOY_PART)])),
        _ => (BOTH, sunk_classes::BOTH_COL.key, Parts::Prefix(Arc::from(dataset::catalogue::PART))),
    };
    let measure = LOOKS[usize::from(attribution)][usize::from(kind)].measure;
    Bind {
        label: Some(Arc::from(measure)),
        unit: Some(Arc::from(unit_of(kind))),
        info: Some(Arc::from(NOTE)),
        ..views::common::mixed(Bind::shares(whole, parts), options)
    }
}

pub static LINES: View = View {
    kind: "naval-losses",
    view: "lines",
    title: "Naval Losses",
    group: "Navy",
    label: "Lines",
    family: Family::TimeChart,
    reads: LINES_READS,
    options: LINES_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: views::chart::trailing }),
};

pub static RACE: View = View {
    kind: "naval-losses",
    view: "race",
    title: "Naval Losses",
    group: "Navy",
    label: "Race",
    family: Family::Bars,
    reads: RACE_READS,
    options: RACE_OPTIONS,
    choose: None,
    program: Program::Bars(race_bind),
};

pub static MIX: View = View {
    kind: "naval-losses",
    view: "mix",
    title: "Naval Losses",
    group: "Navy",
    label: "Mix",
    family: Family::Bars,
    reads: MIX_READS,
    options: MIX_OPTIONS,
    choose: None,
    program: Program::Bars(mix_bind),
};
