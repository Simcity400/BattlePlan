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
    pub const REASON: &str = "reason";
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
    [col::FIRST, col::LAST, col::REASON].into_iter().map(|k| Column::new(k, k)).collect()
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
    pub reason: String,
}

impl TimeChartModel {
    pub fn hour(&self) -> i32 {
        self.series.hour()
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

    pub fn gap_spans(&self) -> Vec<GapSpan> {
        let t = &self.gaps;
        let at = |k: &str| t.column(k).unwrap_or_default();
        let (first, last, reason) = (at(col::FIRST), at(col::LAST), at(col::REASON));
        t.rows()
            .filter_map(|r| {
                let first = i32::try_from(r.cells[first].int()?).ok()?;
                let last = r.cells[last].int().and_then(|v| i32::try_from(v).ok());
                let reason = r.cells[reason].text().and_then(TextValue::text).map_or_else(String::new, |t| t.as_str().to_owned());
                Some(GapSpan { key: r.key.clone(), first, last, reason })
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

    fn apply(&mut self, d: &TimeChartDelta) -> Result<(), DeltaError> {
        self.looks.check(&d.looks)?;
        self.markers.check(&d.markers)?;
        self.gaps.check(&d.gaps)?;
        self.series.apply(&d.series)?;
        self.spec.apply(&d.spec)?;
        self.looks.apply(&d.looks)?;
        self.markers.apply(&d.markers)?;
        self.gaps.apply(&d.gaps)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    DuplicateKey(RowKey),
    BlankText,
    ReadingInGap { key: RowKey, hour: i32 },
    TwoReadingsAtOneHour { key: RowKey, hour: i32 },
    MarkerOutsideStep { key: RowKey, hour: i32 },
    Series(SeriesError),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::DuplicateKey(k) => write!(f, "two chart rows share the key {k:?}"),
            BuildError::BlankText => f.write_str("a chart title, marker or reason is blank"),
            BuildError::ReadingInGap { key, hour } => write!(f, "series {key:?} has a reading at hour {hour}, inside a recording gap"),
            BuildError::TwoReadingsAtOneHour { key, hour } => write!(f, "series {key:?} has two readings at hour {hour}"),
            BuildError::MarkerOutsideStep { key, hour } => write!(f, "marker {key:?} at hour {hour} is outside the hours this step covers"),
            BuildError::Series(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for BuildError {}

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

fn text_cell(text: &str) -> Result<Cell, BuildError> {
    Text::new(text).map(|t| Cell::Text(TextValue::Known(t))).map_err(|_| BuildError::BlankText)
}

fn role_index(role: Role) -> i64 {
    ROLES.iter().position(|r| *r == role).and_then(|i| i64::try_from(i).ok()).unwrap_or_default()
}

pub struct TimeChartBuilder {
    spec: ChartSpec,
    origin: i32,
    hour: i32,
    looks: Table,
    lines: Vec<(RowKey, Vec<(i32, Value)>)>,
    markers: Log,
    gaps: Vec<(i32, Option<i32>, Reason)>,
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
            },
            origin,
            hour,
            looks: Table::new(look_columns()),
            lines: Vec::new(),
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

    pub fn gap(&mut self, first: i32, last: Option<i32>, reason: &str) -> &mut Self {
        match Reason::new(reason) {
            Ok(r) => self.gaps.push((first, last, r)),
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

    pub fn build(self) -> Result<TimeChartModel, BuildError> {
        if let Some(e) = self.error {
            return Err(e);
        }
        let mut series = Series::new(self.origin, self.hour).map_err(BuildError::Series)?;
        let mut gaps = Log::new(gap_columns());
        for (i, (first, last, reason)) in self.gaps.iter().enumerate() {
            let cells = vec![Cell::Int(i64::from(*first)), last.map_or(Cell::Empty, |l| Cell::Int(i64::from(l))), Cell::Text(TextValue::Known(Text::new(reason.as_str()).map_err(|_| BuildError::BlankText)?))];
            gaps.append(RowKey::new(format!("gap:{i}")), cells).map_err(|_| BuildError::DuplicateKey(RowKey::new(format!("gap:{i}"))))?;
        }
        let in_gap = |h: i32| self.gaps.iter().any(|(f, l, _)| h >= *f && l.is_none_or(|l| h <= l));
        let mut all: Vec<(i32, usize, Value)> = Vec::new();
        for (li, (key, readings)) in self.lines.into_iter().enumerate() {
            series.add_line(key.clone()).map_err(BuildError::Series)?;
            let mut readings = readings;
            readings.sort_by_key(|(h, _)| *h);
            if let Some(w) = readings.windows(1 + 1).find(|w| w[0].0 == w[1].0) {
                return Err(BuildError::TwoReadingsAtOneHour { key, hour: w[0].0 });
            }
            if let Some((h, _)) = readings.iter().find(|(h, _)| in_gap(*h)) {
                return Err(BuildError::ReadingInGap { key, hour: *h });
            }
            all.extend(readings.into_iter().map(|(h, v)| (h, li, v)));
            for (first, _, reason) in &self.gaps {
                if *first <= self.hour {
                    all.push((*first, li, Value::NotRecorded(reason.clone())));
                }
            }
        }
        all.sort_by_key(|(h, li, _)| (*h, *li));
        for (h, li, v) in &all {
            series.record(*li, *h, v).map_err(BuildError::Series)?;
        }
        series.finish();
        Ok(TimeChartModel { spec: Spec(self.spec), looks: self.looks, series, markers: self.markers, gaps })
    }
}

pub struct ChartStep<'a> {
    model: &'a TimeChartModel,
    hour: i32,
    series: widget_core::model::SeriesStep<'a>,
    readings: Vec<(RowKey, i32)>,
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
        let key = RowKey::from(key);
        match self.series.reading(&key, hour, value) {
            Ok(_) => self.readings.push((key, hour)),
            Err(e) => {
                self.error.get_or_insert(BuildError::Series(e));
            }
        }
        self
    }

    pub fn gap_begins(&mut self, hour: i32, reason: &str) -> &mut Self {
        let Ok(r) = Reason::new(reason) else {
            self.error.get_or_insert(BuildError::BlankText);
            return self;
        };
        let keys: Vec<RowKey> = self.model.series.lines().iter().map(|l| l.key.clone()).collect();
        for k in keys {
            if let Err(e) = self.series.reading(&k, hour, &Value::NotRecorded(r.clone())) {
                self.error.get_or_insert(BuildError::Series(e));
            }
        }
        let log = self.gaps.get_or_insert_with(|| self.model.gaps.clone());
        let key = RowKey::new(format!("gap:{}", log.len()));
        let cells = vec![Cell::Int(i64::from(hour)), Cell::Empty, Cell::Text(TextValue::Known(Text::new(r.as_str()).expect("checked reason")))];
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

    pub fn finish(self) -> Result<TimeChartDelta, BuildError> {
        if let Some(e) = self.error {
            return Err(e);
        }
        let gaps = self.gaps.as_ref().unwrap_or(&self.model.gaps);
        let (first, last) = (gaps.column(col::FIRST).unwrap_or_default(), gaps.column(col::LAST).unwrap_or_default());
        let spans: Vec<(i64, Option<i64>)> = gaps.rows().filter_map(|r| Some((r.cells[first].int()?, r.cells[last].int()))).collect();
        if let Some((key, hour)) = self.readings.iter().find(|(_, h)| spans.iter().any(|&(a, z)| i64::from(*h) >= a && z.is_none_or(|z| i64::from(*h) <= z))) {
            return Err(BuildError::ReadingInGap { key: key.clone(), hour: *hour });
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
        Ok(ChartSpec { form, interpolation, measure, format, unit, span, axis, end_labels, legend, area, followed })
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

    pub fn decode_keyframe(r: &mut Reader<'_>, find: &dyn Fn(u64) -> Option<Arc<widget_core::model::series::Block>>) -> Result<Self, CodecError> {
        Ok(TimeChartModel {
            spec: Spec::decode(r)?,
            looks: Table::decode(r)?,
            series: Series::decode_keyframe(r, find)?,
            markers: Log::decode(r)?,
            gaps: Log::decode(r)?,
        })
    }
}
