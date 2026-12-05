use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use widget_core::model::{Cell, Codec, CodecError, Column, DeltaError, Model, Paint, Reader, Refusal, Row, RowKey, Spec, Table, TableDelta, TableError, Valid, Writer};
use widget_core::value::{Reason, Text};
use widget_core::{Art, Format, TextValue, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    Ring,
    Mosaic,
    Parts,
}

pub const FORMS: &[Form] = &[Form::Ring, Form::Mosaic, Form::Parts];

pub const PATH: char = '\u{1f}';

pub const MAX_DEPTH: usize = 1 + 1;

#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    pub label: Arc<str>,
    pub value: Value,
    pub note: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BreakdownSpec {
    pub form: Form,
    pub label: Arc<str>,
    pub whole: Value,
    pub format: Format,
    pub unit: Option<Arc<str>>,
    pub period: Option<TextValue>,
    pub unrecorded: Option<Arc<str>>,
    pub comparison: Option<Comparison>,
    pub count_label: Option<Arc<str>>,
    pub names_in_ring: bool,
    pub unsplit: Option<Arc<str>>,
    pub empty: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BreakdownModel {
    pub hour: i32,
    pub spec: Spec<BreakdownSpec>,
    pub rows: Table,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct BreakdownDelta {
    pub hour: Option<i32>,
    pub spec: Option<BreakdownSpec>,
    pub rows: TableDelta,
}

pub mod col {
    pub const NAME: &str = "name";
    pub const ART: &str = "art";
    pub const PAINT: &str = "paint";
    pub const PARENT: &str = "parent";
    pub const TINT: &str = "tint";
    pub const VALUE: &str = "value";
    pub const COUNT: &str = "count";
    pub const NOTE: &str = "note";
    pub const COUNTRY: &str = "country";
    pub const ALL: &[&str] = &[NAME, ART, PAINT, PARENT, TINT, VALUE, COUNT, NOTE];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tint {
    Of(u8),
    Neutral,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Who {
    pub name: TextValue,
    pub paint: Option<Paint>,
    pub art: Option<Art>,
}

pub const NO_NAME: &str = "The recording holds no name for this part.";

impl Who {
    pub fn new(name: TextValue, paint: Paint) -> Self {
        Self { name, paint: Some(paint), art: None }
    }

    pub fn unpainted(name: TextValue) -> Self {
        Self { name, paint: None, art: None }
    }

    pub fn named(name: &str, paint: Paint) -> Self {
        Self::new(TextValue::from_option(Some(name), Reason::new(NO_NAME).expect("a fixed reason")), paint)
    }

    pub fn art(self, art: Art) -> Self {
        Self { art: Some(art), ..self }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    DuplicateKey(RowKey),
    DuplicateColumn(Arc<str>),
    MissingColumn(&'static str),
    UnknownParent { row: RowKey, parent: RowKey },
    OutOfOrder { row: RowKey, parent: RowKey },
    TooDeep(RowKey),
    BadCell { row: RowKey, column: &'static str },
    BlankLabel,
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::DuplicateKey(k) => write!(f, "two breakdown rows share the key {k:?}"),
            BuildError::DuplicateColumn(c) => write!(f, "the column {c:?} is declared twice"),
            BuildError::MissingColumn(c) => write!(f, "a breakdown needs the column {c:?}"),
            BuildError::UnknownParent { row, parent } => write!(f, "row {row:?} names the parent {parent:?}, which the breakdown does not hold"),
            BuildError::OutOfOrder { row, parent } => write!(f, "row {row:?} is not listed under its parent {parent:?}"),
            BuildError::TooDeep(row) => write!(f, "row {row:?} is nested deeper than a part, its children and their items"),
            BuildError::BadCell { row, column } => write!(f, "row {row:?} holds a {column:?} cell of the wrong kind"),
            BuildError::BlankLabel => f.write_str("the breakdown's label is blank"),
        }
    }
}

impl std::error::Error for BuildError {}

impl From<BuildError> for Refusal {
    fn from(e: BuildError) -> Refusal {
        let said = Refusal::new(e.to_string());
        match e {
            BuildError::DuplicateKey(row) | BuildError::TooDeep(row) => said.row(row),
            BuildError::UnknownParent { row, .. } | BuildError::OutOfOrder { row, .. } => said.row(row).column(col::PARENT),
            BuildError::BadCell { row, column } => said.row(row).column(column),
            BuildError::DuplicateColumn(column) => said.column(column),
            BuildError::MissingColumn(column) => said.column(column),
            BuildError::BlankLabel => said,
        }
    }
}

pub fn check_columns(columns: &[Column]) -> Result<(), BuildError> {
    let mut seen = HashSet::with_capacity(columns.len());
    for c in columns {
        if !seen.insert(&*c.key) {
            return Err(BuildError::DuplicateColumn(c.key.clone()));
        }
    }
    match col::ALL.iter().find(|k| !seen.contains(**k)) {
        Some(column) => Err(BuildError::MissingColumn(column)),
        None => Ok(()),
    }
}

fn check_cell(column: &Column, row: &RowKey, cell: &Cell) -> Result<(), BuildError> {
    let kind = match &*column.key {
        col::NAME => Some((col::NAME, matches!(cell, Cell::Text(_)))),
        col::ART => Some((col::ART, matches!(cell, Cell::Empty | Cell::Art(_)))),
        col::PAINT => Some((col::PAINT, matches!(cell, Cell::Empty | Cell::Paint(_)))),
        col::PARENT => Some((col::PARENT, matches!(cell, Cell::Empty | Cell::Key(_)))),
        col::TINT => Some((col::TINT, match cell {
            Cell::Empty => true,
            Cell::Int(i) => u8::try_from(*i).is_ok(),
            _ => false,
        })),
        col::VALUE => Some((col::VALUE, matches!(cell, Cell::Empty | Cell::Value(_)))),
        col::COUNT => Some((col::COUNT, matches!(cell, Cell::Empty | Cell::Value(_)))),
        col::NOTE => Some((col::NOTE, matches!(cell, Cell::Empty | Cell::Text(_)))),
        col::COUNTRY => Some((col::COUNTRY, matches!(cell, Cell::Empty | Cell::Text(_)))),
        _ => None,
    };
    match kind {
        Some((column, false)) => Err(BuildError::BadCell { row: row.clone(), column }),
        _ => Ok(()),
    }
}

fn check_cells(columns: &[Column], row: &Row) -> Result<(), BuildError> {
    columns.iter().zip(&row.cells).try_for_each(|(c, cell)| check_cell(c, &row.key, cell))
}

pub fn check_spec(spec: &BreakdownSpec) -> Result<(), BuildError> {
    if spec.label.trim().is_empty() { Err(BuildError::BlankLabel) } else { Ok(()) }
}

pub fn check(t: &Table) -> Result<(), BuildError> {
    check_columns(t.columns())?;
    let parent = t.column(col::PARENT).expect("checked column");
    let mut path: Vec<&RowKey> = Vec::with_capacity(MAX_DEPTH + 1);
    for (i, r) in t.rows().iter().enumerate() {
        check_cells(t.columns(), r)?;
        match t.cell(i, parent).key() {
            None => path.clear(),
            Some(p) => {
                match t.position(p) {
                    None => return Err(BuildError::UnknownParent { row: r.key.clone(), parent: p.clone() }),
                    Some(at) if at >= i => return Err(BuildError::OutOfOrder { row: r.key.clone(), parent: p.clone() }),
                    Some(_) => {}
                }
                while path.last().is_some_and(|k| *k != p) {
                    path.pop();
                }
                if path.is_empty() {
                    return Err(BuildError::OutOfOrder { row: r.key.clone(), parent: p.clone() });
                }
            }
        }
        path.push(&r.key);
        if path.len() > MAX_DEPTH + 1 {
            return Err(BuildError::TooDeep(r.key.clone()));
        }
    }
    Ok(())
}

fn table_refusal(e: DeltaError) -> Refusal {
    match e {
        DeltaError::Refused(r) => r,
        other => Refusal::new(other.to_string()),
    }
}

fn admits(t: &Table, d: &TableDelta) -> Result<(), Refusal> {
    t.check(d).map_err(table_refusal)?;
    let parent = t.column(col::PARENT);
    let structural = d.reorders() || d.cells.iter().any(|(_, c, _)| usize::try_from(*c).ok() == parent);
    if structural {
        let mut after = t.clone();
        after.change(d).map_err(table_refusal)?;
        return check(&after).map_err(Refusal::from);
    }
    for (row, c, cell) in &d.cells {
        if let Some(column) = usize::try_from(*c).ok().and_then(|c| t.columns().get(c)) {
            check_cell(column, row, cell).map_err(Refusal::from)?;
        }
    }
    Ok(())
}

impl Model for BreakdownModel {
    type Delta = BreakdownDelta;

    fn diff(&self, next: &Self) -> BreakdownDelta {
        BreakdownDelta { hour: (self.hour != next.hour).then_some(next.hour), spec: self.spec.diff(&next.spec), rows: self.rows.diff(&next.rows) }
    }

    fn change(&mut self, d: &BreakdownDelta) -> Result<(), DeltaError> {
        self.rows.change(&d.rows)?;
        if let Some(h) = d.hour {
            self.hour = h;
        }
        self.spec.change(&d.spec)
    }

    fn check(&self) -> Result<(), Refusal> {
        check_spec(&self.spec.0).map_err(Refusal::from)?;
        check(&self.rows).map_err(Refusal::from)
    }

    fn admits(&self, d: &BreakdownDelta) -> Result<(), Refusal> {
        if let Some(spec) = &d.spec {
            check_spec(spec).map_err(Refusal::from)?;
        }
        admits(&self.rows, &d.rows)
    }
}

pub struct BreakdownBuilder {
    hour: i32,
    spec: BreakdownSpec,
    table: Table,
    error: Option<BuildError>,
}

pub struct RowMut<'a> {
    b: &'a mut BreakdownBuilder,
    row: Option<usize>,
}

impl RowMut<'_> {
    fn set(self, key: &str, cell: Cell) -> Self {
        if let (Some(r), Some(c)) = (self.row, self.b.table.column(key)) {
            self.b.table.set(r, c, cell);
        }
        self
    }

    pub fn count(self, count: Value) -> Self {
        self.set(col::COUNT, Cell::Value(count))
    }

    pub fn note(self, note: &str) -> Self {
        let cell = Text::new(note).ok().map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
        self.set(col::NOTE, cell)
    }

    pub fn country(self, tag: &str) -> Self {
        let cell = Text::new(tag).ok().map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
        self.set(col::COUNTRY, cell)
    }

    pub fn key(&self) -> Option<RowKey> {
        self.row.map(|r| self.b.table.rows()[r].key.clone())
    }
}

pub fn child_key(parent: &str, key: &str) -> String {
    format!("{parent}{PATH}{key}")
}

impl BreakdownBuilder {
    pub fn new(hour: i32, form: Form, label: &str, format: Format) -> Self {
        let columns = col::ALL
            .iter()
            .copied()
            .chain(std::iter::once(col::COUNTRY))
            .map(|k| {
                let c = Column::new(k, k);
                if k == col::VALUE || k == col::COUNT { c.format(format.clone()) } else { c }
            })
            .collect();
        let error = label.trim().is_empty().then_some(BuildError::BlankLabel);
        Self {
            hour,
            spec: BreakdownSpec {
                form,
                label: label.into(),
                whole: Value::NotRecorded(Reason::new("The whole was not given.").expect("a fixed reason")),
                format,
                unit: None,
                period: None,
                unrecorded: None,
                comparison: None,
                count_label: None,
                names_in_ring: true,
                unsplit: None,
                empty: None,
            },
            table: Table::new(columns),
            error,
        }
    }

    pub fn ring(hour: i32, label: &str, format: Format) -> Self {
        Self::new(hour, Form::Ring, label, format)
    }

    pub fn mosaic(hour: i32, label: &str, format: Format) -> Self {
        Self::new(hour, Form::Mosaic, label, format)
    }

    pub fn parts(hour: i32, label: &str, format: Format) -> Self {
        Self::new(hour, Form::Parts, label, format)
    }

    fn fail(&mut self, e: BuildError) {
        self.error.get_or_insert(e);
    }

    pub fn whole(&mut self, whole: Value) -> &mut Self {
        self.spec.whole = whole;
        self
    }

    pub fn unit(&mut self, unit: &str) -> &mut Self {
        self.spec.unit = Some(unit.into());
        self
    }

    pub fn period(&mut self, period: TextValue) -> &mut Self {
        self.spec.period = Some(period);
        self
    }

    pub fn unrecorded(&mut self, short: &str) -> &mut Self {
        self.spec.unrecorded = Some(short.into());
        self
    }

    pub fn comparison(&mut self, label: &str, value: Value, note: Option<&str>) -> &mut Self {
        self.spec.comparison = Some(Comparison { label: label.into(), value, note: note.map(Into::into) });
        self
    }

    pub fn count_label(&mut self, label: &str) -> &mut Self {
        self.spec.count_label = Some(label.into());
        self
    }

    pub fn names_in_ring(&mut self, on: bool) -> &mut Self {
        self.spec.names_in_ring = on;
        self
    }

    pub fn unsplit(&mut self, why: &str) -> &mut Self {
        self.spec.unsplit = Some(why.into());
        self
    }

    pub fn empty(&mut self, sentence: &str) -> &mut Self {
        self.spec.empty = Some(sentence.into());
        self
    }

    fn push(&mut self, key: RowKey, who: Who, parent: Option<&str>, tint: Option<Tint>, value: Value) -> Option<usize> {
        let mut cells = vec![Cell::Empty; self.table.columns().len()];
        let at = |k: &str| self.table.column(k).expect("a breakdown column");
        cells[at(col::NAME)] = Cell::Text(who.name);
        cells[at(col::ART)] = who.art.map_or(Cell::Empty, Cell::Art);
        cells[at(col::PAINT)] = who.paint.map_or(Cell::Empty, Cell::Paint);
        cells[at(col::PARENT)] = parent.map_or(Cell::Empty, |p| Cell::Key(RowKey::from(p)));
        cells[at(col::TINT)] = match tint {
            Some(Tint::Of(k)) => Cell::Int(i64::from(k)),
            _ => Cell::Empty,
        };
        cells[at(col::VALUE)] = Cell::Value(value);
        match self.table.push(key.clone(), cells) {
            Ok(i) => Some(i),
            Err(TableError::DuplicateKey) => {
                self.fail(BuildError::DuplicateKey(key));
                None
            }
            Err(TableError::Width) => None,
        }
    }

    pub fn part(&mut self, key: &str, who: Who, value: Value) -> RowMut<'_> {
        let row = self.push(RowKey::from(key), who, None, None, value);
        RowMut { b: self, row }
    }

    pub fn child(&mut self, parent: &str, key: &str, who: Who, tint: Tint, value: Value) -> RowMut<'_> {
        let row = self.push(RowKey::from(child_key(parent, key).as_str()), who, Some(parent), Some(tint), value);
        RowMut { b: self, row }
    }

    pub fn build(self) -> Result<Valid<BreakdownModel>, Refusal> {
        if let Some(e) = self.error {
            return Err(e.into());
        }
        Valid::new(BreakdownModel { hour: self.hour, spec: Spec(self.spec), rows: self.table })
    }
}

impl Codec for Comparison {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.label);
        self.value.encode(w);
        w.opt(&self.note, |w, s| w.str(s));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Comparison { label: r.str()?, value: Value::decode(r)?, note: r.opt(Reader::str)? })
    }
}

impl Codec for BreakdownSpec {
    fn encode(&self, w: &mut Writer) {
        w.u8(FORMS.iter().position(|f| *f == self.form).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX));
        w.str(&self.label);
        self.whole.encode(w);
        self.format.encode(w);
        w.opt(&self.unit, |w, s| w.str(s));
        w.opt(&self.period, |w, t| t.encode(w));
        w.opt(&self.unrecorded, |w, s| w.str(s));
        w.opt(&self.comparison, |w, c| c.encode(w));
        w.opt(&self.count_label, |w, s| w.str(s));
        w.bool(self.names_in_ring);
        w.opt(&self.unsplit, |w, s| w.str(s));
        w.opt(&self.empty, |w, s| w.str(s));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let tag = r.u8()?;
        let form = *FORMS.get(usize::from(tag)).ok_or(CodecError::BadTag(tag))?;
        Ok(BreakdownSpec {
            form,
            label: r.str()?,
            whole: Value::decode(r)?,
            format: Format::decode(r)?,
            unit: r.opt(Reader::str)?,
            period: r.opt(TextValue::decode)?,
            unrecorded: r.opt(Reader::str)?,
            comparison: r.opt(Comparison::decode)?,
            count_label: r.opt(Reader::str)?,
            names_in_ring: r.bool()?,
            unsplit: r.opt(Reader::str)?,
            empty: r.opt(Reader::str)?,
        })
    }
}

impl Codec for BreakdownModel {
    fn encode(&self, w: &mut Writer) {
        w.i64(i64::from(self.hour));
        self.spec.encode(w);
        self.rows.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
        let spec: Spec<BreakdownSpec> = Spec::decode(r)?;
        let rows = Table::decode(r)?;
        Ok(BreakdownModel { hour, spec, rows })
    }
}

impl Codec for BreakdownDelta {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.hour, |w, h| w.i64(i64::from(*h)));
        w.opt(&self.spec, |w, s| s.encode(w));
        self.rows.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
        let spec = r.opt(BreakdownSpec::decode)?;
        Ok(BreakdownDelta { hour, spec, rows: TableDelta::decode(r)? })
    }
}
