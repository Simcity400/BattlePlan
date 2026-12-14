use std::borrow::Cow;
use std::sync::Arc;

use widget_data::format::{FormatOptions, Percent, format_share_value, format_text};
use widget_data::model::{Cell, Table};
use widget_data::tooltip::{TipRow, TipValue};
use widget_data::value::{Bound, Reason};
use widget_data::{Art, Fact, Fixed, Format, Formatted, Ratio, Shown, TextValue, Value};

use super::model::{Figure, MeterSpec, col};

pub const NO_CELL: &str = "This reading holds no value for this meter.";
pub const FLAT_TRACK: &str = "The track's full extent is not above zero, so no fill can be drawn on it.";
pub const NO_TRACK: &str = "The track's full extent is not recorded, so the fill cannot be drawn.";
pub const BOUND_BELOW: &str = "The reading is only a lower bound, and it lies below this threshold.";
pub const UNSURE: &str = "The reading is not exact, so whether it passed this threshold is not known.";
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
    pub short_note: Option<usize>,
    pub ticks: Vec<(usize, usize)>,
    pub facts: Vec<usize>,
    pub chip: Option<usize>,
    pub line: Option<usize>,
    pub form: Option<widget_data::format::Shared>,
}

impl Cols {
    pub fn of(t: &Table) -> Self {
        let c = |k: &str| t.column(k);
        let ticks = (0..).map_while(|k| Some((c(&col::tick(k))?, c(&col::tick_label(k))?))).collect();
        let facts = (0..).map_while(|k| c(&col::fact(k))).collect();
        let (value, max) = (c(col::VALUE), c(col::MAX));
        let form = value.map(|v| {
            let format = &t.columns()[v].format;
            let alike = max.filter(|&m| t.columns()[m].format == *format);
            let figures: Vec<Fixed> = (0..t.len()).flat_map(|i| [Some(v), alike].map(|c| c.and_then(|c| t.cell(i, c).value()).and_then(Value::measured))).flatten().collect();
            widget_data::format::set_forms(&figures, format).first().copied().unwrap_or_else(|| widget_data::format::shared_form(format, false))
        });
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
            short_note: c(col::SHORT_NOTE),
            ticks,
            facts,
            chip: c(col::CHIP),
            line: c(col::LINE),
            form,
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

pub fn line_of<'a>(t: &'a Table, cols: &Cols, row: usize) -> Option<&'a widget_data::model::RowKey> {
    match cell(t, row, cols.line) {
        Cell::Key(k) => Some(k),
        _ => None,
    }
}

pub fn shown_of<T: widget_data::value::Scalar>(v: &Value<T>) -> Shown {
    match v {
        Value::Known(_) | Value::Zero | Value::Partial { .. } => Shown::Exact,
        Value::NotRecorded(_) | Value::Pending(_) => Shown::Missing,
        Value::NotApplicable(_) => Shown::Withheld,
    }
}

pub fn fill_shown(fill: &Value<Ratio>) -> Shown {
    shown_of(fill)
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
}

pub struct Facts<'a> {
    pub name: Option<&'a TextValue>,
    pub pair: Option<&'a TextValue>,
    pub sub: Option<&'a TextValue>,
    pub note: Option<(&'a str, &'a TextValue)>,
    pub short_note: Option<&'a TextValue>,
    pub facts: Vec<(&'a str, &'a TextValue)>,
    pub value: Fact<'a>,
    pub max: Fact<'a>,
    pub fill: Value<Ratio>,
    pub ticks: Vec<Tick<'a>>,
    pub figure: Figure,
    pub picture: Option<&'a Art>,
    pub pair_picture: Option<&'a Art>,
    pub chip: Option<(&'a str, &'a TextValue)>,
    pub unshown: Vec<Arc<str>>,
    pub form: Option<widget_data::format::Shared>,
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
        Some(m) if m <= Fixed::ZERO => match (at.reading(), max.reason()) {
            (Err(absent), _) => absent.into(),
            (Ok(_), Some(r)) => Value::NotRecorded(r.clone()),
            (Ok(_), None) => Value::NotApplicable(fixed(FLAT_TRACK)),
        },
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
        (Some(_), Value::NotRecorded(_)) => Value::NotRecorded(fixed(NO_TRACK)),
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
    let facts = cols.facts.iter().filter_map(|&c| t.cell(i, c).text().map(|n| (&*t.columns()[c].label, n))).collect();
    Facts {
        name: text_at(t, i, cols.name),
        pair: text_at(t, i, cols.pair),
        sub: text_at(t, i, cols.sub),
        note,
        short_note: cols.short_note.and_then(|c| t.cell(i, c).text()),
        facts,
        value,
        max,
        fill,
        ticks,
        figure: spec.figure,
        picture: cell(t, i, cols.art).art(),
        pair_picture: cell(t, i, cols.pair_art).art(),
        chip: cols.chip.and_then(|c| t.cell(i, c).text().map(|n| (&*t.columns()[c].label, n))),
        unshown: Vec::new(),
        form: cols.form.filter(|_| cols.max.is_none_or(|m| cols.value.is_some_and(|v| t.columns()[m].format == t.columns()[v].format))),
    }
}

impl Facts<'_> {
    pub fn standalone_note(&self) -> Option<(&str, &TextValue)> {
        match (self.value.value(), self.max.value(), self.chip) {
            (Value::NotApplicable(_), Value::NotApplicable(_), None) => self.note,
            _ => None,
        }
    }

    pub fn printed(&self) -> Printed {
        if let Some((label, said)) = self.chip.or_else(|| self.standalone_note()) {
            let f = text_of(said, label);
            return Printed { drawn: f.drawn, spoken: f.spoken, shown: Shown::of(f.look) };
        }
        let v = self.value.text();
        let shown = Shown::of(v.look);
        let set = |fact: &Fact<'_>| {
            let text = fact.text();
            let plain = |m: &Fixed| !text.look.is_missing() && widget_data::format::format_shown(*m, fact.format()).is_ok_and(|shown| shown == text.drawn);
            match (self.form, fact.value().measured().filter(plain)) {
                (Some(form), Some(m)) => widget_data::format::format_shared(m, fact.format(), &form).unwrap_or_else(|_| text.drawn.clone()),
                _ => text.drawn.clone(),
            }
        };
        if v.look.is_missing() || self.figure == Figure::Value {
            return Printed { drawn: set(&self.value), spoken: v.spoken.clone(), shown };
        }
        let m = self.max.text();
        let max_drawn = set(&self.max);
        let spoken = if m.look.is_missing() { v.spoken.clone() } else { format!("{} of {}", v.spoken, m.spoken) };
        Printed { drawn: format!("{} / {max_drawn}", set(&self.value)), spoken, shown }
    }

    pub fn fill_text(&self) -> Option<Formatted> {
        if self.value.value().measured().is_none() || self.fill.measured().is_some() {
            return None;
        }
        format_share_value(&self.fill, &FormatOptions { figure: Some(FILL), ..FormatOptions::default() }).ok()
    }

    pub fn identity(&self) -> String {
        let name = self.name.map(|n| name_of(n).spoken).unwrap_or_default();
        match self.pair {
            Some(p) => format!("{name} to {}", name_of(p).spoken),
            None => name,
        }
    }

    pub fn tick_said(&self, tick: &Tick<'_>) -> String {
        let at = format!("{} at {}", tick.named(), tick.at.text().spoken);
        match &tick.reached {
            Reached::Yes => format!("{at}, {REACHED}"),
            Reached::No => format!("{at}, {NOT_REACHED}"),
            Reached::Unknown(_) => at,
        }
    }

    pub fn speech(&self) -> String {
        if self.chip.is_some() {
            let mut said = vec![self.identity(), self.printed().spoken];
            said.extend(self.note.map(|(label, n)| text_of(n, label).spoken));
            said.extend(self.facts.iter().map(|(label, n)| text_of(n, label).spoken));
            said.retain(|s| !s.is_empty());
            return said.join(", ");
        }
        let mut said = vec![self.identity()];
        said.extend(self.sub.map(|s| text_of(s, "Detail").spoken));
        said.push(self.printed().spoken);
        said.extend(self.fill_text().map(|f| f.spoken));
        said.extend(self.ticks.iter().map(|t| self.tick_said(t)));
        said.extend(self.note.filter(|_| self.standalone_note().is_none()).map(|(label, n)| text_of(n, label).spoken));
        said.extend(self.facts.iter().map(|(label, n)| text_of(n, label).spoken));
        said.retain(|s| !s.is_empty());
        said.join(", ")
    }

    fn full_track(&self) -> bool {
        let whole = match self.value.format() {
            Format::Share => Fixed::integer(1),
            Format::Progress | Format::RecordedPercent(_) | Format::WholePercent | Format::Percent2 => Fixed::integer(100),
            Format::Number(n) if n.percent == Percent::Fraction => Fixed::integer(1),
            Format::Number(n) if n.percent == Percent::Points => Fixed::integer(100),
            _ => return false,
        };
        self.max.value().exact() == Some(whole)
    }

    fn reading_rows(&self) -> Vec<TipRow> {
        let value = TipRow::of(self.value.label, self.value.text());
        let max = self.max.text();
        if self.figure == Figure::OfMax && !max.look.is_missing() && max.reason.is_none() {
            let of = |figure: String| format!("{figure} / {}", max.unabbreviated);
            let joined = match value.value {
                TipValue::Figure(f) => TipValue::Figure(of(f)),
                TipValue::Partial { figure, reason, bound } => TipValue::Partial { figure: of(figure), reason, bound },
                other => other,
            };
            return vec![TipRow { value: joined, ..value }];
        }
        if self.full_track() {
            return vec![value];
        }
        vec![value, TipRow::of(self.max.label, max)]
    }

    pub fn tip_rows(&self) -> Vec<TipRow> {
        let mut rows = match self.chip {
            Some((label, said)) => vec![text_row(label, said)],
            None if self.standalone_note().is_some() => Vec::new(),
            None => self.reading_rows(),
        };
        if let Some(f) = self.fill_text().filter(|_| self.chip.is_none()) {
            rows.push(TipRow::of(FILL, &f));
        }
        for t in self.ticks.iter().filter(|_| self.chip.is_none()) {
            let row = TipRow::of(t.named(), t.at.text());
            let value = match (&t.reached, row.value.clone()) {
                (Reached::Yes, TipValue::Figure(e)) => TipValue::Figure(format!("{e}, {REACHED}")),
                (Reached::No, TipValue::Figure(e)) => TipValue::Figure(format!("{e}, {NOT_REACHED}")),
                (Reached::Unknown(r), TipValue::Figure(e)) => TipValue::Partial { figure: e, reason: r.clone(), bound: Bound::Partial },
                (_, other) => other,
            };
            rows.push(TipRow { value, ..row });
        }
        for (label, n) in self.note.into_iter().chain(self.facts.iter().copied()) {
            rows.push(text_row(label, n));
        }
        rows
    }
}

fn text_row(label: &str, n: &TextValue) -> TipRow {
    TipRow::new(label, match n.text() {
        Some(text) if matches!(n, TextValue::Known(_)) => TipValue::Text(text.as_str().to_owned()),
        _ => TipValue::of(&text_of(n, label)),
    })
}

impl Heading<'_> {
    pub fn speech(&self) -> String {
        [self.title.map(|t| text_of(t, "Title").spoken), self.count.map(|t| text_of(t, "Count").spoken), self.caption.map(|t| text_of(t, "Caption").spoken)].into_iter().flatten().collect::<Vec<_>>().join(", ")
    }
}
