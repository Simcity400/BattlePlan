use std::io;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

use replay_data::scope::CaptureMode;

pub use crate::plane::{ABSENT, Changes, MISSING, Plane, Span, UNRECORDED, VALUE, Width, Words, width};
pub use recording_format::{EpochEntry, EpochPart, Refresh, SummaryBlock, SummaryEntry};
use crate::{Carry, Cell, ColumnId, Evidence, Facts, Field, Hour, Key, Kind, LogRow, Reason, Revision, RunId, Standing, TableId};

pub const YEAR: Hour = 8760;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Chunks {
    pub first: u32,
    pub end: u32,
}

impl Chunks {
    pub const ALL: Chunks = Chunks { first: 0, end: u32::MAX };

    pub fn of(range: &Range<u32>) -> Chunks {
        Chunks { first: range.start, end: range.end.max(range.start) }
    }

    pub fn within(self, all: Range<u32>) -> Range<u32> {
        let first = self.first.clamp(all.start, all.end);
        first..self.end.clamp(first, all.end)
    }
}

pub trait Source: Send + Sync {
    fn revision(&self) -> Revision;

    fn facts(&self) -> &Facts;

    fn runs(&self) -> &[RunInfo];

    fn year(&self, run: RunId, column: ColumnId, year: u32) -> io::Result<YearPage>;

    fn epoch(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> io::Result<Epoch>;

    fn cursors(&self) -> bool {
        false
    }

    fn cursor(&self, run: RunId, column: ColumnId, entry: &EpochEntry, plane: &mut Plane, reuse: Option<Box<dyn Cursor>>) -> io::Result<Box<dyn Cursor>> {
        let _ = (run, column, entry, plane, reuse);
        Err(io::Error::new(io::ErrorKind::Unsupported, "this source decodes whole epochs only"))
    }

    fn keys(&self, run: RunId, table: TableId) -> io::Result<Vec<Key>>;

    fn lexicon(&self, run: RunId) -> io::Result<Lexicon>;

    fn log(&self, run: RunId, table: TableId, rows: Range<u64>) -> io::Result<LogRows>;

    fn births(&self, run: RunId, table: TableId, hours: RangeInclusive<Hour>) -> io::Result<Range<u64>>;

    fn summary(&self, run: RunId, table: TableId, entry: &SummaryEntry) -> io::Result<SummaryBlock>;
}

pub trait Cursor: Send {
    fn first(&self) -> Hour;

    fn restart(&mut self, plane: &mut Plane) -> io::Result<()>;

    fn advance(&mut self, plane: &mut Plane, hour: Hour) -> io::Result<()>;

    fn done(&self) -> bool;

    fn held(&self) -> usize;

    fn recycle(self: Box<Self>) -> Box<dyn std::any::Any + Send>;
}

impl std::fmt::Debug for dyn Cursor {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Cursor({})", self.first())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunInfo {
    pub id: RunId,
    pub first: Hour,
    pub last: Hour,
    pub live: bool,
    pub segments: Vec<Segment>,
    pub parent: Option<Parent>,
    pub candidates: Vec<Parent>,
    pub tables: Vec<TableInfo>,
}

impl RunInfo {
    pub fn table(&self, table: TableId) -> Option<&TableInfo> {
        self.tables.binary_search_by_key(&table, |held| held.table).ok().map(|at| &self.tables[at])
    }

    pub fn year_of(&self, hour: Hour) -> u32 {
        u32::try_from((i64::from(hour) - i64::from(self.first)).max(0) / i64::from(YEAR)).unwrap_or(u32::MAX)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub first: Hour,
    pub last: Hour,
    pub gap_after: Option<Reason>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parent {
    pub run: RunId,
    pub hour: Hour,
    pub evidence: Evidence,
    pub carried: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableInfo {
    pub table: TableId,
    pub title: Arc<str>,
    pub kinds: Vec<Kind>,
    pub fields: Vec<Field>,
    pub owner: Option<u16>,
    pub log: bool,
    pub truncatable: bool,
    pub capture: CaptureMode,
    pub carry: Carry,
    pub added: Vec<u16>,
    pub refresh: Refresh,
    pub standing: Vec<(Hour, Standing)>,
    pub summaries: Vec<SummaryEntry>,
    pub years: u32,
}

impl TableInfo {
    pub fn standing_at(&self, hour: Hour) -> Standing {
        let at = self.standing.partition_point(|&(from, _)| from <= hour);
        at.checked_sub(1).map_or(Standing::Complete, |at| self.standing[at].1.clone())
    }

    pub fn standing_changes(&self, from: Hour, to: Hour) -> bool {
        let (low, high) = if from <= to { (from, to) } else { (to, from) };
        let first = self.standing.partition_point(|&(at, _)| at <= low);
        self.standing.get(first).is_some_and(|&(at, _)| at <= high)
    }

    pub fn kind(&self, field: Field) -> Option<Kind> {
        match field {
            Field::Value(column) => self.kinds.get(usize::from(column)).copied(),
            Field::Alive => Some(Kind::I32),
            Field::Read => self.truncatable.then_some(Kind::Bool),
        }
    }

    pub fn position(&self, field: Field) -> Option<u32> {
        self.fields.iter().position(|&held| held == field).map(|at| at as u32)
    }

    pub fn sampled(&self, hour: Hour, floor: Hour) -> Option<crate::Sampled> {
        let period = replay_data::cadence::STAGGER_PERIOD;
        match self.refresh {
            Refresh::Hourly | Refresh::Static => None,
            Refresh::Daily { slot } => {
                let slot = (slot % period as u32) as Hour;
                Some(crate::Sampled::Hour((hour - (hour - slot).rem_euclid(period)).max(floor)))
            }
            Refresh::Sliced => Some(crate::Sampled::PerOwner { at: hour, period, floor }),
        }
    }
}

pub fn state_fields(truncatable: bool, values: usize) -> Vec<Field> {
    let mut fields = vec![Field::Alive];
    if truncatable {
        fields.push(Field::Read);
    }
    fields.extend((0..values as u16).map(Field::Value));
    fields
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct YearPage {
    pub epochs: Vec<EpochEntry>,
}

impl YearPage {
    pub fn held(&self) -> usize {
        let parts: usize = self.epochs.iter().map(|entry| entry.parts.capacity() * std::mem::size_of::<EpochPart>()).sum();
        self.epochs.capacity() * std::mem::size_of::<EpochEntry>() + parts + std::mem::size_of::<Self>()
    }
}

pub fn stored(entry: &EpochEntry) -> u64 {
    entry.parts.iter().map(|part| u64::from(part.extent.stored)).sum()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Epoch {
    pub first: Hour,
    pub last: Hour,
    pub snapshot: Plane,
    pub changes: Changes,
}

impl Epoch {
    pub fn held(&self) -> usize {
        self.snapshot.held() + self.changes.held() + std::mem::size_of::<Self>()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lexicon {
    pub text: String,
    pub ends: Vec<u32>,
}

impl Lexicon {
    pub fn get(&self, id: u32) -> Option<&str> {
        let end = *self.ends.get(id as usize)? as usize;
        let start = id.checked_sub(1).map_or(0, |before| self.ends[before as usize] as usize);
        self.text.get(start..end)
    }

    pub fn push(&mut self, text: &str) -> u32 {
        self.text.push_str(text);
        self.ends.push(u32::try_from(self.text.len()).unwrap_or(u32::MAX));
        (self.ends.len() - 1) as u32
    }

    pub fn held(&self) -> usize {
        self.text.capacity() + self.ends.capacity() * 4
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogRows {
    pub columns: usize,
    pub rows: Vec<LogRow>,
    pub cells: Vec<Cell<'static>>,
    pub amendments: Vec<Amendment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Amendment {
    pub hour: Hour,
    pub row: u64,
    pub column: u16,
    pub cell: Cell<'static>,
}

pub fn summary_held(block: &SummaryBlock) -> usize {
    let cells: usize = block.buckets.iter().map(|bucket| bucket.columns.iter().map(|column| column.capacity()).sum::<usize>()).sum();
    cells * std::mem::size_of::<recording_format::Summary>() + block.buckets.capacity() * std::mem::size_of::<recording_format::Bucket>() + std::mem::size_of::<SummaryBlock>()
}

pub fn open(file: Arc<dyn crate::ReadAt + Send + Sync>) -> Result<Arc<dyn Source>, crate::Refused> {
    Ok(Arc::new(crate::file::File::open(file)?))
}

pub fn capture_of(capture: recording_format::Capture) -> CaptureMode {
    match capture {
        recording_format::Capture::Full => CaptureMode::Full,
        recording_format::Capture::Map => CaptureMode::Map,
    }
}

pub fn kind_of(kind: replay_data::rows::Kind) -> Kind {
    use replay_data::rows::Kind as Row;
    match kind {
        Row::U8 => Kind::U8,
        Row::I8 => Kind::I8,
        Row::U16 => Kind::U16,
        Row::I16 => Kind::I16,
        Row::U32 => Kind::U32,
        Row::I32 => Kind::I32,
        Row::U64 => Kind::U64,
        Row::I64 => Kind::I64,
        Row::Bool => Kind::Bool,
        Row::OptionalI32 => Kind::OptionalI32,
        Row::OptionalU32 => Kind::OptionalU32,
        Row::OptionalI64 => Kind::OptionalI64,
        Row::OptionalU64 => Kind::OptionalU64,
        Row::Bytes => Kind::Bytes,
        Row::U32List => Kind::U32List,
        Row::U64List => Kind::U64List,
        Row::Opaque => Kind::Opaque,
    }
}
