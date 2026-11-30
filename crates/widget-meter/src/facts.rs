use std::borrow::Cow;
use std::sync::Arc;

use widget_core::art::ART_UNSHOWN;
use widget_core::format::{FormatOptions, NOT_APPLICABLE_LABEL, format_text};
use widget_core::model::{Cell, Table};
use widget_core::tooltip::{TipRow, TipValue};
use widget_core::value::{Bound, Reason};
use widget_core::{Art, Fact, Fixed, Format, Formatted, Look, Ratio, Shown, TextValue, Value};

use crate::model::{Figure, MeterSpec, col};

pub const NO_CELL: &str = "This reading holds no value for this meter.";
pub const FLAT_TRACK: &str = "The track's full extent is not above zero, so no fill can be drawn on it.";
pub const NO_TRACK: &str = "The track's full extent is not recorded, so the fill cannot be drawn.";
pub const BOUND_BELOW: &str = "The reading is only a lower bound, and it lies below this threshold.";
pub const UNSURE: &str = "The reading is not exact, so whether it passed this threshold is not known.";
pub const AT_LEAST: &str = "\u{2265}";
const PICTURE: &str = "Picture";
const FILL: &str = "Fill";
const REACHED: &str = "reached";
const NOT_REACHED: &str = "not reached";

fn fixed(text: &'static str) -> Reason {
    Reason::new(text).expect("a fixed reason")
}

pub fn unrecorded() -> Value {
    Value::NotRecorded(fixed(NO_CELL))
}

pub fn text_of(t: &TextValue, figure: &str) -> Formatted {
    format_text(t, &FormatOptions { figure: Some(figure), ..FormatOptions::default() })
}

pub fn name_of(t: &TextValue) -> Formatted {
    text_of(t, "Name")
}

#[derive(Clone, Debug, Default)]
pub struct Cols {
    pub name: Option<usize>,
    pub art: Option<usize>,
    pub pair: Option<usize>,
    pub pair_art: Option<usize>,
    pub sub: Option<usize>,
    pub section: Option<usize>,
    pub count: Option<usize>,
    pub caption: Option<usize>,
    pub action: Option<usize>,
    pub value: Option<usize>,
    pub max: Option<usize>,
    pub note: Option<usize>,
    pub ticks: Vec<(usize, usize)>,
}

impl Cols {
    pub fn of(t: &Table) -> Self {
        let c = |k: &str| t.column(k);
        let ticks = (0..).map_while(|k| Some((c(&col::tick(k))?, c(&col::tick_label(k))?))).collect();
        Cols {
            name: c(col::NAME),
            art: c(col::ART),
            pair: c(col::PAIR),
            pair_art: c(col::PAIR_ART),
            sub: c(col::SUB),
            section: c(col::SECTION),
            count: c(col::COUNT),
            caption: c(col::CAPTION),
            action: c(col::ACTION),
            value: c(col::VALUE),
            max: c(col::MAX),
            note: c(col::NOTE),
            ticks,
        }
    }
}

pub fn cell<'a>(t: &'a Table, row: usize, column: Option<usize>) -> &'a Cell {
    static EMPTY: Cell = Cell::Empty;
    column.map_or(&EMPTY, |c| t.cell(row, c))
}

pub fn is_heading(t: &Table, cols: &Cols, row: usize) -> bool {
    !matches!(cell(t, row, cols.section), Cell::Empty)
}

pub fn shown_of<T: widget_core::value::Scalar>(v: &Value<T>) -> Shown {
    match v {
        Value::Known(_) | Value::Zero => Shown::Exact,
        Value::Partial { bound: Bound::Partial, .. } => Shown::Partial,
        Value::Partial { bound: Bound::AtLeast, .. } => Shown::AtLeast,
        Value::NotRecorded(_) | Value::Pending(_) => Shown::Missing,
        Value::NotApplicable(_) => Shown::Withheld,
    }
}

pub fn fill_shown(fill: &Value<Ratio>) -> Shown {
    match shown_of(fill) {
        Shown::AtLeast if fill.measured().is_some_and(|r| r.numerator() >= r.denominator()) => Shown::Exact,
        shown => shown,
    }
}

pub fn fraction(v: &Value<Ratio>) -> Option<f64> {
    v.measured().map(|r| (r.numerator() as f64 / r.denominator() as f64).clamp(0.0, 1.0))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reached {
    Yes,
    No,
    Unknown(Reason),
}

pub struct Tick<'a> {
    pub k: usize,
    pub at: Fact<'a>,
    pub label: Option<&'a TextValue>,
    pub place: Value<Ratio>,
    pub reached: Reached,
}

impl Tick<'_> {
    pub fn named(&self) -> String {
        self.label.map_or_else(|| self.at.label.to_owned(), |l| text_of(l, "Threshold").drawn)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Printed {
    pub drawn: String,
    pub spoken: String,
    pub shown: Shown,
    pub bound: bool,
    pub tab: bool,
}

pub struct Facts<'a> {
    pub name: Option<&'a TextValue>,
    pub pair: Option<&'a TextValue>,
    pub sub: Option<&'a TextValue>,
    pub note: Option<(&'a str, &'a TextValue)>,
    pub value: Fact<'a>,
    pub max: Fact<'a>,
    pub fill: Value<Ratio>,
    pub ticks: Vec<Tick<'a>>,
    pub figure: Figure,
    pub picture: Option<&'a Art>,
    pub pair_picture: Option<&'a Art>,
    pub unshown: Vec<Arc<str>>,
}

pub struct Heading<'a> {
    pub title: Option<&'a TextValue>,
    pub count: Option<&'a TextValue>,
    pub caption: Option<&'a TextValue>,
}

fn fact_at<'a>(t: &'a Table, i: usize, c: Option<usize>, fallback: &'a Format) -> Fact<'a> {
    match c {
        Some(c) => {
            let column = &t.columns()[c];
            let value = t.cell(i, c).value().map_or_else(|| Cow::Owned(unrecorded()), Cow::Borrowed);
            Fact::new(&column.label, value, &column.format)
        }
        None => Fact::new("", Cow::Owned(unrecorded()), fallback),
    }
}

fn text_at<'a>(t: &'a Table, i: usize, c: Option<usize>) -> Option<&'a TextValue> {
    cell(t, i, c).text()
}

fn reached(value: &Value, at: &Value) -> Reached {
    let (Some(v), Some(a)) = (value.measured(), at.measured()) else {
        return Reached::Unknown(value.reason().or(at.reason()).cloned().unwrap_or_else(|| fixed(UNSURE)));
    };
    match (value, at.reason()) {
        (_, Some(r)) => Reached::Unknown(r.clone()),
        (Value::Partial { bound: Bound::AtLeast, .. }, None) if v >= a => Reached::Yes,
        (Value::Partial { bound: Bound::AtLeast, .. }, None) => Reached::Unknown(fixed(BOUND_BELOW)),
        (Value::Partial { .. }, None) => Reached::Unknown(fixed(UNSURE)),
        _ if v >= a => Reached::Yes,
        _ => Reached::No,
    }
}

fn place_on(at: &Value, max: &Value) -> Value<Ratio> {
    match max.measured() {
        Some(m) if m <= Fixed::ZERO => Value::NotApplicable(fixed(FLAT_TRACK)),
        _ => at.ratio(max).unwrap_or_else(|_| Value::NotApplicable(fixed(FLAT_TRACK))),
    }
}

pub fn heading<'a>(t: &'a Table, cols: &Cols, i: usize) -> Heading<'a> {
    Heading { title: text_at(t, i, cols.section), count: text_at(t, i, cols.count), caption: text_at(t, i, cols.caption) }
}

pub fn compose<'a>(t: &'a Table, cols: &Cols, spec: &MeterSpec, i: usize) -> Facts<'a> {
    static INTEGER: Format = Format::Integer;
    let value = fact_at(t, i, cols.value, &INTEGER);
    let max = fact_at(t, i, cols.max, &INTEGER);
    let fill = match (value.value().measured(), max.value()) {
        (Some(_), Value::NotRecorded(_) | Value::Pending(_)) => Value::NotRecorded(fixed(NO_TRACK)),
        _ => place_on(value.value(), max.value()),
    };
    let ticks = cols
        .ticks
        .iter()
        .enumerate()
        .filter(|(_, (at, _))| t.cell(i, *at).value().is_some())
        .map(|(k, &(at, label))| {
            let at = fact_at(t, i, Some(at), &INTEGER);
            let place = place_on(at.value(), max.value());
            let reached = reached(value.value(), at.value());
            Tick { k, at, label: text_at(t, i, Some(label)), place, reached }
        })
        .collect();
    let note = cols.note.and_then(|c| t.cell(i, c).text().map(|n| (&*t.columns()[c].label, n)));
    Facts {
        name: text_at(t, i, cols.name),
        pair: text_at(t, i, cols.pair),
        sub: text_at(t, i, cols.sub),
        note,
        value,
        max,
        fill,
        ticks,
        figure: spec.figure,
        picture: cell(t, i, cols.art).art(),
        pair_picture: cell(t, i, cols.pair_art).art(),
        unshown: Vec::new(),
    }
}

fn worse(a: Shown, b: Shown) -> Shown {
    match (a, b) {
        (Shown::Exact, Shown::Exact) => Shown::Exact,
        (Shown::AtLeast, Shown::Exact) => Shown::AtLeast,
        _ => Shown::Partial,
    }
}

impl Facts<'_> {
    pub fn printed(&self) -> Printed {
        let v = self.value.text();
        let shown = Shown::of(v.look);
        let bound = v.look == Look::AtLeast;
        let partial = v.look == Look::Partial;
        if v.look.is_missing() || self.figure == Figure::Value {
            return Printed { drawn: v.drawn.clone(), spoken: v.spoken.clone(), shown, bound, tab: partial };
        }
        let m = self.max.text();
        let max_drawn = match m.look {
            l if l.is_missing() => NOT_APPLICABLE_LABEL.to_owned(),
            Look::AtLeast => format!("{AT_LEAST}{}", m.drawn),
            _ => m.drawn.clone(),
        };
        let tab = partial || m.look == Look::Partial || m.look.is_missing();
        Printed { drawn: format!("{} / {max_drawn}", v.drawn), spoken: format!("{} of {}", v.spoken, m.spoken), shown: worse(shown, Shown::of(m.look)), bound, tab }
    }

    pub fn fill_reason(&self) -> Option<&Reason> {
        match &self.fill {
            Value::NotRecorded(r) | Value::NotApplicable(r) | Value::Pending(r) if self.value.value().measured().is_some() => Some(r),
            _ => None,
        }
    }

    pub fn identity(&self) -> String {
        let name = self.name.map(|n| name_of(n).spoken).unwrap_or_default();
        match self.pair {
            Some(p) => format!("{name} to {}", name_of(p).spoken),
            None => name,
        }
    }

    pub fn tick_said(&self, tick: &Tick<'_>) -> String {
        let state = match &tick.reached {
            Reached::Yes => REACHED.to_owned(),
            Reached::No => NOT_REACHED.to_owned(),
            Reached::Unknown(r) => format!("whether it is reached is not known: {r}"),
        };
        format!("{} at {}, {state}", tick.named(), tick.at.text().spoken)
    }

    pub fn speech(&self) -> String {
        let mut said = vec![self.identity()];
        said.extend(self.sub.map(|s| text_of(s, "Detail").spoken));
        said.push(self.printed().spoken);
        if let Some(r) = self.fill_reason() {
            said.push(r.as_str().to_owned());
        }
        said.extend(self.ticks.iter().map(|t| self.tick_said(t)));
        said.extend(self.note.map(|(label, n)| text_of(n, label).spoken));
        said.extend(self.unshown.iter().map(|a| format!("{a} {ART_UNSHOWN}")));
        said.retain(|s| !s.is_empty());
        said.join(", ")
    }

    pub fn tip_rows(&self) -> Vec<TipRow> {
        let mut rows = vec![TipRow::new(self.value.label, TipValue::of(self.value.text())), TipRow::new(self.max.label, TipValue::of(self.max.text()))];
        if let Some(r) = self.fill_reason() {
            let v = match &self.fill {
                Value::NotApplicable(_) => TipValue::NotApplicable(r.as_str().to_owned()),
                _ => TipValue::NotRecorded(r.as_str().to_owned()),
            };
            rows.push(TipRow::new(FILL, v));
        }
        for t in &self.ticks {
            let at = t.at.text();
            let value = match (&t.reached, TipValue::of(at)) {
                (Reached::Yes, TipValue::Exact(e)) => TipValue::Exact(format!("{e}, {REACHED}")),
                (Reached::No, TipValue::Exact(e)) => TipValue::Exact(format!("{e}, {NOT_REACHED}")),
                (Reached::Unknown(r), TipValue::Exact(e)) => TipValue::Partial { exact: e, reason: r.as_str().to_owned() },
                (_, other) => other,
            };
            rows.push(TipRow::new(t.named(), value));
        }
        if let Some((label, n)) = self.note {
            rows.push(TipRow::new(label, match n.text() {
                Some(text) if matches!(n, TextValue::Known(_)) => TipValue::Text(text.as_str().to_owned()),
                _ => TipValue::of(&text_of(n, label)),
            }));
        }
        rows.extend(self.unshown.iter().map(|a| TipRow::new(PICTURE, TipValue::NotRecorded(format!("{a} {ART_UNSHOWN}")))));
        rows
    }
}

impl Heading<'_> {
    pub fn speech(&self) -> String {
        [self.title.map(|t| text_of(t, "Title").spoken), self.count.map(|t| text_of(t, "Count").spoken), self.caption.map(|t| text_of(t, "Caption").spoken)].into_iter().flatten().collect::<Vec<_>>().join(", ")
    }
}
