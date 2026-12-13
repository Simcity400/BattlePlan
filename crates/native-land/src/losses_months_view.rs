use views::common::COUNTRY;
use views::months::{MonthTable, month_bars};
use views::series::HOLDERS;
use views::{Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Param, Program, Read, Slice, Stepping, View};
use widget_data::Format;
use widget_data::model::Valid;
use widget_models::time_chart::TimeChartModel;

use crate::equipment_losses_months::{EQUIPMENT_LOSSES_MONTHS, LEDGER as EQUIPMENT_LEDGER, STACK as EQUIPMENT_STACK_PARAM};
use crate::losses_month_totals::{LOSSES_MONTH_TOTALS, STACK};
use crate::losses_months::{ABSENT, LOSSES_MONTHS};

pub const PROMPT: &str = "Choose a country to see its army losses.";

pub const MANPOWER_STACK: OptionSpec = OptionSpec {
    name: STACK.name,
    label: "Stack",
    kind: OptionKind::Choice { choices: &[("source", "By Source"), ("army-group", "By Army Group")], default: "source" },
};

pub const DETAIL: &str = "army:losses-month";

pub const TIME_AXIS: OptionSpec = views::chart::MONTH_AXIS;
const WINDOW: OptionSpec = views::chart::WINDOW;
const COLUMNS: OptionSpec = views::chart::COLUMNS;

const MANPOWER: MonthTable<'static> = MonthTable { table: &LOSSES_MONTH_TOTALS, prompt: PROMPT, absent: ABSENT, names: None, measure: "Manpower Lost", unit: "Casualties", nothing: "No Manpower Lost", none: "{country} lost no manpower in these months", fixed: Some(&["ground", "air", "navy"]), format: Format::Integer, decimals: 0, wrap: true };

const BY_GROUP: MonthTable<'static> = MonthTable { fixed: None, ..MANPOWER };

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let spec = if options.choice(MANPOWER_STACK.name) == "army-group" { &BY_GROUP } else { &MANPOWER };
    let chart = month_bars(spec, options, slice, beside, hour)?;
    match options.country(COUNTRY.name) {
        Some(tag) => widget_models::time_chart::linked(chart, DETAIL, Some(tag)).map_err(views::not_built),
        None => Ok(chart),
    }
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, _: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    *model = project(options, slice, beside, hour)?;
    Ok(())
}

pub static DEFAULT: View = View {
    kind: "army-losses-by-month",
    view: "default",
    title: "Army Losses",
    group: "Army",
    label: "Manpower",
    family: Family::TimeChart,
    reads: &[Read { dataset: &LOSSES_MONTHS, params: &[] }, HOLDERS, Read { dataset: &LOSSES_MONTH_TOTALS, params: &[(STACK.name, Param::Option(MANPOWER_STACK.name))] }],
    options: &[COUNTRY, MANPOWER_STACK, WINDOW, COLUMNS, TIME_AXIS, views::chart::LEGEND, views::chart::HIDDEN],
    choose: Some(Choose { option: COUNTRY.name, prompt: PROMPT }),
    program: Program::TimeChart(Stepping { project, step, trailing: views::chart::trailing }),
};

pub const LEDGER: OptionSpec = OptionSpec {
    name: EQUIPMENT_LEDGER.name,
    label: "Ledger",
    kind: OptionKind::Choice {
        choices: &[("combat", "Lost In Combat"), ("attrition", "Lost To Attrition"), ("recovered", "Recovered"), ("enemy", "Enemy Losses Dealt")],
        default: "combat",
    },
};

pub const EQUIPMENT_STACK: OptionSpec = OptionSpec {
    name: EQUIPMENT_STACK_PARAM.name,
    label: "Stack",
    kind: OptionKind::Choice { choices: &[("type", "By Equipment Type"), ("army-group", "By Army Group")], default: "type" },
};

const fn equipment(measure: &'static str, nothing: &'static str, none: &'static str) -> MonthTable<'static> {
    MonthTable { table: &EQUIPMENT_LOSSES_MONTHS, prompt: PROMPT, absent: ABSENT, names: None, measure, unit: crate::equipment_losses_months::ITEMS, nothing, none, fixed: None, format: Format::Decimal1, decimals: 5, wrap: false }
}

static LEDGERS: [(&str, MonthTable<'static>); 4] = [
    ("combat", equipment("Lost In Combat", "Nothing Lost In Combat", "{country} lost no equipment in combat in these months")),
    ("attrition", equipment("Lost To Attrition", "Nothing Lost To Attrition", "{country} lost no equipment to attrition in these months")),
    ("recovered", equipment("Recovered", "Nothing Recovered", "{country} recovered no equipment in these months")),
    ("enemy", equipment("Enemy Losses Dealt", "No enemy losses dealt at this date.", "{country} destroyed no enemy equipment in these months")),
];

fn project_equipment(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let chosen = options.choice(LEDGER.name);
    let spec = LEDGERS.iter().find(|(ledger, _)| *ledger == chosen).map_or(&LEDGERS[0].1, |(_, spec)| spec);
    month_bars(spec, options, slice, beside, hour)
}

fn step_equipment(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, _: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    *model = project_equipment(options, slice, beside, hour)?;
    Ok(())
}

pub static EQUIPMENT: View = View {
    kind: "army-losses-by-month",
    view: "equipment",
    title: "Army Losses",
    group: "Army",
    label: "Equipment",
    family: Family::TimeChart,
    reads: &[
        Read { dataset: &LOSSES_MONTHS, params: &[] },
        HOLDERS,
        Read { dataset: &EQUIPMENT_LOSSES_MONTHS, params: &[(EQUIPMENT_LEDGER.name, Param::Option(LEDGER.name)), (EQUIPMENT_STACK_PARAM.name, Param::Option(EQUIPMENT_STACK.name))] },
    ],
    options: &[COUNTRY, LEDGER, EQUIPMENT_STACK, WINDOW, COLUMNS, TIME_AXIS, views::chart::LEGEND, views::chart::HIDDEN],
    choose: Some(Choose { option: COUNTRY.name, prompt: PROMPT }),
    program: Program::TimeChart(Stepping { project: project_equipment, step: step_equipment, trailing: views::chart::trailing }),
};
