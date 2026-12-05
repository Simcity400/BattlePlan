use std::sync::Arc;

use dataset::State;
use views::breakdown::{self, Look, NAMES_IN_RING};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_breakdown::{BreakdownModel, Comparison, Form};
use widget_core::model::Valid;
use widget_core::{Fixed, Format, NumberFormat, Value};

use crate::power_spending::{GAINED, LOST_AT_CAP, POWER_SPENDING};

pub const DECIMALS: OptionSpec = OptionSpec { name: "decimals", label: "Decimals", kind: OptionKind::Count { min: 0, max: 5, default: Some(0) } };
const OPTIONS: &[OptionSpec] = &[COUNTRY, DECIMALS];
const RING_OPTIONS: &[OptionSpec] = &[COUNTRY, NAMES_IN_RING, DECIMALS];
const READS: &[Read] = &[Read { dataset: &POWER_SPENDING, params: &[("currency", Param::Fixed("political"))] }];
const CHOOSE: &str = "Choose a country to see its political power spending.";
const NONE: &str = "The recording holds no political power spending for";
const LOOK: Look = Look::country("Spent", CHOOSE, NONE).unit("PP");

fn whole_points(fixed: Fixed) -> i128 {
    let scale = fixed.scale();
    if scale == 0 {
        return fixed.units();
    }
    let denom = 10_i128.pow(u32::from(scale));
    let half = denom / 2;
    if fixed.units() >= 0 {
        (fixed.units().saturating_add(half)) / denom
    } else {
        (fixed.units().saturating_sub(half)) / denom
    }
}

fn comparison_note(gained: &Value, lost: Option<&Value>) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let gained_reason = gained.reason().map(|r| r.as_str());
    if let Some(why) = gained_reason {
        parts.push(why.to_owned());
    }
    if gained.measured().is_some()
        && let Some(lost_val) = lost
        && let Some(fixed) = lost_val.measured()
        && fixed.units() > 0
    {
        parts.push(format!("{} PP lost at the cap.", whole_points(fixed)));
    }
    if let Some(why) = lost.and_then(Value::reason).map(|r| r.as_str())
        && Some(why) != gained_reason
    {
        parts.push(why.to_owned());
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn political_form(form: Form, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let mut parts = breakdown::read(&LOOK, options, state)?;
    let t = &state.table;
    if let Some(row) = parts.whole_row
        && let Some(gained) = t.column(GAINED.key).and_then(|c| t.cell(row, c).value())
    {
        let lost = t.column(LOST_AT_CAP.key).and_then(|c| t.cell(row, c).value());
        let note = comparison_note(gained, lost);
        parts.comparison = Some(Comparison { label: Arc::from("Gained"), value: gained.clone(), note: note.map(Arc::from) });
    }
    parts.format = Format::Number(NumberFormat::new(options.count(DECIMALS.name).and_then(|d| u8::try_from(d).ok()).unwrap_or(0)));
    breakdown::build_named(&LOOK, form, form != Form::Ring || options.toggle(NAMES_IN_RING.name), parts, hour)
}

fn political_ring(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    political_form(Form::Ring, options, state, hour)
}

fn political_parts(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    political_form(Form::Parts, options, state, hour)
}

fn political_mosaic(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    political_form(Form::Mosaic, options, state, hour)
}

pub static DEFAULT: View = View {
    kind: "political-power-spending-breakdown",
    view: "default",
    title: "Political Power Spending Breakdown",
    group: "Politics",
    label: "Ring",
    family: Family::Breakdown,
    reads: READS,
    options: RING_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(political_ring)),
};

pub static PARTS: View = View {
    kind: "political-power-spending-breakdown",
    view: "parts",
    title: "Political Power Spending Breakdown",
    group: "Politics",
    label: "Parts",
    family: Family::Breakdown,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(political_parts)),
};

pub static MOSAIC: View = View {
    kind: "political-power-spending-breakdown",
    view: "mosaic",
    title: "Political Power Spending Breakdown",
    group: "Politics",
    label: "Mosaic",
    family: Family::Breakdown,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(political_mosaic)),
};
