use views::common::{COUNTRIES, COUNTRY, FOLLOW, TOP};
use views::series::{self, HOLDERS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Slice, Stepping, View};
use widget_data::Format;
use widget_data::model::{Paint, Valid};
use widget_models::time_chart::{Role, TimeChartModel};

use crate::occupation_trend_race::{DIGITS, RANK, format};
use crate::occupiers::{ABSENT, COMPLIED, HELD, OCCUPIERS, RESISTANCE, RESISTED, STATES};

pub const FACTS: &[series::Fact] = &[series::Fact { part: HELD, label: STATES.label, format: Format::Integer, decimals: 0 }];
pub(crate) const STATE_COUNT: widget_data::tooltip::SampleCount = widget_data::tooltip::SampleCount { label: STATES.label, singular: "state", plural: "states" };

pub(crate) const AVERAGE_RESISTANCE: &str = "Average Resistance";
pub(crate) const AVERAGE_COMPLIANCE: &str = "Average Compliance";
pub const LOOK: Look = Look { measure: AVERAGE_RESISTANCE, format: Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS), decimals: RESISTANCE.decimals, step: true, absent: ABSENT };
pub(crate) const MIX_LOOK: Look = Look { measure: "Average Resistance and Compliance", ..LOOK };

fn line_look(options: &Options) -> Look {
    let measure = match crate::occupation_trend_race::measures(options) {
        (_, Some(_)) => MIX_LOOK.measure,
        (COMPLIED, None) => AVERAGE_COMPLIANCE,
        _ => AVERAGE_RESISTANCE,
    };
    Look { measure, format: format(options), ..LOOK }
}

fn lines(options: &Options, beside: &Beside<'_>) -> Lines {
    match crate::occupation_trend_race::measures(options) {
        (first, Some(second)) => Lines::paired(options, beside, first, second, &OCCUPIERS),
        (first, None) => Lines::part(options, beside, first),
    }
    .with_sample(FACTS, &STATE_COUNT)
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(&line_look(options), &lines(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&line_look(options), &lines(options, beside), slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "occupation-trend",
    view: "lines",
    title: "Occupation Trend",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &OCCUPIERS, params: &[] }, HOLDERS],
    options: &[TOP, FOLLOW, COUNTRIES, MEASURE, RANK, DIGITS, views::chart::WINDOW, views::chart::END_LABELS, views::chart::FROM, views::chart::TO, views::chart::LOG, views::chart::LEGEND, views::chart::HIDDEN],
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: views::chart::trailing }),
};

pub const MEASURE: OptionSpec = OptionSpec { name: "measure", label: views::MEASURE, kind: OptionKind::Measure { choices: &[("resistance", "Resistance"), ("compliance", "Compliance"), ("both", "Both")], default: "resistance" } };

const BY_COLUMN: Parts = Parts::lines(Names::Arted(&OCCUPIERS, &[("GFX_resistance_icon", Paint::Series(1)), ("GFX_compliance_icon", Paint::Series(0))]));
const RESISTED_ONLY: Parts = Parts { drawn: &[(RESISTED, Role::Primary)], ..BY_COLUMN };
const COMPLIED_ONLY: Parts = Parts { drawn: &[(COMPLIED, Role::Primary)], ..BY_COLUMN };
const BOTH: Parts = Parts { drawn: &[(RESISTED, Role::Primary), (COMPLIED, Role::Comparison)], ..BY_COLUMN };
const BOTH_BY_COMPLIANCE: Parts = Parts { drawn: &[(COMPLIED, Role::Primary), (RESISTED, Role::Comparison)], ..BY_COLUMN };

fn parts(options: &Options) -> &'static Parts {
    match (options.choice(MEASURE.name), options.choice(RANK.name)) {
        ("compliance", _) => &COMPLIED_ONLY,
        ("both", "compliance") => &BOTH_BY_COMPLIANCE,
        ("both", _) => &BOTH,
        _ => &RESISTED_ONLY,
    }
}

fn mix_look(options: &Options) -> Look {
    Look { format: format(options), ..MIX_LOOK }
}

fn mix_lines(options: &Options, beside: &Beside<'_>) -> Lines {
    Lines::parts(options, beside, parts(options)).with_sample(FACTS, &STATE_COUNT)
}

fn mix(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(&mix_look(options), &mix_lines(options, beside), slice, hour)
}

fn mix_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&mix_look(options), &mix_lines(options, beside), slice, model, gains, hour)
}

pub static MIX: View = View {
    kind: "occupation-trend",
    view: "mix",
    title: "Occupation Trend",
    label: "Mix",
    family: Family::TimeChart,
    reads: &[Read { dataset: &OCCUPIERS, params: &[] }, HOLDERS],
    options: &[COUNTRY, MEASURE, RANK, DIGITS, views::chart::WINDOW, views::chart::END_LABELS, views::chart::FROM, views::chart::TO, views::chart::LOG, views::chart::LEGEND, views::chart::HIDDEN],
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its occupation trend" }),
    program: Program::TimeChart(Stepping { project: mix, step: mix_step, trailing: views::chart::trailing }),
};
