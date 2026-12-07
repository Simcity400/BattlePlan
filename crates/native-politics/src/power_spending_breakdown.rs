use dataset::State;
use views::breakdown::{self, DECIMALS, LABELS_ON_BAR, LABELS_ON_RING, Look, Setup};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_breakdown::{BreakdownModel, Form};
use widget_core::model::Valid;
use widget_core::Value;

use crate::power_spending::{LAST, POWER_SPENDING};

pub const CURRENCY: OptionSpec = OptionSpec {
    name: "currency",
    label: views::MEASURE,
    kind: OptionKind::Choice { choices: &[("political", "Political Power"), ("command", "Command Power")], default: "political" },
};

const PARTS_OPTIONS: &[OptionSpec] = &[COUNTRY, CURRENCY, DECIMALS, LABELS_ON_BAR];
const RING_OPTIONS: &[OptionSpec] = &[COUNTRY, CURRENCY, DECIMALS, LABELS_ON_RING];
const MOSAIC_OPTIONS: &[OptionSpec] = &[COUNTRY, CURRENCY, DECIMALS, views::chart::LEGEND, views::chart::HIDDEN];
const READS: &[Read] = &[Read { dataset: &POWER_SPENDING, params: &[("currency", Param::Option("currency"))] }];
const CHOOSE: &str = "Choose a country to see its political power spending.";
const NONE: &str = "The recording holds no political power spending for";
const TITLE: &str = "Political Power Spending Breakdown";
const POLITICAL: Look = Look::country(TITLE, "Spent", CHOOSE, NONE).unit("PP");
const COMMAND: Look = Look::country(TITLE, "Spent", CHOOSE, NONE).unit("CP");
pub const SINCE_LOAD: &str = "The Last Load";
pub const SINCE_WHY: &str = "Power spending is counted from the last load; the recording does not carry it across loads yet.";
const LAST_PAID: &str = "Last Paid";

fn last_paid(state: &State, key: &str) -> Option<String> {
    let t = &state.table;
    let row = t.position(&widget_core::model::RowKey::from(key))?;
    let hour = t.column(LAST.key).and_then(|c| t.cell(row, c).value()).and_then(Value::measured).and_then(|f| i32::try_from(f.trunc()).ok())?;
    Some(format!("{LAST_PAID} {}", widget_core::date::format_day(hour)))
}

pub fn political(form: Form, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let command = options.choice(CURRENCY.name) == "command";
    let look = if command { &COMMAND } else { &POLITICAL };
    let currency = if command { "Command Power" } else { "Political Power" };
    let mut parts = breakdown::read(look, options, state)?;
    parts.format = breakdown::decimals(options, &DECIMALS);
    parts.since = Some((SINCE_LOAD.to_owned(), SINCE_WHY.to_owned()));
    let owner = parts.whole_row.and_then(|r| state.table.rows().get(r)).map(|r| r.key.as_str().to_owned()).unwrap_or_default();
    let mut path: Vec<String> = Vec::new();
    parts.walk_mut(|p, depth| {
        path.truncate(depth);
        path.push(p.key.clone());
        if let Some(name) = p.who.name.text() {
            p.title = Some(format!("{} \u{b7} {currency}", name.as_str()));
        }
        let key = if p.key.contains('/') { p.key.clone() } else { format!("{owner}/{}", path.join("/")) };
        if let Some(paid) = last_paid(state, &key) {
            p.note = Some(match p.note.take() {
                Some(n) => format!("{n} {paid}."),
                None => paid,
            });
        }
    });
    let basis = format!("{}:{}", options.country(COUNTRY.name).unwrap_or(""), options.choice(CURRENCY.name));
    breakdown::build(look, &Setup { form, basis: &basis, hierarchy: "category" }, options, parts, hour)
}

fn parts(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    political(Form::Parts, options, state, hour)
}

fn ring(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    political(Form::Ring, options, state, hour)
}

fn mosaic(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    political(Form::Mosaic, options, state, hour)
}

const BASE: View = View {
    kind: "political-power-spending-breakdown",
    view: "parts",
    title: TITLE,
    group: "Politics",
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
