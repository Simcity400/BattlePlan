use std::collections::HashMap;
use std::io;

use crate::bits::check;
use crate::cell::{Birth, Cell, ColumnKind, OwnedCell, State, Value, reason_of, reason_slot};
use crate::close::{CloseRule, CloseRules};
use crate::codec::{CHOSEN, Codec};
use crate::directory::{
    AmendEntry, Continued, DirectoryPage, EpochEntry, EpochPart, EpochParts, FactRef, KeyBlockEntry, LogBlockEntry, Revision, Root, RunDir, RunRef, RunStart, Shape,
    TableDelta, TableDir, TableSpec, YearPage, encode_run_list,
};
use crate::envelope::{Extent, SectionKind, footer, root_digest, section};
use crate::epoch::{ChangeRun, encode_epoch, encode_part, encode_snapshot_bytes, encode_snapshot_numbers};
use crate::forms::{FormDecl, SPAN_BEGAN, SPAN_FROM, SPAN_VALUES};
use crate::header::header;
use crate::ids::{Field, FormId, Hour, Key, Ordinal, RunId, StringId, TableId, year_of};
use crate::keys::encode_keys;
use crate::lexicon::LexiconWriter;
use crate::log::{AmendWriter, LogBlockWriter};
use crate::read_at::Sink;
use crate::standing::Standing;

pub mod cycle;
mod resume;

pub const LOG_BLOCK_ROWS: usize = 4_096;

const VALUE: u8 = State::Value as u8;
const ABSENT: u8 = State::Absent as u8;

const UNTOLD: u8 = 0;
const BORN: u8 = 1;
const DIED: u8 = 2;

fn put<S: Sink>(sink: &mut S, codec: Codec, raw: Vec<u8>) -> io::Result<Extent> {
    let raw_length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
    let (codec, stored) = codec.compress(raw);
    let offset = sink.len();
    sink.append(&stored)?;
    Ok(Extent { offset, stored: stored.len() as u32, raw: raw_length, codec, check: check(&stored) })
}

const EMPTY_SLOT: Ordinal = Ordinal::MAX;

#[inline]
fn hash_key(key: Key) -> usize {
    let mut h = (key as u64) ^ ((key >> 64) as u64).wrapping_mul(0x9e3779b97f4a7c15);
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58476d1ce4e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d049bb133111eb);
    (h ^ (h >> 31)) as usize
}

#[derive(Debug, Default)]
struct OrdinalMap {
    slots: Vec<Ordinal>,
}

impl OrdinalMap {
    fn get(&self, keys: &[Key], key: Key) -> Option<Ordinal> {
        let len = self.slots.len();
        if len == 0 {
            return None;
        }
        let mask = len - 1;
        let mut at = hash_key(key) & mask;
        loop {
            let entry = self.slots[at];
            if entry == EMPTY_SLOT {
                return None;
            }
            if keys[entry as usize] == key {
                return Some(entry);
            }
            at = (at + 1) & mask;
        }
    }

    fn insert(&mut self, keys: &[Key], key: Key, ordinal: Ordinal) {
        if self.slots.is_empty() || keys.len() * 10 >= self.slots.len() * 7 {
            self.grow(keys);
            return;
        }
        let mask = self.slots.len() - 1;
        let mut at = hash_key(key) & mask;
        while self.slots[at] != EMPTY_SLOT {
            at = (at + 1) & mask;
        }
        self.slots[at] = ordinal;
    }

    fn grow(&mut self, keys: &[Key]) {
        let needed = (keys.len().saturating_mul(2)).next_power_of_two().max(16);
        self.slots.clear();
        self.slots.resize(needed, EMPTY_SLOT);
        let mask = needed - 1;
        for (ordinal, &key) in keys.iter().enumerate() {
            let mut at = hash_key(key) & mask;
            while self.slots[at] != EMPTY_SLOT {
                at = (at + 1) & mask;
            }
            self.slots[at] = ordinal as Ordinal;
        }
    }
}

#[derive(Debug)]
enum NarrowNumbers {
    Zero(usize),
    I8(Vec<i8>),
    I16(Vec<i16>),
    I32(Vec<i32>),
    I64(Vec<i64>),
}

impl NarrowNumbers {
    fn resize(&mut self, len: usize) {
        match self {
            NarrowNumbers::Zero(n) => *n = len,
            NarrowNumbers::I8(v) => v.resize(len, 0),
            NarrowNumbers::I16(v) => v.resize(len, 0),
            NarrowNumbers::I32(v) => v.resize(len, 0),
            NarrowNumbers::I64(v) => v.resize(len, 0),
        }
    }

    #[inline]
    fn get(&self, at: usize) -> i64 {
        match self {
            NarrowNumbers::Zero(_) => 0,
            NarrowNumbers::I8(v) => i64::from(v[at]),
            NarrowNumbers::I16(v) => i64::from(v[at]),
            NarrowNumbers::I32(v) => i64::from(v[at]),
            NarrowNumbers::I64(v) => v[at],
        }
    }

    fn set(&mut self, at: usize, value: i64) {
        match self {
            NarrowNumbers::Zero(n) => {
                if value == 0 {
                    return;
                }
                let len = *n;
                if let Ok(v8) = i8::try_from(value) {
                    let mut v = vec![0i8; len];
                    v[at] = v8;
                    *self = NarrowNumbers::I8(v);
                } else if let Ok(v16) = i16::try_from(value) {
                    let mut v = vec![0i16; len];
                    v[at] = v16;
                    *self = NarrowNumbers::I16(v);
                } else if let Ok(v32) = i32::try_from(value) {
                    let mut v = vec![0i32; len];
                    v[at] = v32;
                    *self = NarrowNumbers::I32(v);
                } else {
                    let mut v = vec![0i64; len];
                    v[at] = value;
                    *self = NarrowNumbers::I64(v);
                }
            }
            NarrowNumbers::I8(v) => {
                if let Ok(v8) = i8::try_from(value) {
                    v[at] = v8;
                } else if let Ok(v16) = i16::try_from(value) {
                    let mut next: Vec<i16> = v.iter().map(|&x| i16::from(x)).collect();
                    next[at] = v16;
                    *self = NarrowNumbers::I16(next);
                } else if let Ok(v32) = i32::try_from(value) {
                    let mut next: Vec<i32> = v.iter().map(|&x| i32::from(x)).collect();
                    next[at] = v32;
                    *self = NarrowNumbers::I32(next);
                } else {
                    let mut next: Vec<i64> = v.iter().map(|&x| i64::from(x)).collect();
                    next[at] = value;
                    *self = NarrowNumbers::I64(next);
                }
            }
            NarrowNumbers::I16(v) => {
                if let Ok(v16) = i16::try_from(value) {
                    v[at] = v16;
                } else if let Ok(v32) = i32::try_from(value) {
                    let mut next: Vec<i32> = v.iter().map(|&x| i32::from(x)).collect();
                    next[at] = v32;
                    *self = NarrowNumbers::I32(next);
                } else {
                    let mut next: Vec<i64> = v.iter().map(|&x| i64::from(x)).collect();
                    next[at] = value;
                    *self = NarrowNumbers::I64(next);
                }
            }
            NarrowNumbers::I32(v) => {
                if let Ok(v32) = i32::try_from(value) {
                    v[at] = v32;
                } else {
                    let mut next: Vec<i64> = v.iter().map(|&x| i64::from(x)).collect();
                    next[at] = value;
                    *self = NarrowNumbers::I64(next);
                }
            }
            NarrowNumbers::I64(v) => {
                v[at] = value;
            }
        }
    }
}

#[derive(Debug, Default)]
struct BytesArena {
    spans: Vec<(u32, u32)>,
    heap: Vec<u8>,
    dead: usize,
    missing: HashMap<Ordinal, StringId>,
}

impl BytesArena {
    fn get(&self, at: usize) -> &[u8] {
        let (offset, len) = self.spans[at];
        if len == 0 {
            return &[];
        }
        let start = offset as usize;
        &self.heap[start..start + len as usize]
    }

    fn set(&mut self, states: &[u8], at: usize, value: &[u8]) -> (u64, u64) {
        let (old_off, old_len) = self.spans[at];
        if old_len > 0 {
            if value.len() <= old_len as usize {
                let start = old_off as usize;
                self.heap[start..start + value.len()].copy_from_slice(value);
                self.spans[at] = (old_off, value.len() as u32);
                self.dead += old_len as usize - value.len();
                return (u64::from(old_len), value.len() as u64);
            }
            self.dead += old_len as usize;
        }
        if value.is_empty() {
            self.spans[at] = (0, 0);
            return (u64::from(old_len), 0);
        }
        if self.heap.len().saturating_add(value.len()) > u32::MAX as usize || (self.dead > 65_536 && self.dead * 3 > self.heap.len()) {
            self.spans[at] = (0, 0);
            self.compact(states);
        }
        let offset = u32::try_from(self.heap.len()).expect("column bytes arena under 4 GiB");
        self.heap.extend_from_slice(value);
        self.spans[at] = (offset, u32::try_from(value.len()).expect("cell bytes under 4 GiB"));
        (u64::from(old_len), value.len() as u64)
    }

    fn clear(&mut self, states: &[u8], at: usize) -> u64 {
        let (_, old_len) = self.spans[at];
        if old_len > 0 {
            self.dead += old_len as usize;
            self.spans[at] = (0, 0);
            if self.dead > 65_536 && self.dead * 3 > self.heap.len() {
                self.compact(states);
            }
        }
        u64::from(old_len)
    }

    fn compact(&mut self, states: &[u8]) {
        let live_bytes = self.heap.len().saturating_sub(self.dead);
        let mut next = Vec::with_capacity(live_bytes);
        for (at, span) in self.spans.iter_mut().enumerate() {
            if states.get(at).copied() == Some(VALUE) && span.1 > 0 {
                let start = span.0 as usize;
                let new_off = next.len() as u32;
                next.extend_from_slice(&self.heap[start..start + span.1 as usize]);
                span.0 = new_off;
            } else {
                *span = (0, 0);
            }
        }
        self.heap = next;
        self.dead = 0;
    }
}

#[derive(Debug)]
enum ColumnValues {
    Number(NarrowNumbers),
    Bytes(BytesArena),
}

fn cell_at<'a>(values: &'a ColumnValues, states: &[u8], ordinal: Ordinal) -> Cell<'a> {
    let at = ordinal as usize;
    match states.get(at).map(|&state| State::from_bits(state)) {
        None | Some(State::Absent) => Cell::Absent,
        Some(State::Value) => match values {
            ColumnValues::Number(numbers) => Cell::Value(Value::Number(numbers.get(at))),
            ColumnValues::Bytes(arena) => Cell::Value(Value::Bytes(arena.get(at))),
        },
        Some(State::Missing) => match values {
            ColumnValues::Number(numbers) => Cell::Missing(reason_of(numbers.get(at))),
            ColumnValues::Bytes(arena) => Cell::Missing(arena.missing.get(&ordinal).copied().unwrap_or(StringId(0))),
        },
        Some(State::Unrecorded) => Cell::Unrecorded,
    }
}

#[derive(Debug)]
struct OpenEpoch {
    first: Hour,
    keys: usize,
    snapshot: Option<Vec<u8>>,
    run: ChangeRun,
    written: Hour,
    committed: u32,
    applied: u64,
}

#[derive(Clone, Copy, Debug)]
enum PendingValue {
    Number(i64),
    Bytes(u32, u32),
    Missing(StringId),
    Unrecorded,
    Absent,
}

impl PendingValue {
    #[inline]
    fn as_cell<'a>(self, bytes: &'a [u8]) -> Cell<'a> {
        match self {
            PendingValue::Number(v) => Cell::Value(Value::Number(v)),
            PendingValue::Bytes(off, len) => Cell::Value(Value::Bytes(&bytes[off as usize..(off + len) as usize])),
            PendingValue::Missing(r) => Cell::Missing(r),
            PendingValue::Unrecorded => Cell::Unrecorded,
            PendingValue::Absent => Cell::Absent,
        }
    }
}

const KEPT_PENDING_CELLS: usize = 64;
const KEPT_PENDING_BYTES: usize = 4096;
const SNAPSHOT_FLUSH_BYTES: usize = 256 << 10;
const PART_FLUSH_BYTES: usize = 2 * SNAPSHOT_FLUSH_BYTES;

#[derive(Debug)]
struct ColumnWriter {
    kind: ColumnKind,
    rule: CloseRule,
    states: Vec<u8>,
    data: ColumnValues,
    values: u64,
    pending: Vec<(Ordinal, PendingValue)>,
    pending_bytes: Vec<u8>,
    pending_max: Ordinal,
    pending_sorted: bool,
    open: Option<OpenEpoch>,
    held: u64,
}

enum Piece {
    Head { first: Hour, through: Hour, keys: u32, changes: u32, closed: bool, raw: Vec<u8> },
    Part { first: Hour, after: Hour, through: Hour, changes: u32, closed: bool, raw: Option<Vec<u8>> },
}

impl ColumnWriter {
    fn new(kind: ColumnKind, rule: CloseRule) -> ColumnWriter {
        let data = match kind {
            ColumnKind::Number => ColumnValues::Number(NarrowNumbers::Zero(0)),
            ColumnKind::Bytes => ColumnValues::Bytes(BytesArena::default()),
        };
        ColumnWriter { kind, rule, states: Vec::new(), data, values: 0, pending: Vec::new(), pending_bytes: Vec::new(), pending_max: 0, pending_sorted: true, open: None, held: 0 }
    }

    fn current(&self, ordinal: Ordinal) -> Cell<'_> {
        cell_at(&self.data, &self.states, ordinal)
    }

    #[inline]
    fn stage_cell(&mut self, cell: Cell<'_>) -> PendingValue {
        match cell {
            Cell::Value(Value::Number(v)) => PendingValue::Number(v),
            Cell::Value(Value::Bytes(src)) => {
                let off = u32::try_from(self.pending_bytes.len()).expect("pending bytes fit u32");
                let len = u32::try_from(src.len()).expect("cell bytes fit u32");
                self.pending_bytes.extend_from_slice(src);
                PendingValue::Bytes(off, len)
            }
            Cell::Missing(r) => PendingValue::Missing(r),
            Cell::Unrecorded => PendingValue::Unrecorded,
            Cell::Absent => PendingValue::Absent,
        }
    }

    fn set(&mut self, ordinal: Ordinal, cell: Cell<'_>) -> bool {
        let cell = crate::cell::fit(self.kind, cell);
        let fits = match cell {
            Cell::Value(Value::Number(_)) => self.kind == ColumnKind::Number,
            Cell::Value(Value::Bytes(_)) => self.kind == ColumnKind::Bytes,
            Cell::Missing(_) | Cell::Unrecorded | Cell::Absent => true,
        };
        assert!(fits, "a {:?} value written to a {:?} column", cell, self.kind);
        if self.pending.is_empty() {
            if cell == self.current(ordinal) {
                return false;
            }
            let staged = self.stage_cell(cell);
            self.pending.push((ordinal, staged));
            self.pending_max = ordinal;
            self.pending_sorted = true;
            return true;
        }
        if let Some(last) = self.pending.last_mut()
            && last.0 == ordinal
        {
            if let PendingValue::Bytes(off, len) = last.1
                && (off + len) as usize == self.pending_bytes.len()
            {
                self.pending_bytes.truncate(off as usize);
            }
            let staged = self.stage_cell(cell);
            self.pending.last_mut().expect("non-empty pending").1 = staged;
            return true;
        }
        if ordinal > self.pending_max {
            if cell == self.current(ordinal) {
                return false;
            }
            let staged = self.stage_cell(cell);
            self.pending.push((ordinal, staged));
            self.pending_max = ordinal;
            return true;
        }
        self.pending_sorted = false;
        let staged = self.stage_cell(cell);
        self.pending.push((ordinal, staged));
        true
    }

    fn grow(&mut self, keys: usize) {
        if self.states.len() < keys {
            self.states.resize(keys, ABSENT);
            match &mut self.data {
                ColumnValues::Number(numbers) => numbers.resize(keys),
                ColumnValues::Bytes(arena) => arena.spans.resize(keys, (0, 0)),
            }
        }
    }

    fn store(&mut self, ordinal: Ordinal, cell: Cell<'_>) {
        let at = ordinal as usize;
        self.grow(at + 1);
        let was = self.states[at] == VALUE;
        let state = match (&mut self.data, cell) {
            (ColumnValues::Number(numbers), Cell::Value(Value::Number(value))) => {
                numbers.set(at, value);
                VALUE
            }
            (ColumnValues::Number(numbers), Cell::Missing(reason)) => {
                numbers.set(at, reason_slot(reason));
                State::Missing as u8
            }
            (ColumnValues::Number(numbers), Cell::Unrecorded) => {
                numbers.set(at, 0);
                State::Unrecorded as u8
            }
            (ColumnValues::Number(numbers), Cell::Absent) => {
                numbers.set(at, 0);
                ABSENT
            }
            (ColumnValues::Bytes(arena), Cell::Value(Value::Bytes(value))) => {
                let (old_len, new_len) = arena.set(&self.states, at, value);
                self.held = self.held.saturating_sub(old_len) + new_len;
                arena.missing.remove(&ordinal);
                VALUE
            }
            (ColumnValues::Bytes(arena), Cell::Missing(reason)) => {
                let old_len = arena.clear(&self.states, at);
                self.held = self.held.saturating_sub(old_len);
                arena.missing.insert(ordinal, reason);
                State::Missing as u8
            }
            (ColumnValues::Bytes(arena), Cell::Unrecorded) => {
                let old_len = arena.clear(&self.states, at);
                self.held = self.held.saturating_sub(old_len);
                arena.missing.remove(&ordinal);
                State::Unrecorded as u8
            }
            (ColumnValues::Bytes(arena), Cell::Absent) => {
                let old_len = arena.clear(&self.states, at);
                self.held = self.held.saturating_sub(old_len);
                arena.missing.remove(&ordinal);
                ABSENT
            }
            _ => unreachable!("cell kind matches column kind"),
        };
        self.states[at] = state;
        match (was, state == VALUE) {
            (false, true) => self.values += 1,
            (true, false) => self.values -= 1,
            _ => {}
        }
    }

    fn apply(&mut self, hour: Hour, keys: usize) {
        self.grow(keys);
        if self.pending.is_empty() {
            return;
        }
        let sorted = self.pending_sorted;
        self.pending_max = 0;
        self.pending_sorted = true;
        let mut pending = std::mem::take(&mut self.pending);
        let mut pending_bytes = std::mem::take(&mut self.pending_bytes);
        if !sorted && pending.len() > 1 {
            pending.sort_by_key(|&(ordinal, _)| ordinal);
        }
        let mut at = 0;
        while at < pending.len() {
            let mut end = at + 1;
            while end < pending.len() && pending[end].0 == pending[at].0 {
                end += 1;
            }
            let (ordinal, val) = pending[end - 1];
            let cell = val.as_cell(&pending_bytes);
            let prior = cell_at(&self.data, &self.states, ordinal);
            if prior != cell {
                if let Some(open) = &mut self.open {
                    open.run.push(hour, ordinal, cell, prior);
                    open.applied += CloseRule::cost_of(cell);
                }
                self.store(ordinal, cell);
            }
            at = end;
        }
        pending.clear();
        pending_bytes.clear();
        if pending.capacity() < KEPT_PENDING_CELLS {
            self.pending = pending;
        }
        if pending_bytes.capacity() < KEPT_PENDING_BYTES {
            self.pending_bytes = pending_bytes;
        }
    }

    fn next_settle_hour(&self, live: u64) -> Hour {
        let Some(open) = self.open.as_ref() else {
            return Hour::MIN;
        };
        let held = match self.kind {
            ColumnKind::Number => live.saturating_mul(CloseRule::NUMBER_BYTES),
            ColumnKind::Bytes => self.held,
        };
        let floor = self.rule.floor.max(1);
        let floor_hour = open.first.saturating_add(floor - 1).max(open.first.saturating_add(1));
        if open.applied >= u64::from(self.rule.r) * CloseRule::held_for(held).max(1) {
            floor_hour
        } else {
            let ceiling = self.rule.ceiling.min(crate::ids::HOURS_A_YEAR).max(floor);
            open.first.saturating_add(ceiling - 1).max(floor_hour)
        }
    }

    fn open_at(&mut self, hour: Hour, keys: usize) {
        self.grow(keys);
        let snapshot = match &self.data {
            ColumnValues::Number(numbers) => encode_snapshot_numbers(&self.states, |at| numbers.get(at)),
            ColumnValues::Bytes(arena) => encode_snapshot_bytes(&self.states, &arena.spans, &arena.heap, &arena.missing),
        };
        self.open = Some(OpenEpoch { first: hour, keys: self.states.len(), snapshot: Some(snapshot), run: ChangeRun::new(hour), written: hour, committed: 0, applied: 0 });
    }

    fn settle(&mut self, hour: Hour, live: u64, keys: usize) -> Option<Piece> {
        let Some(open) = self.open.as_ref() else {
            self.open_at(hour, keys);
            return None;
        };
        let held = match self.kind {
            ColumnKind::Number => live.saturating_mul(CloseRule::NUMBER_BYTES),
            ColumnKind::Bytes => self.held,
        };
        if !(open.first < hour && self.rule.closes(open.first, hour, open.applied, CloseRule::held_for(held))) {
            return None;
        }
        let closed = self.close(hour);
        self.open_at(hour, keys);
        closed
    }

    fn close(&mut self, last: Hour) -> Option<Piece> {
        let mut open = self.open.take()?;
        Some(self.piece(&mut open, last, true))
    }

    fn commit(&mut self, through: Hour) -> Option<Piece> {
        let mut open = self.open.take()?;
        let piece = (open.snapshot.is_some() || !open.run.is_empty()).then(|| self.piece(&mut open, through, false));
        self.open = Some(open);
        piece
    }

    fn maybe_flush_part(&mut self, hour: Hour) -> Option<Piece> {
        let open = self.open.as_ref()?;
        let snap_bytes = open.snapshot.as_ref().map_or(0, Vec::capacity);
        let run_bytes = open.run.buffered_bytes();
        if snap_bytes >= SNAPSHOT_FLUSH_BYTES || (snap_bytes + run_bytes >= PART_FLUSH_BYTES && (snap_bytes > 0 || !open.run.is_empty())) {
            self.commit(hour)
        } else {
            None
        }
    }

    fn piece(&self, open: &mut OpenEpoch, through: Hour, closed: bool) -> Piece {
        let changes = open.run.len() as u32;
        let piece = match open.snapshot.take() {
            Some(snapshot) => Piece::Head {
                first: open.first,
                through,
                keys: open.keys as u32,
                changes,
                closed,
                raw: encode_epoch(self.kind, open.first, through, open.keys, &snapshot, &open.run),
            },
            None => Piece::Part {
                first: open.first,
                after: open.written,
                through,
                changes,
                closed,
                raw: (changes > 0).then(|| encode_part(self.kind, open.written, through, &open.run)),
            },
        };
        open.committed += changes;
        open.written = through;
        open.run = ChangeRun::new(through);
        piece
    }

    fn open_first(&self) -> Option<Hour> {
        self.open.as_ref().map(|open| open.first)
    }
}

enum Pending {
    Epoch { table: u32, column: u32, piece: Piece },
    Keys { table: u32, first: Ordinal, count: u32, raw: Vec<u8> },
    Rows { table: u32, first_row: u64, rows: u32, first: Hour, last: Hour, raw: Vec<u8> },
    Amend { table: u32, first: Hour, last: Hour, low: u64, high: u64, count: u32, raw: Vec<u8> },
    Lexicon { raw: Vec<u8> },
}

#[derive(Debug)]
pub struct StateTable {
    index: u32,
    spec: TableSpec,
    keys: Vec<Key>,
    ordinals: OrdinalMap,
    flushed: u32,
    columns: Vec<ColumnWriter>,
    value_columns: Vec<Option<usize>>,
    read: Option<usize>,
    slot: Option<usize>,
    standing: Option<Standing>,
    next_standing: Option<Standing>,
    standings: Vec<(Hour, Standing)>,
    seen: Vec<u32>,
    stamp: u32,
    births: Vec<Ordinal>,
    fate: Vec<u8>,
    fated: Vec<Ordinal>,
    first: Option<Hour>,
    dirty: bool,
    keys_grown: bool,
    live_shrank: bool,
    col_dirty: Vec<bool>,
    dirty_cols: Vec<usize>,
    col_next_settle: Vec<Hour>,
    next_settle: Hour,
    flush_parts: bool,
}

impl StateTable {
    fn new(index: u32, spec: TableSpec, rules: &CloseRules, flush_parts: bool) -> StateTable {
        let columns: Vec<ColumnWriter> = spec.columns.iter().map(|column| ColumnWriter::new(column.kind, rules.of(column.class))).collect();
        let col_count = columns.len();
        let read = spec.column(Field::Read);
        let slot = spec.column(Field::Slot);
        let max_field = spec.columns.iter().filter_map(|c| match c.field { Field::Value(f) => Some(usize::from(f)), _ => None }).max();
        let mut value_columns = vec![None; max_field.map_or(0, |m| m + 1)];
        for (at, column) in spec.columns.iter().enumerate() {
            if let Field::Value(field) = column.field {
                value_columns[usize::from(field)] = Some(at);
            }
        }
        StateTable {
            index,
            spec,
            keys: Vec::new(),
            ordinals: OrdinalMap::default(),
            flushed: 0,
            columns,
            value_columns,
            read,
            slot,
            standing: None,
            next_standing: None,
            standings: Vec::new(),
            seen: Vec::new(),
            stamp: 0,
            births: Vec::new(),
            fate: Vec::new(),
            fated: Vec::new(),
            first: None,
            dirty: true,
            keys_grown: true,
            live_shrank: false,
            col_dirty: vec![false; col_count],
            dirty_cols: Vec::with_capacity(col_count),
            col_next_settle: vec![Hour::MIN; col_count],
            next_settle: Hour::MIN,
            flush_parts,
        }
    }

    #[inline]
    fn mark_col_dirty(&mut self, column: usize) {
        self.dirty = true;
        if !self.col_dirty[column] {
            self.col_dirty[column] = true;
            self.dirty_cols.push(column);
        }
    }

    fn mark(&mut self, ordinal: Ordinal, fate: u8) {
        let at = ordinal as usize;
        if self.fate.len() <= at {
            self.fate.resize(at + 1, UNTOLD);
        }
        if self.fate[at] == UNTOLD {
            self.fated.push(ordinal);
        }
        self.fate[at] = fate;
    }

    pub fn spec(&self) -> &TableSpec {
        &self.spec
    }

    pub fn index(&self) -> u32 {
        self.index
    }

    pub fn ordinal(&self, key: Key) -> Option<Ordinal> {
        self.ordinals.get(&self.keys, key)
    }

    pub fn key(&self, ordinal: Ordinal) -> Option<Key> {
        self.keys.get(ordinal as usize).copied()
    }

    pub fn keys(&self) -> usize {
        self.keys.len()
    }

    pub fn live(&self) -> u64 {
        self.columns[0].values
    }

    pub fn is_alive(&self, ordinal: Ordinal) -> bool {
        match self.fate.get(ordinal as usize).copied().unwrap_or(UNTOLD) {
            BORN => true,
            DIED => false,
            _ => self.was_alive(ordinal),
        }
    }

    pub fn was_alive(&self, ordinal: Ordinal) -> bool {
        self.columns[0].states.get(ordinal as usize) == Some(&VALUE)
    }

    pub fn current(&self, ordinal: Ordinal, field: u16) -> Option<Cell<'_>> {
        let column = self.value_columns.get(usize::from(field)).copied().flatten()?;
        Some(self.columns[column].current(ordinal))
    }

    pub fn assign(&mut self, keys: &[Key]) {
        if !keys.is_empty() {
            self.dirty = true;
        }
        for &key in keys {
            self.ordinal_of(key);
        }
    }

    fn ordinal_of(&mut self, key: Key) -> Ordinal {
        if let Some(ordinal) = self.ordinals.get(&self.keys, key) {
            return ordinal;
        }
        let ordinal = Ordinal::try_from(self.keys.len()).expect("fewer than 2^32 keys in one table of one run");
        self.keys.push(key);
        self.ordinals.insert(&self.keys, key, ordinal);
        self.dirty = true;
        self.keys_grown = true;
        ordinal
    }

    pub fn born(&mut self, key: Key) -> Ordinal {
        let ordinal = self.ordinal_of(key);
        if self.is_alive(ordinal) {
            return ordinal;
        }
        self.dirty = true;
        self.mark(ordinal, BORN);
        self.births.push(ordinal);
        for at in 1..self.columns.len() {
            let cell = match self.spec.columns[at].field {
                Field::Read => Cell::number(0),
                _ => Cell::Unrecorded,
            };
            if self.columns[at].set(ordinal, cell) {
                self.mark_col_dirty(at);
            }
        }
        ordinal
    }

    pub fn born_for_fill(&mut self, key: Key) -> Ordinal {
        let ordinal = self.ordinal_of(key);
        if self.is_alive(ordinal) {
            return ordinal;
        }
        self.dirty = true;
        self.mark(ordinal, BORN);
        self.births.push(ordinal);
        if let Some(read_col) = self.read
            && self.columns[read_col].set(ordinal, Cell::number(0))
        {
            self.mark_col_dirty(read_col);
        }
        ordinal
    }

    pub fn died(&mut self, ordinal: Ordinal) {
        self.dirty = true;
        self.live_shrank = true;
        self.mark(ordinal, DIED);
        let at_idx = ordinal as usize;
        for at in 0..self.columns.len() {
            let col = &mut self.columns[at];
            if col.pending.is_empty() && col.states.get(at_idx).copied().unwrap_or(ABSENT) == ABSENT {
                continue;
            }
            if col.set(ordinal, Cell::Absent) {
                self.mark_col_dirty(at);
            }
        }
    }

    pub fn set(&mut self, ordinal: Ordinal, field: u16, cell: Cell<'_>) {
        let column = self
            .value_columns
            .get(usize::from(field))
            .copied()
            .flatten()
            .unwrap_or_else(|| panic!("field {field} is not declared for {:?}", self.spec.table));
        if self.columns[column].set(ordinal, cell) {
            self.mark_col_dirty(column);
        }
    }

    pub fn read(&mut self, ordinal: Ordinal, read: bool) {
        let column = self.read.unwrap_or_else(|| panic!("{:?} is not declared truncatable", self.spec.table));
        if self.columns[column].set(ordinal, Cell::number(i64::from(read))) {
            self.mark_col_dirty(column);
        }
    }

    pub fn slot(&mut self, ordinal: Ordinal, slot: u32) {
        let column = self.slot.unwrap_or_else(|| panic!("{:?} is not declared with a row slot", self.spec.table));
        if self.columns[column].set(ordinal, Cell::number(i64::from(slot))) {
            self.mark_col_dirty(column);
        }
    }

    pub fn standing(&mut self, standing: Standing) {
        self.dirty = true;
        self.next_standing = Some(standing);
    }

    pub fn hour_rows<'c>(&mut self, rows: impl IntoIterator<Item = (Key, &'c [Cell<'c>])>) {
        self.stamp = self.stamp.wrapping_add(1).max(1);
        let stamp = self.stamp;
        for (key, cells) in rows {
            let ordinal = self.born(key);
            if self.seen.len() <= ordinal as usize {
                self.seen.resize(ordinal as usize + 1, 0);
            }
            self.seen[ordinal as usize] = stamp;
            for (field, cell) in cells.iter().enumerate() {
                self.set(ordinal, field as u16, *cell);
            }
        }
        for ordinal in 0..self.keys.len() as Ordinal {
            if self.is_alive(ordinal) && self.seen.get(ordinal as usize) != Some(&stamp) {
                self.died(ordinal);
            }
        }
    }

    pub fn spans<'c>(&mut self, hour: Hour, open: impl IntoIterator<Item = (Key, &'c [Cell<'c>], bool)>) {
        self.stamp = self.stamp.wrapping_add(1).max(1);
        let stamp = self.stamp;
        for (key, values, began) in open {
            let held = self.ordinal(key).filter(|&ordinal| self.is_alive(ordinal));
            let same = held.is_some_and(|ordinal| {
                values.iter().enumerate().all(|(at, value)| self.current(ordinal, SPAN_VALUES + at as u16) == Some(*value))
            });
            let ordinal = match held {
                Some(ordinal) if same && !began => ordinal,
                _ => {
                    let ordinal = self.born(key);
                    self.set(ordinal, SPAN_FROM, Cell::number(i64::from(hour)));
                    self.set(ordinal, SPAN_BEGAN, Cell::number(i64::from(began)));
                    for (at, value) in values.iter().enumerate() {
                        self.set(ordinal, SPAN_VALUES + at as u16, *value);
                    }
                    ordinal
                }
            };
            if self.seen.len() <= ordinal as usize {
                self.seen.resize(ordinal as usize + 1, 0);
            }
            self.seen[ordinal as usize] = stamp;
        }
        for ordinal in 0..self.keys.len() as Ordinal {
            if self.is_alive(ordinal) && self.seen.get(ordinal as usize) != Some(&stamp) {
                self.died(ordinal);
            }
        }
    }

    fn end_hour(&mut self, hour: Hour, run_first: Hour, out: &mut Vec<Pending>) {
        if !self.dirty && hour < self.next_settle {
            return;
        }
        self.dirty = false;
        let first = *self.first.get_or_insert(hour);
        if let Some(standing) = self.next_standing.take()
            && self.standing != Some(standing)
        {
            self.standing = Some(standing);
            self.standings.push((hour, standing));
        }
        let birth = if hour == first { Birth::BeforeStretch } else { Birth::At(hour) };
        let mut births = std::mem::take(&mut self.births);
        for ordinal in births.drain(..) {
            if self.fate.get(ordinal as usize) == Some(&BORN)
                && self.columns[0].set(ordinal, Cell::number(birth.alive_value(run_first)))
            {
                self.mark_col_dirty(0);
            }
        }
        self.births = births;
        let mut fated = std::mem::take(&mut self.fated);
        for ordinal in fated.drain(..) {
            self.fate[ordinal as usize] = UNTOLD;
        }
        self.fated = fated;
        let keys = self.keys.len();
        self.keys_grown = false;
        let live_shrank = std::mem::take(&mut self.live_shrank);
        let sweep_all = live_shrank || hour >= self.next_settle;
        if !sweep_all {
            if self.dirty_cols.is_empty() {
                return;
            }
            let live = self.live();
            for col in self.dirty_cols.drain(..) {
                self.col_dirty[col] = false;
                self.columns[col].apply(hour, keys);
                if let Some(piece) = self.columns[col].settle(hour, live, keys) {
                    out.push(Pending::Epoch { table: self.index, column: col as u32, piece });
                }
                if self.flush_parts
                    && let Some(piece) = self.columns[col].maybe_flush_part(hour)
                {
                    out.push(Pending::Epoch { table: self.index, column: col as u32, piece });
                }
                let col_next = self.columns[col].next_settle_hour(live);
                self.col_next_settle[col] = col_next;
                self.next_settle = self.next_settle.min(col_next);
            }
            return;
        }
        for &col in &self.dirty_cols {
            self.columns[col].apply(hour, keys);
        }
        let live = self.live();
        let mut next_settle = Hour::MAX;
        for (at, column) in self.columns.iter_mut().enumerate() {
            if std::mem::take(&mut self.col_dirty[at])
                || hour >= self.col_next_settle[at]
                || (live_shrank
                    && column.kind == ColumnKind::Number
                    && column.open.as_ref().is_none_or(|o| o.applied != 0))
            {
                if let Some(piece) = column.settle(hour, live, keys) {
                    out.push(Pending::Epoch { table: self.index, column: at as u32, piece });
                }
                if self.flush_parts
                    && let Some(piece) = column.maybe_flush_part(hour)
                {
                    out.push(Pending::Epoch { table: self.index, column: at as u32, piece });
                }
                let col_next = column.next_settle_hour(live);
                self.col_next_settle[at] = col_next;
            }
            next_settle = next_settle.min(self.col_next_settle[at]);
        }
        self.dirty_cols.clear();
        self.next_settle = next_settle;
    }

    fn close_all(&mut self, last: Hour, out: &mut Vec<Pending>) {
        for (at, column) in self.columns.iter_mut().enumerate() {
            if let Some(piece) = column.close(last) {
                out.push(Pending::Epoch { table: self.index, column: at as u32, piece });
            }
        }
    }

    fn commit_all(&mut self, through: Hour, out: &mut Vec<Pending>) {
        for (at, column) in self.columns.iter_mut().enumerate() {
            if let Some(piece) = column.commit(through) {
                out.push(Pending::Epoch { table: self.index, column: at as u32, piece });
            }
        }
    }

    fn flush(&mut self, out: &mut Vec<Pending>) {
        let count = self.keys.len() as u32 - self.flushed;
        if count > 0 {
            let first = self.flushed;
            out.push(Pending::Keys { table: self.index, first, count, raw: encode_keys(first, &self.keys[first as usize..]) });
            self.flushed = self.keys.len() as u32;
        }
    }

}

#[derive(Debug)]
pub struct LogTable {
    index: u32,
    spec: TableSpec,
    kinds: Vec<ColumnKind>,
    rows: u64,
    block: LogBlockWriter,
    amend: AmendWriter,
    births: Vec<(Key, Vec<OwnedCell>)>,
    amends: Vec<(u64, u16, OwnedCell)>,
    standing: Option<Standing>,
    next_standing: Option<Standing>,
    standings: Vec<(Hour, Standing)>,
    dirty: bool,
}

impl LogTable {
    fn new(index: u32, spec: TableSpec) -> LogTable {
        let kinds: Vec<ColumnKind> = spec.columns.iter().map(|column| column.kind).collect();
        LogTable {
            index,
            block: LogBlockWriter::new(0, kinds.clone()),
            kinds,
            spec,
            rows: 0,
            amend: AmendWriter::default(),
            births: Vec::new(),
            amends: Vec::new(),
            standing: None,
            next_standing: None,
            standings: Vec::new(),
            dirty: false,
        }
    }

    pub fn spec(&self) -> &TableSpec {
        &self.spec
    }

    pub fn rows(&self) -> u64 {
        self.rows
    }

    pub fn born(&mut self, key: Key, cells: &[Cell<'_>]) -> u64 {
        let row = self.rows;
        self.rows += 1;
        let cells = (0..self.kinds.len()).map(|field| cells.get(field).map_or(OwnedCell::Unrecorded, |&cell| crate::cell::fit(self.kinds[field], cell).owned())).collect();
        self.births.push((key, cells));
        self.dirty = true;
        row
    }

    pub fn amend(&mut self, row: u64, field: u16, cell: Cell<'_>) {
        assert!(row < self.rows, "an amendment of row {row}, which was never born");
        assert!((field as usize) < self.kinds.len(), "an amendment of field {field}, which is not declared");
        self.amends.push((row, field, crate::cell::fit(self.kinds[field as usize], cell).owned()));
        self.dirty = true;
    }

    pub fn standing(&mut self, standing: Standing) {
        self.next_standing = Some(standing);
        self.dirty = true;
    }

    fn end_hour(&mut self, hour: Hour, out: &mut Vec<Pending>) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        if let Some(standing) = self.next_standing.take()
            && self.standing != Some(standing)
        {
            self.standing = Some(standing);
            self.standings.push((hour, standing));
        }
        let mut births = std::mem::take(&mut self.births);
        let mut borrowed: Vec<Cell<'_>> = Vec::with_capacity(self.kinds.len());
        for (key, cells) in &births {
            borrowed.clear();
            borrowed.extend(cells.iter().map(OwnedCell::as_cell));
            self.block.push(hour, *key, &borrowed);
            if self.block.rows() >= LOG_BLOCK_ROWS {
                self.close_block(out);
            }
        }
        drop(borrowed);
        births.clear();
        self.births = births;
        let mut amends = std::mem::take(&mut self.amends);
        for (row, field, cell) in amends.drain(..) {
            self.amend.push(hour, row, field, cell.as_cell());
        }
        self.amends = amends;
        if self.amend.len() >= 16_384 {
            self.flush_amend(out);
        }
    }

    fn close_block(&mut self, out: &mut Vec<Pending>) {
        let (Some(first), Some(last)) = (self.block.first_hour(), self.block.last_hour()) else { return };
        let next = self.block.first_row() + self.block.rows() as u64;
        let block = std::mem::replace(&mut self.block, LogBlockWriter::new(next, self.kinds.clone()));
        out.push(Pending::Rows { table: self.index, first_row: block.first_row(), rows: block.rows() as u32, first, last, raw: block.encode() });
    }

    fn flush_amend(&mut self, out: &mut Vec<Pending>) {
        self.amend.settle();
        if let Some((first, last, low, high)) = self.amend.span() {
            let count = self.amend.len() as u32;
            let raw = self.amend.encode(&self.kinds);
            out.push(Pending::Amend { table: self.index, first, last, low, high, count, raw });
            self.amend = AmendWriter::default();
        }
    }

    fn flush(&mut self, out: &mut Vec<Pending>) {
        self.close_block(out);
        self.flush_amend(out);
    }
}

#[derive(Debug)]
pub enum TableWriter {
    State(StateTable),
    Log(LogTable),
}

impl TableWriter {
    fn take_standings(&mut self) -> Vec<(Hour, Standing)> {
        match self {
            TableWriter::State(table) => std::mem::take(&mut table.standings),
            TableWriter::Log(table) => std::mem::take(&mut table.standings),
        }
    }
}

#[derive(Debug)]
pub struct RunWriter {
    rules: CloseRules,
    dir: RunDir,
    page: DirectoryPage,
    delta_idx: Vec<Option<usize>>,
    tables: Vec<TableWriter>,
    lexicon: LexiconWriter,
    ended: Option<Hour>,
    directory: Option<Extent>,
    last_page: Option<Extent>,
    directory_year: u32,
    streaming: bool,
}

impl RunWriter {
    fn new(run: RunId, start: RunStart, rules: CloseRules) -> RunWriter {
        RunWriter {
            rules,
            dir: RunDir::new(run, start),
            page: DirectoryPage::default(),
            delta_idx: Vec::new(),
            tables: Vec::new(),
            lexicon: LexiconWriter::new(),
            ended: None,
            directory: None,
            last_page: None,
            directory_year: 0,
            streaming: false,
        }
    }

    pub fn run(&self) -> RunId {
        self.dir.run
    }

    pub fn start(&self) -> &RunStart {
        &self.dir.start
    }

    pub fn ended(&self) -> Option<Hour> {
        self.ended
    }

    pub fn declare(&mut self, spec: TableSpec) -> u32 {
        if let Some(at) = self.table_index(spec.table) {
            assert!(self.dir.tables[at as usize].spec == spec, "{:?} declared twice with different columns", spec.table);
            return at;
        }
        let index = self.tables.len() as u32;
        self.tables.push(match spec.shape {
            Shape::State => TableWriter::State(StateTable::new(index, spec.clone(), &self.rules, self.streaming)),
            Shape::Log => TableWriter::Log(LogTable::new(index, spec.clone())),
        });
        self.dir.tables.push(TableDir::new(spec.clone()));
        self.track_delta(index, |delta| delta.spec = Some(spec));
        index
    }

    pub fn declared(&self, table: TableId) -> Option<&TableSpec> {
        self.dir.tables.iter().find(|held| held.spec.table == table).map(|held| &held.spec)
    }

    pub fn table_index(&self, table: TableId) -> Option<u32> {
        self.dir.tables.iter().position(|held| held.spec.table == table).map(|at| at as u32)
    }

    pub fn state(&mut self, index: u32) -> Option<&mut StateTable> {
        match self.tables.get_mut(index as usize)? {
            TableWriter::State(table) => Some(table),
            TableWriter::Log(_) => None,
        }
    }

    pub fn log(&mut self, index: u32) -> Option<&mut LogTable> {
        match self.tables.get_mut(index as usize)? {
            TableWriter::Log(table) => Some(table),
            TableWriter::State(_) => None,
        }
    }

    pub fn lexicon(&mut self) -> &mut LexiconWriter {
        &mut self.lexicon
    }

    fn track_delta(&mut self, table: u32, update: impl FnOnce(&mut TableDelta)) {
        if !self.streaming {
            update(self.delta(table));
        }
    }

    fn delta(&mut self, table: u32) -> &mut TableDelta {
        let idx = table as usize;
        if self.delta_idx.len() <= idx {
            self.delta_idx.resize(idx + 1, None);
        }
        let at = match self.delta_idx[idx] {
            Some(at) => at,
            None => {
                let at = self.page.tables.len();
                self.page.tables.push(TableDelta { table, ..TableDelta::default() });
                self.delta_idx[idx] = Some(at);
                at
            }
        };
        &mut self.page.tables[at]
    }

    fn end_hour(&mut self, hour: Hour, out: &mut Vec<Pending>) {
        if let Some(ended) = self.ended {
            assert!(hour > ended, "hour {hour} ended after hour {ended}");
            assert!(hour == ended + 1, "a run's hours are continuous: {hour} follows {ended}; a gap starts a new run");
        } else {
            assert!(hour == self.dir.start.first, "a run's first hour is {}, not {hour}", self.dir.start.first);
        }
        let first = self.dir.start.first;
        for table in &mut self.tables {
            match table {
                TableWriter::State(table) => table.end_hour(hour, first, out),
                TableWriter::Log(table) => table.end_hour(hour, out),
            }
        }
        self.ended = Some(hour);
    }

    fn flush(&mut self, out: &mut Vec<Pending>, finish: bool) {
        let last = self.ended;
        for table in &mut self.tables {
            match table {
                TableWriter::State(table) => {
                    match (finish, last) {
                        (true, Some(last)) => table.close_all(last, out),
                        (false, Some(last)) => table.commit_all(last, out),
                        (_, None) => {}
                    }
                    table.flush(out);
                }
                TableWriter::Log(table) => table.flush(out),
            }
        }
        if let Some(raw) = self.lexicon.take_block() {
            out.push(Pending::Lexicon { raw });
        }
    }

    fn place(&mut self, pending: Pending, placed: Option<Extent>) {
        let extent = placed.unwrap_or(Extent::EMPTY);
        match pending {
            Pending::Epoch { table, column, piece: Piece::Head { first, through, keys, changes, closed, .. } } => {
                let part = EpochPart { after: first, through, changes, extent };
                let entry = EpochEntry { first, last: through, closed, keys, changes, parts: EpochParts::from_one(part) };
                self.track_delta(table, |delta| delta.epochs.push((column, entry.clone())));
                self.dir.tables[table as usize].columns[column as usize].recent.push(entry);
            }
            Pending::Epoch { table, column, piece: Piece::Part { first, after, through, changes, closed, .. } } => {
                let part = placed.map(|extent| EpochPart { after, through, changes, extent });
                let held = &mut self.dir.tables[table as usize].columns[column as usize].recent;
                if let Some(entry) = held.iter_mut().rev().find(|entry| entry.first == first) {
                    entry.continue_with(part, through, closed);
                }
                self.track_delta(table, |delta| delta.continued.push(Continued { column, first, part, through, closed }));
            }
            Pending::Keys { table, first, count, .. } => {
                let entry = KeyBlockEntry { first, count, extent };
                let held = &mut self.dir.tables[table as usize];
                held.key_blocks.push(entry);
                held.keys = first + count;
                self.track_delta(table, |delta| {
                    delta.key_blocks.push(entry);
                    delta.keys = first + count;
                });
            }
            Pending::Rows { table, first_row, rows, first, last, .. } => {
                let entry = LogBlockEntry { first_row, rows, first, last, extent };
                self.dir.tables[table as usize].log_blocks.push(entry);
                self.track_delta(table, |delta| delta.log_blocks.push(entry));
            }
            Pending::Amend { table, first, last, low, high, count, .. } => {
                let entry = AmendEntry { first, last, low, high, count, extent };
                self.dir.tables[table as usize].amendments.push(entry);
                self.track_delta(table, |delta| delta.amendments.push(entry));
            }
            Pending::Lexicon { .. } => {
                self.dir.lexicon.push(extent);
                self.page.lexicon = Some(extent);
            }
        }
    }

    fn through(&self) -> Hour {
        self.ended.unwrap_or(self.dir.start.first - 1)
    }

    fn take_standings(&mut self) {
        for at in 0..self.tables.len() {
            let standings = self.tables[at].take_standings();
            if !standings.is_empty() {
                self.dir.tables[at].standings.extend(&standings);
                self.track_delta(at as u32, |delta| delta.standings.extend(standings));
            }
        }
    }

    fn complete_years(&self, finish: bool) -> Vec<(u32, u32, u32)> {
        let first = self.dir.start.first;
        let next = self.ended.map_or(first, |ended| ended + 1);
        let mut complete = Vec::new();
        for (at, table) in self.tables.iter().enumerate() {
            let TableWriter::State(writer) = table else { continue };
            for (column, held) in self.dir.tables[at].columns.iter().enumerate() {
                let current = if finish { u32::MAX } else { year_of(first, writer.columns[column].open_first().unwrap_or(next)) };
                let mut years: Vec<u32> = held.recent.iter().map(|entry| year_of(first, entry.first)).filter(|&year| year < current).collect();
                years.dedup();
                complete.extend(years.into_iter().map(|year| (at as u32, column as u32, year)));
            }
        }
        complete
    }
}

pub trait SharedShardSink: Sync {
    fn append_extent(&self, bytes: &[u8]) -> io::Result<u64>;
}

struct LockedSink<'a, S: Sink + Send>(std::sync::Mutex<&'a mut S>);

impl<S: Sink + Send> SharedShardSink for LockedSink<'_, S> {
    fn append_extent(&self, bytes: &[u8]) -> io::Result<u64> {
        let mut guard = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let offset = guard.len();
        guard.append(bytes)?;
        Ok(offset)
    }
}

pub struct FormShard {
    pub bytes: Vec<u8>,
    pub placed: bool,
    pub forms: Vec<FormDecl>,
    pub tables: Vec<TableDir>,
}

enum ShardSink<'a> {
    Memory(Vec<u8>),
    Shared(&'a (dyn SharedShardSink + 'a)),
}

impl ShardSink<'_> {
    fn write(&mut self, codec: Codec, raw: Vec<u8>) -> io::Result<Extent> {
        let raw_length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
        let (codec, stored) = codec.compress(raw);
        let offset = match self {
            Self::Memory(buf) => {
                let offset = buf.len() as u64;
                buf.extend_from_slice(&stored);
                offset
            }
            Self::Shared(shared) => shared.append_extent(&stored)?,
        };
        Ok(Extent { offset, stored: stored.len() as u32, raw: raw_length, codec, check: check(&stored) })
    }
}

fn place_year_pages(table: &mut TableDir, first: Hour, mut place: impl FnMut(usize, usize, Vec<u8>) -> io::Result<Option<Extent>>) -> io::Result<()> {
    for (col_idx, col) in table.columns.iter_mut().enumerate() {
        let mut by_year: std::collections::BTreeMap<usize, Vec<EpochEntry>> = std::collections::BTreeMap::new();
        for entry in std::mem::take(&mut col.recent) {
            by_year.entry(year_of(first, entry.first) as usize).or_default().push(entry);
        }
        for (year, epochs) in by_year {
            if col.years.len() <= year {
                col.years.resize(year + 1, None);
            }
            col.years[year] = place(col_idx, year, YearPage { epochs }.encode())?;
        }
    }
    Ok(())
}

pub struct ShardWriter<'a> {
    sink: ShardSink<'a>,
    codec: Codec,
    forms: Vec<FormDecl>,
    run: RunWriter,
}

impl<'a> ShardWriter<'a> {
    pub fn new(run_id: RunId, start: RunStart, shared_lexicon: std::sync::Arc<std::sync::Mutex<LexiconWriter>>) -> ShardWriter<'a> {
        let mut run = RunWriter::new(run_id, start, CloseRules::LIVE);
        run.lexicon = LexiconWriter::shared_view(shared_lexicon);
        ShardWriter { sink: ShardSink::Memory(Vec::new()), codec: CHOSEN, forms: Vec::new(), run }
    }

    pub fn streaming(
        run_id: RunId,
        start: RunStart,
        shared_lexicon: std::sync::Arc<std::sync::Mutex<LexiconWriter>>,
        sink: &'a (dyn SharedShardSink + 'a),
    ) -> ShardWriter<'a> {
        let mut run = RunWriter::new(run_id, start, CloseRules::LIVE);
        run.streaming = true;
        run.lexicon = LexiconWriter::shared_view(shared_lexicon);
        ShardWriter { sink: ShardSink::Shared(sink), codec: CHOSEN, forms: Vec::new(), run }
    }

    pub fn with_codec(mut self, codec: Codec) -> ShardWriter<'a> {
        self.codec = codec;
        self
    }

    pub fn run_with_forms(&mut self) -> (FormRegistry<'_>, &mut RunWriter) {
        (FormRegistry(&mut self.forms), &mut self.run)
    }

    pub fn end_hour(&mut self, hour: Hour) -> io::Result<()> {
        let mut pending = Vec::new();
        self.run.end_hour(hour, &mut pending);
        self.place(pending)
    }

    fn place(&mut self, pending: Vec<Pending>) -> io::Result<()> {
        let codec = self.codec;
        for mut item in pending {
            let raw = match &mut item {
                Pending::Epoch { piece: Piece::Head { raw, .. }, .. } => Some(std::mem::take(raw)),
                Pending::Epoch { piece: Piece::Part { raw, .. }, .. } => raw.take(),
                Pending::Keys { raw, .. } | Pending::Rows { raw, .. } | Pending::Amend { raw, .. } | Pending::Lexicon { raw } => Some(std::mem::take(raw)),
            };
            let extent = raw.map(|bytes| self.sink.write(codec, bytes)).transpose()?;
            self.run.place(item, extent);
        }
        Ok(())
    }

    pub fn finish(mut self, through: Hour) -> io::Result<FormShard> {
        let mut pending = Vec::new();
        self.run.flush(&mut pending, true);
        self.place(pending)?;
        self.run.take_standings();
        self.run.dir.through = through;
        self.run.dir.extend_open(through);
        let mut dir = self.run.dir;
        drop(self.run.tables);
        if self.run.streaming {
            for table in &mut dir.tables {
                place_year_pages(table, dir.start.first, |_, _, raw| self.sink.write(self.codec, raw).map(Some))?;
            }
        }
        let (bytes, placed) = match self.sink {
            ShardSink::Memory(bytes) => (bytes, false),
            ShardSink::Shared(_) => (Vec::new(), true),
        };
        Ok(FormShard { bytes, placed, forms: self.forms, tables: dir.tables })
    }
}

fn shift_extent(extent: &mut Extent, delta: u64) {
    extent.offset += delta;
}

fn shift_table_dir(table: &mut TableDir, delta: u64) {
    for block in &mut table.key_blocks {
        shift_extent(&mut block.extent, delta);
    }
    for col in &mut table.columns {
        for entry in &mut col.recent {
            for part in &mut entry.parts {
                shift_extent(&mut part.extent, delta);
            }
        }
    }
    for block in &mut table.log_blocks {
        shift_extent(&mut block.extent, delta);
    }
    for amend in &mut table.amendments {
        shift_extent(&mut amend.extent, delta);
    }
}

pub struct FormRegistry<'a>(&'a mut Vec<FormDecl>);

impl FormRegistry<'_> {
    pub fn form(&mut self, decl: FormDecl) -> FormId {
        if let Some(at) = self.0.iter().position(|held| held.name == decl.name) {
            let held = &mut self.0[at];
            if held.derived && decl.derived && held.version != decl.version {
                held.version = 0;
            } else {
                held.version = decl.version;
                held.derived = decl.derived;
            }
            return FormId(at as u16);
        }
        self.0.push(decl);
        FormId(u16::try_from(self.0.len() - 1).expect("fewer than 65,536 forms"))
    }

    pub fn declared(&self) -> &[FormDecl] {
        self.0
    }
}

pub struct FileWriter<S: Sink> {
    sink: S,
    codec: Codec,
    rules: CloseRules,
    revision: u64,
    facts: Vec<FactRef>,
    forms: Vec<FormDecl>,
    named: Vec<(String, Extent)>,
    finished: Vec<RunRef>,
    finished_list: Option<Extent>,
    finished_dirty: bool,
    parallel_compression: bool,
    facts_floor: u64,
    runs: Vec<RunWriter>,
}

impl<S: Sink> FileWriter<S> {
    pub fn create(mut sink: S) -> io::Result<FileWriter<S>> {
        if sink.len() != 0 {
            return Err(io::Error::other("a new recording is written to an empty file"));
        }
        sink.append(&header())?;
        sink.sync()?;
        Ok(FileWriter {
            sink,
            codec: CHOSEN,
            rules: CloseRules::START,
            revision: 0,
            facts: Vec::new(),
            forms: Vec::new(),
            named: Vec::new(),
            finished: Vec::new(),
            finished_list: None,
            finished_dirty: false,
            parallel_compression: true,
            facts_floor: 0,
            runs: Vec::new(),
        })
    }

    pub fn set_parallel_compression(&mut self, parallel: bool) {
        self.parallel_compression = parallel;
    }

    pub fn facts_floor(&self) -> u64 {
        self.facts_floor
    }

    pub fn with_codec(mut self, codec: Codec) -> FileWriter<S> {
        self.codec = codec;
        self
    }

    pub fn with_rules(mut self, rules: CloseRules) -> FileWriter<S> {
        self.rules = rules;
        self
    }

    pub fn sink(&self) -> &S {
        &self.sink
    }

    pub fn into_sink(self) -> S {
        self.sink
    }

    pub fn fact(&mut self, name: &str, format: u32, raw: &[u8]) -> io::Result<()> {
        let codec = if name == "session facts" { Codec::Packed } else { self.codec };
        let extent = put(&mut self.sink, codec, section(SectionKind::Facts, raw))?;
        match self.facts.iter_mut().find(|held| held.name == name) {
            Some(held) => {
                held.format = format;
                held.extent = extent;
            }
            None => self.facts.push(FactRef { name: name.to_owned(), format, extent }),
        }
        if self.runs.is_empty() && self.finished.is_empty() {
            self.facts_floor = self.facts_floor.max(self.sink.len());
        }
        Ok(())
    }

    pub fn named(&mut self, name: &str, raw: &[u8]) -> io::Result<()> {
        let extent = put(&mut self.sink, self.codec, section(SectionKind::Named, raw))?;
        match self.named.iter_mut().find(|(held, _)| held == name) {
            Some((_, held)) => *held = extent,
            None => self.named.push((name.to_owned(), extent)),
        }
        Ok(())
    }

    pub fn named_extent(&self, name: &str) -> Option<Extent> {
        self.named.iter().find(|(held, _)| held == name).map(|&(_, extent)| extent)
    }

    pub fn form(&mut self, decl: FormDecl) -> FormId {
        FormRegistry(&mut self.forms).form(decl)
    }

    pub fn run_with_forms(&mut self, run: RunId) -> Option<(FormRegistry<'_>, &mut RunWriter)> {
        let FileWriter { forms, runs, .. } = self;
        let held = runs.iter_mut().find(|held| held.run() == run)?;
        Some((FormRegistry(forms), held))
    }

    pub fn begin_run(&mut self, run: RunId, start: RunStart) -> io::Result<&mut RunWriter> {
        if self.runs.iter().any(|held| held.run() == run) || self.finished.iter().any(|held| held.run == run) {
            return Err(io::Error::other(format!("run {} is already in the recording", run.0)));
        }
        self.runs.push(RunWriter::new(run, start, self.rules));
        Ok(self.runs.last_mut().expect("the run just added"))
    }

    #[cfg(test)]
    pub(crate) fn pending_room(&self) -> usize {
        let columns = self.runs.iter().flat_map(|run| &run.tables).filter_map(|table| match table {
            TableWriter::State(table) => Some(&table.columns),
            TableWriter::Log(_) => None,
        });
        columns.flatten().map(|column| column.pending.capacity()).sum()
    }

    pub fn run(&mut self, run: RunId) -> Option<&mut RunWriter> {
        self.runs.iter_mut().find(|held| held.run() == run)
    }

    fn at(&self, run: RunId) -> io::Result<usize> {
        self.runs.iter().position(|held| held.run() == run).ok_or_else(|| io::Error::other(format!("run {} is not open", run.0)))
    }

    pub fn end_hour(&mut self, run: RunId, hour: Hour) -> io::Result<()> {
        let at = self.at(run)?;
        let mut pending = Vec::new();
        self.runs[at].end_hour(hour, &mut pending);
        self.place(at, pending)
    }

    fn place(&mut self, at: usize, mut pending: Vec<Pending>) -> io::Result<()> {
        let codec = self.codec;
        let raws: Vec<Option<Vec<u8>>> = pending
            .iter_mut()
            .map(|item| match item {
                Pending::Epoch { piece: Piece::Head { raw, .. }, .. } => Some(std::mem::take(raw)),
                Pending::Epoch { piece: Piece::Part { raw, .. }, .. } => raw.take(),
                Pending::Keys { raw, .. } | Pending::Rows { raw, .. } | Pending::Amend { raw, .. } | Pending::Lexicon { raw } => {
                    Some(std::mem::take(raw))
                }
            })
            .collect();
        let compressed: Vec<Option<(u32, Codec, Vec<u8>, u64)>> =
            if self.parallel_compression && codec != Codec::Packed && raws.len() >= 8 {
                compress_batch(codec, raws)?
            } else {
            raws.into_iter()
                .map(|raw| {
                    raw.map(|raw| {
                        let raw_length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
                        let (used, stored) = codec.compress(raw);
                        let checksum = check(&stored);
                        Ok((raw_length, used, stored, checksum))
                    })
                    .transpose()
                })
                .collect::<io::Result<Vec<_>>>()?
        };
        for (item, ready) in pending.into_iter().zip(compressed) {
            let extent = match ready {
                Some((raw_length, used, stored, checksum)) => {
                    let offset = self.sink.len();
                    self.sink.append(&stored)?;
                    Some(Extent { offset, stored: stored.len() as u32, raw: raw_length, codec: used, check: checksum })
                }
                None => None,
            };
            self.runs[at].place(item, extent);
        }
        Ok(())
    }

    fn settle_run(&mut self, at: usize, finish: bool) -> io::Result<RunRef> {
        let mut pending = Vec::new();
        self.runs[at].flush(&mut pending, finish);
        self.place(at, pending)?;
        self.runs[at].take_standings();
        let completed = self.runs[at].complete_years(finish);
        if !completed.is_empty() {
            let raws: Vec<Option<Vec<u8>>> = completed
                .iter()
                .map(|&(table, column, year)| {
                    let run = &self.runs[at];
                    let first = run.dir.start.first;
                    let held = &run.dir.tables[table as usize].columns[column as usize];
                    let epochs: Vec<EpochEntry> = held
                        .recent
                        .iter()
                        .filter(|entry| year_of(first, entry.first) == year)
                        .cloned()
                        .collect();
                    Some(YearPage { epochs }.encode())
                })
                .collect();
            let codec = self.codec;
            let compressed: Vec<Option<(u32, Codec, Vec<u8>, u64)>> =
                if self.parallel_compression && codec != Codec::Packed && raws.len() >= 8 {
                    compress_batch(codec, raws)?
                } else {
                    raws.into_iter()
                        .map(|raw| {
                            raw.map(|raw| {
                                let raw_length = u32::try_from(raw.len()).map_err(|_| {
                                    io::Error::other("a recording section of 4 GiB or more")
                                })?;
                                let (used, stored) = codec.compress(raw);
                                let checksum = check(&stored);
                                Ok((raw_length, used, stored, checksum))
                            })
                            .transpose()
                        })
                        .collect::<io::Result<Vec<_>>>()?
                };
            for ((table, column, year), ready) in completed.into_iter().zip(compressed) {
                let (raw_length, used, stored, checksum) = ready.expect("encoded year page");
                let offset = self.sink.len();
                self.sink.append(&stored)?;
                let extent = Extent {
                    offset,
                    stored: stored.len() as u32,
                    raw: raw_length,
                    codec: used,
                    check: checksum,
                };
                let run = &mut self.runs[at];
                let first = run.dir.start.first;
                let held = &mut run.dir.tables[table as usize].columns[column as usize];
                if held.years.len() <= year as usize {
                    held.years.resize(year as usize + 1, None);
                }
                held.years[year as usize] = Some(extent);
                held.recent.retain(|entry| year_of(first, entry.first) != year);
                run.delta(table).years.push((column, year, extent));
            }
        }
        let run = &mut self.runs[at];
        let through = run.through();
        run.dir.through = through;
        run.dir.extend_open(through);
        run.dir.finished = finish;
        let year = run.dir.year(run.ended.unwrap_or(run.dir.start.first));
        let consolidate = finish || run.directory.is_none() || year > run.directory_year;
        if consolidate {
            let extent = put(&mut self.sink, self.codec, run.dir.encode())?;
            run.directory = Some(extent);
            run.directory_year = year;
            run.last_page = None;
        } else if !run.page.tables.is_empty() || run.page.lexicon.is_some() || run.page.through != through {
            run.page.previous = run.last_page;
            run.page.through = through;
            run.page.tables.sort_by_key(|delta| delta.table);
            let extent = put(&mut self.sink, self.codec, run.page.encode())?;
            run.last_page = Some(extent);
        }
        run.page = DirectoryPage { through, ..DirectoryPage::default() };
        run.delta_idx.clear();
        Ok(RunRef { run: run.run(), first: run.dir.start.first, through, directory: run.directory, page: run.last_page })
    }

    pub fn commit(&mut self) -> io::Result<Revision> {
        let mut open = Vec::with_capacity(self.runs.len());
        for at in 0..self.runs.len() {
            open.push(self.settle_run(at, false)?);
        }
        self.publish(open)
    }

    fn copy_extent_buf(&mut self, src: &crate::file::RecordingFile, extent: &Extent, buf: &mut Vec<u8>) -> io::Result<Extent> {
        buf.resize(extent.stored as usize, 0);
        extent.read_stored(&**src.reader(), src.revision().length, buf)?;
        let offset = self.sink.len();
        self.sink.append(buf)?;
        Ok(Extent { offset, stored: extent.stored, raw: extent.raw, codec: extent.codec, check: extent.check })
    }

    pub fn copy_extent_raw(&mut self, src: &crate::file::RecordingFile, extent: &Extent) -> io::Result<Extent> {
        let mut buf = Vec::new();
        self.copy_extent_buf(src, extent, &mut buf)
    }

    pub fn copy_facts(&mut self, src: &crate::file::RecordingFile) -> io::Result<()> {
        for fact in src.facts() {
            let extent = self.copy_extent_raw(src, &fact.extent)?;
            self.facts.push(FactRef { name: fact.name.clone(), format: fact.format, extent });
        }
        if self.runs.is_empty() && self.finished.is_empty() {
            self.facts_floor = self.facts_floor.max(self.sink.len());
        }
        Ok(())
    }

    pub fn copy_named_raw(&mut self, src: &crate::file::RecordingFile, name: &str, extent: &Extent) -> io::Result<()> {
        let copied = self.copy_extent_raw(src, extent)?;
        match self.named.iter_mut().find(|(held, _)| held == name) {
            Some((_, held)) => *held = copied,
            None => self.named.push((name.to_owned(), copied)),
        }
        Ok(())
    }

    fn copy_table_dir_buf(
        &mut self,
        src: &crate::file::RecordingFile,
        table: &TableDir,
        remapped_table: TableId,
        buf: &mut Vec<u8>,
        pending_pages: &mut Vec<(usize, usize, usize, Vec<u8>)>,
        table_idx: usize,
    ) -> io::Result<TableDir> {
        let mut spec = table.spec.clone();
        spec.table = remapped_table;
        let mut out = TableDir {
            spec,
            keys: table.keys,
            key_blocks: Vec::with_capacity(table.key_blocks.len()),
            standings: table.standings.clone(),
            columns: Vec::with_capacity(table.columns.len()),
            log_blocks: Vec::with_capacity(table.log_blocks.len()),
            amendments: Vec::with_capacity(table.amendments.len()),
        };
        for block in &table.key_blocks {
            out.key_blocks.push(KeyBlockEntry { first: block.first, count: block.count, extent: self.copy_extent_buf(src, &block.extent, buf)? });
        }
        for (col_idx, col) in table.columns.iter().enumerate() {
            let years = vec![None; col.years.len()];
            for (year_idx, year) in col.years.iter().enumerate() {
                if let Some(extent) = year {
                    let mut page = src.year_page(extent).map_err(io::Error::from)?;
                    for entry in &mut page.epochs {
                        for part in &mut entry.parts {
                            part.extent = self.copy_extent_buf(src, &part.extent, buf)?;
                        }
                    }
                    pending_pages.push((table_idx, col_idx, year_idx, page.encode()));
                }
            }
            let mut recent = Vec::with_capacity(col.recent.len());
            for entry in &col.recent {
                let mut copied = entry.clone();
                for part in &mut copied.parts {
                    part.extent = self.copy_extent_buf(src, &part.extent, buf)?;
                }
                recent.push(copied);
            }
            out.columns.push(crate::directory::ColumnDir { years, recent });
        }
        for block in &table.log_blocks {
            out.log_blocks.push(LogBlockEntry {
                first_row: block.first_row,
                rows: block.rows,
                first: block.first,
                last: block.last,
                extent: self.copy_extent_buf(src, &block.extent, buf)?,
            });
        }
        for amend in &table.amendments {
            out.amendments.push(AmendEntry {
                first: amend.first,
                last: amend.last,
                low: amend.low,
                high: amend.high,
                count: amend.count,
                extent: self.copy_extent_buf(src, &amend.extent, buf)?,
            });
        }
        Ok(out)
    }

    pub fn copy_table_dir(&mut self, src: &crate::file::RecordingFile, table: &TableDir, remapped_table: TableId) -> io::Result<TableDir> {
        let mut buf = Vec::new();
        let mut pages = Vec::new();
        let mut out = self.copy_table_dir_buf(src, table, remapped_table, &mut buf, &mut pages, 0)?;
        for (_, col_idx, year_idx, raw) in pages {
            out.columns[col_idx].years[year_idx] = Some(put(&mut self.sink, self.codec, raw)?);
        }
        Ok(out)
    }

    pub fn write_rebuilt_run(
        &mut self,
        src: &crate::file::RecordingFile,
        src_dir: &RunDir,
        keep_form: impl Fn(&FormDecl) -> bool,
        shards: Vec<FormShard>,
        extra_lexicon: Option<Vec<u8>>,
    ) -> io::Result<Revision> {
        self.append_rebuilt_run(src, src_dir, keep_form, shards, extra_lexicon)?;
        self.finish_rebuilt()
    }

    pub fn with_shared_sink<R>(&mut self, f: impl FnOnce(&dyn SharedShardSink) -> R) -> R
    where
        S: Send,
    {
        let locked = LockedSink(std::sync::Mutex::new(&mut self.sink));
        f(&locked)
    }

    pub fn append_rebuilt_run(
        &mut self,
        src: &crate::file::RecordingFile,
        src_dir: &RunDir,
        keep_form: impl Fn(&FormDecl) -> bool,
        shards: Vec<FormShard>,
        extra_lexicon: Option<Vec<u8>>,
    ) -> io::Result<()> {
        enum CopyTarget {
            Lexicon(usize),
            KeyBlock(usize, usize),
            YearEpochPart(usize, usize, usize),
            RecentPart(usize, usize, usize, usize),
            LogBlock(usize, usize),
            Amend(usize, usize),
        }

        let committed = src.revision().length;
        let reader = src.reader();
        let header_floor = crate::header::HEADER_BYTES as u64;
        let mut jobs: Vec<(Extent, CopyTarget)> = Vec::new();
        let mut lexicon: Vec<Extent> = Vec::with_capacity(src_dir.lexicon.len() + usize::from(extra_lexicon.is_some()));
        for (i, extent) in src_dir.lexicon.iter().copied().enumerate() {
            lexicon.push(extent);
            jobs.push((extent, CopyTarget::Lexicon(i)));
        }

        let src_forms = &src.root().forms;
        let mut tables: Vec<TableDir> = Vec::with_capacity(src_dir.tables.len());
        let mut kept_year_extents: Vec<(usize, usize, usize, Extent)> = Vec::new();
        for table in &src_dir.tables {
            let remapped = match table.spec.table {
                TableId::Recorded(id) => Some(TableId::Recorded(id)),
                TableId::Form(id) => src_forms.get(usize::from(id.0)).filter(|decl| keep_form(decl)).map(|decl| TableId::Form(self.form(decl.clone()))),
                TableId::Carry(id) => src_forms.get(usize::from(id.0)).filter(|decl| keep_form(decl)).map(|decl| TableId::Carry(self.form(decl.clone()))),
            };
            let Some(target_id) = remapped else { continue };
            let tidx = tables.len();
            let mut spec = table.spec.clone();
            spec.table = target_id;
            let mut out = TableDir {
                spec,
                keys: table.keys,
                key_blocks: table.key_blocks.clone(),
                standings: table.standings.clone(),
                columns: Vec::with_capacity(table.columns.len()),
                log_blocks: table.log_blocks.clone(),
                amendments: table.amendments.clone(),
            };
            for (i, block) in out.key_blocks.iter().enumerate() {
                jobs.push((block.extent, CopyTarget::KeyBlock(tidx, i)));
            }
            for (col_idx, col) in table.columns.iter().enumerate() {
                for (year_idx, year) in col.years.iter().enumerate() {
                    if let Some(extent) = year {
                        kept_year_extents.push((tidx, col_idx, year_idx, *extent));
                    }
                }
                let recent = col.recent.clone();
                for (eidx, entry) in recent.iter().enumerate() {
                    for (pidx, part) in entry.parts.iter().enumerate() {
                        jobs.push((part.extent, CopyTarget::RecentPart(tidx, col_idx, eidx, pidx)));
                    }
                }
                out.columns.push(crate::directory::ColumnDir { years: vec![None; col.years.len()], recent });
            }
            for (i, block) in out.log_blocks.iter().enumerate() {
                jobs.push((block.extent, CopyTarget::LogBlock(tidx, i)));
            }
            for (i, amend) in out.amendments.iter().enumerate() {
                jobs.push((amend.extent, CopyTarget::Amend(tidx, i)));
            }
            tables.push(out);
        }

        let mut kept_pages: Vec<(usize, usize, usize, YearPage)> = Vec::with_capacity(kept_year_extents.len());
        if !kept_year_extents.is_empty() {
            kept_year_extents.sort_unstable_by_key(|&(_, _, _, ext)| ext.offset);
            const MAX_WIN: usize = 8 << 20;
            const MAX_GAP: u64 = 128 << 10;
            let mut buf = Vec::new();
            let mut i = 0;
            while i < kept_year_extents.len() {
                let first_ext = kept_year_extents[i].3;
                if first_ext.offset < header_floor || first_ext.end() > committed {
                    return Err(io::Error::from(crate::refused::Refused::damaged("an extent", format!("at {} lies outside the committed file", first_ext.offset))));
                }
                let win_start = first_ext.offset;
                let mut win_end = first_ext.end();
                let mut j = i + 1;
                if (win_end - win_start) as usize <= MAX_WIN {
                    while j < kept_year_extents.len() {
                        let ext = kept_year_extents[j].3;
                        if ext.offset < header_floor || ext.end() > committed {
                            return Err(io::Error::from(crate::refused::Refused::damaged("an extent", format!("at {} lies outside the committed file", ext.offset))));
                        }
                        if ext.offset > win_end + MAX_GAP {
                            break;
                        }
                        let new_end = win_end.max(ext.end());
                        if (new_end - win_start) as usize > MAX_WIN {
                            break;
                        }
                        win_end = new_end;
                        j += 1;
                    }
                }
                buf.resize((win_end - win_start) as usize, 0);
                reader.read_at(win_start, &mut buf)?;
                let mut raw = Vec::new();
                for &(tidx, col_idx, year_idx, ext) in &kept_year_extents[i..j] {
                    let rel = (ext.offset - win_start) as usize;
                    let slice = &buf[rel..rel + ext.stored as usize];
                    if check(slice) != ext.check {
                        return Err(io::Error::from(crate::refused::Refused::damaged("an extent", format!("at {} differs from its check", ext.offset))));
                    }
                    ext.codec.decompress_into(slice, ext.raw as usize, &mut raw).map_err(io::Error::from)?;
                    let page = YearPage::decode(&raw).map_err(io::Error::from)?;
                    let pidx = kept_pages.len();
                    for (eidx, entry) in page.epochs.iter().enumerate() {
                        for (part_idx, part) in entry.parts.iter().enumerate() {
                            jobs.push((part.extent, CopyTarget::YearEpochPart(pidx, eidx, part_idx)));
                        }
                    }
                    kept_pages.push((tidx, col_idx, year_idx, page));
                }
                i = j;
            }
        }

        if !jobs.is_empty() {
            jobs.sort_unstable_by_key(|(ext, _)| ext.offset);
            const MAX_WIN: usize = 8 << 20;
            const MAX_GAP: u64 = 128 << 10;
            let mut buf = Vec::new();
            let mut i = 0;
            while i < jobs.len() {
                let first_ext = jobs[i].0;
                if first_ext.offset < header_floor || first_ext.end() > committed {
                    return Err(io::Error::from(crate::refused::Refused::damaged("an extent", format!("at {} lies outside the committed file", first_ext.offset))));
                }
                let win_start = first_ext.offset;
                let mut win_end = first_ext.end();
                let mut j = i + 1;
                if (win_end - win_start) as usize <= MAX_WIN {
                    while j < jobs.len() {
                        let ext = jobs[j].0;
                        if ext.offset < header_floor || ext.end() > committed {
                            return Err(io::Error::from(crate::refused::Refused::damaged("an extent", format!("at {} lies outside the committed file", ext.offset))));
                        }
                        if ext.offset > win_end + MAX_GAP {
                            break;
                        }
                        let new_end = win_end.max(ext.end());
                        if (new_end - win_start) as usize > MAX_WIN {
                            break;
                        }
                        win_end = new_end;
                        j += 1;
                    }
                }
                buf.resize((win_end - win_start) as usize, 0);
                reader.read_at(win_start, &mut buf)?;
                for (ext, target) in &jobs[i..j] {
                    let rel = (ext.offset - win_start) as usize;
                    let slice = &buf[rel..rel + ext.stored as usize];
                    if check(slice) != ext.check {
                        return Err(io::Error::from(crate::refused::Refused::damaged("an extent", format!("at {} differs from its check", ext.offset))));
                    }
                    let offset = self.sink.len();
                    self.sink.append(slice)?;
                    let copied = Extent { offset, stored: ext.stored, raw: ext.raw, codec: ext.codec, check: ext.check };
                    match *target {
                        CopyTarget::Lexicon(idx) => lexicon[idx] = copied,
                        CopyTarget::KeyBlock(tidx, idx) => tables[tidx].key_blocks[idx].extent = copied,
                        CopyTarget::YearEpochPart(pidx, eidx, part_idx) => kept_pages[pidx].3.epochs[eidx].parts[part_idx].extent = copied,
                        CopyTarget::RecentPart(tidx, cidx, eidx, part_idx) => tables[tidx].columns[cidx].recent[eidx].parts[part_idx].extent = copied,
                        CopyTarget::LogBlock(tidx, idx) => tables[tidx].log_blocks[idx].extent = copied,
                        CopyTarget::Amend(tidx, idx) => tables[tidx].amendments[idx].extent = copied,
                    }
                }
                i = j;
            }
        }

        if let Some(raw) = extra_lexicon {
            lexicon.push(put(&mut self.sink, self.codec, raw)?);
        }

        let mut pending_pages: Vec<(usize, usize, usize, Vec<u8>)> = Vec::with_capacity(kept_pages.len());
        for (tidx, col_idx, year_idx, page) in kept_pages {
            pending_pages.push((tidx, col_idx, year_idx, page.encode()));
        }

        let first = src_dir.start.first;
        for shard in shards {
            let base = if shard.placed {
                0
            } else {
                let base = self.sink.len();
                self.sink.append(&shard.bytes)?;
                base
            };
            let form_map: Vec<FormId> = shard.forms.into_iter().map(|decl| self.form(decl)).collect();
            for mut table in shard.tables {
                table.spec.table = match table.spec.table {
                    TableId::Form(id) => TableId::Form(form_map[usize::from(id.0)]),
                    TableId::Carry(id) => TableId::Carry(form_map[usize::from(id.0)]),
                    TableId::Recorded(id) => TableId::Recorded(id),
                };
                if !shard.placed {
                    shift_table_dir(&mut table, base);
                }
                let tidx = tables.len();
                place_year_pages(&mut table, first, |column, year, raw| {
                    pending_pages.push((tidx, column, year, raw));
                    Ok(None)
                })?;
                tables.push(table);
            }
        }
        if !pending_pages.is_empty() {
            let mut coords = Vec::with_capacity(pending_pages.len());
            let mut raws = Vec::with_capacity(pending_pages.len());
            for (tidx, col_idx, year_idx, raw) in pending_pages {
                coords.push((tidx, col_idx, year_idx));
                raws.push(Some(raw));
            }
            let compressed = if self.parallel_compression && self.codec != Codec::Packed && raws.len() >= 8 {
                compress_batch(self.codec, raws)?
            } else {
                raws.into_iter()
                    .map(|raw| {
                        raw.map(|raw| {
                            let raw_length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
                            let (used, stored) = self.codec.compress(raw);
                            let checksum = check(&stored);
                            Ok((raw_length, used, stored, checksum))
                        })
                        .transpose()
                    })
                    .collect::<io::Result<Vec<_>>>()?
            };
            for ((tidx, col_idx, year_idx), ready) in coords.into_iter().zip(compressed) {
                let (raw_length, used, stored, checksum) = ready.expect("encoded year page");
                let offset = self.sink.len();
                self.sink.append(&stored)?;
                tables[tidx].columns[col_idx].years[year_idx] = Some(Extent {
                    offset,
                    stored: stored.len() as u32,
                    raw: raw_length,
                    codec: used,
                    check: checksum,
                });
            }
        }
        let dir = RunDir {
            run: src_dir.run,
            start: src_dir.start.clone(),
            through: src_dir.through,
            finished: true,
            lexicon,
            tables,
        };
        let directory = put(&mut self.sink, self.codec, dir.encode())?;
        let finished = RunRef { run: dir.run, first: dir.start.first, through: dir.through, directory: Some(directory), page: None };
        self.finished.push(finished);
        self.finished_dirty = true;
        Ok(())
    }

    pub fn finish_rebuilt(&mut self) -> io::Result<Revision> {
        let mut open = Vec::with_capacity(self.runs.len());
        for at in 0..self.runs.len() {
            open.push(self.settle_run(at, false)?);
        }
        self.publish(open)
    }

    pub fn finish_run(&mut self, run: RunId) -> io::Result<Revision> {
        self.close_run(run)?;
        let mut open = Vec::with_capacity(self.runs.len());
        for at in 0..self.runs.len() {
            open.push(self.settle_run(at, false)?);
        }
        self.publish(open)
    }

    pub fn close_run(&mut self, run: RunId) -> io::Result<()> {
        let at = self.at(run)?;
        let finished = self.settle_run(at, true)?;
        self.runs.remove(at);
        self.finished.push(finished);
        self.finished_dirty = true;
        Ok(())
    }

    fn publish(&mut self, open: Vec<RunRef>) -> io::Result<Revision> {
        if self.finished_dirty {
            self.finished_list = Some(put(&mut self.sink, self.codec, encode_run_list(&self.finished))?);
            self.finished_dirty = false;
        }
        let root = Root {
            revision: self.revision + 1,
            facts: self.facts.clone(),
            forms: self.forms.clone(),
            finished: self.finished_list,
            open,
            named: self.named.clone(),
        }
        .encode();
        self.sink.sync()?;
        let offset = self.sink.len();
        let digest = root_digest(&root);
        let foot = footer(offset, root.len() as u64, &digest);
        let mut tail = Vec::with_capacity(root.len() + foot.len());
        tail.extend_from_slice(&root);
        tail.extend_from_slice(&foot);
        self.sink.append(&tail)?;
        self.sink.sync()?;
        self.revision += 1;
        Ok(Revision { number: self.revision, length: self.sink.len(), root: digest })
    }
}

struct CompressJob {
    generation: u64,
    codec: Codec,
    raws: Vec<std::cell::UnsafeCell<Option<Vec<u8>>>>,
    out: Vec<std::cell::UnsafeCell<Option<(u32, Codec, Vec<u8>, u64)>>>,
    next: std::sync::atomic::AtomicUsize,
    error: std::sync::Mutex<Option<io::Error>>,
}

// SAFETY: Every index in `raws` and `out` is claimed exclusively by at most one worker via atomic `next.fetch_add`.
unsafe impl Sync for CompressJob {}

struct CompressState {
    job: Option<std::sync::Arc<CompressJob>>,
    remaining: usize,
}

struct CompressPool {
    workers: std::sync::atomic::AtomicUsize,
    generation: std::sync::atomic::AtomicU64,
    state: std::sync::Mutex<CompressState>,
    work_ready: std::sync::Condvar,
    done: std::sync::Condvar,
    serial: std::sync::Mutex<()>,
}

fn compress_pool() -> &'static CompressPool {
    static POOL: std::sync::OnceLock<std::sync::Arc<CompressPool>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let wanted = std::thread::available_parallelism().map_or(1, usize::from).min(4).saturating_sub(1);
        let pool = std::sync::Arc::new(CompressPool {
            workers: std::sync::atomic::AtomicUsize::new(0),
            generation: std::sync::atomic::AtomicU64::new(0),
            state: std::sync::Mutex::new(CompressState { job: None, remaining: 0 }),
            work_ready: std::sync::Condvar::new(),
            done: std::sync::Condvar::new(),
            serial: std::sync::Mutex::new(()),
        });
        let mut started = 0usize;
        for index in 0..wanted {
            let worker_pool = std::sync::Arc::clone(&pool);
            if std::thread::Builder::new()
                .name(format!("recording compress {index}"))
                .spawn(move || {
                    let pool = worker_pool;
                    let mut last = 0u64;
                    let mut idle_released = true;
                    loop {
                        let job = {
                            let mut guard = pool.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            loop {
                                if let Some(job) = guard.job.as_ref()
                                    && job.generation != last
                                {
                                    break std::sync::Arc::clone(job);
                                }
                                if idle_released {
                                    guard = pool.work_ready.wait(guard).unwrap_or_else(std::sync::PoisonError::into_inner);
                                } else {
                                    let (next, waited) = pool
                                        .work_ready
                                        .wait_timeout(guard, std::time::Duration::from_secs(1))
                                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                                    guard = next;
                                    if waited.timed_out() && guard.job.as_ref().is_none_or(|job| job.generation == last) {
                                        drop(guard);
                                        crate::codec::release_encoder();
                                        engine_allocation::collect();
                                        idle_released = true;
                                        guard = pool.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                                    }
                                }
                            }
                        };
                        idle_released = false;
                        last = job.generation;
                        run_compress_job(&job);
                        drop(job);
                        let mut guard = pool.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        guard.remaining -= 1;
                        if guard.remaining == 0 {
                            pool.done.notify_all();
                        }
                    }
                })
                .is_ok()
            {
                started += 1;
            }
        }
        pool.workers.store(started, std::sync::atomic::Ordering::Release);
        pool
    })
}

fn run_compress_job(job: &CompressJob) {
    use std::sync::atomic::Ordering;
    let len = job.raws.len();
    loop {
        let index = job.next.fetch_add(1, Ordering::Relaxed);
        if index >= len {
            return;
        }
        // SAFETY: each `index` is claimed by at most one thread via atomic `fetch_add`.
        let raw = unsafe { &mut *job.raws[index].get() }.take();
        let Some(raw) = raw else { continue };
        let Ok(raw_length) = u32::try_from(raw.len()) else {
            let mut err = job.error.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if err.is_none() {
                *err = Some(io::Error::other("a recording section of 4 GiB or more"));
            }
            continue;
        };
        let (used, stored) = job.codec.compress(raw);
        let checksum = check(&stored);
        // SAFETY: each `index` is claimed by at most one thread via atomic `fetch_add`.
        unsafe {
            *job.out[index].get() = Some((raw_length, used, stored, checksum));
        }
    }
}

fn compress_batch(codec: Codec, raws: Vec<Option<Vec<u8>>>) -> io::Result<Vec<Option<(u32, Codec, Vec<u8>, u64)>>> {
    let pool = compress_pool();
    let workers = pool.workers.load(std::sync::atomic::Ordering::Acquire);
    if workers == 0 {
        return raws
            .into_iter()
            .map(|raw| {
                raw.map(|raw| {
                    let raw_length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
                    let (used, stored) = codec.compress(raw);
                    let checksum = check(&stored);
                    Ok((raw_length, used, stored, checksum))
                })
                .transpose()
            })
            .collect();
    }
    let _serial = pool.serial.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let len = raws.len();
    let generation = pool.generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    let job = std::sync::Arc::new(CompressJob {
        generation,
        codec,
        raws: raws.into_iter().map(std::cell::UnsafeCell::new).collect(),
        out: (0..len).map(|_| std::cell::UnsafeCell::new(None)).collect(),
        next: std::sync::atomic::AtomicUsize::new(0),
        error: std::sync::Mutex::new(None),
    });
    {
        let mut guard = pool.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.job = Some(std::sync::Arc::clone(&job));
        guard.remaining = workers + 1;
        pool.work_ready.notify_all();
    }
    run_compress_job(&job);
    {
        let mut guard = pool.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.remaining -= 1;
        while guard.remaining != 0 {
            guard = pool.done.wait(guard).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        guard.job = None;
    }
    let mut job = std::sync::Arc::try_unwrap(job).ok().expect("all compression workers finished");
    if let Some(error) = job.error.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
        return Err(error);
    }
    Ok(job.out.into_iter().map(std::cell::UnsafeCell::into_inner).collect())
}
