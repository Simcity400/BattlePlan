use std::borrow::Cow;
use std::sync::Arc;

use widget_core::art::ART_UNSHOWN;
use widget_core::format::{FormatOptions, format_text};
use widget_core::model::{Cell, RowKey, Table};
use widget_core::tooltip::{TipRow, TipValue};
use widget_core::{Art, Fact, Formatted, TextValue, Value};

use crate::matrix::model::{Entry, MCell, MatrixModel, col};
use crate::scale::Category;
use crate::span::{Seen, Span};

pub const OWN: &str = "Own";
const PICTURE: &str = "Picture";

pub fn name_of(t: &TextValue) -> Formatted {
    format_text(t, &FormatOptions { figure: Some("Name"), ..FormatOptions::default() })
}

pub struct Head<'a> {
    pub key: &'a RowKey,
    pub name: Formatted,
    pub art: Option<&'a Art>,
    pub short: Option<&'a str>,
    pub group: Option<(&'a RowKey, &'a str)>,
}

fn at<'a, C>(t: &'a Table<C>, i: usize, name: &str, base: impl Fn(&'a C) -> &'a Cell) -> &'a Cell {
    static EMPTY: Cell = Cell::Empty;
    t.column(name).and_then(|c| t.get(i, c)).map_or(&EMPTY, base)
}

fn text_of(c: &Cell) -> Option<&str> {
    c.text().and_then(TextValue::text).map(|t| t.as_str())
}

pub fn head<'a, C>(t: &'a Table<C>, i: usize, base: impl Fn(&'a C) -> &'a Cell + Copy) -> Head<'a> {
    let name = at(t, i, col::NAME, base).text().map_or_else(|| name_of(&TextValue::NotRecorded(widget_core::value::Reason::new(crate::matrix::model::NO_NAME).expect("a fixed reason"))), name_of);
    let group = at(t, i, col::GROUP, base).key().map(|k| (k, text_of(at(t, i, col::GROUP_LABEL, base)).unwrap_or(k.as_str())));
    Head { key: &t.rows()[i].key, name, art: at(t, i, col::ART, base).art(), short: text_of(at(t, i, col::SHORT, base)), group }
}

pub fn column_head(m: &MatrixModel, i: usize) -> Head<'_> {
    head(&m.columns, i, |c| c)
}

pub fn row_head(m: &MatrixModel, i: usize) -> Head<'_> {
    head(&m.rows, i, MCell::base)
}

pub enum Said<'a> {
    Figure(Fact<'a>),
    Word(&'a str),
    Category(&'a Category),
}

pub struct CellFacts<'a> {
    pub said: Said<'a>,
    pub own: bool,
}

impl CellFacts<'_> {
    pub fn printed(&self) -> String {
        match &self.said {
            Said::Figure(f) => f.text().drawn.clone(),
            Said::Word(w) => (*w).to_owned(),
            Said::Category(c) => c.label.to_string(),
        }
    }

    pub fn spoken(&self) -> String {
        let said = match &self.said {
            Said::Figure(f) => f.text().spoken.clone(),
            Said::Word(w) => (*w).to_owned(),
            Said::Category(c) => c.label.to_string(),
        };
        if self.own { format!("{said} ({OWN})") } else { said }
    }

    pub fn tip(&self, label: &str) -> TipRow {
        match &self.said {
            Said::Figure(f) => TipRow::new(label, TipValue::of(f.text())),
            Said::Word(w) => TipRow::new(label, TipValue::Text((*w).to_owned())),
            Said::Category(c) => {
                let row = TipRow::new(label, TipValue::Text(c.label.to_string()));
                match c.paint {
                    Some(p) => row.swatch(p),
                    None => row,
                }
            }
        }
    }
}

pub fn entry_of<'a>(m: &'a MatrixModel, row: usize, column: &str) -> &'a Entry {
    let cells = m.rows.column(col::CELLS).and_then(|c| m.rows.get(row, c)).map_or(&[][..], MCell::entries);
    match cells.binary_search_by(|(k, _)| (**k).cmp(column)) {
        Ok(i) => &cells[i].1,
        Err(_) => absent_of(m, row),
    }
}

fn absent_of(m: &MatrixModel, row: usize) -> &Entry {
    static NONE: std::sync::OnceLock<Entry> = std::sync::OnceLock::new();
    m.rows.column(col::ABSENT).and_then(|c| m.rows.get(row, c)).and_then(MCell::entry).unwrap_or_else(|| {
        NONE.get_or_init(|| Entry::Value(Value::NotRecorded(widget_core::value::Reason::new(crate::matrix::model::NO_ENTRY).expect("a fixed reason"))))
    })
}

pub fn cell<'a>(m: &'a MatrixModel, row: usize, column: &str) -> CellFacts<'a> {
    let spec = &m.spec.0;
    let own = spec.own.is_some() && m.rows.rows()[row].key.as_str() == column;
    let said = match entry_of(m, row, column) {
        Entry::Value(v) => Said::Figure(Fact::new("", Cow::Borrowed(v), &spec.scale.format)),
        Entry::Word(w) => Said::Word(w),
        Entry::Category(k) => match spec.categories.iter().find(|c| c.key == *k) {
            Some(c) => Said::Category(c),
            None => Said::Word(k),
        },
    };
    CellFacts { said, own }
}

pub struct RowFacts<'a> {
    pub head: Head<'a>,
    pub trailing: Option<Formatted>,
    pub margin: Option<Fact<'a>>,
    pub cap: Option<Fact<'a>>,
    pub art: Option<Arc<str>>,
}

pub fn row<'a>(m: &'a MatrixModel, i: usize) -> RowFacts<'a> {
    let spec = &m.spec.0;
    let base = |name: &str| at(&m.rows, i, name, MCell::base);
    let trailing = base(col::TRAILING).text().map(name_of);
    let fact = |name: &str| {
        let margin = spec.margin.as_ref()?;
        base(name).value().map(|v| Fact::new(&margin.header, Cow::Borrowed(v), &margin.format))
    };
    let margin = spec.margin.as_ref().map(|mg| fact(col::MARGIN).unwrap_or_else(|| Fact::new(&mg.header, Cow::Owned(Value::NotRecorded(widget_core::value::Reason::new(crate::matrix::model::NO_ENTRY).expect("a fixed reason"))), &mg.format)));
    RowFacts { head: row_head(m, i), trailing, margin, cap: fact(col::CAP), art: None }
}

impl RowFacts<'_> {
    pub fn margin_printed(&self) -> Option<String> {
        let m = self.margin.as_ref()?;
        Some(match &self.cap {
            Some(c) => format!("{} / {}", m.text().drawn, c.text().drawn),
            None => m.text().drawn.clone(),
        })
    }

    pub fn speech(&self) -> String {
        let mut said = Vec::new();
        if let Some(m) = &self.margin {
            let of = self.cap.as_ref().map(|c| format!(" of {}", c.text().spoken)).unwrap_or_default();
            said.push(format!("{} {}{of}", m.label, m.text().spoken));
        }
        said.extend(self.trailing.as_ref().map(|t| t.spoken.clone()));
        said.extend(self.art.as_ref().map(|a| format!("{a} {ART_UNSHOWN}")));
        said.join(", ")
    }

    pub fn tip_rows(&self) -> Vec<TipRow> {
        let mut rows = Vec::new();
        if let Some(m) = &self.margin {
            rows.push(TipRow::new(m.label, TipValue::of(m.text())));
        }
        if let Some(c) = &self.cap {
            rows.push(TipRow::new(format!("{} of", c.label), TipValue::of(c.text())));
        }
        if let Some(t) = &self.trailing {
            rows.push(TipRow::new("", TipValue::of(t)));
        }
        if let Some(a) = &self.art {
            rows.push(TipRow::new(PICTURE, TipValue::NotRecorded(format!("{a} {ART_UNSHOWN}"))));
        }
        rows
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Census {
    pub span: Span,
    pub seen: Seen,
    pub words: Vec<Arc<str>>,
}

pub fn census(m: &MatrixModel) -> Census {
    let spec = &m.spec.0;
    let width = m.columns.len();
    let mut values: Vec<&Value> = Vec::new();
    let mut seen = Seen::default();
    let mut words: Vec<Arc<str>> = Vec::new();
    let cells_at = m.rows.column(col::CELLS);
    let absent_at = m.rows.column(col::ABSENT);
    for i in 0..m.rows.len() {
        let list = cells_at.and_then(|c| m.rows.get(i, c)).map_or(&[][..], MCell::entries);
        let absent = absent_at.and_then(|c| m.rows.get(i, c)).and_then(MCell::entry).filter(|_| list.len() < width);
        for e in list.iter().map(|(_, e)| e).chain(absent) {
            match e {
                Entry::Value(v) => {
                    seen.note(v);
                    values.push(v);
                }
                Entry::Word(w) if !words.contains(w) => words.push(w.clone()),
                Entry::Word(_) | Entry::Category(_) => {}
            }
        }
    }
    let span = Span::of(&spec.scale, values);
    Census { span, seen, words }
}
