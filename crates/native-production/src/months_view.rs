use views::common::COUNTRY;
use views::chart::MONTH_CHART;
use views::series::{self, HOLDERS, Lines, Look, Names, Parts};
use views::{Beside, Choose, Family, Gain, Options, Param, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::{Form, Role, TimeChartModel};

use crate::months::{ABSENT, CONVERTED, MONTHS, NEW, REFIT, REPAIR, UNRECORDED};
use crate::rings::EQUIPMENT;

const DOCKYARD_LOOK: Look = Look { measure: "Dockyard IC per Month", format: Format::Integer, decimals: 5, step: true, absent: ABSENT };
const FACTORY_LOOK: Look = Look { measure: "Military Factory IC per Month", format: Format::Integer, decimals: 5, step: true, absent: ABSENT };

const DOCKYARD_PARTS: Parts = Parts {
    names: Names::Columns(&MONTHS),
    form: Form::Stacked,
    area: false,
    drawn: &[(NEW, Role::Primary), (REFIT, Role::Primary), (REPAIR, Role::Primary), (UNRECORDED, Role::Primary), (CONVERTED, Role::Primary)],
};

const FACTORY_PARTS: Parts = Parts {
    names: Names::Columns(&MONTHS),
    form: Form::Stacked,
    area: false,
    drawn: &[(NEW, Role::Primary), (CONVERTED, Role::Primary), (UNRECORDED, Role::Primary), (REFIT, Role::Primary)],
};

fn dockyard(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&DOCKYARD_LOOK, &Lines::parts(options, beside, &DOCKYARD_PARTS), slice, hour)
}

fn dockyard_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&DOCKYARD_LOOK, &Lines::parts(options, beside, &DOCKYARD_PARTS), slice, model, gains, hour)
}

fn factory(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&FACTORY_LOOK, &Lines::parts(options, beside, &FACTORY_PARTS), slice, hour)
}

fn factory_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&FACTORY_LOOK, &Lines::parts(options, beside, &FACTORY_PARTS), slice, model, gains, hour)
}

pub static DOCKYARD_MONTHS: View = View {
    kind: "dockyard-spending",
    view: "months",
    title: "Dockyard Spending",
    group: "Economy",
    label: "Over Time",
    family: Family::TimeChart,
    reads: &[Read { dataset: &MONTHS, params: &[("scope", Param::Fixed("dockyards"))] }, HOLDERS],
    options: &[COUNTRY, MONTH_CHART[0], MONTH_CHART[1], MONTH_CHART[2]],
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its dockyard spending over time." }),
    program: Program::TimeChart(Stepping { project: dockyard, step: dockyard_step, trailing: views::chart::trailing }),
};

pub static FACTORY_MONTHS: View = View {
    kind: "military-factory-spending",
    view: "months",
    title: "Military Factory Spending",
    group: "Economy",
    label: "Over Time",
    family: Family::TimeChart,
    reads: &[Read { dataset: &MONTHS, params: &[("scope", Param::Option("equipment"))] }, HOLDERS],
    options: &[COUNTRY, EQUIPMENT, MONTH_CHART[0], MONTH_CHART[1], MONTH_CHART[2]],
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its military factory spending over time." }),
    program: Program::TimeChart(Stepping { project: factory, step: factory_step, trailing: views::chart::trailing }),
};
