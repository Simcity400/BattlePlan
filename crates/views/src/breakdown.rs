use std::collections::{HashMap, HashSet};

use dataset::State;
use dataset::parts::{ART, NAME, OWNER, PAINT, PARENT, PART, VALUE};
use dataset::rows::reason;
use widget_breakdown::{BreakdownBuilder, BreakdownModel, Comparison, Form, Tint, Who, child_key};
use widget_core::model::{Cell, Table, Valid};
use widget_core::{Format, TextValue, Value};

use crate::{OptionKind, OptionSpec, Options};
use crate::common::COUNTRY;

#[derive(Clone, Copy, Debug)]
pub struct RingLook {
    pub label: &'static str,
    pub choose: &'static str,
    pub none: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub enum Scope {
    Country { choose: &'static str, none: &'static str },
    Owner { owner: &'static str, missing: &'static str },
}

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub label: &'static str,
    pub unit: Option<&'static str>,
    pub period: Option<&'static str>,
    pub scope: Scope,
}

impl Look {
    pub const fn country(label: &'static str, choose: &'static str, none: &'static str) -> Self {
        Self { label, unit: None, period: None, scope: Scope::Country { choose, none } }
    }

    pub const fn world(label: &'static str, missing: &'static str) -> Self {
        Self { label, unit: None, period: None, scope: Scope::Owner { owner: "world", missing } }
    }

    pub const fn unit(mut self, unit: &'static str) -> Self {
        self.unit = Some(unit);
        self
    }

    pub const fn period(mut self, period: &'static str) -> Self {
        self.period = Some(period);
        self
    }
}

#[derive(Clone, Debug)]
pub struct Part {
    pub key: String,
    pub who: Who,
    pub value: Value,
    pub note: Option<String>,
    pub children: Vec<Part>,
}

#[derive(Clone, Debug)]
pub struct Parts {
    pub format: Format,
    pub whole: Value,
    pub whole_row: Option<usize>,
    pub unsplit: Option<String>,
    pub comparison: Option<Comparison>,
    pub parts: Vec<Part>,
}

impl Parts {
    pub fn unrecorded(format: Format, why: &str) -> Self {
        Self { format, whole: Value::NotRecorded(reason(why)), whole_row: None, unsplit: Some(why.to_owned()), comparison: None, parts: Vec::new() }
    }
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

struct Columns {
    name: usize,
    value: usize,
    composition: usize,
    paint: Option<usize>,
    art: Option<usize>,
}

fn value_of(t: &Table, cols: &Columns, row: usize, fallback: &str) -> Value {
    t.cell(row, cols.value).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(fallback)))
}

fn why_of(t: &Table, cols: &Columns, row: usize) -> Option<String> {
    text(t, row, cols.composition).filter(|w| !w.is_empty()).map(str::to_owned)
}

fn who_of(t: &Table, cols: &Columns, row: usize, fallback: &str) -> Who {
    let named = match t.cell(row, cols.name) {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(fallback)),
    };
    let who = match cols.paint.map(|c| t.cell(row, c)) {
        Some(Cell::Paint(p)) => Who::new(named, *p),
        _ => Who::unpainted(named),
    };
    match cols.art.map(|c| t.cell(row, c)) {
        Some(Cell::Art(a)) => who.art(a.clone()),
        _ => who,
    }
}

fn collect(
    t: &Table,
    cols: &Columns,
    fallback: &str,
    by_parent: &HashMap<String, Vec<(usize, &str)>>,
    visited: &mut HashSet<usize>,
    parent_path: &str,
) -> Vec<Part> {
    let Some(entries) = by_parent.get(parent_path) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(entries.len());
    for &(row, key) in entries {
        if !visited.insert(row) {
            continue;
        }
        let path = format!("{parent_path}/{key}");
        let children = collect(t, cols, fallback, by_parent, visited, &path);
        out.push(Part {
            key: key.to_owned(),
            who: who_of(t, cols, row, fallback),
            value: value_of(t, cols, row, fallback),
            note: why_of(t, cols, row),
            children,
        });
    }
    out
}

pub fn read(look: &Look, options: &Options, state: &State) -> Result<Parts, String> {
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or(NOT_PARTS);
    let (owner, part, parent, name, value, composition) =
        (column(OWNER.key)?, column(PART.key)?, column(PARENT.key)?, column(NAME.key)?, column(VALUE)?, column(dataset::COMPOSITION.key)?);
    let cols = Columns { name, value, composition, paint: t.column(PAINT.key), art: t.column(ART.key) };
    let (rows, whole_missing, fallback): (Vec<usize>, &str, &str) = match look.scope {
        Scope::Country { choose, none } => {
            let tag = options.country(COUNTRY.name).ok_or(choose)?;
            let rows: Vec<usize> = (0..t.len()).filter(|&i| text(t, i, owner).is_some_and(|o| tag_of(o) == tag)).collect();
            let mut owners: Vec<&str> = rows.iter().filter_map(|&i| text(t, i, owner)).collect();
            owners.sort_unstable();
            owners.dedup();
            match owners.as_slice() {
                [] => return Err(format!("{none} {tag} at this hour")),
                [_] => {}
                many => return Err(format!("{tag} is held by {} at this hour; choose one of them", many.join(" and "))),
            }
            (rows, NO_WHOLE, none)
        }
        Scope::Owner { owner: want, missing } => {
            let rows: Vec<usize> = (0..t.len()).filter(|&i| text(t, i, owner) == Some(want)).collect();
            (rows, missing, missing)
        }
    };
    let format = t.columns().get(cols.value).map_or(Format::Integer, |c| c.format.clone());
    let whole_row = rows.iter().copied().find(|&i| text(t, i, part).is_none());
    let whole = whole_row.map_or_else(|| Value::NotRecorded(reason(whole_missing)), |i| value_of(t, &cols, i, fallback));
    let unsplit = whole_row.and_then(|i| why_of(t, &cols, i));
    let mut tops: Vec<(usize, &str)> = Vec::new();
    let mut by_parent: HashMap<String, Vec<(usize, &str)>> = HashMap::new();
    for &i in &rows {
        if let Some(key) = text(t, i, part) {
            match text(t, i, parent) {
                None => tops.push((i, key)),
                Some(p) => by_parent.entry(p.to_owned()).or_default().push((i, key)),
            }
        }
    }
    let mut visited = HashSet::with_capacity(rows.len());
    let mut parts = Vec::with_capacity(tops.len());
    for (row, key) in tops {
        if !visited.insert(row) {
            continue;
        }
        let children = collect(t, &cols, fallback, &by_parent, &mut visited, key);
        parts.push(Part {
            key: key.to_owned(),
            who: who_of(t, &cols, row, fallback),
            value: value_of(t, &cols, row, fallback),
            note: why_of(t, &cols, row),
            children,
        });
    }
    Ok(Parts { format, whole, whole_row, unsplit, comparison: None, parts })
}

fn part_tag(key: &str) -> Option<&str> {
    let (tag, slot) = key.split_once('#')?;
    (!tag.is_empty() && slot.parse::<u64>().is_ok()).then_some(tag)
}

fn emit_children(b: &mut BreakdownBuilder, parent: &str, tint: Tint, children: Vec<Part>) {
    for child in children {
        let mut row = b.child(parent, &child.key, child.who, tint, child.value);
        if let Some(tag) = part_tag(&child.key) {
            row = row.country(tag);
        }
        if let Some(note) = child.note.as_deref() {
            row.note(note);
        }
        if !child.children.is_empty() {
            let key = child_key(parent, &child.key);
            emit_children(b, &key, tint, child.children);
        }
    }
}

pub fn build(look: &Look, form: Form, parts: Parts, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    build_named(look, form, true, parts, hour)
}

pub fn build_named(look: &Look, form: Form, names_in_ring: bool, parts: Parts, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let mut b = BreakdownBuilder::new(hour, form, look.label, parts.format);
    b.names_in_ring(names_in_ring);
    if let Some(unit) = look.unit {
        b.unit(unit);
    }
    if let Some(period) = look.period {
        b.period(TextValue::from_option(Some(period), reason(period)));
    }
    b.whole(parts.whole);

    if let Some(why) = parts.unsplit.as_deref() {
        b.unsplit(why);
    }
    if let Some(comparison) = parts.comparison {
        b.comparison(&comparison.label, comparison.value, comparison.note.as_deref());
    }
    for (at, top) in parts.parts.into_iter().enumerate() {
        let mut row = b.part(&top.key, top.who, top.value);
        if let Some(tag) = part_tag(&top.key) {
            row = row.country(tag);
        }
        if let Some(note) = top.note.as_deref() {
            row.note(note);
        }
        let tint = u8::try_from(at).map_or(Tint::Neutral, Tint::Of);
        emit_children(&mut b, &top.key, tint, top.children);
    }
    b.build().map_err(|e| e.to_string())
}

pub fn project(look: &Look, form: Form, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    build(look, form, read(look, options, state)?, hour)
}

pub fn ring(look: &RingLook, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    breakdown(look, Form::Ring, options, state, hour)
}

pub fn breakdown(look: &RingLook, form: Form, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    project(&Look::country(look.label, look.choose, look.none), form, options, state, hour)
}

pub const FORM: OptionSpec = OptionSpec {
    name: "form",
    label: "Layout",
    kind: OptionKind::Choice { choices: &[("ring", "Ring"), ("parts", "Parts"), ("mosaic", "Mosaic")], default: "ring" },
};

pub const NAMES_IN_RING: OptionSpec = OptionSpec { name: "namesInRing", label: "Names In Ring", kind: OptionKind::Toggle { default: true } };

pub fn form_of(options: &Options) -> Form {
    match options.choice(FORM.name) {
        "parts" => Form::Parts,
        "mosaic" => Form::Mosaic,
        _ => Form::Ring,
    }
}

pub fn laid_out(look: &RingLook, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let look = Look::country(look.label, look.choose, look.none);
    build_named(&look, form_of(options), options.toggle(NAMES_IN_RING.name), read(&look, options, state)?, hour)
}
