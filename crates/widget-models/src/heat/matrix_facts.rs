use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

pub const FACT_CELL: &str = "cell";

use widget_data::format::{FormatOptions, format_text};
use widget_data::model::{Cell, RowKey, Table};
use widget_data::tooltip::{TipRow, TipValue};
use widget_data::{Art, Fact, Formatted, Shown, TextValue, Value};

use super::matrix_model::{Entry, MCell, MatrixModel, Part, TipFact, col};
use super::scale::Category;
use super::scale::{Range, Ramp, Scale};
use super::span::{NO_RANGE, Seen, Span};
use widget_data::value::{Bound, Reason};
use widget_data::Fixed;

pub const OWN: &str = "Self";
pub const NONE_BETWEEN: &str = "None Between Them";
pub const NONE: &str = "None";

pub fn name_of(t: &TextValue) -> Formatted {
    format_text(t, &FormatOptions { figure: Some("Name"), ..FormatOptions::default() })
}

pub struct Head<'a> {
    pub key: &'a RowKey,
    pub name: Formatted,
    pub art: Option<&'a Art>,
    pub short: Option<&'a str>,
}

fn at<'a, C>(t: &'a Table<C>, i: usize, name: &str, base: impl Fn(&'a C) -> &'a Cell) -> &'a Cell {
    static EMPTY: Cell = Cell::Empty;
    t.column(name).and_then(|c| t.get(i, c)).map_or(&EMPTY, base)
}

fn text_of(c: &Cell) -> Option<&str> {
    c.text().and_then(TextValue::text).map(|t| t.as_str())
}

pub fn head<'a, C>(t: &'a Table<C>, i: usize, base: impl Fn(&'a C) -> &'a Cell + Copy) -> Head<'a> {
    let short = text_of(at(t, i, col::SHORT, base));
    let name = at(t, i, col::NAME, base).text().map_or_else(|| name_of(&TextValue::NotRecorded(widget_data::value::Reason::new(super::matrix_model::NO_NAME).expect("a fixed reason"))), name_of);
    let name = widget_data::format::name_or_tag(name, short);
    Head { key: &t.rows()[i].key, name, art: at(t, i, col::ART, base).art(), short }
}

pub fn column_head(m: &MatrixModel, i: usize) -> Head<'_> {
    head(&m.columns, i, |c| c)
}

pub fn row_head(m: &MatrixModel, i: usize) -> Head<'_> {
    head(&m.rows, i, MCell::base)
}

pub enum Said<'a> {
    Figure(Box<Fact<'a>>),
    Word(&'a str),
    Category(&'a Category),
}

pub struct CellFacts<'a> {
    pub said: Said<'a>,
    scale: &'a Scale,
    pub own: bool,
    pub empty: bool,
    pub parts: &'a [Part],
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
        if self.own { OWN.to_owned() } else if self.empty { NONE.to_owned() } else { said }
    }

    pub fn tip(&self, label: &str) -> TipRow {
        self.tip_said(label).about(widget_data::tooltip::Of::field(FACT_CELL))
    }

    fn tip_said(&self, label: &str) -> TipRow {
        match &self.said {
            Said::Figure(f) => TipRow::of(label, f.text()).tone(figure_tone(self.scale, f.value())),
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

pub(crate) fn tips_of<'a>(m: &'a MatrixModel, row: usize, column: &str) -> &'a [TipFact] {
    let facts = m.rows.column(col::FACTS).and_then(|c| m.rows.get(row, c)).map_or(&[][..], MCell::facts);
    facts.binary_search_by(|(k, _)| (**k).cmp(column)).map_or(&[][..], |i| &facts[i].1)
}

pub fn parts_of<'a>(m: &'a MatrixModel, row: usize, column: &str) -> &'a [Part] {
    let parts = m.rows.column(col::PARTS).and_then(|c| m.rows.get(row, c)).map_or(&[][..], MCell::parts);
    parts.binary_search_by(|(k, _)| (**k).cmp(column)).map_or(&[][..], |i| &parts[i].1)
}

fn said_row(text: String) -> TipRow {
    TipRow::new(text, TipValue::Text(String::new())).tone(widget_data::tooltip::Tone::Muted)
}

pub fn cell_tips(m: &MatrixModel, row: usize, column: &str) -> Vec<TipRow> {
    tips_of(m, row, column).iter().map(|fact| tip_of(fact, &m.spec.0.scale)).collect()
}

fn figure_tone(scale: &Scale, value: &Value) -> widget_data::Tone {
    if scale.ramp == Ramp::Diverging && scale.midpoint.is_zero() && !scale.reversed {
        widget_data::Tone::balance(value)
    } else {
        widget_data::Tone::Default
    }
}

fn tip_of(fact: &TipFact, scale: &Scale) -> TipRow {
    match fact {
        TipFact::Text { label, text: TextValue::Known(t) } => TipRow::new(&**label, TipValue::Text(t.as_str().to_owned())),
        TipFact::Text { label, text } => TipRow::of(&**label, &format_text(text, &FormatOptions::default())),
        TipFact::Figure { label, value, format } => {
            let row = TipRow::of(&**label, &widget_data::fact::printed(value, format));
            if format == &scale.format { row.tone(figure_tone(scale, value)) } else { row }
        }
        TipFact::Said(text) => said_row(text.to_string()),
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
        NONE.get_or_init(|| Entry::Value(Value::NotRecorded(widget_data::value::Reason::new(super::matrix_model::NO_ENTRY).expect("a fixed reason"))))
    })
}

fn none(v: &Value, ramp: Ramp) -> bool {
    ramp != Ramp::Diverging && v.is_zero()
}

pub fn cell<'a>(m: &'a MatrixModel, row: usize, column: &str) -> CellFacts<'a> {
    let spec = &m.spec.0;
    let own = m.rows.rows()[row].key.as_str() == column;
    let said = match entry_of(m, row, column) {
        Entry::Value(v) => Said::Figure(Box::new(Fact::new("", Cow::Borrowed(v), &spec.scale.format))),
        Entry::Word(w) => Said::Word(w),
        Entry::Category(k) => match spec.categories.iter().find(|c| c.key == *k) {
            Some(c) => Said::Category(c),
            None => Said::Word(k),
        },
    };
    let empty = !own && matches!(&said, Said::Figure(f) if none(f.value(), spec.scale.ramp));
    CellFacts { said, scale: &spec.scale, own, empty, parts: parts_of(m, row, column) }
}

pub struct RowFacts<'a> {
    pub head: Head<'a>,
    pub trailing: Option<Formatted>,
    pub margin: Option<Fact<'a>>,
    pub cap: Option<Fact<'a>>,
    pub rest: Option<Fact<'a>>,
    pub art: Option<Arc<str>>,
}

pub fn rest_of(m: &MatrixModel, i: usize) -> Option<Value> {
    m.spec.0.margin.as_ref()?.rest.as_ref()?;
    let total = at(&m.rows, i, col::MARGIN, MCell::base).value()?;
    let total_fixed = match total {
        Value::Known(f) => f.get(),
        Value::Zero => Fixed::ZERO,
        _ => return Some(Value::NotRecorded(Reason::new(UNSUMMED).expect("a fixed reason"))),
    };
    let own = m.rows.rows()[i].key.as_str();
    let list = m.rows.column(col::CELLS).and_then(|c| m.rows.get(i, c)).map_or(&[][..], MCell::entries);
    let absent = absent_of(m, i);
    let absent_fixed = match absent {
        Entry::Value(Value::NotApplicable(_)) | Entry::Word(_) | Entry::Category(_) | Entry::Value(Value::Zero) => Some(Fixed::ZERO),
        Entry::Value(Value::Known(f)) => Some(f.get()),
        Entry::Value(_) => None,
    };
    let mut sum = Fixed::ZERO;
    if absent_fixed == Some(Fixed::ZERO) && list.len() < m.columns.len() {
        for (k, entry) in list {
            let key = &**k;
            if key == own || m.columns.position(&RowKey(Arc::clone(k))).is_none() {
                continue;
            }
            let add = match entry {
                Entry::Value(Value::NotApplicable(_)) | Entry::Word(_) | Entry::Category(_) | Entry::Value(Value::Zero) => Fixed::ZERO,
                Entry::Value(Value::Known(f)) => f.get(),
                Entry::Value(_) => return Some(Value::NotRecorded(Reason::new(UNSUMMED).expect("a fixed reason"))),
            };
            if add != Fixed::ZERO {
                let Ok(next) = sum.checked_add(add) else {
                    return Some(Value::NotRecorded(Reason::new(UNSUMMED).expect("a fixed reason")));
                };
                sum = next;
            }
        }
    } else {
        for c in m.columns.rows() {
            let key = c.key.as_str();
            if key == own {
                continue;
            }
            let add = match list.binary_search_by(|(k, _)| (**k).cmp(key)) {
                Ok(idx) => match &list[idx].1 {
                    Entry::Value(Value::NotApplicable(_)) | Entry::Word(_) | Entry::Category(_) | Entry::Value(Value::Zero) => Fixed::ZERO,
                    Entry::Value(Value::Known(f)) => f.get(),
                    Entry::Value(_) => return Some(Value::NotRecorded(Reason::new(UNSUMMED).expect("a fixed reason"))),
                },
                Err(_) => match absent_fixed {
                    Some(f) => f,
                    None => return Some(Value::NotRecorded(Reason::new(UNSUMMED).expect("a fixed reason"))),
                },
            };
            if add != Fixed::ZERO {
                let Ok(next) = sum.checked_add(add) else {
                    return Some(Value::NotRecorded(Reason::new(UNSUMMED).expect("a fixed reason")));
                };
                sum = next;
            }
        }
    }
    let shown = Value::known(sum);
    let total_val = Value::known(total_fixed);
    Some(total_val.difference(&shown).unwrap_or_else(|_| Value::NotRecorded(Reason::new(UNSUMMED).expect("a fixed reason"))))
}

pub const UNSUMMED: &str = "Some of the row's figures are not known exactly, so what lies outside these countries cannot be worked out.";

pub fn row<'a>(m: &'a MatrixModel, i: usize) -> RowFacts<'a> {
    let spec = &m.spec.0;
    let base = |name: &str| at(&m.rows, i, name, MCell::base);
    let trailing = base(col::TRAILING).text().map(|text| {
        let mut formatted = name_of(text);
        if let TextValue::NotApplicable(reason) = text {
            let _ = reason;
            let word = widget_data::missing::BLANK_VALUE;
            formatted.drawn = word.to_owned();
            formatted.spoken = word.to_owned();
        }
        formatted
    });
    let fact = |name: &str| {
        let margin = spec.margin.as_ref()?;
        base(name).value().map(|v| Fact::new(&margin.header, Cow::Borrowed(v), &margin.format))
    };
    let margin = match (fact(col::MARGIN), &trailing) {
        (Some(margin), _) => Some(margin),
        (None, Some(_)) => None,
        (None, None) => spec.margin.as_ref().map(|mg| Fact::new(&mg.header, Cow::Owned(Value::NotRecorded(widget_data::value::Reason::new(super::matrix_model::NO_ENTRY).expect("a fixed reason"))), &mg.format)),
    };
    let rest = spec.margin.as_ref().zip(rest_of(m, i)).and_then(|(mg, v)| Some(Fact::new(mg.rest.as_deref()?, Cow::Owned(v), &mg.format)));
    RowFacts { head: row_head(m, i), trailing, margin, cap: fact(col::CAP), rest, art: None }
}

impl RowFacts<'_> {
    pub fn margin_shown(&self) -> Option<Shown> {
        if let Some(text) = &self.trailing {
            return Some(Shown::of(text.look));
        }
        Some(Shown::of(self.margin.as_ref()?.text().look))
    }

    pub fn margin_printed(&self) -> Option<String> {
        if let Some(text) = &self.trailing {
            return Some(text.drawn.clone());
        }
        let m = self.margin.as_ref()?;
        Some(match &self.cap {
            Some(c) => widget_data::missing::slashed(&m.text().drawn, &c.text().drawn),
            None => m.text().drawn.clone(),
        })
    }

    pub fn speech(&self) -> String {
        let mut said = Vec::new();
        if let Some(m) = &self.margin {
            let of = self.cap.as_ref().map(|c| c.text()).filter(|c| !c.look.is_missing()).map(|c| format!(" of {}", c.spoken)).unwrap_or_default();
            said.push(format!("{} {}{of}", m.label, m.text().spoken));
        }
        if let Some(r) = &self.rest {
            said.push(format!("{} {}", r.label, r.text().spoken));
        }
        said.extend(self.trailing.as_ref().map(|t| t.spoken.clone()));
        said.join(", ")
    }

    pub fn tip_rows(&self) -> Vec<TipRow> {
        let mut rows = Vec::new();
        let margin = self.margin.as_ref().map(|m| TipRow::of(m.label, m.text()).about(widget_data::tooltip::Of::field(FACT_CELL)));
        let cap = self.cap.as_ref().map(|c| TipRow::of("Maximum", c.text()));
        match (&margin, &cap) {
            (Some(TipRow { label, value: TipValue::Figure(active), .. }), Some(TipRow { value: TipValue::Figure(maximum), .. })) => {
                rows.push(TipRow::new(label, TipValue::Figure(format!("{active} / {maximum}"))).about(widget_data::tooltip::Of::field(FACT_CELL)));
            }
            _ => rows.extend(margin.into_iter().chain(cap)),
        }
        rows.extend(self.rest.as_ref().map(|r| TipRow::of(r.label, r.text()).about(widget_data::tooltip::Of::field(FACT_CELL))));
        if let Some(t) = &self.trailing {
            rows.push(TipRow::of("", t));
        }
        rows
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Census {
    pub span: Span,
    pub seen: Seen,
    pub words: Vec<Arc<str>>,
    pub none: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    measured: BTreeMap<Fixed, usize>,
    bounded: BTreeMap<Arc<str>, usize>,
    unbounded: BTreeMap<Arc<str>, usize>,
    missing: usize,
    partial: usize,
    not_applicable: usize,
    none: usize,
    words: BTreeMap<Arc<str>, usize>,
}

fn bump<K: Ord>(map: &mut BTreeMap<K, usize>, key: K, add: bool) {
    if add {
        *map.entry(key).or_default() += 1;
    } else if let std::collections::btree_map::Entry::Occupied(mut e) = map.entry(key) {
        *e.get_mut() -= 1;
        if *e.get() == 0 {
            e.remove();
        }
    }
}

fn count(n: &mut usize, add: bool) {
    *n = if add { *n + 1 } else { n.saturating_sub(1) };
}

pub fn row_entries(m: &MatrixModel, i: usize) -> impl Iterator<Item = &Entry> {
    let own = m.rows.rows()[i].key.as_str();
    let list = m.rows.column(col::CELLS).and_then(|c| m.rows.get(i, c)).map_or(&[][..], MCell::entries);
    let own_column = m.columns.position(&RowKey(Arc::from(own))).is_some();
    let own_listed = list.binary_search_by(|(k, _)| (**k).cmp(own)).is_ok();
    let unlisted = m.columns.len() - list.len() - usize::from(own_column && !own_listed);
    let absent = m.rows.column(col::ABSENT).and_then(|c| m.rows.get(i, c)).and_then(MCell::entry).filter(|_| unlisted > 0);
    list.iter().filter(move |(k, _)| &**k != own).map(|(_, e)| e).chain(absent)
}

impl Tally {
    pub fn measured(&self) -> &BTreeMap<Fixed, usize> {
        &self.measured
    }

    pub fn of(m: &MatrixModel) -> Tally {
        let mut t = Tally::default();
        for i in 0..m.rows.len() {
            t.row(m, i, true);
        }
        t
    }

    pub fn row(&mut self, m: &MatrixModel, i: usize, add: bool) {
        let scale = &m.spec.0.scale;
        for e in row_entries(m, i) {
            match e {
                Entry::Value(v) => {
                    let below = scale.ramp == Ramp::Diverging && v.measured().is_some_and(|x| x < scale.midpoint);
                    if none(v, scale.ramp) {
                        count(&mut self.none, add);
                    }
                    match v {
                        Value::NotRecorded(_) | Value::Pending(_) => count(&mut self.missing, add),
                        Value::NotApplicable(_) => count(&mut self.not_applicable, add),
                        Value::Partial { reason, .. } => {
                            count(&mut self.partial, add);
                            bump(if below { &mut self.unbounded } else { &mut self.bounded }, Arc::from(reason.as_str()), add);
                        }
                        Value::Known(_) | Value::Zero => {}
                    }
                    if let Some(x) = v.exact().or_else(|| v.measured().filter(|_| !below)) {
                        let key = match scale.ramp {
                            Ramp::Sequential | Ramp::Status => x,
                            Ramp::Diverging => x.checked_sub(scale.midpoint).and_then(Fixed::abs).unwrap_or(x),
                        };
                        bump(&mut self.measured, key, add);
                    }
                }
                Entry::Word(w) => bump(&mut self.words, w.clone(), add),
                Entry::Category(_) => {}
            }
        }
    }

    pub fn census(&self, scale: &Scale) -> Census {
        let unknown = || Value::NotRecorded(Reason::new(NO_RANGE).expect("a fixed reason"));
        let reason = |r: &Arc<str>| Reason::new(r.clone()).expect("a recorded reason");
        let extreme = self.measured.keys().next_back().map(|&x| match (self.unbounded.keys().next(), self.bounded.keys().next()) {
            (Some(r), _) => Value::partial(x, reason(r), Bound::Partial),
            (None, Some(r)) => Value::partial(x, reason(r), Bound::AtLeast),
            (None, None) => Value::known(x),
        });
        let mid = Value::known(scale.midpoint);
        let (low, high) = match (scale.range, scale.ramp, extreme) {
            (Range::Fixed { low, high }, ..) => (Value::known(low), Value::known(high)),
            (Range::Data, Ramp::Sequential | Ramp::Status, Some(x)) => (Value::Zero, x),
            (Range::Data, Ramp::Sequential | Ramp::Status, None) => (Value::Zero, unknown()),
            (Range::Data, Ramp::Diverging, Some(m)) => (mid.difference(&m).unwrap_or_else(|_| unknown()), Value::sum([&mid, &m]).unwrap_or_else(|_| unknown())),
            (Range::Data, Ramp::Diverging, None) => (unknown(), unknown()),
        };
        let seen = Seen { missing: self.missing > 0, partial: self.partial > 0, not_applicable: self.not_applicable > 0, ..Seen::default() };
        Census { span: Span { low, high, midpoint: scale.midpoint, ramp: scale.ramp, reversed: scale.reversed }, seen, words: self.words.keys().cloned().collect(), none: self.none > 0 }
    }
}

pub fn census(m: &MatrixModel) -> Census {
    Tally::of(m).census(&m.spec.0.scale)
}
