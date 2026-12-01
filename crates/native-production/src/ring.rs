use dataset::parts::{ART, NAME, OWNER, PAINT, PARENT, PART, VALUE};
use dataset::rows::reason;
use dataset::{COMPOSITION, State};
use views::common::COUNTRY;
use views::{Options, Side};
use widget_breakdown::{BreakdownBuilder, BreakdownModel, Tint, Who, child_key};
use widget_core::model::{Cell, Table, Valid};
use widget_core::{Format, TextValue, Value};

use crate::tree::Sum;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    pub label: &'static str,
    pub unit: &'static str,
    pub choose: &'static str,
    pub none: &'static str,
}

const NOT_PARTS: &str = "The dataset is not a parts table";
const NO_WHOLE: &str = "The recording holds no whole for this country at this hour.";

pub(crate) struct Node {
    key: String,
    who: Who,
    value: Value,
    note: Option<String>,
    kids: Vec<Node>,
}

impl Node {
    pub(crate) fn new(key: &str, who: Who, value: Value, kids: Vec<Node>) -> Node {
        Node { key: key.to_owned(), who, value, note: None, kids }
    }

    pub(crate) fn key(&self) -> &str {
        &self.key
    }
}

pub(crate) struct Owned {
    pub whole: Value,
    pub why: Option<String>,
    pub tops: Vec<Node>,
}

fn text<'t>(t: &'t Table, row: usize, column: usize) -> Option<&'t str> {
    match t.cell(row, column) {
        Cell::Text(text) => text.text().map(|t| t.as_str()),
        _ => None,
    }
}

fn tag_of(owner: &str) -> &str {
    owner.split_once('#').map_or(owner, |(tag, _)| tag)
}

pub(crate) fn format(state: &State) -> Format {
    let t = &state.table;
    t.column(VALUE).and_then(|c| t.columns().get(c)).map_or(Format::Integer, |c| c.format.clone())
}

pub(crate) fn owned(look: &Look, state: &State, tag: &str) -> Result<Owned, String> {
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or(NOT_PARTS);
    let (owner, part, parent, name, value, composition) = (column(OWNER.key)?, column(PART.key)?, column(PARENT.key)?, column(NAME.key)?, column(VALUE)?, column(COMPOSITION.key)?);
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
    let value_of = |i: usize| t.cell(i, value).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(look.none)));
    let why = |i: usize| text(t, i, composition).filter(|w| !w.is_empty()).map(str::to_owned);
    let who = |i: usize| {
        let named = match t.cell(i, name) {
            Cell::Text(text) => text.clone(),
            _ => TextValue::NotRecorded(reason(look.none)),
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
    let node = |i: usize, key: &str, kids: Vec<Node>| Node { key: key.to_owned(), who: who(i), value: value_of(i), note: why(i), kids };
    let under = |key: &str| -> Vec<(usize, &str)> { rows.iter().copied().filter(|&i| text(t, i, parent) == Some(key)).filter_map(|i| text(t, i, part).map(|k| (i, k))).collect() };
    let whole = rows.iter().copied().find(|&i| text(t, i, part).is_none());
    let tops = rows
        .iter()
        .filter_map(|&i| match (text(t, i, part), text(t, i, parent)) {
            (Some(key), None) => Some((i, key)),
            _ => None,
        })
        .map(|(i, top)| {
            let mids = under(top).into_iter().map(|(m, mid)| node(m, mid, under(&format!("{top}/{mid}")).into_iter().map(|(l, leaf)| node(l, leaf, Vec::new())).collect())).collect();
            node(i, top, mids)
        })
        .collect();
    Ok(Owned { whole: whole.map_or_else(|| Value::NotRecorded(reason(NO_WHOLE)), value_of), why: whole.and_then(why), tops })
}

pub(crate) fn beside(look: &Look, side: Option<&Side>, tag: &str) -> Owned {
    match side {
        Some(Side::Read(state)) => owned(look, state, tag).unwrap_or_else(|why| Owned { whole: Value::NotRecorded(reason(&why)), why: Some(why), tops: Vec::new() }),
        Some(Side::Without(why)) => Owned { whole: Value::NotRecorded(reason(why)), why: Some(why.to_string()), tops: Vec::new() },
        None => Owned { whole: Value::NotRecorded(reason(look.none)), why: Some(look.none.to_owned()), tops: Vec::new() },
    }
}

pub(crate) fn sum(values: &[&Value]) -> Value {
    let mut sum = Sum::default();
    for value in values {
        sum.add(value);
    }
    sum.value()
}

pub(crate) fn tag<'o>(look: &Look, options: &'o Options) -> Result<&'o str, String> {
    options.country(COUNTRY.name).ok_or_else(|| look.choose.to_owned())
}

pub(crate) fn build(look: &Look, format: Format, owned: Owned, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let mut b = BreakdownBuilder::ring(hour, look.label, format);
    b.unit(look.unit);
    b.whole(owned.whole);
    if let Some(why) = owned.why.as_deref().filter(|_| owned.tops.is_empty()) {
        b.unsplit(why);
    }
    for (at, top) in owned.tops.into_iter().enumerate() {
        let row = b.part(&top.key, top.who, top.value);
        if let Some(note) = top.note.as_deref() {
            row.note(note);
        }
        let tint = u8::try_from(at).map_or(Tint::Neutral, Tint::Of);
        for mid in top.kids {
            b.child(&top.key, &mid.key, mid.who, tint, mid.value);
            let parent = child_key(&top.key, &mid.key);
            for leaf in mid.kids {
                b.child(&parent, &leaf.key, leaf.who, tint, leaf.value);
            }
        }
    }
    b.build().map_err(|e| e.to_string())
}

pub(crate) fn ring(look: &Look, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let tag = tag(look, options)?;
    build(look, format(state), owned(look, state, tag)?, hour)
}
