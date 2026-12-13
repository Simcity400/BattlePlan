use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use widget_data::icons::Icon;
use widget_data::legend_at::LegendAt;
use widget_data::model::{Cell, Codec, CodecError, Column, DeltaError, Model, Reader, Refusal, Row, RowKey, Spec, Table, TableDelta, Valid, Writer};
use widget_data::value::Reason;
use widget_data::{Art, Format, TextValue, Value};

use super::scale::{Category, Scale, check_categories, pick, tag};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Entry {
    Value(Value),
    Word(Arc<str>),
    Category(Arc<str>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntryTag {
    Value,
    Word,
    Category,
}

const ENTRIES: &[EntryTag] = &[EntryTag::Value, EntryTag::Word, EntryTag::Category];

impl Entry {
    pub fn value(v: Value) -> Self {
        Entry::Value(v)
    }

    pub fn word(w: &str) -> Self {
        Entry::Word(w.into())
    }

    pub fn category(key: &str) -> Self {
        Entry::Category(key.into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TipFact {
    Text { label: Arc<str>, text: TextValue },
    Figure { label: Arc<str>, value: Value, format: Format },
    Said(Arc<str>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TipFactTag {
    Text,
    Figure,
    Said,
}

const TIP_FACTS: &[TipFactTag] = &[TipFactTag::Text, TipFactTag::Figure, TipFactTag::Said];

pub type CellFacts = Arc<[(Arc<str>, Arc<[TipFact]>)]>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Part {
    pub key: Arc<str>,
    pub name: TextValue,
    pub value: Value,
}

pub type CellParts = Arc<[(Arc<str>, Arc<[Part]>)]>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MCell {
    Base(Cell),
    Entry(Entry),
    Entries(Arc<[(Arc<str>, Entry)]>),
    Facts(CellFacts),
    Parts(CellParts),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MCellTag {
    Base,
    Entry,
    Entries,
    Facts,
    Parts,
}

const MCELLS: &[MCellTag] = &[MCellTag::Base, MCellTag::Entry, MCellTag::Entries, MCellTag::Facts, MCellTag::Parts];

impl MCell {
    pub fn base(&self) -> &Cell {
        static EMPTY: Cell = Cell::Empty;
        match self {
            MCell::Base(c) => c,
            _ => &EMPTY,
        }
    }

    pub fn entry(&self) -> Option<&Entry> {
        match self {
            MCell::Entry(e) => Some(e),
            _ => None,
        }
    }

    pub fn entries(&self) -> &[(Arc<str>, Entry)] {
        match self {
            MCell::Entries(e) => e,
            _ => &[],
        }
    }

    pub fn facts(&self) -> &[(Arc<str>, Arc<[TipFact]>)] {
        match self {
            MCell::Facts(f) => f,
            _ => &[],
        }
    }

    pub fn parts(&self) -> &[(Arc<str>, Arc<[Part]>)] {
        match self {
            MCell::Parts(p) => p,
            _ => &[],
        }
    }
}

pub mod col {
    pub const NAME: &str = "name";
    pub const ART: &str = "art";
    pub const SHORT: &str = "short";
    pub const TRAILING: &str = "trailing";
    pub const MARGIN: &str = "margin";
    pub const CAP: &str = "cap";
    pub const ABSENT: &str = "absent";
    pub const CELLS: &str = "cells";
    pub const FACTS: &str = "facts";
    pub const PARTS: &str = "parts";
    pub const TIE: &str = "tie";
}

const HEAD_COLUMNS: &[&str] = &[col::NAME, col::ART, col::SHORT];
const ROW_COLUMNS: &[&str] = &[col::NAME, col::ART, col::SHORT, col::TRAILING, col::MARGIN, col::CAP, col::ABSENT, col::CELLS, col::FACTS, col::PARTS, col::TIE];

#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub name: TextValue,
    pub art: Option<Art>,
    pub short: Option<Arc<str>>,
}

pub const NO_NAME: &str = "The recording holds no name for this country.";

impl Head {
    pub fn new(name: TextValue) -> Self {
        Self { name, art: None, short: None }
    }

    pub fn named(name: &str) -> Self {
        Self::new(TextValue::from_option(Some(name), Reason::new(NO_NAME).expect("a fixed reason")))
    }

    pub fn art(self, art: Art) -> Self {
        Self { art: Some(art), ..self }
    }

    pub fn short(self, short: &str) -> Self {
        Self { short: Some(short.into()), ..self }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Margin {
    pub header: Arc<str>,
    pub format: Format,
    pub icon: Option<Icon>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MarginTag {
    Absent,
    Label,
    Icon,
}

const MARGINS: &[MarginTag] = &[MarginTag::Absent, MarginTag::Label, MarginTag::Icon];

#[derive(Clone, Debug, PartialEq)]
pub struct Drill {
    pub title: Arc<str>,
    pub noun: Arc<str>,
    pub unit: Arc<str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MatrixSpec {
    pub scale: Scale,
    pub margin: Option<Margin>,
    pub categories: Vec<Category>,
    pub empty: Option<widget_data::body::Empty>,
    pub legend: LegendAt,
    pub drill: Option<Drill>,
    pub figure: Option<Arc<str>>,
    pub hidden: Vec<Arc<str>>,
    pub followed: Option<RowKey>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MatrixModel {
    pub hour: i32,
    pub spec: Spec<MatrixSpec>,
    pub columns: Table<Cell>,
    pub rows: Table<MCell>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MatrixDelta {
    pub hour: Option<i32>,
    pub spec: Option<MatrixSpec>,
    pub columns: TableDelta<Cell>,
    pub rows: TableDelta<MCell>,
}

pub const DUPLICATE_KEY: &str = "two rows or two columns share one key";
pub const UNKNOWN_COLUMN: &str = "a cell names a column the matrix does not have";
pub const UNSORTED: &str = "a row's cells are not held once each in column order";
pub const UNKNOWN_CATEGORY: &str = "a cell names a category the view does not declare";
pub const BLANK_WORD: &str = "a cell's word is blank";
pub const WRONG_COLUMNS: &str = "the matrix tables do not hold the columns a heat matrix needs";
pub const WRONG_CELL: &str = "a matrix cell holds the wrong kind of content for its column";
pub const NO_MARGIN: &str = "a row holds a margin figure but the view declares no margin column";
pub const BLANK_FACT: &str = "a cell's hover fact has a blank label";
pub const NO_DRILL: &str = "a cell holds parts but the view declares no drill";
pub const BLANK_PART: &str = "a cell's part has a blank key";

fn refuse(rule: &'static str, row: &RowKey) -> Refusal {
    Refusal::new(rule).row(row.clone())
}

fn check_layout<C>(t: &Table<C>, want: &[&str]) -> Result<(), Refusal> {
    let keys: Vec<&str> = t.columns().iter().map(|c| &*c.key).collect();
    if keys == want { Ok(()) } else { Err(Refusal::new(WRONG_COLUMNS)) }
}

fn check_entry(spec: &MatrixSpec, e: &Entry, row: &RowKey, column: &Arc<str>) -> Result<(), Refusal> {
    let at = |rule: &'static str| Refusal::new(rule).row(row.clone()).column(column.clone());
    match e {
        Entry::Value(v) => spec.scale.admits(v).map_err(at),
        Entry::Word(w) if w.trim().is_empty() => Err(at(BLANK_WORD)),
        Entry::Word(_) => Ok(()),
        Entry::Category(k) if spec.categories.iter().any(|c| c.key == *k) => Ok(()),
        Entry::Category(_) => Err(at(UNKNOWN_CATEGORY)),
    }
}

fn head_kind(name: &str, cell: &Cell) -> bool {
    match name {
        col::NAME => matches!(cell, Cell::Text(_)),
        col::ART => matches!(cell, Cell::Empty | Cell::Art(_)),
        _ => matches!(cell, Cell::Empty | Cell::Text(_)),
    }
}

fn check_head(cells: &[Cell], key: &RowKey) -> Result<(), Refusal> {
    if HEAD_COLUMNS.iter().zip(cells).all(|(name, cell)| head_kind(name, cell)) { Ok(()) } else { Err(refuse(WRONG_CELL, key)) }
}

fn keyed<T>(list: &[(Arc<str>, T)], columns: &Table<Cell>, key: &RowKey) -> Result<(), Refusal> {
    if !list.is_sorted_by(|a, b| a.0 < b.0) {
        return Err(refuse(UNSORTED, key));
    }
    match list.iter().find(|(column, _)| columns.position(&RowKey(column.clone())).is_none()) {
        Some((column, _)) => Err(Refusal::new(UNKNOWN_COLUMN).row(key.clone()).column(column.clone())),
        None => Ok(()),
    }
}

fn check_row(spec: &MatrixSpec, columns: &Table<Cell>, row: &Row<MCell>) -> Result<(), Refusal> {
    let key = &row.key;
    let base: Vec<Cell> = row.cells[..HEAD_COLUMNS.len()].iter().map(|c| c.base().clone()).collect();
    if row.cells[..HEAD_COLUMNS.len()].iter().any(|c| !matches!(c, MCell::Base(_))) {
        return Err(refuse(WRONG_CELL, key));
    }
    check_head(&base, key)?;
    let at = |name: &str| &row.cells[ROW_COLUMNS.iter().position(|k| *k == name).expect("a row column")];
    let (trailing, margin, cap) = (at(col::TRAILING), at(col::MARGIN), at(col::CAP));
    if !matches!(trailing, MCell::Base(Cell::Empty | Cell::Text(_))) || ![margin, cap].iter().all(|c| matches!(c, MCell::Base(Cell::Empty | Cell::Value(_)))) {
        return Err(refuse(WRONG_CELL, key));
    }
    if spec.margin.is_none() && !matches!(margin, MCell::Base(Cell::Empty)) {
        return Err(refuse(NO_MARGIN, key));
    }
    match at(col::ABSENT) {
        MCell::Entry(e) => check_entry(spec, e, key, &Arc::from(col::ABSENT))?,
        _ => return Err(refuse(WRONG_CELL, key)),
    }
    let MCell::Entries(list) = at(col::CELLS) else { return Err(refuse(WRONG_CELL, key)) };
    keyed(list, columns, key)?;
    for (column, e) in list.iter() {
        check_entry(spec, e, key, column)?;
    }
    let MCell::Facts(facts) = at(col::FACTS) else { return Err(refuse(WRONG_CELL, key)) };
    keyed(facts, columns, key)?;
    for (column, list) in facts.iter() {
        if list.iter().any(|f| match f {
            TipFact::Text { label, .. } | TipFact::Figure { label, .. } | TipFact::Said(label) => label.trim().is_empty(),
        }) {
            return Err(Refusal::new(BLANK_FACT).row(key.clone()).column(column.clone()));
        }
    }
    if !matches!(at(col::TIE), MCell::Base(Cell::Empty | Cell::Value(_))) {
        return Err(refuse(WRONG_CELL, key));
    }
    let MCell::Parts(parts) = at(col::PARTS) else { return Err(refuse(WRONG_CELL, key)) };
    keyed(parts, columns, key)?;
    if !parts.is_empty() && spec.drill.is_none() {
        return Err(refuse(NO_DRILL, key));
    }
    match parts.iter().find(|(_, list)| list.iter().any(|p| p.key.trim().is_empty())) {
        Some((column, _)) => Err(Refusal::new(BLANK_PART).row(key.clone()).column(column.clone())),
        None => Ok(()),
    }
}

pub fn check(spec: &MatrixSpec, columns: &Table<Cell>, rows: &Table<MCell>) -> Result<(), Refusal> {
    spec.scale.check()?;
    check_categories(&spec.categories)?;
    check_layout(columns, HEAD_COLUMNS)?;
    check_layout(rows, ROW_COLUMNS)?;
    for r in columns.rows() {
        check_head(&r.cells, &r.key)?;
    }
    rows.rows().iter().try_for_each(|r| check_row(spec, columns, r))
}

impl Model for MatrixModel {
    type Delta = MatrixDelta;

    fn diff(&self, next: &Self) -> MatrixDelta {
        MatrixDelta {
            hour: (self.hour != next.hour).then_some(next.hour),
            spec: self.spec.diff(&next.spec),
            columns: self.columns.diff(&next.columns),
            rows: self.rows.diff(&next.rows),
        }
    }

    fn change(&mut self, d: &MatrixDelta) -> Result<(), DeltaError> {
        self.columns.change(&d.columns)?;
        self.rows.change(&d.rows)?;
        if let Some(h) = d.hour {
            self.hour = h;
        }
        self.spec.change(&d.spec)
    }

    fn check(&self) -> Result<(), Refusal> {
        check(&self.spec.0, &self.columns, &self.rows)
    }

    fn admits(&self, d: &MatrixDelta) -> Result<(), Refusal> {
        let broad = d.spec.is_some() || !d.columns.is_empty() || d.rows.reset.is_some();
        if broad {
            let mut after = self.clone();
            after.change(d).map_err(|e| Refusal::new(e.to_string()))?;
            return after.check();
        }
        self.rows.check(&d.rows).map_err(|e| Refusal::new(e.to_string()))?;
        let spec = &self.spec.0;
        let mut changed: HashMap<&RowKey, Vec<(usize, &MCell)>> = HashMap::new();
        for (k, c, cell) in &d.rows.cells {
            changed.entry(k).or_default().push((*c as usize, cell));
        }
        let removed: HashSet<&RowKey> = d.rows.removed.iter().collect();
        let after = |r: &Row<MCell>| {
            let mut r = r.clone();
            for &(c, cell) in changed.get(&r.key).into_iter().flatten() {
                if let Some(slot) = r.cells.get_mut(c) {
                    *slot = cell.clone();
                }
            }
            r
        };
        let mut keys: Vec<&&RowKey> = changed.keys().filter(|k| !removed.contains(**k)).collect();
        keys.sort();
        for k in keys {
            if let Some(r) = self.rows.row(k) {
                check_row(spec, &self.columns, &after(r))?;
            }
        }
        d.rows.inserted.iter().try_for_each(|r| check_row(spec, &self.columns, &after(r)))
    }
}

pub struct MatrixBuilder {
    hour: i32,
    spec: MatrixSpec,
    columns: Table<Cell>,
    rows: Table<MCell>,
    pending: HashMap<RowKey, Vec<(Arc<str>, Entry)>>,
    facts: HashMap<RowKey, Vec<(Arc<str>, TipFact)>>,
    parts: HashMap<RowKey, Vec<(Arc<str>, Arc<[Part]>)>>,
    error: Option<Refusal>,
}

pub struct RowMut<'a> {
    b: &'a mut MatrixBuilder,
    row: Option<(usize, RowKey)>,
}

fn row_col(name: &str) -> usize {
    ROW_COLUMNS.iter().position(|k| *k == name).expect("a row column")
}

impl RowMut<'_> {
    fn set(self, name: &str, cell: MCell) -> Self {
        if let Some((i, _)) = &self.row {
            self.b.rows.set(*i, row_col(name), cell);
        }
        self
    }

    pub fn cell(self, column: &str, entry: Entry) -> Self {
        if let Some((_, key)) = &self.row {
            self.b.pending.entry(key.clone()).or_default().push((column.into(), entry));
        }
        self
    }

    pub fn absent(self, entry: Entry) -> Self {
        self.set(col::ABSENT, MCell::Entry(entry))
    }

    pub fn margin(self, value: Value) -> Self {
        self.set(col::MARGIN, MCell::Base(Cell::Value(value)))
    }

    pub fn cap(self, value: Value) -> Self {
        self.set(col::CAP, MCell::Base(Cell::Value(value)))
    }

    pub fn trailing(self, text: TextValue) -> Self {
        self.set(col::TRAILING, MCell::Base(Cell::Text(text)))
    }

    fn tip(self, column: &str, fact: TipFact) -> Self {
        if let Some((_, key)) = &self.row {
            self.b.facts.entry(key.clone()).or_default().push((column.into(), fact));
        }
        self
    }

    pub fn fact(self, column: &str, label: &str, text: TextValue) -> Self {
        self.tip(column, TipFact::Text { label: label.into(), text })
    }

    pub fn fact_value(self, column: &str, label: &str, value: Value, format: Format) -> Self {
        self.tip(column, TipFact::Figure { label: label.into(), value, format })
    }

    pub fn said(self, column: &str, text: &str) -> Self {
        self.tip(column, TipFact::Said(text.into()))
    }

    pub fn tie(self, group: u32) -> Self {
        self.set(col::TIE, MCell::Base(Cell::Value(if group == 0 { Value::Zero } else { Value::known(widget_data::Fixed::integer(i128::from(group))) })))
    }

    pub fn parts(self, column: &str, parts: Vec<Part>) -> Self {
        if let Some((_, key)) = &self.row {
            self.b.parts.entry(key.clone()).or_default().push((column.into(), parts.into()));
        }
        self
    }
}

pub const NO_ENTRY: &str = "Not recorded for this pair.";

fn head_cells(h: &Head) -> Vec<Cell> {
    vec![
        Cell::Text(h.name.clone()),
        h.art.clone().map_or(Cell::Empty, Cell::Art),
        h.short.as_deref().and_then(|s| widget_data::Text::new(s).ok()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t))),
    ]
}

fn sorted_once<T>(key: &RowKey, mut list: Vec<(Arc<str>, T)>) -> Result<Vec<(Arc<str>, T)>, Refusal> {
    list.sort_by(|a, b| a.0.cmp(&b.0));
    match list.iter().zip(list.iter().skip(1)).find(|(a, b)| a.0 == b.0) {
        Some((a, _)) => Err(Refusal::new(UNSORTED).row(key.clone()).column(a.0.clone())),
        None => Ok(list),
    }
}

impl MatrixBuilder {
    pub fn new(hour: i32, scale: Scale) -> Self {
        let cols = |keys: &[&str]| keys.iter().map(|k| Column::new(*k, *k)).collect::<Vec<_>>();
        Self {
            hour,
            spec: MatrixSpec { scale, margin: None, categories: Vec::new(), empty: None, legend: LegendAt::Top, drill: None, figure: None, hidden: Vec::new(), followed: None },
            columns: Table::new(cols(HEAD_COLUMNS)),
            rows: Table::new(cols(ROW_COLUMNS)),
            pending: HashMap::new(),
            facts: HashMap::new(),
            parts: HashMap::new(),
            error: None,
        }
    }

    fn fail(&mut self, r: Refusal) {
        self.error.get_or_insert(r);
    }

    pub fn margin(&mut self, header: &str, format: Format) -> &mut Self {
        self.spec.margin = Some(Margin { header: header.into(), format, icon: None });
        self
    }

    pub fn margin_icon(&mut self, header: &str, format: Format, icon: Icon) -> &mut Self {
        self.spec.margin = Some(Margin { header: header.into(), format, icon: Some(icon) });
        self
    }

    pub fn legend(&mut self, at: LegendAt) -> &mut Self {
        self.spec.legend = at;
        self
    }

    pub fn drill(&mut self, title: &str, noun: &str, unit: &str) -> &mut Self {
        self.spec.drill = Some(Drill { title: title.into(), noun: noun.into(), unit: unit.into() });
        self
    }

    pub fn hidden(&mut self, ids: &[Arc<str>]) -> &mut Self {
        self.spec.hidden = ids.to_vec();
        self
    }

    pub fn follow(&mut self, key: &str) -> &mut Self {
        self.spec.followed = Some(RowKey::from(key));
        self
    }

    pub fn figure(&mut self, template: &str) -> &mut Self {
        self.spec.figure = Some(template.into());
        self
    }

    pub fn category(&mut self, category: Category) -> &mut Self {
        self.spec.categories.push(category);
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

    pub fn column(&mut self, key: &str, head: Head) -> &mut Self {
        if self.columns.push(RowKey::from(key), head_cells(&head)).is_err() {
            self.fail(Refusal::new(DUPLICATE_KEY).column(key));
        }
        self
    }

    pub fn row(&mut self, key: &str, head: Head) -> RowMut<'_> {
        let mut cells: Vec<MCell> = head_cells(&head).into_iter().map(MCell::Base).collect();
        cells.extend([MCell::Base(Cell::Empty), MCell::Base(Cell::Empty), MCell::Base(Cell::Empty)]);
        cells.push(MCell::Entry(Entry::Value(Value::Zero)));
        cells.push(MCell::Entries(Arc::from([])));
        cells.push(MCell::Facts(Arc::from([])));
        cells.push(MCell::Parts(Arc::from([])));
        cells.push(MCell::Base(Cell::Empty));
        let k = RowKey::from(key);
        match self.rows.push(k.clone(), cells) {
            Ok(i) => RowMut { b: self, row: Some((i, k)) },
            Err(_) => {
                self.fail(Refusal::new(DUPLICATE_KEY).row(k));
                RowMut { b: self, row: None }
            }
        }
    }

    pub fn build(mut self) -> Result<Valid<MatrixModel>, Refusal> {
        if let Some(e) = self.error {
            return Err(e);
        }
        let at = row_col(col::CELLS);
        for (key, list) in std::mem::take(&mut self.pending) {
            let list = sorted_once(&key, list)?;
            if let Some(i) = self.rows.position(&key) {
                self.rows.set(i, at, MCell::Entries(list.into()));
            }
        }
        let at = row_col(col::FACTS);
        for (key, mut list) in std::mem::take(&mut self.facts) {
            list.sort_by(|a, b| a.0.cmp(&b.0));
            let mut grouped: Vec<(Arc<str>, Vec<TipFact>)> = Vec::new();
            for (column, fact) in list {
                match grouped.last_mut() {
                    Some((c, facts)) if *c == column => facts.push(fact),
                    _ => grouped.push((column, vec![fact])),
                }
            }
            if let Some(i) = self.rows.position(&key) {
                self.rows.set(i, at, MCell::Facts(grouped.into_iter().map(|(c, f)| (c, f.into())).collect()));
            }
        }
        let at = row_col(col::PARTS);
        for (key, list) in std::mem::take(&mut self.parts) {
            let list = sorted_once(&key, list)?;
            if let Some(i) = self.rows.position(&key) {
                self.rows.set(i, at, MCell::Parts(list.into()));
            }
        }
        Valid::new(MatrixModel { hour: self.hour, spec: Spec(self.spec), columns: self.columns, rows: self.rows })
    }
}

impl Codec for Entry {
    fn encode(&self, w: &mut Writer) {
        match self {
            Entry::Value(v) => {
                w.u8(tag(ENTRIES, &EntryTag::Value));
                v.encode(w);
            }
            Entry::Word(s) => {
                w.u8(tag(ENTRIES, &EntryTag::Word));
                w.str(s);
            }
            Entry::Category(k) => {
                w.u8(tag(ENTRIES, &EntryTag::Category));
                w.str(k);
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match pick(ENTRIES, r.u8()?)? {
            EntryTag::Value => Entry::Value(Value::decode(r)?),
            EntryTag::Word => Entry::Word(r.str()?),
            EntryTag::Category => Entry::Category(r.str()?),
        })
    }
}

impl Codec for TipFact {
    fn encode(&self, w: &mut Writer) {
        match self {
            TipFact::Text { label, text } => {
                w.u8(tag(TIP_FACTS, &TipFactTag::Text));
                w.str(label);
                text.encode(w);
            }
            TipFact::Figure { label, value, format } => {
                w.u8(tag(TIP_FACTS, &TipFactTag::Figure));
                w.str(label);
                value.encode(w);
                format.encode(w);
            }
            TipFact::Said(text) => {
                w.u8(tag(TIP_FACTS, &TipFactTag::Said));
                w.str(text);
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match pick(TIP_FACTS, r.u8()?)? {
            TipFactTag::Text => TipFact::Text { label: r.str()?, text: TextValue::decode(r)? },
            TipFactTag::Figure => TipFact::Figure { label: r.str()?, value: Value::decode(r)?, format: Format::decode(r)? },
            TipFactTag::Said => TipFact::Said(r.str()?),
        })
    }
}

impl Codec for Part {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.key);
        self.name.encode(w);
        self.value.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Part { key: r.str()?, name: TextValue::decode(r)?, value: Value::decode(r)? })
    }
}

impl Codec for MCell {
    fn encode(&self, w: &mut Writer) {
        match self {
            MCell::Base(c) => {
                w.u8(tag(MCELLS, &MCellTag::Base));
                c.encode(w);
            }
            MCell::Entry(e) => {
                w.u8(tag(MCELLS, &MCellTag::Entry));
                e.encode(w);
            }
            MCell::Entries(list) => {
                w.u8(tag(MCELLS, &MCellTag::Entries));
                w.list(list, |w, (k, e)| {
                    w.str(k);
                    e.encode(w);
                });
            }
            MCell::Facts(list) => {
                w.u8(tag(MCELLS, &MCellTag::Facts));
                w.list(list, |w, (k, facts)| {
                    w.str(k);
                    w.list(facts, |w, f| f.encode(w));
                });
            }
            MCell::Parts(list) => {
                w.u8(tag(MCELLS, &MCellTag::Parts));
                w.list(list, |w, (k, parts)| {
                    w.str(k);
                    w.list(parts, |w, p| p.encode(w));
                });
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match pick(MCELLS, r.u8()?)? {
            MCellTag::Base => MCell::Base(Cell::decode(r)?),
            MCellTag::Entry => MCell::Entry(Entry::decode(r)?),
            MCellTag::Entries => MCell::Entries(r.list(|r| Ok((r.str()?, Entry::decode(r)?)))?.into()),
            MCellTag::Facts => MCell::Facts(r.list(|r| Ok((r.str()?, r.list(TipFact::decode)?.into())))?.into()),
            MCellTag::Parts => MCell::Parts(r.list(|r| Ok((r.str()?, r.list(Part::decode)?.into())))?.into()),
        })
    }
}

impl Codec for MatrixSpec {
    fn encode(&self, w: &mut Writer) {
        self.scale.encode(w);
        if let Some(m) = &self.margin {
            let kind = if m.icon.is_some() { MarginTag::Icon } else { MarginTag::Label };
            w.u8(tag(MARGINS, &kind));
            w.str(&m.header);
            m.format.encode(w);
            if let Some(icon) = m.icon {
                w.str(icon.name());
            }
        } else {
            w.u8(tag(MARGINS, &MarginTag::Absent));
        }
        w.list(&self.categories, |w, c| c.encode(w));
        w.opt(&self.empty, |w, e| e.encode(w));
        self.legend.encode(w);
        w.opt(&self.drill, |w, d| {
            w.str(&d.title);
            w.str(&d.noun);
            w.str(&d.unit);
        });
        w.opt(&self.figure, |w, s| w.str(s));
        w.list(&self.hidden, |w, id| w.str(id));
        w.opt(&self.followed, |w, k| k.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(MatrixSpec {
            scale: Scale::decode(r)?,
            margin: match pick(MARGINS, r.u8()?)? {
                MarginTag::Absent => None,
                kind => {
                    let header = r.str()?;
                    let format = Format::decode(r)?;
                    let icon = match kind {
                        MarginTag::Icon => Some(Icon::from_name(&r.str()?).ok_or(CodecError::BadText)?),
                        _ => None,
                    };
                    Some(Margin { header, format, icon })
                }
            },
            categories: r.list(Category::decode)?,
            empty: r.opt(widget_data::body::Empty::decode)?,
            legend: LegendAt::decode(r)?,
            drill: r.opt(|r| Ok(Drill { title: r.str()?, noun: r.str()?, unit: r.str()? }))?,
            figure: r.opt(Reader::str)?,
            hidden: r.list(Reader::str)?,
            followed: r.opt(RowKey::decode)?,
        })
    }
}

impl Codec for MatrixModel {
    fn encode(&self, w: &mut Writer) {
        w.i64(i64::from(self.hour));
        self.spec.encode(w);
        self.columns.encode(w);
        self.rows.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = super::scale::i32_of(r.i64()?)?;
        let spec: Spec<MatrixSpec> = Spec::decode(r)?;
        let columns = Table::decode(r)?;
        let rows = Table::decode(r)?;
        Ok(MatrixModel { hour, spec, columns, rows })
    }
}

impl Codec for MatrixDelta {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.hour, |w, h| w.i64(i64::from(*h)));
        w.opt(&self.spec, |w, s| s.encode(w));
        self.columns.encode(w);
        self.rows.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = r.opt(|r| super::scale::i32_of(r.i64()?))?;
        let spec = r.opt(MatrixSpec::decode)?;
        Ok(MatrixDelta { hour, spec, columns: TableDelta::decode(r)?, rows: TableDelta::decode(r)? })
    }
}
