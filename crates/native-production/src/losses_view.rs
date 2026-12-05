use dataset::parts::{ART, NAME, OWNER, PAINT, PARENT, PART, VALUE};
use dataset::rows::reason;
use dataset::{COMPOSITION, State};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_breakdown::{BreakdownBuilder, BreakdownModel, Tint, Who, child_key};
use widget_core::model::{Cell, Table, Valid};
use widget_core::{Format, TextValue, Value};

use crate::losses::{LOSSES, SOURCE};

pub const LAND_SOURCE: OptionSpec = OptionSpec {
    name: "land-source",
    label: "Land Losses From",
    kind: OptionKind::Choice { choices: &[("destruction", "Every Destruction"), ("combat-log", "Game's Combat Log")], default: "destruction" },
};

const OPTIONS: &[OptionSpec] = &[COUNTRY, LAND_SOURCE];
const READS: &[Read] = &[Read { dataset: &LOSSES, params: &[(SOURCE.name, Param::Option(LAND_SOURCE.name))] }];
const CHOOSE: &str = "Choose a country to see its equipment losses.";
const NONE: &str = "Equipment losses hold no country";
const NOT_PARTS: &str = "The dataset is not a parts table";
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

fn losses_ring(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let tag = options.country(COUNTRY.name).ok_or_else(|| CHOOSE.to_owned())?;
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or(NOT_PARTS);
    let (owner, part, parent, name, value, composition) = (column(OWNER.key)?, column(PART.key)?, column(PARENT.key)?, column(NAME.key)?, column(VALUE)?, column(COMPOSITION.key)?);
    let (paint, art) = (t.column(PAINT.key), t.column(ART.key));
    let rows: Vec<usize> = (0..t.len()).filter(|&i| text(t, i, owner).is_some_and(|o| tag_of(o) == tag)).collect();
    let mut owners: Vec<&str> = rows.iter().filter_map(|&i| text(t, i, owner)).collect();
    owners.sort_unstable();
    owners.dedup();
    match owners.as_slice() {
        [] => return Err(format!("{NONE} {tag} at this hour")),
        [_] => {}
        many => return Err(format!("{tag} is held by {} at this hour; choose one of them", many.join(" and "))),
    }
    let format = t.columns().get(value).map_or(Format::Integer, |c| c.format.clone());
    let value_of = |i: usize| t.cell(i, value).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NONE)));
    let why = |i: usize| text(t, i, composition).filter(|w| !w.is_empty());
    let who = |i: usize| {
        let named = match t.cell(i, name) {
            Cell::Text(text) => text.clone(),
            _ => TextValue::NotRecorded(reason(NONE)),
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
    let under = |key: &str| -> Vec<(usize, &str)> {
        rows.iter().copied().filter(|&i| text(t, i, parent) == Some(key)).filter_map(|i| text(t, i, part).map(|k| (i, k))).collect()
    };
    let whole = rows.iter().copied().find(|&i| text(t, i, part).is_none());
    let tops: Vec<(usize, &str)> = rows
        .iter()
        .filter_map(|&i| match (text(t, i, part), text(t, i, parent)) {
            (Some(key), None) => Some((i, key)),
            _ => None,
        })
        .collect();

    let mut b = BreakdownBuilder::ring(hour, "Lost", format);
    b.unit("Units");
    b.whole(whole.map_or_else(|| Value::NotRecorded(reason(NO_WHOLE)), value_of));
    if let Some(w) = whole.and_then(why).filter(|_| tops.is_empty()) {
        b.unsplit(w);
    }
    for (at, &(i, top)) in tops.iter().enumerate() {
        let row = b.part(top, who(i), value_of(i));
        if let Some(note) = why(i) {
            row.note(note);
        }
        let tint = u8::try_from(at).map_or(Tint::Neutral, Tint::Of);
        for (m, mid) in under(top) {
            b.child(top, mid, who(m), tint, value_of(m));
            let parent_key = child_key(top, mid);
            for (l, leaf) in under(&format!("{top}/{mid}")) {
                b.child(&parent_key, leaf, who(l), tint, value_of(l));
            }
        }
    }
    b.build().map_err(|e| e.to_string())
}

pub static DEFAULT: View = View {
    kind: "equipment-losses",
    view: "default",
    title: "Equipment Losses",
    group: "Army",
    label: "Ring",
    family: Family::Breakdown,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(losses_ring)),
};
