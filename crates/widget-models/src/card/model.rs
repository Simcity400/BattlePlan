use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use widget_data::model::{Cell, Codec, CodecError, Column, DeltaError, Model, Reader, Refusal, Row, RowKey, Scalars, ScalarsDelta, Spec, Table, TableDelta, Valid, Writer};
use widget_data::value::{Reason, Text};
use widget_data::{Art, Format, NumberFormat, Percent, TextValue, Value};
use crate::meter::{Figure, MeterBuilder, MeterDelta, MeterModel, MeterMut, Who};

pub mod col {
    pub const KIND: &str = "kind";
    pub const TITLE: &str = "title";
    pub const COUNT: &str = "count";
    pub const SUB: &str = "sub";
    pub const SUB_ART: &str = "sub.art";
    pub const FLAG: &str = "flag";
    pub const ART: &str = "art";
    pub const DATE: &str = "date";
    pub const PLACE: &str = "place";
    pub const METER: &str = "meter";
    pub const FIGURE: &str = "figure";
    pub const FIGURE_LABEL: &str = "figure.label";
    pub const FIGURE_LED: &str = "figure.led";
    pub const STATE: &str = "state";
    pub const STATE_MARK: &str = "state.mark";
    pub const GUTTER: &str = "gutter";
    pub const NONE: &str = "none";
    pub const DETAIL: &str = "detail";
    pub const LOOK: &str = "look";
    pub const TIP: &str = "tip";
    pub const ITEM: &str = "item:";

    pub fn item(k: usize) -> String {
        format!("{ITEM}{k}")
    }

    pub fn item_at(key: &str) -> Option<usize> {
        key.strip_prefix(ITEM)?.parse().ok()
    }
}

pub const FLAG_KEY: &str = "flag";
pub const THEN: &str = ".then";

pub mod profile {
    pub const ART: &str = "profile.art";
    pub const NAME: &str = "profile.name";
    pub const SUB: &str = "profile.sub";
    pub const SUB_ART: &str = "profile.sub.art";
    pub const STATE: &str = "profile.state";
    pub const STATE_MARK: &str = "profile.state.mark";
    pub const LINE: &str = "profile.line";
    pub const METER: &str = "profile.meter";
    pub const METER_KEY: &str = "profile";
    pub const ALL: &[&str] = &[ART, NAME, SUB, SUB_ART, STATE, STATE_MARK, LINE, METER];
}

pub mod tip {
    pub const TARGET: &str = "target";
    pub const LABEL: &str = "label";
    pub const VALUE: &str = "value";
    pub const TONE: &str = "tone";
    pub const HERO: &str = "hero:";
    pub const TONES: &[widget_data::Tone] = &[widget_data::Tone::Default, widget_data::Tone::Positive, widget_data::Tone::Negative, widget_data::Tone::Muted];

    pub fn hero(key: &str) -> String {
        format!("{HERO}{key}")
    }
}

fn tip_columns() -> Vec<Column> {
    vec![Column::new(tip::TARGET, "Row"), Column::new(tip::LABEL, "Label"), Column::new(tip::VALUE, "Value"), Column::new(tip::TONE, "Tone")]
}

pub fn then_key(hero: &str) -> String {
    format!("{hero}{THEN}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowKind {
    Section,
    Item,
    List,
    Meter,
}

pub const KINDS: &[RowKind] = &[RowKind::Section, RowKind::Item, RowKind::List, RowKind::Meter];

impl RowKind {
    pub fn code(self) -> i64 {
        code_of(KINDS, &self)
    }

    pub fn of(code: i64) -> Option<RowKind> {
        usize::try_from(code).ok().and_then(|i| KINDS.get(i)).copied()
    }

    pub fn word(self) -> &'static str {
        match self {
            RowKind::Section => "section",
            RowKind::Item => "item",
            RowKind::List => "list",
            RowKind::Meter => "meter",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StateMark {
    Running,
    Waiting,
    Done,
    Ended,
}

pub const MARKS: &[StateMark] = &[StateMark::Running, StateMark::Waiting, StateMark::Done, StateMark::Ended];

impl StateMark {
    pub fn code(self) -> i64 {
        code_of(MARKS, &self)
    }

    pub fn of(code: i64) -> Option<StateMark> {
        usize::try_from(code).ok().and_then(|i| MARKS.get(i)).copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ItemLook {
    #[default]
    Row,
    Lead,
    Tile,
    Mark,
}

pub const LOOKS: &[ItemLook] = &[ItemLook::Row, ItemLook::Lead, ItemLook::Tile, ItemLook::Mark];

impl ItemLook {
    pub fn code(self) -> i64 {
        code_of(LOOKS, &self)
    }

    pub fn of(code: i64) -> Option<ItemLook> {
        usize::try_from(code).ok().and_then(|i| LOOKS.get(i)).copied()
    }

    pub fn tiled(self) -> bool {
        matches!(self, ItemLook::Tile | ItemLook::Mark)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum HeroLook {
    #[default]
    Figure,
    Skill,
    Badge,
}

pub const HERO_LOOKS: &[HeroLook] = &[HeroLook::Figure, HeroLook::Skill, HeroLook::Badge];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArtShape {
    Icon,
    Square,
    Wide,
    Portrait,
}

pub const SHAPES: &[ArtShape] = &[ArtShape::Icon, ArtShape::Square, ArtShape::Wide, ArtShape::Portrait];

fn code_of<T: PartialEq>(all: &[T], v: &T) -> i64 {
    all.iter().position(|x| x == v).and_then(|i| i64::try_from(i).ok()).unwrap_or(i64::MAX)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hero {
    pub key: Arc<str>,
    pub label: Arc<str>,
    pub format: Format,
    pub change: Option<Format>,
    pub look: HeroLook,
    pub art: Option<Art>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CardSpec {
    pub heroes: Vec<Hero>,
    pub change: Arc<str>,
    pub date: bool,
    pub flag: bool,
    pub art: Option<ArtShape>,
    pub place: bool,
    pub state: bool,
    pub gutter: bool,
    pub strong: bool,
    pub plate: bool,
    pub empty: Option<widget_data::body::Empty>,
}

impl Default for CardSpec {
    fn default() -> Self {
        CardSpec { heroes: Vec::new(), change: Arc::from(CHANGE_LABEL), date: false, flag: false, art: None, place: false, state: false, gutter: false, strong: false, plate: false, empty: None }
    }
}

pub const CHANGE_LABEL: &str = "in 30 days";

#[derive(Clone, Debug, PartialEq)]
pub struct CardModel {
    pub hour: i32,
    pub spec: Spec<CardSpec>,
    pub head: Scalars,
    pub rows: Table,
    pub meters: MeterModel,
    pub tips: Table,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct CardDelta {
    pub hour: Option<i32>,
    pub spec: Option<CardSpec>,
    pub head: ScalarsDelta,
    pub rows: TableDelta,
    pub meters: MeterDelta,
    pub tips: TableDelta,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    DuplicateKey(RowKey),
    DuplicateColumn(Arc<str>),
    MissingColumn(&'static str),
    StrayColumn(Arc<str>),
    WrongCell { row: RowKey, column: Arc<str> },
    NoKind(RowKey),
    NotHeld { row: RowKey, column: Arc<str>, kind: RowKind },
    Needs { row: RowKey, column: &'static str, kind: RowKind },
    Half { row: RowKey, column: &'static str },
    UnknownMark(RowKey),
    DateWords(RowKey),
    ItemGap { row: RowKey, column: Arc<str> },
    Undeclared { row: RowKey, column: &'static str },
    Future(RowKey),
    MeterMissing(RowKey),
    MeterTwice(RowKey),
    MeterUnplaced(RowKey),
    MeterHeading(RowKey),
    HeroTwice(Arc<str>),
    HeroReserved(Arc<str>),
    HeroReading(Arc<str>),
    HeroEarlier(Arc<str>),
    StrayFigure(Arc<str>),
    FlagArt,
    UnknownLook(RowKey),
    ProfileCell(Arc<str>),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::DuplicateKey(k) => write!(f, "two card rows share the key {k:?}"),
            BuildError::DuplicateColumn(c) => write!(f, "the column {c:?} is declared twice"),
            BuildError::MissingColumn(c) => write!(f, "a card needs the column {c:?}"),
            BuildError::StrayColumn(c) => write!(f, "the column {c:?} is not one a card draws"),
            BuildError::WrongCell { row, column } => write!(f, "row {row:?} holds a cell of the wrong kind in {column:?}"),
            BuildError::NoKind(row) => write!(f, "row {row:?} holds no kind a card can draw it as"),
            BuildError::NotHeld { row, column, kind } => write!(f, "a {} row holds no {column:?}, and row {row:?} does", kind.word()),
            BuildError::Needs { row, column, kind } => write!(f, "a {} row needs its {column:?}, and row {row:?} has none", kind.word()),
            BuildError::Half { row, column } => write!(f, "row {row:?} holds half of a pair; it needs its {column:?} too"),
            BuildError::UnknownMark(row) => write!(f, "row {row:?} holds a state mark a card cannot draw"),
            BuildError::DateWords(row) => write!(f, "row {row:?} holds words in its date; a date holds its hour, or the reason it was not recorded"),
            BuildError::ItemGap { row, column } => write!(f, "list row {row:?} leaves {column:?} empty before a later item"),
            BuildError::Undeclared { row, column } => write!(f, "row {row:?} holds a {column:?} cell, but the card declares no {column:?} column"),
            BuildError::Future(row) => write!(f, "row {row:?} is dated after the card's hour; a card shows nothing from after the hour it is read at"),
            BuildError::MeterMissing(row) => write!(f, "row {row:?} names a meter the card does not hold"),
            BuildError::MeterTwice(row) => write!(f, "row {row:?} places a meter another row already places"),
            BuildError::MeterUnplaced(row) => write!(f, "the meter {row:?} is placed by no card row"),
            BuildError::MeterHeading(row) => write!(f, "the meter {row:?} is a heading; a card's meters hold no headings, its sections are the card's"),
            BuildError::HeroTwice(k) => write!(f, "two hero figures share the key {k:?}"),
            BuildError::HeroReserved(k) => write!(f, "the hero key {k:?} is reserved for the flag or an earlier reading"),
            BuildError::HeroReading(k) => write!(f, "the hero figure {k:?} needs its reading; a reading that was not recorded is still a reading"),
            BuildError::HeroEarlier(k) => write!(f, "the hero figure {k:?} shows a change and needs its earlier reading, or holds an earlier reading it does not show"),
            BuildError::StrayFigure(k) => write!(f, "the head holds {k:?}, a figure the card does not declare"),
            BuildError::FlagArt => write!(f, "the head's flag holds something other than a picture"),
            BuildError::UnknownLook(row) => write!(f, "row {row:?} holds a look a card cannot draw"),
            BuildError::ProfileCell(k) => write!(f, "the head's {k:?} holds a cell of the wrong kind"),
        }
    }
}

impl std::error::Error for BuildError {}

impl From<BuildError> for Refusal {
    fn from(e: BuildError) -> Refusal {
        let said = Refusal::new(e.to_string());
        match e {
            BuildError::DuplicateKey(row)
            | BuildError::NoKind(row)
            | BuildError::UnknownMark(row)
            | BuildError::MeterMissing(row)
            | BuildError::MeterTwice(row)
            | BuildError::MeterUnplaced(row)
            | BuildError::MeterHeading(row)
            | BuildError::UnknownLook(row) => said.row(row),
            BuildError::DateWords(row) | BuildError::Future(row) => said.row(row).column(col::DATE),
            BuildError::WrongCell { row, column } | BuildError::NotHeld { row, column, .. } | BuildError::ItemGap { row, column } => said.row(row).column(column),
            BuildError::Needs { row, column, .. } | BuildError::Half { row, column } | BuildError::Undeclared { row, column } => said.row(row).column(column),
            BuildError::DuplicateColumn(column) | BuildError::StrayColumn(column) => said.column(column),
            BuildError::MissingColumn(column) => said.column(column),
            BuildError::HeroTwice(k) | BuildError::HeroReserved(k) | BuildError::HeroReading(k) | BuildError::HeroEarlier(k) | BuildError::StrayFigure(k) => said.column(k),
            BuildError::FlagArt => said.column(FLAG_KEY),
            BuildError::ProfileCell(k) => said.column(k),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Int,
    Text,
    Art,
    Key,
    Date,
}

fn kind_of(key: &str) -> Option<Kind> {
    Some(match key {
        col::KIND | col::STATE_MARK | col::LOOK | col::FIGURE_LED => Kind::Int,
        col::FLAG | col::ART | col::SUB_ART => Kind::Art,
        col::METER => Kind::Key,
        col::DATE => Kind::Date,
        col::TITLE | col::COUNT | col::SUB | col::PLACE | col::FIGURE | col::FIGURE_LABEL | col::STATE | col::GUTTER | col::NONE | col::DETAIL | col::TIP => Kind::Text,
        k if col::item_at(k).is_some() => Kind::Text,
        _ => return None,
    })
}

fn fits(kind: Kind, cell: &Cell) -> bool {
    matches!(
        (kind, cell),
        (_, Cell::Empty) | (Kind::Int, Cell::Int(_)) | (Kind::Text, Cell::Text(_)) | (Kind::Art, Cell::Art(_)) | (Kind::Key, Cell::Key(_)) | (Kind::Date, Cell::Int(_) | Cell::Text(_))
    )
}

fn holds(kind: RowKind, key: &str) -> bool {
    if key == col::KIND {
        return true;
    }
    match kind {
        RowKind::Section => matches!(key, col::TITLE | col::COUNT),
        RowKind::Item => matches!(
            key,
            col::TITLE
                | col::SUB
                | col::SUB_ART
                | col::FLAG
                | col::ART
                | col::DATE
                | col::PLACE
                | col::METER
                | col::FIGURE
                | col::FIGURE_LABEL
                | col::FIGURE_LED
                | col::STATE
                | col::STATE_MARK
                | col::DETAIL
                | col::LOOK
                | col::TIP
        ),
        RowKind::List => key == col::GUTTER || key == col::NONE || col::item_at(key).is_some(),
        RowKind::Meter => matches!(key, col::GUTTER | col::METER | col::DETAIL),
    }
}

fn needs(kind: RowKind) -> &'static str {
    match kind {
        RowKind::Section | RowKind::Item => col::TITLE,
        RowKind::List => col::NONE,
        RowKind::Meter => col::METER,
    }
}

pub const BASE: &[&str] = &[
    col::KIND,
    col::TITLE,
    col::COUNT,
    col::SUB,
    col::SUB_ART,
    col::FLAG,
    col::ART,
    col::DATE,
    col::PLACE,
    col::METER,
    col::FIGURE,
    col::FIGURE_LABEL,
    col::FIGURE_LED,
    col::STATE,
    col::STATE_MARK,
    col::GUTTER,
    col::NONE,
    col::DETAIL,
    col::LOOK,
    col::TIP,
];

fn label_of(key: &str) -> &'static str {
    match key {
        col::KIND => "Kind",
        col::TITLE => "Name",
        col::COUNT => "Count",
        col::SUB => "Detail",
        col::SUB_ART => "Owner flag",
        col::FLAG => "Flag",
        col::ART => "Picture",
        col::DATE => "Date",
        col::PLACE => "Place",
        col::METER => "Meter",
        col::FIGURE => "Figure",
        col::FIGURE_LABEL => "Figure label",
        col::FIGURE_LED => "Figure led by its label",
        col::STATE => "State",
        col::STATE_MARK => "State mark",
        col::GUTTER => "Label",
        col::NONE => "None",
        col::LOOK => "Look",
        col::TIP => "Description",
        _ => "Detail window",
    }
}

pub fn check_columns(columns: &[Column]) -> Result<(), BuildError> {
    let mut seen = HashSet::with_capacity(columns.len());
    for c in columns {
        if !seen.insert(&*c.key) {
            return Err(BuildError::DuplicateColumn(c.key.clone()));
        }
        if kind_of(&c.key).is_none() {
            return Err(BuildError::StrayColumn(c.key.clone()));
        }
    }
    match BASE.iter().find(|k| !seen.contains(**k)) {
        Some(missing) => Err(BuildError::MissingColumn(missing)),
        None => Ok(()),
    }
}

fn declared(spec: &CardSpec, key: &str) -> bool {
    match key {
        col::DATE => spec.date,
        col::FLAG => spec.flag,
        col::ART => spec.art.is_some(),
        col::PLACE => spec.place,
        col::STATE | col::STATE_MARK => spec.state,
        col::GUTTER => spec.gutter,
        _ => true,
    }
}

const PAIRS: &[(&str, &str)] = &[(col::STATE, col::STATE_MARK), (col::FIGURE, col::FIGURE_LABEL)];

const DECLARED: &[&str] = &[col::DATE, col::FLAG, col::ART, col::PLACE, col::STATE, col::GUTTER];

pub fn check_row(spec: &CardSpec, hour: i32, columns: &[Column], row: &Row) -> Result<(), BuildError> {
    let key = || row.key.clone();
    let at = |name: &str| columns.iter().position(|c| &*c.key == name).and_then(|i| row.cells.get(i));
    for (c, cell) in columns.iter().zip(&row.cells) {
        if !kind_of(&c.key).is_some_and(|k| fits(k, cell)) {
            return Err(BuildError::WrongCell { row: key(), column: c.key.clone() });
        }
    }
    let kind = match at(col::KIND) {
        Some(Cell::Int(code)) => RowKind::of(*code).ok_or_else(|| BuildError::NoKind(key()))?,
        _ => return Err(BuildError::NoKind(key())),
    };
    for (c, cell) in columns.iter().zip(&row.cells) {
        if !matches!(cell, Cell::Empty) && !holds(kind, &c.key) {
            return Err(BuildError::NotHeld { row: key(), column: c.key.clone(), kind });
        }
    }
    let filled = |name: &str| at(name).is_some_and(|c| !matches!(c, Cell::Empty));
    let needed = needs(kind);
    if !filled(needed) {
        return Err(BuildError::Needs { row: key(), column: needed, kind });
    }
    for &(a, b) in PAIRS {
        match (filled(a), filled(b)) {
            (true, false) => return Err(BuildError::Half { row: key(), column: b }),
            (false, true) => return Err(BuildError::Half { row: key(), column: a }),
            _ => {}
        }
    }
    if let Some(Cell::Int(code)) = at(col::STATE_MARK)
        && StateMark::of(*code).is_none()
    {
        return Err(BuildError::UnknownMark(key()));
    }
    if let Some(Cell::Int(code)) = at(col::LOOK)
        && ItemLook::of(*code).is_none()
    {
        return Err(BuildError::UnknownLook(key()));
    }
    match at(col::DATE) {
        Some(Cell::Text(TextValue::Known(_) | TextValue::Partial { .. })) => return Err(BuildError::DateWords(key())),
        Some(Cell::Int(h)) if *h > i64::from(hour) => return Err(BuildError::Future(key())),
        _ => {}
    }
    if let Some(&column) = DECLARED.iter().find(|c| filled(c) && !declared(spec, c)) {
        return Err(BuildError::Undeclared { row: key(), column });
    }
    if kind == RowKind::List {
        let mut items: Vec<(usize, &Column, bool)> = columns.iter().zip(&row.cells).filter_map(|(c, cell)| Some((col::item_at(&c.key)?, c, matches!(cell, Cell::Empty)))).collect();
        items.sort_by_key(|(k, ..)| *k);
        if let Some(gap) = items.windows(1 + 1).find(|w| w[0].2 && !w[1].2) {
            return Err(BuildError::ItemGap { row: key(), column: gap[0].1.key.clone() });
        }
    }
    Ok(())
}

fn hero_check(spec: &CardSpec) -> Result<(), BuildError> {
    let mut seen = HashSet::with_capacity(spec.heroes.len());
    for h in &spec.heroes {
        if &*h.key == FLAG_KEY || h.key.ends_with(THEN) || profile::ALL.contains(&&*h.key) {
            return Err(BuildError::HeroReserved(h.key.clone()));
        }
        if !seen.insert(&*h.key) {
            return Err(BuildError::HeroTwice(h.key.clone()));
        }
    }
    Ok(())
}

pub fn check_scalar(spec: &CardSpec, key: &str, cell: &Cell) -> Result<(), BuildError> {
    if key == FLAG_KEY {
        return if matches!(cell, Cell::Art(_) | Cell::Empty) { Ok(()) } else { Err(BuildError::FlagArt) };
    }
    if let Some(&k) = profile::ALL.iter().find(|k| **k == key) {
        let fits = match k {
            profile::ART | profile::SUB_ART => matches!(cell, Cell::Art(_) | Cell::Empty),
            profile::STATE_MARK => match cell {
                Cell::Int(code) => StateMark::of(*code).is_some(),
                other => matches!(other, Cell::Empty),
            },
            profile::METER => matches!(cell, Cell::Key(_) | Cell::Empty),
            _ => matches!(cell, Cell::Text(_) | Cell::Empty),
        };
        return if fits { Ok(()) } else { Err(BuildError::ProfileCell(Arc::from(key))) };
    }

    let (hero, earlier) = match key.strip_suffix(THEN) {
        Some(h) => (h, true),
        None => (key, false),
    };
    let Some(h) = spec.heroes.iter().find(|h| &*h.key == hero) else {
        return Err(BuildError::StrayFigure(Arc::from(key)));
    };
    match (earlier, cell) {
        (false, Cell::Value(_)) => Ok(()),
        (false, _) => Err(BuildError::HeroReading(h.key.clone())),
        (true, Cell::Value(_)) if h.change.is_some() => Ok(()),
        (true, Cell::Empty) if h.change.is_none() => Ok(()),
        (true, _) => Err(BuildError::HeroEarlier(h.key.clone())),
    }
}

pub fn check_head(spec: &CardSpec, head: &Scalars) -> Result<(), BuildError> {
    hero_check(spec)?;
    for (k, c) in head.entries() {
        check_scalar(spec, k, c)?;
    }
    for h in &spec.heroes {
        check_scalar(spec, &h.key, head.get(&h.key))?;
        check_scalar(spec, &then_key(&h.key), head.get(&then_key(&h.key)))?;
    }
    Ok(())
}

fn meter_heading(meters: &MeterModel, i: usize) -> bool {
    meters.rows.column(crate::meter::col::SECTION).is_some_and(|c| !matches!(meters.rows.cell(i, c), Cell::Empty))
}

pub fn check_links(rows: &Table, head: &Scalars, meters: &MeterModel) -> Result<(), BuildError> {
    let mut placed: HashSet<&RowKey> = HashSet::new();
    if let Cell::Key(k) = head.get(profile::METER) {
        if meters.rows.position(k).is_none() {
            return Err(BuildError::MeterMissing(k.clone()));
        }
        placed.insert(k);
    }
    if let Some(c) = rows.column(col::METER) {
        for (i, r) in rows.rows().iter().enumerate() {
            if let Cell::Key(k) = rows.cell(i, c) {
                if meters.rows.position(k).is_none() {
                    return Err(BuildError::MeterMissing(r.key.clone()));
                }
                if !placed.insert(k) {
                    return Err(BuildError::MeterTwice(r.key.clone()));
                }
            }
        }
    }
    for (i, m) in meters.rows.rows().iter().enumerate() {
        if meter_heading(meters, i) {
            return Err(BuildError::MeterHeading(m.key.clone()));
        }
        if !placed.contains(&m.key) {
            return Err(BuildError::MeterUnplaced(m.key.clone()));
        }
    }
    Ok(())
}

pub fn check(m: &CardModel) -> Result<(), Refusal> {
    let spec = &m.spec.0;
    check_head(spec, &m.head)?;
    check_columns(m.rows.columns())?;
    for r in m.rows.rows() {
        check_row(spec, m.hour, m.rows.columns(), r)?;
    }
    m.meters.check()?;
    check_links(&m.rows, &m.head, &m.meters)?;
    Ok(())
}

pub const CANNOT: &str = "the change cannot be applied to this card";

fn touches(t: &Table, d: &TableDelta, keys: &[&str]) -> bool {
    let at: Vec<u32> = keys.iter().filter_map(|k| t.column(k)).filter_map(|i| u32::try_from(i).ok()).collect();
    d.cells.iter().any(|(_, c, _)| at.contains(c))
}

fn structural(m: &CardModel, d: &CardDelta) -> bool {
    d.spec.is_some()
        || d.hour.is_some_and(|h| h < m.hour)
        || d.rows.reorders()
        || d.meters.rows.reorders()
        || !d.head.removed.is_empty()
        || touches(&m.rows, &d.rows, &[col::KIND, col::METER])
        || touches(&m.meters.rows, &d.meters.rows, &[crate::meter::col::SECTION])
}

fn admits(m: &CardModel, d: &CardDelta) -> Result<(), Refusal> {
    m.meters.admits(&d.meters)?;
    if structural(m, d) {
        let mut after = m.clone();
        after.change(d).map_err(|e| Refusal::new(format!("{CANNOT}: {e}")))?;
        return check(&after);
    }
    let refused = |e: DeltaError| Refusal::new(format!("{CANNOT}: {e}"));
    m.rows.check(&d.rows).map_err(refused)?;
    m.meters.rows.check(&d.meters.rows).map_err(refused)?;
    let spec = &m.spec.0;
    let hour = d.hour.unwrap_or(m.hour);
    for (k, c) in &d.head.set {
        check_scalar(spec, k, c)?;
    }
    let mut changed: HashMap<&RowKey, Vec<(usize, &Cell)>> = HashMap::new();
    for (k, c, cell) in &d.rows.cells {
        if let Ok(c) = usize::try_from(*c) {
            changed.entry(k).or_default().push((c, cell));
        }
    }
    for (key, cells) in changed {
        let Some(r) = m.rows.row(key) else { continue };
        let mut r = r.clone();
        for (c, cell) in cells {
            if let Some(slot) = r.cells.get_mut(c) {
                *slot = cell.clone();
            }
        }
        check_row(spec, hour, m.rows.columns(), &r)?;
    }
    Ok(())
}

impl Model for CardModel {
    type Delta = CardDelta;

    fn diff(&self, next: &Self) -> CardDelta {
        CardDelta {
            hour: (self.hour != next.hour).then_some(next.hour),
            spec: self.spec.diff(&next.spec),
            head: self.head.diff(&next.head),
            rows: self.rows.diff(&next.rows),
            meters: self.meters.diff(&next.meters),
            tips: self.tips.diff(&next.tips),
        }
    }

    fn change(&mut self, d: &CardDelta) -> Result<(), DeltaError> {
        self.rows.check(&d.rows)?;
        self.meters.rows.check(&d.meters.rows)?;
        self.tips.check(&d.tips)?;
        self.rows.change(&d.rows)?;
        self.meters.change(&d.meters)?;
        self.tips.change(&d.tips)?;
        self.head.change(&d.head)?;
        if let Some(h) = d.hour {
            self.hour = h;
        }
        self.spec.change(&d.spec)
    }

    fn check(&self) -> Result<(), Refusal> {
        check(self)
    }

    fn admits(&self, d: &CardDelta) -> Result<(), Refusal> {
        admits(self, d)
    }
}

pub const NO_NAME: &str = "This recording does not hold this name";

pub fn named(text: &str) -> TextValue {
    TextValue::from_option(Some(text), Reason::new(NO_NAME).expect("a fixed reason"))
}

#[derive(Clone, Debug)]
enum Entry {
    Section { key: RowKey, title: TextValue, count: Option<TextValue> },
    Item(Box<Item>),
    List { key: RowKey, gutter: Option<TextValue>, items: Vec<TextValue>, none: TextValue },
    Meter { key: RowKey, gutter: Option<TextValue>, detail: Option<Text> },
}

#[derive(Clone, Debug)]
struct Item {
    key: RowKey,
    title: TextValue,
    sub: Option<TextValue>,
    sub_art: Option<Art>,
    flag: Option<Art>,
    art: Option<Art>,
    date: Option<Cell>,
    place: Option<TextValue>,
    meter: bool,
    figure: Option<(TextValue, TextValue, bool)>,
    state: Option<(StateMark, TextValue)>,
    detail: Option<Text>,
    look: ItemLook,
    tip: Option<TextValue>,
}

pub struct ItemMut<'a> {
    item: &'a mut Item,
    meters: &'a mut MeterBuilder,
    tips: &'a mut Vec<Tip>,
}

type Tip = (String, TextValue, TextValue, widget_data::Tone);

impl ItemMut<'_> {
    pub fn sub(self, text: TextValue) -> Self {
        self.item.sub = Some(text);
        self
    }

    pub fn sub_flag(self, art: Art) -> Self {
        self.item.sub_art = Some(art);
        self
    }

    pub fn flag(self, art: Art) -> Self {
        self.item.flag = Some(art);
        self
    }

    pub fn art(self, art: Art) -> Self {
        self.item.art = Some(art);
        self
    }

    pub fn date(self, hour: i32) -> Self {
        self.item.date = Some(Cell::Int(i64::from(hour)));
        self
    }

    pub fn date_not_recorded(self, reason: Reason) -> Self {
        self.item.date = Some(Cell::Text(TextValue::NotRecorded(reason)));
        self
    }

    pub fn place(self, text: TextValue) -> Self {
        self.item.place = Some(text);
        self
    }

    pub fn figure(self, label: &str, text: TextValue) -> Self {
        self.item.figure = Some((named(label), text, false));
        self
    }

    pub fn figure_led(self, label: &str, text: TextValue) -> Self {
        self.item.figure = Some((named(label), text, true));
        self
    }

    pub fn state(self, mark: StateMark, words: TextValue) -> Self {
        self.item.state = Some((mark, words));
        self
    }

    pub fn detail(self, detail: &str) -> Self {
        self.item.detail = Text::new(detail).ok();
        self
    }

    pub fn look(self, look: ItemLook) -> Self {
        self.item.look = look;
        self
    }

    pub fn tip(self, text: TextValue) -> Self {
        self.item.tip = Some(text);
        self
    }

    pub fn tip_row(self, label: TextValue, value: TextValue, tone: widget_data::Tone) -> Self {
        self.tips.push((self.item.key.as_str().to_owned(), label, value, tone));
        self
    }

    pub fn meter(self, value: Value, max: Value) -> Self {
        let _ = self.meters.meter(self.item.key.as_str(), Who::new(self.item.title.clone()), value, max);
        self.item.meter = true;
        self
    }
}

pub struct SectionMut<'a> {
    count: &'a mut Option<TextValue>,
}

impl SectionMut<'_> {
    pub fn tally(self, text: TextValue) -> Self {
        *self.count = Some(text);
        self
    }
}

pub struct HeroMut<'a> {
    hero: &'a mut (Hero, Value, Option<Value>),
    tips: &'a mut Vec<Tip>,
}

#[derive(Clone, Debug, Default)]
struct Profile {
    art: Option<Art>,
    name: Option<TextValue>,
    sub: Option<TextValue>,
    sub_art: Option<Art>,
    state: Option<(StateMark, TextValue)>,
    line: Option<TextValue>,
    meter: bool,
}

pub struct ProfileMut<'a> {
    profile: &'a mut Profile,
    meters: &'a mut MeterBuilder,
}

impl ProfileMut<'_> {
    pub fn art(self, art: Art) -> Self {
        self.profile.art = Some(art);
        self
    }

    pub fn sub(self, text: TextValue) -> Self {
        self.profile.sub = Some(text);
        self
    }

    pub fn sub_flag(self, art: Art) -> Self {
        self.profile.sub_art = Some(art);
        self
    }

    pub fn state(self, mark: StateMark, words: TextValue) -> Self {
        self.profile.state = Some((mark, words));
        self
    }

    pub fn line(self, text: TextValue) -> Self {
        self.profile.line = Some(text);
        self
    }

    pub fn meter(self, label: &str, value: Value, max: Value) -> Self {
        let _ = self.meters.meter(profile::METER_KEY, Who::named(label), value, max);
        self.profile.meter = true;
        self
    }
}

impl HeroMut<'_> {
    pub fn look(self, look: HeroLook) -> Self {
        self.hero.0.look = look;
        self
    }

    pub fn art(self, art: Art) -> Self {
        self.hero.0.art = Some(art);
        self
    }

    pub fn tip_row(self, label: TextValue, value: TextValue, tone: widget_data::Tone) -> Self {
        self.tips.push((tip::hero(&self.hero.0.key), label, value, tone));
        self
    }

    pub fn change(self, then: Value) -> Self {
        let signed = signed(&self.hero.0.format);
        self.change_as(then, signed)
    }

    pub fn change_as(self, then: Value, format: Format) -> Self {
        self.hero.0.change = Some(format);
        self.hero.2 = Some(then);
        self
    }
}

pub fn signed(format: &Format) -> Format {
    let points = |decimals: u8| NumberFormat::new(decimals).percent(Percent::Points);
    Format::Number(
        match format {
            Format::Number(n) => n.clone(),
            Format::Integer => NumberFormat::new(0),
            Format::Decimal1 | Format::Width => NumberFormat::new(1),
            Format::Amount => NumberFormat::new(1 + 1),
            Format::Progress | Format::WholePercent => points(0),
            Format::Percent2 => points(1 + 1).fixed(),
            Format::RecordedPercent(_) => points(widget_data::fixed::MAX_SCALE),
            Format::Share => NumberFormat::new(1).percent(Percent::Fraction),
            Format::ClockSeconds => NumberFormat::new(0).unit(SECONDS),
            Format::Date => NumberFormat::new(0),
        }
        .signed(),
    )
}

const SECONDS: &str = "s";

pub struct CardBuilder {
    hour: i32,
    spec: CardSpec,
    flag: Option<Art>,
    profile: Option<Profile>,
    heroes: Vec<(Hero, Value, Option<Value>)>,
    entries: Vec<Entry>,
    meters: MeterBuilder,
    tips: Vec<Tip>,
}

impl CardBuilder {
    pub fn new(hour: i32, meter_label: &str, meter_format: Format) -> Self {
        CardBuilder { hour, spec: CardSpec::default(), flag: None, profile: None, tips: Vec::new(), heroes: Vec::new(), entries: Vec::new(), meters: MeterBuilder::new(hour, meter_label, meter_format) }
    }

    pub fn flag(&mut self, art: Art) -> &mut Self {
        self.flag = Some(art);
        self
    }

    pub fn change_label(&mut self, label: &str) -> &mut Self {
        self.spec.change = Arc::from(label);
        self
    }

    pub fn art_shape(&mut self, shape: ArtShape) -> &mut Self {
        self.spec.art = Some(shape);
        self
    }

    pub fn strong_titles(&mut self) -> &mut Self {
        self.spec.strong = true;
        self
    }

    pub fn plated_art(&mut self) -> &mut Self {
        self.spec.plate = true;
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

    pub fn meter_figure(&mut self, figure: Figure) -> &mut Self {
        self.meters.figure(figure);
        self
    }

    pub fn meter_max_label(&mut self, label: &str) -> &mut Self {
        self.meters.max_label(label);
        self
    }

    pub fn meter_note_label(&mut self, label: &str) -> &mut Self {
        self.meters.note_label(label);
        self
    }

    pub fn profile(&mut self, name: TextValue) -> ProfileMut<'_> {
        let profile = self.profile.insert(Profile { name: Some(name), ..Profile::default() });
        ProfileMut { profile, meters: &mut self.meters }
    }

    pub fn hero(&mut self, key: &str, label: &str, format: Format, value: Value) -> HeroMut<'_> {
        self.heroes.push((Hero { key: Arc::from(key), label: Arc::from(label), format, change: None, look: HeroLook::Figure, art: None }, value, None));
        HeroMut { hero: self.heroes.last_mut().expect("just pushed"), tips: &mut self.tips }
    }

    pub fn section(&mut self, key: &str, title: TextValue) -> SectionMut<'_> {
        self.entries.push(Entry::Section { key: RowKey::from(key), title, count: None });
        match self.entries.last_mut() {
            Some(Entry::Section { count, .. }) => SectionMut { count },
            _ => unreachable!("a section was just pushed"),
        }
    }

    pub fn item(&mut self, key: &str, title: TextValue) -> ItemMut<'_> {
        let item = Item { key: RowKey::from(key), title, sub: None, sub_art: None, flag: None, art: None, date: None, place: None, meter: false, figure: None, state: None, detail: None, look: ItemLook::Row, tip: None };
        self.entries.push(Entry::Item(Box::new(item)));
        match self.entries.last_mut() {
            Some(Entry::Item(item)) => ItemMut { item, meters: &mut self.meters, tips: &mut self.tips },
            _ => unreachable!("an item was just pushed"),
        }
    }

    pub fn list(&mut self, key: &str, gutter: Option<TextValue>, items: Vec<TextValue>, none: TextValue) -> &mut Self {
        self.entries.push(Entry::List { key: RowKey::from(key), gutter, items, none });
        self
    }

    pub fn meter(&mut self, key: &str, gutter: Option<TextValue>, who: Who, value: Value, max: Value) -> MeterMut<'_> {
        self.entries.push(Entry::Meter { key: RowKey::from(key), gutter, detail: None });
        self.meters.meter(key, who, value, max)
    }

    pub fn meter_detail(&mut self, detail: &str) -> &mut Self {
        if let Some(Entry::Meter { detail: d, .. }) = self.entries.last_mut() {
            *d = Text::new(detail).ok();
        }
        self
    }

    pub fn build(self) -> Result<Valid<CardModel>, Refusal> {
        let CardBuilder { hour, mut spec, flag, profile: drawn_profile, heroes, entries, meters, tips: tip_rows } = self;
        let width = entries.iter().map(|e| if let Entry::List { items, .. } = e { items.len() } else { 0 }).max().unwrap_or(0);
        let mut columns: Vec<Column> = BASE.iter().map(|k| Column::new(*k, label_of(k))).collect();
        for k in 0..width {
            columns.push(Column::new(col::item(k), format!("Item {}", k + 1)));
        }
        let at = |key: &str| columns.iter().position(|c| &*c.key == key).expect("declared column");
        let text = |t: Option<TextValue>| t.map_or(Cell::Empty, Cell::Text);
        let art = |a: Option<Art>| a.map_or(Cell::Empty, Cell::Art);
        let mut table = Table::new(columns.clone());
        for e in entries {
            let mut cells = vec![Cell::Empty; columns.len()];
            let (key, kind) = match e {
                Entry::Section { key, title, count } => {
                    cells[at(col::TITLE)] = Cell::Text(title);
                    cells[at(col::COUNT)] = text(count);
                    (key, RowKind::Section)
                }
                Entry::Item(item) => {
                    let Item { key, title, sub, sub_art, flag, art: picture, date, place, meter, figure, state, detail, look, tip } = *item;
                    spec.date |= date.is_some();
                    spec.flag |= flag.is_some();
                    spec.place |= place.is_some();
                    spec.state |= state.is_some();
                    if picture.is_some() && spec.art.is_none() {
                        spec.art = Some(ArtShape::Square);
                    }
                    cells[at(col::TITLE)] = Cell::Text(title);
                    cells[at(col::SUB)] = text(sub);
                    cells[at(col::SUB_ART)] = art(sub_art);
                    cells[at(col::FLAG)] = art(flag);
                    cells[at(col::ART)] = art(picture);
                    cells[at(col::DATE)] = date.unwrap_or(Cell::Empty);
                    cells[at(col::PLACE)] = text(place);
                    if meter {
                        cells[at(col::METER)] = Cell::Key(key.clone());
                    }
                    if let Some((label, f, led)) = figure {
                        cells[at(col::FIGURE_LABEL)] = Cell::Text(label);
                        cells[at(col::FIGURE)] = Cell::Text(f);
                        if led {
                            cells[at(col::FIGURE_LED)] = Cell::Int(1);
                        }
                    }
                    if let Some((mark, words)) = state {
                        cells[at(col::STATE_MARK)] = Cell::Int(mark.code());
                        cells[at(col::STATE)] = Cell::Text(words);
                    }
                    cells[at(col::DETAIL)] = detail.map_or(Cell::Empty, |d| Cell::Text(TextValue::Known(d)));
                    if look != ItemLook::Row {
                        cells[at(col::LOOK)] = Cell::Int(look.code());
                    }
                    cells[at(col::TIP)] = text(tip);
                    (key, RowKind::Item)
                }
                Entry::List { key, gutter, items, none } => {
                    spec.gutter |= gutter.is_some();
                    cells[at(col::GUTTER)] = text(gutter);
                    cells[at(col::NONE)] = Cell::Text(none);
                    for (k, item) in items.into_iter().enumerate() {
                        cells[at(&col::item(k))] = Cell::Text(item);
                    }
                    (key, RowKind::List)
                }
                Entry::Meter { key, gutter, detail } => {
                    spec.gutter |= gutter.is_some();
                    cells[at(col::GUTTER)] = text(gutter);
                    cells[at(col::METER)] = Cell::Key(key.clone());
                    cells[at(col::DETAIL)] = detail.map_or(Cell::Empty, |d| Cell::Text(TextValue::Known(d)));
                    (key, RowKind::Meter)
                }
            };
            cells[at(col::KIND)] = Cell::Int(kind.code());
            if table.push(key.clone(), cells).is_err() {
                return Err(BuildError::DuplicateKey(key).into());
            }
        }
        let mut head = Scalars::default();
        if let Some(a) = flag {
            head.set(FLAG_KEY, Cell::Art(a));
        }
        if let Some(p) = drawn_profile {
            let put = |head: &mut Scalars, key: &str, cell: Option<Cell>| {
                if let Some(cell) = cell {
                    head.set(key, cell);
                }
            };
            put(&mut head, profile::ART, p.art.map(Cell::Art));
            put(&mut head, profile::NAME, p.name.map(Cell::Text));
            put(&mut head, profile::SUB, p.sub.map(Cell::Text));
            put(&mut head, profile::SUB_ART, p.sub_art.map(Cell::Art));
            if let Some((mark, words)) = p.state {
                head.set(profile::STATE_MARK, Cell::Int(mark.code()));
                head.set(profile::STATE, Cell::Text(words));
            }
            put(&mut head, profile::LINE, p.line.map(Cell::Text));
            if p.meter {
                head.set(profile::METER, Cell::Key(RowKey::from(profile::METER_KEY)));
            }
        }
        for (h, value, then) in heroes {
            head.set(h.key.clone(), Cell::Value(value));
            if let Some(t) = then {
                head.set(then_key(&h.key), Cell::Value(t));
            }
            spec.heroes.push(h);
        }
        let mut tips = Table::new(tip_columns());
        let mut counts: HashMap<String, usize> = HashMap::new();
        for (target, label, value, tone) in tip_rows {
            let n = counts.entry(target.clone()).or_default();
            let key = RowKey::new(format!("{target}/{n}"));
            *n += 1;
            let tone = i64::try_from(tip::TONES.iter().position(|t| *t == tone).unwrap_or(0)).unwrap_or(0);
            if tips.push(key.clone(), vec![Cell::Text(named(&target)), Cell::Text(label), Cell::Text(value), Cell::Int(tone)]).is_err() {
                return Err(BuildError::DuplicateKey(key).into());
            }
        }
        let meters = meters.build()?.into_model();
        Valid::new(CardModel { hour, spec: Spec(spec), head, rows: table, meters, tips })
    }
}

fn tag<T: PartialEq>(all: &[T], v: &T) -> u8 {
    all.iter().position(|x| x == v).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX)
}

fn pick<T: Copy>(all: &[T], r: &mut Reader<'_>) -> Result<T, CodecError> {
    let t = r.u8()?;
    all.get(usize::from(t)).copied().ok_or(CodecError::BadTag(t))
}

impl Codec for Hero {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.key);
        w.str(&self.label);
        self.format.encode(w);
        w.opt(&self.change, |w, f| f.encode(w));
        w.u8(tag(HERO_LOOKS, &self.look));
        w.opt(&self.art, |w, a| a.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Hero {
            key: r.str()?,
            label: r.str()?,
            format: Format::decode(r)?,
            change: r.opt(Format::decode)?,
            look: pick(HERO_LOOKS, r)?,
            art: r.opt(Art::decode)?,
        })
    }
}

impl Codec for CardSpec {
    fn encode(&self, w: &mut Writer) {
        w.list(&self.heroes, |w, h| h.encode(w));
        w.str(&self.change);
        w.bool(self.date);
        w.bool(self.flag);
        w.opt(&self.art, |w, a| w.u8(tag(SHAPES, a)));
        w.bool(self.place);
        w.bool(self.state);
        w.bool(self.gutter);
        w.bool(self.strong);
        w.bool(self.plate);
        w.opt(&self.empty, |w, e| e.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(CardSpec {
            heroes: r.list(Hero::decode)?,
            change: r.str()?,
            date: r.bool()?,
            flag: r.bool()?,
            art: r.opt(|r| pick(SHAPES, r))?,
            place: r.bool()?,
            state: r.bool()?,
            gutter: r.bool()?,
            strong: r.bool()?,
            plate: r.bool()?,
            empty: r.opt(widget_data::body::Empty::decode)?,
        })
    }
}

impl Codec for CardModel {
    fn encode(&self, w: &mut Writer) {
        w.i64(i64::from(self.hour));
        self.spec.encode(w);
        self.head.encode(w);
        self.rows.encode(w);
        self.meters.encode(w);
        self.tips.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
        Ok(CardModel { hour, spec: Spec::decode(r)?, head: Scalars::decode(r)?, rows: Table::decode(r)?, meters: MeterModel::decode(r)?, tips: Table::decode(r)? })
    }
}

impl Codec for CardDelta {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.hour, |w, h| w.i64(i64::from(*h)));
        w.opt(&self.spec, |w, s| s.encode(w));
        self.head.encode(w);
        self.rows.encode(w);
        self.meters.encode(w);
        self.tips.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
        Ok(CardDelta { hour, spec: r.opt(CardSpec::decode)?, head: ScalarsDelta::decode(r)?, rows: TableDelta::decode(r)?, meters: MeterDelta::decode(r)?, tips: TableDelta::decode(r)? })
    }
}
