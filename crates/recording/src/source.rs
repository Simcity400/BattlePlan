use std::io;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

use replay_data::scope::CaptureMode;

pub use crate::plane::{ABSENT, Changes, MISSING, Plane, Span, UNRECORDED, VALUE, Width, Words, width};
use crate::{Bucket, Carry, Cell, ColumnId, Evidence, Facts, Field, Hour, Key, Kind, LogRow, Reason, Revision, RunId, Standing, TableId};

pub const YEAR: Hour = 8760;

pub trait Source: Send + Sync {
    fn revision(&self) -> Revision;

    fn facts(&self) -> &Facts;

    fn runs(&self) -> &[RunInfo];

    fn year(&self, run: RunId, column: ColumnId, year: u32) -> io::Result<YearPage>;

    fn epoch(&self, run: RunId, column: ColumnId, entry: &EpochEntry) -> io::Result<Epoch>;

    fn keys(&self, run: RunId, table: TableId) -> io::Result<Vec<Key>>;

    fn lexicon(&self, run: RunId) -> io::Result<Lexicon>;

    fn log(&self, run: RunId, table: TableId, rows: Range<u64>) -> io::Result<LogRows>;

    fn births(&self, run: RunId, table: TableId, hours: RangeInclusive<Hour>) -> io::Result<Range<u64>>;

    fn levels(&self) -> &[u32];

    fn summary(&self, run: RunId, column: ColumnId, width: u32, first: Hour, count: u32) -> io::Result<SummaryRows>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunInfo {
    pub id: RunId,
    pub first: Hour,
    pub last: Hour,
    pub live: bool,
    pub mode: CaptureMode,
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
    pub owner: Option<u16>,
    pub log: bool,
    pub truncatable: bool,
    pub carry: Carry,
    pub added: Vec<u16>,
    pub refresh: Refresh,
    pub standing: Vec<(Hour, Standing)>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refresh {
    Hourly,
    Daily { slot: u32 },
    Sliced,
    Static,
}

impl Refresh {
    pub fn of(cadence: replay_data::cadence::Cadence) -> Refresh {
        match cadence {
            replay_data::cadence::Cadence::Hourly => Refresh::Hourly,
            replay_data::cadence::Cadence::Daily(slot) => Refresh::Daily { slot },
            replay_data::cadence::Cadence::Sliced => Refresh::Sliced,
            replay_data::cadence::Cadence::Static => Refresh::Static,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct YearPage {
    pub epochs: Vec<EpochEntry>,
}

impl YearPage {
    pub fn held(&self) -> usize {
        self.epochs.capacity() * std::mem::size_of::<EpochEntry>() + std::mem::size_of::<Self>()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EpochEntry {
    pub first: Hour,
    pub last: Hour,
    pub offset: u64,
    pub snapshot: u32,
    pub changes: u32,
    pub encoding: u8,
    pub hour_index: u32,
}

impl EpochEntry {
    pub fn stored(&self) -> u64 {
        u64::from(self.snapshot) + u64::from(self.changes)
    }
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryRows {
    pub first: Hour,
    pub width: u32,
    pub count: u32,
    pub ordinals: u32,
    pub cells: Vec<Bucket>,
}

impl SummaryRows {
    pub fn bucket(&self, ordinal: u32, index: u32) -> Option<&Bucket> {
        if ordinal >= self.ordinals || index >= self.count {
            return None;
        }
        self.cells.get(ordinal as usize * self.count as usize + index as usize)
    }
}

pub fn open(file: Arc<dyn crate::ReadAt + Send + Sync>) -> Result<Arc<dyn Source>, crate::Refused> {
    let _ = file;
    Err(crate::Refused::new("format not in this build", "This BattlePlan cannot read recordings in the new format yet"))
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