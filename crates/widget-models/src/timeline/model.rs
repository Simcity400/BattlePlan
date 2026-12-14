use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::Arc;

use widget_data::model::{Cell, Codec, CodecError, Column, DeltaError, Log, LogDelta, Model, Paint, Reader, Refusal, Row, RowKey, Spec, Table, TableDelta, Valid, Writer};
pub use widget_data::model::Darkness;
use widget_data::value::{Reason, Text};
use widget_data::{Art, TextValue};

pub const SEP: char = '\u{1f}';

pub mod col {
    pub const NAME: &str = "name";
    pub const SUB: &str = "sub";
    pub const KIND: &str = "kind";
    pub const PARENT: &str = "parent";
    pub const OPENS: &str = "opens";
    pub const FLAG: &str = "flag";
    pub const ICON: &str = "icon";
    pub const TONE: &str = "tone";
    pub const SWATCH: &str = "swatch";
    pub const PAIR: &str = "pair";
    pub const PAIR_FLAG: &str = "pair.flag";
    pub const OUTCOME: &str = "outcome";
    pub const BLANK: &str = "blank";
    pub const DETAIL: &str = "detail";
    pub const SUBJECT: &str = "subject";
    pub const SUB_ICON: &str = "sub.icon";
    pub const NOTE: &str = "note";
    pub const SUB_FROM: &str = "sub.from";
    pub const SUB_TO: &str = "sub.to";
    pub const SUB_NAME: &str = "sub.name";

    pub const LANE: &str = "lane";
    pub const START: &str = "start";
    pub const END: &str = "end";
    pub const LABEL: &str = "label";
    pub const PAINT: &str = "paint";
    pub const SHAPE: &str = "shape";
    pub const SINCE: &str = "since";
    pub const UNTIL: &str = "until";
    pub const FACT: &str = "fact:";

    pub const FIRST: &str = "first";
    pub const SCOPE: &str = "scope";
    pub const GAPS: &str = "gaps";
    pub const LEGEND: &str = "legend";

    pub fn fact(k: usize) -> String {
        format!("{FACT}{k}")
    }
}

pub const LANES: &[&str] = &[col::NAME, col::SUB, col::KIND, col::PARENT, col::OPENS, col::FLAG, col::ICON, col::SWATCH, col::PAIR, col::PAIR_FLAG, col::OUTCOME, col::BLANK, col::DETAIL, col::SUBJECT, col::SUB_ICON, col::NOTE, col::SUB_FROM, col::SUB_TO, col::SUB_NAME];
pub const RUNS: &[&str] = &[col::LANE, col::START, col::END, col::LABEL, col::PAINT, col::SHAPE, col::SINCE, col::UNTIL, col::ICON, col::TONE];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum L {
    Name,
    Sub,
    Kind,
    Parent,
    Opens,
    Flag,
    Icon,
    Swatch,
    Pair,
    PairFlag,
    Outcome,
    Blank,
    Detail,
    Subject,
    SubIcon,
    Note,
    SubFrom,
    SubTo,
    SubName,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum R {
    Lane,
    Start,
    End,
    Label,
    Paint,
    Shape,
    Since,
    Until,
    Icon,
    Tone,
}

impl L {
    pub fn at(self) -> usize {
        self as usize
    }
}

impl R {
    pub fn at(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Lane,
    Group,
    Heading,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Bar,
    Event,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Since {
    Seen,
    HeldBefore,
    By,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Until {
    Seen,
    Unseen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Opens {
    Closed,
    Open,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tone {
    Full,
    Light,
    Lighter,
}

pub const KINDS: &[Kind] = &[Kind::Lane, Kind::Group, Kind::Heading];
pub const SHAPES: &[Shape] = &[Shape::Bar, Shape::Event];
pub const SINCES: &[Since] = &[Since::Seen, Since::HeldBefore, Since::By];
pub const UNTILS: &[Until] = &[Until::Seen, Until::Unseen];
pub const OPENINGS: &[Opens] = &[Opens::Closed, Opens::Open];
pub const TONES: &[Tone] = &[Tone::Full, Tone::Light, Tone::Lighter];

pub fn tag<T: PartialEq>(all: &[T], v: &T) -> i64 {
    all.iter().position(|x| x == v).and_then(|i| i64::try_from(i).ok()).unwrap_or(i64::MAX)
}

pub fn pick<T: Copy>(all: &[T], cell: &Cell) -> Option<T> {
    cell.int().and_then(|i| usize::try_from(i).ok()).and_then(|i| all.get(i).copied())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Campaign,
    Trailing(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Height {
    Regular,
    Compact,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Gap {
    pub first: i32,
    pub last: Option<i32>,
    pub kind: Darkness,
    pub reason: Reason,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Entry {
    pub label: TextValue,
    pub paint: Option<Paint>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimelineSpec {
    pub first: i32,
    pub scope: Scope,
    pub height: Height,
    pub gaps: Vec<Gap>,
    pub legend: Vec<Entry>,
    pub empty: Text,
    pub why: Option<widget_data::body::Why>,
    pub placed: widget_data::legend_at::LegendAt,
    pub hidden: Vec<Arc<str>>,
    pub plated: bool,
}

impl Entry {
    pub fn id(&self) -> Arc<str> {
        Arc::from(match self.paint {
            Some(Paint::Series(n)) => format!("series:{n}"),
            Some(Paint::Role(role)) => format!("role:{}", role.name()),
            Some(Paint::UnknownRole(role)) => format!("role:{}", role.name()),
            Some(Paint::Recorded(c)) => format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()),
            None => "plain".to_owned(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimelineModel {
    pub hour: i32,
    pub spec: Spec<TimelineSpec>,
    pub lanes: Table,
    pub runs: Log,
    open: BTreeSet<RowKey>,
}

fn is_open(row: &Row) -> bool {
    matches!(row.cells.get(R::End.at()), Some(Cell::Empty))
}

impl TimelineModel {
    pub fn new(hour: i32, spec: Spec<TimelineSpec>, lanes: Table, runs: Log) -> Self {
        let open = runs.rows().filter(|r| is_open(r)).map(|r| r.key.clone()).collect();
        Self { hour, spec, lanes, runs, open }
    }

    pub fn open_runs(&self) -> impl Iterator<Item = &Row> + '_ {
        self.open.iter().filter_map(|key| self.runs.row(key))
    }

    fn reindex_open(&mut self, d: &LogDelta, dropped: bool) {
        if d.reset.is_some() || dropped {
            self.open = self.runs.rows().filter(|r| is_open(r)).map(|r| r.key.clone()).collect();
            return;
        }
        let end = u32::try_from(R::End.at()).unwrap_or(u32::MAX);
        for (key, column, cell) in &d.cells {
            if *column == end {
                if matches!(cell, Cell::Empty) {
                    self.open.insert(key.clone());
                } else {
                    self.open.remove(key);
                }
            }
        }
        for row in &d.appended {
            if is_open(row) {
                self.open.insert(row.key.clone());
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct GapStep {
    pub tail: Option<Gap>,
    pub appended: Vec<Gap>,
}

impl GapStep {
    pub fn is_empty(&self) -> bool {
        self.tail.is_none() && self.appended.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct TimelineDelta {
    pub hour: Option<i32>,
    pub spec: Option<TimelineSpec>,
    pub gaps: GapStep,
    pub lanes: TableDelta,
    pub runs: LogDelta,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    DuplicateLane(RowKey),
    LaneKey(RowKey),
    DuplicateRun(RowKey),
    Columns { lanes: bool, column: Arc<str> },
    WrongCell { row: RowKey, column: &'static str },
    ParentUnknown(RowKey),
    ParentShut(RowKey),
    NoLane(RowKey),
    OnHeading(RowKey),
    RunKey(RowKey),
    BeforeFirst(RowKey),
    StartsLater(RowKey),
    EndsLater(RowKey),
    EndBeforeStart(RowKey),
    OutOfOrder(RowKey),
    UnseenOngoing(RowKey),
    EventSpan(RowKey),
    RolePaint { row: Option<RowKey>, column: &'static str },
    FirstLater,
    NoTrail,
    GapOrder,
    GapLater,
    Fixed { row: RowKey, column: &'static str },
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::DuplicateLane(k) => write!(f, "two lanes share the key {k:?}"),
            BuildError::LaneKey(k) => write!(f, "lane {k:?} holds the run-key separator U+001F; a run's key is its lane, the separator and its id, so no lane key may hold the separator"),
            BuildError::DuplicateRun(k) => write!(f, "two runs share the key {k:?}"),
            BuildError::Columns { lanes: true, column } => write!(f, "the lane columns are not the timeline's; {column:?} is out of place"),
            BuildError::Columns { lanes: false, column } => write!(f, "the run columns are not the timeline's; {column:?} is out of place"),
            BuildError::WrongCell { row, column } => write!(f, "{row:?} holds a cell of the wrong kind in {column:?}"),
            BuildError::ParentUnknown(k) => write!(f, "lane {k:?} names a parent that is not a lane above it"),
            BuildError::ParentShut(k) => write!(f, "lane {k:?} names a parent that does not open"),
            BuildError::NoLane(k) => write!(f, "run {k:?} names a lane the timeline does not hold"),
            BuildError::OnHeading(k) => write!(f, "run {k:?} is on a heading; a heading holds no runs"),
            BuildError::RunKey(k) => write!(f, "run {k:?} is not keyed by its lane, the separator and its own id"),
            BuildError::BeforeFirst(k) => write!(f, "run {k:?} starts before the recording's first hour"),
            BuildError::StartsLater(k) => write!(f, "run {k:?} starts after the displayed hour; nothing after the playhead may be held"),
            BuildError::EndsLater(k) => write!(f, "run {k:?} ends after the displayed hour; nothing after the playhead may be held"),
            BuildError::EndBeforeStart(k) => write!(f, "run {k:?} ends before it starts"),
            BuildError::OutOfOrder(k) => write!(f, "run {k:?} starts before the run recorded ahead of it; runs are held in start order"),
            BuildError::UnseenOngoing(k) => write!(f, "run {k:?} is ongoing, so its end cannot be unseen"),
            BuildError::EventSpan(k) => write!(f, "event {k:?} lasts more than its one hour"),
            BuildError::RolePaint { row: Some(k), column } => write!(f, "{k:?} holds a colour role in {column:?}; a role is not data, the presentation chooses it"),
            BuildError::RolePaint { row: None, column } => write!(f, "the {column} holds a colour role; a role is not data, the presentation chooses it"),
            BuildError::FirstLater => f.write_str("the recording's first hour is after the displayed hour"),
            BuildError::NoTrail => f.write_str("a trailing window spans no hours"),
            BuildError::GapOrder => f.write_str("the recording gaps are not in order, overlap, or end before they start; only the last may be open"),
            BuildError::GapLater => f.write_str("a recording gap lies after the displayed hour"),
            BuildError::Fixed { row, column } => write!(f, "run {row:?} changes its {column} in place; a run's lane and start are fixed once recorded"),
        }
    }
}

impl std::error::Error for BuildError {}

impl From<BuildError> for Refusal {
    fn from(e: BuildError) -> Refusal {
        let said = Refusal::new(e.to_string());
        match e {
            BuildError::DuplicateLane(row) | BuildError::LaneKey(row) | BuildError::DuplicateRun(row) | BuildError::RunKey(row) => said.row(row),
            BuildError::Columns { column, .. } => said.column(column),
            BuildError::WrongCell { row, column } | BuildError::Fixed { row, column } => said.row(row).column(column),
            BuildError::ParentUnknown(row) | BuildError::ParentShut(row) => said.row(row).column(col::PARENT),
            BuildError::NoLane(row) | BuildError::OnHeading(row) => said.row(row).column(col::LANE),
            BuildError::BeforeFirst(row) | BuildError::StartsLater(row) | BuildError::OutOfOrder(row) => said.row(row).column(col::START),
            BuildError::EndsLater(row) | BuildError::EndBeforeStart(row) | BuildError::EventSpan(row) => said.row(row).column(col::END),
            BuildError::UnseenOngoing(row) => said.row(row).column(col::UNTIL),
            BuildError::RolePaint { row: Some(row), column } => said.row(row).column(column),
            BuildError::RolePaint { row: None, column } => said.column(column),
            BuildError::FirstLater => said.column(col::FIRST),
            BuildError::NoTrail => said.column(col::SCOPE),
            BuildError::GapOrder | BuildError::GapLater => said.column(col::GAPS),
        }
    }
}

fn columns_are(columns: &[Column], want: &[&str], lanes: bool) -> Result<(), BuildError> {
    for (i, w) in want.iter().enumerate() {
        match columns.get(i) {
            Some(c) if &*c.key == *w => {}
            _ => return Err(BuildError::Columns { lanes, column: Arc::from(*w) }),
        }
    }
    let extra = columns.get(want.len()..).unwrap_or_default();
    match extra.iter().enumerate().find(|(k, c)| lanes || *c.key != *col::fact(*k)) {
        Some((_, c)) => Err(BuildError::Columns { lanes, column: c.key.clone() }),
        None => Ok(()),
    }
}

fn text_or_empty(c: &Cell) -> bool {
    matches!(c, Cell::Empty | Cell::Text(_))
}

fn art_or_empty(c: &Cell) -> bool {
    matches!(c, Cell::Empty | Cell::Art(_))
}

fn data_paint(c: &Cell) -> Result<bool, ()> {
    match c {
        Cell::Empty => Ok(true),
        Cell::Paint(Paint::Role(_)) => Err(()),
        Cell::Paint(_) => Ok(true),
        _ => Ok(false),
    }
}

pub fn kind_of(row: &Row) -> Option<Kind> {
    row.cells.get(L::Kind.at()).and_then(|c| pick(KINDS, c))
}

pub fn detail_of(row: &Row) -> Option<(&str, &str)> {
    let endpoint = row.cells.get(L::Detail.at()).and_then(Cell::text).and_then(TextValue::text)?.as_str();
    let subject = row.cells.get(L::Subject.at()).and_then(Cell::text).and_then(TextValue::text).map_or(row.key.as_str(), Text::as_str);
    Some((endpoint, subject))
}

pub fn opens_of(row: &Row) -> Option<Opens> {
    row.cells.get(L::Opens.at()).and_then(|c| pick(OPENINGS, c))
}

fn check_lane(lanes: &Table, i: usize) -> Result<(), BuildError> {
    let row = &lanes.rows()[i];
    let wrong = |column| BuildError::WrongCell { row: row.key.clone(), column };
    let c = |l: L| &row.cells[l.at()];
    if row.key.as_str().contains(SEP) {
        return Err(BuildError::LaneKey(row.key.clone()));
    }
    if !matches!(c(L::Name), Cell::Text(_)) {
        return Err(wrong(col::NAME));
    }
    for (l, name) in [(L::Sub, col::SUB), (L::Pair, col::PAIR), (L::Outcome, col::OUTCOME), (L::Blank, col::BLANK), (L::Detail, col::DETAIL), (L::Subject, col::SUBJECT), (L::SubName, col::SUB_NAME)] {
        if !text_or_empty(c(l)) {
            return Err(wrong(name));
        }
    }
    for (l, name) in [(L::Flag, col::FLAG), (L::Icon, col::ICON), (L::PairFlag, col::PAIR_FLAG), (L::SubIcon, col::SUB_ICON)] {
        if !art_or_empty(c(l)) {
            return Err(wrong(name));
        }
    }
    match data_paint(c(L::Swatch)) {
        Ok(true) => {}
        Ok(false) => return Err(wrong(col::SWATCH)),
        Err(()) => return Err(BuildError::RolePaint { row: Some(row.key.clone()), column: col::SWATCH }),
    }
    if kind_of(row).is_none() {
        return Err(wrong(col::KIND));
    }
    if !matches!(c(L::Opens), Cell::Empty) && opens_of(row).is_none() {
        return Err(wrong(col::OPENS));
    }
    match (c(L::SubFrom), c(L::SubTo)) {
        (Cell::Int(_), Cell::Empty | Cell::Int(_)) | (Cell::Empty, Cell::Empty) => {}
        (Cell::Int(_) | Cell::Empty, _) => return Err(wrong(col::SUB_TO)),
        _ => return Err(wrong(col::SUB_FROM)),
    }
    match c(L::Parent) {
        Cell::Empty => {}
        Cell::Key(parent) => {
            let Some(p) = lanes.position(parent).filter(|&p| p < i) else {
                return Err(BuildError::ParentUnknown(row.key.clone()));
            };
            if opens_of(&lanes.rows()[p]).is_none() {
                return Err(BuildError::ParentShut(row.key.clone()));
            }
        }
        _ => return Err(wrong(col::PARENT)),
    }
    Ok(())
}

pub fn check_lanes(lanes: &Table) -> Result<(), BuildError> {
    columns_are(lanes.columns(), LANES, true)?;
    (0..lanes.len()).try_for_each(|i| check_lane(lanes, i))
}

pub fn run_id<'a>(key: &'a RowKey, lane: &RowKey) -> Option<&'a str> {
    key.as_str().strip_prefix(lane.as_str()).and_then(|r| r.strip_prefix(SEP)).filter(|id| !id.is_empty())
}

pub fn start_of(row: &Row) -> Option<i64> {
    row.cells.get(R::Start.at()).and_then(Cell::int)
}

pub fn end_of(row: &Row) -> Option<i64> {
    row.cells.get(R::End.at()).and_then(Cell::int)
}

pub fn lane_of(row: &Row) -> Option<&RowKey> {
    row.cells.get(R::Lane.at()).and_then(Cell::key)
}

fn check_run(lanes: &Table, hour: i32, first: i32, row: &Row) -> Result<i64, BuildError> {
    let key = &row.key;
    let wrong = |column| BuildError::WrongCell { row: key.clone(), column };
    let c = |r: R| &row.cells[r.at()];
    let Cell::Key(lane) = c(R::Lane) else { return Err(wrong(col::LANE)) };
    let Some(l) = lanes.position(lane) else { return Err(BuildError::NoLane(key.clone())) };
    if kind_of(&lanes.rows()[l]) == Some(Kind::Heading) {
        return Err(BuildError::OnHeading(key.clone()));
    }
    if run_id(key, lane).is_none() {
        return Err(BuildError::RunKey(key.clone()));
    }
    let Cell::Int(start) = *c(R::Start) else { return Err(wrong(col::START)) };
    let end = match c(R::End) {
        Cell::Empty => None,
        Cell::Int(e) => Some(*e),
        _ => return Err(wrong(col::END)),
    };
    if !text_or_empty(c(R::Label)) {
        return Err(wrong(col::LABEL));
    }
    if !art_or_empty(c(R::Icon)) {
        return Err(wrong(col::ICON));
    }
    if !matches!(c(R::Tone), Cell::Empty) && pick(TONES, c(R::Tone)).is_none() {
        return Err(wrong(col::TONE));
    }
    if row.cells.get(RUNS.len()..).unwrap_or_default().iter().any(|cell| !text_or_empty(cell)) {
        return Err(wrong(col::FACT));
    }
    match data_paint(c(R::Paint)) {
        Ok(true) => {}
        Ok(false) => return Err(wrong(col::PAINT)),
        Err(()) => return Err(BuildError::RolePaint { row: Some(key.clone()), column: col::PAINT }),
    }
    let shape = pick(SHAPES, c(R::Shape)).ok_or_else(|| wrong(col::SHAPE))?;
    pick(SINCES, c(R::Since)).ok_or_else(|| wrong(col::SINCE))?;
    let until = pick(UNTILS, c(R::Until)).ok_or_else(|| wrong(col::UNTIL))?;
    if start < i64::from(first) {
        return Err(BuildError::BeforeFirst(key.clone()));
    }
    if start > i64::from(hour) {
        return Err(BuildError::StartsLater(key.clone()));
    }
    match end {
        Some(e) if e > i64::from(hour) => return Err(BuildError::EndsLater(key.clone())),
        Some(e) if e < start => return Err(BuildError::EndBeforeStart(key.clone())),
        Some(e) if shape == Shape::Event && e != start => return Err(BuildError::EventSpan(key.clone())),
        None if until == Until::Unseen => return Err(BuildError::UnseenOngoing(key.clone())),
        _ => {}
    }
    Ok(start)
}

fn check_spec(hour: i32, s: &TimelineSpec) -> Result<(), BuildError> {
    if s.first > hour {
        return Err(BuildError::FirstLater);
    }
    if s.scope == Scope::Trailing(0) {
        return Err(BuildError::NoTrail);
    }
    let mut after = i64::MIN;
    for (k, g) in s.gaps.iter().enumerate() {
        let open = g.last.is_none();
        if i64::from(g.first) <= after || g.last.is_some_and(|l| l < g.first) || (open && k + 1 != s.gaps.len()) {
            return Err(BuildError::GapOrder);
        }
        if g.first > hour || g.last.is_some_and(|l| l > hour) {
            return Err(BuildError::GapLater);
        }
        after = g.last.map_or(i64::MAX, i64::from);
    }
    if s.legend.iter().any(|e| matches!(e.paint, Some(Paint::Role(_)))) {
        return Err(BuildError::RolePaint { row: None, column: col::LEGEND });
    }
    Ok(())
}

pub fn check(m: &TimelineModel) -> Result<(), BuildError> {
    check_spec(m.hour, &m.spec.0)?;
    check_lanes(&m.lanes)?;
    columns_are(m.runs.columns(), RUNS, false)?;
    let mut last = i64::MIN;
    for row in m.runs.rows() {
        let start = check_run(&m.lanes, m.hour, m.spec.0.first, row)?;
        if start < last {
            return Err(BuildError::OutOfOrder(row.key.clone()));
        }
        last = start;
    }
    Ok(())
}

fn refusal_of(e: DeltaError) -> Refusal {
    match e {
        DeltaError::Refused(r) => r,
        other => Refusal::new(other.to_string()),
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static CLONES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    pub static EDITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn edited(n: usize) {
    #[cfg(any(test, feature = "test-support"))]
    EDITS.with(|e| e.set(e.get() + n as u64));
    #[cfg(not(test))]
    let _ = n;
}

fn gap_step(gaps: &[Gap], step: &GapStep, hour: i32) -> Result<(), BuildError> {
    let bound = |g: &Gap| g.last.map_or(i64::MAX, i64::from);
    let mut after = match (&step.tail, gaps.last()) {
        (None, last) => last.map_or(i64::MIN, bound),
        (Some(t), Some(open)) if open.last.is_none() && t.first == open.first => {
            if t.last.is_some_and(|l| l < t.first) {
                return Err(BuildError::GapOrder);
            }
            if t.last.is_some_and(|l| l > hour) {
                return Err(BuildError::GapLater);
            }
            bound(t)
        }
        (Some(_), _) => return Err(BuildError::GapOrder),
    };
    for (k, g) in step.appended.iter().enumerate() {
        if i64::from(g.first) <= after || g.last.is_some_and(|l| l < g.first) || (g.last.is_none() && k + 1 != step.appended.len()) {
            return Err(BuildError::GapOrder);
        }
        if g.first > hour || g.last.is_some_and(|l| l > hour) {
            return Err(BuildError::GapLater);
        }
        after = bound(g);
    }
    Ok(())
}

fn gaps_stepped(old: &TimelineSpec, next: &TimelineSpec, hour: i32) -> Option<Result<(), BuildError>> {
    if next.first != old.first || next.scope != old.scope || next.height != old.height || next.legend != old.legend || next.empty != old.empty || next.why != old.why || next.placed != old.placed || next.hidden != old.hidden {
        return None;
    }
    let keep = old.gaps.len() - usize::from(old.gaps.last().is_some_and(|g| g.last.is_none()));
    if next.gaps.len() < keep || next.gaps.get(..keep) != old.gaps.get(..keep) {
        return None;
    }
    let mut after = keep.checked_sub(1).map_or(i64::MIN, |i| next.gaps[i].last.map_or(i64::MAX, i64::from));
    for (k, g) in next.gaps.iter().enumerate().skip(keep) {
        if i64::from(g.first) <= after || g.last.is_some_and(|l| l < g.first) || (g.last.is_none() && k + 1 != next.gaps.len()) {
            return Some(Err(BuildError::GapOrder));
        }
        if g.first > hour || g.last.is_some_and(|l| l > hour) {
            return Some(Err(BuildError::GapLater));
        }
        after = g.last.map_or(i64::MAX, i64::from);
    }
    Some(Ok(()))
}

fn admits(m: &TimelineModel, d: &TimelineDelta) -> Result<(), Refusal> {
    let hour = d.hour.unwrap_or(m.hour);
    let spec = match &d.spec {
        None => Some(Ok(())),
        Some(next) if d.gaps.is_empty() => gaps_stepped(&m.spec.0, next, hour),
        Some(_) => None,
    };
    let lanes_grow = d.lanes.reset.is_none() && d.lanes.removed.is_empty() && d.lanes.cells.is_empty() && d.lanes.moves.is_empty();
    let quick = spec.is_some() && lanes_grow && d.runs.reset.is_none() && d.runs.dropped == 0 && hour >= m.hour;
    if !quick {
        #[cfg(any(test, feature = "test-support"))]
        CLONES.with(|c| c.set(c.get() + 1));
        let mut whole = m.clone();
        whole.change(d).map_err(refusal_of)?;
        return check(&whole).map_err(Refusal::from);
    }
    spec.unwrap_or(Ok(()))?;
    gap_step(&m.spec.0.gaps, &d.gaps, hour)?;
    let grown;
    let lanes = if d.lanes.inserted.is_empty() {
        &m.lanes
    } else {
        m.lanes.check(&d.lanes).map_err(refusal_of)?;
        let mut more = m.lanes.clone();
        more.change(&d.lanes).map_err(refusal_of)?;
        for row in &d.lanes.inserted {
            check_lane(&more, more.position(&row.key).ok_or_else(|| Refusal::from(BuildError::NoLane(row.key.clone())))?)?;
        }
        grown = more;
        &grown
    };
    m.runs.check(&d.runs).map_err(refusal_of)?;
    let first = m.spec.0.first;
    let mut edits: HashMap<&RowKey, Vec<(usize, &Cell)>> = HashMap::with_capacity(d.runs.cells.len());
    for (k, column, cell) in &d.runs.cells {
        let fixed = match usize::try_from(*column) {
            Ok(c) if c == R::Lane.at() => Some(col::LANE),
            Ok(c) if c == R::Start.at() => Some(col::START),
            _ => None,
        };
        if let (Some(column), Some(_)) = (fixed, m.runs.position(k)) {
            return Err(BuildError::Fixed { row: k.clone(), column }.into());
        }
        if let Ok(c) = usize::try_from(*column) {
            edits.entry(k).or_default().push((c, cell));
        }
    }
    let after = |row: &Row| {
        let mut row = row.clone();
        for (c, cell) in edits.get(&row.key).into_iter().flatten() {
            edited(1);
            if let Some(slot) = row.cells.get_mut(*c) {
                *slot = (*cell).clone();
            }
        }
        row
    };
    for k in edits.keys() {
        if let Some(row) = m.runs.row(k) {
            check_run(lanes, hour, first, &after(row))?;
        }
    }
    let mut last = m.runs.rows().next_back().and_then(start_of).unwrap_or(i64::MIN);
    for row in &d.runs.appended {
        let start = check_run(lanes, hour, first, &after(row))?;
        if start < last {
            return Err(BuildError::OutOfOrder(row.key.clone()).into());
        }
        last = start;
    }
    Ok(())
}

fn fixed_cells_change(d: &LogDelta) -> bool {
    d.cells.iter().any(|(_, c, _)| usize::try_from(*c).is_ok_and(|c| c == R::Lane.at() || c == R::Start.at()))
}

impl Model for TimelineModel {
    type Delta = TimelineDelta;

    fn diff(&self, next: &Self) -> TimelineDelta {
        let mut runs = self.runs.diff(&next.runs);
        if fixed_cells_change(&runs) {
            runs = LogDelta { reset: Some(next.runs.clone()), ..LogDelta::default() };
        }
        TimelineDelta { hour: (self.hour != next.hour).then_some(next.hour), spec: self.spec.diff(&next.spec), gaps: GapStep::default(), lanes: self.lanes.diff(&next.lanes), runs }
    }

    fn change(&mut self, d: &TimelineDelta) -> Result<(), DeltaError> {
        self.lanes.change(&d.lanes)?;
        let dropped = self.runs.dropped();
        self.runs.change(&d.runs)?;
        self.reindex_open(&d.runs, dropped != self.runs.dropped());
        if let Some(h) = d.hour {
            self.hour = h;
        }
        self.spec.change(&d.spec)?;
        let gaps = &mut self.spec.0.gaps;
        if let Some(tail) = &d.gaps.tail {
            match gaps.last_mut() {
                Some(open) if open.last.is_none() && open.first == tail.first => *open = tail.clone(),
                _ => return Err(DeltaError::Refused(BuildError::GapOrder.into())),
            }
        }
        gaps.extend(d.gaps.appended.iter().cloned());
        Ok(())
    }

    fn check(&self) -> Result<(), Refusal> {
        check(self).map_err(Refusal::from)
    }

    fn admits(&self, d: &TimelineDelta) -> Result<(), Refusal> {
        admits(self, d)
    }
}

pub fn run_key(lane: &str, id: &str) -> RowKey {
    RowKey::new(format!("{lane}{SEP}{id}"))
}

#[derive(Clone, Debug)]
struct PendingLane {
    key: RowKey,
    cells: Vec<Cell>,
}

#[derive(Clone, Debug)]
struct PendingRun {
    key: RowKey,
    start: i32,
    cells: Vec<Cell>,
    facts: Vec<(Arc<str>, TextValue)>,
}

pub struct TimelineBuilder {
    hour: i32,
    spec: TimelineSpec,
    lanes: Vec<PendingLane>,
    runs: Vec<PendingRun>,
}

pub struct LaneMut<'a> {
    cells: &'a mut Vec<Cell>,
}

impl LaneMut<'_> {
    fn set(self, l: L, cell: Cell) -> Self {
        self.cells[l.at()] = cell;
        self
    }

    pub fn sub(self, text: TextValue) -> Self {
        self.set(L::Sub, Cell::Text(text))
    }

    pub fn sub_icon(self, art: Art) -> Self {
        self.set(L::SubIcon, Cell::Art(art))
    }

    pub fn sub_days(self, first: i32, last: Option<i32>) -> Self {
        let s = self.set(L::SubFrom, Cell::Int(i64::from(first)));
        match last {
            Some(last) => s.set(L::SubTo, Cell::Int(i64::from(last))),
            None => s,
        }
    }

    pub fn sub_names(self, label: TextValue) -> Self {
        self.set(L::SubName, Cell::Text(label))
    }

    pub fn flag(self, art: Art) -> Self {
        self.set(L::Flag, Cell::Art(art))
    }

    pub fn icon(self, art: Art) -> Self {
        self.set(L::Icon, Cell::Art(art))
    }

    pub fn swatch(self, paint: Paint) -> Self {
        self.set(L::Swatch, Cell::Paint(paint))
    }

    pub fn pair(self, name: TextValue, flag: Option<Art>) -> Self {
        let s = self.set(L::Pair, Cell::Text(name));
        match flag {
            Some(a) => s.set(L::PairFlag, Cell::Art(a)),
            None => s,
        }
    }

    pub fn outcome(self, text: TextValue) -> Self {
        self.set(L::Outcome, Cell::Text(text))
    }

    pub fn blank(self, text: TextValue) -> Self {
        self.set(L::Blank, Cell::Text(text))
    }

    pub fn note(self, text: TextValue) -> Self {
        self.set(L::Note, Cell::Text(text))
    }

    pub fn within(self, parent: &str) -> Self {
        self.set(L::Parent, Cell::Key(RowKey::from(parent)))
    }

    pub fn opens(self, open: bool) -> Self {
        let o = if open { Opens::Open } else { Opens::Closed };
        self.set(L::Opens, Cell::Int(tag(OPENINGS, &o)))
    }

    pub fn detail(self, endpoint: &str, subject: &str) -> Self {
        let text = |words: &str| Text::new(words).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
        self.set(L::Detail, text(endpoint)).set(L::Subject, text(subject))
    }
}

pub struct RunMut<'a> {
    run: &'a mut PendingRun,
}

impl RunMut<'_> {
    fn set(self, r: R, cell: Cell) -> Self {
        self.run.cells[r.at()] = cell;
        self
    }

    pub fn icon(self, art: Art) -> Self {
        self.set(R::Icon, Cell::Art(art))
    }

    pub fn fact(self, label: &str, text: TextValue) -> Self {
        self.run.facts.push((Arc::from(label), text));
        self
    }

    pub fn label(self, text: TextValue) -> Self {
        self.set(R::Label, Cell::Text(text))
    }

    pub fn tone(self, tone: Tone) -> Self {
        self.set(R::Tone, Cell::Int(tag(TONES, &tone)))
    }

    pub fn paint(self, paint: Paint) -> Self {
        self.set(R::Paint, Cell::Paint(paint))
    }

    pub fn since(self, since: Since) -> Self {
        self.set(R::Since, Cell::Int(tag(SINCES, &since)))
    }

    pub fn until(self, until: Until) -> Self {
        self.set(R::Until, Cell::Int(tag(UNTILS, &until)))
    }
}

pub const NOTHING_YET: &str = "Nothing Yet";

impl TimelineBuilder {
    pub fn new(hour: i32, first: i32) -> Self {
        let spec = TimelineSpec { first, scope: Scope::Campaign, height: Height::Regular, gaps: Vec::new(), legend: Vec::new(), empty: Text::new(NOTHING_YET).expect("a fixed sentence"), why: None, placed: widget_data::legend_at::LegendAt::Top, hidden: Vec::new(), plated: false };
        Self { hour, spec, lanes: Vec::new(), runs: Vec::new() }
    }

    pub fn trailing(&mut self, hours: u32) -> &mut Self {
        self.spec.scope = Scope::Trailing(hours);
        self
    }

    pub fn compact(&mut self) -> &mut Self {
        self.spec.height = Height::Compact;
        self
    }

    pub fn plated_art(&mut self) -> &mut Self {
        self.spec.plated = true;
        self
    }

    pub fn empty(&mut self, sentence: Text) -> &mut Self {
        self.spec.empty = sentence;
        self
    }

    pub fn empty_because(&mut self, label: Text, why: impl Into<widget_data::body::Why>) -> &mut Self {
        self.spec.why = Some(why.into());
        self.empty(label)
    }

    pub fn gap(&mut self, first: i32, last: Option<i32>, kind: Darkness, reason: Reason) -> &mut Self {
        self.spec.gaps.push(Gap { first, last, kind, reason });
        self
    }

    pub fn legend(&mut self, label: TextValue, paint: Option<Paint>) -> &mut Self {
        self.spec.legend.push(Entry { label, paint });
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

    fn push_lane(&mut self, key: &str, name: TextValue, kind: Kind) -> LaneMut<'_> {
        let mut cells = vec![Cell::Empty; LANES.len()];
        cells[L::Name.at()] = Cell::Text(name);
        cells[L::Kind.at()] = Cell::Int(tag(KINDS, &kind));
        self.lanes.push(PendingLane { key: RowKey::from(key), cells });
        LaneMut { cells: &mut self.lanes.last_mut().expect("just pushed").cells }
    }

    pub fn lane(&mut self, key: &str, name: TextValue) -> LaneMut<'_> {
        self.push_lane(key, name, Kind::Lane)
    }

    pub fn group(&mut self, key: &str, name: TextValue) -> LaneMut<'_> {
        self.push_lane(key, name, Kind::Group)
    }

    pub fn heading(&mut self, key: &str, name: TextValue) -> LaneMut<'_> {
        self.push_lane(key, name, Kind::Heading)
    }

    fn push_run(&mut self, lane: &str, id: &str, start: i32, end: Option<i32>, shape: Shape) -> RunMut<'_> {
        let mut cells = vec![Cell::Empty; RUNS.len()];
        cells[R::Lane.at()] = Cell::Key(RowKey::from(lane));
        cells[R::Start.at()] = Cell::Int(i64::from(start));
        cells[R::End.at()] = end.map_or(Cell::Empty, |e| Cell::Int(i64::from(e)));
        cells[R::Shape.at()] = Cell::Int(tag(SHAPES, &shape));
        cells[R::Since.at()] = Cell::Int(tag(SINCES, &Since::Seen));
        cells[R::Until.at()] = Cell::Int(tag(UNTILS, &Until::Seen));
        self.runs.push(PendingRun { key: run_key(lane, id), start, cells, facts: Vec::new() });
        RunMut { run: self.runs.last_mut().expect("just pushed") }
    }

    pub fn run(&mut self, lane: &str, id: &str, start: i32, end: Option<i32>) -> RunMut<'_> {
        self.push_run(lane, id, start, end, Shape::Bar)
    }

    pub fn event(&mut self, lane: &str, id: &str, hour: i32) -> RunMut<'_> {
        self.push_run(lane, id, hour, Some(hour), Shape::Event)
    }

    pub fn build(self) -> Result<Valid<TimelineModel>, Refusal> {
        let mut lanes = Table::new(LANES.iter().map(|k| Column::new(*k, *k)).collect());
        for l in self.lanes {
            if lanes.push(l.key.clone(), l.cells).is_err() {
                return Err(BuildError::DuplicateLane(l.key).into());
            }
        }
        let mut pending = self.runs;
        pending.sort_by_key(|r| r.start);
        let mut labels: Vec<Arc<str>> = Vec::new();
        for (label, _) in pending.iter().flat_map(|r| &r.facts) {
            if !labels.contains(label) {
                labels.push(label.clone());
            }
        }
        let mut columns: Vec<Column> = RUNS.iter().map(|k| Column::new(*k, *k)).collect();
        columns.extend(labels.iter().enumerate().map(|(k, label)| Column::new(col::fact(k), label.clone())));
        let mut runs = Log::new(columns);
        for mut r in pending {
            r.cells.resize(RUNS.len() + labels.len(), Cell::Empty);
            for (label, text) in r.facts {
                if let Some(k) = labels.iter().position(|l| *l == label) {
                    r.cells[RUNS.len() + k] = Cell::Text(text);
                }
            }
            if runs.append(r.key.clone(), r.cells).is_err() {
                return Err(BuildError::DuplicateRun(r.key).into());
            }
        }
        Valid::new(TimelineModel::new(self.hour, Spec(self.spec), lanes, runs))
    }
}

const SCOPES: &[bool] = &[false, true];
const HEIGHTS: &[Height] = &[Height::Regular, Height::Compact];

fn tag8<T: PartialEq>(all: &[T], v: &T) -> u8 {
    all.iter().position(|x| x == v).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX)
}

fn pick8<T: Copy>(all: &[T], r: &mut Reader<'_>) -> Result<T, CodecError> {
    let t = r.u8()?;
    all.get(usize::from(t)).copied().ok_or(CodecError::BadTag(t))
}

fn hour_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

impl Codec for Gap {
    fn encode(&self, w: &mut Writer) {
        w.i64(i64::from(self.first));
        w.opt(&self.last, |w, l| w.i64(i64::from(*l)));
        self.kind.encode(w);
        self.reason.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let first = hour_of(r)?;
        let last = r.opt(hour_of)?;
        let kind = Darkness::decode(r)?;
        Ok(Gap { first, last, kind, reason: Reason::decode(r)? })
    }
}

impl Codec for Entry {
    fn encode(&self, w: &mut Writer) {
        self.label.encode(w);
        w.opt(&self.paint, |w, p| p.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let label = TextValue::decode(r)?;
        Ok(Entry { label, paint: r.opt(Paint::decode)? })
    }
}

impl Codec for TimelineSpec {
    fn encode(&self, w: &mut Writer) {
        w.i64(i64::from(self.first));
        match self.scope {
            Scope::Campaign => w.u8(tag8(SCOPES, &false)),
            Scope::Trailing(h) => {
                w.u8(tag8(SCOPES, &true));
                w.u64(u64::from(h));
            }
        }
        w.u8(tag8(HEIGHTS, &self.height));
        w.list(&self.gaps, |w, g| g.encode(w));
        w.list(&self.legend, |w, e| e.encode(w));
        w.str(self.empty.as_str());
        w.opt(&self.why, |w, y| y.encode(w));
        self.placed.encode(w);
        w.list(&self.hidden, |w, id| w.str(id));
        w.bool(self.plated);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let first = hour_of(r)?;
        let scope = if pick8(SCOPES, r)? { Scope::Trailing(u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?) } else { Scope::Campaign };
        let height = pick8(HEIGHTS, r)?;
        let gaps = r.list(Gap::decode)?;
        let legend = r.list(Entry::decode)?;
        let empty = Text::new(r.str()?).map_err(|_| CodecError::BadText)?;
        let why = r.opt(widget_data::body::Why::decode)?;
        let placed = widget_data::legend_at::LegendAt::decode(r)?;
        let hidden = r.list(Reader::str)?;
        let plated = r.bool()?;
        Ok(TimelineSpec { first, scope, height, gaps, legend, empty, why, placed, hidden, plated })
    }
}

impl Codec for TimelineModel {
    fn encode(&self, w: &mut Writer) {
        w.i64(i64::from(self.hour));
        self.spec.encode(w);
        self.lanes.encode(w);
        self.runs.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = hour_of(r)?;
        let spec = Spec::decode(r)?;
        let lanes = Table::decode(r)?;
        Ok(TimelineModel::new(hour, spec, lanes, Log::decode(r)?))
    }
}

impl Codec for TimelineDelta {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.hour, |w, h| w.i64(i64::from(*h)));
        w.opt(&self.spec, |w, s| s.encode(w));
        w.opt(&self.gaps.tail, |w, g| g.encode(w));
        w.list(&self.gaps.appended, |w, g| g.encode(w));
        self.lanes.encode(w);
        self.runs.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = r.opt(hour_of)?;
        let spec = r.opt(TimelineSpec::decode)?;
        let gaps = GapStep { tail: r.opt(Gap::decode)?, appended: r.list(Gap::decode)? };
        let lanes = TableDelta::decode(r)?;
        Ok(TimelineDelta { hour, spec, gaps, lanes, runs: LogDelta::decode(r)? })
    }
}
