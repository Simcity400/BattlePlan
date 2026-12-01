use dataset::State;
use widget_core::model::{Cell, Table, Valid};
use widget_core::{Direction, Reason, TextValue, Value};
use widget_table::{Col, TableBuilder, TableModel, Who, kind};

use crate::common::{COUNTRIES, FOLLOW, TOP, contenders};
use crate::{Options, Population};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Figure(&'static str),
    Family(&'static str),
    Text(&'static str),
    Date(&'static str),
    Who { name: &'static str, art: &'static str },
}

#[derive(Clone, Copy, Debug)]
pub struct TableLook {
    pub who: &'static str,
    pub countries: bool,
    pub shown: &'static [Shown],
    pub sort: Option<(&'static str, Direction)>,
    pub ranked: bool,
    pub absent: &'static str,
    pub missing: &'static str,
}

const NO_NAME: &str = "The recording holds no name for this country.";

enum Column {
    Figure(usize, Col<kind::Figure>),
    Text(usize, Col<kind::Text>),
    Date(usize, Col<kind::Date>),
    Who(usize, Option<usize>, Col<kind::Who>),
}

impl Column {
    fn key(&self, t: &Table) -> String {
        let at = match self {
            Column::Figure(c, _) | Column::Text(c, _) | Column::Date(c, _) | Column::Who(c, _, _) => *c,
        };
        t.columns()[at].key.to_string()
    }
}

fn withheld(population: &Population) -> Option<String> {
    match (&population.refused, population.unplaced) {
        (Some(why), _) => Some(why.as_str().to_owned()),
        (None, 0) => None,
        (None, 1) => Some("The ranking is incomplete: 1 contender is not placed.".to_owned()),
        (None, n) => Some(format!("The ranking is incomplete: {n} contenders are not placed.")),
    }
}

fn reason(text: &str) -> Reason {
    dataset::rows::reason(text)
}

fn text(t: &Table, row: usize, column: Option<usize>) -> Option<TextValue> {
    match column.map(|c| t.cell(row, c)) {
        Some(Cell::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

fn who(t: &Table, row: usize, name: Option<usize>, paint: Option<usize>, art: Option<usize>) -> Who {
    let mut who = Who::new(text(t, row, name).unwrap_or_else(|| TextValue::NotRecorded(reason(NO_NAME))));
    if let Some(Cell::Paint(p)) = paint.map(|c| t.cell(row, c)) {
        who = who.paint(*p);
    }
    if let Some(Cell::Art(a)) = art.map(|c| t.cell(row, c)) {
        who = who.art(a.clone());
    }
    who
}

pub fn table(look: &TableLook, options: &Options, state: &State, population: &Population, hour: i32) -> Result<Valid<TableModel>, String> {
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or_else(|| look.missing.to_owned());
    let absent = reason(look.absent);
    let mut b = TableBuilder::new(hour);
    let first = b.who(if look.countries { "country" } else { "item" }, look.who).pinned().id();
    let mut columns: Vec<Column> = Vec::new();
    for shown in look.shown {
        match *shown {
            Shown::Figure(key) => {
                let c = column(key)?;
                let spec = &t.columns()[c];
                columns.push(Column::Figure(c, b.figure(&spec.key, &spec.label, spec.format.clone()).absent(absent.clone()).id()));
            }
            Shown::Family(prefix) => {
                for (c, spec) in t.columns().iter().enumerate().filter(|(_, spec)| spec.key.starts_with(prefix)) {
                    columns.push(Column::Figure(c, b.figure(&spec.key, &spec.label, spec.format.clone()).absent(absent.clone()).id()));
                }
            }
            Shown::Text(key) => {
                let c = column(key)?;
                let spec = &t.columns()[c];
                columns.push(Column::Text(c, b.text(&spec.key, &spec.label).id()));
            }
            Shown::Date(key) => {
                let c = column(key)?;
                let spec = &t.columns()[c];
                columns.push(Column::Date(c, b.date(&spec.key, &spec.label).id()));
            }
            Shown::Who { name, art } => {
                let c = column(name)?;
                let spec = &t.columns()[c];
                columns.push(Column::Who(c, t.column(art), b.who(&spec.key, &spec.label).id()));
            }
        }
    }
    if let Some((key, direction)) = look.sort {
        match columns.iter().find(|c| c.key(t) == key) {
            Some(Column::Figure(_, id)) => b.sort(*id, direction),
            Some(Column::Text(_, id)) => b.sort(*id, direction),
            Some(Column::Date(_, id)) => b.sort(*id, direction),
            Some(Column::Who(_, _, id)) => b.sort(*id, direction),
            None => return Err(look.missing.to_owned()),
        };
    }
    match withheld(population) {
        Some(why) => {
            b.warn(&why);
        }
        None if look.ranked => {
            b.ranked();
        }
        None => {}
    }
    let (rows, missing) = if look.countries {
        if options.countries(COUNTRIES.name).is_empty()
            && let Some(top) = options.count(TOP.name)
        {
            b.top(top);
        }
        if let Some(follow) = options.country(FOLLOW.name) {
            b.follow(follow);
        }
        let found = contenders(options, t);
        (found.rows, found.missing)
    } else {
        ((0..t.len()).collect(), Vec::new())
    };
    let (name, paint, art) = (t.column(dataset::NAME.key), t.column(dataset::PAINT.key), t.column(dataset::ART.key));
    for &i in &rows {
        let key = t.rows()[i].key.as_str();
        let mut r = b.row(key).who(first, who(t, i, name, paint, art));
        for c in &columns {
            r = match c {
                Column::Figure(at, id) => r.value(*id, t.cell(i, *at).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone()))),
                Column::Text(at, id) => r.text(*id, text(t, i, Some(*at)).unwrap_or_else(|| TextValue::NotRecorded(absent.clone()))),
                Column::Date(at, id) => r.date(*id, t.cell(i, *at).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone()))),
                Column::Who(at, art, id) => r.who(*id, who(t, i, Some(*at), None, *art)),
            };
        }
        if look.countries {
            r.country(key.split_once('#').map_or(key, |(tag, _)| tag));
        }
    }
    for tag in &missing {
        let none = reason(&format!("The recording holds no single row for {tag} at this hour."));
        let mut r = b.row(tag).who(first, Who::new(TextValue::from_option(Some(&**tag), none.clone())));
        for c in &columns {
            r = match c {
                Column::Figure(_, id) => r.value(*id, Value::NotRecorded(none.clone())),
                Column::Text(_, id) => r.text(*id, TextValue::NotRecorded(none.clone())),
                Column::Date(_, id) => r.date(*id, Value::NotRecorded(none.clone())),
                Column::Who(_, _, id) => r.who(*id, Who::new(TextValue::NotRecorded(none.clone()))),
            };
        }
        r.country(tag);
    }
    b.build().map_err(|e| e.to_string())
}
