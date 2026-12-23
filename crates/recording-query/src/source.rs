use std::io;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

use replay_data::scope::CaptureMode;

pub use crate::plane::{ABSENT, Changes, CompactEpoch, MISSING, Plane, Span, UNRECORDED, Undo, VALUE, Width, Words, width};
pub use crate::reads::{Mark, Marks, TableMarks};
pub use recording_index::{EpochEntry, EpochPart, EpochParts, Refresh};
use crate::{Carry, Cell, ColumnId, Evidence, Facts, Field, Hour, Key, Kind, LogRow, Reason, Refused, Revision, RunId, Standing, TableId};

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

    fn latest_year_at(&self, _run: RunId, _column: ColumnId, max_year: u32) -> Option<u32> {
        Some(max_year)
    }

    fn epoch(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> io::Result<Epoch>;

    fn cells(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks, hour: Hour, wanted: &[u32]) -> io::Result<Vec<Cell<'static>>> {
        let epoch = self.epoch(run, column, entry, chunks)?;
        let mut plane = Plane::new(epoch.snapshot.kind);
        plane.assign(&epoch.snapshot);
        plane.apply(&epoch.changes, 0..epoch.changes.through(hour));
        Ok(wanted.iter().map(|&ordinal| plane.cell(ordinal as usize).into_owned()).collect())
    }

    fn cursors(&self) -> bool {
        false
    }

    fn cursor(&self, run: RunId, column: ColumnId, entry: &EpochEntry, plane: &mut Plane, reuse: Option<Box<dyn Cursor>>, skip_snapshot: bool) -> io::Result<Box<dyn Cursor>> {
        let _ = (run, column, entry, plane, reuse, skip_snapshot);
        Err(io::Error::new(io::ErrorKind::Unsupported, "this source decodes whole epochs only"))
    }

    fn seek_plane(&self, _run: RunId, _column: ColumnId, _entry: &EpochEntry, _chunks: Chunks, _hour: Hour, _plane: &mut Plane) -> io::Result<bool> {
        Ok(false)
    }

    fn seek_bundle_planes(&self, _run: RunId, _requests: &[(ColumnId, &EpochEntry, Chunks, Hour)], _planes: &mut [&mut Plane]) -> io::Result<bool> {
        Ok(false)
    }

    fn compact_cached(&self, _run: RunId, _column: ColumnId, _entry: &EpochEntry, _chunks: Chunks) -> Option<Arc<CompactEpoch>> {
        None
    }

    fn is_compact_hot(&self, _run: RunId, _column: ColumnId, _entry: &EpochEntry, _chunks: Chunks) -> bool {
        false
    }

    fn note_compact_seen(&self, _run: RunId, _column: ColumnId, _entry: &EpochEntry, _chunks: Chunks) {}

    fn build_compact_epoch(&self, _run: RunId, _column: ColumnId, _entry: &EpochEntry, _chunks: Chunks) -> io::Result<Option<Arc<CompactEpoch>>> {
        Ok(None)
    }

    fn build_bundle_compact_epochs(&self, _run: RunId, _requests: &[(ColumnId, &EpochEntry, Chunks)]) -> io::Result<Option<Vec<Option<Arc<CompactEpoch>>>>> {
        Ok(None)
    }

    fn keys(&self, run: RunId, table: TableId) -> io::Result<Vec<Key>>;

    fn lexicon(&self, run: RunId) -> io::Result<Lexicon>;

    fn log(&self, run: RunId, table: TableId, rows: Range<u64>) -> io::Result<LogRows>;

    fn log_through(&self, run: RunId, table: TableId, rows: Range<u64>, through: Hour) -> io::Result<(Vec<LogRow>, Vec<Cell<'static>>, usize)> {
        let read = self.log(run, table, rows)?;
        let columns = read.columns;
        let mut cells = read.cells;
        for amendment in read.amendments.iter().take_while(|amendment| amendment.hour <= through) {
            if let Ok(index) = read.rows.binary_search_by_key(&amendment.row, |row| row.row)
                && let Some(cell) = cells.get_mut(index * columns + usize::from(amendment.column))
            {
                *cell = amendment.cell.clone();
            }
        }
        if read.rows.iter().all(|row| row.born <= through) {
            return Ok((read.rows, cells, columns));
        }
        let mut kept_rows = Vec::with_capacity(read.rows.len());
        let mut kept_cells = Vec::with_capacity(cells.len());
        for (index, row) in read.rows.iter().enumerate() {
            if row.born > through {
                continue;
            }
            kept_rows.push(*row);
            kept_cells.extend(cells[index * columns..(index + 1) * columns].iter().cloned());
        }
        Ok((kept_rows, kept_cells, columns))
    }

    fn log_through_fields(&self, run: RunId, table: TableId, rows: Range<u64>, through: Hour, _fields: &[u16]) -> io::Result<(Vec<LogRow>, Vec<Cell<'static>>, usize)> {
        self.log_through(run, table, rows, through)
    }

    fn log_through_rows(&self, run: RunId, table: TableId, rows: &[u64], through: Hour) -> io::Result<(Vec<LogRow>, Vec<Cell<'static>>, usize)> {
        let mut out_rows = Vec::with_capacity(rows.len());
        let mut out_cells = Vec::new();
        let mut columns = 0usize;
        for &row_id in rows {
            let (r, c, cols) = self.log_through(run, table, row_id..row_id + 1, through)?;
            columns = cols;
            out_rows.extend(r);
            out_cells.extend(c);
        }
        Ok((out_rows, out_cells, columns))
    }

    fn births(&self, run: RunId, table: TableId, hours: RangeInclusive<Hour>) -> io::Result<Range<u64>>;

    fn has_amendments(&self, run: RunId, table: TableId, hours: RangeInclusive<Hour>) -> io::Result<bool> {
        let _ = (run, table, hours);
        Ok(true)
    }

    fn amended_rows(&self, run: RunId, table: TableId, hours: RangeInclusive<Hour>) -> io::Result<Option<Vec<(u64, u16)>>> {
        let _ = (run, table, hours);
        Ok(None)
    }

    fn cache_bytes(&self) -> usize {
        0
    }

    fn cache_cap_bytes(&self) -> usize {
        0
    }

    fn release_inactive_caches(&self) {}

    fn appended(&self, run: RunId, table: TableId, hour: Hour) -> io::Result<LogRows> {
        let rows = self.births(run, table, hour..=hour)?;
        self.log(run, table, rows)
    }

    fn marks(&self, run: RunId) -> io::Result<Option<Marks>> {
        let _ = run;
        Ok(None)
    }

    fn form_declaration(&self, name: &str) -> Option<Option<(u32, bool)>>;

    fn superseded(&self) -> bool;
}

pub trait Cursor: Send {
    fn first(&self) -> Hour;

    fn restart(&mut self, plane: &mut Plane) -> io::Result<()>;

    fn advance(&mut self, plane: &mut Plane, undo: Option<&mut Undo>, hour: Hour) -> io::Result<()>;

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
    pub loaded: Option<Hour>,
    pub segments: Vec<Segment>,
    pub parent: Option<Parent>,
    pub candidates: Vec<Parent>,
    pub spool_branch: Option<u64>,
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
    pub rereads: bool,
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
    pub years: u32,
    pub refused: Option<Refused>,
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
            Field::Slot => self.fields.contains(&Field::Slot).then_some(Kind::I64),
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
