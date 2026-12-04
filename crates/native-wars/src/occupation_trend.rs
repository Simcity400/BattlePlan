use views::common::COUNTRY;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, HOLDERS, Lines, Look, Names, Parts};

const LINES_OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, views::chart::follow(true), views::chart::days(21), views::chart::END_LABELS, views::chart::FROM, views::chart::TO, views::chart::LOG];
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::{Role, TimeChartModel};

use crate::occupiers::{ABSENT, COMPLIED, OCCUPIERS, RESISTANCE, RESISTED};

pub const LOOK: Look = Look { measure: "Average resistance", format: Format::Percent2, decimals: RESISTANCE.decimals, step: true, absent: ABSENT };
pub const MIX_LOOK: Look = Look { measure: "Average resistance and compliance", ..LOOK };

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&LOOK, &Lines::part(options, beside, RESISTED), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &Lines::part(options, beside, RESISTED), slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "occupation-trend",
    view: "lines",
    title: "Occupation trend",
    group: "Occupation",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &OCCUPIERS, params: &[] }, HOLDERS],
    options: LINES_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: views::chart::trailing }),
};

pub const MEASURE: OptionSpec = OptionSpec { name: "measure", label: "Measure", kind: OptionKind::Choice { choices: &[("resistance", "Resistance"), ("compliance", "Compliance"), ("both", "Both")], default: "resistance" } };

const BY_COLUMN: Parts = Parts::lines(Names::Columns(&OCCUPIERS));
const RESISTED_ONLY: Parts = Parts { drawn: &[(RESISTED, Role::Primary)], ..BY_COLUMN };
const COMPLIED_ONLY: Parts = Parts { drawn: &[(COMPLIED, Role::Primary)], ..BY_COLUMN };
const BOTH: Parts = Parts { drawn: &[(RESISTED, Role::Primary), (COMPLIED, Role::Comparison)], ..BY_COLUMN };

fn parts(options: &Options) -> &'static Parts {
    match options.choice(MEASURE.name) {
        "compliance" => &COMPLIED_ONLY,
        "both" => &BOTH,
        _ => &RESISTED_ONLY,
    }
}

fn mix(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&MIX_LOOK, &Lines::parts(options, beside, parts(options)), slice, hour)
}

fn mix_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&MIX_LOOK, &Lines::parts(options, beside, parts(options)), slice, model, gains, hour)
}

pub static MIX: View = View {
    kind: "occupation-trend",
    view: "mix",
    title: "Occupation trend",
    group: "Occupation",
    label: "Mix",
    family: Family::TimeChart,
    reads: &[Read { dataset: &OCCUPIERS, params: &[] }, HOLDERS],
    options: &[COUNTRY, MEASURE, views::chart::follow(false), views::chart::days(365), views::chart::END_LABELS, views::chart::FROM, views::chart::TO, views::chart::LOG],
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its occupation trend" }),
    program: Program::TimeChart(Stepping { project: mix, step: mix_step, trailing: views::chart::trailing }),
};
