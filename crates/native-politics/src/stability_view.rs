use dataset::State;
use views::chart;
use views::common::{COUNTRIES, COUNTRY, chosen_slot};
use views::series::{self, Axis, HOLDERS, LABELS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Population, Program, Read, Slice, Stepping, View};
use widget_data::format::Percent;
use widget_data::model::{Cell, Paint, Valid};
use widget_data::{Format, NumberFormat, TextValue, Value};
use widget_models::bars::{BarsBuilder, BarsModel, Who};
use widget_models::time_chart::{Role, TimeChartDelta, TimeChartModel};

use crate::stability_names::{STABILITY as STABILITY_MEASURE, WAR_SUPPORT as WAR_SUPPORT_MEASURE};
use crate::stability_parts::{self, STABILITY_PARTS};

use crate::stability::{ABSENT, STABILITY, STABILITY_COL, STABILITY_PART, WAR_SUPPORT_PART};
use crate::stability_markers;


pub(crate) const STABILITY_LINE: OptionSpec = OptionSpec { name: "stability", label: "Stability", kind: OptionKind::Toggle { default: true } };
pub(crate) const WAR_SUPPORT_LINE: OptionSpec = OptionSpec { name: "warSupport", label: "War Support", kind: OptionKind::Toggle { default: true } };
pub const SCALE: OptionSpec = OptionSpec { name: "scale", label: "Scale", kind: OptionKind::Choice { choices: &[("fixed", "0–100%"), ("zoom", "Zoom")], default: "fixed" } };
const OPTIONS: &[OptionSpec] = &[COUNTRIES, COUNTRY, chart::WINDOW, STABILITY_LINE, WAR_SUPPORT_LINE, SCALE, chart::LEGEND, chart::HIDDEN];

pub(crate) const BOTH_OFF: &str = "Both lines are switched off in the settings.";

const LOOK: Look = Look { measure: "Stability & War Support", format: Format::RecordedPercent(crate::stability::GAME_DECIMALS), decimals: STABILITY_COL.decimals, step: true, absent: ABSENT };

const STABILITY_ICON: &str = "GFX_stability_icon";
const WAR_SUPPORT_ICON: &str = "GFX_war_support_icon";
const LINES: Parts = Parts { area: true, ..Parts::lines(Names::Arted(&STABILITY, &[(STABILITY_ICON, Paint::Series(0)), (WAR_SUPPORT_ICON, Paint::Series(1))])) };
const BOTH: Parts = Parts { drawn: &[(STABILITY_PART, Role::Primary), (WAR_SUPPORT_PART, Role::Comparison)], ..LINES };
const STABILITY_ONLY: Parts = Parts { drawn: &[(STABILITY_PART, Role::Primary)], ..LINES };
const WAR_SUPPORT_ONLY: Parts = Parts { drawn: &[(WAR_SUPPORT_PART, Role::Comparison)], ..LINES };
const NEITHER: Parts = Parts { drawn: &[(u32::MAX, Role::Primary)], ..LINES };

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
    let lines = Lines::each(options, beside, parts(options)).opens_one(options, FACTORS.view);
    let mut model = series::chart_with_marked(&LOOK, axis(options), &lines, slice, hour, &markers)?;
    if !options.toggle(STABILITY_LINE.name) && !options.toggle(WAR_SUPPORT_LINE.name) {
        let mut spec = model.spec().clone();
        spec.empty = Some(BOTH_OFF.into());
        model.apply(&TimeChartDelta { spec: Some(spec), ..TimeChartDelta::default() }).map_err(|e| e.to_string()).map_err(views::not_recorded)?;
    }
    Ok(model)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    stability_markers::quiet(options, slice, beside, model, hour).map_err(views::not_recorded)?;
    series::step(&LOOK, &Lines::each(options, beside, parts(options)), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "stability",
    view: "default",
    title: "Stability & War Support",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: PROMPT }),
    program: Program::TimeChart(Stepping { project, step, trailing: chart::trailing }),
};

const PROMPT: &str = "Choose a country to see its stability and war support.";
const EFFECT: &str = "Effect";
const SIGNED_PERCENT: Format = Format::Number(NumberFormat { decimals: 2, fixed: false, signed: true, percent: Percent::Fraction, unit: None });
const PERCENT: Format = Format::Number(NumberFormat { decimals: 2, fixed: false, signed: false, percent: Percent::Fraction, unit: None });
const NO_FACTORS: &str = "No stability factors recorded";

fn factors(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    views::recorded(state)?;
    let (slot, country) = chosen_slot(options, beside)?;
    let flag = series::Labels::of(beside).who(slot).2;
    let slot = u32::try_from(slot).unwrap_or(u32::MAX);
    let table = &state.table;
    let column = |key: &str| table.column(key).ok_or(NO_FACTORS).map_err(views::not_recorded);
    let (name, kind, value) = (column(dataset::NAME.key)?, column(stability_parts::KIND)?, column(stability_parts::VALUE)?);
    let mut b = BarsBuilder::net(hour, EFFECT, SIGNED_PERCENT, ("In", "Out"), Format::Integer);
    b.balance().caption(country, None).caption_flag(flag);
    let mut shown = 0;
    for (measure, label, icon) in [(STABILITY_MEASURE, STABILITY_LINE.label, STABILITY_ICON), (WAR_SUPPORT_MEASURE, WAR_SUPPORT_LINE.label, WAR_SUPPORT_ICON)] {
        let prefix = stability_parts::prefix(slot, measure);
        let mut parts: Vec<(&str, TextValue, bool, Value)> = table
            .rows()
            .iter()
            .enumerate()
            .filter(|(_, row)| row.key.as_str().starts_with(&prefix))
            .filter_map(|(at, row)| {
                let Cell::Text(named) = table.cell(at, name) else { return None };
                let total = table.cell(at, kind).value().and_then(Value::measured) == Some(widget_data::Fixed::integer(i128::from(stability_parts::TOTAL)));
                Some((row.key.as_str(), named.clone(), total, table.cell(at, value).value()?.clone()))
            })
            .collect();
        let Some(total) = parts.iter().position(|(.., total, _)| *total).map(|at| parts.remove(at).3) else { continue };
        parts.sort_by_key(|(key, _, _, effect)| (std::cmp::Reverse(effect.measured().and_then(|effect| effect.abs().ok())), *key));
        let whole = widget_data::fact::printed(&total, &PERCENT).drawn;
        b.section_with_art(label, &format!("{label} \u{b7} {whole}"), Some(dataset::art::sprite(icon, label)));
        if parts.is_empty() {
            b.row(&format!("{prefix}total"), Who::unpainted(TextValue::NotRecorded(dataset::rows::label(stability_parts::UNRECORDED))), total);
        }
        for (key, named, _, effect) in parts {
            b.row(key, Who::unpainted(named), effect);
        }
        shown += 1;
    }
    if shown == 0 {
        return Err(views::not_recorded(NO_FACTORS));
    }
    b.build().map_err(views::not_built)
}

pub static FACTORS: View = View {
    kind: "stability",
    view: "factors",
    title: "Stability & War Support",
    label: "Factors",
    family: Family::Bars,
    reads: &[Read { dataset: &STABILITY_PARTS, params: &[] }, LABELS],
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: PROMPT }),
    program: Program::Stamped(views::Stamped::Bars(factors)),
};
