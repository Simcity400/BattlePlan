use std::fmt;
use std::sync::Arc;

use widget_core::model::{Cell, Codec, CodecError, Column, DeltaError, Log, LogDelta, Model, Paint, Reader, RowKey, Series, SeriesDelta, SeriesError, Spec, Table, TableDelta, Writer};
use widget_core::value::{Reason, Text};
use widget_core::{Art, Fixed, Format, TextValue, Value};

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
}

const FORMS: &[Form] = &[Form::Lines, Form::Stacked, Form::Share];
const INTERPOLATIONS: &[Interpolation] = &[Interpolation::Linear, Interpolation::Step];
const ROLES: &[Role] = &[Role::Primary, Role::Comparison, Role::Ceiling, Role::Tail];

#[derive(Clone, Debug, PartialEq, Default)]
pub struct AxisRule {
    pub min: Option<Fixed>,
    pub max: Option<Fixed>,
    pub full: Option<Fixed>,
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
    pub legend: bool,
    pub area: bool,
    pub followed: Option<RowKey>,
    pub first: Option<i32>,
}

pub mod col {
    pub const NAME: &str = "name";
    pub const PAINT: &str = "paint";
    pub const ART: &str = "art";
    pub const ROLE: &str = "role";
    pub const HOUR: &str = "hour";
    pub const TITLE: &str = "title";
    pub const DETAIL: &str = "detail";
    pub const FIRST: &str = "first";
    pub const LAST: &str = "last";
    pub const KIND: &str = "kind";
    pub const REASON: &str = "reason";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Darkness {
    Gap,
    Blind,
    Varies,
}

impl Darkness {
    const ALL: &[Darkness] = &[Darkness::Gap, Darkness::Blind, Darkness::Varies];

    fn cell(self) -> Cell {
        Cell::Int(Darkness::ALL.iter().position(|&d| d == self).map_or(0, |i| i as i64))
    }

    fn of(cell: &Cell) -> Option<Darkness> {
        cell.int().and_then(|i| usize::try_from(i).ok()).and_then(|i| Darkness::ALL.get(i).copied())
    }

    pub fn words(self) -> &'static str {
        match self {
            Darkness::Gap => "No session was recorded",
            Darkness::Blind => "Recorded, but not read in full",
            Darkness::Varies => "Coverage varies within these hours",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cols {
    pub name: usize,
    pub paint: usize,
    pub art: usize,
    pub role: usize,
}

pub const LOOK_COLS: Cols = Cols { name: 0, paint: 1, art: 1 + 1, role: 1 + 1 + 1 };

fn look_columns() -> Vec<Column> {
    [col::NAME, col::PAINT, col::ART, col::ROLE].into_iter().map(|k| Column::new(k, k)).collect()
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
    pub series: Series,
    pub markers: Log,
    pub gaps: Log,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct TimeChartDelta {
    pub spec: Option<ChartSpec>,
    pub looks: TableDelta,
    pub series: SeriesDelta,
    pub markers: LogDelta,
    pub gaps: LogDelta,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub row: usize,
    pub hour: i32,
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

    pub fn role(&self, line: &RowKey) -> Role {
        self.looks
            .position(line)
            .and_then(|i| self.looks.cell(i, LOOK_COLS.role).int())
            .and_then(|r| usize::try_from(r).ok())
            .and_then(|r| ROLES.get(r).copied())
            .unwrap_or(Role::Primary)
    }

    pub fn gap_at(&self, hour: i32) -> Option<(i32, Darkness, Reason)> {
        let t = &self.gaps;
        let at = |k: &str| t.column(k).unwrap_or_default();
        let (first, last, kind, reason) = (at(col::FIRST), at(col::LAST), at(col::KIND), at(col::REASON));
        t.rows().rev().find_map(|r| {
            let from = i32::try_from(r.cells[first].int()?).ok()?;
            let until = r.cells[last].int().and_then(|v| i32::try_from(v).ok());
            let inside = from <= hour && until.is_none_or(|l| hour <= l);
            let dark = Darkness::of(&r.cells[kind])?;
            inside.then(|| r.cells[reason].text().and_then(TextValue::text).and_then(|t| Reason::new(t.as_str()).ok())).flatten().map(|why| (from, dark, why))
        })
    }

    pub fn value_at(&self, key: &RowKey, hour: i32) -> Option<(i32, Value)> {
        let read = self.series.value_at(key, hour);
        if read.as_ref().is_some_and(|(_, v)| matches!(v, Value::NotRecorded(_))) || self.series.line(key).is_none() {
            return read;
        }
        match self.gap_at(hour) {
            Some((first, _, why)) => Some((first.max(self.first()), Value::NotRecorded(why))),
            None => read,
        }
    }

    pub fn gap_spans(&self) -> Vec<GapSpan> {
        let t = &self.gaps;
        let at = |k: &str| t.column(k).unwrap_or_default();
        let (first, last, kind, reason) = (at(col::FIRST), at(col::LAST), at(col::KIND), at(col::REASON));
        t.rows()
            .filter_map(|r| {
                let first = i32::try_from(r.cells[first].int()?).ok()?;
                let last = r.cells[last].int().and_then(|v| i32::try_from(v).ok());
                let kind = Darkness::of(&r.cells[kind])?;
                let reason = r.cells[reason].text().and_then(TextValue::text).map_or_else(String::new, |t| t.as_str().to_owned());
                Some(GapSpan { key: r.key.clone(), first, last, kind, reason })
            })
            .collect()
    }

    pub fn marker_hours(&self) -> Vec<Marker> {
        let t = &self.markers;
        let h = t.column(col::HOUR).unwrap_or_default();
        t.rows().enumerate().filter_map(|(row, r)| Some(Marker { row, hour: i32::try_from(r.cells[h].int()?).ok()? })).collect()
    }

    pub fn step(&self, hour: i32) -> Result<ChartStep<'_>, BuildError> {
        Ok(ChartStep { model: self, hour, series: self.series.step(hour).map_err(BuildError::Series)?, readings: Vec::new(), gaps: None, markers: None, error: None })
    }

    pub fn memory(&self) -> usize {
        self.series.memory()
    }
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
        }
    }

    fn check(&self) -> Result<(), widget_core::model::Refusal> {
        invariants(&self.looks, &self.markers, &self.gaps, &self.series, &self.spec().format, self.series.hour(), i32::MIN, &[]).map_err(BuildError::refusal)
    }

    fn admits(&self, d: &TimeChartDelta) -> Result<(), widget_core::model::Refusal> {
        let base = i64::from(self.hour());
        let retroactive = !d.gaps.cells.is_empty() || d.gaps.appended.iter().any(|r| r.cells.first().and_then(Cell::int).is_none_or(|h| h <= base));
        if d.series.reset.is_some() || d.looks.reset.is_some() || d.markers.reset.is_some() || d.gaps.reset.is_some() || retroactive {
            let mut next = self.clone();
            next.change(d).map_err(|e| widget_core::model::Refusal::new(e.to_string()))?;
            return next.check();
        }
        let looks = changed(&self.looks, &d.looks)?;
        let markers = changed(&self.markers, &d.markers)?;
        let gaps = changed(&self.gaps, &d.gaps)?;
        let format = d.spec.as_ref().map_or(&self.spec().format, |s| &s.format);
        if *format == Format::Share && self.spec().format != Format::Share {
            shares(&self.series, &[], true).map_err(BuildError::refusal)?;
        }
        let pending: Vec<(RowKey, i32, Value)> = d.series.appended.iter().map(|(k, pts)| (k, pts)).chain(d.series.replaced.iter().map(|(k, _, pts)| (k, pts))).flat_map(|(k, pts)| pts.iter().filter_map(move |(h, r)| Some((k.clone(), *h, added(r)?)))).collect();
        invariants(&looks, &markers, &gaps, &self.series, format, d.series.hour.unwrap_or(self.hour()), self.hour(), &pending).map_err(BuildError::refusal)
    }

    fn change(&mut self, d: &TimeChartDelta) -> Result<(), DeltaError> {
        self.looks.check(&d.looks)?;
        self.markers.check(&d.markers)?;
        self.gaps.check(&d.gaps)?;
        self.series.change(&d.series)?;
        self.spec.change(&d.spec)?;
        self.looks.change(&d.looks)?;
        self.markers.change(&d.markers)?;
        self.gaps.change(&d.gaps)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    DuplicateKey(RowKey),
    BlankText,
    ReadingInGap { key: RowKey, hour: i32 },
    TwoReadingsAtOneHour { key: RowKey, hour: i32 },
    MarkerOutsideStep { key: RowKey, hour: i32 },
    GapEndsBeforeStart { first: i32, last: i32 },
    GapDoesNotBreak { key: RowKey, hour: i32 },
    OutsideShare { key: RowKey, hour: i32 },
    Schema(&'static str),
    Series(SeriesError),
    Refused(widget_core::model::Refusal),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::DuplicateKey(k) => write!(f, "two chart rows share the key {k:?}"),
            BuildError::BlankText => f.write_str("a chart title, marker or reason is blank"),
            BuildError::ReadingInGap { key, hour } => write!(f, "series {key:?} has a reading at hour {hour}, inside a recording gap"),
            BuildError::TwoReadingsAtOneHour { key, hour } => write!(f, "series {key:?} has two readings at hour {hour}"),
            BuildError::MarkerOutsideStep { key, hour } => write!(f, "marker {key:?} at hour {hour} is outside the hours this step covers"),
            BuildError::GapEndsBeforeStart { first, last } => write!(f, "a recording gap starting at hour {first} ends before it, at hour {last}"),
            BuildError::GapDoesNotBreak { key, hour } => write!(f, "series {key:?} has no missing reading where the gap at hour {hour} begins"),
            BuildError::OutsideShare { key, hour } => write!(f, "series {key:?} has a reading at hour {hour} that a share cannot show: a share lies between zero and one"),
            BuildError::Schema(what) => write!(f, "the chart's {what} do not have the chart's columns"),
            BuildError::Series(e) => e.fmt(f),
            BuildError::Refused(r) => write!(f, "{r}"),
        }
    }
}

impl std::error::Error for BuildError {}

impl BuildError {
    fn refusal(self) -> widget_core::model::Refusal {
        if let BuildError::Refused(r) = self {
            return r;
        }
        let key = match &self {
            BuildError::DuplicateKey(k) | BuildError::ReadingInGap { key: k, .. } | BuildError::TwoReadingsAtOneHour { key: k, .. } | BuildError::MarkerOutsideStep { key: k, .. } | BuildError::GapDoesNotBreak { key: k, .. } | BuildError::OutsideShare { key: k, .. } => Some(k.clone()),
            BuildError::BlankText | BuildError::GapEndsBeforeStart { .. } | BuildError::Schema(_) | BuildError::Series(_) | BuildError::Refused(_) => None,
        };
        let refusal = widget_core::model::Refusal::new(self.to_string());
        match key {
            Some(k) => refusal.row(k),
            None => refusal,
        }
    }
}

fn changed<'a, T: Model + Clone>(now: &'a T, delta: &T::Delta) -> Result<std::borrow::Cow<'a, T>, widget_core::model::Refusal>
where
    T::Delta: Default + PartialEq,
{
    if *delta == T::Delta::default() {
        return Ok(std::borrow::Cow::Borrowed(now));
    }
    let mut next = now.clone();
    next.change(delta).map_err(|e| widget_core::model::Refusal::new(e.to_string()))?;
    Ok(std::borrow::Cow::Owned(next))
}

fn added(r: &widget_core::model::Reading) -> Option<Value> {
    match *r {
        widget_core::model::Reading::Value { units, scale, .. } => Fixed::new(i128::from(units), scale).ok().map(Value::known),
        widget_core::model::Reading::Gap { .. } => Some(Value::NotRecorded(Reason::new(GAP_READING).ok()?)),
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
}

pub const NO_NAME: &str = "The recording holds no name for this series.";

impl Who {
    pub fn new(name: TextValue, paint: Paint) -> Self {
        Self { name, paint, art: None, role: Role::Primary }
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
}

const LOOK_KEYS: &[&str] = &[col::NAME, col::PAINT, col::ART, col::ROLE];
const MARKER_KEYS: &[&str] = &[col::HOUR, col::TITLE, col::DETAIL, col::ART, col::PAINT];
const GAP_KEYS: &[&str] = &[col::FIRST, col::LAST, col::KIND, col::REASON];

fn same_columns(have: &[Column], want: &[&str]) -> bool {
    have.len() == want.len() && have.iter().zip(want).all(|(a, b)| &*a.key == *b)
}

#[expect(clippy::too_many_arguments, reason = "one invariant function serves the bulk builder, the step builder and the model's check, each handing it the parts it holds")]
pub(crate) fn invariants(looks: &Table, markers: &Log, gaps: &Log, series: &Series, format: &Format, hour: i32, since: i32, pending: &[(RowKey, i32, Value)]) -> Result<(), BuildError> {
    if !same_columns(looks.columns(), LOOK_KEYS) || looks.rows().iter().any(|r| r.cells.len() != LOOK_KEYS.len()) {
        return Err(BuildError::Schema("looks"));
    }
    if !same_columns(markers.columns(), MARKER_KEYS) || markers.rows().any(|r| r.cells.len() != MARKER_KEYS.len() || r.cells[0].int().is_none()) {
        return Err(BuildError::Schema("markers"));
    }
    let kind = gaps.column(col::KIND).unwrap_or_default();
    if !same_columns(gaps.columns(), GAP_KEYS) || gaps.rows().any(|r| r.cells.len() != GAP_KEYS.len() || Darkness::of(&r.cells[kind]).is_none()) {
        return Err(BuildError::Schema("gaps"));
    }
    if *format == Format::Share {
        shares(series, pending, since == i32::MIN)?;
    }
    let hour_of = |c: &Cell| c.int().and_then(|v| i32::try_from(v).ok());
    let mut spans: Vec<(i32, Option<i32>)> = Vec::with_capacity(gaps.len());
    for r in gaps.rows() {
        let first = hour_of(&r.cells[0]).ok_or(BuildError::Schema("gaps"))?;
        let last = match &r.cells[1] {
            Cell::Empty => None,
            c => Some(hour_of(c).ok_or(BuildError::Schema("gaps"))?),
        };
        if let Some(last) = last
            && last < first
        {
            return Err(BuildError::GapEndsBeforeStart { first, last });
        }
        spans.push((first, last));
    }
    let inside = |h: i32, (first, last): (i32, Option<i32>)| h >= first && last.is_none_or(|l| h <= l);
    for (key, h, v) in pending {
        if v.measured().is_some() && spans.iter().any(|&g| inside(*h, g)) {
            return Err(BuildError::ReadingInGap { key: key.clone(), hour: *h });
        }
    }
    for &(first, last) in spans.iter().filter(|g| g.0 > since && g.0 <= hour) {
        let end = last.unwrap_or(hour).min(hour);
        let keys = series.lines().iter().map(|l| &l.key).chain(pending.iter().map(|p| &p.0).filter(|k| series.line(k).is_none()));
        let mut seen: Vec<&RowKey> = Vec::new();
        for key in keys {
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            let line = series.line(key).map(|l| &l.history);
            let offset = |h: i32| series.offset(h).and_then(|o| u32::try_from(o).ok());
            let earlier = line.zip(offset(first)).is_some_and(|(h, f)| h.before(u64::from(f)).is_some()) || pending.iter().any(|p| &p.0 == key && p.1 < first);
            if !earlier {
                continue;
            }
            if let (Some(h), Some(f)) = (line, offset(first)) {
                let mut at = h.at(u64::from(f)).filter(|p| p.at == f);
                while let Some(p) = at {
                    if p.reading.is_value() && offset(end).is_some_and(|e| p.at <= e) {
                        return Err(BuildError::ReadingInGap { key: key.clone(), hour: series.hour_of(u64::from(p.at)) });
                    }
                    at = h.after(u64::from(p.at)).filter(|q| offset(end).is_some_and(|e| q.at <= e));
                }
            }
            let breaks = pending.iter().any(|p| &p.0 == key && p.1 == first && p.2.measured().is_none())
                || line.zip(offset(first)).is_some_and(|(h, f)| h.at(u64::from(f)).is_some_and(|p| p.at == f && !p.reading.is_value()));
            if !breaks {
                return Err(BuildError::GapDoesNotBreak { key: key.clone(), hour: first });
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

fn role_index(role: Role) -> i64 {
    ROLES.iter().position(|r| *r == role).and_then(|i| i64::try_from(i).ok()).unwrap_or_default()
}

type Window = (u32, i32, Vec<widget_core::model::series::Summary>, Option<widget_core::model::series::Exact>, Option<(i32, Value)>);

pub struct TimeChartBuilder {
    spec: ChartSpec,
    origin: i32,
    hour: i32,
    looks: Table,
    lines: Vec<(RowKey, Vec<(i32, Value)>)>,
    windows: std::collections::HashMap<usize, Window>,
    markers: Log,
    gaps: Vec<(i32, Option<i32>, Darkness, Reason)>,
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

    pub fn window(self, shift: u32, first: i32, sums: Vec<widget_core::model::series::Summary>, exact: Option<widget_core::model::series::Exact>, enter: Option<(i32, Value)>) -> Self {
        if let Some(i) = self.line {
            self.b.windows.insert(i, (shift, first, sums, exact, enter));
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
                end_labels: form == Form::Lines,
                legend: form != Form::Lines,
                area: false,
                followed: None,
                first: None,
            },
            origin,
            hour,
            looks: Table::new(look_columns()),
            lines: Vec::new(),
            windows: std::collections::HashMap::new(),
            markers: Log::new(marker_columns()),
            gaps: Vec::new(),
            error: None,
        }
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

    pub fn window(&mut self, span: Span) -> &mut Self {
        self.spec.span = span;
        self
    }

    pub fn trailing_days(&mut self, days: u32) -> &mut Self {
        self.window(Span::Trailing { hours: days.saturating_mul(game_model::calendar::HOURS_PER_DAY.unsigned_abs()) })
    }

    pub fn unit(&mut self, unit: &str) -> &mut Self {
        self.spec.unit = Some(unit.into());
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

    pub fn legend(&mut self, on: bool) -> &mut Self {
        self.spec.legend = on;
        self
    }

    pub fn area(&mut self) -> &mut Self {
        self.spec.area = true;
        self
    }

    pub fn follow(&mut self, key: &str) -> &mut Self {
        self.spec.followed = Some(RowKey::from(key));
        self
    }

    pub fn first(&mut self, hour: i32) -> &mut Self {
        self.spec.first = Some(hour);
        self
    }

    pub fn line(&mut self, key: &str, who: Who) -> LineMut<'_> {
        let cells = vec![Cell::Text(who.name), Cell::Paint(who.paint), who.art.map_or(Cell::Empty, Cell::Art), Cell::Int(role_index(who.role))];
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

    pub fn build(self) -> Result<widget_core::model::Valid<TimeChartModel>, BuildError> {
        if let Some(e) = self.error {
            return Err(e);
        }
        let mut series = Series::new(self.origin, self.hour).map_err(BuildError::Series)?;
        let mut gaps = Log::new(gap_columns());
        for (first, last, kind, reason) in &self.gaps {
            let cells = vec![Cell::Int(i64::from(*first)), last.map_or(Cell::Empty, |l| Cell::Int(i64::from(l))), kind.cell(), Cell::Text(TextValue::Known(Text::new(reason.as_str()).map_err(|_| BuildError::BlankText)?))];
            gaps.append(gap_key(*first), cells).map_err(|_| BuildError::DuplicateKey(gap_key(*first)))?;
        }
        let mut all: Vec<(i32, usize, Value)> = Vec::new();
        let mut given: Vec<(RowKey, i32, Value)> = Vec::new();
        let mut windows = self.windows;
        for (li, (key, readings)) in self.lines.into_iter().enumerate() {
            match windows.remove(&li) {
                Some((shift, first, sums, exact, enter)) => series.add_window(key.clone(), shift, first, sums, exact, enter.as_ref().map(|(h, v)| (*h, v))).map_err(BuildError::Series)?,
                None => series.add_line(key.clone()).map_err(BuildError::Series)?,
            };
            let mut readings = readings;
            readings.sort_by_key(|(h, _)| *h);
            if let Some(w) = readings.windows(1 + 1).find(|w| w[0].0 == w[1].0) {
                return Err(BuildError::TwoReadingsAtOneHour { key, hour: w[0].0 });
            }
            for (first, _, _, reason) in &self.gaps {
                if *first <= self.hour && readings.first().is_some_and(|(h, _)| h < first) && !readings.iter().any(|(h, _)| h == first) {
                    all.push((*first, li, Value::NotRecorded(reason.clone())));
                }
            }
            given.extend(readings.iter().map(|(h, v)| (key.clone(), *h, v.clone())));
            all.extend(readings.into_iter().map(|(h, v)| (h, li, v)));
        }
        invariants(&self.looks, &self.markers, &gaps, &Series::new(self.origin, self.hour).map_err(BuildError::Series)?, &self.spec.format, self.hour, self.hour, &given)?;
        all.sort_by_key(|(h, li, _)| (*h, *li));
        for (h, li, v) in &all {
            series.record(*li, *h, v).map_err(BuildError::Series)?;
        }
        series.finish();
        invariants(&self.looks, &self.markers, &gaps, &series, &self.spec.format, self.hour, i32::MIN, &[])?;
        widget_core::model::Valid::new(TimeChartModel { spec: Spec(self.spec), looks: self.looks, series, markers: self.markers, gaps }).map_err(BuildError::Refused)
    }
}

pub struct ChartStep<'a> {
    model: &'a TimeChartModel,
    hour: i32,
    series: widget_core::model::SeriesStep<'a>,
    readings: Vec<(RowKey, i32, Value)>,
    gaps: Option<Log>,
    markers: Option<Log>,
    error: Option<BuildError>,
}

impl ChartStep<'_> {
    pub fn reading(&mut self, key: &str, value: &Value) -> &mut Self {
        let hour = self.hour;
        self.reading_at(key, hour, value)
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
        let log = self.gaps.get_or_insert_with(|| self.model.gaps.clone());
        let key = gap_key(hour);
        let cells = vec![Cell::Int(i64::from(hour)), Cell::Empty, kind.cell(), Cell::Text(TextValue::Known(Text::new(r.as_str()).expect("checked reason")))];
        if log.append(key.clone(), cells).is_err() {
            self.error.get_or_insert(BuildError::DuplicateKey(key));
        }
        self
    }

    pub fn gap_ends(&mut self, last: i32) -> &mut Self {
        let log = self.gaps.get_or_insert_with(|| self.model.gaps.clone());
        let last_col = log.column(col::LAST).unwrap_or_default();
        let open = log.rows().rev().find(|r| r.cells[last_col].int().is_none()).map(|r| r.key.clone());
        if let Some(open) = open {
            log.update(&open, last_col, Cell::Int(i64::from(last)));
        }
        self
    }

    fn breaks(&mut self) {
        let base = self.model.hour();
        let gaps = self.gaps.as_ref().unwrap_or(&self.model.gaps);
        let (fc, rc) = (gaps.column(col::FIRST).unwrap_or_default(), gaps.column(col::REASON).unwrap_or_default());
        let starts: Vec<(i32, Reason)> = gaps
            .rows()
            .filter_map(|r| {
                let first = i32::try_from(r.cells.get(fc)?.int()?).ok()?;
                let why = r.cells.get(rc)?.text().and_then(TextValue::text).and_then(|t| Reason::new(t.as_str()).ok())?;
                (first > base && first <= self.hour).then_some((first, why))
            })
            .collect();
        for (first, why) in starts {
            let fresh = self.readings.iter().filter(|p| p.1 < first && self.model.series.line(&p.0).is_none()).map(|p| p.0.clone());
            let mut keys: Vec<RowKey> = self.model.series.lines().iter().filter(|l| l.history.last().is_some()).map(|l| l.key.clone()).chain(fresh).collect();
            keys.dedup();
            for k in keys {
                if !self.readings.iter().any(|p| p.0 == k && p.1 == first) {
                    self.readings.push((k, first, Value::NotRecorded(why.clone())));
                }
            }
        }
    }

    pub fn marker(&mut self, key: &str, hour: i32, title: &str) -> &mut Self {
        self.marker_with(key, hour, title, None, None)
    }

    pub fn marker_with(&mut self, key: &str, hour: i32, title: &str, detail: Option<&str>, art: Option<Art>) -> &mut Self {
        let (Ok(t), Ok(d)) = (text_cell(title), detail.map_or(Ok(Cell::Empty), text_cell)) else {
            self.error.get_or_insert(BuildError::BlankText);
            return self;
        };
        if hour <= self.model.hour() || hour > self.hour {
            self.error.get_or_insert(BuildError::MarkerOutsideStep { key: RowKey::from(key), hour });
            return self;
        }
        let log = self.markers.get_or_insert_with(|| self.model.markers.clone());
        if log.append(RowKey::from(key), vec![Cell::Int(i64::from(hour)), t, d, art.map_or(Cell::Empty, Cell::Art), Cell::Empty]).is_err() {
            self.error.get_or_insert(BuildError::DuplicateKey(RowKey::from(key)));
        }
        self
    }

    pub fn finish(mut self) -> Result<TimeChartDelta, BuildError> {
        if let Some(e) = self.error {
            return Err(e);
        }
        self.breaks();
        let model = self.model;
        invariants(&model.looks, self.markers.as_ref().unwrap_or(&model.markers), self.gaps.as_ref().unwrap_or(&model.gaps), &model.series, &model.spec().format, self.hour, model.hour(), &self.readings)?;
        self.readings.sort_by_key(|p| p.1);
        for (key, hour, value) in &self.readings {
            self.series.reading(key, *hour, value).map_err(BuildError::Series)?;
        }
        Ok(TimeChartDelta {
            spec: None,
            looks: TableDelta::default(),
            series: self.series.finish(),
            markers: self.markers.map(|m| self.model.markers.diff(&m)).unwrap_or_default(),
            gaps: self.gaps.map(|g| self.model.gaps.diff(&g)).unwrap_or_default(),
        })
    }
}

fn tag<T: PartialEq>(all: &[T], v: &T) -> u8 {
    all.iter().position(|x| x == v).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX)
}

fn pick<T: Copy>(all: &[T], r: &mut Reader<'_>) -> Result<T, CodecError> {
    let t = r.u8()?;
    all.get(usize::from(t)).copied().ok_or(CodecError::BadTag(t))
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
        w.bool(self.legend);
        w.bool(self.area);
        w.opt(&self.followed, |w, k| k.encode(w));
        w.opt(&self.first, |w, h| w.i64(i64::from(*h)));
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
        let legend = r.bool()?;
        let area = r.bool()?;
        let followed = r.opt(RowKey::decode)?;
        let first = r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
        Ok(ChartSpec { form, interpolation, measure, format, unit, span, axis, end_labels, legend, area, followed, first })
    }
}

impl Codec for TimeChartModel {
    fn encode(&self, w: &mut Writer) {
        self.spec.encode(w);
        self.looks.encode(w);
        self.series.encode(w);
        self.markers.encode(w);
        self.gaps.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(TimeChartModel { spec: Spec::decode(r)?, looks: Table::decode(r)?, series: Series::decode(r)?, markers: Log::decode(r)?, gaps: Log::decode(r)? })
    }
}

impl Codec for TimeChartDelta {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.spec, |w, s| s.encode(w));
        self.looks.encode(w);
        self.series.encode(w);
        self.markers.encode(w);
        self.gaps.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(TimeChartDelta {
            spec: r.opt(ChartSpec::decode)?,
            looks: TableDelta::decode(r)?,
            series: SeriesDelta::decode(r)?,
            markers: LogDelta::decode(r)?,
            gaps: LogDelta::decode(r)?,
        })
    }
}

impl TimeChartModel {
    pub fn encode_keyframe(&self, w: &mut Writer, sink: &mut dyn FnMut(&Arc<widget_core::model::series::Block>)) {
        self.spec.encode(w);
        self.looks.encode(w);
        self.series.encode_keyframe(w, sink);
        self.markers.encode(w);
        self.gaps.encode(w);
    }

    pub fn decode_keyframe(r: &mut Reader<'_>, find: &dyn Fn(u64) -> Option<Arc<widget_core::model::series::Block>>) -> Result<widget_core::model::Valid<Self>, CodecError> {
        let model = TimeChartModel {
            spec: Spec::decode(r)?,
            looks: Table::decode(r)?,
            series: Series::decode_keyframe(r, find)?,
            markers: Log::decode(r)?,
            gaps: Log::decode(r)?,
        };
        widget_core::model::Valid::new(model).map_err(CodecError::Refused)
    }
}
