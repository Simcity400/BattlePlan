use views::common::COUNTRY;
use views::series::{self, EACH_OPTIONS, HOLDERS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::{Role, TimeChartModel};

use crate::command_power::{ABSENT, CEILING_PART, COMMAND_POWER, POINTS, VALUE_PART};

const LOOK: Look = Look { measure: "Command power", format: Format::Decimal1, decimals: POINTS.decimals, step: true, absent: ABSENT };

const PARTS: Parts = Parts {
    drawn: &[(VALUE_PART, Role::Primary), (CEILING_PART, Role::Ceiling)],
    ..Parts::lines(Names::Columns(&COMMAND_POWER))
};

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    if series::single_country_tag(options).is_some() {
        widget_core::missing::met(game_model::chart_markers::POWER_SPEND_MARKERS, None, None);
    }
    series::chart(&LOOK, &Lines::each(options, beside, &PARTS), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &Lines::each(options, beside, &PARTS), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "command-power",
    view: "default",
    title: "Command power",
    group: "Politics",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &COMMAND_POWER, params: &[] }, HOLDERS],
    options: EACH_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its command power." }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
