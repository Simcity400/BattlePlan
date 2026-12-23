use views::common::{COUNTRIES, COUNTRY, FOLLOW, TOP};

use views::series::{self, Fact, HOLDERS, LABELS, Lines, Look, MixForm, MixLook, Names, Parts, mix};
use views::{Beside, Choose, Family, Gain, OptionSpec, Options, Program, Read, Slice, Stepping, View};

const BREAKDOWN_OPTIONS: &[OptionSpec] = &[COUNTRY, views::chart::FROM, views::chart::TO, views::chart::LEGEND, views::chart::HIDDEN];
use widget_data::Format;
use widget_data::model::Valid;
use widget_models::time_chart::{Form, TimeChartModel};

use crate::occupation_reserve::{ABSENT, NEGATIVE, OCCUPATION_RESERVE, TOTAL};

pub const NO_COUNTRY: &str = "Choose a country to see its occupation reserve manpower";

fn main_bars(options: &Options, state: &dataset::State, beside: &Beside<'_>, hour: i32) -> Result<Valid<widget_models::bars::BarsModel>, views::Blocked> {
    mix(&MAIN_LOOK, options, state, beside, hour)
}

pub(crate) const BREAKDOWN_LOOK: Look = Look { measure: "Reserve Manpower", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };

const BREAKDOWN_PARTS: Parts = Parts { names: Names::Labels(&dataset::holders::HOLDERS), form: Form::Stacked, area: true, drawn: &[] };

pub const HELD: &str = "Reserve Manpower Held";
pub(crate) const NEGATIVE_ENTRIES: &str = "Negative Entries";
const BREAKDOWN_FACTS: &[Fact] = &[Fact { part: TOTAL, label: HELD, format: Format::Integer, decimals: 0 }, Fact { part: NEGATIVE, label: NEGATIVE_ENTRIES, format: Format::Integer, decimals: 0 }];

fn breakdown(options: &Options, beside: &Beside<'_>) -> Lines {
    Lines::parts(options, beside, &BREAKDOWN_PARTS).with_facts(BREAKDOWN_FACTS)
}

fn project_breakdown(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(&BREAKDOWN_LOOK, &breakdown(options, beside), slice, hour)
}

fn step_breakdown(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&BREAKDOWN_LOOK, &breakdown(options, beside), slice, model, gains, hour)
}

pub static BREAKDOWN: View = View {
    kind: "occupation-reserve-manpower",
    view: "breakdown",
    title: "Occupation Reserve Manpower",
    label: "Holder Breakdown",
    family: Family::TimeChart,
    reads: &[Read { dataset: &OCCUPATION_RESERVE, params: &[] }, HOLDERS],
    options: BREAKDOWN_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
    program: Program::TimeChart(Stepping { project: project_breakdown, step: step_breakdown, trailing: |_| None }),
};

const MAIN_LOOK: MixLook = MixLook {
    measure: "Reserve Manpower",
    format: Format::Integer,
    form: MixForm::Stacked,
    names: Names::Labels(&dataset::countries::COUNTRIES),
    absent: ABSENT,
    parts: &[],
    presence: &[TOTAL, NEGATIVE],
};

pub(crate) static MAIN: View = View {
    kind: "occupation-reserve-manpower",
    view: "main",
    title: "Occupation Reserve Manpower",
    label: "Holders",
    family: Family::Bars,
    reads: &[Read { dataset: &OCCUPATION_RESERVE, params: &[] }, LABELS],
    options: &[TOP, FOLLOW, COUNTRIES, views::chart::LEGEND, views::chart::HIDDEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(|o, s, _, b, h| main_bars(o, s, b, h).map_err(|why| views::not_recorded(why.to_string())))),
};
