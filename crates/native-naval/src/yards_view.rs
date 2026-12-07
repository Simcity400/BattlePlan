use views::Population;
use widget_data::model::{Cell, Table};
use widget_data::{Fixed, Format, NumberFormat, Reason, TextValue, Value};
use widget_models::table::{Figure, TipLine, Who};

pub const ABSENT: &str = "The dataset holds no value here at this hour.";

pub fn absent() -> Reason {
    dataset::rows::reason(ABSENT)
}

pub fn columns(t: &Table, keys: &[&str], missing: &str) -> Result<Vec<usize>, String> {
    keys.iter().map(|key| t.column(key).ok_or_else(|| missing.to_owned())).collect()
}

pub fn text(t: &Table, row: usize, column: usize) -> TextValue {
    match t.cell(row, column) {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(absent()),
    }
}

pub fn value(t: &Table, row: usize, column: usize) -> Value {
    t.cell(row, column).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent()))
}

pub fn number(t: &Table, row: usize, column: usize) -> Option<i128> {
    match t.cell(row, column).value() {
        Some(Value::Known(v)) => Some(v.get().trunc()),
        Some(Value::Zero) => Some(0),
        _ => None,
    }
}

fn owner(t: &Table, row: usize, column: usize) -> Option<&str> {
    match t.cell(row, column) {
        Cell::Text(text) => text.text().map(|t| t.as_str()),
        _ => None,
    }
}

pub fn parent(t: &Table, row: usize, column: usize) -> Option<String> {
    text(t, row, column).text().map(|p| p.as_str().to_owned())
}

pub fn chosen(t: &Table, country: usize, tag: &str) -> Result<Vec<usize>, String> {
    let rows: Vec<usize> = (0..t.len()).filter(|&row| owner(t, row, country).is_some_and(|o| o.split_once('#').map_or(o, |(tag, _)| tag) == tag)).collect();
    let mut owners: Vec<&str> = rows.iter().filter_map(|&row| owner(t, row, country)).collect();
    owners.sort_unstable();
    owners.dedup();
    match owners.as_slice() {
        [_, _, ..] => Err(format!("{tag} is held by {} at this hour; choose one of them", owners.join(" and "))),
        _ => Ok(rows),
    }
}

pub fn tree(t: &Table, rows: &[usize], parent_column: usize, top: impl Fn(usize) -> bool) -> Vec<(usize, Option<String>)> {
    let mut out = Vec::with_capacity(rows.len());
    for &row in rows.iter().filter(|&&row| top(row) && parent(t, row, parent_column).is_none()) {
        out.push((row, None));
        let key = t.rows()[row].key.as_str();
        for &child in rows.iter().filter(|&&child| parent(t, child, parent_column).as_deref() == Some(key)) {
            out.push((child, Some(key.to_owned())));
        }
    }
    out
}

pub fn who(t: &Table, row: usize, name: usize, art: usize) -> Who {
    let who = Who::new(text(t, row, name));
    match t.cell(row, art) {
        Cell::Art(art) => who.art(art.clone()),
        _ => who,
    }
}

pub fn fraction(points: &Value) -> Value {
    let of = |v: Fixed| Fixed::new(v.units(), v.scale().saturating_add(2)).ok();
    match points {
        Value::Known(v) => of(v.get()).map_or(Value::Zero, Value::known),
        Value::Partial { value, reason, bound } => of(*value).map_or(Value::Zero, |v| Value::partial(v, reason.clone(), *bound)),
        other => other.clone(),
    }
}

pub fn withheld(population: &Population, what: &str) -> Option<String> {
    match (population.refused.as_ref().map(|r| r.as_str()), population.unplaced) {
        (None, 0) => None,
        (Some(why), 0) => Some(why.to_owned()),
        (Some(why), 1) => Some(format!("{why} (1 {what}).")),
        (Some(why), n) => Some(format!("{why} ({n} {what}s).")),
        (None, n) => Some(format!("{n} {what}s are not listed.")),
    }
}

pub fn plural(n: i128, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

pub fn bar_figure(v: Value) -> Figure {
    match &v {
        Value::NotApplicable(_) => Figure::of(v),
        _ => {
            let bar = fraction(&v);
            Figure::of(v).bar(bar)
        }
    }
}

pub const SHIP_KEYS: [&str; 7] = ["name_source", "hull", "maximum", "design", "class", "task_force", "policy"];

fn hull_format() -> Format {
    Format::Number(NumberFormat::new(2))
}

pub fn ship_tips(t: &Table, row: usize, c: &[usize]) -> Vec<TipLine> {
    vec![
        TipLine::text("Name", text(t, row, c[0])).divider(),
        TipLine::value("Hull strength", value(t, row, c[1]), hull_format()),
        TipLine::value("Maximum hull strength", value(t, row, c[2]), hull_format()),
        TipLine::text("Design", text(t, row, c[3])),
        TipLine::text("Class", text(t, row, c[4])),
        TipLine::text("Task force", text(t, row, c[5])),
        TipLine::text("Repair policy", text(t, row, c[6])),
    ]
}
