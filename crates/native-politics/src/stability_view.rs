use views::chart;
use views::common::{COUNTRIES, COUNTRY};
use views::series::{self, Axis, HOLDERS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Slice, Stepping, View};
use widget_data::Format;
use widget_data::model::Valid;
use widget_models::time_chart::{Role, TimeChartDelta, TimeChartModel};

use crate::stability::{ABSENT, STABILITY, STABILITY_COL, STABILITY_PART, WAR_SUPPORT_PART};
use crate::stability_markers;

pub const DETAIL: &str = "politics:stability";

pub const STABILITY_LINE: OptionSpec = OptionSpec { name: "stability", label: "Stability", kind: OptionKind::Toggle { default: true } };
pub const WAR_SUPPORT_LINE: OptionSpec = OptionSpec { name: "warSupport", label: "War Support", kind: OptionKind::Toggle { default: true } };
pub const SCALE: OptionSpec = OptionSpec { name: "scale", label: "Scale", kind: OptionKind::Choice { choices: &[("fixed", "0–100%"), ("zoom", "Zoom")], default: "fixed" } };
const OPTIONS: &[OptionSpec] = &[COUNTRIES, COUNTRY, chart::WINDOW, STABILITY_LINE, WAR_SUPPORT_LINE, SCALE];

pub const BOTH_OFF: &str = "Both lines are switched off in the settings.";

const LOOK: Look = Look { measure: "Stability & War Support", format: Format::RecordedPercent(crate::stability::GAME_DECIMALS), decimals: STABILITY_COL.decimals, step: true, absent: ABSENT };

const BOTH: Parts = Parts { drawn: &[(STABILITY_PART, Role::Primary), (WAR_SUPPORT_PART, Role::Comparison)], ..Parts::lines(Names::Columns(&STABILITY)) };
const STABILITY_ONLY: Parts = Parts { drawn: &[(STABILITY_PART, Role::Primary)], ..Parts::lines(Names::Columns(&STABILITY)) };
const WAR_SUPPORT_ONLY: Parts = Parts { drawn: &[(WAR_SUPPORT_PART, Role::Comparison)], ..Parts::lines(Names::Columns(&STABILITY)) };
const NEITHER: Parts = Parts { drawn: &[(u32::MAX, Role::Primary)], ..Parts::lines(Names::Columns(&STABILITY)) };

const FIXED: Axis = Axis::Fixed { min: 0, max: 100 * 10i64.pow(STABILITY_COL.decimals as u32) };

fn parts(options: &Options) -> &'static Parts {
    match (options.toggle(STABILITY_LINE.name), options.toggle(WAR_SUPPORT_LINE.name)) {
        (true, true) => &BOTH,
        (true, false) => &STABILITY_ONLY,
        (false, true) => &WAR_SUPPORT_ONLY,
        (false, false) => &NEITHER,
    }
}

fn axis(options: &Options) -> Axis {
    match options.choice(SCALE.name) {
        "zoom" => Axis::Fitted,
        _ => FIXED,
    }
}

const READS: &[Read] = &[
    Read { dataset: &STABILITY, params: &[] },
    HOLDERS,
    stability_markers::READS[0],
    stability_markers::READS[1],
    stability_markers::READS[2],
    stability_markers::READS[3],
    stability_markers::READS[4],
    stability_markers::READS[5],
    stability_markers::READS[6],
];

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let markers = stability_markers::markers(options, slice, beside, hour);
    let mut model = series::chart_with_marked(&LOOK, axis(options), &Lines::each(options, beside, parts(options)), slice, hour, &markers)?;
    if !options.toggle(STABILITY_LINE.name) && !options.toggle(WAR_SUPPORT_LINE.name) {
        let mut spec = model.spec().clone();
        spec.empty = Some(BOTH_OFF.into());
        model.apply(&TimeChartDelta { spec: Some(spec), ..TimeChartDelta::default() }).map_err(|e| e.to_string()).map_err(views::not_recorded)?;
    }
    let chosen = options.countries(COUNTRIES.name);
    let drawn = if chosen.is_empty() { options.country(COUNTRY.name).map(str::to_owned) } else { Some(chosen.iter().map(|tag| &**tag).collect::<Vec<_>>().join(",")) };
    widget_models::time_chart::linked(model, DETAIL, drawn.as_deref()).map_err(views::not_built)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    stability_markers::quiet(options, slice, beside, model, hour).map_err(views::not_recorded)?;
    series::step(&LOOK, &Lines::each(options, beside, parts(options)), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "stability",
    view: "default",
    title: "Stability & War Support",
    group: "Politics",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its stability and war support." }),
    program: Program::TimeChart(Stepping { project, step, trailing: chart::trailing }),
};
