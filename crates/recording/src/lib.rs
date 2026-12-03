mod answers;
mod batch;
mod cache;
mod carry;
mod cells;
mod clock;
#[cfg(test)]
mod counts;
mod facts;
mod file;
mod ids;
mod interest;
mod lanes;
mod line;
mod lives;
mod logs;
mod plane;
mod reader;
mod reads;
mod rows;
mod scan;
pub mod source;
mod threads;
mod window;

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

pub use facts::{FACT_TABLE, Fact, FactPack, FactTable, Facts, Pack};
pub use recording_format::{Summary, Values};
pub use dataset::live::{At, Frontier, Gap, Generation, LineId, Place, Reason, Revision, Standing};
pub use recording_format::{ReadAt, RecordingFile, census};
pub use replay_columnar::state::Kind;

#[doc(hidden)]
pub use answers::Answer;
pub use answers::{Answered, Answers};
pub use batch::{Batch, Slot};
pub use cells::{AliveAt, AliveRef, ColumnAt, ColumnRef};
pub use clock::{Clock, Wall};
pub use interest::Asker;
pub use ids::{Carry, ColumnId, Field, FormId, ReasonId, RunId, SPAN_BEGAN, SPAN_FROM, SPAN_VALUES, StringId, TableId};
pub use line::{Branch, Branches, Candidate, Choices, Evidence, Run};
pub use reader::{Limits, Reader, ReaderMemory};
pub use reads::SampledAt;
pub use rows::HourRows;
pub use threads::{Threads, release_scratch};

pub type Hour = i32;
pub type BranchId = u64;
pub type Key = u128;
pub type Ordinal = u32;

pub const CHUNK: u32 = 1024;
pub const AMENDED: &str = "#amended";
pub const GONE: &str = "#gone";
pub const AMENDED_RUN: u16 = 0;
pub const AMENDED_ROW: u16 = 1;
pub const AMENDED_CELLS: u16 = 2;

pub const SLOTS: usize = replay_data::cadence::STAGGER_PERIOD as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CountryId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub id: LineId,
    pub stretches: Arc<[Stretch]>,
    pub joins: Arc<[Join]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub run: RunId,
    pub first: Hour,
    pub last: Hour,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Join {
    pub hour: Hour,
    pub parent: RunId,
    pub child: RunId,
    pub carried: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Keys<'a> {
    All,
    Chunks(Range<u32>),
    Owned(CountryId),
    Listed(&'a [Key]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interest {
    pub column: ColumnId,
    pub keys: Keys<'static>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub name: &'static str,
    pub detail: Reason,
}

impl Refused {
    pub(crate) fn new(name: &'static str, detail: impl Into<String>) -> Self {
        Self { name, detail: Arc::from(detail.into()) }
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{}: {}", self.name, self.detail)
    }
}

impl std::error::Error for Refused {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Gap(Gap),
    Outside { first: Hour, last: Hour },
    Beyond { through: Hour },
    Refused { name: &'static str, detail: Reason },
    Cancelled,
    Late,
}

impl Refusal {
    pub(crate) fn refused(name: &'static str, detail: impl Into<String>) -> Self {
        Self::Refused { name, detail: Arc::from(detail.into()) }
    }

    pub fn is_reading_withheld(&self) -> bool {
        matches!(self, Refusal::Cancelled | Refusal::Late)
    }
}

impl From<Refused> for Refusal {
    fn from(refused: Refused) -> Self {
        Self::Refused { name: refused.name, detail: refused.detail }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scalar<'r> {
    Int(i64),
    Uint(u64),
    Bool(bool),
    Bytes(Cow<'r, [u8]>),
}

pub const NONE_REASON: ReasonId = StringId(u32::MAX);

pub const NONE_TEXT: &str = "the game had none";

impl Scalar<'_> {
    pub fn into_owned(self) -> Scalar<'static> {
        match self {
            Scalar::Int(value) => Scalar::Int(value),
            Scalar::Uint(value) => Scalar::Uint(value),
            Scalar::Bool(value) => Scalar::Bool(value),
            Scalar::Bytes(bytes) => Scalar::Bytes(Cow::Owned(bytes.into_owned())),
        }
    }

    pub fn number(&self) -> Option<i128> {
        match *self {
            Scalar::Int(value) => Some(i128::from(value)),
            Scalar::Uint(value) => Some(i128::from(value)),
            Scalar::Bool(value) => Some(i128::from(value)),
            Scalar::Bytes(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cell<'r> {
    Value(Scalar<'r>),
    Missing(ReasonId),
    Unrecorded,
    Absent,
}

impl Cell<'_> {
    pub fn into_owned(self) -> Cell<'static> {
        match self {
            Cell::Value(scalar) => Cell::Value(scalar.into_owned()),
            Cell::Missing(reason) => Cell::Missing(reason),
            Cell::Unrecorded => Cell::Unrecorded,
            Cell::Absent => Cell::Absent,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sampled {
    Hour(Hour),
    Unread,
    PerOwner { at: Hour, slots: [Option<Hour>; SLOTS] },
}

impl Sampled {
    pub fn for_owner(self, owner: u32) -> Option<Hour> {
        match self {
            Sampled::Hour(hour) => Some(hour),
            Sampled::Unread => None,
            Sampled::PerOwner { slots, .. } => slots[owner as usize % SLOTS],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Born {
    At(Hour),
    BeforeStretch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Changed {
    Whole(Why),
    Keys { born: Vec<Key>, died: Vec<Key>, revived: Vec<Key>, cells: Vec<(ColumnId, Vec<Key>)> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Revision,
    Line,
    Stretch,
    Gap,
    Standing,
    Far,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Upcoming {
    Set { hour: Hour, column: ColumnId, cell: Cell<'static> },
    Dies { hour: Hour },
    StretchEnds { hour: Hour },
    Gap(Gap),
    Beyond { through: Hour },
    Never,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Point {
    Value { hour: Hour, run: RunId, cell: Cell<'static> },
    Gap(Gap),
    Beyond { through: Hour },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct History {
    pub column: ColumnId,
    pub key: Key,
    pub points: Vec<Point>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Births {
    pub table: TableId,
    pub stretches: Vec<(Stretch, Range<u64>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lifetimes {
    pub table: TableId,
    pub stretches: Vec<Lived>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lived {
    pub stretch: Stretch,
    pub unknown: Vec<(Hour, Hour)>,
    pub keys: Vec<(Key, Vec<(Hour, Hour)>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogRow {
    pub row: u64,
    pub key: Key,
    pub born: Hour,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moves {
    Whole(Why),
    Set(Vec<(Hour, Key, Cell<'static>)>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogAt {
    pub at: At,
    pub run: RunId,
    pub standing: Standing,
    pub columns: usize,
    pub rows: Vec<LogRow>,
    pub cells: Vec<Cell<'static>>,
}

impl LogAt {
    pub fn row(&self, index: usize) -> Option<(&LogRow, &[Cell<'static>])> {
        let row = self.rows.get(index)?;
        let cells = self.cells.get(index * self.columns..(index + 1) * self.columns)?;
        Some((row, cells))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpansAt {
    pub at: At,
    pub standing: Standing,
    pub spans: Vec<OpenSpan>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenSpan {
    pub key: Key,
    pub from: Hour,
    pub began: bool,
    pub values: Vec<Cell<'static>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CarriedAt {
    pub at: At,
    pub form: FormId,
    pub carry: Carry,
    pub standing: Standing,
    pub note: Option<Reason>,
    pub body: Carried,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Carried {
    Table { columns: usize, keys: Vec<Key>, cells: Vec<Cell<'static>> },
    Log { rows: Vec<(Stretch, Range<u64>)> },
}

impl Carried {
    pub fn row(&self, index: usize) -> Option<(Key, &[Cell<'static>])> {
        match self {
            Carried::Table { columns, keys, cells } => Some((*keys.get(index)?, cells.get(index * columns..(index + 1) * columns)?)),
            Carried::Log { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stood {
    Held { run: RunId, standing: Standing },
    NotHeld { run: RunId },
    Gap(Gap),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StandingRun {
    pub first: Hour,
    pub last: Hour,
    pub stood: Stood,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standings {
    pub table: TableId,
    pub runs: Vec<StandingRun>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Bucket {
    pub first: Hour,
    pub last: Hour,
    pub summary: Summary,
    pub gap: u32,
    pub beyond: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Buckets {
    pub keys: Vec<Key>,
    pub buckets: u32,
    pub per_bucket: Vec<Bucket>,
}

impl Buckets {
    pub fn of_key(&self, index: usize) -> &[Bucket] {
        let width = self.buckets as usize;
        self.per_bucket.get(index * width..(index + 1) * width).unwrap_or(&[])
    }
}
