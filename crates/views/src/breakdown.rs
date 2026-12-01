use dataset::State;
use dataset::parts::{ART, NAME, OWNER, PAINT, PARENT, PART, VALUE};
use widget_breakdown::{BreakdownBuilder, BreakdownModel, Form, Tint, Who};
use widget_core::model::{Cell, Table, Valid};
use widget_core::{Format, TextValue, Value};

use crate::Options;
use crate::common::COUNTRY;

#[derive(Clone, Copy, Debug)]
pub struct RingLook {
    pub label: &'static str,
    pub choose: &'static str,
    pub none: &'static str,
}

const NO_WHOLE: &str = "The recording holds no whole for this country at this hour.";
const NOT_PARTS: &str = "The dataset is not a parts table";

fn text<'t>(t: &'t Table, row: usize, column: usize) -> Option<&'t str> {
    match t.cell(row, column) {
        Cell::Text(text) => text.text().map(|t| t.as_str()),
        _ => None,
    }
}

fn tag_of(owner: &str) -> &str {
    owner.split_once('#').map_or(owner, |(tag, _)| tag)
}

pub fn ring(look: &RingLook, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    breakdown(look, Form::Ring, options, state, hour)
}

pub fn breakdown(look: &RingLook, form: Form, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let tag = options.country(COUNTRY.name).ok_or(look.choose)?;
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or(NOT_PARTS);
    let (owner, part, parent, name, value, composition) = (column(OWNER.key)?, column(PART.key)?, column(PARENT.key)?, column(NAME.key)?, column(VALUE)?, column(dataset::COMPOSITION.key)?);
    let (paint, art) = (t.column(PAINT.key), t.column(ART.key));
    let rows: Vec<usize> = (0..t.len()).filter(|&i| text(t, i, owner).is_some_and(|o| tag_of(o) == tag)).collect();
    let mut owners: Vec<&str> = rows.iter().filter_map(|&i| text(t, i, owner)).collect();
    owners.sort_unstable();
    owners.dedup();
    match owners.as_slice() {
        [] => return Err(format!("{} {tag} at this hour", look.none)),
        [_] => {}
        many => return Err(format!("{tag} is held by {} at this hour; choose one of them", many.join(" and "))),
    }
    let format = t.columns().get(value).map_or(Format::Integer, |c| c.format.clone());
    let mut b = match form {
        Form::Ring => BreakdownBuilder::ring(hour, look.label, format),
        Form::Mosaic => BreakdownBuilder::mosaic(hour, look.label, format),
        Form::Parts => BreakdownBuilder::parts(hour, look.label, format),
    };
    let value_of = |i: usize| t.cell(i, value).value().cloned().unwrap_or_else(|| Value::NotRecorded(dataset::rows::reason(look.none)));
    let why = |i: usize| text(t, i, composition).filter(|w| !w.is_empty());
    let who = |i: usize| {
        let named = match t.cell(i, name) {
            Cell::Text(text) => text.clone(),
            _ => TextValue::NotRecorded(dataset::rows::reason(look.none)),
        };
        let who = match paint.map(|c| t.cell(i, c)) {
            Some(Cell::Paint(p)) => Who::new(named, *p),
            _ => Who::unpainted(named),
        };
        match art.map(|c| t.cell(i, c)) {
            Some(Cell::Art(a)) => who.art(a.clone()),
            _ => who,
        }
    };
    let whole = rows.iter().copied().find(|&i| text(t, i, part).is_none());
    b.whole(whole.map_or_else(|| Value::NotRecorded(dataset::rows::reason(NO_WHOLE)), value_of));
    if let Some(why) = whole.and_then(why) {
        b.unsplit(why);
    }
    let tops: Vec<(usize, &str)> = rows.iter().filter_map(|&i| match (text(t, i, part), text(t, i, parent)) {
        (Some(key), None) => Some((i, key)),
        _ => None,
    }).collect();
    for (at, &(i, key)) in tops.iter().enumerate() {
        let row = b.part(key, who(i), value_of(i));
        if let Some(why) = why(i) {
            row.note(why);
        }
        let tint = u8::try_from(at).map_or(Tint::Neutral, Tint::Of);
        for &c in rows.iter().filter(|&&c| text(t, c, parent) == Some(key)) {
            if let Some(child) = text(t, c, part) {
                b.child(key, child, who(c), tint, value_of(c));
            }
        }
    }
    b.build().map_err(|e| e.to_string())
}
