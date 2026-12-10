use std::fmt;
use std::sync::Arc;

use widget_data::model::series::{History, Summary};
use widget_data::model::{Cell, Codec, CodecError, Column, DeltaError, Log, LogDelta, Model, Paint, Reader, Row, RowKey, Series, SeriesDelta, SeriesError, Spec, Table, TableDelta, Writer};
use widget_data::value::{Reason, Text};
use widget_data::{Art, Fixed, Format, TextValue, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    Lines,
    Stacked,
    Share,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Interpolation {
    Linear,
    Step,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Span {
    All,
    Trailing { hours: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Primary,
    Comparison,
    Ceiling,
    Tail,
    Part,
}

const FORMS: &[Form] = &[Form::Lines, Form::Stacked, Form::Share];
const INTERPOLATIONS: &[Interpolation] = &[Interpolation::Linear, Interpolation::Step];
const ROLES: &[Role] = &[Role::Primary, Role::Comparison, Role::Ceiling, Role::Tail, Role::Part];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Months {
    pub fold: bool,
    pub yearly: bool,
    pub quiet: Option<(i32, i32)>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct AxisRule {
    pub min: Option<Fixed>,
    pub max: Option<Fixed>,
    pub full: Option<Fixed>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FactSpec {
    pub label: Arc<str>,
    pub format: Format,
}

pub const FACT_KEY: char = '\u{1f}';

pub fn fact_key(line: &str, k: usize) -> RowKey {
    RowKey::new(format!("{line}{FACT_KEY}{k}"))
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static FACT_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Debug, PartialEq)]
pub struct RangeBand {
    pub min: Fixed,
    pub max: Fixed,
    pub label: Option<Arc<str>>,
    pub paint: Option<Paint>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Threshold {
    pub value: Fixed,
    pub label: Option<Arc<str>>,
    pub paint: Option<Paint>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChartSpec {
    pub form: Form,
    pub interpolation: Interpolation,
    pub measure: Arc<str>,
    pub format: Format,
    pub unit: Option<Arc<str>>,
    pub span: Span,
    pub axis: AxisRule,
    pub end_labels: bool,
    pub log: bool,
    pub legend: bool,
    pub area: bool,
    pub split: bool,
    pub followed: Option<RowKey>,
    pub emphasis: bool,
    pub first: Option<i32>,
    pub partly: Vec<(i32, i32)>,
    pub empty: Option<widget_data::body::Empty>,
    pub bands: Vec<RangeBand>,
    pub thresholds: Vec<Threshold>,
    pub facts: Vec<FactSpec>,
    pub months: Option<Months>,
    pub detail: Option<Arc<str>>,
    pub subject: Option<Arc<str>>,
    pub ruled: bool,
    pub soft: bool,
    pub placed: widget_data::legend_at::LegendAt,
    pub hidden: Vec<Arc<str>>,
    pub moved: Option<Arc<str>>,
}

pub mod col {
    pub const NAME: &str = "name";
    pub const PAINT: &str = "paint";
    pub const ART: &str = "art";
    pub const ROLE: &str = "role";
    pub const STROKE: &str = "stroke";
    pub const HOUR: &str = "hour";
    pub const TITLE: &str = "title";
    pub const DETAIL: &str = "detail";
    pub const FIRST: &str = "first";
    pub const LAST: &str = "last";
    pub const KIND: &str = "kind";
    pub const REASON: &str = "reason";
}

pub use widget_data::model::Darkness;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cols {
    pub name: usize,
    pub paint: usize,
    pub art: usize,
    pub role: usize,
    pub stroke: usize,
}

pub const LOOK_COLS: Cols = Cols { name: 0, paint: 1, art: 1 + 1, role: 1 + 1 + 1, stroke: 1 + 1 + 1 + 1 };

fn look_columns() -> Vec<Column> {
    LOOK_KEYS.iter().copied().map(|k| Column::new(k, k)).collect()
}

fn marker_columns() -> Vec<Column> {
    [col::HOUR, col::TITLE, col::DETAIL, col::ART, col::PAINT].into_iter().map(|k| Column::new(k, k)).collect()
}

fn gap_columns() -> Vec<Column> {
    [col::FIRST, col::LAST, col::KIND, col::REASON].into_iter().map(|k| Column::new(k, k)).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimeChartModel {
    pub spec: Spec<ChartSpec>,
    pub looks: Table,
    series: Series,
    pub markers: Log,
    pub gaps: Log,
    pub marker_gaps: Log,
    facts: Series,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scale {
    #[default]
    Linear,
    Log,
}

impl Scale {
    pub fn y(self, v: f32) -> f32 {
        match self {
            Scale::Linear => v,
            Scale::Log => v.max(f32::MIN_POSITIVE).log10(),
        }
    }

    pub fn point(self, v: f32) -> Option<f32> {
        (self == Scale::Linear || v > 0.0).then(|| self.y(v))
    }

    pub fn summary(self, s: Summary) -> Summary {
        if self == Scale::Linear || !s.has_value() {
            return s;
        }
        if s.drawn_min() <= 0.0 {
            use widget_data::model::series::flag;
            return Summary { flags: (s.flags & !(flag::VALUE | flag::EXACT | flag::PARTIAL)) | flag::MISSING | flag::BREAK_BEFORE | flag::BREAK_AFTER, ..Summary::EMPTY };
        }
        let y = |v| self.y(v);
        Summary { first: y(s.first), last: y(s.last), min: y(s.min), max: y(s.max), partial_min: y(s.partial_min), partial_max: y(s.partial_max), flags: s.flags }
    }
}

#[derive(Clone, Copy)]
pub struct Trace<'a> {
    history: &'a History,
    pub scale: Scale,
}

impl Trace<'_> {
    #[must_use]
    pub fn scaled(self, scale: Scale) -> Self {
        Trace { scale, ..self }
    }

    pub fn bucket(&self, shift: u32, b: u64) -> Summary {
        self.scale.summary(self.history.bucket(shift, b))
    }

    pub fn buckets(&self, shift: u32, first: u64, count: usize, out: &mut Vec<Summary>) {
        let from = out.len();
        self.history.buckets(shift, first, count, out);
        if self.scale != Scale::Linear {
            for s in &mut out[from..] {
                *s = self.scale.summary(*s);
            }
        }
    }

    pub fn floor(&self, b: u64, shift: u32) -> u32 {
        self.history.prefix().filter(|p| u128::from(b) << shift < u128::from(p.end())).map_or(0, |p| p.shift)
    }

    pub fn range(&self, lo: u64, hi: u64, shift: u32) -> Summary {
        let Some(p) = self.history.prefix().filter(|p| lo < p.end() && lo < hi) else { return self.scale.summary(self.history.range(lo, hi, shift)) };
        let (a, z) = ((lo >> p.shift).max(p.first), (hi.min(p.end()) - 1) >> p.shift);
        let index = |b: u64| usize::try_from(b - p.first).unwrap_or(usize::MAX);
        let held = if a > z { Summary::EMPTY } else { p.fold(index(a), index(z).saturating_add(1)) };
        self.scale.summary(if hi > p.end() { held.then(self.history.range(p.end(), hi, shift)) } else { held })
    }

    pub fn prefix_end(&self) -> u64 {
        self.history.prefix().map_or(0, |p| p.end())
    }

    pub fn count(&self) -> u64 {
        self.history.count()
    }

    pub fn last(&self) -> Option<widget_data::model::series::Point> {
        self.history.last()
    }

    pub fn has_value_at(&self, offset: u64) -> bool {
        self.history.at(offset).and_then(|p| p.reading.drawn()).is_some()
    }

    pub fn runs(&self, lo: u64, hi: u64, f: impl FnMut(u64, u64, Option<&widget_data::model::series::Reading>)) {
        self.history.runs(lo, hi, f);
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct TimeChartDelta {
    pub spec: Option<ChartSpec>,
    pub looks: TableDelta,
    pub series: SeriesDelta,
    pub markers: LogDelta,
    pub gaps: LogDelta,
    pub marker_gaps: LogDelta,
    pub facts: SeriesDelta,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub row: usize,
    pub hour: i32,
}

pub const NOT_LISTED: &str = "The recording's listing at this hour does not hold this series.";

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    At { hour: i32, value: Value },
    Listed { hour: i32, value: Value },
    Absent { onset: (i32, i32), reason: Reason },
    Dark { first: i32, last: i32, kind: Darkness, reason: Reason },
    Held { first: i32, last: i32, sum: Summary, exact: Option<(Fixed, Fixed)>, partly: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Composition {
    Exact,
    Dark,
    Partial,
    Missing,
    Negative,
    ZeroTotal,
}

pub fn ending(v: &Summary) -> Option<f32> {
    (v.has_value() && !v.breaks_after()).then_some(v.last)
}

pub fn linked(model: widget_data::model::Valid<TimeChartModel>, detail: &str, subject: Option<&str>) -> Result<widget_data::model::Valid<TimeChartModel>, widget_data::model::Refusal> {
    let mut model = model.into_model();
    model.spec.0.detail = Some(Arc::from(detail));
    model.spec.0.subject = subject.map(Arc::from);
    widget_data::model::Valid::new(model)
}

pub fn composition(col: &[Summary], share: bool, known: bool) -> Option<Composition> {
    if !known && col.iter().any(|v| !v.is_empty()) {
        return Some(Composition::Dark);
    }
    if col.iter().any(Summary::is_missing) {
        return Some(Composition::Missing);
    }
    if col.iter().any(Summary::is_partial) {
        return Some(Composition::Partial);
    }
    let ends = col.iter().filter_map(ending);
    if share && ends.clone().any(|v| v < 0.0) {
        return Some(Composition::Negative);
    }
    let valued = ends.clone().next().is_some();
    if share && valued && ends.map(f64::from).sum::<f64>() <= 0.0 {
        return Some(Composition::ZeroTotal);
    }
    valued.then_some(Composition::Exact)
}

#[derive(Clone, Debug, PartialEq)]
pub struct GapSpan {
    pub key: RowKey,
    pub first: i32,
    pub last: Option<i32>,
    pub kind: Darkness,
    pub reason: String,
}

impl TimeChartModel {
    pub fn hour(&self) -> i32 {
        self.series.hour()
    }

    pub fn origin(&self) -> i32 {
        self.series.origin()
    }

    pub fn covered(&self) -> u64 {
        self.series.covered()
    }

    pub fn offset(&self, hour: i32) -> Option<u64> {
        self.series.offset(hour)
    }

    pub fn hour_of(&self, at: u64) -> i32 {
        self.series.hour_of(at)
    }

    pub fn keys(&self) -> impl ExactSizeIterator<Item = &RowKey> + Clone {
        self.series.lines().iter().map(|l| &l.key)
    }

    pub fn listed(&self) -> impl Iterator<Item = &RowKey> + Clone {
        self.looks.rows().iter().map(|r| &r.key)
    }

    pub fn hidden(&self, key: &RowKey) -> bool {
        widget_data::legend_toggle::is_hidden(&self.spec().hidden, key.as_str())
    }

    pub fn has_line(&self, key: &RowKey) -> bool {
        self.series.line(key).is_some()
    }

    pub fn lineage(&self, key: &RowKey) -> Option<u64> {
        self.series.line(key).map(|l| l.lineage)
    }

    pub fn floor(&self) -> u32 {
        self.series.shift()
    }

    pub fn trace(&self, key: &RowKey) -> Option<Trace<'_>> {
        self.series.line(key).map(|l| Trace { history: &l.history, scale: Scale::Linear })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn series(&self) -> &Series {
        &self.series
    }

    pub fn steps_from(&self, before: &TimeChartModel) -> (bool, bool) {
        let (a, b) = (&before.series, &self.series);
        let same_lines = a.origin() == b.origin() && a.lines().len() == b.lines().len() && b.reasons().starts_with(a.reasons());
        let extends = same_lines && a.lines().iter().zip(b.lines()).all(|(x, y)| x.key == y.key && x.lineage == y.lineage && y.history.extends(&x.history));
        let still = extends && a.covered() == b.covered() && a.lines().iter().zip(b.lines()).all(|(x, y)| x.history.count() == y.history.count());
        (extends, still)
    }

    pub fn change_hour(&self, key: &RowKey, from: i32, forward: bool) -> Option<i32> {
        let line = self.series.line(key)?;
        let (first, last) = (self.first(), self.hour());
        let mut at = from;
        loop {
            let c = if forward { self.next_boundary(&line.history, at)? } else { self.previous_boundary(&line.history, at)? };
            if !(first..=last).contains(&c) {
                return None;
            }
            if c == first || self.answer(key, c) != self.answer(key, c - 1) {
                return Some(c);
            }
            at = c;
        }
    }

    pub fn held_column(&self, hour: i32) -> Option<Composition> {
        let breaks = widget_data::model::series::flag::BREAK_BEFORE | widget_data::model::series::flag::BREAK_AFTER;
        let gone = |flag: u8| Summary { flags: flag | breaks, ..Summary::EMPTY };
        let mut span = None;
        let mut col = Vec::with_capacity(self.keys().len());
        for key in self.keys() {
            if self.spec().form != Form::Lines && self.role(key) == Role::Ceiling {
                continue;
            }
            col.push(match self.answer(key, hour)? {
                Answer::Held { first, last, sum, .. } => {
                    span.get_or_insert((first, last));
                    sum
                }
                Answer::At { value, .. } => {
                    let v = value.measured().map_or(0.0, Fixed::plotted);
                    let kind = if matches!(value, Value::Partial { .. }) { widget_data::model::series::flag::PARTIAL } else { widget_data::model::series::flag::EXACT };
                    Summary { first: v, last: v, min: v, max: v, partial_min: v, partial_max: v, flags: widget_data::model::series::flag::VALUE | kind }
                }
                Answer::Listed { .. } => gone(widget_data::model::series::flag::MISSING),
                Answer::Absent { .. } => gone(widget_data::model::series::flag::ABSENT),
                Answer::Dark { .. } => return Some(Composition::Dark),
            });
        }
        let (first, last) = span?;
        composition(&col, self.spec().form == Form::Share, self.known(first, last))
    }

    pub fn shows(&self, key: &RowKey, lo: i32, hi: i32) -> bool {
        let valued = |a: Option<Answer>| matches!(a, Some(Answer::At { .. })) || matches!(a, Some(Answer::Held { sum, .. }) if sum.has_value());
        let lo = lo.max(self.first());
        if valued(self.answer(key, lo)) {
            return true;
        }
        let mut at = lo;
        while let Some(c) = self.change_hour(key, at, true).filter(|c| *c <= hi) {
            if valued(self.answer(key, c)) {
                return true;
            }
            at = c;
        }
        false
    }

    fn next_boundary(&self, h: &History, from: i32) -> Option<i32> {
        let first = self.first();
        if from < first {
            return Some(first);
        }
        let at = self.series.offset(from)?;
        let mut best = h.after(at).map(|p| self.series.hour_of(u64::from(p.at)));
        let mut take = |c: Option<i32>| {
            if let Some(c) = c.filter(|c| *c > from) {
                best = Some(best.map_or(c, |b| b.min(c)));
            }
        };
        let next_band = self.band_index(from).map_or(0, |i| i + 1);
        take(self.band(next_band).map(|(f, _)| f));
        take(self.band_index(from).and_then(|i| self.band(i)).and_then(|(_, l)| l).and_then(|l| l.checked_add(1)));
        let spans = &self.spec.0.partly;
        let i = spans.partition_point(|&(a, _)| a <= from);
        take(spans.get(i).map(|&(a, _)| a));
        take(i.checked_sub(1).and_then(|i| spans.get(i)).and_then(|&(_, z)| z.checked_add(1)));
        if let Some(p) = h.prefix().filter(|p| at < p.end()) {
            take(Some(self.series.hour_of(((at >> p.shift) + 1) << p.shift)));
        }
        best
    }

    fn previous_boundary(&self, h: &History, from: i32) -> Option<i32> {
        let first = self.first();
        if from <= first {
            return None;
        }
        let from = from.min(self.hour().saturating_add(1));
        let back = from - 1;
        let at = self.series.offset(back)?;
        let mut best = Some(first);
        let mut take = |c: Option<i32>| {
            if let Some(c) = c.filter(|c| *c <= back) {
                best = Some(best.map_or(c, |b| b.max(c)));
            }
        };
        take(h.before(at + 1).map(|p| self.series.hour_of(u64::from(p.at))));
        if let Some((f, l)) = self.band_index(back).and_then(|i| self.band(i)) {
            take(Some(f));
            take(l.and_then(|l| l.checked_add(1)));
        }
        let spans = &self.spec.0.partly;
        if let Some(&(a, z)) = spans.partition_point(|&(a, _)| a <= back).checked_sub(1).and_then(|i| spans.get(i)) {
            take(Some(a));
            take(z.checked_add(1));
        }
        if let Some(p) = h.prefix() {
            take(Some(self.series.hour_of(if at < p.end() { at >> p.shift << p.shift } else { p.end() })));
        }
        best
    }

    pub fn first(&self) -> i32 {
        let origin = self.series.origin();
        self.spec.0.first.map_or(origin, |f| f.clamp(origin, self.hour().max(origin)))
    }

    pub fn spec(&self) -> &ChartSpec {
        &self.spec.0
    }

    pub fn name(&self, line: &RowKey) -> Option<&TextValue> {
        let i = self.looks.position(line)?;
        self.looks.cell(i, LOOK_COLS.name).text()
    }

    pub fn paint(&self, line: &RowKey) -> Paint {
        self.looks.position(line).and_then(|i| self.looks.cell(i, LOOK_COLS.paint).paint()).unwrap_or(Paint::Series(0))
    }

    pub fn art(&self, line: &RowKey) -> Option<&Art> {
        let i = self.looks.position(line)?;
        self.looks.cell(i, LOOK_COLS.art).art()
    }

    pub fn stroke(&self, line: &RowKey) -> u8 {
        self.looks.position(line).and_then(|i| self.looks.cell(i, LOOK_COLS.stroke).int()).and_then(|s| u8::try_from(s).ok()).unwrap_or(0)
    }

    pub fn parts_of(&self, line: &RowKey) -> impl Iterator<Item = &RowKey> + '_ {
        let at = self.looks.position(line).map_or(self.looks.len(), |i| i + 1);
        self.looks.rows()[at.min(self.looks.len())..].iter().map(|r| &r.key).take_while(|k| self.role(k) == Role::Part)
    }

    pub fn has_parts(&self) -> bool {
        self.keys().any(|k| self.role(k) == Role::Part)
    }

    pub fn role(&self, line: &RowKey) -> Role {
        self.looks
            .position(line)
            .and_then(|i| self.looks.cell(i, LOOK_COLS.role).int())
            .and_then(|r| usize::try_from(r).ok())
            .and_then(|r| ROLES.get(r).copied())
            .unwrap_or(Role::Primary)
    }

    fn band_index(&self, hour: i32) -> Option<usize> {
        let t = &self.gaps;
        let first = t.column(col::FIRST).unwrap_or_default();
        let starts = |i: usize| t.row_at(i).and_then(|r| r.cells[first].int()).is_some_and(|f| f <= i64::from(hour));
        let (mut lo, mut hi) = (0, t.len());
        while lo < hi {
            let mid = usize::midpoint(lo, hi);
            if starts(mid) { lo = mid + 1 } else { hi = mid }
        }
        lo.checked_sub(1)
    }

    fn band_near(&self, hour: i32) -> Option<&Row> {
        self.gaps.row_at(self.band_index(hour)?)
    }

    fn band(&self, i: usize) -> Option<(i32, Option<i32>)> {
        let t = &self.gaps;
        let r = t.row_at(i)?;
        let first = i32::try_from(r.cells[t.column(col::FIRST)?].int()?).ok()?;
        let last = r.cells[t.column(col::LAST)?].int().and_then(|v| i32::try_from(v).ok());
        Some((first, last))
    }

    pub fn gap_at(&self, hour: i32) -> Option<(i32, Option<i32>, Darkness, Reason)> {
        let t = &self.gaps;
        let at = |k: &str| t.column(k).unwrap_or_default();
        let (first, last, kind, reason) = (at(col::FIRST), at(col::LAST), at(col::KIND), at(col::REASON));
        let r = self.band_near(hour)?;
        let from = i32::try_from(r.cells[first].int()?).ok()?;
        let until = r.cells[last].int().and_then(|v| i32::try_from(v).ok());
        if until.is_some_and(|l| hour > l) {
            return None;
        }
        let why = r.cells[reason].text().and_then(TextValue::text).and_then(|t| Reason::new(t.as_str()).ok())?;
        Some((from, until, Darkness::of(&r.cells[kind])?, why))
    }

    pub fn partly_at(&self, hour: i32) -> Option<(i32, i32)> {
        let spans = &self.spec.0.partly;
        let at = spans.partition_point(|&(a, _)| a <= hour);
        spans.get(at.checked_sub(1)?).copied().filter(|&(_, z)| hour <= z)
    }

    pub fn known(&self, lo: i32, hi: i32) -> bool {
        let dark = self.band_near(hi).is_some_and(|r| {
            let last = self.gaps.column(col::LAST).unwrap_or_default();
            r.cells[last].int().is_none_or(|l| l >= i64::from(lo))
        });
        let spans = &self.spec.0.partly;
        let at = spans.partition_point(|&(a, _)| a <= hi);
        let partly = at.checked_sub(1).and_then(|i| spans.get(i)).is_some_and(|&(_, z)| z >= lo);
        !dark && !partly
    }

    pub fn darkness_over(&self, lo: u64, hi: u64) -> (bool, bool) {
        let s = &self.series;
        let (a, z) = (s.hour_of(lo), s.hour_of(hi.saturating_sub(1).max(lo)).min(self.hour()));
        let Some(mut i) = self.band_index(z) else { return (false, false) };
        let (a, mut covered, mut any) = (i64::from(a), i64::from(z) + 1, false);
        while let Some((first, last)) = self.band(i) {
            let last = last.map_or(i64::MAX, i64::from);
            if last < a {
                break;
            }
            any = true;
            if last.saturating_add(1) < covered {
                break;
            }
            covered = i64::from(first);
            match i.checked_sub(1) {
                Some(earlier) if covered > a => i = earlier,
                _ => break,
            }
        }
        (any, covered <= a)
    }

    fn onset(&self, (lo, hi): (i32, i32), hour: i32) -> (i32, i32) {
        let mut onset = (lo, hi);
        let mut after = |a: i32, z: i32| onset = (onset.0.max(a), onset.1.max(z));
        if let Some(end) = self.band_index(hour).and_then(|i| self.band(i)).and_then(|(_, l)| l).filter(|l| *l < hour) {
            after(end.saturating_add(1), end.saturating_add(1));
        }
        let spans = &self.spec.0.partly;
        if let Some(&(a, z)) = spans.partition_point(|&(a, _)| a <= hour).checked_sub(1).and_then(|i| spans.get(i)).filter(|&&(_, z)| z < hour) {
            after(a.saturating_add(1), z.saturating_add(1));
        }
        let first = self.first();
        let hi = onset.1.clamp(first, hour);
        (onset.0.clamp(first, hi), hi)
    }

    fn listed_in(&self, history: &History) -> (i32, i32) {
        let first = (self.first(), self.first());
        let Some(p) = history.prefix() else { return first };
        let Some(i) = p.sums.iter().rposition(|s| s.flags & (widget_data::model::series::flag::VALUE | widget_data::model::series::flag::MISSING) != 0) else { return first };
        let b = p.first + i as u64;
        let s = &self.series;
        (s.hour_of(b << p.shift).saturating_add(1), s.hour_of((b + 1) << p.shift))
    }

    fn read(&self, history: &History, p: widget_data::model::series::Point, hour: i32) -> Answer {
        let s = &self.series;
        let at = s.hour_of(u64::from(p.at));
        let held = history.prefix().is_some_and(|w| u64::from(p.at) < w.end());
        match s.value(&p.reading) {
            Value::NotApplicable(reason) => Answer::Absent { onset: self.onset(if held { self.listed_in(history) } else { (at, at) }, hour), reason },
            value @ (Value::NotRecorded(_) | Value::Pending(_)) => Answer::Listed { hour: at, value },
            value => Answer::At { hour: at, value },
        }
    }

    pub fn answer(&self, key: &RowKey, hour: i32) -> Option<Answer> {
        let s = &self.series;
        let line = s.line(key)?;
        if hour < self.first() || hour > self.hour() {
            return None;
        }
        if let Some((from, until, kind, why)) = self.gap_at(hour) {
            return Some(Answer::Dark { first: from.max(self.first()), last: until.map_or(self.hour(), |l| l.min(self.hour())), kind, reason: why });
        }
        let at = s.offset(hour)?;
        let partly = self.partly_at(hour);
        if let Some(p) = line.history.prefix().filter(|p| at < p.end()) {
            let b = at >> p.shift;
            let i = usize::try_from(b.checked_sub(p.first)?).ok()?;
            let first = s.hour_of(b << p.shift).max(self.first());
            let last = s.hour_of(((b + 1) << p.shift) - 1).min(self.hour());
            return Some(Answer::Held { first, last, sum: *p.sums.get(i)?, exact: p.extent(i), partly: partly.is_some() });
        }
        let point = line.history.at(at);
        if let Some((a, z)) = partly {
            let exact = match point.map(|p| p.reading) {
                Some(widget_data::model::Reading::Value { units, scale, .. }) => Fixed::new(units, scale).ok().map(|f| (f, f)),
                _ => None,
            };
            let sum = Summary::held(point.as_ref().map(|p| &p.reading));
            return Some(Answer::Held { first: a.max(self.first()), last: z.min(self.hour()), sum, exact, partly: true });
        }
        Some(match point {
            Some(p) => self.read(&line.history, p, hour),
            None => Answer::Absent { onset: self.onset(self.listed_in(&line.history), hour), reason: Reason::new(NOT_LISTED).expect("a fixed reason") },
        })
    }

    pub fn summarised(&self, hour: i32) -> bool {
        if hour < self.first() || hour > self.hour() || self.spec.0.months.is_some() || self.gap_at(hour).is_some() {
            return false;
        }
        let Some(at) = self.series.offset(hour) else { return false };
        self.partly_at(hour).is_some() || self.series.lines().iter().any(|line| line.history.prefix().is_some_and(|p| at < p.end()))
    }

    pub fn coverage_extends(&self, earlier: &TimeChartModel) -> bool {
        let (a, b) = (&earlier.gaps, &self.gaps);
        let (Some(last), Some(first)) = (a.column(col::LAST), b.column(col::FIRST)) else { return false };
        if b.len() < a.len() || self.spec.0.partly != earlier.spec.0.partly {
            return false;
        }
        let forward = |c: &Cell| c.int().is_some_and(|l| l >= i64::from(earlier.hour()));
        let kept = a.rows().zip(b.rows()).enumerate().all(|(i, (x, y))| x == y || (i + 1 == a.len() && x.key == y.key && x.cells[last] == Cell::Empty && forward(&y.cells[last]) && x.cells.iter().zip(&y.cells).enumerate().all(|(c, (p, q))| c == last || p == q)));
        kept && b.rows().skip(a.len()).all(|r| r.cells[first].int().is_some_and(|f| f > i64::from(earlier.hour())))
    }

    pub fn open_gap(&self) -> Option<GapSpan> {
        open_gap_in(&self.gaps)
    }

    pub fn gap_spans(&self) -> Vec<GapSpan> {
        self.gaps.rows().filter_map(|r| gap_span_in(&self.gaps, r)).collect()
    }

    pub fn gap(&self, key: &RowKey) -> Option<GapSpan> {
        gap_span_in(&self.gaps, self.gaps.row(key)?)
    }

    pub fn open_marker_gap(&self) -> Option<GapSpan> {
        open_gap_in(&self.marker_gaps)
    }

    pub fn marker_gap_spans(&self) -> Vec<GapSpan> {
        self.marker_gaps.rows().filter_map(|r| gap_span_in(&self.marker_gaps, r)).collect()
    }

    pub fn marker_gap(&self, key: &RowKey) -> Option<GapSpan> {
        gap_span_in(&self.marker_gaps, self.marker_gaps.row(key)?)
    }

    pub fn marker_hours(&self) -> Vec<Marker> {
        let t = &self.markers;
        let h = t.column(col::HOUR).unwrap_or_default();
        t.rows().enumerate().filter_map(|(row, r)| Some(Marker { row, hour: i32::try_from(r.cells[h].int()?).ok()? })).collect()
    }

    pub fn step(&self, hour: i32) -> Result<ChartStep<'_>, BuildError> {
        Ok(ChartStep {
            model: self,
            hour,
            series: self.series.step(hour).map_err(BuildError::Series)?,
            facts: self.facts.step(hour).map_err(BuildError::Series)?,
            fact_specs: self.spec.0.facts.clone(),
            fact_readings: Vec::new(),
            readings: Vec::new(),
            gaps: LogDelta::default(),
            marker_gaps: LogDelta::default(),
            markers: LogDelta::default(),
            error: None,
        })
    }

    pub fn memory(&self) -> usize {
        self.series.memory() + self.facts.memory()
    }

    pub fn fact_at(&self, line: &str, hour: i32) -> Vec<(&FactSpec, Value)> {
        if self.spec.0.facts.is_empty() || self.gap_at(hour).is_some() || self.partly_at(hour).is_some() {
            return Vec::new();
        }
        self.spec
            .0
            .facts
            .iter()
            .enumerate()
            .filter_map(|(k, spec)| {
                #[cfg(any(test, feature = "test-support"))]
                FACT_READS.with(|c| c.set(c.get() + 1));
                self.facts.value_at(&fact_key(line, k), hour).map(|(_, v)| (spec, v)).filter(|(_, v)| !matches!(v, Value::NotApplicable(_)))
            })
            .collect()
    }
}

fn open_gap_in(t: &Log) -> Option<GapSpan> {
    let r = t.rows().next_back()?;
    let at = |k: &str| t.column(k).unwrap_or_default();
    if !matches!(r.cells[at(col::LAST)], Cell::Empty) {
        return None;
    }
    let first = i32::try_from(r.cells[at(col::FIRST)].int()?).ok()?;
    let kind = Darkness::of(&r.cells[at(col::KIND)])?;
    let reason = r.cells[at(col::REASON)].text().and_then(TextValue::text).map_or_else(String::new, |t| t.as_str().to_owned());
    Some(GapSpan { key: r.key.clone(), first, last: None, kind, reason })
}

fn gap_span_in(t: &Log, r: &Row) -> Option<GapSpan> {
    let at = |k: &str| t.column(k).unwrap_or_default();
    let (first, last, kind, reason) = (at(col::FIRST), at(col::LAST), at(col::KIND), at(col::REASON));
    let first = i32::try_from(r.cells[first].int()?).ok()?;
    let last = r.cells[last].int().and_then(|v| i32::try_from(v).ok());
    let kind = Darkness::of(&r.cells[kind])?;
    let reason = r.cells[reason].text().and_then(TextValue::text).map_or_else(String::new, |t| t.as_str().to_owned());
    Some(GapSpan { key: r.key.clone(), first, last, kind, reason })
}

impl Model for TimeChartModel {
    type Delta = TimeChartDelta;

    fn diff(&self, next: &Self) -> TimeChartDelta {
        TimeChartDelta {
            spec: self.spec.diff(&next.spec),
            looks: self.looks.diff(&next.looks),
            series: self.series.diff(&next.series),
            markers: self.markers.diff(&next.markers),
            gaps: self.gaps.diff(&next.gaps),
            marker_gaps: self.marker_gaps.diff(&next.marker_gaps),
            facts: self.facts.diff(&next.facts),
        }
    }

    fn check(&self) -> Result<(), widget_data::model::Refusal> {
        months_fit(self.spec(), self.markers.len()).map_err(BuildError::refusal)?;
        invariants(&self.looks, &self.markers, &self.gaps, &self.marker_gaps, &self.series, &self.spec().format, true, &[]).map_err(BuildError::refusal)?;
        facts_fit(&self.series, &self.facts, &self.spec().facts).map_err(BuildError::refusal)?;
        held_hours(&self.series, &self.spec().partly).map_err(BuildError::refusal)
    }

    fn admits(&self, d: &TimeChartDelta) -> Result<(), widget_data::model::Refusal> {
        let refuse = |e: DeltaError| widget_data::model::Refusal::new(e.to_string());
        let reset = d.series.reset.is_some() || d.looks.reset.is_some() || d.markers.reset.is_some() || d.gaps.reset.is_some() || d.marker_gaps.reset.is_some() || d.facts.reset.is_some();
        let bands = if reset { Err(None) } else { stepped_bands_in(&self.gaps, self.hour(), &d.gaps, true) };
        let bands = match bands {
            Ok(bands) => bands,
            Err(Some(e)) => return Err(e.refusal()),
            Err(None) => {
                counted(0, 1);
                let mut next = self.clone();
                next.change(d).map_err(refuse)?;
                return next.check();
            }
        };
        if !d.marker_gaps.is_empty() {
            match stepped_bands_in(&self.marker_gaps, self.hour(), &d.marker_gaps, false) {
                Ok(_) => {}
                Err(Some(e)) => return Err(e.refusal()),
                Err(None) => {
                    counted(0, 1);
                    let mut next = self.clone();
                    next.change(d).map_err(refuse)?;
                    return next.check();
                }
            }
        }
        self.looks.check(&d.looks).map_err(refuse)?;
        self.markers.check(&d.markers).map_err(refuse)?;
        self.marker_gaps.check(&d.marker_gaps).map_err(refuse)?;
        months_fit(d.spec.as_ref().unwrap_or(self.spec()), self.markers.len() + d.markers.appended.len()).map_err(BuildError::refusal)?;
        let labels = d.spec.as_ref().map_or(self.spec().facts.len(), |s| s.facts.len());
        let fact_keys = d.facts.appended.iter().map(|(k, _)| k).chain(d.facts.replaced.iter().map(|(k, _, _)| k));
        if d.facts.hour != d.series.hour || fact_keys.into_iter().any(|k| !fact_known(k, labels)) {
            return Err(BuildError::Schema("facts").refusal());
        }
        if d.looks.inserted.iter().any(|r| r.cells.len() != LOOK_KEYS.len()) {
            return Err(BuildError::Schema("looks").refusal());
        }
        if d.markers.appended.iter().any(|r| r.cells.len() != MARKER_KEYS.len() || r.cells[0].int().is_none()) {
            return Err(BuildError::Schema("markers").refusal());
        }
        let format = d.spec.as_ref().map_or(&self.spec().format, |s| &s.format);
        if d.spec.as_ref().is_some_and(|s| s.partly != self.spec().partly || !s.facts.starts_with(&self.spec().facts)) {
            counted(0, 1);
            let mut next = self.clone();
            next.change(d).map_err(refuse)?;
            return next.check();
        }
        if *format == Format::Share && self.spec().format != Format::Share {
            shares(&self.series, &[], true).map_err(BuildError::refusal)?;
        }
        let pending: Vec<(RowKey, i32, Value)> = d.series.appended.iter().map(|(k, pts)| (k, pts)).chain(d.series.replaced.iter().map(|(k, _, pts)| (k, pts))).flat_map(|(k, pts)| pts.iter().filter_map(move |(h, r)| Some((k.clone(), *h, added(r)?)))).collect();
        if *format == Format::Share {
            shares(&self.series, &pending, false).map_err(BuildError::refusal)?;
        }
        outside(&bands, &pending).map_err(BuildError::refusal)?;
        hourly_in_held(&self.spec().partly, &pending).map_err(BuildError::refusal)
    }

    fn change(&mut self, d: &TimeChartDelta) -> Result<(), DeltaError> {
        self.looks.check(&d.looks)?;
        self.markers.check(&d.markers)?;
        self.gaps.check(&d.gaps)?;
        self.marker_gaps.check(&d.marker_gaps)?;
        self.series.change(&d.series)?;
        self.facts.change(&d.facts)?;
        self.spec.change(&d.spec)?;
        self.looks.change(&d.looks)?;
        self.markers.change(&d.markers)?;
        self.gaps.change(&d.gaps)?;
        self.marker_gaps.change(&d.marker_gaps)
    }
}

pub const MONTH_FORM: &str = "month bars stack their lines, so a month chart is a stacked chart";
pub const MONTH_MARKERS: &str = "month bars carry no markers";

fn months_fit(spec: &ChartSpec, markers: usize) -> Result<(), BuildError> {
    match spec.months {
        Some(_) if spec.form != Form::Stacked => Err(BuildError::Months(MONTH_FORM)),
        Some(_) if markers > 0 => Err(BuildError::Months(MONTH_MARKERS)),
        _ => Ok(()),
    }
}

fn fact_known(key: &RowKey, labels: usize) -> bool {
    key.as_str().rsplit_once(FACT_KEY).and_then(|(_, k)| k.parse::<usize>().ok()).is_some_and(|k| k < labels)
}

fn facts_fit(series: &Series, facts: &Series, specs: &[FactSpec]) -> Result<(), BuildError> {
    if facts.origin() != series.origin() || facts.hour() != series.hour() {
        return Err(BuildError::Schema("facts"));
    }
    match facts.lines().iter().find(|l| !fact_known(&l.key, specs.len())) {
        Some(_) => Err(BuildError::Schema("facts")),
        None => Ok(()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    DuplicateKey(RowKey),
    BlankText,
    ReadingInGap { key: RowKey, hour: i32 },
    TwoReadingsAtOneHour { key: RowKey, hour: i32 },
    MarkerOutsideStep { key: RowKey, hour: i32 },
    HourlyInHeld { key: RowKey, hour: i32 },
    BeforeStep { hour: i32, shown: i32 },
    GapEndsBeforeStart { first: i32, last: i32 },
    OutsideShare { key: RowKey, hour: i32 },
    Schema(&'static str),
    Months(&'static str),
    Series(SeriesError),
    Refused(widget_data::model::Refusal),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::DuplicateKey(k) => write!(f, "two chart rows share the key {k:?}"),
            BuildError::BlankText => f.write_str("a chart title, marker or reason is blank"),
            BuildError::ReadingInGap { key, hour } => write!(f, "series {key:?} has a reading at hour {hour}, inside a recording gap"),
            BuildError::TwoReadingsAtOneHour { key, hour } => write!(f, "series {key:?} has two readings at hour {hour}"),
            BuildError::MarkerOutsideStep { key, hour } => write!(f, "marker {key:?} at hour {hour} is outside the hours this step covers"),
            BuildError::BeforeStep { hour, shown } => write!(f, "a step changes hour {hour}, which the chart already showed through hour {shown}; a step only adds later hours, so the chart is projected anew"),
            BuildError::HourlyInHeld { key, hour } => write!(f, "series {key:?} has a reading at hour {hour}, inside hours the chart holds as one partly recorded summary; such hours hold no hourly reading"),
            BuildError::GapEndsBeforeStart { first, last } => write!(f, "a recording gap starting at hour {first} ends before it, at hour {last}"),
            BuildError::OutsideShare { key, hour } => write!(f, "series {key:?} has a reading at hour {hour} that a share cannot show: a share lies between zero and one"),
            BuildError::Schema(what) => write!(f, "the chart's {what} do not have the chart's columns"),
            BuildError::Months(why) => f.write_str(why),
            BuildError::Series(e) => e.fmt(f),
            BuildError::Refused(r) => write!(f, "{r}"),
        }
    }
}

impl std::error::Error for BuildError {}

impl BuildError {
    fn refusal(self) -> widget_data::model::Refusal {
        if let BuildError::Refused(r) = self {
            return r;
        }
        let key = match &self {
            BuildError::DuplicateKey(k) | BuildError::ReadingInGap { key: k, .. } | BuildError::TwoReadingsAtOneHour { key: k, .. } | BuildError::MarkerOutsideStep { key: k, .. } | BuildError::HourlyInHeld { key: k, .. } | BuildError::OutsideShare { key: k, .. } => Some(k.clone()),
            BuildError::BlankText | BuildError::GapEndsBeforeStart { .. } | BuildError::BeforeStep { .. } | BuildError::Schema(_) | BuildError::Months(_) | BuildError::Series(_) | BuildError::Refused(_) => None,
        };
        let refusal = widget_data::model::Refusal::new(self.to_string());
        match key {
            Some(k) => refusal.row(k),
            None => refusal,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static VALIDATION: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

fn counted(bands: u64, clones: u64) {
    #[cfg(any(test, feature = "test-support"))]
    VALIDATION.with(|v| {
        let (b, c) = v.get();
        v.set((b + bands, c + clones));
    });
    #[cfg(not(test))]
    let _ = (bands, clones);
}

fn added(r: &widget_data::model::Reading) -> Option<Value> {
    match *r {
        widget_data::model::Reading::Value { units, scale, .. } => Fixed::new(units, scale).ok().map(Value::known),
        widget_data::model::Reading::Gap { .. } => Some(Value::NotRecorded(Reason::new(GAP_READING).ok()?)),
    }
}

const GAP_READING: &str = "The delta adds a missing reading.";

fn shareable(v: &Value) -> bool {
    v.measured().is_none_or(|m| !m.is_negative() && m <= Fixed::integer(1))
}

fn shares(series: &Series, pending: &[(RowKey, i32, Value)], whole: bool) -> Result<(), BuildError> {
    if let Some((key, hour, _)) = pending.iter().find(|p| !shareable(&p.2)) {
        return Err(BuildError::OutsideShare { key: key.clone(), hour: *hour });
    }
    for line in series.lines().iter().filter(|_| whole) {
        let h = &line.history;
        let all = h.range(0, series.covered(), 0);
        if !all.has_value() || (all.drawn_min() >= 0.0 && all.drawn_max() < 1.0) {
            continue;
        }
        let mut at = h.at(0).or_else(|| h.after(0));
        while let Some(p) = at {
            if !shareable(&series.value(&p.reading)) {
                return Err(BuildError::OutsideShare { key: line.key.clone(), hour: series.hour_of(u64::from(p.at)) });
            }
            at = h.after(u64::from(p.at));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Who {
    pub name: TextValue,
    pub paint: Paint,
    pub art: Option<Art>,
    pub role: Role,
    pub stroke: u8,
}

pub const NO_NAME: &str = "The recording holds no name for this series.";

pub fn dash(stroke: u8, style: &scene_style::TimeChartStyle) -> Option<(f32, f32)> {
    (stroke > 0).then(|| (style.reuse_dash * f32::from(stroke), style.reuse_gap))
}

impl Who {
    pub fn new(name: TextValue, paint: Paint) -> Self {
        Self { name, paint, art: None, role: Role::Primary, stroke: 0 }
    }

    pub fn named(name: &str, paint: Paint) -> Self {
        Self::new(TextValue::from_option(Some(name), Reason::new(NO_NAME).expect("fixed reason")), paint)
    }

    pub fn art(self, art: Art) -> Self {
        Self { art: Some(art), ..self }
    }

    pub fn role(self, role: Role) -> Self {
        Self { role, ..self }
    }

    pub fn stroke(self, stroke: u8) -> Self {
        Self { stroke, ..self }
    }
}

const LOOK_KEYS: &[&str] = &[col::NAME, col::PAINT, col::ART, col::ROLE, col::STROKE];
const MARKER_KEYS: &[&str] = &[col::HOUR, col::TITLE, col::DETAIL, col::ART, col::PAINT];
const GAP_KEYS: &[&str] = &[col::FIRST, col::LAST, col::KIND, col::REASON];

fn same_columns(have: &[Column], want: &[&str]) -> bool {
    have.len() == want.len() && have.iter().zip(want).all(|(a, b)| &*a.key == *b)
}

type Band = (i32, Option<i32>);

fn band_cells(gaps: &Log, r: &Row) -> Result<Band, BuildError> {
    let hour_of = |c: &Cell| c.int().and_then(|v| i32::try_from(v).ok());
    let (fc, lc, kc) = (gaps.column(col::FIRST).unwrap_or_default(), gaps.column(col::LAST).unwrap_or(1), gaps.column(col::KIND).unwrap_or_default());
    if r.cells.len() != GAP_KEYS.len() || Darkness::of(&r.cells[kc]).is_none() || r.cells.get(gaps.column(col::REASON).unwrap_or_default()).and_then(Cell::text).is_none() {
        return Err(BuildError::Schema("gaps"));
    }
    let first = hour_of(&r.cells[fc]).ok_or(BuildError::Schema("gaps"))?;
    let last = match &r.cells[lc] {
        Cell::Empty => None,
        c => Some(hour_of(c).ok_or(BuildError::Schema("gaps"))?),
    };
    if let Some(last) = last
        && last < first
    {
        return Err(BuildError::GapEndsBeforeStart { first, last });
    }
    Ok((first, last))
}

fn ordered(earlier: Option<Band>, next: Band) -> Result<(), BuildError> {
    match earlier {
        Some((_, None)) => Err(BuildError::Schema("gaps")),
        Some((_, Some(last))) if next.0 <= last => Err(BuildError::Schema("gaps")),
        _ => Ok(()),
    }
}

fn outside(bands: &[Band], pending: &[(RowKey, i32, Value)]) -> Result<(), BuildError> {
    for (key, h, _) in pending.iter().filter(|p| p.2.measured().is_some()) {
        let at = bands.partition_point(|b| b.0 <= *h);
        if at.checked_sub(1).and_then(|i| bands.get(i)).is_some_and(|b| b.1.is_none_or(|l| *h <= l)) {
            return Err(BuildError::ReadingInGap { key: key.clone(), hour: *h });
        }
    }
    Ok(())
}

fn hourly_in_held(partly: &[(i32, i32)], pending: &[(RowKey, i32, Value)]) -> Result<(), BuildError> {
    for (key, h, _) in pending {
        let at = partly.partition_point(|s| s.0 <= *h);
        if at.checked_sub(1).and_then(|i| partly.get(i)).is_some_and(|s| *h <= s.1) {
            return Err(BuildError::HourlyInHeld { key: key.clone(), hour: *h });
        }
    }
    Ok(())
}

fn held_hours(series: &Series, partly: &[(i32, i32)]) -> Result<(), BuildError> {
    for &(a, z) in partly {
        let (Some(lo), Some(hi)) = (series.offset(a), series.offset(z.min(series.hour()))) else { continue };
        for line in series.lines() {
            let h = &line.history;
            let from = lo.max(h.prefix().map_or(0, |p| p.end()));
            if let Some(p) = h.at(from).filter(|p| u64::from(p.at) == from).or_else(|| h.after(from)).filter(|p| u64::from(p.at) <= hi) {
                return Err(BuildError::HourlyInHeld { key: line.key.clone(), hour: series.hour_of(u64::from(p.at)) });
            }
        }
    }
    Ok(())
}

fn stepped_bands_in(gaps: &Log, base: i32, d: &LogDelta, track: bool) -> Result<Vec<Band>, Option<BuildError>> {
    let last_col = gaps.column(col::LAST).and_then(|c| u32::try_from(c).ok()).ok_or(None)?;
    let tail_row = gaps.rows().next_back();
    let tail_band = tail_row.and_then(|r| band_cells(gaps, r).ok());
    let open = tail_row.zip(tail_band).filter(|(_, b)| b.1.is_none()).map(|(r, b)| (r.key.clone(), b));
    if track {
        counted(u64::from(open.is_some()), 0);
    }
    let mut bands: Vec<Band> = Vec::new();
    let mut tail: Option<Band> = tail_band;
    if let Some((key, (first, _))) = &open {
        let mut last = None;
        for (k, c, cell) in &d.cells {
            if k != key || *c != last_col {
                return Err(None);
            }
            last = Some(cell.int().and_then(|v| i32::try_from(v).ok()).ok_or(Some(BuildError::Schema("gaps")))?);
        }
        if let Some(l) = last.filter(|l| l < first) {
            return Err(Some(BuildError::GapEndsBeforeStart { first: *first, last: l }));
        }
        if last.is_some_and(|l| l < base) {
            return Err(None);
        }
        let band = (*first, last);
        bands.push(band);
        tail = Some(band);
    } else if !d.cells.is_empty() {
        return Err(None);
    }
    for r in &d.appended {
        if track {
            counted(1, 0);
        }
        let band = band_cells(gaps, r).map_err(Some)?;
        if band.0 <= base {
            return Err(None);
        }
        ordered(tail, band).map_err(Some)?;
        bands.push(band);
        tail = Some(band);
    }
    Ok(bands)
}

#[expect(clippy::too_many_arguments, reason = "validating a time chart model inspects every table and log alongside the pending readings")]
pub fn invariants(looks: &Table, markers: &Log, gaps: &Log, marker_gaps: &Log, series: &Series, format: &Format, whole: bool, pending: &[(RowKey, i32, Value)]) -> Result<(), BuildError> {
    if !same_columns(looks.columns(), LOOK_KEYS) || looks.rows().iter().any(|r| r.cells.len() != LOOK_KEYS.len()) {
        return Err(BuildError::Schema("looks"));
    }
    if !same_columns(markers.columns(), MARKER_KEYS) || markers.rows().any(|r| r.cells.len() != MARKER_KEYS.len() || r.cells[0].int().is_none()) {
        return Err(BuildError::Schema("markers"));
    }
    if !same_columns(gaps.columns(), GAP_KEYS) {
        return Err(BuildError::Schema("gaps"));
    }
    if !same_columns(marker_gaps.columns(), GAP_KEYS) {
        return Err(BuildError::Schema("marker_gaps"));
    }
    if *format == Format::Share {
        shares(series, pending, whole)?;
    }
    let mut bands: Vec<Band> = Vec::with_capacity(gaps.len());
    for r in gaps.rows() {
        counted(1, 0);
        let band = band_cells(gaps, r)?;
        ordered(bands.last().copied(), band)?;
        bands.push(band);
    }
    let mut mgaps: Vec<Band> = Vec::with_capacity(marker_gaps.len());
    for r in marker_gaps.rows() {
        let band = band_cells(marker_gaps, r)?;
        ordered(mgaps.last().copied(), band)?;
        mgaps.push(band);
    }
    if whole {
        held_outside(series, &bands)?;
    }
    outside(&bands, pending)
}

fn held_outside(series: &Series, bands: &[Band]) -> Result<(), BuildError> {
    let offset = |h: i32| series.offset(h).and_then(|o| u32::try_from(o).ok());
    for &(first, last) in bands {
        let (Some(f), Some(end)) = (offset(first), offset(last.unwrap_or(series.hour()).min(series.hour()))) else { continue };
        for line in series.lines() {
            let h = &line.history;
            let mut at = h.at(u64::from(f)).filter(|p| p.at == f).or_else(|| h.after(u64::from(f)));
            while let Some(p) = at.filter(|p| p.at <= end) {
                if p.reading.is_value() {
                    return Err(BuildError::ReadingInGap { key: line.key.clone(), hour: series.hour_of(u64::from(p.at)) });
                }
                at = h.after(u64::from(p.at));
            }
        }
    }
    Ok(())
}

fn text_cell(text: &str) -> Result<Cell, BuildError> {
    Text::new(text).map(|t| Cell::Text(TextValue::Known(t))).map_err(|_| BuildError::BlankText)
}

fn gap_key(first: i32) -> RowKey {
    RowKey::new(format!("gap:{first}"))
}

fn marker_gap_key(first: i32) -> RowKey {
    RowKey::new(format!("mgap:{first}"))
}

fn role_index(role: Role) -> i64 {
    ROLES.iter().position(|r| *r == role).and_then(|i| i64::try_from(i).ok()).unwrap_or_default()
}

type Window = (u32, i32, Vec<widget_data::model::series::Summary>, Option<widget_data::model::series::Exact>, Option<(i32, Value)>);

fn fact_index(specs: &mut Vec<FactSpec>, label: &str, format: Format) -> usize {
    specs.iter().position(|s| &*s.label == label).unwrap_or_else(|| {
        specs.push(FactSpec { label: label.into(), format });
        specs.len() - 1
    })
}

pub struct TimeChartBuilder {
    spec: ChartSpec,
    origin: i32,
    hour: i32,
    looks: Table,
    lines: Vec<(RowKey, Vec<(i32, Value)>)>,
    windows: std::collections::HashMap<usize, Window>,
    markers: Log,
    gaps: Vec<(i32, Option<i32>, Darkness, Reason)>,
    marker_gaps: Vec<(i32, Option<i32>, Darkness, Reason)>,
    facts: Vec<(RowKey, Vec<(i32, Value)>)>,
    error: Option<BuildError>,
}

pub struct LineMut<'a> {
    b: &'a mut TimeChartBuilder,
    line: Option<usize>,
}

impl LineMut<'_> {
    pub fn reading(self, hour: i32, value: Value) -> Self {
        if let Some(i) = self.line {
            self.b.lines[i].1.push((hour, value));
        }
        self
    }

    pub fn readings(self, readings: impl IntoIterator<Item = (i32, Value)>) -> Self {
        if let Some(i) = self.line {
            self.b.lines[i].1.extend(readings);
        }
        self
    }

    pub fn window(self, shift: u32, first: i32, sums: Vec<widget_data::model::series::Summary>, exact: Option<widget_data::model::series::Exact>, enter: Option<(i32, Value)>) -> Self {
        if let Some(i) = self.line {
            self.b.windows.insert(i, (shift, first, sums, exact, enter));
        }
        self
    }

    pub fn fact(self, label: &str, format: Format, readings: impl IntoIterator<Item = (i32, Value)>) -> Self {
        if let Some(i) = self.line {
            let line = self.b.lines[i].0.clone();
            self.b.add_fact(line.as_str(), label, format, readings);
        }
        self
    }
}

pub struct MarkerMut<'a> {
    b: &'a mut TimeChartBuilder,
    row: Option<usize>,
}

impl MarkerMut<'_> {
    fn set(self, column: &str, cell: Cell) -> Self {
        let key = self.row.and_then(|r| self.b.markers.row_at(r)).map(|row| row.key.clone());
        if let (Some(key), Some(c)) = (key, self.b.markers.column(column)) {
            self.b.markers.update(&key, c, cell);
        }
        self
    }

    pub fn detail(self, detail: &str) -> Self {
        match text_cell(detail) {
            Ok(c) => self.set(col::DETAIL, c),
            Err(e) => {
                self.b.fail(e);
                self
            }
        }
    }

    pub fn detail_value(self, detail: TextValue) -> Self {
        self.set(col::DETAIL, Cell::Text(detail))
    }

    pub fn art(self, art: Art) -> Self {
        self.set(col::ART, Cell::Art(art))
    }

    pub fn paint(self, paint: Paint) -> Self {
        self.set(col::PAINT, Cell::Paint(paint))
    }
}

impl TimeChartBuilder {
    fn with(form: Form, origin: i32, hour: i32, measure: &str, format: Format) -> Self {
        Self {
            spec: ChartSpec {
                form,
                interpolation: Interpolation::Linear,
                measure: measure.into(),
                format,
                unit: None,
                span: Span::All,
                axis: AxisRule::default(),
                end_labels: true,
                log: false,
                legend: false,
                area: false,
                split: false,
                followed: None,
                emphasis: true,
                first: None,
                partly: Vec::new(),
                empty: None,
                bands: Vec::new(),
                thresholds: Vec::new(),
                facts: Vec::new(),
                months: None,
                detail: None,
                subject: None,
                ruled: false,
                soft: false,
                placed: widget_data::legend_at::LegendAt::Top,
                hidden: Vec::new(),
                moved: None,
            },
            origin,
            hour,
            looks: Table::new(look_columns()),
            lines: Vec::new(),
            windows: std::collections::HashMap::new(),
            markers: Log::new(marker_columns()),
            gaps: Vec::new(),
            marker_gaps: Vec::new(),
            facts: Vec::new(),
            error: None,
        }
    }

    fn add_fact(&mut self, line: &str, label: &str, format: Format, readings: impl IntoIterator<Item = (i32, Value)>) {
        let k = fact_index(&mut self.spec.facts, label, format);
        let key = fact_key(line, k);
        match self.facts.iter_mut().find(|(f, _)| *f == key) {
            Some((_, have)) => have.extend(readings),
            None => self.facts.push((key, readings.into_iter().collect())),
        }
    }

    pub fn fact(&mut self, label: &str, format: Format, readings: impl IntoIterator<Item = (i32, Value)>) -> &mut Self {
        self.add_fact("", label, format, readings);
        self
    }

    pub fn line_fact(&mut self, line: &str, label: &str, format: Format, readings: impl IntoIterator<Item = (i32, Value)>) -> &mut Self {
        self.add_fact(line, label, format, readings);
        self
    }

    pub fn lines(origin: i32, hour: i32, measure: &str, format: Format) -> Self {
        Self::with(Form::Lines, origin, hour, measure, format)
    }

    pub fn stacked(origin: i32, hour: i32, measure: &str, format: Format) -> Self {
        Self::with(Form::Stacked, origin, hour, measure, format)
    }

    pub fn share(origin: i32, hour: i32, measure: &str, format: Format) -> Self {
        let mut b = Self::with(Form::Share, origin, hour, measure, format);
        b.spec.axis.full = Some(Fixed::integer(1));
        b
    }

    fn fail(&mut self, e: BuildError) {
        self.error.get_or_insert(e);
    }

    pub fn step(&mut self) -> &mut Self {
        self.spec.interpolation = Interpolation::Step;
        self
    }

    pub fn months(&mut self, fold: bool) -> &mut Self {
        self.spec.months = Some(Months { fold, yearly: false, quiet: None });
        self.spec.interpolation = Interpolation::Step;
        self.spec.end_labels = false;
        self.spec.legend = true;
        self
    }

    pub fn quiet_months(&mut self, first: i32, last: i32) -> &mut Self {
        if let Some(m) = &mut self.spec.months {
            m.quiet = (first <= last).then_some((first, last));
        }
        self
    }

    pub fn by_year(&mut self, on: bool) -> &mut Self {
        if let Some(m) = &mut self.spec.months {
            m.yearly = on;
        }
        self
    }

    pub fn window(&mut self, span: Span) -> &mut Self {
        self.spec.span = span;
        self
    }

    pub fn trailing_days(&mut self, days: u32) -> &mut Self {
        self.window(Span::Trailing { hours: days.saturating_mul(game_base::calendar::HOURS_PER_DAY.unsigned_abs()) })
    }

    pub fn unit(&mut self, unit: &str) -> &mut Self {
        self.spec.unit = Some(unit.into());
        self
    }

    pub fn empty(&mut self, message: &str) -> &mut Self {
        self.spec.empty = Some(widget_data::body::Empty::new(message));
        self
    }

    pub fn empty_because(&mut self, message: &str, why: &str) -> &mut Self {
        self.spec.empty = Some(widget_data::body::Empty::because(message, why));
        self
    }

    pub fn empty_state(&mut self, empty: widget_data::body::Empty) -> &mut Self {
        self.spec.empty = Some(empty);
        self
    }

    pub fn min(&mut self, min: Fixed) -> &mut Self {
        self.spec.axis.min = Some(min);
        self
    }

    pub fn max(&mut self, max: Fixed) -> &mut Self {
        self.spec.axis.max = Some(max);
        self
    }

    pub fn full(&mut self, full: Fixed) -> &mut Self {
        self.spec.axis.full = Some(full);
        self
    }

    pub fn end_labels(&mut self, on: bool) -> &mut Self {
        self.spec.end_labels = on;
        self
    }

    pub fn log(&mut self, on: bool) -> &mut Self {
        self.spec.log = on;
        self
    }

    pub fn placed(&mut self, at: widget_data::legend_at::LegendAt) -> &mut Self {
        self.spec.placed = at;
        self
    }

    pub fn hidden(&mut self, ids: &[Arc<str>]) -> &mut Self {
        self.spec.hidden = ids.to_vec();
        self
    }

    pub fn legend(&mut self, on: bool) -> &mut Self {
        self.spec.legend = on;
        self
    }

    pub fn area(&mut self) -> &mut Self {
        self.spec.area = true;
        self
    }

    pub fn subject(&mut self, subject: &str) -> &mut Self {
        self.spec.subject = Some(subject.into());
        self
    }

    pub fn ruled(&mut self) -> &mut Self {
        self.spec.ruled = true;
        self
    }

    pub fn soft(&mut self) -> &mut Self {
        self.spec.soft = true;
        self
    }

    pub fn split(&mut self, on: bool) -> &mut Self {
        self.spec.split = on;
        self
    }

    pub fn follow(&mut self, key: &str) -> &mut Self {
        self.spec.followed = Some(RowKey::from(key));
        self
    }

    pub fn emphasis(&mut self, on: bool) -> &mut Self {
        self.spec.emphasis = on;
        self
    }

    pub fn first(&mut self, hour: i32) -> &mut Self {
        self.spec.first = Some(hour);
        self
    }

    pub fn partly(&mut self, first: i32, last: i32) -> &mut Self {
        self.spec.partly.push((first, last));
        self
    }

    pub fn band(&mut self, band: RangeBand) -> &mut Self {
        self.spec.bands.push(band);
        self
    }

    pub fn threshold(&mut self, threshold: Threshold) -> &mut Self {
        self.spec.thresholds.push(threshold);
        self
    }

    pub fn line(&mut self, key: &str, who: Who) -> LineMut<'_> {
        let cells = vec![Cell::Text(who.name), Cell::Paint(who.paint), who.art.map_or(Cell::Empty, Cell::Art), Cell::Int(role_index(who.role)), Cell::Int(i64::from(who.stroke))];
        let line = match self.looks.push(RowKey::from(key), cells) {
            Ok(_) => {
                self.lines.push((RowKey::from(key), Vec::new()));
                Some(self.lines.len() - 1)
            }
            Err(_) => {
                self.fail(BuildError::DuplicateKey(RowKey::from(key)));
                None
            }
        };
        LineMut { b: self, line }
    }

    pub fn gap(&mut self, first: i32, last: Option<i32>, kind: Darkness, reason: &str) -> &mut Self {
        match Reason::new(reason) {
            Ok(r) => self.gaps.push((first, last, kind, r)),
            Err(_) => self.fail(BuildError::BlankText),
        }
        self
    }

    pub fn marker_gap(&mut self, first: i32, last: Option<i32>, kind: Darkness, reason: &str) -> &mut Self {
        match Reason::new(reason) {
            Ok(r) => self.marker_gaps.push((first, last, kind, r)),
            Err(_) => self.fail(BuildError::BlankText),
        }
        self
    }

    pub fn marker(&mut self, key: &str, hour: i32, title: &str) -> MarkerMut<'_> {
        let row = match text_cell(title) {
            Ok(t) => match self.markers.append(RowKey::from(key), vec![Cell::Int(i64::from(hour)), t, Cell::Empty, Cell::Empty, Cell::Empty]) {
                Ok(r) => Some(r),
                Err(_) => {
                    self.fail(BuildError::DuplicateKey(RowKey::from(key)));
                    None
                }
            },
            Err(e) => {
                self.fail(e);
                None
            }
        };
        MarkerMut { b: self, row }
    }

    pub fn marker_value(&mut self, key: &str, hour: i32, title: TextValue) -> MarkerMut<'_> {
        let row = match self.markers.append(RowKey::from(key), vec![Cell::Int(i64::from(hour)), Cell::Text(title), Cell::Empty, Cell::Empty, Cell::Empty]) {
            Ok(r) => Some(r),
            Err(_) => {
                self.fail(BuildError::DuplicateKey(RowKey::from(key)));
                None
            }
        };
        MarkerMut { b: self, row }
    }

    pub fn build(self) -> Result<widget_data::model::Valid<TimeChartModel>, BuildError> {
        if let Some(e) = self.error {
            return Err(e);
        }
        let mut series = Series::new(self.origin, self.hour).map_err(BuildError::Series)?;
        let mut gaps = Log::new(gap_columns());
        for (first, last, kind, reason) in &self.gaps {
            let cells = vec![Cell::Int(i64::from(*first)), last.map_or(Cell::Empty, |l| Cell::Int(i64::from(l))), kind.cell(), Cell::Text(TextValue::Known(Text::new(reason.as_str()).map_err(|_| BuildError::BlankText)?))];
            gaps.append(gap_key(*first), cells).map_err(|_| BuildError::DuplicateKey(gap_key(*first)))?;
        }
        let mut marker_gaps = Log::new(gap_columns());
        for (first, last, kind, reason) in &self.marker_gaps {
            let cells = vec![Cell::Int(i64::from(*first)), last.map_or(Cell::Empty, |l| Cell::Int(i64::from(l))), kind.cell(), Cell::Text(TextValue::Known(Text::new(reason.as_str()).map_err(|_| BuildError::BlankText)?))];
            marker_gaps.append(marker_gap_key(*first), cells).map_err(|_| BuildError::DuplicateKey(marker_gap_key(*first)))?;
        }
        let mut all: Vec<(i32, usize, Value)> = Vec::new();
        let mut given: Vec<(RowKey, i32, Value)> = Vec::new();
        let mut windows = self.windows;
        let hidden = self.spec.hidden.clone();
        let mut li = 0;
        for (at, (key, readings)) in self.lines.into_iter().enumerate() {
            let window = windows.remove(&at);
            if widget_data::legend_toggle::is_hidden(&hidden, key.as_str()) {
                continue;
            }
            match window {
                Some((shift, first, sums, exact, enter)) => series.add_window(key.clone(), shift, first, sums, exact, enter.as_ref().map(|(h, v)| (*h, v))).map_err(BuildError::Series)?,
                None => series.add_line(key.clone()).map_err(BuildError::Series)?,
            };
            let mut readings = readings;
            readings.sort_by_key(|(h, _)| *h);
            if let Some(w) = readings.windows(1 + 1).find(|w| w[0].0 == w[1].0) {
                return Err(BuildError::TwoReadingsAtOneHour { key, hour: w[0].0 });
            }
            given.extend(readings.iter().map(|(h, v)| (key.clone(), *h, v.clone())));
            all.extend(readings.into_iter().map(|(h, v)| (h, li, v)));
            li += 1;
        }
        invariants(&self.looks, &self.markers, &gaps, &marker_gaps, &Series::new(self.origin, self.hour).map_err(BuildError::Series)?, &self.spec.format, false, &given)?;
        all.sort_by_key(|(h, li, _)| (*h, *li));
        for (h, li, v) in &all {
            series.record(*li, *h, v).map_err(BuildError::Series)?;
        }
        series.finish();
        invariants(&self.looks, &self.markers, &gaps, &marker_gaps, &series, &self.spec.format, true, &[])?;
        held_hours(&series, &self.spec.partly)?;
        let mut facts = Series::new(self.origin, self.hour).map_err(BuildError::Series)?;
        let mut stamped: Vec<(i32, usize, Value)> = Vec::new();
        for (key, mut readings) in self.facts {
            let li = facts.add_line(key.clone()).map_err(BuildError::Series)?;
            readings.sort_by_key(|(h, _)| *h);
            if let Some(w) = readings.windows(1 + 1).find(|w| w[0].0 == w[1].0) {
                return Err(BuildError::TwoReadingsAtOneHour { key, hour: w[0].0 });
            }
            stamped.extend(readings.into_iter().map(|(h, v)| (h, li, v)));
        }
        stamped.sort_by_key(|(h, li, _)| (*h, *li));
        for (h, li, v) in &stamped {
            facts.record(*li, *h, v).map_err(BuildError::Series)?;
        }
        facts.finish();
        widget_data::model::Valid::new(TimeChartModel { spec: Spec(self.spec), looks: self.looks, series, markers: self.markers, gaps, marker_gaps, facts }).map_err(BuildError::Refused)
    }
}

pub struct ChartStep<'a> {
    model: &'a TimeChartModel,
    hour: i32,
    series: widget_data::model::SeriesStep<'a>,
    facts: widget_data::model::SeriesStep<'a>,
    fact_specs: Vec<FactSpec>,
    fact_readings: Vec<(RowKey, i32, Value)>,
    readings: Vec<(RowKey, i32, Value)>,
    gaps: LogDelta,
    marker_gaps: LogDelta,
    markers: LogDelta,
    error: Option<BuildError>,
}

impl ChartStep<'_> {
    pub fn reading(&mut self, key: &str, value: &Value) -> &mut Self {
        let hour = self.hour;
        self.reading_at(key, hour, value)
    }

    pub fn order(&mut self, keys: Vec<RowKey>) -> &mut Self {
        let hidden = &self.model.spec().hidden;
        self.series.order(keys.into_iter().filter(|k| !widget_data::legend_toggle::is_hidden(hidden, k.as_str())).collect());
        self
    }

    pub fn fact(&mut self, line: &str, label: &str, value: &Value) -> &mut Self {
        let hour = self.hour;
        self.fact_as(line, label, Format::Integer, hour, value)
    }

    pub fn fact_as(&mut self, line: &str, label: &str, format: Format, hour: i32, value: &Value) -> &mut Self {
        let k = fact_index(&mut self.fact_specs, label, format);
        self.fact_readings.push((fact_key(line, k), hour, value.clone()));
        self
    }

    pub fn reading_at(&mut self, key: &str, hour: i32, value: &Value) -> &mut Self {
        self.readings.push((RowKey::from(key), hour, value.clone()));
        self
    }

    pub fn gap_begins(&mut self, hour: i32, kind: Darkness, reason: &str) -> &mut Self {
        let Ok(r) = Reason::new(reason) else {
            self.error.get_or_insert(BuildError::BlankText);
            return self;
        };
        let key = gap_key(hour);
        if self.model.gaps.position(&key).is_some() || self.gaps.appended.iter().any(|x| x.key == key) {
            self.error.get_or_insert(BuildError::DuplicateKey(key));
            return self;
        }
        let cells = vec![Cell::Int(i64::from(hour)), Cell::Empty, kind.cell(), Cell::Text(TextValue::Known(Text::new(r.as_str()).expect("checked reason")))];
        self.gaps.appended.push(Row::new(key, cells));
        self
    }

    pub fn gap_ends(&mut self, last: i32) -> &mut Self {
        let last_col = self.model.gaps.column(col::LAST).unwrap_or(1);
        if let Some(row) = self.gaps.appended.last_mut().filter(|r| r.cells.get(last_col).is_some_and(|c| *c == Cell::Empty)) {
            row.cells.make_mut()[last_col] = Cell::Int(i64::from(last));
            return self;
        }
        let open = self.model.gaps.rows().next_back().filter(|r| r.cells.get(last_col).is_some_and(|c| *c == Cell::Empty)).map(|r| r.key.clone());
        if let Some(open) = open {
            self.gaps.cells.push((open, u32::try_from(last_col).unwrap_or(1), Cell::Int(i64::from(last))));
        }
        self
    }

    pub fn marker_gap_begins(&mut self, hour: i32, kind: Darkness, reason: &str) -> &mut Self {
        let Ok(r) = Reason::new(reason) else {
            self.error.get_or_insert(BuildError::BlankText);
            return self;
        };
        let key = marker_gap_key(hour);
        if self.model.marker_gaps.position(&key).is_some() || self.marker_gaps.appended.iter().any(|x| x.key == key) {
            self.error.get_or_insert(BuildError::DuplicateKey(key));
            return self;
        }
        let cells = vec![Cell::Int(i64::from(hour)), Cell::Empty, kind.cell(), Cell::Text(TextValue::Known(Text::new(r.as_str()).expect("checked reason")))];
        self.marker_gaps.appended.push(Row::new(key, cells));
        self
    }

    pub fn marker_gap_ends(&mut self, last: i32) -> &mut Self {
        let last_col = self.model.marker_gaps.column(col::LAST).unwrap_or(1);
        if let Some(row) = self.marker_gaps.appended.last_mut().filter(|r| r.cells.get(last_col).is_some_and(|c| *c == Cell::Empty)) {
            row.cells.make_mut()[last_col] = Cell::Int(i64::from(last));
            return self;
        }
        let open = self.model.marker_gaps.rows().next_back().filter(|r| r.cells.get(last_col).is_some_and(|c| *c == Cell::Empty)).map(|r| r.key.clone());
        if let Some(open) = open {
            self.marker_gaps.cells.push((open, u32::try_from(last_col).unwrap_or(1), Cell::Int(i64::from(last))));
        }
        self
    }

    pub fn marker(&mut self, key: &str, hour: i32, title: &str) -> &mut Self {
        self.marker_with(key, hour, title, None, None)
    }

    pub fn marker_with(&mut self, key: &str, hour: i32, title: &str, detail: Option<&str>, art: Option<Art>) -> &mut Self {
        let (Ok(t), Ok(d)) = (Text::new(title).map(TextValue::Known), detail.map_or(Ok(None), |x| Text::new(x).map(|v| Some(TextValue::Known(v))))) else {
            self.error.get_or_insert(BuildError::BlankText);
            return self;
        };
        self.marker_painted(key, hour, t, d, art, None)
    }

    pub fn marker_painted(&mut self, key: &str, hour: i32, title: TextValue, detail: Option<TextValue>, art: Option<Art>, paint: Option<Paint>) -> &mut Self {
        if hour <= self.model.hour() || hour > self.hour {
            self.error.get_or_insert(BuildError::MarkerOutsideStep { key: RowKey::from(key), hour });
            return self;
        }
        let key = RowKey::from(key);
        if self.model.markers.position(&key).is_some() || self.markers.appended.iter().any(|x| x.key == key) {
            self.error.get_or_insert(BuildError::DuplicateKey(key));
            return self;
        }
        self.markers.appended.push(Row::new(
            key,
            vec![
                Cell::Int(i64::from(hour)),
                Cell::Text(title),
                detail.map_or(Cell::Empty, Cell::Text),
                art.map_or(Cell::Empty, Cell::Art),
                paint.map_or(Cell::Empty, Cell::Paint),
            ],
        ));
        self
    }

    pub fn finish(mut self) -> Result<TimeChartDelta, BuildError> {
        if let Some(e) = self.error {
            return Err(e);
        }
        let model = self.model;
        if let Some(l) = self.gaps.cells.iter().filter_map(|(_, _, c)| c.int().and_then(|v| i32::try_from(v).ok())).find(|l| *l < model.hour()) {
            return Err(BuildError::BeforeStep { hour: l.saturating_add(1), shown: model.hour() });
        }
        let bands = stepped_bands_in(&model.gaps, model.hour(), &self.gaps, true).map_err(|e| e.unwrap_or(BuildError::Schema("gaps")))?;
        if !self.marker_gaps.is_empty() {
            if let Some(l) = self.marker_gaps.cells.iter().filter_map(|(_, _, c)| c.int().and_then(|v| i32::try_from(v).ok())).find(|l| *l < model.hour()) {
                return Err(BuildError::BeforeStep { hour: l.saturating_add(1), shown: model.hour() });
            }
            stepped_bands_in(&model.marker_gaps, model.hour(), &self.marker_gaps, false).map_err(|e| e.unwrap_or(BuildError::Schema("marker_gaps")))?;
        }
        if model.spec().format == Format::Share {
            shares(&model.series, &self.readings, false)?;
        }
        outside(&bands, &self.readings)?;
        let hidden = &model.spec().hidden;
        self.readings.retain(|(key, ..)| !widget_data::legend_toggle::is_hidden(hidden, key.as_str()));
        hourly_in_held(&model.spec().partly, &self.readings)?;
        self.readings.sort_by_key(|p| p.1);
        for (key, hour, value) in &self.readings {
            self.series.reading(key, *hour, value).map_err(BuildError::Series)?;
        }
        self.fact_readings.sort_by_key(|p| p.1);
        for (key, hour, value) in &self.fact_readings {
            self.facts.reading(key, *hour, value).map_err(BuildError::Series)?;
        }
        let spec = (self.fact_specs != model.spec().facts).then(|| ChartSpec { facts: self.fact_specs, ..model.spec().clone() });
        Ok(TimeChartDelta { spec, looks: TableDelta::default(), series: self.series.finish(), markers: self.markers, gaps: self.gaps, marker_gaps: self.marker_gaps, facts: self.facts.finish() })
    }
}

fn tag<T: PartialEq>(all: &[T], v: &T) -> u8 {
    all.iter().position(|x| x == v).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX)
}

fn pick<T: Copy>(all: &[T], r: &mut Reader<'_>) -> Result<T, CodecError> {
    let t = r.u8()?;
    all.get(usize::from(t)).copied().ok_or(CodecError::BadTag(t))
}

impl Codec for RangeBand {
    fn encode(&self, w: &mut Writer) {
        self.min.encode(w);
        self.max.encode(w);
        w.opt(&self.label, |w, s| w.str(s));
        w.opt(&self.paint, |w, p| p.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(RangeBand { min: Fixed::decode(r)?, max: Fixed::decode(r)?, label: r.opt(Reader::str)?, paint: r.opt(Paint::decode)? })
    }
}

impl Codec for Threshold {
    fn encode(&self, w: &mut Writer) {
        self.value.encode(w);
        w.opt(&self.label, |w, s| w.str(s));
        w.opt(&self.paint, |w, p| p.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Threshold { value: Fixed::decode(r)?, label: r.opt(Reader::str)?, paint: r.opt(Paint::decode)? })
    }
}

impl Codec for ChartSpec {
    fn encode(&self, w: &mut Writer) {
        w.u8(tag(FORMS, &self.form));
        w.u8(tag(INTERPOLATIONS, &self.interpolation));
        w.str(&self.measure);
        self.format.encode(w);
        w.opt(&self.unit, |w, u| w.str(u));
        match self.span {
            Span::All => w.opt::<u32>(&None, |_, _| {}),
            Span::Trailing { hours } => w.opt(&Some(hours), |w, h| w.u64(u64::from(*h))),
        }
        for f in [&self.axis.min, &self.axis.max, &self.axis.full] {
            w.opt(f, |w, f| f.encode(w));
        }
        w.bool(self.end_labels);
        w.bool(self.log);
        w.bool(self.legend);
        w.bool(self.area);
        w.bool(self.split);
        w.opt(&self.followed, |w, k| k.encode(w));
        w.bool(self.emphasis);
        w.opt(&self.first, |w, h| w.i64(i64::from(*h)));
        w.list(&self.partly, |w, (a, z)| {
            w.i64(i64::from(*a));
            w.i64(i64::from(*z));
        });
        w.opt(&self.empty, |w, e| e.encode(w));
        w.list(&self.bands, |w, b| b.encode(w));
        w.list(&self.thresholds, |w, t| t.encode(w));
        w.list(&self.facts, |w, f| {
            w.str(&f.label);
            f.format.encode(w);
        });
        w.opt(&self.months, |w, m| {
            w.bool(m.fold);
            w.bool(m.yearly);
            w.opt(&m.quiet, |w, (a, z)| {
                w.i64(i64::from(*a));
                w.i64(i64::from(*z));
            });
        });
        w.opt(&self.detail, |w, s| w.str(s));
        w.opt(&self.subject, |w, s| w.str(s));
        w.bool(self.ruled);
        w.bool(self.soft);
        self.placed.encode(w);
        w.list(&self.hidden, |w, id| w.str(id));
        w.opt(&self.moved, |w, s| w.str(s));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let form = pick(FORMS, r)?;
        let interpolation = pick(INTERPOLATIONS, r)?;
        let measure = r.str()?;
        let format = Format::decode(r)?;
        let unit = r.opt(Reader::str)?;
        let span = match r.opt(|r| u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber))? {
            None => Span::All,
            Some(hours) => Span::Trailing { hours },
        };
        let axis = AxisRule { min: r.opt(Fixed::decode)?, max: r.opt(Fixed::decode)?, full: r.opt(Fixed::decode)? };
        let end_labels = r.bool()?;
        let log = r.bool()?;
        let legend = r.bool()?;
        let area = r.bool()?;
        let split = r.bool()?;
        let followed = r.opt(RowKey::decode)?;
        let emphasis = r.bool()?;
        let first = r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
        let hour = |r: &mut Reader<'_>| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber);
        let partly = r.list(|r| Ok((hour(r)?, hour(r)?)))?;
        let empty = r.opt(widget_data::body::Empty::decode)?;
        let bands = r.list(RangeBand::decode)?;
        let thresholds = r.list(Threshold::decode)?;
        let facts = r.list(|r| Ok(FactSpec { label: r.str()?, format: Format::decode(r)? }))?;
        let months = r.opt(|r| {
            let (fold, yearly) = (r.bool()?, r.bool()?);
            let quiet = r.opt(|r| Ok((i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?, i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?)))?;
            Ok(Months { fold, yearly, quiet })
        })?;
        let detail = r.opt(Reader::str)?;
        let subject = r.opt(Reader::str)?;
        let ruled = r.bool()?;
        let soft = r.bool()?;
        let placed = widget_data::legend_at::LegendAt::decode(r)?;
        let hidden = r.list(Reader::str)?;
        let moved = r.opt(Reader::str)?;
        Ok(ChartSpec { form, interpolation, measure, format, unit, span, axis, end_labels, log, legend, area, split, followed, emphasis, first, partly, empty, bands, thresholds, facts, months, detail, subject, ruled, soft, placed, hidden, moved })
    }
}

impl Codec for TimeChartModel {
    fn encode(&self, w: &mut Writer) {
        self.spec.encode(w);
        self.looks.encode(w);
        self.series.encode(w);
        self.markers.encode(w);
        self.gaps.encode(w);
        self.marker_gaps.encode(w);
        self.facts.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(TimeChartModel {
            spec: Spec::decode(r)?,
            looks: Table::decode(r)?,
            series: Series::decode(r)?,
            markers: Log::decode(r)?,
            gaps: Log::decode(r)?,
            marker_gaps: Log::decode(r)?,
            facts: Series::decode(r)?,
        })
    }
}

impl Codec for TimeChartDelta {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.spec, |w, s| s.encode(w));
        self.looks.encode(w);
        self.series.encode(w);
        self.markers.encode(w);
        self.gaps.encode(w);
        self.marker_gaps.encode(w);
        self.facts.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(TimeChartDelta {
            spec: r.opt(ChartSpec::decode)?,
            looks: TableDelta::decode(r)?,
            series: SeriesDelta::decode(r)?,
            markers: LogDelta::decode(r)?,
            gaps: LogDelta::decode(r)?,
            marker_gaps: LogDelta::decode(r)?,
            facts: SeriesDelta::decode(r)?,
        })
    }
}

impl TimeChartModel {
    pub fn encode_keyframe(&self, w: &mut Writer, sink: &mut dyn FnMut(&Arc<widget_data::model::series::Block>)) {
        self.spec.encode(w);
        self.looks.encode(w);
        self.series.encode_keyframe(w, sink);
        self.markers.encode(w);
        self.gaps.encode(w);
        self.marker_gaps.encode(w);
        self.facts.encode_keyframe(w, sink);
    }

    pub fn decode_keyframe(r: &mut Reader<'_>, find: &dyn Fn(u64) -> Option<Arc<widget_data::model::series::Block>>) -> Result<widget_data::model::Valid<Self>, CodecError> {
        let model = TimeChartModel {
            spec: Spec::decode(r)?,
            looks: Table::decode(r)?,
            series: Series::decode_keyframe(r, find)?,
            markers: Log::decode(r)?,
            gaps: Log::decode(r)?,
            marker_gaps: Log::decode(r)?,
            facts: Series::decode_keyframe(r, find)?,
        };
        widget_data::model::Valid::new(model).map_err(CodecError::Refused)
    }
}
