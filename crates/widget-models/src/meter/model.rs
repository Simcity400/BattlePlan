use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use widget_data::model::{Cell, Codec, CodecError, Column, DeltaError, Model, Reader, Refusal, Row, RowKey, Spec, Table, TableDelta, Valid, Writer};
use widget_data::value::{Reason, Text};
use widget_data::{Art, Format, TextValue, Value};

pub mod col {
    pub const NAME: &str = "name";
    pub const ART: &str = "art";
    pub const PAIR: &str = "pair";
    pub const PAIR_ART: &str = "pair.art";
    pub const SUB: &str = "sub";
    pub const SECTION: &str = "section";
    pub const COUNT: &str = "section.count";
    pub const CAPTION: &str = "section.caption";
    pub const ACTION: &str = "action";
    pub const VALUE: &str = "value";
    pub const MAX: &str = "max";
    pub const NOTE: &str = "note";
    pub const SHORT_NOTE: &str = "note:short";
    pub const TICK: &str = "tick:";
    pub const LABEL: &str = ":label";
    pub const FACT: &str = "fact:";
    pub const CHIP: &str = "chip";
    pub const LINE: &str = "line";

    pub fn tick(k: usize) -> String {
        format!("{TICK}{k}")
    }

    pub fn tick_label(k: usize) -> String {
        format!("{TICK}{k}{LABEL}")
    }

    pub fn fact(k: usize) -> String {
        format!("{FACT}{k}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Figure {
    Value,
    OfMax,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Media {
    Flag,
    Picture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Height {
    Regular,
    Compact,
}

const FIGURES: &[Figure] = &[Figure::Value, Figure::OfMax];
const MEDIA: &[Media] = &[Media::Flag, Media::Picture];
const HEIGHTS: &[Height] = &[Height::Regular, Height::Compact];

#[derive(Clone, Debug, PartialEq)]
pub struct MeterSpec {
    pub figure: Figure,
    pub media: Media,
    pub height: Height,
    pub ends: bool,
    pub empty: Option<widget_data::body::Empty>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeterModel {
    pub hour: i32,
    pub spec: Spec<MeterSpec>,
    pub rows: Table,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MeterDelta {
    pub hour: Option<i32>,
    pub spec: Option<MeterSpec>,
    pub rows: TableDelta,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    DuplicateKey(RowKey),
    DuplicateColumn(Arc<str>),
    MissingColumn(&'static str),
    UnpairedThreshold(Arc<str>),
    WrongCell { row: RowKey, column: Arc<str> },
    NoReading(RowKey),
    ReadingOnHeading { row: RowKey, column: Arc<str> },
    ChipRow { row: RowKey, column: Arc<str> },
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::DuplicateKey(k) => write!(f, "two meter rows share the key {k:?}"),
            BuildError::DuplicateColumn(c) => write!(f, "the column {c:?} is declared twice"),
            BuildError::MissingColumn(c) => write!(f, "meters need the column {c:?}"),
            BuildError::UnpairedThreshold(c) => write!(f, "the threshold column {c:?} has no partner for its position or its label"),
            BuildError::WrongCell { row, column } => write!(f, "row {row:?} holds a cell of the wrong kind in {column:?}"),
            BuildError::NoReading(row) => write!(f, "meter row {row:?} holds no reading; a reading that was not recorded is still a reading"),
            BuildError::ReadingOnHeading { row, column } => write!(f, "heading {row:?} holds a reading in {column:?}; a heading carries no meter"),
            BuildError::ChipRow { row, column } => write!(f, "chip {row:?} cannot hold {column:?}; a chip is its words on its line, with no reading"),
        }
    }
}

impl std::error::Error for BuildError {}

impl From<BuildError> for Refusal {
    fn from(e: BuildError) -> Refusal {
        let said = Refusal::new(e.to_string());
        match e {
            BuildError::DuplicateKey(row) | BuildError::NoReading(row) => said.row(row),
            BuildError::WrongCell { row, column } | BuildError::ReadingOnHeading { row, column } | BuildError::ChipRow { row, column } => said.row(row).column(column),
            BuildError::DuplicateColumn(column) | BuildError::UnpairedThreshold(column) => said.column(column),
            BuildError::MissingColumn(column) => said.column(column),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Art,
    Value,
    Key,
}

fn kind_of(key: &str) -> Kind {
    match key {
        col::ART | col::PAIR_ART => Kind::Art,
        col::VALUE | col::MAX => Kind::Value,
        col::LINE => Kind::Key,
        k if k.starts_with(col::TICK) && !k.ends_with(col::LABEL) => Kind::Value,
        _ => Kind::Text,
    }
}

const BASE: &[&str] = &[col::NAME, col::ART, col::PAIR, col::PAIR_ART, col::SUB, col::SECTION, col::COUNT, col::CAPTION, col::ACTION, col::VALUE, col::MAX];
const NOTE_AT: usize = BASE.len();

pub fn check_columns(columns: &[Column]) -> Result<(), BuildError> {
    let mut seen = HashSet::with_capacity(columns.len());
    for c in columns {
        if !seen.insert(&*c.key) {
            return Err(BuildError::DuplicateColumn(c.key.clone()));
        }
    }
    if let Some(missing) = BASE.iter().chain([&col::NOTE]).find(|k| !seen.contains(**k)) {
        return Err(BuildError::MissingColumn(missing));
    }
    match (seen.contains(col::CHIP), seen.contains(col::LINE)) {
        (true, false) => return Err(BuildError::MissingColumn(col::LINE)),
        (false, true) => return Err(BuildError::MissingColumn(col::CHIP)),
        _ => {}
    }
    for c in columns.iter().filter(|c| c.key.starts_with(col::TICK)) {
        let partner = match c.key.strip_suffix(col::LABEL) {
            Some(at) => at.to_owned(),
            None => format!("{}{}", c.key, col::LABEL),
        };
        let numbered = c.key[col::TICK.len()..].trim_end_matches(col::LABEL).parse::<usize>().is_ok();
        if !numbered || !seen.contains(partner.as_str()) {
            return Err(BuildError::UnpairedThreshold(c.key.clone()));
        }
    }
    Ok(())
}

fn fits(kind: Kind, cell: &Cell) -> bool {
    matches!((kind, cell), (_, Cell::Empty) | (Kind::Text, Cell::Text(_)) | (Kind::Art, Cell::Art(_)) | (Kind::Value, Cell::Value(_)) | (Kind::Key, Cell::Key(_)))
}

pub fn check_row(columns: &[Column], row: &Row) -> Result<(), BuildError> {
    let mut heading = false;
    let mut reading = false;
    let mut chip = false;
    let mut line = false;
    for (c, cell) in columns.iter().zip(&row.cells) {
        if !fits(kind_of(&c.key), cell) {
            return Err(BuildError::WrongCell { row: row.key.clone(), column: c.key.clone() });
        }
        let held = !matches!(cell, Cell::Empty);
        match &*c.key {
            col::SECTION => heading = held,
            col::VALUE => reading = held,
            col::CHIP => chip = held,
            col::LINE => line = held,
            _ => {}
        }
    }
    if chip || line {
        let wrong = if !line {
            Some(col::LINE.into())
        } else if !chip {
            Some(col::CHIP.into())
        } else {
            columns.iter().zip(&row.cells).find(|(c, cell)| (kind_of(&c.key) == Kind::Value || matches!(&*c.key, col::SECTION | col::SUB)) && !matches!(cell, Cell::Empty)).map(|(c, _)| c.key.clone())
        };
        return match wrong {
            Some(column) => Err(BuildError::ChipRow { row: row.key.clone(), column }),
            None => Ok(()),
        };
    }
    if heading {
        let carried = columns.iter().zip(&row.cells).find(|(c, cell)| kind_of(&c.key) == Kind::Value && !matches!(cell, Cell::Empty));
        if let Some((c, _)) = carried {
            return Err(BuildError::ReadingOnHeading { row: row.key.clone(), column: c.key.clone() });
        }
    } else if !reading {
        return Err(BuildError::NoReading(row.key.clone()));
    }
    Ok(())
}

pub fn check(t: &Table) -> Result<(), BuildError> {
    check_columns(t.columns())?;
    t.rows().iter().try_for_each(|r| check_row(t.columns(), r))
}

fn admits(t: &Table, d: &TableDelta) -> Result<(), BuildError> {
    if let Some(reset) = &d.reset {
        check(reset)?;
    }
    let base = d.reset.as_ref().unwrap_or(t);
    let mut changed: HashMap<&RowKey, Vec<(usize, &Cell)>> = HashMap::new();
    for (k, c, cell) in &d.cells {
        if let Ok(c) = usize::try_from(*c) {
            changed.entry(k).or_default().push((c, cell));
        }
    }
    let after = |r: &Row| {
        let mut r = r.clone();
        for &(c, cell) in changed.get(&r.key).into_iter().flatten() {
            if let Some(slot) = r.cells.get_mut(c) {
                *slot = cell.clone();
            }
        }
        r
    };
    let removed: HashSet<&RowKey> = d.removed.iter().collect();
    for r in base.rows().iter().filter(|r| !removed.contains(&r.key) && changed.contains_key(&r.key)) {
        check_row(base.columns(), &after(r))?;
    }
    d.inserted.iter().try_for_each(|r| check_row(base.columns(), &after(r)))
}

impl Model for MeterModel {
    type Delta = MeterDelta;

    fn diff(&self, next: &Self) -> MeterDelta {
        MeterDelta { hour: (self.hour != next.hour).then_some(next.hour), spec: self.spec.diff(&next.spec), rows: self.rows.diff(&next.rows) }
    }

    fn change(&mut self, d: &MeterDelta) -> Result<(), DeltaError> {
        self.rows.change(&d.rows)?;
        if let Some(h) = d.hour {
            self.hour = h;
        }
        self.spec.change(&d.spec)
    }

    fn check(&self) -> Result<(), Refusal> {
        check(&self.rows).map_err(Refusal::from)
    }

    fn admits(&self, d: &MeterDelta) -> Result<(), Refusal> {
        admits(&self.rows, &d.rows).map_err(Refusal::from)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Who {
    pub name: TextValue,
    pub art: Option<Art>,
}

pub const NO_NAME: &str = "The recording holds no name for this meter.";

impl Who {
    pub fn new(name: TextValue) -> Self {
        Self { name, art: None }
    }

    pub fn named(name: &str) -> Self {
        Self::new(TextValue::from_option(Some(name), Reason::new(NO_NAME).expect("a fixed reason")))
    }

    pub fn art(self, art: Art) -> Self {
        Self { art: Some(art), ..self }
    }
}

#[derive(Clone, Debug)]
struct Threshold {
    at: Value,
    label: Option<TextValue>,
}

#[derive(Clone, Debug)]
enum Entry {
    Heading { key: RowKey, title: TextValue, count: Option<TextValue>, caption: Option<TextValue> },
    Meter(Box<Pending>),
}

#[derive(Clone, Debug)]
struct Pending {
    key: RowKey,
    who: Who,
    pair: Option<Who>,
    value: Value,
    max: Value,
    sub: Option<TextValue>,
    note: Option<TextValue>,
    short_note: Option<TextValue>,
    detail: Option<Text>,
    ticks: Vec<Threshold>,
    facts: Vec<(Arc<str>, TextValue)>,
    chip: Option<(RowKey, TextValue)>,
}

pub struct MeterBuilder {
    hour: i32,
    spec: MeterSpec,
    value: (Arc<str>, Format),
    max_label: Arc<str>,
    note_label: Arc<str>,
    chip_label: Arc<str>,
    entries: Vec<Entry>,
}

pub struct MeterMut<'a> {
    entry: &'a mut Entry,
}

impl MeterMut<'_> {
    fn meter(&mut self) -> Option<(&mut Option<TextValue>, &mut Option<TextValue>, &mut Option<Text>, &mut Vec<Threshold>)> {
        match self.entry {
            Entry::Meter(m) => Some((&mut m.sub, &mut m.note, &mut m.detail, &mut m.ticks)),
            Entry::Heading { .. } => None,
        }
    }

    pub fn fact(self, label: &str, text: TextValue) -> Self {
        if let Entry::Meter(m) = self.entry {
            m.facts.push((Arc::from(label), text));
        }
        self
    }

    pub fn sub(mut self, text: TextValue) -> Self {
        if let Some((sub, ..)) = self.meter() {
            *sub = Some(text);
        }
        self
    }

    pub fn note(mut self, text: TextValue) -> Self {
        if let Some((_, note, ..)) = self.meter() {
            *note = Some(text);
        }
        self
    }

    pub fn short_note(self, text: TextValue) -> Self {
        if let Entry::Meter(m) = self.entry {
            m.short_note = Some(text);
        }
        self
    }

    pub fn detail(mut self, detail: &str) -> Self {
        if let Some((_, _, d, _)) = self.meter() {
            *d = Text::new(detail).ok();
        }
        self
    }

    pub fn threshold(mut self, at: Value, label: Option<TextValue>) -> Self {
        if let Some((.., ticks)) = self.meter() {
            ticks.push(Threshold { at, label });
        }
        self
    }
}

pub struct HeadingMut<'a> {
    entry: &'a mut Entry,
}

impl HeadingMut<'_> {
    pub fn count(self, text: TextValue) -> Self {
        if let Entry::Heading { count, .. } = self.entry {
            *count = Some(text);
        }
        self
    }

    pub fn caption(self, text: TextValue) -> Self {
        if let Entry::Heading { caption, .. } = self.entry {
            *caption = Some(text);
        }
        self
    }
}

impl MeterBuilder {
    pub fn new(hour: i32, label: &str, format: Format) -> Self {
        Self {
            hour,
            spec: MeterSpec { figure: Figure::Value, media: Media::Flag, height: Height::Regular, ends: false, empty: None },
            value: (label.into(), format),
            max_label: Arc::from("Full track"),
            note_label: Arc::from("Note"),
            chip_label: Arc::from("Detail"),
            entries: Vec::new(),
        }
    }

    pub fn figure(&mut self, figure: Figure) -> &mut Self {
        self.spec.figure = figure;
        self
    }

    pub fn pictures(&mut self) -> &mut Self {
        self.spec.media = Media::Picture;
        self
    }

    pub fn compact(&mut self) -> &mut Self {
        self.spec.height = Height::Compact;
        self
    }

    pub fn ends(&mut self) -> &mut Self {
        self.spec.ends = true;
        self
    }

    pub fn empty_because(&mut self, label: &str, why: impl Into<widget_data::body::Why>) -> &mut Self {
        self.spec.empty = Some(widget_data::body::Empty::because(label, why));
        self
    }

    pub fn max_label(&mut self, label: &str) -> &mut Self {
        self.max_label = label.into();
        self
    }

    pub fn note_label(&mut self, label: &str) -> &mut Self {
        self.note_label = label.into();
        self
    }

    pub fn chip_label(&mut self, label: &str) -> &mut Self {
        self.chip_label = label.into();
        self
    }

    pub fn section(&mut self, key: &str, title: TextValue) -> HeadingMut<'_> {
        self.entries.push(Entry::Heading { key: RowKey::from(key), title, count: None, caption: None });
        HeadingMut { entry: self.entries.last_mut().expect("just pushed") }
    }

    pub fn meter(&mut self, key: &str, who: Who, value: Value, max: Value) -> MeterMut<'_> {
        self.push(key, who, None, value, max)
    }

    pub fn pair(&mut self, key: &str, owner: Who, target: Who, value: Value, max: Value) -> MeterMut<'_> {
        self.push(key, owner, Some(target), value, max)
    }

    pub fn chip(&mut self, line: &str, key: &str, owner: Who, target: Who, said: TextValue) -> MeterMut<'_> {
        let m = self.push(key, owner, Some(target), Value::Zero, Value::Zero);
        if let Entry::Meter(p) = m.entry {
            p.chip = Some((RowKey::from(line), said));
        }
        MeterMut { entry: self.entries.last_mut().expect("just pushed") }
    }

    fn push(&mut self, key: &str, who: Who, pair: Option<Who>, value: Value, max: Value) -> MeterMut<'_> {
        self.entries.push(Entry::Meter(Box::new(Pending { key: RowKey::from(key), who, pair, value, max, sub: None, note: None, short_note: None, detail: None, ticks: Vec::new(), facts: Vec::new(), chip: None })));
        MeterMut { entry: self.entries.last_mut().expect("just pushed") }
    }

    pub fn build(self) -> Result<Valid<MeterModel>, Refusal> {
        let ticks = self.entries.iter().map(|e| if let Entry::Meter(m) = e { m.ticks.len() } else { 0 }).max().unwrap_or(0);
        let format = self.value.1.clone();
        let mut columns: Vec<Column> = BASE.iter().map(|k| Column::new(*k, *k)).collect();
        columns[BASE.iter().position(|k| *k == col::VALUE).expect("value column")] = Column::new(col::VALUE, self.value.0.clone()).format(format.clone());
        columns[BASE.iter().position(|k| *k == col::MAX).expect("max column")] = Column::new(col::MAX, self.max_label.clone()).format(format.clone());
        columns.push(Column::new(col::NOTE, self.note_label.clone()));
        if self.entries.iter().any(|e| matches!(e, Entry::Meter(m) if m.short_note.is_some())) {
            columns.push(Column::new(col::SHORT_NOTE, self.note_label.clone()));
        }
        for k in 0..ticks {
            columns.push(Column::new(col::tick(k), format!("Threshold {}", k + 1)).format(format.clone()));
            columns.push(Column::new(col::tick_label(k), col::tick_label(k)));
        }
        let mut fact_labels: Vec<Arc<str>> = Vec::new();
        for e in &self.entries {
            if let Entry::Meter(m) = e {
                for (label, _) in &m.facts {
                    if !fact_labels.contains(label) {
                        fact_labels.push(label.clone());
                    }
                }
            }
        }
        for (k, label) in fact_labels.iter().enumerate() {
            columns.push(Column::new(col::fact(k), label.clone()));
        }
        if self.entries.iter().any(|e| matches!(e, Entry::Meter(m) if m.chip.is_some())) {
            columns.push(Column::new(col::CHIP, self.chip_label.clone()));
            columns.push(Column::new(col::LINE, col::LINE));
        }
        let at = |key: &str| columns.iter().position(|c| &*c.key == key).expect("declared column");
        let (name, art, pair, pair_art, sub, section, count, caption, action, value, max) =
            (at(col::NAME), at(col::ART), at(col::PAIR), at(col::PAIR_ART), at(col::SUB), at(col::SECTION), at(col::COUNT), at(col::CAPTION), at(col::ACTION), at(col::VALUE), at(col::MAX));
        let text = |t: Option<TextValue>| t.map_or(Cell::Empty, Cell::Text);
        let mut table = Table::new(columns.clone());
        for e in self.entries {
            let mut cells = vec![Cell::Empty; columns.len()];
            let key = match e {
                Entry::Heading { key, title, count: n, caption: c } => {
                    cells[name] = Cell::Text(title.clone());
                    cells[section] = Cell::Text(title);
                    cells[count] = text(n);
                    cells[caption] = text(c);
                    key
                }
                Entry::Meter(boxed) => {
                    let Pending { key, who, pair: p, value: v, max: m, sub: s, note, short_note, detail, ticks, facts, chip } = *boxed;
                    cells[name] = Cell::Text(who.name);
                    cells[art] = who.art.map_or(Cell::Empty, Cell::Art);
                    if let Some(p) = p {
                        cells[pair] = Cell::Text(p.name);
                        cells[pair_art] = p.art.map_or(Cell::Empty, Cell::Art);
                    }
                    cells[sub] = text(s);
                    cells[NOTE_AT] = text(note);
                    if let Some(short) = short_note {
                        cells[at(col::SHORT_NOTE)] = Cell::Text(short);
                    }
                    cells[action] = detail.map_or(Cell::Empty, |d| Cell::Text(TextValue::Known(d)));
                    match chip {
                        Some((line, said)) => {
                            cells[at(col::CHIP)] = Cell::Text(said);
                            cells[at(col::LINE)] = Cell::Key(line);
                        }
                        None => {
                            cells[value] = Cell::Value(v);
                            cells[max] = Cell::Value(m);
                        }
                    }
                    for (k, t) in ticks.into_iter().enumerate() {
                        cells[at(&col::tick(k))] = Cell::Value(t.at);
                        cells[at(&col::tick_label(k))] = text(t.label);
                    }
                    for (label, t) in facts {
                        if let Some(k) = fact_labels.iter().position(|l| *l == label) {
                            cells[at(&col::fact(k))] = Cell::Text(t);
                        }
                    }
                    key
                }
            };
            if table.push(key.clone(), cells).is_err() {
                return Err(BuildError::DuplicateKey(key).into());
            }
        }
        Valid::new(MeterModel { hour: self.hour, spec: Spec(self.spec), rows: table })
    }
}

fn tag<T: PartialEq>(all: &[T], v: &T) -> u8 {
    all.iter().position(|x| x == v).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX)
}

fn pick<T: Copy>(all: &[T], r: &mut Reader<'_>) -> Result<T, CodecError> {
    let t = r.u8()?;
    all.get(usize::from(t)).copied().ok_or(CodecError::BadTag(t))
}

impl Codec for MeterSpec {
    fn encode(&self, w: &mut Writer) {
        w.u8(tag(FIGURES, &self.figure));
        w.u8(tag(MEDIA, &self.media));
        w.u8(tag(HEIGHTS, &self.height));
        w.bool(self.ends);
        w.opt(&self.empty, |w, e| {
            w.str(e.label());
            w.opt(&e.why(), |w, why| why.encode(w));
        });
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let (figure, media, height, ends) = (pick(FIGURES, r)?, pick(MEDIA, r)?, pick(HEIGHTS, r)?, r.bool()?);
        let empty = r.opt(|r| {
            let label = r.str()?;
            Ok(match r.opt(widget_data::body::Why::decode)? {
                Some(why) => widget_data::body::Empty::because(&label, why),
                None => widget_data::body::Empty::new(&label),
            })
        })?;
        Ok(MeterSpec { figure, media, height, ends, empty })
    }
}

impl Codec for MeterModel {
    fn encode(&self, w: &mut Writer) {
        w.i64(i64::from(self.hour));
        self.spec.encode(w);
        self.rows.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
        let spec = Spec::decode(r)?;
        Ok(MeterModel { hour, spec, rows: Table::decode(r)? })
    }
}

impl Codec for MeterDelta {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.hour, |w, h| w.i64(i64::from(*h)));
        w.opt(&self.spec, |w, s| s.encode(w));
        self.rows.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
        let spec = r.opt(MeterSpec::decode)?;
        Ok(MeterDelta { hour, spec, rows: TableDelta::decode(r)? })
    }
}
