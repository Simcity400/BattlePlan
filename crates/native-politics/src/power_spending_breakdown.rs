use std::sync::Arc;

use dataset::State;
use views::breakdown::{self, Look};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_breakdown::{BreakdownModel, Comparison, Form};
use widget_core::model::Valid;
use widget_core::{Fixed, Value};

use crate::power_spending::{GAINED, LOST_AT_CAP, POWER_SPENDING};

const OPTIONS: &[OptionSpec] = &[COUNTRY];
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

fn political_breakdown(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let mut parts = breakdown::read(&LOOK, options, state)?;
    let t = &state.table;
    if let Some(row) = parts.whole_row
        && let Some(gained) = t.column(GAINED.key).and_then(|c| t.cell(row, c).value())
    {
        let lost = t.column(LOST_AT_CAP.key).and_then(|c| t.cell(row, c).value());
        let note = comparison_note(gained, lost);
        parts.comparison = Some(Comparison { label: Arc::from("Gained"), value: gained.clone(), note: note.map(Arc::from) });
    }
    breakdown::build(&LOOK, Form::Ring, parts, hour)
}

pub static DEFAULT: View = View {
    kind: "political-power-spending-breakdown",
    view: "default",
    title: "Political power spending breakdown",
    group: "Politics",
    label: "Ring",
    family: Family::Breakdown,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(political_breakdown)),
};
