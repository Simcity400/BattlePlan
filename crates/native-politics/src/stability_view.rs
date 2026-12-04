use views::common::COUNTRY;
use views::series::{self, Axis, EACH_OPTIONS, HOLDERS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::{Role, TimeChartModel};

use crate::feed::FEED_LOG;
use crate::stability::{ABSENT, STABILITY, STABILITY_COL, STABILITY_PART, WAR_SUPPORT_PART};
use crate::stability_markers;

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
    series::chart_with_marked(&LOOK, AXIS, &Lines::each(options, beside, &PARTS), slice, hour, &markers)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let chosen = stability_markers::quiet(options, slice, beside, model, hour)?;
    let lines = Lines::each(options, beside, &PARTS);
    series::step_with_log_markers(&LOOK, &lines, slice, beside, &FEED_LOG, chosen.is_some(), model, gains, hour, |at, birth| stability_markers::step_feed(chosen.as_ref(), at, birth))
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
