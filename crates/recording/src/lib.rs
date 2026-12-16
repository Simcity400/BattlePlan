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
pub use file::run_directories;
mod ids;
mod interest;
mod lanes;
mod line;
pub mod links;
mod lives;
mod logs;
mod plane;
mod reader;
mod reads;
mod rows;
mod scan;
pub mod source;
mod threads;

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

pub use facts::{FactPack, FactSlice, Facts, Pack};
pub use dataset::live::{At, Frontier, Gap, Generation, LineId, Place, Reason, Revision, Standing};
pub use recording_format::{ReadAt, RecordingFile, census};
pub use replay_columnar::state::Kind;

#[doc(hidden)]
pub use answers::Answer;
pub use answers::{Answered, Answers};
pub use batch::{Batch, Slot};
pub use source::Chunks;
pub use cache::KeyMap;
pub use cells::{AliveAt, AliveEvents, AliveRef, ColumnAt, ColumnEvents, ColumnRef, RawBytes, RawPlane, STATE_ABSENT, STATE_MISSING, STATE_UNRECORDED, STATE_VALUE};
pub use clock::{Clock, Wall};
pub use interest::Asker;
pub use ids::{Carry, ColumnId, Field, FormId, ReasonId, RunId, SPAN_BEGAN, SPAN_FROM, SPAN_VALUES, StringId, TableId};
pub use line::{Branch, Branches, Candidate, Choices, Evidence, Run};
pub use lanes::{Follow, LaneWork};
pub use reader::{Limits, Reader, ReaderMemory, Stored};
pub use reads::SampledAt;
pub use rows::HourRows;
pub use scan::TableMaskChanges;
pub use threads::{Threads, release_scratch, run_inline};

pub fn set_spare_cap(bytes: usize) {
    replay_columnar::unit::reader::spare_cap(bytes);
}

pub fn broadcast_workers(work: impl Fn() + Sync) {
    rayon::broadcast(|_| work());
}

pub fn spawn_broadcast_workers(work: fn()) {
    rayon::spawn_broadcast(move |_| work());
}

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
    pub rereads: bool,
}

impl Line {
    pub fn readings_from(&self, index: usize) -> Hour {
        let stretch = self.stretches[index];
        self.joins.iter().find(|join| join.rereads && join.child == stretch.run && join.first_of_child() == stretch.first).map_or(stretch.first, |join| join.hour)
    }

    pub fn shown_from(&self, index: usize) -> Hour {
        let stretch = self.stretches[index];
        if stretch.first > stretch.last && index + 1 == self.stretches.len() { self.readings_from(index) } else { stretch.first }
    }

    pub fn read_within(&self, index: usize, low: Hour, high: Hour) -> Option<(Hour, Hour)> {
        let stretch = self.stretches[index];
        let shown = self.shown_from(index);
        let first = if low <= shown { self.readings_from(index) } else { low };
        let last = stretch.last.min(high);
        (shown <= high && first <= last).then_some((first, last))
    }
}

impl Join {
    pub fn last_of_parent(&self) -> Hour {
        if self.rereads { self.hour } else { self.hour.saturating_sub(1) }
    }

    pub fn first_of_child(&self) -> Hour {
        if self.rereads { self.hour.saturating_add(1) } else { self.hour }
    }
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
    Superseded,
}

pub const SUPERSEDED: &str = "revision rewritten";

impl Refusal {
    pub(crate) fn refused(name: &'static str, detail: impl Into<String>) -> Self {
        Self::Refused { name, detail: Arc::from(detail.into()) }
    }

    pub fn is_reading_withheld(&self) -> bool {
        matches!(self, Refusal::Cancelled | Refusal::Late | Refusal::Superseded)
    }
}

impl From<Refused> for Refusal {
    fn from(refused: Refused) -> Self {
        if refused.name == SUPERSEDED {
            return Self::Superseded;
        }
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
pub struct CellsAt {
    pub at: At,
    pub standing: Standing,
    pub cells: Vec<Cell<'static>>,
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

#[derive(Clone, Debug)]
pub struct CarriedView {
    pub at: At,
    pub form: FormId,
    pub carry: Carry,
    pub standing: Standing,
    pub note: Option<Reason>,
    pub(crate) body: CarriedViewBody,
}

#[derive(Clone, Debug)]
pub(crate) enum CarriedViewBody {
    Planes {
        keys: Arc<crate::cache::KeyMap>,
        alive: Option<Arc<crate::plane::Plane>>,
        columns: Vec<Arc<crate::plane::Plane>>,
        width: usize,
    },
    Merged {
        prior: Arc<std::collections::BTreeMap<Key, Vec<Cell<'static>>>>,
        seeded: bool,
        carry: Carry,
        added: Vec<u16>,
        first: Hour,
        keys: Arc<crate::cache::KeyMap>,
        alive: Option<Arc<crate::plane::Plane>>,
        columns: Vec<Arc<crate::plane::Plane>>,
        gone: Option<(Arc<crate::cache::KeyMap>, Arc<crate::plane::Plane>)>,
        width: usize,
    },
    Table {
        columns: usize,
        keys: Vec<Key>,
        cells: Vec<Cell<'static>>,
    },
    Log,
}

fn merge_local_with_prior(
    carry: Carry,
    seeded: bool,
    added: &[u16],
    first: Hour,
    prior: Option<&Vec<Cell<'static>>>,
    local: &mut Vec<Cell<'static>>,
) {
    if seeded {
        return;
    }
    match carry {
        Carry::Add => {
            if let Some(before) = prior {
                for (at, cell) in local.iter_mut().enumerate() {
                    if let Some(held) = before.get(at)
                        && added.contains(&(at as u16))
                    {
                        *cell = crate::carry::add(held, cell);
                    }
                }
            }
        }
        Carry::Continue => {
            let from = usize::from(SPAN_FROM);
            let began = usize::from(SPAN_BEGAN);
            let opened_at_start = matches!(local.get(from), Some(Cell::Value(Scalar::Int(hour))) if *hour <= i64::from(first));
            if opened_at_start
                && let Some(before) = prior
                && before.get(usize::from(SPAN_VALUES)..) == local.get(usize::from(SPAN_VALUES)..)
            {
                if let (Some(slot), Some(held)) = (local.get_mut(from), before.get(from)) {
                    *slot = held.clone();
                }
                if let (Some(slot), Some(held)) = (local.get_mut(began), before.get(began)) {
                    *slot = held.clone();
                }
            }
        }
        Carry::Union | Carry::None | Carry::Local | Carry::Concatenate => {}
    }
}

impl CarriedView {
    pub fn is_log(&self) -> bool {
        matches!(self.body, CarriedViewBody::Log)
    }

    pub fn width(&self) -> usize {
        match &self.body {
            CarriedViewBody::Planes { width, .. } | CarriedViewBody::Merged { width, .. } => *width,
            CarriedViewBody::Table { columns, .. } => *columns,
            CarriedViewBody::Log => 0,
        }
    }

    pub fn unchanged_since(&self, hour: Hour) -> bool {
        match &self.body {
            CarriedViewBody::Planes { alive: Some(alive), columns, .. } => {
                alive.touched_since(hour).is_some_and(<[u32]>::is_empty)
                    && columns.iter().all(|col| col.touched_since(hour).is_some_and(<[u32]>::is_empty))
            }
            CarriedViewBody::Planes { alive: None, .. } => true,
            CarriedViewBody::Merged { alive, columns, gone, .. } => {
                alive.as_ref().is_none_or(|a| a.touched_since(hour).is_some_and(<[u32]>::is_empty))
                    && columns.iter().all(|col| col.touched_since(hour).is_some_and(<[u32]>::is_empty))
                    && gone.as_ref().is_none_or(|(_, g)| g.touched_since(hour).is_some_and(<[u32]>::is_empty))
            }
            _ => false,
        }
    }

    pub fn touched_keys_since(&self, hour: Hour) -> Option<Vec<Key>> {
        self.touched_keys_excluding(hour, None)
    }

    pub fn touched_keys_excluding(&self, hour: Hour, skip_col: Option<usize>) -> Option<Vec<Key>> {
        match &self.body {
            CarriedViewBody::Planes { keys, alive, columns, .. } => {
                let mut ordinals: Vec<u32> = Vec::new();
                if let Some(alive) = alive {
                    ordinals.extend_from_slice(alive.touched_since(hour)?);
                }
                for (at, col) in columns.iter().enumerate() {
                    if skip_col == Some(at) {
                        continue;
                    }
                    ordinals.extend_from_slice(col.touched_since(hour)?);
                }
                ordinals.sort_unstable();
                ordinals.dedup();
                let mut dirty = Vec::with_capacity(ordinals.len());
                for ord in ordinals {
                    if let Some(key) = keys.key(ord as usize) {
                        dirty.push(key);
                    }
                }
                Some(dirty)
            }
            CarriedViewBody::Merged { keys, alive, columns, gone, .. } => {
                let mut ordinals: Vec<u32> = Vec::new();
                if let Some(alive) = alive {
                    ordinals.extend_from_slice(alive.touched_since(hour)?);
                }
                for (at, col) in columns.iter().enumerate() {
                    if skip_col == Some(at) {
                        continue;
                    }
                    ordinals.extend_from_slice(col.touched_since(hour)?);
                }
                ordinals.sort_unstable();
                ordinals.dedup();
                let mut dirty = Vec::with_capacity(ordinals.len());
                for ord in ordinals {
                    if let Some(key) = keys.key(ord as usize) {
                        dirty.push(key);
                    }
                }
                if let Some((gkeys, gplane)) = gone {
                    let touched = gplane.touched_since(hour)?;
                    if !touched.is_empty() {
                        for &ord in touched {
                            if let Some(key) = gkeys.key(ord as usize) {
                                dirty.push(key);
                            }
                        }
                        dirty.sort_unstable();
                        dirty.dedup();
                    }
                }
                Some(dirty)
            }
            _ => None,
        }
    }

    pub fn column_changed_since(&self, hour: Hour, col: usize) -> Option<bool> {
        match &self.body {
            CarriedViewBody::Planes { columns, .. } | CarriedViewBody::Merged { columns, .. } => {
                columns.get(col).map(|plane| plane.touched_since(hour).is_none_or(|t| !t.is_empty()))
            }
            _ => None,
        }
    }

    pub fn column_touched_keys_since(&self, hour: Hour, col: usize) -> Option<Vec<Key>> {
        match &self.body {
            CarriedViewBody::Planes { keys, columns, .. } | CarriedViewBody::Merged { keys, columns, .. } => {
                let touched = columns.get(col)?.touched_since(hour)?;
                let mut out = Vec::with_capacity(touched.len());
                for &ord in touched {
                    if let Some(key) = keys.key(ord as usize) {
                        out.push(key);
                    }
                }
                out.sort_unstable();
                out.dedup();
                Some(out)
            }
            _ => None,
        }
    }

    pub fn is_live(&self, key: Key) -> bool {
        match &self.body {
            CarriedViewBody::Planes { keys, alive: Some(alive), .. } => {
                keys.ordinal(key).is_some_and(|o| alive.state(o as usize) == crate::plane::VALUE)
            }
            CarriedViewBody::Planes { alive: None, .. } => false,
            CarriedViewBody::Merged { prior, seeded, carry, keys, alive, gone, .. } => {
                if alive.as_ref().is_some_and(|a| keys.ordinal(key).is_some_and(|o| a.state(o as usize) == crate::plane::VALUE)) {
                    return true;
                }
                if *seeded {
                    if gone.as_ref().is_some_and(|(gk, gp)| gk.ordinal(key).is_some_and(|o| gp.state(o as usize) == crate::plane::VALUE)) {
                        return false;
                    }
                    return prior.contains_key(&key);
                }
                if matches!(carry, Carry::Union | Carry::Add) {
                    return prior.contains_key(&key);
                }
                false
            }
            CarriedViewBody::Table { keys, .. } => keys.contains(&key),
            CarriedViewBody::Log => false,
        }
    }

    pub fn column_number(&self, key: Key, col: usize) -> Option<i64> {
        let as_num = |cell: Cell<'_>| match cell {
            Cell::Value(Scalar::Int(v)) => Some(v),
            Cell::Value(Scalar::Uint(v)) => i64::try_from(v).ok(),
            _ => None,
        };
        match &self.body {
            CarriedViewBody::Planes { keys, alive: Some(alive), columns, .. } => {
                let ord = keys.ordinal(key)? as usize;
                if alive.state(ord) != crate::plane::VALUE {
                    return None;
                }
                as_num(columns.get(col)?.cell(ord))
            }
            CarriedViewBody::Merged { prior, seeded, carry, added, keys, alive, columns, gone, .. } => {
                let local_ord = alive
                    .as_ref()
                    .and_then(|a| keys.ordinal(key).map(|o| o as usize).filter(|&o| a.state(o) == crate::plane::VALUE));
                if let Some(ord) = local_ord {
                    let local = columns.get(col).map(|c| c.cell(ord).into_owned()).unwrap_or(Cell::Unrecorded);
                    if !*seeded && matches!(carry, Carry::Add) && added.contains(&(col as u16))
                        && let Some(before) = prior.get(&key).and_then(|row| row.get(col))
                    {
                        return as_num(crate::carry::add(before, &local));
                    }
                    return as_num(local);
                }
                if *seeded {
                    if gone.as_ref().is_some_and(|(gk, gp)| gk.ordinal(key).is_some_and(|o| gp.state(o as usize) == crate::plane::VALUE)) {
                        return None;
                    }
                    return prior.get(&key).and_then(|row| row.get(col)).and_then(|c| as_num(c.clone()));
                }
                if matches!(carry, Carry::Union | Carry::Add) {
                    return prior.get(&key).and_then(|row| row.get(col)).and_then(|c| as_num(c.clone()));
                }
                None
            }
            CarriedViewBody::Table { columns, keys, cells } => {
                let at = keys.iter().position(|&k| k == key)?;
                as_num(cells.get(at * columns + col)?.clone())
            }
            _ => None,
        }
    }

    pub fn visit_row<E>(&self, key: Key, mut f: impl FnMut(&[Cell<'_>]) -> Result<(), E>) -> Result<bool, E> {
        match &self.body {
            CarriedViewBody::Planes { keys, alive: Some(alive), columns, width } => {
                let Some(ordinal) = keys.ordinal(key).map(|o| o as usize) else { return Ok(false) };
                if alive.state(ordinal) != crate::plane::VALUE {
                    return Ok(false);
                }
                let mut buf: Vec<Cell<'_>> = Vec::with_capacity(*width);
                for col in columns {
                    buf.push(col.cell(ordinal));
                }
                buf.resize(*width, Cell::Unrecorded);
                f(&buf)?;
                Ok(true)
            }
            CarriedViewBody::Planes { alive: None, .. } => Ok(false),
            CarriedViewBody::Merged { prior, seeded, carry, added, first, keys, alive, columns, gone, width } => {
                let local_ord = alive
                    .as_ref()
                    .and_then(|a| keys.ordinal(key).map(|o| o as usize).filter(|&o| a.state(o) == crate::plane::VALUE));
                if let Some(ordinal) = local_ord {
                    let mut buf: Vec<Cell<'static>> = Vec::with_capacity(*width);
                    for col in columns {
                        buf.push(col.cell(ordinal).into_owned());
                    }
                    buf.resize(*width, Cell::Unrecorded);
                    merge_local_with_prior(*carry, *seeded, added, *first, prior.get(&key), &mut buf);
                    f(&buf)?;
                    return Ok(true);
                }
                if *seeded {
                    let is_gone = gone
                        .as_ref()
                        .is_some_and(|(gk, gp)| gk.ordinal(key).is_some_and(|o| gp.state(o as usize) == crate::plane::VALUE));
                    if is_gone {
                        return Ok(false);
                    }
                    if let Some(before) = prior.get(&key) {
                        f(before)?;
                        return Ok(true);
                    }
                    return Ok(false);
                }
                if matches!(carry, Carry::Union | Carry::Add)
                    && let Some(before) = prior.get(&key)
                {
                    f(before)?;
                    return Ok(true);
                }
                Ok(false)
            }
            CarriedViewBody::Table { columns, keys, cells } => {
                let Some(at) = keys.iter().position(|&k| k == key) else { return Ok(false) };
                f(&cells[at * columns..(at + 1) * columns])?;
                Ok(true)
            }
            CarriedViewBody::Log => Ok(false),
        }
    }

    pub fn find_row(&self, key: Key) -> Option<Vec<Cell<'_>>> {
        let mut found = None;
        let _ = self.visit_row::<()>(key, |cells| {
            found = Some(cells.iter().map(|cell| cell.clone().into_owned()).collect());
            Ok(())
        });
        found
    }

    pub fn for_each_row<E>(&self, mut f: impl FnMut(Key, &[Cell<'_>]) -> Result<(), E>) -> Result<(), E> {
        match &self.body {
            CarriedViewBody::Planes { keys, alive: Some(alive), columns, width } => {
                let mut buf = Vec::with_capacity(*width);
                for ordinal in 0..alive.len() {
                    if alive.state(ordinal) != crate::plane::VALUE {
                        continue;
                    }
                    let Some(key) = keys.key(ordinal) else { continue };
                    buf.clear();
                    for col in columns {
                        buf.push(col.cell(ordinal));
                    }
                    while buf.len() < *width {
                        buf.push(Cell::Unrecorded);
                    }
                    f(key, &buf)?;
                }
                Ok(())
            }
            CarriedViewBody::Merged { prior, seeded, carry, added, first, keys, alive, columns, gone, width } => {
                if let Some(alive) = alive {
                    if *seeded || matches!(carry, Carry::Union | Carry::None | Carry::Local) {
                        let mut buf = Vec::with_capacity(*width);
                        for ordinal in 0..alive.len() {
                            if alive.state(ordinal) != crate::plane::VALUE {
                                continue;
                            }
                            let Some(key) = keys.key(ordinal) else { continue };
                            buf.clear();
                            for col in columns {
                                buf.push(col.cell(ordinal));
                            }
                            while buf.len() < *width {
                                buf.push(Cell::Unrecorded);
                            }
                            f(key, &buf)?;
                        }
                    } else {
                        let mut buf: Vec<Cell<'static>> = Vec::with_capacity(*width);
                        for ordinal in 0..alive.len() {
                            if alive.state(ordinal) != crate::plane::VALUE {
                                continue;
                            }
                            let Some(key) = keys.key(ordinal) else { continue };
                            buf.clear();
                            for col in columns {
                                buf.push(col.cell(ordinal).into_owned());
                            }
                            buf.resize(*width, Cell::Unrecorded);
                            merge_local_with_prior(*carry, *seeded, added, *first, prior.get(&key), &mut buf);
                            f(key, &buf)?;
                        }
                    }
                }
                if *seeded || matches!(carry, Carry::Union | Carry::Add) {
                    for (&key, before) in prior.iter() {
                        if let Some(alive) = alive
                            && let Some(ord) = keys.ordinal(key)
                            && alive.state(ord as usize) == crate::plane::VALUE
                        {
                            continue;
                        }
                        if *seeded
                            && let Some((gk, gp)) = gone
                            && let Some(ord) = gk.ordinal(key)
                            && gp.state(ord as usize) == crate::plane::VALUE
                        {
                            continue;
                        }
                        f(key, before)?;
                    }
                }
                Ok(())
            }
            CarriedViewBody::Table { columns, keys, cells } => {
                for (at, &key) in keys.iter().enumerate() {
                    f(key, &cells[at * columns..(at + 1) * columns])?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Parallel zero-copy unpack of packed chain rows (`width == 2`: rank u64 + packed bytes)
    /// when the view is either `Planes` or a `Merged` view without field-level merge (`seeded`,
    /// `Union`, `None`, or `Local`). Returns `Ok(None)` when the caller should fall back to
    /// `for_each_row`.
    pub fn par_map_packed_rows<T: Send, E: Send>(
        &self,
        reader: &Reader,
        rank_col: usize,
        bytes_col: usize,
        f: impl Fn(Key, u64, &[u8]) -> Result<T, E> + Sync,
    ) -> Result<Option<Vec<T>>, E> {
        use rayon::prelude::*;
        fn extract<'a>(rank_cell: &Cell<'_>, bytes_cell: &'a Cell<'_>) -> Option<(u64, &'a [u8])> {
            let rank = match rank_cell {
                Cell::Value(Scalar::Int(v)) => *v as u64,
                Cell::Value(Scalar::Uint(v)) => *v,
                _ => return None,
            };
            let bytes = match bytes_cell {
                Cell::Value(Scalar::Bytes(b)) => b.as_ref(),
                _ => return None,
            };
            Some((rank, bytes))
        }
        match &self.body {
            CarriedViewBody::Planes { keys, alive: Some(alive), columns, width } if *width == 2 && columns.len() == 2 => {
                let len = alive.len();
                if len < 4_096 || !reader.inner.threads.spread(len, 4_096) {
                    return Ok(None);
                }
                let rank_plane = &columns[rank_col];
                let bytes_plane = &columns[bytes_col];
                let chunk_size = len.div_ceil(12).max(128);
                let ranges: Vec<Range<usize>> = (0..len).step_by(chunk_size).map(|s| s..(s + chunk_size).min(len)).collect();
                let parts: Vec<Result<Option<Vec<T>>, E>> = reader.inner.threads.run(|| {
                    ranges
                        .into_par_iter()
                        .map(|range| {
                            let mut out = Vec::new();
                            for ordinal in range {
                                if alive.state(ordinal) != crate::plane::VALUE {
                                    continue;
                                }
                                let Some(key) = keys.key(ordinal) else { continue };
                                let rc = rank_plane.cell(ordinal);
                                let bc = bytes_plane.cell(ordinal);
                                let Some((rank, bytes)) = extract(&rc, &bc) else { return Ok(None) };
                                out.push(f(key, rank, bytes)?);
                            }
                            Ok(Some(out))
                        })
                        .collect()
                });
                let mut total = 0usize;
                for part in &parts {
                    match part {
                        Ok(Some(v)) => total += v.len(),
                        Ok(None) => return Ok(None),
                        Err(_) => break,
                    }
                }
                let mut out = Vec::with_capacity(total);
                for part in parts {
                    if let Some(v) = part? {
                        out.extend(v);
                    } else {
                        return Ok(None);
                    }
                }
                Ok(Some(out))
            }
            CarriedViewBody::Merged { prior, seeded, carry, keys, alive, columns, gone, width, .. }
                if *width == 2
                    && (*seeded || matches!(carry, Carry::Union | Carry::None | Carry::Local))
                    && (alive.as_ref().map_or(0, |a| a.len()) + prior.len()) >= 4_096
                    && reader.inner.threads.spread(alive.as_ref().map_or(0, |a| a.len()) + prior.len(), 4_096) =>
            {
                let mut out = Vec::new();
                let alive_has_any = alive.as_ref().is_some_and(|a| !a.is_empty());
                if let Some(alive) = alive
                    && alive_has_any
                    && columns.len() == 2
                {
                    let len = alive.len();
                    let rank_plane = &columns[rank_col];
                    let bytes_plane = &columns[bytes_col];
                    let chunk_size = len.div_ceil(12).max(256);
                    let ranges: Vec<Range<usize>> = (0..len).step_by(chunk_size).map(|s| s..(s + chunk_size).min(len)).collect();
                    let parts: Vec<Result<Option<Vec<T>>, E>> = reader.inner.threads.run(|| {
                        ranges
                            .into_par_iter()
                            .map(|range| {
                                let mut local = Vec::new();
                                for ordinal in range {
                                    if alive.state(ordinal) != crate::plane::VALUE {
                                        continue;
                                    }
                                    let Some(key) = keys.key(ordinal) else { continue };
                                    let rc = rank_plane.cell(ordinal);
                                    let bc = bytes_plane.cell(ordinal);
                                    let Some((rank, bytes)) = extract(&rc, &bc) else { return Ok(None) };
                                    local.push(f(key, rank, bytes)?);
                                }
                                Ok(Some(local))
                            })
                            .collect()
                    });
                    for part in parts {
                        if let Some(v) = part? {
                            out.extend(v);
                        } else {
                            return Ok(None);
                        }
                    }
                }
                if *seeded || matches!(carry, Carry::Union) {
                    let check_gone = *seeded && gone.as_ref().is_some_and(|(_, gp)| !gp.is_empty());
                    let prior_items: Vec<(Key, &[Cell<'static>])> = prior
                        .iter()
                        .filter_map(|(&key, before)| {
                            if alive_has_any
                                && let Some(alive) = alive
                                && let Some(ord) = keys.ordinal(key)
                                && alive.state(ord as usize) == crate::plane::VALUE
                            {
                                return None;
                            }
                            if check_gone
                                && let Some((gk, gp)) = gone
                                && let Some(ord) = gk.ordinal(key)
                                && gp.state(ord as usize) == crate::plane::VALUE
                            {
                                return None;
                            }
                            Some((key, before.as_slice()))
                        })
                        .collect();
                    if !prior_items.is_empty() {
                        let chunk_size = prior_items.len().div_ceil(12).max(128);
                        let parts: Vec<Result<Option<Vec<T>>, E>> = reader.inner.threads.run(|| {
                            prior_items
                                .par_chunks(chunk_size)
                                .map(|chunk| {
                                    let mut local = Vec::with_capacity(chunk.len());
                                    for &(key, before) in chunk {
                                        let (Some(rc), Some(bc)) = (before.get(rank_col), before.get(bytes_col)) else {
                                            return Ok(None);
                                        };
                                        let Some((rank, bytes)) = extract(rc, bc) else { return Ok(None) };
                                        local.push(f(key, rank, bytes)?);
                                    }
                                    Ok(Some(local))
                                })
                                .collect()
                        });
                        out.reserve(prior_items.len());
                        for part in parts {
                            if let Some(v) = part? {
                                out.extend(v);
                            } else {
                                return Ok(None);
                            }
                        }
                    }
                }
                Ok(Some(out))
            }
            CarriedViewBody::Table { columns, keys, cells }
                if *columns == 2
                    && keys.len() >= 4_096
                    && reader.inner.threads.spread(keys.len(), 4_096) =>
            {
                let len = keys.len();
                let chunk_size = len.div_ceil(12).max(256);
                let ranges: Vec<Range<usize>> = (0..len).step_by(chunk_size).map(|s| s..(s + chunk_size).min(len)).collect();
                let parts: Vec<Result<Option<Vec<T>>, E>> = reader.inner.threads.run(|| {
                    ranges
                        .into_par_iter()
                        .map(|range| {
                            let mut local = Vec::with_capacity(range.len());
                            for at in range {
                                let row = &cells[at * 2..(at + 1) * 2];
                                let Some((rank, bytes)) = extract(&row[rank_col], &row[bytes_col]) else {
                                    return Ok(None);
                                };
                                local.push(f(keys[at], rank, bytes)?);
                            }
                            Ok(Some(local))
                        })
                        .collect()
                });
                let mut total = 0usize;
                for part in &parts {
                    match part {
                        Ok(Some(v)) => total += v.len(),
                        Ok(None) => return Ok(None),
                        Err(_) => break,
                    }
                }
                let mut out = Vec::with_capacity(total);
                for part in parts {
                    if let Some(v) = part? {
                        out.extend(v);
                    } else {
                        return Ok(None);
                    }
                }
                Ok(Some(out))
            }
            _ => Ok(None),
        }
    }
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
