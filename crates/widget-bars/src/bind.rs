use std::fmt;
use std::sync::Arc;

use scene_style::ColourRole;
use widget_core::model::{Cell, Paint, RowKey, Table};
use widget_core::value::{Direction, Reason, compare_rows};
use widget_core::{Fixed, Format, TextValue, Value};

use crate::model::{AxisChoice, BarsBuilder, BarsModel, BuildError, PartSpec, Who};

#[derive(Clone, Debug, PartialEq)]
pub enum Parts {
    Prefix(Arc<str>),
    Columns(Vec<Arc<str>>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Measure {
    Race { value: Arc<str> },
    RaceParts { value: Arc<str>, parts: Parts },
    Shares { whole: Arc<str>, parts: Parts },
    Stacked { whole: Arc<str>, parts: Parts },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bind {
    pub measure: Measure,
    pub name: Arc<str>,
    pub paint: Arc<str>,
    pub art: Arc<str>,
    pub label: Option<Arc<str>>,
    pub format: Option<Format>,
    pub unit: Option<Arc<str>>,
    pub axis: AxisChoice,
    pub direction: Direction,
    pub ranks: bool,
    pub top: Option<u32>,
    pub followed: Option<RowKey>,
    pub only: Option<Vec<RowKey>>,
}

impl Bind {
    pub fn new(measure: Measure) -> Self {
        Self {
            measure,
            name: Arc::from("name"),
            paint: Arc::from("paint"),
            art: Arc::from("art"),
            label: None,
            format: None,
            unit: None,
            axis: AxisChoice::Auto,
            direction: Direction::Descending,
            ranks: false,
            top: None,
            followed: None,
            only: None,
        }
    }

    pub fn race(value: &str) -> Self {
        Self::new(Measure::Race { value: Arc::from(value) })
    }

    pub fn race_with_parts(value: &str, parts: Parts) -> Self {
        Self::new(Measure::RaceParts { value: Arc::from(value), parts })
    }

    pub fn stacked(whole: &str, prefix: &str) -> Self {
        Self::new(Measure::Stacked { whole: Arc::from(whole), parts: Parts::Prefix(Arc::from(prefix)) })
    }

    pub fn shares(whole: &str, parts: Parts) -> Self {
        Self::new(Measure::Shares { whole: Arc::from(whole), parts })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindError {
    Column(Arc<str>),
    Build(BuildError),
}

impl fmt::Display for BindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BindError::Column(key) => write!(f, "the dataset holds no column {key:?}"),
            BindError::Build(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for BindError {}

const NOT_A_VALUE: &str = "The dataset holds no value for this row.";
const NO_ROW: &str = "The recording holds no reading for this country at this hour.";

fn no_row() -> Value {
    Value::NotRecorded(Reason::new(NO_ROW).expect("fixed reason"))
}

fn absent<'a>(bind: &'a Bind, table: &Table) -> Vec<&'a RowKey> {
    let mut out: Vec<&RowKey> = Vec::new();
    for key in bind.only.iter().flatten() {
        if table.position(key).is_none() && !out.contains(&key) {
            out.push(key);
        }
    }
    out
}

fn absent_who(key: &RowKey) -> Who {
    Who::new(TextValue::from_option(Some(key.as_str()), Reason::new(NO_ROW).expect("fixed reason")), Paint::Role(ColourRole::Missing))
}

fn value_of(cell: &Cell) -> Value {
    cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(Reason::new(NOT_A_VALUE).expect("fixed reason")))
}

fn who(table: &Table, row: usize, name: Option<usize>, paint: Option<usize>, art: Option<usize>) -> Who {
    let name = name.and_then(|c| table.cell(row, c).text().cloned()).unwrap_or_else(|| TextValue::NotRecorded(Reason::new(crate::model::NO_NAME).expect("fixed reason")));
    let paint = paint.and_then(|c| table.cell(row, c).paint()).unwrap_or(Paint::Role(ColourRole::Missing));
    let who = Who::new(name, paint);
    match art.and_then(|c| table.cell(row, c).art().cloned()) {
        Some(art) => who.art(art),
        None => who,
    }
}

fn below_zero(value: &Value) -> Option<Fixed> {
    value.measured().filter(|n| n.is_negative())
}

fn withheld(why: String) -> Value {
    Value::NotApplicable(Reason::new(why).expect("a reason naming its figure"))
}

fn breakdown(table: &Table, row: usize, columns: &[usize], declared: &[PartSpec]) -> Vec<(Arc<str>, Value)> {
    let cells = &table.rows()[row].cells;
    let values: Vec<Value> = columns.iter().map(|&c| value_of(&cells[c])).collect();
    let negative = columns.iter().zip(&values).find_map(|(&c, v)| below_zero(v).map(|n| (table.columns()[c].label.clone(), n)));
    match negative {
        Some((label, n)) => declared.iter().map(|p| (p.key.clone(), withheld(format!("{label} is below zero here ({n}), so this row's breakdown is not shown.")))).collect(),
        None => declared.iter().map(|p| p.key.clone()).zip(values).collect(),
    }
}

fn declared_parts(table: &Table, columns: &[usize]) -> Vec<PartSpec> {
    columns
        .iter()
        .enumerate()
        .map(|(slot, &c)| {
            let col = &table.columns()[c];
            let paint = col.paint.unwrap_or(Paint::Series(u8::try_from(slot).unwrap_or(u8::MAX)));
            PartSpec::new(col.key.clone(), col.label.clone(), paint)
        })
        .collect()
}

fn part_columns(table: &Table, parts: &Parts) -> Result<Vec<usize>, BindError> {
    match parts {
        Parts::Prefix(prefix) => Ok(table.columns().iter().enumerate().filter(|(_, c)| c.key.starts_with(&**prefix) && c.key.len() > prefix.len()).map(|(i, _)| i).collect()),
        Parts::Columns(keys) => keys.iter().map(|k| table.column(k).ok_or_else(|| BindError::Column(k.clone()))).collect(),
    }
}

fn order(bind: &Bind, table: &Table, measure: usize, name: Option<usize>) -> (Vec<usize>, Option<(usize, i64)>) {
    let missing = Value::NotApplicable(Reason::new(NOT_A_VALUE).expect("fixed reason"));
    let text = |i: usize| name.and_then(|c| table.cell(i, c).text()).and_then(TextValue::text).map_or("", |t| t.as_str());
    let value = |i: usize| table.cell(i, measure).value().unwrap_or(&missing);
    let cmp = |a: &usize, b: &usize| compare_rows((value(*a), text(*a), &table.rows()[*a].key), (value(*b), text(*b), &table.rows()[*b].key), bind.direction);
    let mut order: Vec<usize> = (0..table.len()).filter(|&i| bind.only.as_ref().is_none_or(|only| only.contains(&table.rows()[i].key))).collect();
    let Some(top) = bind.top.map(|t| t as usize).filter(|&t| t > 0 && t < order.len()) else {
        order.sort_by(cmp);
        return (order, None);
    };
    let followed = bind.followed.as_ref().and_then(|f| order.iter().copied().find(|&i| table.rows()[i].key == *f));
    order.select_nth_unstable_by(top - 1, cmp);
    let (head, _) = order.split_at_mut(top);
    head.sort_by(cmp);
    order.truncate(top);
    let beyond = followed.filter(|f| !order.contains(f)).map(|f| {
        let ahead = (0..table.len()).filter(|&i| bind.only.as_ref().is_none_or(|only| only.contains(&table.rows()[i].key))).filter(|&i| value(i).compare(value(f), bind.direction).is_lt()).count();
        (f, i64::try_from(ahead).unwrap_or(i64::MAX) + 1)
    });
    if let Some((f, _)) = beyond {
        order.push(f);
    }
    (order, beyond)
}

pub fn project(bind: &Bind, table: &Table, hour: i32) -> Result<BarsModel, BindError> {
    let column = |key: &Arc<str>| table.column(key).ok_or_else(|| BindError::Column(key.clone()));
    let (name, paint, art) = (table.column(&bind.name), table.column(&bind.paint), table.column(&bind.art));
    let mut followed_rank: Option<(RowKey, i64)> = None;
    let mut builder = match &bind.measure {
        Measure::Race { value } | Measure::RaceParts { value, .. } => {
            let v = column(value)?;
            let spec = &table.columns()[v];
            let label = bind.label.clone().unwrap_or_else(|| spec.label.clone());
            let format = bind.format.clone().unwrap_or_else(|| spec.format.clone());
            let columns = match &bind.measure {
                Measure::RaceParts { parts, .. } => part_columns(table, parts)?,
                _ => Vec::new(),
            };
            let declared = declared_parts(table, &columns);
            let mut b = if columns.is_empty() { BarsBuilder::race(hour, &label, format) } else { BarsBuilder::race_with_parts(hour, &label, format, &declared) };
            let (rows, beyond) = order(bind, table, v, name);
            followed_rank = beyond.filter(|_| bind.ranks).map(|(i, rank)| (table.rows()[i].key.clone(), rank));
            for i in rows {
                let row = &table.rows()[i];
                let r = b.row(row.key.as_str(), who(table, i, name, paint, art), value_of(&row.cells[v]));
                if !columns.is_empty() {
                    r.parts(breakdown(table, i, &columns, &declared));
                }
            }
            for key in absent(bind, table) {
                let r = b.row(key.as_str(), absent_who(key), no_row());
                if !columns.is_empty() {
                    r.parts(declared.iter().map(|p| (p.key.clone(), no_row())));
                }
            }
            b
        }
        Measure::Shares { whole, parts } | Measure::Stacked { whole, parts } => {
            let w = column(whole)?;
            let spec = &table.columns()[w];
            let label = bind.label.clone().unwrap_or_else(|| spec.label.clone());
            let format = bind.format.clone().unwrap_or_else(|| spec.format.clone());
            let columns = part_columns(table, parts)?;
            let declared = declared_parts(table, &columns);
            let mut b = if matches!(bind.measure, Measure::Shares { .. }) {
                BarsBuilder::shares(hour, &label, format, &declared)
            } else {
                BarsBuilder::stacked(hour, &label, format, &declared)
            };
            for i in order(bind, table, w, name).0 {
                let row = &table.rows()[i];
                let whole = value_of(&row.cells[w]);
                match below_zero(&whole) {
                    Some(n) => {
                        let why = || withheld(format!("{label} is below zero here ({n}), so it cannot be split into its parts."));
                        b.share_row(row.key.as_str(), who(table, i, name, paint, art), why(), declared.iter().map(|p| (p.key.clone(), why())));
                    }
                    None => {
                        b.share_row(row.key.as_str(), who(table, i, name, paint, art), whole, breakdown(table, i, &columns, &declared));
                    }
                }
            }
            for key in absent(bind, table) {
                b.share_row(key.as_str(), absent_who(key), no_row(), declared.iter().map(|p| (p.key.clone(), no_row())));
            }
            b
        }
    };
    builder.axis(bind.axis);
    if let Measure::Race { .. } | Measure::RaceParts { .. } = bind.measure {
        builder.sorted(bind.direction);
        if bind.ranks {
            builder.ranked();
        }
    }
    if let Some(unit) = &bind.unit {
        builder.unit(unit);
    }
    if let Some(followed) = &bind.followed {
        builder.follow(followed.as_str());
    }
    let mut model = builder.build().map_err(BindError::Build)?;
    if let (Some((key, rank)), Some(column)) = (followed_rank, model.rows.column(crate::model::col::RANK)) {
        let at = model.rows.position(&key);
        let known = at.is_some_and(|i| model.rows.cell(i, model.rows.column(crate::model::col::VALUE).unwrap_or(0)).value().and_then(Value::measured).is_some());
        if let (Some(i), true) = (at, known) {
            model.rows.set(i, column, Cell::Int(rank));
        }
    }
    Ok(model)
}
