use views::chart::{COLUMNS, MONTH_AXIS, WINDOW};
use views::common::COUNTRY;
use views::months::{MonthTable, Tables, month_bars, month_bars_of};
use views::series::HOLDERS;
use views::{Beside, Choose, Family, Gain, Options, Param, Program, Read, Slice, Stepping, View};
use widget_data::Format;
use widget_data::model::Valid;
use widget_models::time_chart::TimeChartModel;

use crate::month_totals::MONTH_TOTALS;
use crate::months::{ABSENT, MONTHS};
use crate::spending_views::SCOPE;

const DOCKYARD_PROMPT: &str = "Choose a country to see its dockyard spending over time.";
const FACTORY_SCOPE: Param = Param::Choice { option: "scope", map: &[("air", "air")], otherwise: "land" };
const FACTORY_PROMPT: &str = "Choose a country to see its military factory spending over time.";

const DOCKYARD: MonthTable<'static> = MonthTable {
    table: &MONTH_TOTALS,
    prompt: DOCKYARD_PROMPT,
    measure: "Dockyard IC Spent",
    unit: "IC",
    nothing: "No Dockyard Spending",
    none: "{country} spent no dockyard output in these months",
    absent: ABSENT,
    fixed: Some(&["new", "refit", "repair", "unrecorded", "converted"]),
    names: Some(&MONTHS),
    format: Format::Integer,
    decimals: 5,
    wrap: false,
};

const FACTORY: MonthTable<'static> = MonthTable {
    prompt: FACTORY_PROMPT,
    measure: "Military Factory IC Spent",
    nothing: "No Military Factory Spending",
    none: "{country} spent no military factory output in these months",
    fixed: Some(&["new", "refit", "unrecorded", "converted"]),
    ..DOCKYARD
};

fn dockyard(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    month_bars(&DOCKYARD, options, slice, beside, hour)
}

fn dockyard_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, _: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    *model = dockyard(options, slice, beside, hour)?;
    Ok(())
}

fn factory(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let which = if options.choice(SCOPE.name) == "all" { Tables::Summed } else { Tables::First };
    month_bars_of(&FACTORY, options, slice, beside, hour, which)
}

fn factory_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, _: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    *model = factory(options, slice, beside, hour)?;
    Ok(())
}

pub static DOCKYARD_MONTHS: View = View {
    kind: "dockyard-spending",
    view: "months",
    title: "Dockyard Spending",
    group: "Economy",
    label: "Over Time",
    family: Family::TimeChart,
    reads: &[Read { dataset: &MONTHS, params: &[("scope", Param::Fixed("dockyards"))] }, HOLDERS, Read { dataset: &MONTH_TOTALS, params: &[("scope", Param::Fixed("dockyards"))] }],
    options: &[COUNTRY, WINDOW, COLUMNS, MONTH_AXIS, views::chart::LEGEND, views::chart::HIDDEN],
    choose: Some(Choose { option: COUNTRY.name, prompt: DOCKYARD_PROMPT }),
    program: Program::TimeChart(Stepping { project: dockyard, step: dockyard_step, trailing: views::chart::trailing }),
};

pub static FACTORY_MONTHS: View = View {
    kind: "military-factory-spending",
    view: "months",
    title: "Military Factory Spending",
    group: "Economy",
    label: "Over Time",
    family: Family::TimeChart,
    reads: &[
        Read { dataset: &MONTHS, params: &[("scope", FACTORY_SCOPE)] },
        HOLDERS,
        Read { dataset: &MONTH_TOTALS, params: &[("scope", FACTORY_SCOPE)] },
        Read { dataset: &MONTH_TOTALS, params: &[("scope", Param::Fixed("air"))] },
    ],
    options: &[COUNTRY, SCOPE, WINDOW, COLUMNS, MONTH_AXIS, views::chart::LEGEND, views::chart::HIDDEN],
    choose: Some(Choose { option: COUNTRY.name, prompt: FACTORY_PROMPT }),
    program: Program::TimeChart(Stepping { project: factory, step: factory_step, trailing: views::chart::trailing }),
};
