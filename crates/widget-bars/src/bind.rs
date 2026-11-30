use std::fmt;
use std::sync::Arc;

use scene_style::ColourRole;
use widget_core::model::{Cell, Paint, RowKey, Table};
use widget_core::value::{Direction, Reason, compare_rows};
use widget_core::{Format, TextValue, Value};

use crate::model::{AxisChoice, BarsBuilder, BarsModel, BuildError, PartSpec, Who};

#[derive(Clone, Debug, PartialEq)]
pub enum Parts {
    Prefix(Arc<str>),
    Columns(Vec<Arc<str>>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Measure {
    Race { value: Arc<str> },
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

fn part_columns(table: &Table, parts: &Parts) -> Result<Vec<usize>, BindError> {
    match parts {
        Parts::Prefix(prefix) => Ok(table.columns().iter().enumerate().filter(|(_, c)| c.key.starts_with(&**prefix) && c.key.len() > prefix.len()).map(|(i, _)| i).collect()),
        Parts::Columns(keys) => keys.iter().map(|k| table.column(k).ok_or_else(|| BindError::Column(k.clone()))).collect(),
    }
}

fn order(bind: &Bind, table: &Table, measure: usize, name: Option<usize>) -> Vec<usize> {
    let missing = Value::NotApplicable(Reason::new(NOT_A_VALUE).expect("fixed reason"));
    let text = |i: usize| name.and_then(|c| table.cell(i, c).text()).and_then(TextValue::text).map_or("", |t| t.as_str());
    let mut order: Vec<usize> = (0..table.len()).filter(|&i| bind.only.as_ref().is_none_or(|only| only.contains(&table.rows()[i].key))).collect();
    order.sort_by(|&a, &b| {
        let (va, vb) = (table.cell(a, measure).value().unwrap_or(&missing), table.cell(b, measure).value().unwrap_or(&missing));
        compare_rows((va, text(a), &table.rows()[a].key), (vb, text(b), &table.rows()[b].key), bind.direction)
    });
    if let Some(top) = bind.top.map(|t| t as usize) {
        let followed_beyond = bind.followed.as_ref().is_some_and(|f| order.iter().skip(top).any(|&i| table.rows()[i].key == *f));
        if !followed_beyond {
            order.truncate(top);
        }
    }
    order
}

pub fn project(bind: &Bind, table: &Table, hour: i32) -> Result<BarsModel, BindError> {
    let column = |key: &Arc<str>| table.column(key).ok_or_else(|| BindError::Column(key.clone()));
    let (name, paint, art) = (table.column(&bind.name), table.column(&bind.paint), table.column(&bind.art));
    let mut builder = match &bind.measure {
        Measure::Race { value } => {
            let v = column(value)?;
            let spec = &table.columns()[v];
            let label = bind.label.clone().unwrap_or_else(|| spec.label.clone());
            let mut b = BarsBuilder::race(hour, &label, bind.format.clone().unwrap_or_else(|| spec.format.clone()));
            for i in order(bind, table, v, name) {
                let row = &table.rows()[i];
                b.row(row.key.as_str(), who(table, i, name, paint, art), value_of(&row.cells[v]));
            }
            b
        }
        Measure::Shares { whole, parts } | Measure::Stacked { whole, parts } => {
            let w = column(whole)?;
            let spec = &table.columns()[w];
            let label = bind.label.clone().unwrap_or_else(|| spec.label.clone());
            let format = bind.format.clone().unwrap_or_else(|| spec.format.clone());
            let columns = part_columns(table, parts)?;
            let declared: Vec<PartSpec> = columns
                .iter()
                .enumerate()
                .map(|(slot, &c)| {
                    let col = &table.columns()[c];
                    let paint = col.paint.unwrap_or(Paint::Series(u8::try_from(slot).unwrap_or(u8::MAX)));
                    PartSpec::new(col.key.clone(), col.label.clone(), paint)
                })
                .collect();
            let mut b = if matches!(bind.measure, Measure::Shares { .. }) {
                BarsBuilder::shares(hour, &label, format, &declared)
            } else {
                BarsBuilder::stacked(hour, &label, format, &declared)
            };
            for i in order(bind, table, w, name) {
                let row = &table.rows()[i];
                let parts = columns.iter().zip(&declared).map(|(&c, p)| (p.key.clone(), value_of(&row.cells[c])));
                b.share_row(row.key.as_str(), who(table, i, name, paint, art), value_of(&row.cells[w]), parts);
            }
            b
        }
    };
    builder.axis(bind.axis);
    if let Measure::Race { .. } = bind.measure {
        builder.sorted(bind.direction);
        if bind.ranks {
            builder.ranked();
        }
    }
    if let Some(unit) = &bind.unit {
        builder.unit(unit);
    }
    if let Some(top) = bind.top {
        builder.top(top);
    }
    if let Some(followed) = &bind.followed {
        builder.follow(followed.as_str());
    }
    builder.build().map_err(BindError::Build)
}
