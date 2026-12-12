use views::army_size::{COUNT_FOR, MEASURES, READ, has_parts, measured};
pub use views::army_size::no_breakdown;
use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Slice, Stepping, View};
use widget_data::model::Valid;
use widget_models::time_chart::{Form, TimeChartModel};

pub const MEASURE: OptionSpec = OptionSpec { kind: OptionKind::Choice { choices: MEASURES, default: "battalions" }, ..views::army_size::MEASURE };

const CHART: [OptionSpec; 6] = views::chart::area_counts(views::chart::COUNT);

const OPTIONS: &[OptionSpec] = &[COUNTRY, MEASURE, COUNT_FOR, CHART[0], CHART[1], CHART[2], CHART[3], CHART[4], CHART[5], views::chart::LINES_LEGEND, views::chart::HIDDEN];

const READS: &[Read] = &[READ, HOLDERS, READ];

const PARTS: Parts = Parts { names: Names::Family(&dataset::catalogue::ARMY), form: Form::Stacked, area: true, drawn: &[] };

fn breakdown(options: &Options, beside: &Beside<'_>) -> (Look, Lines) {
    let measured = measured(options);
    let look = Look { measure: measured.label, format: measured.format, decimals: measured.decimals, step: true, absent: dataset::army::ABSENT };
    let lines = Lines::parts(options, beside, &PARTS).unit(measured.unit);
    (look, if has_parts(options) { lines } else { lines.nothing_because(views::army_size::NO_BREAKDOWN, &no_breakdown(measured.label)).offering(views::army_size::broken_down()) })
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let (look, lines) = breakdown(options, beside);
    series::chart(&look, &lines, slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let (look, lines) = breakdown(options, beside);
    series::step(&look, &lines, slice, model, gains, hour)
}

pub static BREAKDOWN: View = View {
    kind: "army-size",
    view: "breakdown",
    title: "Army Size",
    group: "Army",
    label: "Army Breakdown",
    family: Family::TimeChart,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its army breakdown." }),
    program: Program::TimeChart(Stepping { project, step, trailing: views::chart::trailing }),
};
