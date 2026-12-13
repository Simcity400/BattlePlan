use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use widget_data::model::{Cell, Codec, CodecError, Column, DeltaError, Model, Paint, Reader, Refusal, Row, RowKey, Spec, Table, TableDelta, TableError, Valid, Writer};
use widget_data::value::{Direction, Reason, Text, compare_rows, ranks_zero};
use widget_data::{Art, Fixed, Format, TextValue, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    Race,
    Shares,
    Stacked,
    Paired,
    StackedPair,
    Split,
    Net,
}

const FORMS: &[Form] = &[Form::Race, Form::Shares, Form::Stacked, Form::Paired, Form::StackedPair, Form::Split, Form::Net];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AxisChoice {
    Auto,
    On,
    Off,
}

const AXES: &[AxisChoice] = &[AxisChoice::Auto, AxisChoice::On, AxisChoice::Off];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Head {
    Name,
    Left,
    Right,
    Ratio,
}

const HEADS: &[Head] = &[Head::Name, Head::Left, Head::Right, Head::Ratio];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RatioTone {
    Neutral,
    HigherIsBetter,
}

const TONES: &[RatioTone] = &[RatioTone::Neutral, RatioTone::HigherIsBetter];

fn tag_of<T: PartialEq>(all: &[T], it: &T) -> u8 {
    all.iter().position(|x| x == it).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX)
}

fn of_tag<T: Copy>(all: &[T], tag: u8) -> Result<T, CodecError> {
    all.get(usize::from(tag)).copied().ok_or(CodecError::BadTag(tag))
}

#[derive(Clone, Debug, PartialEq)]
pub struct BarsSpec {
    pub form: Form,
    pub axis: AxisChoice,
    pub scale_max: Option<Fixed>,
    pub axis_format: Format,
    pub unit: Option<Arc<str>>,
    pub caption: Option<TextValue>,
    pub caption_right: Option<Arc<str>>,
    pub left_header: Option<Arc<str>>,
    pub right_header: Option<Arc<str>>,
    pub readout_header: Option<Arc<str>>,
    pub ranks: bool,
    pub top: Option<u32>,
    pub followed: Option<RowKey>,
    pub emphasis: bool,
    pub cues: bool,
    pub unranked: Option<Arc<str>>,
    pub unsplit: Option<Arc<str>>,
    pub empty: Option<widget_data::body::Empty>,
    pub warnings: Arc<[Arc<str>]>,
    pub info: Option<Arc<str>>,
    pub hatched: Arc<[Arc<str>]>,
    pub counts: bool,
    pub segment_labels: bool,
    pub name_header: Option<Arc<str>>,
    pub bar_header: Option<(Arc<str>, Arc<str>)>,
    pub ratio: Option<(RatioTone, u8)>,
    pub order: Option<Head>,
    pub foot: Option<Arc<str>>,
    pub balance: bool,
    pub tracks: bool,
    pub drill: Option<widget_data::Drillable>,
    pub total: Option<widget_data::frame::Total>,
    pub legend: widget_data::legend_at::LegendAt,
    pub hidden: Arc<[Arc<str>]>,
    pub named_parts: Arc<[Arc<str>]>,
    pub own_parts: bool,
    pub part_art: Vec<(Arc<str>, Art)>,
    pub kept: Option<widget_data::drill::Kept>,
    pub counted: Option<(u32, u32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BarsModel {
    pub hour: i32,
    pub spec: Spec<BarsSpec>,
    pub rows: Table,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct BarsDelta {
    pub hour: Option<i32>,
    pub spec: Option<BarsSpec>,
    pub rows: TableDelta,
}

impl Model for BarsModel {
    type Delta = BarsDelta;

    fn diff(&self, next: &Self) -> BarsDelta {
        BarsDelta { hour: (self.hour != next.hour).then_some(next.hour), spec: self.spec.diff(&next.spec), rows: self.rows.diff(&next.rows) }
    }

    fn change(&mut self, d: &BarsDelta) -> Result<(), DeltaError> {
        self.rows.change(&d.rows)?;
        if let Some(h) = d.hour {
            self.hour = h;
        }
        self.spec.change(&d.spec)
    }

    fn check(&self) -> Result<(), Refusal> {
        check(self.spec.0.form, &self.rows).and_then(|()| check_parts(&self.spec.0, self.rows.columns())).map_err(Refusal::from)
    }

    fn admits(&self, d: &BarsDelta) -> Result<(), Refusal> {
        let spec = d.spec.as_ref().unwrap_or(&self.spec.0);
        admits(spec.form, &self.rows, self.spec.0.form, &d.rows).map_err(Refusal::from)?;
        check_parts(spec, d.rows.reset.as_ref().unwrap_or(&self.rows).columns()).map_err(Refusal::from)
    }
}

fn check_parts(spec: &BarsSpec, columns: &[Column]) -> Result<(), BuildError> {
    match spec.hatched.iter().chain(spec.named_parts.iter()).find(|k| !k.starts_with(col::PART) || !columns.iter().any(|c| c.key == **k)) {
        Some(k) => Err(BuildError::UnknownPart(k.clone())),
        None => Ok(()),
    }
}

impl From<BuildError> for Refusal {
    fn from(e: BuildError) -> Refusal {
        let said = Refusal::new(e.to_string());
        match e {
            BuildError::DuplicateKey(row) => said.row(row),
            BuildError::Negative { row, column, .. } => said.row(row).column(column),
            BuildError::DuplicateColumn(column) | BuildError::UnknownPart(column) => said.column(column),
            BuildError::MissingColumn { column, .. } => said.column(column),
            BuildError::WrongForm { .. } | BuildError::BlankLabel => said,
            BuildError::Refused(r) => r,
        }
    }
}

pub mod col {
    pub const NAME: &str = "name";
    pub const ART: &str = "art";
    pub const PAINT: &str = "paint";
    pub const SECTION: &str = "section";
    pub const ACTION: &str = "action";
    pub const COUNTRY: &str = "country";
    pub const SHORT: &str = "short";
    pub const RANK: &str = "rank";
    pub const VALUE: &str = "value";
    pub const TARGET: &str = "target";
    pub const READOUT: &str = "readout";
    pub const READOUT_NOTE: &str = "readout.note";
    pub const STATUS: &str = "status";
    pub const SHORTFALL: &str = "readout.shortfall";
    pub const WHOLE: &str = "whole";
    pub const LEFT: &str = "left";
    pub const RIGHT: &str = "right";
    pub const OPP: &str = "opp";
    pub const OPP_NAME: &str = "opp.name";
    pub const OPP_ART: &str = "opp.art";
    pub const OPP_PAINT: &str = "opp.paint";
    pub const OPP_VALUE: &str = "opp.value";
    pub const IN: &str = "in";
    pub const OUT: &str = "out";
    pub const CAPTION: &str = "caption";
    pub const PART: &str = "part:";
    pub const FACT: &str = "fact:";

    pub fn fact(k: usize) -> String {
        format!("{FACT}{k}")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Who {
    pub name: TextValue,
    pub paint: Option<Paint>,
    pub art: Option<Art>,
}

pub const NO_NAME: &str = "This recording does not hold this name";

impl Who {
    pub fn new(name: TextValue, paint: Paint) -> Self {
        Self { name, paint: Some(paint), art: None }
    }

    pub fn unpainted(name: TextValue) -> Self {
        Self { name, paint: None, art: None }
    }

    pub fn named(name: &str, paint: Paint) -> Self {
        let reason = Reason::new(NO_NAME).expect("fixed reason");
        Self::new(TextValue::from_option(Some(name), reason), paint)
    }

    pub fn art(self, art: Art) -> Self {
        Self { art: Some(art), ..self }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PartSpec {
    pub key: Arc<str>,
    pub label: Arc<str>,
    pub paint: Paint,
    pub hatched: bool,
}

impl PartSpec {
    pub fn new(key: impl Into<Arc<str>>, label: impl Into<Arc<str>>, paint: Paint) -> Self {
        Self { key: key.into(), label: label.into(), paint, hatched: false }
    }

    pub fn hatched(self) -> Self {
        Self { hatched: true, ..self }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Readout {
    pub primary: TextValue,
    pub note: Option<TextValue>,
    pub shortfall: Option<TextValue>,
}

impl Readout {
    pub fn of(primary: TextValue) -> Self {
        Readout { primary, note: None, shortfall: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    DuplicateKey(RowKey),
    WrongForm { form: Form, call: &'static str },
    UnknownPart(Arc<str>),
    DuplicateColumn(Arc<str>),
    MissingColumn { form: Form, column: &'static str },
    Negative { form: Form, row: RowKey, column: Arc<str> },
    BlankLabel,
    Refused(Refusal),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::DuplicateKey(k) => write!(f, "two bars rows share the key {k:?}"),
            BuildError::WrongForm { form, call } => write!(f, "{call} does not apply to {form:?} bars"),
            BuildError::UnknownPart(p) => write!(f, "part {p:?} was not declared"),
            BuildError::DuplicateColumn(c) => write!(f, "the column {c:?} is declared twice"),
            BuildError::MissingColumn { form, column } => write!(f, "{form:?} bars need the column {column:?}"),
            BuildError::Negative { form, row, column } => write!(f, "row {row:?} holds a negative {column:?}, which {form:?} bars cannot draw"),
            BuildError::BlankLabel => f.write_str("a section label is blank"),
            BuildError::Refused(r) => write!(f, "{r}"),
        }
    }
}

impl std::error::Error for BuildError {}

struct PendingFact {
    row: usize,
    label: Arc<str>,
    cell: Cell,
    format: Option<Format>,
}

pub struct BarsBuilder {
    hour: i32,
    spec: BarsSpec,
    table: Table,
    error: Option<BuildError>,
    sort: Option<Direction>,
    split: bool,
    facts: Vec<PendingFact>,
}

pub const NO_PARTS: &str = "The breakdown is not recorded: no parts are declared for it.";
pub const LOWER_BOUND: &str = "known only as a lower bound";

pub fn lower_bounds<'a>(values: impl Iterator<Item = &'a Value> + Clone) -> usize {
    let mut top: Option<(Fixed, usize)> = None;
    for m in values.clone().filter_map(Value::measured) {
        top = match top {
            Some((t, n)) if m < t => Some((t, n)),
            Some((t, n)) if m == t => Some((t, n + 1)),
            _ => Some((m, 1)),
        };
    }
    let open = |m: Fixed| top.is_some_and(|(t, n)| m < t || n > 1);
    values.filter(|v| v.kind() == widget_data::ValueKind::AtLeast).filter(|v| v.measured().is_some_and(open)).count()
}

pub struct RowMut<'a> {
    b: &'a mut BarsBuilder,
    row: Option<usize>,
}

impl RowMut<'_> {
    fn set(self, key: &str, cell: Cell, call: &'static str) -> Self {
        match (self.row, self.b.table.column(key)) {
            (Some(r), Some(c)) => self.b.table.set(r, c, cell),
            (Some(_), None) => self.b.fail(BuildError::WrongForm { form: self.b.spec.form, call }),
            (None, _) => {}
        }
        self
    }

    pub fn target(self, need: Value) -> Self {
        self.set(col::TARGET, Cell::Value(need), "target")
    }

    pub fn pair_art(self, art: Art) -> Self {
        self.set(col::OPP_ART, Cell::Art(art), "pair_art")
    }

    pub fn readout(self, readout: Readout) -> Self {
        let mut me = self.set(col::READOUT, Cell::Text(readout.primary), "readout");
        if let Some(note) = readout.note {
            me = me.set(col::READOUT_NOTE, Cell::Text(note), "readout note");
        }
        if let Some(short) = readout.shortfall {
            me = me.set(col::SHORTFALL, Cell::Text(short), "readout shortfall");
        }
        me
    }

    pub fn parts(self, values: impl IntoIterator<Item = (Arc<str>, Value)>) -> Self {
        let Some(row) = self.row else { return self };
        for (part, value) in values {
            let col_idx = self.b.table.columns().iter().position(|c| c.key.strip_prefix(col::PART) == Some(&*part));
            match col_idx {
                Some(c) => self.b.table.set(row, c, Cell::Value(value)),
                None => self.b.fail(BuildError::UnknownPart(part)),
            }
        }
        self
    }

    pub fn detail(self, detail: &str) -> Self {
        let cell = Text::new(detail).ok().map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
        self.set(col::ACTION, cell, "detail")
    }

    pub fn country(self, tag: &str) -> Self {
        let cell = Text::new(tag).ok().map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
        self.set(col::COUNTRY, cell, "country")
    }

    pub fn short(self, short: &str) -> Self {
        let cell = Text::new(short).ok().map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
        self.set(col::SHORT, cell, "short")
    }

    pub fn in_out(self, inflow: Value, outflow: Value) -> Self {
        self.set(col::IN, Cell::Value(inflow), "in_out").set(col::OUT, Cell::Value(outflow), "in_out")
    }

    pub fn caption(self, caption: TextValue) -> Self {
        self.set(col::CAPTION, Cell::Text(caption), "caption")
    }

    pub fn status(self, status: TextValue) -> Self {
        self.set(col::STATUS, Cell::Text(status), "status")
    }

    pub fn fact(self, label: &str, text: TextValue) -> Self {
        if let Some(row) = self.row {
            self.b.add_fact(row, label, Cell::Text(text), None);
        }
        self
    }

    pub fn fact_value(self, label: &str, value: Value, format: Format) -> Self {
        if let Some(row) = self.row {
            self.b.add_fact(row, label, Cell::Value(value), Some(format));
        }
        self
    }
}

pub fn incomplete(n: usize, why: &str) -> String {
    if n == 1 { format!("The ranking is incomplete: 1 contender is {why}.") } else { format!("The ranking is incomplete: {n} contenders are {why}.") }
}

fn own_columns(form: Form) -> &'static [&'static str] {
    match form {
        Form::Race => &[col::VALUE, col::TARGET, col::READOUT, col::READOUT_NOTE, col::SHORTFALL],
        Form::Shares | Form::Stacked => &[col::WHOLE, col::READOUT],
        Form::Paired | Form::StackedPair => &[col::LEFT, col::RIGHT, col::READOUT],
        Form::Split => &[col::VALUE, col::OPP, col::OPP_NAME, col::OPP_ART, col::OPP_PAINT, col::OPP_VALUE],
        Form::Net => &[col::VALUE, col::IN, col::OUT, col::CAPTION],
    }
}

fn unsigned(form: Form, column: &str) -> bool {
    let measured = column.starts_with(col::PART);
    measured
        || match form {
            Form::Race => column == col::VALUE || column == col::TARGET,
            Form::Shares | Form::Stacked => false,
            Form::Paired | Form::StackedPair => column == col::LEFT || column == col::RIGHT,
            Form::Split => column == col::VALUE || column == col::OPP_VALUE,
            Form::Net => false,
        }
}

pub fn check_columns(form: Form, columns: &[Column]) -> Result<(), BuildError> {
    let mut seen = HashSet::with_capacity(columns.len());
    for c in columns {
        if !seen.insert(&*c.key) {
            return Err(BuildError::DuplicateColumn(c.key.clone()));
        }
    }
    let base = [col::NAME, col::ART, col::PAINT, col::SECTION, col::ACTION, col::RANK];
    match base.iter().chain(own_columns(form)).find(|k| !seen.contains(**k)) {
        Some(column) => Err(BuildError::MissingColumn { form, column }),
        None => Ok(()),
    }
}

pub fn check_cell(form: Form, column: &Column, row: &RowKey, cell: &Cell) -> Result<(), BuildError> {
    let negative = cell.value().and_then(Value::measured).is_some_and(Fixed::is_negative);
    if negative && unsigned(form, &column.key) {
        return Err(BuildError::Negative { form, row: row.clone(), column: column.key.clone() });
    }
    Ok(())
}

fn check_row(form: Form, columns: &[Column], row: &Row) -> Result<(), BuildError> {
    columns.iter().zip(&row.cells).try_for_each(|(c, cell)| check_cell(form, c, &row.key, cell))?;
    if matches!(form, Form::Shares | Form::Stacked) {
        let cells = || columns.iter().zip(&row.cells);
        let negative_whole = cells().any(|(c, cell)| &*c.key == col::WHOLE && cell.value().and_then(Value::measured).is_some_and(Fixed::is_negative));
        let measured_part = cells().any(|(c, cell)| c.key.starts_with(col::PART) && cell.value().and_then(Value::measured).is_some());
        if negative_whole && measured_part {
            return Err(BuildError::Negative { form, row: row.key.clone(), column: Arc::from(col::WHOLE) });
        }
    }
    Ok(())
}

pub fn check(form: Form, t: &Table) -> Result<(), BuildError> {
    check_columns(form, t.columns())?;
    t.rows().iter().try_for_each(|r| check_row(form, t.columns(), r))
}

fn admits(form: Form, t: &Table, was: Form, d: &TableDelta) -> Result<(), BuildError> {
    let base = d.reset.as_ref().unwrap_or(t);
    match &d.reset {
        Some(reset) => check(form, reset)?,
        None => check_columns(form, base.columns())?,
    }
    let mut changed: HashMap<&RowKey, Vec<(usize, &Cell)>> = HashMap::new();
    for (k, c, cell) in &d.cells {
        if let Ok(c) = usize::try_from(*c) {
            changed.entry(k).or_default().push((c, cell));
        }
    }
    let removed: HashSet<&RowKey> = d.removed.iter().collect();
    let after = |r: &Row| {
        let mut r = r.clone();
        for &(c, cell) in changed.get(&r.key).into_iter().flatten() {
            if let Some(slot) = r.cells.get_mut(c) {
                *slot = cell.clone();
            }
        }
        r
    };
    let every = d.reset.is_none() && form != was;
    for r in base.rows().iter().filter(|r| !removed.contains(&r.key) && (every || changed.contains_key(&r.key))) {
        check_row(form, base.columns(), &after(r))?;
    }
    d.inserted.iter().try_for_each(|r| check_row(form, base.columns(), &after(r)))
}

fn base_columns() -> Vec<Column> {
    [col::NAME, col::ART, col::PAINT, col::SECTION, col::ACTION, col::COUNTRY, col::SHORT, col::RANK].into_iter().map(|k| Column::new(k, k)).collect()
}

impl BarsBuilder {
    fn with(form: Form, hour: i32, extra: Vec<Column>) -> Self {
        let mut columns = base_columns();
        columns.extend(extra);
        Self {
            hour,
            spec: BarsSpec {
                form,
                axis: AxisChoice::Auto,
                scale_max: None,
                axis_format: Format::Integer,
                unit: None,
                caption: None,
                caption_right: None,
                left_header: None,
                right_header: None,
                readout_header: None,
                ranks: false,
                top: None,
                followed: None,
                emphasis: true,
                cues: true,
                unranked: None,
                unsplit: None,
                empty: None,
                warnings: Arc::from([]),
                info: None,
                hatched: Arc::from([]),
                counts: false,
                segment_labels: true,
                name_header: None,
                bar_header: None,
                ratio: None,
                order: None,
                foot: None,
                balance: false,
                tracks: false,
                drill: None,
                total: None,
                legend: widget_data::legend_at::LegendAt::Top,
                hidden: Arc::from([]),
                named_parts: Arc::from([]),
                own_parts: false,
                part_art: Vec::new(),
                kept: None,
                counted: None,
            },
            table: Table::new(columns),
            error: None,
            sort: None,
            split: false,
            facts: Vec::new(),
        }
    }

    fn add_fact(&mut self, row: usize, label: &str, cell: Cell, format: Option<Format>) {
        self.facts.push(PendingFact { row, label: Arc::from(label), cell, format });
    }

    pub fn fact_of(&mut self, key: &RowKey, label: &Arc<str>, cell: Cell, format: &Format) {
        if let Some(row) = self.table.position(key) {
            let format = matches!(cell, Cell::Value(_)).then(|| format.clone());
            self.facts.push(PendingFact { row, label: label.clone(), cell, format });
        }
    }

    fn place_facts(&mut self) {
        let facts = std::mem::take(&mut self.facts);
        if facts.is_empty() {
            return;
        }
        let mut labels: Vec<(Arc<str>, Option<Format>)> = Vec::new();
        for f in &facts {
            match labels.iter_mut().find(|(l, _)| *l == f.label) {
                Some((_, format)) => {
                    if format.is_none() {
                        format.clone_from(&f.format);
                    }
                }
                None => labels.push((f.label.clone(), f.format.clone())),
            }
        }
        let mut columns = self.table.columns().to_vec();
        let first = columns.len();
        columns.extend(labels.iter().enumerate().map(|(k, (label, format))| Column::new(col::fact(k), label.clone()).format(format.clone().unwrap_or(Format::Integer))));
        let mut table = Table::new(columns);
        for r in self.table.rows() {
            let mut cells = r.cells.to_vec();
            cells.resize(first + labels.len(), Cell::Empty);
            if table.push(r.key.clone(), cells).is_err() {
                self.fail(BuildError::DuplicateKey(r.key.clone()));
                return;
            }
        }
        for f in facts {
            if let Some(k) = labels.iter().position(|(l, _)| *l == f.label) {
                table.set(f.row, first + k, f.cell);
            }
        }
        self.table = table;
    }

    fn with_parts(mut self, parts: &[PartSpec], format: &Format, at: usize) -> Self {
        self.split = true;
        let mut columns = self.table.columns().to_vec();
        let mut seen = HashSet::with_capacity(parts.len());
        for p in parts {
            if !seen.insert(&*p.key) {
                self.fail(BuildError::DuplicateColumn(format!("{}{}", col::PART, p.key).into()));
            }
        }
        let at = at.min(columns.len());
        columns.splice(at..at, Self::part_columns(parts, format));
        self.table = Table::new(columns);
        self.spec.hatched = parts.iter().filter(|p| p.hatched).map(|p| Arc::from(format!("{}{}", col::PART, p.key))).collect();
        self
    }

    fn part_columns(parts: &[PartSpec], format: &Format) -> Vec<Column> {
        parts.iter().map(|p| Column::new(format!("{}{}", col::PART, p.key), p.label.clone()).format(format.clone()).paint(p.paint)).collect()
    }

    pub fn race(hour: i32, label: &str, format: Format) -> Self {
        let mut extra = vec![Column::new(col::VALUE, label).format(format.clone()), Column::new(col::TARGET, "Need").format(format.clone()), Column::new(col::READOUT, "")];
        extra.extend([col::READOUT_NOTE, col::SHORTFALL, col::OPP_ART].into_iter().map(|k| Column::new(k, k)));
        let mut b = Self::with(Form::Race, hour, extra);
        b.spec.axis_format = format;
        b
    }

    pub fn race_with_parts(hour: i32, label: &str, format: Format, parts: &[PartSpec]) -> Self {
        Self::race(hour, label, format.clone()).with_parts(parts, &format, usize::MAX)
    }

    fn shares_like(form: Form, hour: i32, label: &str, format: Format, parts: &[PartSpec]) -> Self {
        let extra = vec![Column::new(col::WHOLE, label).format(format.clone()), Column::new(col::READOUT, "")];
        let b = Self::with(form, hour, extra);
        let at = b.table.columns().len() - 1;
        b.with_parts(parts, &format, at)
    }

    pub fn shares(hour: i32, label: &str, format: Format, parts: &[PartSpec]) -> Self {
        Self::shares_like(Form::Shares, hour, label, format, parts)
    }

    pub fn stacked(hour: i32, label: &str, format: Format, parts: &[PartSpec]) -> Self {
        Self::shares_like(Form::Stacked, hour, label, format, parts)
    }

    fn sides(form: Form, hour: i32, left: &str, right: &str, format: Format) -> Self {
        let extra = vec![
            Column::new(col::LEFT, left).format(format.clone()),
            Column::new(col::RIGHT, right).format(format.clone()),
            Column::new(col::READOUT, ""),
        ];
        let mut b = Self::with(form, hour, extra);
        b.spec.left_header = Some(left.into());
        b.spec.right_header = Some(right.into());
        b.spec.axis_format = format;
        b
    }

    pub fn butterfly(hour: i32, left: &str, right: &str, format: Format) -> Self {
        Self::sides(Form::Paired, hour, left, right, format)
    }

    pub fn stacked_pair(hour: i32, top: &str, bottom: &str, format: Format) -> Self {
        Self::sides(Form::StackedPair, hour, bottom, top, format)
    }

    pub fn opponents(hour: i32, label: &str, format: Format) -> Self {
        let extra = vec![
            Column::new(col::VALUE, label).format(format.clone()),
            Column::new(col::OPP, col::OPP),
            Column::new(col::OPP_NAME, col::OPP_NAME),
            Column::new(col::OPP_ART, col::OPP_ART),
            Column::new(col::OPP_PAINT, col::OPP_PAINT),
            Column::new(col::OPP_VALUE, label).format(format.clone()),
        ];
        let mut b = Self::with(Form::Split, hour, extra);
        b.spec.axis_format = format;
        b
    }

    pub fn net(hour: i32, label: &str, format: Format, pair: (&str, &str), pair_format: Format) -> Self {
        let extra = vec![
            Column::new(col::VALUE, label).format(format.clone()),
            Column::new(col::IN, pair.0).format(pair_format.clone()),
            Column::new(col::OUT, pair.1).format(pair_format),
            Column::new(col::CAPTION, col::CAPTION),
        ];
        let mut b = Self::with(Form::Net, hour, extra);
        b.spec.axis_format = format;
        b
    }

    fn fail(&mut self, e: BuildError) {
        self.error.get_or_insert(e);
    }

    fn base(&mut self, key: &str, who: &Who) -> Option<usize> {
        let mut cells = vec![Cell::Empty; self.table.columns().len()];
        let at = |k: &str| self.table.column(k).expect("base column");
        cells[at(col::NAME)] = Cell::Text(who.name.clone());
        cells[at(col::ART)] = who.art.clone().map_or(Cell::Empty, Cell::Art);
        cells[at(col::PAINT)] = who.paint.map_or(Cell::Empty, Cell::Paint);
        match self.table.push(RowKey::from(key), cells) {
            Ok(i) => Some(i),
            Err(TableError::DuplicateKey) => {
                self.fail(BuildError::DuplicateKey(RowKey::from(key)));
                None
            }
            Err(TableError::Width) => None,
        }
    }

    fn need(&mut self, forms: &[Form], call: &'static str) -> bool {
        let ok = forms.contains(&self.spec.form);
        if !ok {
            self.fail(BuildError::WrongForm { form: self.spec.form, call });
        }
        ok
    }

    pub fn row(&mut self, key: &str, who: Who, value: Value) -> RowMut<'_> {
        let row = if self.need(&[Form::Race, Form::Net], "row") { self.base(key, &who) } else { None };
        RowMut { b: self, row }.set(col::VALUE, Cell::Value(value), "row")
    }

    pub fn share_row(&mut self, key: &str, who: Who, whole: Value, parts: impl IntoIterator<Item = (Arc<str>, Value)>) -> RowMut<'_> {
        let row = if self.need(&[Form::Shares, Form::Stacked], "share_row") { self.base(key, &who) } else { None };
        RowMut { b: self, row }.set(col::WHOLE, Cell::Value(whole), "share_row").parts(parts)
    }

    pub fn sides_row(&mut self, key: &str, who: Who, left: Value, right: Value) -> RowMut<'_> {
        let row = if self.need(&[Form::Paired, Form::StackedPair], "sides_row") { self.base(key, &who) } else { None };
        RowMut { b: self, row }.set(col::LEFT, Cell::Value(left), "sides_row").set(col::RIGHT, Cell::Value(right), "sides_row")
    }

    pub fn pair_row(&mut self, key: &str, left: Option<(Who, Value)>, right: Option<(&str, Who, Value)>) -> RowMut<'_> {
        if !self.need(&[Form::Split], "pair_row") {
            return RowMut { b: self, row: None };
        }
        let blank = Who::new(TextValue::NotApplicable(Reason::new(NO_NAME).expect("fixed reason")), Paint::Series(0));
        let row = self.base(key, left.as_ref().map_or(&blank, |(w, _)| w));
        let mut r = RowMut { b: self, row };
        if let Some((_, v)) = left {
            r = r.set(col::VALUE, Cell::Value(v), "pair_row");
        }
        if let Some((k, w, v)) = right {
            r = r
                .set(col::OPP, Cell::Key(RowKey::from(k)), "pair_row")
                .set(col::OPP_NAME, Cell::Text(w.name), "pair_row")
                .set(col::OPP_ART, w.art.map_or(Cell::Empty, Cell::Art), "pair_row")
                .set(col::OPP_PAINT, w.paint.map_or(Cell::Empty, Cell::Paint), "pair_row")
                .set(col::OPP_VALUE, Cell::Value(v), "pair_row");
        }
        r
    }

    pub fn section(&mut self, key: &str, label: &str) -> &mut Self {
        let Ok(text) = Text::new(label) else {
            self.fail(BuildError::BlankLabel);
            return self;
        };
        let mut cells = vec![Cell::Empty; self.table.columns().len()];
        let at = |k: &str| self.table.column(k).expect("base column");
        cells[at(col::NAME)] = Cell::Text(TextValue::Known(text.clone()));
        cells[at(col::SECTION)] = Cell::Text(TextValue::Known(text));
        if self.table.push(RowKey::from(key), cells).is_err() {
            self.fail(BuildError::DuplicateKey(RowKey::from(key)));
        }
        self
    }

    pub fn unit(&mut self, unit: &str) -> &mut Self {
        self.spec.unit = Some(unit.into());
        self
    }

    pub fn info(&mut self, line: &str) -> &mut Self {
        self.spec.info = Some(line.into());
        self
    }

    pub fn caption(&mut self, caption: TextValue, right: Option<&str>) -> &mut Self {
        self.spec.caption = Some(caption);
        self.spec.caption_right = right.map(Into::into);
        self
    }

    pub fn status(&mut self, label: &str) -> &mut Self {
        if self.table.len() > 0 || self.table.column(col::STATUS).is_some() {
            self.fail(BuildError::DuplicateColumn(col::STATUS.into()));
            return self;
        }
        let mut columns = self.table.columns().to_vec();
        columns.push(Column::new(col::STATUS, label));
        self.table = Table::new(columns);
        self
    }

    pub fn noted(&mut self) -> &mut Self {
        if self.table.column(col::READOUT).is_some() && self.table.column(col::READOUT_NOTE).is_none() {
            let mut columns = self.table.columns().to_vec();
            columns.push(Column::new(col::READOUT_NOTE, col::READOUT_NOTE));
            self.table = Table::new(columns);
        }
        self
    }

    pub fn name_header(&mut self, header: &str) -> &mut Self {
        self.spec.name_header = Some(header.into());
        self
    }

    pub fn bar_header(&mut self, full: &str, short: &str) -> &mut Self {
        self.spec.bar_header = Some((full.into(), short.into()));
        self
    }

    pub fn ratio(&mut self, tone: RatioTone, decimals: u8) -> &mut Self {
        self.spec.ratio = Some((tone, decimals));
        self
    }

    pub fn ordered_by(&mut self, head: Head) -> &mut Self {
        self.spec.order = Some(head);
        self
    }

    pub fn foot(&mut self, text: &str) -> &mut Self {
        self.spec.foot = Some(text.into());
        self
    }

    pub fn balance(&mut self) -> &mut Self {
        self.spec.balance = true;
        self
    }

    pub fn tracks(&mut self) -> &mut Self {
        self.spec.tracks = true;
        self
    }

    pub fn readout_header(&mut self, header: &str) -> &mut Self {
        self.spec.readout_header = Some(header.into());
        self
    }

    pub fn axis(&mut self, axis: AxisChoice) -> &mut Self {
        self.spec.axis = axis;
        self
    }

    pub fn scale_max(&mut self, max: Fixed) -> &mut Self {
        self.spec.scale_max = Some(max);
        self
    }

    pub fn ranked(&mut self) -> &mut Self {
        self.spec.ranks = true;
        self
    }

    pub fn counted(&mut self) -> &mut Self {
        self.spec.counts = true;
        self
    }

    pub fn unlabelled(&mut self) -> &mut Self {
        self.spec.segment_labels = false;
        self
    }

    pub fn top(&mut self, n: u32) -> &mut Self {
        self.spec.top = Some(n);
        self
    }

    pub fn counted_of(&mut self, top: u32, of: u32) -> &mut Self {
        self.spec.counted = Some((top, of));
        self
    }

    pub fn legend(&mut self, at: widget_data::legend_at::LegendAt) -> &mut Self {
        self.spec.legend = at;
        self
    }

    pub fn hidden(&mut self, ids: &[Arc<str>]) -> &mut Self {
        self.spec.hidden = ids.into();
        self
    }

    pub fn kept(&mut self, kept: widget_data::drill::Kept) -> &mut Self {
        self.spec.kept = Some(kept);
        self
    }

    pub fn own_parts(&mut self, art: Vec<(Arc<str>, Art)>) -> &mut Self {
        self.spec.own_parts = true;
        self.spec.part_art = art;
        self
    }

    pub fn part_art(&mut self, art: Vec<(Arc<str>, Art)>) -> &mut Self {
        self.spec.part_art = art;
        self
    }

    pub fn unsplit(&mut self, why: &str) -> &mut Self {
        self.spec.unsplit = Some(why.into());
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

    pub fn warn(&mut self, warning: &str) -> &mut Self {
        if !self.spec.warnings.iter().any(|w| &**w == warning) {
            let mut warnings = self.spec.warnings.to_vec();
            warnings.push(warning.into());
            self.spec.warnings = warnings.into();
        }
        self
    }

    pub fn unranked(&mut self, why: &str) -> &mut Self {
        self.spec.unranked = Some(why.into());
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

    pub fn cues(&mut self, on: bool) -> &mut Self {
        self.spec.cues = on;
        self
    }

    pub fn sorted(&mut self, direction: Direction) -> &mut Self {
        self.sort = Some(direction);
        self
    }

    pub fn build(self) -> Result<Valid<BarsModel>, BuildError> {
        Valid::new(self.finish()?).map_err(BuildError::Refused)
    }

    fn keep_followed_beyond_top(&mut self) {
        let Some(top) = self.spec.top.filter(|&n| n > 0) else { return };
        let Some(followed) = self.spec.followed.as_ref().and_then(|key| self.table.position(key)) else { return };
        let section = self.table.column(col::SECTION).expect("section column");
        let heading = |i| !matches!(self.table.cell(i, section), Cell::Empty);
        let Some(last) = (0..followed).filter(|&i| !heading(i)).nth(top as usize - 1) else { return };
        let followed_heading = (last + 1..followed).rfind(|&i| heading(i));
        let removed: Vec<_> = (last + 1..self.table.len()).filter(|&i| i != followed && Some(i) != followed_heading).collect();
        let of = (0..self.table.len()).filter(|&i| !heading(i)).count();
        self.table.apply_sorted(&removed, Vec::new(), Vec::new());
        self.spec.counted = Some((top, u32::try_from(of).unwrap_or(u32::MAX)));
        self.spec.top = None;
    }

    pub fn finish(mut self) -> Result<BarsModel, BuildError> {
        self.place_facts();
        if let Some(e) = self.error {
            return Err(e);
        }
        check(self.spec.form, &self.table)?;
        if self.split && self.spec.unsplit.is_none() && !self.table.columns().iter().any(|c| c.key.starts_with(col::PART)) {
            self.spec.unsplit = Some(NO_PARTS.into());
        }
        if let (Some(direction), Some(v)) = (self.sort, self.table.column(col::VALUE).or_else(|| self.table.column(col::WHOLE))) {
            let empty = Value::NotApplicable(Reason::new(NO_NAME).expect("fixed reason"));
            let section = self.table.column(col::SECTION).expect("section column");
            let has_sections = self.table.rows().iter().any(|r| !matches!(r.cells[section], Cell::Empty));
            fn row_name(r: &Row) -> &str {
                r.cells.first().and_then(Cell::text).and_then(TextValue::text).map_or("", |t| t.as_str())
            }
            if has_sections {
                let mut groups: HashMap<RowKey, (usize, bool)> = HashMap::with_capacity(self.table.len());
                let mut group = 0usize;
                for r in self.table.rows() {
                    let heading = !matches!(r.cells[section], Cell::Empty);
                    group += usize::from(heading);
                    groups.insert(r.key.clone(), (group, heading));
                }
                self.table.sort_by(|a, b| {
                    let ((ga, ha), (gb, hb)) = (groups[&a.key], groups[&b.key]);
                    let (va, vb) = (a.cells[v].value().unwrap_or(&empty), b.cells[v].value().unwrap_or(&empty));
                    ga.cmp(&gb).then(hb.cmp(&ha)).then_with(|| compare_rows((va, row_name(a), &a.key), (vb, row_name(b), &b.key), direction))
                });
            } else {
                let ordered = self.table.rows().is_sorted_by(|a, b| {
                    let (va, vb) = (a.cells[v].value().unwrap_or(&empty), b.cells[v].value().unwrap_or(&empty));
                    compare_rows((va, row_name(a), &a.key), (vb, row_name(b), &b.key), direction).is_le()
                });
                if !ordered {
                    self.table.sort_by(|a, b| {
                        let (va, vb) = (a.cells[v].value().unwrap_or(&empty), b.cells[v].value().unwrap_or(&empty));
                        compare_rows((va, row_name(a), &a.key), (vb, row_name(b), &b.key), direction)
                    });
                }
            }
            let data = |r: &Row| matches!(r.cells[section], Cell::Empty);
            if self.spec.top.is_some() && !ranks_zero(direction, self.table.rows().iter().filter(|&r| data(r)).filter_map(|r| r.cells[v].value())) {
                let mut rows: Vec<&Row> = self.table.rows().iter().filter(|&r| data(r)).collect();
                let followed = self.spec.followed.clone();
                let missing = Value::NotApplicable(Reason::new(NO_NAME).expect("fixed reason"));
                let own = self.spec.empty.clone();
                let nothing = widget_data::value::keep_places(&mut rows, own.as_ref().map_or(widget_data::body::NOTHING_RANKED, widget_data::body::Empty::label), |r| followed.as_ref() == Some(&r.key), |r| widget_data::value::Place::of([r.cells[v].value().unwrap_or(&missing)]));
                let kept_keys: HashSet<RowKey> = rows.iter().map(|r| r.key.clone()).collect();
                let mut kept = Table::new(self.table.columns().to_vec());
                for r in self.table.rows() {
                    if nothing.is_some() || data(r) && !kept_keys.contains(&r.key) {
                        continue;
                    }
                    kept.push(r.key.clone(), r.cells.clone()).map_err(|_| BuildError::DuplicateKey(r.key.clone()))?;
                }
                self.table = kept;
                if let Some(nothing) = nothing {
                    self.spec.empty = Some(match own {
                        Some(own) if own.label() == nothing.label() => own,
                        _ => nothing,
                    });
                }
            }
            let unread = (0..self.table.len()).filter(|&i| matches!(self.table.cell(i, section), Cell::Empty) && self.table.cell(i, v).value().is_some_and(|x| matches!(x, Value::NotRecorded(_) | Value::Pending(_)))).count();
            if self.spec.unranked.is_none() && unread > 0 {
                self.spec.unranked = Some(incomplete(unread, "not recorded").into());
            }
            let mut open = 0;
            let mut start = 0;
            for end in (0..self.table.len()).filter(|&i| !matches!(self.table.cell(i, section), Cell::Empty)).chain([self.table.len()]) {
                open += lower_bounds((start..end).filter_map(|i| self.table.cell(i, v).value()));
                start = end + 1;
            }
            if self.spec.unranked.is_none() && open > 0 {
                self.spec.unranked = Some(incomplete(open, LOWER_BOUND).into());
            }
            if self.spec.ranks && self.spec.unranked.is_none() && !matches!(self.spec.form, Form::Shares | Form::Stacked) {
                let rank = self.table.column(col::RANK).expect("rank column");
                let mut last: Option<(Option<Fixed>, i64)> = None;
                let mut place = 0i64;
                for i in 0..self.table.len() {
                    if !matches!(self.table.cell(i, section), Cell::Empty) {
                        last = None;
                        place = 0;
                        continue;
                    }
                    place += 1;
                    let measured = self.table.cell(i, v).value().and_then(Value::measured);
                    let shown = match (last, measured) {
                        (_, None) => None,
                        (Some((Some(prev), r)), Some(m)) if prev == m => Some(r),
                        (_, Some(_)) => Some(place),
                    };
                    if let Some(r) = shown {
                        self.table.set(i, rank, Cell::Int(r));
                    }
                    last = shown.map(|r| (measured, r));
                }
            }
        }
        self.keep_followed_beyond_top();
        Ok(BarsModel { hour: self.hour, spec: Spec(self.spec), rows: self.table })
    }
}

impl Codec for BarsSpec {
    fn encode(&self, w: &mut Writer) {
        w.u8(FORMS.iter().position(|f| *f == self.form).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX));
        w.u8(AXES.iter().position(|f| *f == self.axis).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX));
        w.opt(&self.scale_max, |w, f| f.encode(w));
        self.axis_format.encode(w);
        w.opt(&self.caption, |w, t| t.encode(w));
        for s in [&self.unit, &self.caption_right, &self.left_header, &self.right_header, &self.readout_header] {
            w.opt(s, |w, s| w.str(s));
        }
        w.bool(self.ranks);
        w.opt(&self.top, |w, t| w.u64(u64::from(*t)));
        w.opt(&self.followed, |w, k| k.encode(w));
        w.bool(self.emphasis);
        w.bool(self.cues);
        w.opt(&self.unranked, |w, s| w.str(s));
        w.opt(&self.unsplit, |w, s| w.str(s));
        w.opt(&self.empty, |w, e| e.encode(w));
        w.list(&self.warnings, |w, s| w.str(s));
        w.opt(&self.info, |w, s| w.str(s));
        w.list(&self.hatched, |w, s| w.str(s));
        w.bool(self.counts);
        w.bool(self.segment_labels);
        w.opt(&self.name_header, |w, s| w.str(s));
        w.opt(&self.bar_header, |w, (full, short)| {
            w.str(full);
            w.str(short);
        });
        w.opt(&self.ratio, |w, (t, decimals)| {
            w.u8(tag_of(TONES, t));
            w.u8(*decimals);
        });
        w.opt(&self.order, |w, h| w.u8(tag_of(HEADS, h)));
        w.opt(&self.foot, |w, s| w.str(s));
        w.bool(self.balance);
        w.bool(self.tracks);
        w.opt(&self.drill, |w, d| d.encode(w));
        w.opt(&self.total, |w, t| t.encode(w));
        self.legend.encode(w);
        w.list(&self.hidden, |w, id| w.str(id));
        w.list(&self.named_parts, |w, id| w.str(id));
        w.bool(self.own_parts);
        w.list(&self.part_art, |w, (key, art)| {
            w.str(key);
            art.encode(w);
        });
        w.opt(&self.kept, |w, k| {
            w.list(&k.opened, |w, id| w.str(id));
            w.list(&k.colours, |w, (id, c)| {
                w.str(id);
                w.u8(*c);
            });
        });
        w.opt(&self.counted, |w, &(top, of)| {
            w.u64(u64::from(top));
            w.u64(u64::from(of));
        });
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let tag = r.u8()?;
        let form = *FORMS.get(usize::from(tag)).ok_or(CodecError::BadTag(tag))?;
        let tag = r.u8()?;
        let axis = *AXES.get(usize::from(tag)).ok_or(CodecError::BadTag(tag))?;
        let scale_max = r.opt(Fixed::decode)?;
        let axis_format = Format::decode(r)?;
        let caption = r.opt(TextValue::decode)?;
        let unit = r.opt(Reader::str)?;
        let caption_right = r.opt(Reader::str)?;
        let left_header = r.opt(Reader::str)?;
        let right_header = r.opt(Reader::str)?;
        let readout_header = r.opt(Reader::str)?;
        let ranks = r.bool()?;
        let top = r.opt(|r| u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber))?;
        let followed = r.opt(RowKey::decode)?;
        let emphasis = r.bool()?;
        let cues = r.bool()?;
        let unranked = r.opt(Reader::str)?;
        let unsplit = r.opt(Reader::str)?;
        let empty = r.opt(widget_data::body::Empty::decode)?;
        let warnings = r.list(Reader::str)?.into();
        let info = r.opt(Reader::str)?;
        let hatched = r.list(Reader::str)?.into();
        let counts = r.bool()?;
        let segment_labels = r.bool()?;
        let name_header = r.opt(Reader::str)?;
        let bar_header = r.opt(|r| Ok((r.str()?, r.str()?)))?;
        let ratio = r.opt(|r| Ok((of_tag(TONES, r.u8()?)?, r.u8()?)))?;
        let order = r.opt(|r| of_tag(HEADS, r.u8()?))?;
        let foot = r.opt(Reader::str)?;
        let balance = r.bool()?;
        let tracks = r.bool()?;
        let drill = r.opt(widget_data::Drillable::decode)?;
        let total = r.opt(widget_data::frame::Total::decode)?;
        let legend = widget_data::legend_at::LegendAt::decode(r)?;
        let hidden = r.list(Reader::str)?.into();
        let named_parts = r.list(Reader::str)?.into();
        let own_parts = r.bool()?;
        let part_art = r.list(|r| Ok((r.str()?, Art::decode(r)?)))?;
        let kept = r.opt(|r| Ok(widget_data::drill::Kept { opened: r.list(Reader::str)?, colours: r.list(|r| Ok((r.str()?, r.u8()?)))? }))?;
        let counted = r.opt(|r| Ok((u32::try_from(r.u64()?).unwrap_or(u32::MAX), u32::try_from(r.u64()?).unwrap_or(u32::MAX))))?;
        Ok(BarsSpec {
            form,
            axis,
            scale_max,
            axis_format,
            unit,
            caption,
            caption_right,
            left_header,
            right_header,
            readout_header,
            ranks,
            top,
            followed,
            emphasis,
            cues,
            unranked,
            unsplit,
            empty,
            warnings,
            info,
            hatched,
            counts,
            segment_labels,
            name_header,
            bar_header,
            ratio,
            order,
            foot,
            balance,
            tracks,
            drill,
            total,
            legend,
            hidden,
            named_parts,
            own_parts,
            part_art,
            kept,
            counted,
        })
    }
}

impl Codec for BarsModel {
    fn encode(&self, w: &mut Writer) {
        w.i64(i64::from(self.hour));
        self.spec.encode(w);
        self.rows.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
        let spec: Spec<BarsSpec> = Spec::decode(r)?;
        let rows = Table::decode(r)?;
        check(spec.0.form, &rows).map_err(|e| CodecError::Refused(e.into()))?;
        Ok(BarsModel { hour, spec, rows })
    }
}

impl Codec for BarsDelta {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.hour, |w, h| w.i64(i64::from(*h)));
        w.opt(&self.spec, |w, s| s.encode(w));
        self.rows.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
        let spec = r.opt(BarsSpec::decode)?;
        Ok(BarsDelta { hour, spec, rows: TableDelta::decode(r)? })
    }
}
