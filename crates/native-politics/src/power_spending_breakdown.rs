use dataset::State;
use views::breakdown::{self, DECIMALS, LABELS_ON_BAR, LABELS_ON_RING, Look, Setup};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_models::breakdown::{BreakdownModel, Form};
use widget_data::model::Valid;

use crate::power_spending::POWER_SPENDING;

pub const CURRENCY: OptionSpec = OptionSpec {
    name: "currency",
    label: views::MEASURE,
    kind: OptionKind::Measure { choices: &[("political", "Political Power"), ("command", "Command Power")], default: "political" },
};

const PARTS_OPTIONS: &[OptionSpec] = &[COUNTRY, CURRENCY, DECIMALS, LABELS_ON_BAR];
const RING_OPTIONS: &[OptionSpec] = &[COUNTRY, CURRENCY, DECIMALS, LABELS_ON_RING, breakdown::SHOW_LEGEND, views::chart::HIDDEN];
const MOSAIC_OPTIONS: &[OptionSpec] = &[COUNTRY, CURRENCY, DECIMALS, views::chart::LEGEND, views::chart::HIDDEN];
const READS: &[Read] = &[Read { dataset: &POWER_SPENDING, params: &[("currency", Param::Option("currency"))] }];
const CHOOSE: &str = "Choose a country to see its political power spending.";
const NONE: &str = "The recording holds no political power spending for";
const TITLE: &str = "Political Power Spending Breakdown";
const POLITICAL: Look = Look::country(TITLE, "Spent", CHOOSE, NONE).unit("PP").nothing("No Political Power Spent");
const COMMAND: Look = Look::country(TITLE, "Spent", CHOOSE, NONE).unit("CP").nothing("No Command Power Spent");

pub fn political(form: Form, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    let command = options.choice(CURRENCY.name) == "command";
    let look = if command { &COMMAND } else { &POLITICAL };
    let currency = if command { "Command Power" } else { "Political Power" };
    let mut parts = breakdown::read(look, options, state)?;
    parts.format = breakdown::decimals(options, &DECIMALS);
    parts.walk_mut(|p, _| {
        if let Some(name) = p.who.name.text() {
            p.title = Some(format!("{} \u{b7} {currency}", name.as_str()));
        }
    });
    let basis = format!("{}:{}", options.country(COUNTRY.name).unwrap_or(""), options.choice(CURRENCY.name));
    breakdown::build(look, &Setup { form, basis: &basis, hierarchy: "category" }, options, parts, hour)
}

fn parts(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    political(Form::Parts, options, state, hour)
}

fn ring(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    political(Form::Ring, options, state, hour)
}

fn mosaic(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    political(Form::Mosaic, options, state, hour)
}

const BASE: View = View {
    kind: "political-power-spending-breakdown",
    view: "parts",
    title: TITLE,
    label: "Parts",
    family: Family::Breakdown,
    reads: READS,
    options: PARTS_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(parts)),
};

pub static PARTS: View = BASE;

pub static RING: View = View { view: "ring", label: "Ring", options: RING_OPTIONS, program: Program::Stamped(views::Stamped::Breakdown(ring)), ..BASE };

pub static MOSAIC: View = View { view: "mosaic", label: "Mosaic", options: MOSAIC_OPTIONS, program: Program::Stamped(views::Stamped::Breakdown(mosaic)), ..BASE };
