use dataset::parts::{ART, NAME, OWNER, PAINT, PARENT, PART, VALUE};
use dataset::rows::reason;
use dataset::{COMPOSITION, State};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_breakdown::{BreakdownBuilder, BreakdownModel, Tint, Who};
use widget_core::model::{Cell, Table, Valid};
use widget_core::{Fixed, Format, TextValue, Value};

use crate::power_spending::{GAINED, LOST_AT_CAP, POWER_SPENDING};

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const READS: &[Read] = &[Read { dataset: &POWER_SPENDING, params: &[("currency", Param::Fixed("political"))] }];
const CHOOSE: &str = "Choose a country to see its political power spending.";
const NONE: &str = "The recording holds no political power spending for";
const NOT_PARTS: &str = "The dataset is not a power spending table";
const NO_WHOLE: &str = "The recording holds no whole for this country at this hour.";

fn text<'t>(t: &'t Table, row: usize, column: usize) -> Option<&'t str> {
    match t.cell(row, column) {
        Cell::Text(text) => text.text().map(|t| t.as_str()),
        _ => None,
    }
}

fn tag_of(owner: &str) -> &str {
    owner.split_once('#').map_or(owner, |(tag, _)| tag)
}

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
    let tag = options.country(COUNTRY.name).ok_or(CHOOSE)?;
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or_else(|| NOT_PARTS.to_owned());
    let (owner_col, part_col, parent_col, name_col, value_col, comp_col) = (
        column(OWNER.key)?,
        column(PART.key)?,
        column(PARENT.key)?,
        column(NAME.key)?,
        column(VALUE)?,
        column(COMPOSITION.key)?,
    );
    let paint_col = t.column(PAINT.key);
    let art_col = t.column(ART.key);
    let gained_col = t.column(GAINED.key);
    let lost_col = t.column(LOST_AT_CAP.key);

    let rows: Vec<usize> = (0..t.len()).filter(|&i| text(t, i, owner_col).is_some_and(|o| tag_of(o) == tag)).collect();
    let mut owners: Vec<&str> = rows.iter().filter_map(|&i| text(t, i, owner_col)).collect();
    owners.sort_unstable();
    owners.dedup();
    match owners.as_slice() {
        [] => return Err(format!("{NONE} {tag} at this hour")),
        [_] => {}
        many => return Err(format!("{tag} is held by {} at this hour; choose one of them", many.join(" and "))),
    }

    let format = t.columns().get(value_col).map_or(Format::Integer, |c| c.format.clone());
    let mut b = BreakdownBuilder::ring(hour, "Spent", format);
    b.unit("PP");

    let value_of = |i: usize| t.cell(i, value_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NONE)));
    let why_of = |i: usize| text(t, i, comp_col).filter(|w| !w.is_empty());
    let who_of = |i: usize| {
        let named = match t.cell(i, name_col) {
            Cell::Text(text) => text.clone(),
            _ => TextValue::NotRecorded(reason(NONE)),
        };
        let who = match paint_col.map(|c| t.cell(i, c)) {
            Some(Cell::Paint(p)) => Who::new(named, *p),
            _ => Who::unpainted(named),
        };
        match art_col.map(|c| t.cell(i, c)) {
            Some(Cell::Art(a)) => who.art(a.clone()),
            _ => who,
        }
    };

    let whole = rows.iter().copied().find(|&i| text(t, i, part_col).is_none());
    b.whole(whole.map_or_else(|| Value::NotRecorded(reason(NO_WHOLE)), value_of));
    if let Some(why) = whole.and_then(why_of) {
        b.unsplit(why);
    }
    if let Some(i) = whole
        && let Some(gained) = gained_col.and_then(|c| t.cell(i, c).value())
    {
        let lost = lost_col.and_then(|c| t.cell(i, c).value());
        let note = comparison_note(gained, lost);
        b.comparison("Gained", gained.clone(), note.as_deref());
    }

    let tops: Vec<(usize, &str)> = rows
        .iter()
        .filter_map(|&i| match (text(t, i, part_col), text(t, i, parent_col)) {
            (Some(key), None) => Some((i, key)),
            _ => None,
        })
        .collect();
    for (at, &(i, key)) in tops.iter().enumerate() {
        let row = b.part(key, who_of(i), value_of(i));
        if let Some(why) = why_of(i) {
            row.note(why);
        }
        let tint = u8::try_from(at).map_or(Tint::Neutral, Tint::Of);
        for &c in rows.iter().filter(|&&c| text(t, c, parent_col) == Some(key)) {
            if let Some(child) = text(t, c, part_col) {
                let child_row = b.child(key, child, who_of(c), tint, value_of(c));
                if let Some(why) = why_of(c) {
                    child_row.note(why);
                }
            }
        }
    }

    b.build().map_err(|e| e.to_string())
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
    program: Program::Breakdown(political_breakdown),
};
