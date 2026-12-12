use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, OptionSpec, Options, Program, Read, Slice, Stepping, View};
use widget_data::model::{Paint, Valid};
use widget_data::{ColourRole, Format};
use widget_models::time_chart::{Form, TimeChartModel};

use crate::supply::{ABSENT, IN_SUPPLY_PART, NO_SUPPLY_PART, STRAINED_PART, SUPPLY};

const LOOK: Look = Look { measure: "Supply Health", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };

const PAINTS: &[(u32, Paint)] = &[(IN_SUPPLY_PART, Paint::Role(ColourRole::StateGood)), (STRAINED_PART, Paint::Role(ColourRole::StateCaution)), (NO_SUPPLY_PART, Paint::Role(ColourRole::StateBad))];

const PARTS: Parts = Parts { names: Names::Painted(&SUPPLY, PAINTS), form: Form::Share, area: true, drawn: &[] };

pub const UNIT: &str = "Divisions";

const CHART: [OptionSpec; 6] = views::chart::area_counts(views::chart::SHARE);

const OPTIONS: &[OptionSpec] = &[COUNTRY, CHART[0], CHART[1], CHART[2], CHART[3], CHART[4], CHART[5], views::chart::LINES_LEGEND, views::chart::HIDDEN];

fn lines(options: &Options, beside: &Beside<'_>) -> Lines {
    Lines::parts(options, beside, &PARTS).unit(UNIT)
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(&LOOK, &lines(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&LOOK, &lines(options, beside), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "supply-health",
    view: "default",
    title: "Supply Health",
    group: "Army",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &SUPPLY, params: &[] }, HOLDERS],
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its supply health." }),
    program: Program::TimeChart(Stepping { project, step, trailing: views::chart::trailing }),
};
