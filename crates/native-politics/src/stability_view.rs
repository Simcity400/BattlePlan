use views::common::{COUNTRIES, COUNTRY};
use views::series::{self, Axis, EACH_OPTIONS, HOLDERS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::{Role, TimeChartModel};

use crate::stability::{ABSENT, STABILITY, STABILITY_COL, STABILITY_PART, WAR_SUPPORT_PART};
use crate::stability_markers;

pub const DETAIL: &str = "politics:stability";

const LOOK: Look = Look { measure: "Stability & War support", format: Format::RecordedPercent, decimals: STABILITY_COL.decimals, step: true, absent: ABSENT };

const PARTS: Parts = Parts { drawn: &[(STABILITY_PART, Role::Primary), (WAR_SUPPORT_PART, Role::Comparison)], ..Parts::lines(Names::Columns(&STABILITY)) };

const AXIS: Axis = Axis::Fixed { min: 0, max: 100 * 10i64.pow(STABILITY_COL.decimals as u32) };

const READS: &[Read] = &[
    Read { dataset: &STABILITY, params: &[] },
    HOLDERS,
    stability_markers::READS[0],
    stability_markers::READS[1],
    stability_markers::READS[2],
    stability_markers::READS[3],
    stability_markers::READS[4],
];

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let markers = stability_markers::markers(options, slice, beside, hour);
    let model = series::chart_with_marked(&LOOK, AXIS, &Lines::each(options, beside, &PARTS), slice, hour, &markers)?;
    let chosen = options.countries(COUNTRIES.name);
    let drawn = if chosen.is_empty() { options.country(COUNTRY.name).map(str::to_owned) } else { Some(chosen.iter().map(|tag| &**tag).collect::<Vec<_>>().join(",")) };
    widget_time_chart::linked(model, DETAIL, drawn.as_deref()).map_err(|e| e.to_string())
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    stability_markers::quiet(options, slice, beside, model, hour)?;
    series::step(&LOOK, &Lines::each(options, beside, &PARTS), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "stability",
    view: "default",
    title: "Stability & War support",
    group: "Politics",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: EACH_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its stability and war support." }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
