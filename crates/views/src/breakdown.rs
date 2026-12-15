use std::collections::{HashMap, HashSet};

use dataset::State;
use dataset::parts::{ART, NAME, OWNER, PAINT, PARENT, PART, VALUE};
use dataset::rows::reason;
use widget_models::breakdown::{BreakdownBuilder, BreakdownModel, Detail, Form, Who, child_key};
use widget_data::model::{Cell, Table, Valid};
use widget_data::{Format, TextValue, Value};

use crate::common::COUNTRY;
use crate::{OptionKind, OptionSpec, Options};

pub const LABELS: &str = "labels";
pub const LABELS_ON_BAR: OptionSpec = OptionSpec { name: LABELS, label: "Labels On Bar", kind: OptionKind::Toggle { default: true } };
pub const LABELS_ON_RING: OptionSpec = OptionSpec { name: LABELS, label: "Labels On Ring", kind: OptionKind::Toggle { default: true } };
pub const IC_DECIMALS: OptionSpec = OptionSpec { name: "icDecimals", label: "IC Decimals", kind: OptionKind::decimals(0) };
pub const DECIMALS: OptionSpec = OptionSpec { name: "decimals", label: "Decimals", kind: OptionKind::decimals(0) };

pub const CHART: &[&str] = &[LABELS, IC_DECIMALS.name, DECIMALS.name];

pub const PARTS_FORMS: &[(&str, &str)] = &[("parts", "Parts"), ("ring", "Ring"), ("mosaic", "Mosaic")];

pub const fn labels_for(form: Form) -> Option<OptionSpec> {
    match form {
        Form::Parts => Some(LABELS_ON_BAR),
        Form::Ring => Some(LABELS_ON_RING),
        Form::Mosaic => None,
    }
}

pub fn label_of(form: Form) -> &'static str {
    match form {
        Form::Parts => "Parts",
        Form::Ring => "Ring",
        Form::Mosaic => "Mosaic",
    }
}

pub fn view_of(form: Form) -> &'static str {
    form.view()
}

#[derive(Clone, Copy, Debug)]
pub enum Scope {
    Country { choose: &'static str, none: &'static str },
    Owner { owner: &'static str, missing: &'static str },
}

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub title: &'static str,
    pub label: &'static str,
    pub unit: Option<&'static str>,
    pub scope: Scope,
    pub nothing: &'static str,
}

impl Look {
    pub const fn country(title: &'static str, label: &'static str, choose: &'static str, none: &'static str) -> Self {
        Self { title, label, unit: None, scope: Scope::Country { choose, none }, nothing: NOTHING }
    }

    pub const fn world(title: &'static str, label: &'static str, missing: &'static str) -> Self {
        Self { title, label, unit: None, scope: Scope::Owner { owner: "world", missing }, nothing: NOTHING }
    }

    pub const fn unit(mut self, unit: &'static str) -> Self {
        self.unit = Some(unit);
        self
    }

    pub const fn label(mut self, label: &'static str) -> Self {
        self.label = label;
        self
    }

    pub const fn nothing(mut self, nothing: &'static str) -> Self {
        self.nothing = nothing;
        self
    }
}

#[derive(Clone, Debug)]
pub struct Part {
    pub key: String,
    pub who: Who,
    pub value: Value,
    pub note: Option<String>,
    pub title: Option<String>,
    pub count: Option<Value>,
    pub qualify: Vec<String>,
    pub rest: bool,
    pub children: Vec<Part>,
}

impl Part {
    pub fn new(key: impl Into<String>, who: Who, value: Value) -> Self {
        Self { key: key.into(), who, value, note: None, title: None, count: None, qualify: Vec::new(), rest: false, children: Vec::new() }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub fn children(mut self, children: Vec<Part>) -> Self {
        self.children = children;
        self
    }

    pub fn walk_mut(&mut self, f: &mut impl FnMut(&mut Part, usize), depth: usize) {
        f(self, depth);
        for c in &mut self.children {
            c.walk_mut(f, depth + 1);
        }
    }
}

#[derive(Clone, Debug)]
pub struct Parts {
    pub format: Format,
    pub whole: Value,
    pub whole_row: Option<usize>,
    pub unsplit: Option<String>,
    pub parts: Vec<Part>,
    pub details: Vec<(Option<String>, Detail)>,
    pub since: Option<(String, String)>,
    pub count_label: Option<(&'static str, Option<&'static str>)>,
    pub empty: Option<String>,
    pub why: Option<String>,
    pub holds: Vec<widget_data::OptionHold>,
}

impl Parts {
    pub fn new(format: Format, whole: Value) -> Self {
        Self { format, whole, whole_row: None, unsplit: None, parts: Vec::new(), details: Vec::new(), since: None, count_label: None, empty: None, why: None, holds: Vec::new() }
    }

    pub fn unrecorded(format: Format, why: &str) -> Self {
        Self { unsplit: Some(why.to_owned()), ..Self::new(format, Value::NotRecorded(reason(why))) }
    }

    pub fn walk_mut(&mut self, mut f: impl FnMut(&mut Part, usize)) {
        for p in &mut self.parts {
            p.walk_mut(&mut f, 0);
        }
    }
}

const NO_WHOLE: &str = "The recording holds no whole for this country at this hour.";
const NOT_PARTS: &str = "The dataset is not a parts table";
pub const PARTS_NOT_RECORDED: &str = "Parts Not Recorded";
pub const NOTHING: &str = "Nothing Yet";

fn text(t: &Table, row: usize, column: usize) -> Option<&str> {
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

fn collect(t: &Table, cols: &Columns, fallback: &str, by_parent: &HashMap<String, Vec<(usize, &str)>>, visited: &mut HashSet<usize>, parent_path: &str) -> Vec<Part> {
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
        let mut part = Part::new(key, who_of(t, cols, row, fallback), value_of(t, cols, row, fallback)).children(children);
        part.note = why_of(t, cols, row);
        out.push(part);
    }
    out
}

pub fn since<'a>(end: &'a State, start: Option<&State>) -> std::borrow::Cow<'a, State> {
    let Some(start) = start.filter(|start| start.missing.is_none()) else { return std::borrow::Cow::Borrowed(end) };
    let (Some(at), Some(from)) = (end.table.column(VALUE), start.table.column(VALUE)) else { return std::borrow::Cow::Borrowed(end) };
    let part = end.table.column(PART.key);
    let mut out = Table::new(end.table.columns().to_vec());
    for (row, held) in end.table.rows().iter().enumerate() {
        let mut cells = held.cells.clone();
        let spent = match (start.table.position(&held.key).and_then(|s| start.table.cell(s, from).value()), end.table.cell(row, at).value()) {
            (Some(was), Some(now)) => now.difference(was).ok(),
            _ => None,
        };
        if let Some(spent) = spent {
            let whole = part.is_none_or(|c| text(&end.table, row, c).is_none());
            if spent.exact().is_some_and(|v| v == widget_data::Fixed::ZERO) && !whole {
                continue;
            }
            cells.make_mut()[at] = Cell::Value(spent);
        }
        let _ = out.push(held.key.clone(), cells);
    }
    std::borrow::Cow::Owned(State { table: out, missing: end.missing.clone(), population: end.population.clone() })
}

pub fn read(look: &Look, options: &Options, state: &State) -> Result<Parts, crate::Blocked> {
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or(NOT_PARTS);
    let (owner, part, parent, name, value, composition) = (column(OWNER.key).map_err(crate::not_recorded)?, column(PART.key).map_err(crate::not_recorded)?, column(PARENT.key).map_err(crate::not_recorded)?, column(NAME.key).map_err(crate::not_recorded)?, column(VALUE).map_err(crate::not_recorded)?, column(dataset::COMPOSITION.key).map_err(crate::not_recorded)?);
    let cols = Columns { name, value, composition, paint: t.column(PAINT.key), art: t.column(ART.key) };
    let (rows, whole_missing, fallback): (Vec<usize>, &str, &str) = match look.scope {
        Scope::Country { none, .. } => {
            let tag = options.country(COUNTRY.name).ok_or_else(crate::common::choose_country)?;
            let rows: Vec<usize> = (0..t.len()).filter(|&i| text(t, i, owner).is_some_and(|o| tag_of(o) == tag)).collect();
            let mut owners: Vec<&str> = rows.iter().filter_map(|&i| text(t, i, owner)).collect();
            owners.sort_unstable();
            owners.dedup();
            match owners.as_slice() {
                [] => return Err(crate::not_recorded(format!("{none} {tag} at this hour"))),
                [_] => {}
                _ => return Err(crate::common::shared_tag()),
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
        let mut part = Part::new(key, who_of(t, &cols, row, fallback), value_of(t, &cols, row, fallback)).children(children);
        part.note = why_of(t, &cols, row);
        parts.push(part);
    }
    Ok(Parts { whole_row, unsplit, parts, ..Parts::new(format, whole) })
}

fn part_tag(key: &str) -> Option<&str> {
    let (tag, slot) = key.split_once('#')?;
    let slot = slot.split_once('@').map_or(slot, |(s, _)| s);
    (!tag.is_empty() && slot.parse::<u64>().is_ok()).then_some(tag)
}

fn emit(b: &mut BreakdownBuilder, parent: Option<&str>, mut part: Part, colours: Option<&crate::CountryColours>) {
    let key = match parent {
        Some(p) => child_key(p, &part.key),
        None => part.key.clone(),
    };
    let holder = part.key.rsplit('/').next().unwrap_or(&part.key);
    let tag = part_tag(holder);
    if tag.is_some() {
        part.who.paint = widget_data::series::country_paint(colours, holder).or(part.who.paint);
    }
    let mut row = match parent {
        Some(p) => b.child(p, &part.key, part.who, part.value),
        None => b.part(&part.key, part.who, part.value),
    };
    if let Some(tag) = tag {
        row = row.country(tag);
    }
    if let Some(note) = part.note.as_deref() {
        row = row.note(note);
    }
    if let Some(title) = part.title.as_deref() {
        row = row.title(title);
    }
    if let Some(count) = part.count {
        row = row.count(count);
    }
    if !part.qualify.is_empty() {
        let q: Vec<&str> = part.qualify.iter().map(String::as_str).collect();
        row = row.qualify(&q);
    }
    if part.rest {
        row.rest();
    }
    for child in part.children {
        emit(b, Some(&key), child, colours);
    }
}

pub struct Setup<'a> {
    pub form: Form,
    pub basis: &'a str,
    pub hierarchy: &'a str,
}

pub fn build(look: &Look, shape: &Setup<'_>, options: &Options, parts: Parts, hour: i32) -> Result<Valid<BreakdownModel>, crate::Blocked> {
    let mut b = BreakdownBuilder::new(hour, shape.form, look.label, parts.format);
    b.title(look.title).basis(shape.basis).hierarchy(shape.hierarchy).labels(options.toggle_or(LABELS, true));
    b.placed(crate::chart::legend_at(options)).hidden(&crate::chart::hidden(options));
    if let Some(unit) = look.unit {
        b.unit(unit);
    }
    if let Some((label, per)) = parts.count_label {
        b.count_label(label);
        if let Some(per) = per {
            b.per_unit(per);
        }
    }
    if let Some((date, why)) = &parts.since {
        b.since(date, why);
    }
    match (&parts.empty, &parts.why) {
        (Some(e), Some(why)) => {
            b.empty_because(e, why);
        }
        (Some(e), None) => {
            b.empty(e);
        }
        _ => {}
    }
    let zero = parts.whole.is_nothing();
    if zero && parts.parts.is_empty() && parts.empty.is_none() {
        let said = widget_data::body::nothing(look.nothing, [&parts.whole]);
        let said = match (&parts.why, said.why()) {
            (Some(why), None) => widget_data::body::Empty::because(said.label(), why),
            _ => said,
        };
        b.empty_state(said);
    }
    let unsplit = parts.unsplit.filter(|_| parts.parts.is_empty() && parts.whole.measured().is_some() && !zero);
    b.whole(parts.whole);
    for (under, d) in parts.details {
        b.detail(under.as_deref(), d);
    }
    for hold in parts.holds {
        b.hold(hold);
    }
    if let Some(why) = unsplit {
        b.part("~unsplit", Who::plain(PARTS_NOT_RECORDED), Value::NotRecorded(reason(&why)));
    }
    for top in parts.parts {
        emit(&mut b, None, top, options.country_colours());
    }
    b.build().map_err(crate::not_built)
}

pub fn decimals(options: &Options, spec: &OptionSpec) -> Format {
    Format::Number(widget_data::NumberFormat::new(options.count(spec.name).and_then(|d| u8::try_from(d).ok()).unwrap_or(0)))
}
