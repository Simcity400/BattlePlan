use std::sync::Arc;

use dataset::State;
use views::common::{COUNTRIES, FOLLOW, TOP, countries};
use views::series::{self, Drawn, HOLDERS, Lines, Look};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Param, Population, Program, Read, Slice, Stepping, View};
use widget_models::bars::{BarsModel, Bind, RatioTone};
use widget_data::model::Valid;
use widget_data::{Format, NumberFormat};
use widget_models::time_chart::{Role, TimeChartModel};

use crate::choices::{CAUSES, LOSS_CAUSES, LOSS_REGIONS, REGIONS};
use crate::losses::{ABSENT, CAUSE_PREFIX, DEALT_COL, DEALT_PART, LOSSES, TAKEN_COL, TAKEN_PART};
use crate::paired_bars::{self, PairedSpec};

pub const MEASURE: OptionSpec = OptionSpec {
    name: "measure",
    label: "Measure",
    kind: OptionKind::Choice { choices: &[("taken", "Own Losses"), ("dealt", "Enemy Losses")], default: "taken" },
};

pub const DETAIL: &str = "air:loss-causes";
pub const RANK_BY: OptionSpec = OptionSpec { name: MEASURE.name, label: "Rank By", kind: MEASURE.kind };

const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, MEASURE, REGIONS, CAUSES, views::chart::RATIO];
const LINES_OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, RANK_BY, REGIONS, CAUSES, views::chart::WINDOW, views::chart::END_LABELS, views::chart::FROM, views::chart::TO, views::chart::LOG, views::chart::LINES_LEGEND, views::chart::HIDDEN];
const BREAKDOWN_OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, REGIONS, CAUSES, views::chart::LEGEND, views::chart::HIDDEN];
const FILTERED: Read = Read { dataset: &LOSSES, params: &[("regions", Param::Rows("regions")), ("causes", Param::Rows("causes"))] };
const REGION_ROWS: Read = Read { dataset: &LOSS_REGIONS, params: &[] };
const CAUSE_ROWS: Read = Read { dataset: &LOSS_CAUSES, params: &[] };
const READS: &[Read] = &[FILTERED, HOLDERS, REGION_ROWS, CAUSE_ROWS];
const BAR_READS: &[Read] = &[FILTERED, REGION_ROWS, CAUSE_ROWS];

static LOOK: Look = Look { measure: "Air Kills & Losses", format: Format::Integer, decimals: 5, step: true, absent: ABSENT };

pub const DRAWN: &[Drawn] = &[(DEALT_PART, Role::Primary, DEALT_COL.label), (TAKEN_PART, Role::Comparison, TAKEN_COL.label)];

fn lines(options: &Options, beside: &Beside<'_>) -> Lines {
    let rank = if options.choice(RANK_BY.name) == "dealt" { DEALT_PART } else { TAKEN_PART };
    Lines::ranked(options, beside, DRAWN, rank)
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(&LOOK, &lines(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&LOOK, &lines(options, beside), slice, model, gains, hour)
}

fn rank_column(options: &Options) -> &'static str {
    if options.choice(MEASURE.name) == "dealt" { DEALT_COL.key } else { TAKEN_COL.key }
}

fn pair_spec(options: &Options) -> PairedSpec {
    PairedSpec {
        left_col: TAKEN_COL.key,
        right_col: DEALT_COL.key,
        rank_col: rank_column(options),
        left_label: TAKEN_COL.label,
        right_label: DEALT_COL.label,
        unit: "Aircraft",
        format: Format::Number(NumberFormat::new(0)),
        ratio: Some(RatioTone::HigherIsBetter),
        no_row: ABSENT,
    }
}

fn linked(state: &State, model: Valid<BarsModel>) -> Result<Valid<BarsModel>, views::Blocked> {
    widget_models::bars::linked(model, DETAIL, |key| state.table.position(key).is_some()).map_err(views::not_built)
}

fn butterfly(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    linked(state, paired_bars::project(&pair_spec(options), options, state, population, beside, hour)?)
}

fn breakdown_bind(options: &Options) -> Bind {
    Bind { unit: Some(Arc::from("Aircraft")), ..countries(Bind::stacked(TAKEN_COL.key, CAUSE_PREFIX), options) }
}

fn breakdown(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let population = widget_models::bars::Population { refused: population.refused.clone(), unplaced: population.unplaced, breakdown: population.breakdown.clone() };
    let model = widget_models::bars::project_population(&views::common::followed(breakdown_bind(options), options, beside), &state.table, &population, hour).map_err(|e| e.to_string()).map_err(views::not_recorded)?;
    linked(state, model)
}

pub static LINES: View = View {
    kind: "air-kills-losses",
    view: "lines",
    title: "Air Kills & Losses",
    group: "Air",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: LINES_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: views::chart::trailing }),
};

pub static BUTTERFLY: View = View {
    kind: "air-kills-losses",
    view: "butterfly",
    title: "Air Kills & Losses",
    group: "Air",
    label: "Butterfly",
    family: Family::Bars,
    reads: BAR_READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(butterfly)),
};

pub static BREAKDOWN: View = View {
    kind: "air-kills-losses",
    view: "breakdown",
    title: "Air Kills & Losses",
    group: "Air",
    label: "Loss Causes",
    family: Family::Bars,
    reads: BAR_READS,
    options: BREAKDOWN_OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(breakdown)),
};
