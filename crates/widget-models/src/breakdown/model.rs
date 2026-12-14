use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use widget_data::model::{Cell, Codec, CodecError, Column, DeltaError, Model, Paint, Reader, Refusal, Row, RowKey, Spec, Table, TableDelta, TableError, Valid, Writer};
use widget_data::value::{Reason, Text};
use widget_data::{Art, Format, OptionHold, TextValue, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    Parts,
    Ring,
    Mosaic,
}

pub const FORMS: &[Form] = &[Form::Parts, Form::Ring, Form::Mosaic];

impl Form {
    pub const fn view(self) -> &'static str {
        match self {
            Form::Parts => "parts",
            Form::Ring => "ring",
            Form::Mosaic => "mosaic",
        }
    }
}

pub const PATH: char = '\u{1f}';

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Part,
    Rest,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outside {
    pub name: Arc<str>,
    pub value: Value,
    pub unit: Arc<str>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DetailCell {
    Text(TextValue),
    Figure(Value),
    Of(Value, Value),
    Efficiency(Value),
}

#[derive(Clone, Debug, PartialEq)]
pub struct DetailColumn {
    pub head: Arc<str>,
    pub end: bool,
    pub unit: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DetailTable {
    pub title: Arc<str>,
    pub columns: Vec<DetailColumn>,
    pub rows: Vec<Vec<DetailCell>>,
    pub note: Option<Arc<str>>,
    pub roomy: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    pub left: Arc<str>,
    pub right: Arc<str>,
    pub taken: Value,
    pub dealt: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Detail {
    Table(DetailTable),
    Pair(Pair),
}

#[derive(Clone, Debug, PartialEq)]
pub struct BreakdownSpec {
    pub form: Form,
    pub title: Arc<str>,
    pub label: Arc<str>,
    pub whole: Value,
    pub format: Format,
    pub unit: Option<Arc<str>>,
    pub labels: bool,
    pub hierarchy: Arc<str>,
    pub basis: Arc<str>,
    pub since: Option<(Arc<str>, Arc<str>)>,
    pub count_label: Option<Arc<str>>,
    pub per_unit: Option<Arc<str>>,
    pub empty: Option<widget_data::body::Empty>,
    pub outside: Vec<Outside>,
    pub details: Vec<(RowKey, Detail)>,
    pub placed: widget_data::legend_at::LegendAt,
    pub hidden: Vec<Arc<str>>,
    pub holds: Vec<OptionHold>,
}

impl BreakdownSpec {
    pub fn detail(&self, at: Option<&RowKey>) -> Option<&Detail> {
        self.details_at(at).into_iter().next()
    }

    pub fn details_at(&self, at: Option<&RowKey>) -> Vec<&Detail> {
        let want = at.map_or("", |k| k.as_str());
        self.details.iter().filter(|(k, _)| k.as_str() == want).map(|(_, d)| d).collect()
    }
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
    pub const VALUE: &str = "value";
    pub const COUNT: &str = "count";
    pub const NOTE: &str = "note";
    pub const COUNTRY: &str = "country";
    pub const TITLE: &str = "title";
    pub const KIND: &str = "kind";
    pub const QUALIFY: &str = "qualify";
    pub const ALL: &[&str] = &[NAME, ART, PAINT, PARENT, VALUE, COUNT, NOTE, COUNTRY, TITLE, KIND, QUALIFY];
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

    pub fn plain(name: &str) -> Self {
        Self::unpainted(TextValue::from_option(Some(name), Reason::new(NO_NAME).expect("a fixed reason")))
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
            BuildError::DuplicateKey(row) => said.row(row),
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
    let ok = match &*column.key {
        col::NAME => matches!(cell, Cell::Text(_)),
        col::ART => matches!(cell, Cell::Empty | Cell::Art(_)),
        col::PAINT => matches!(cell, Cell::Empty | Cell::Paint(_)),
        col::PARENT => matches!(cell, Cell::Empty | Cell::Key(_)),
        col::VALUE | col::COUNT => matches!(cell, Cell::Empty | Cell::Value(_)),
        col::NOTE | col::COUNTRY | col::TITLE | col::QUALIFY => matches!(cell, Cell::Empty | Cell::Text(_)),
        col::KIND => matches!(cell, Cell::Empty | Cell::Int(0 | 1)),
        _ => true,
    };
    if ok {
        return Ok(());
    }
    let column = col::ALL.iter().copied().find(|k| **k == *column.key).unwrap_or(col::NAME);
    Err(BuildError::BadCell { row: row.clone(), column })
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
    let mut path: Vec<&RowKey> = Vec::new();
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

fn known_text(s: &str) -> Cell {
    Text::new(s).ok().map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)))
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
        self.set(col::NOTE, known_text(note))
    }

    pub fn country(self, tag: &str) -> Self {
        self.set(col::COUNTRY, known_text(tag))
    }

    pub fn title(self, title: &str) -> Self {
        self.set(col::TITLE, known_text(title))
    }

    pub fn qualify(self, by: &[&str]) -> Self {
        let joined: Vec<&str> = by.iter().copied().filter(|q| !q.trim().is_empty()).collect();
        if joined.is_empty() {
            return self;
        }
        self.set(col::QUALIFY, known_text(&joined.join(&PATH.to_string())))
    }

    pub fn rest(self) -> Self {
        self.set(col::KIND, Cell::Int(1))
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
            .map(|k| {
                let c = Column::new(k, k);
                if k == col::VALUE { c.format(format.clone()) } else { c }
            })
            .collect();
        let error = label.trim().is_empty().then_some(BuildError::BlankLabel);
        Self {
            hour,
            spec: BreakdownSpec {
                form,
                title: Arc::from(""),
                label: label.into(),
                whole: Value::NotRecorded(Reason::new("The whole was not given.").expect("a fixed reason")),
                format,
                unit: None,
                labels: true,
                hierarchy: Arc::from(""),
                basis: Arc::from(""),
                since: None,
                count_label: None,
                per_unit: None,
                empty: None,
                outside: Vec::new(),
                details: Vec::new(),
                placed: widget_data::legend_at::LegendAt::Top,
                hidden: Vec::new(),
                holds: Vec::new(),
            },
            table: Table::new(columns),
            error,
        }
    }

    fn fail(&mut self, e: BuildError) {
        self.error.get_or_insert(e);
    }

    pub fn title(&mut self, title: &str) -> &mut Self {
        self.spec.title = title.into();
        self
    }

    pub fn whole(&mut self, whole: Value) -> &mut Self {
        self.spec.whole = whole;
        self
    }

    pub fn unit(&mut self, unit: &str) -> &mut Self {
        self.spec.unit = Some(unit.into());
        self
    }

    pub fn labels(&mut self, on: bool) -> &mut Self {
        self.spec.labels = on;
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

    pub fn hierarchy(&mut self, key: &str) -> &mut Self {
        self.spec.hierarchy = key.into();
        self
    }

    pub fn basis(&mut self, key: &str) -> &mut Self {
        self.spec.basis = key.into();
        self
    }

    pub fn since(&mut self, date: &str, why: &str) -> &mut Self {
        self.spec.since = Some((date.into(), why.into()));
        self
    }

    pub fn count_label(&mut self, label: &str) -> &mut Self {
        self.spec.count_label = Some(label.into());
        self
    }

    pub fn per_unit(&mut self, label: &str) -> &mut Self {
        self.spec.per_unit = Some(label.into());
        self
    }

    pub fn empty(&mut self, sentence: &str) -> &mut Self {
        self.spec.empty = Some(widget_data::body::Empty::new(sentence));
        self
    }

    pub fn empty_because(&mut self, sentence: &str, why: impl Into<widget_data::body::Why>) -> &mut Self {
        self.spec.empty = Some(widget_data::body::Empty::because(sentence, why));
        self
    }

    pub fn empty_state(&mut self, empty: widget_data::body::Empty) -> &mut Self {
        self.spec.empty = Some(empty);
        self
    }

    pub fn outside(&mut self, name: &str, value: Value, unit: &str) -> &mut Self {
        self.spec.outside.push(Outside { name: name.into(), value, unit: unit.into() });
        self
    }

    pub fn detail(&mut self, under: Option<&str>, detail: Detail) -> &mut Self {
        self.spec.details.push((RowKey::from(under.unwrap_or("")), detail));
        self
    }

    pub fn hold(&mut self, hold: OptionHold) -> &mut Self {
        self.spec.holds.push(hold);
        self
    }

    fn push(&mut self, key: RowKey, who: Who, parent: Option<&str>, value: Value) -> Option<usize> {
        let mut cells = vec![Cell::Empty; self.table.columns().len()];
        let at = |k: &str| self.table.column(k).expect("a breakdown column");
        cells[at(col::NAME)] = Cell::Text(who.name);
        cells[at(col::ART)] = who.art.map_or(Cell::Empty, Cell::Art);
        cells[at(col::PAINT)] = who.paint.map_or(Cell::Empty, Cell::Paint);
        cells[at(col::PARENT)] = parent.map_or(Cell::Empty, |p| Cell::Key(RowKey::from(p)));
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
        let row = self.push(RowKey::from(key), who, None, value);
        RowMut { b: self, row }
    }

    pub fn child(&mut self, parent: &str, key: &str, who: Who, value: Value) -> RowMut<'_> {
        let row = self.push(RowKey::from(child_key(parent, key).as_str()), who, Some(parent), value);
        RowMut { b: self, row }
    }

    pub fn build(self) -> Result<Valid<BreakdownModel>, Refusal> {
        if let Some(e) = self.error {
            return Err(e.into());
        }
        Valid::new(BreakdownModel { hour: self.hour, spec: Spec(self.spec), rows: self.table })
    }
}

fn form_tag(f: Form) -> u8 {
    FORMS.iter().position(|x| *x == f).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX)
}

const TEXT: u8 = 0;
const FIGURE: u8 = TEXT + 1;
const OF: u8 = FIGURE + 1;
const EFFICIENCY: u8 = OF + 1;

impl Codec for DetailCell {
    fn encode(&self, w: &mut Writer) {
        match self {
            DetailCell::Text(t) => {
                w.u8(TEXT);
                t.encode(w);
            }
            DetailCell::Figure(v) => {
                w.u8(FIGURE);
                v.encode(w);
            }
            DetailCell::Of(a, b) => {
                w.u8(OF);
                a.encode(w);
                b.encode(w);
            }
            DetailCell::Efficiency(v) => {
                w.u8(EFFICIENCY);
                v.encode(w);
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            TEXT => DetailCell::Text(TextValue::decode(r)?),
            FIGURE => DetailCell::Figure(Value::decode(r)?),
            OF => DetailCell::Of(Value::decode(r)?, Value::decode(r)?),
            EFFICIENCY => DetailCell::Efficiency(Value::decode(r)?),
            tag => return Err(CodecError::BadTag(tag)),
        })
    }
}

impl Codec for Detail {
    fn encode(&self, w: &mut Writer) {
        match self {
            Detail::Table(t) => {
                w.u8(0);
                w.str(&t.title);
                w.list(&t.columns, |w, c| {
                    w.str(&c.head);
                    w.bool(c.end);
                    w.opt(&c.unit, |w, u| w.str(u));
                });
                w.list(&t.rows, |w, row| w.list(row, |w, cell| cell.encode(w)));
                w.opt(&t.note, |w, n| w.str(n));
                w.bool(t.roomy);
            }
            Detail::Pair(p) => {
                w.u8(1);
                w.str(&p.left);
                w.str(&p.right);
                p.taken.encode(w);
                p.dealt.encode(w);
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            0 => Detail::Table(DetailTable {
                title: r.str()?,
                columns: r.list(|r| Ok(DetailColumn { head: r.str()?, end: r.bool()?, unit: r.opt(Reader::str)? }))?,
                rows: r.list(|r| r.list(DetailCell::decode))?,
                note: r.opt(Reader::str)?,
                roomy: r.bool()?,
            }),
            1 => Detail::Pair(Pair { left: r.str()?, right: r.str()?, taken: Value::decode(r)?, dealt: Value::decode(r)? }),
            tag => return Err(CodecError::BadTag(tag)),
        })
    }
}

impl Codec for BreakdownSpec {
    fn encode(&self, w: &mut Writer) {
        w.u8(form_tag(self.form));
        w.str(&self.title);
        w.str(&self.label);
        self.whole.encode(w);
        self.format.encode(w);
        w.opt(&self.unit, |w, s| w.str(s));
        w.bool(self.labels);
        w.str(&self.hierarchy);
        w.str(&self.basis);
        w.opt(&self.since, |w, (d, why)| {
            w.str(d);
            w.str(why);
        });
        w.opt(&self.count_label, |w, s| w.str(s));
        w.opt(&self.per_unit, |w, s| w.str(s));
        w.opt(&self.empty, |w, e| e.encode(w));
        w.list(&self.outside, |w, o| {
            w.str(&o.name);
            o.value.encode(w);
            w.str(&o.unit);
        });
        w.list(&self.details, |w, (k, d)| {
            k.encode(w);
            d.encode(w);
        });
        self.placed.encode(w);
        w.list(&self.hidden, |w, id| w.str(id));
        w.list(&self.holds, |w, hold| hold.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let tag = r.u8()?;
        let form = *FORMS.get(usize::from(tag)).ok_or(CodecError::BadTag(tag))?;
        Ok(BreakdownSpec {
            form,
            title: r.str()?,
            label: r.str()?,
            whole: Value::decode(r)?,
            format: Format::decode(r)?,
            unit: r.opt(Reader::str)?,
            labels: r.bool()?,
            hierarchy: r.str()?,
            basis: r.str()?,
            since: r.opt(|r| Ok((r.str()?, r.str()?)))?,
            count_label: r.opt(Reader::str)?,
            per_unit: r.opt(Reader::str)?,
            empty: r.opt(widget_data::body::Empty::decode)?,
            outside: r.list(|r| Ok(Outside { name: r.str()?, value: Value::decode(r)?, unit: r.str()? }))?,
            details: r.list(|r| Ok((RowKey::decode(r)?, Detail::decode(r)?)))?,
            placed: widget_data::legend_at::LegendAt::decode(r)?,
            hidden: r.list(Reader::str)?,
            holds: r.list(OptionHold::decode)?,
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
