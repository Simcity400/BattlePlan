use views::army_size::{COUNT_FOR, MEASURES, READ, has_parts, measured};
use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Slice, Stepping, View};
use widget_core::model::Valid;
use widget_time_chart::{Form, TimeChartModel};

pub const MEASURE: OptionSpec = OptionSpec { kind: OptionKind::Choice { choices: MEASURES, default: "battalions" }, ..views::army_size::MEASURE };

const CHART: [OptionSpec; 6] = views::chart::area_counts(views::chart::COUNT);

const OPTIONS: &[OptionSpec] = &[COUNTRY, MEASURE, COUNT_FOR, CHART[0], CHART[1], CHART[2], CHART[3], CHART[4], CHART[5]];

const READS: &[Read] = &[READ, HOLDERS, READ];

const PARTS: Parts = Parts { names: Names::Family(&dataset::catalogue::ARMY), form: Form::Stacked, area: true, drawn: &[] };

pub fn no_breakdown(measure: &str) -> String {
    format!("{measure} has no breakdown: it is recorded per division, not per unit group or equipment type.")
}

fn breakdown(options: &Options, beside: &Beside<'_>) -> (Look, Lines) {
    let measured = measured(options);
    let look = Look { measure: measured.label, format: measured.format, decimals: measured.decimals, step: true, absent: dataset::army::ABSENT };
    let lines = Lines::parts(options, beside, &PARTS).unit(measured.unit);
    (look, if has_parts(options) { lines } else { lines.nothing(&no_breakdown(measured.label)) })
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let (look, lines) = breakdown(options, beside);
    series::chart(&look, &lines, slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let (look, lines) = breakdown(options, beside);
    series::step(&look, &lines, slice, model, gains, hour)
}

pub static BREAKDOWN: View = View {
    kind: "army-size",
    view: "breakdown",
    title: "Army size",
    group: "Army",
    label: "Army breakdown",
    family: Family::TimeChart,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its army breakdown." }),
    program: Program::TimeChart(Stepping { project, step, trailing: views::chart::trailing }),
};
