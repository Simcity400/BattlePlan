use std::collections::HashMap;
use std::ops::Range;

use crate::bits::{Bytes, Out, plane_bytes};
use crate::cell::{Cell, ColumnKind, State, Value, reason_of, reason_slot};
use crate::envelope::{SectionKind, open_section};
use crate::ids::{HOURS_A_DAY, Hour, Ordinal};
use crate::refused::Refused;

pub const CHUNK: usize = 1024;

const BATCH: usize = 4 * CHUNK;

pub type ChunkRange = Range<u32>;

pub const ALL_CHUNKS: ChunkRange = 0..u32::MAX;

pub fn chunks_of(keys: usize) -> ChunkRange {
    0..keys.div_ceil(CHUNK) as u32
}

const VALUE: u8 = State::Value as u8;
const ABSENT: u8 = State::Absent as u8;
const PLANE: u8 = 1;
const ALL_ABSENT: u8 = 2;
const VARINT_NUMS: u8 = 4;

const RUN_HOUR_MAJOR: u8 = 0;
const RUN_KEY_MAJOR_D1: u8 = 1;
const RUN_KEY_MAJOR_D2: u8 = 2;

const NUM_PACKED: u8 = 0;
const NUM_VARINT_D1: u8 = 1;
const NUM_VARINT_D2: u8 = 2;

const EDITS_INLINE: u8 = 0;
const EDITS_DICT: u8 = 1;

fn write_snapshot_nums(out: &mut Out, dense: &[i64]) -> u8 {
    let packed_len = Out::pack_signed_size(dense);
    let varint_len = Out::zigzag_varint_size(dense);
    if varint_len + Out::varint_len(varint_len as u64) < packed_len {
        out.pack_zigzag_varint(dense);
        VARINT_NUMS
    } else {
        out.pack_signed(dense);
        0
    }
}

fn carries(state: u8) -> bool {
    state <= State::Missing as u8
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub numbers: Vec<i64>,
    pub states: Option<Vec<u8>>,
}

impl Snapshot {
    pub fn len(&self) -> usize {
        self.numbers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.numbers.is_empty()
    }

    pub fn state(&self, ordinal: usize) -> u8 {
        match &self.states {
            None => VALUE,
            Some(states) => states[ordinal],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub hours: Vec<Hour>,
    pub keys: Vec<Ordinal>,
    pub states: Option<Vec<u8>>,
    pub numbers: Vec<i64>,
}

impl Changes {
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn state(&self, at: usize) -> u8 {
        match &self.states {
            None => VALUE,
            Some(states) => states[at],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Epoch {
    pub kind: ColumnKind,
    pub first: Hour,
    pub last: Hour,
    pub chunks: ChunkRange,
    pub snapshot: Snapshot,
    pub changes: Changes,
    pub days: Vec<u32>,
    pub heap: Vec<u8>,
    pub spans: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Column {
    pub hour: Hour,
    pub numbers: Vec<i64>,
    pub states: Vec<u8>,
}

impl Column {
    pub fn len(&self) -> usize {
        self.numbers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.numbers.is_empty()
    }

    pub fn get<'e>(&self, ordinal: Ordinal, epoch: &'e Epoch) -> Cell<'e> {
        let at = ordinal as usize;
        match self.states.get(at) {
            None => Cell::Absent,
            Some(&state) => epoch.cell(state, self.numbers[at]),
        }
    }

    fn put(&mut self, ordinal: Ordinal, state: u8, number: i64) {
        let at = ordinal as usize;
        if at >= self.numbers.len() {
            self.numbers.resize(at + 1, 0);
            self.states.resize(at + 1, ABSENT);
        }
        self.numbers[at] = number;
        self.states[at] = state;
    }
}

impl Epoch {
    pub fn keys(&self) -> usize {
        self.snapshot.len()
    }

    pub fn cell(&self, state: u8, number: i64) -> Cell<'_> {
        match State::from_bits(state) {
            State::Value => match self.kind {
                ColumnKind::Number => Cell::Value(Value::Number(number)),
                ColumnKind::Bytes => {
                    let (start, length) = self.spans.get(number as usize).copied().unwrap_or((0, 0));
                    Cell::Value(Value::Bytes(&self.heap[start as usize..(start + length) as usize]))
                }
            },
            State::Missing => Cell::Missing(reason_of(number)),
            State::Unrecorded => Cell::Unrecorded,
            State::Absent => Cell::Absent,
        }
    }

    pub fn snapshot_cell(&self, ordinal: Ordinal) -> Cell<'_> {
        let at = ordinal as usize;
        if at >= self.snapshot.len() {
            return Cell::Absent;
        }
        self.cell(self.snapshot.state(at), self.snapshot.numbers[at])
    }

    pub fn change(&self, at: usize) -> (Hour, Ordinal, Cell<'_>) {
        (self.changes.hours[at], self.changes.keys[at], self.cell(self.changes.state(at), self.changes.numbers[at]))
    }

    pub fn holds(&self, hour: Hour) -> bool {
        self.first <= hour && hour <= self.last
    }

    pub fn through(&self, hour: Hour) -> usize {
        let count = self.changes.len();
        if hour <= self.first {
            return 0;
        }
        if hour >= self.last {
            return count;
        }
        let day = ((hour - self.first - 1) / HOURS_A_DAY) as usize;
        let low = if day == 0 { 0 } else { self.days.get(day - 1).copied().unwrap_or(0) as usize };
        let high = self.days.get(day).copied().map_or(count, |high| high as usize).min(count);
        low + self.changes.hours[low..high].partition_point(|&at| at <= hour)
    }

    pub fn slice(&self, after: Hour, through: Hour) -> Range<usize> {
        let from = self.through(after);
        let to = self.through(through).max(from);
        from..to
    }

    pub fn column_at(&self, hour: Hour) -> Column {
        let mut column = Column::default();
        self.reset(&mut column, hour);
        column
    }

    pub fn reset(&self, column: &mut Column, hour: Hour) {
        column.numbers.clear();
        column.numbers.extend_from_slice(&self.snapshot.numbers);
        column.states.clear();
        match &self.snapshot.states {
            None => column.states.resize(self.snapshot.len(), VALUE),
            Some(states) => column.states.extend_from_slice(states),
        }
        let range = self.slice(self.first, hour);
        self.apply(column, range);
        column.hour = hour.clamp(self.first, self.last);
    }

    pub fn advance(&self, column: &mut Column, hour: Hour) {
        if hour < column.hour {
            self.reset(column, hour);
            return;
        }
        let range = self.slice(column.hour, hour);
        self.apply(column, range);
        column.hour = hour.min(self.last);
    }

    pub fn apply(&self, column: &mut Column, range: Range<usize>) {
        for at in range {
            column.put(self.changes.keys[at], self.changes.state(at), self.changes.numbers[at]);
        }
    }

    pub fn history(&self, ordinal: Ordinal) -> impl Iterator<Item = (Hour, Cell<'_>)> + '_ {
        let start = std::iter::once((self.first, self.snapshot_cell(ordinal)));
        let changes = (0..self.changes.len()).filter(move |&at| self.changes.keys[at] == ordinal).map(move |at| {
            let (hour, _, cell) = self.change(at);
            (hour, cell)
        });
        start.chain(changes)
    }

    pub fn decode(raw: &[u8]) -> Result<Epoch, Refused> {
        Epoch::decode_parts(&[raw], 0..u32::MAX)
    }

    pub fn decode_parts(parts: &[&[u8]], chunks: ChunkRange) -> Result<Epoch, Refused> {
        let mut build = EpochBuild::default();
        decode_parts_into(parts, chunks, &mut build)?;
        Ok(build.finish())
    }

    pub fn extend_to(&mut self, last: Hour) {
        if last > self.last {
            self.last = last;
            self.index_days();
        }
    }

    fn index_days(&mut self) {
        let days = ((self.last - self.first).max(0) as usize).div_ceil(HOURS_A_DAY as usize);
        self.days.clear();
        self.days.reserve(days);
        for day in 0..days {
            let end = self.first + HOURS_A_DAY * (day as Hour + 1);
            self.days.push(self.changes.hours.partition_point(|&at| at <= end) as u32);
        }
    }

    fn push_bytes(&mut self, value: &[u8]) -> i64 {
        let start = self.heap.len() as u32;
        self.heap.extend_from_slice(value);
        self.spans.push((start, value.len() as u32));
        (self.spans.len() - 1) as i64
    }
}

pub trait EpochSink {
    fn begin(&mut self, kind: ColumnKind, first: Hour, through: Hour, keys: usize, changes: usize) -> Result<(), Refused>;

    fn snapshot(&mut self, ordinal: Ordinal, cell: Cell<'_>) -> Result<(), Refused>;

    fn part(&mut self, after: Hour, through: Hour, changes: usize) -> Result<(), Refused>;

    fn change(&mut self, hour: Hour, ordinal: Ordinal, cell: Cell<'_>) -> Result<(), Refused>;

    fn snapshot_absent(&mut self, from: Ordinal, count: usize) -> Result<(), Refused> {
        (from..from + count as Ordinal).try_for_each(|ordinal| self.snapshot(ordinal, Cell::Absent))
    }

    fn snapshot_numbers(&mut self, states: &[u8], numbers: &[i64]) -> Result<(), Refused> {
        states.iter().zip(numbers).enumerate().try_for_each(|(ordinal, (&state, &number))| self.snapshot(ordinal as Ordinal, number_cell(state, number)))
    }

    fn snapshot_bytes(&mut self, states: &[u8], indices: &[i64], heap: &[u8], spans: &[(u32, u32)]) -> Result<(), Refused> {
        let keys = states.len();
        let mut ordinal = 0;
        while ordinal < keys {
            let absent = states[ordinal..].iter().take_while(|&&state| state == ABSENT).count();
            if absent > 0 {
                self.snapshot_absent(ordinal as Ordinal, absent)?;
                ordinal += absent;
            } else {
                self.snapshot(ordinal as Ordinal, cell_of(ColumnKind::Bytes, states[ordinal], indices[ordinal], heap, spans))?;
                ordinal += 1;
            }
        }
        Ok(())
    }

    fn snapshot_bytes_owned(&mut self, states: Vec<u8>, indices: &[i64], heap: Vec<u8>, spans: &[(u32, u32)]) -> Result<(), Refused> {
        self.snapshot_bytes(&states, indices, &heap, spans)
    }

    fn numbers(&mut self, hour: Hour, ordinals: &[Ordinal], states: &[u8], values: &[i64]) -> Result<(), Refused> {
        ordinals.iter().zip(states).zip(values).try_for_each(|((&ordinal, &state), &value)| self.change(hour, ordinal, number_cell(state, value)))
    }

    fn number_run(&mut self, groups: &[(Hour, usize)], ordinals: &[Ordinal], states: &[u8], values: &[i64]) -> Result<(), Refused> {
        let mut at = 0;
        for &(hour, held) in groups {
            self.numbers(hour, &ordinals[at..at + held], &states[at..at + held], &values[at..at + held])?;
            at += held;
        }
        Ok(())
    }

    fn number_deltas(&mut self, groups: &[(Hour, usize)], ordinals: &[Ordinal], states: &[u8], deltas: &[i64]) -> Result<(), Refused> {
        let mut at = 0;
        let mut delta = deltas.iter();
        let mut values = Vec::new();
        for &(hour, held) in groups {
            values.clear();
            let mut last: Option<(Ordinal, u8, i64)> = None;
            for (&ordinal, &state) in ordinals[at..at + held].iter().zip(&states[at..at + held]) {
                let raw = if carries(state) { delta.next().copied().unwrap_or(0) } else { 0 };
                let previous = match last {
                    Some((key, status, value)) if key == ordinal => (status == VALUE).then_some(value),
                    _ => self.prior_number(ordinal),
                };
                let number = match (state == VALUE, previous) {
                    (true, Some(previous)) => previous.wrapping_add(raw),
                    _ => raw,
                };
                last = Some((ordinal, state, number));
                values.push(number);
            }
            self.numbers(hour, &ordinals[at..at + held], &states[at..at + held], &values)?;
            at += held;
        }
        Ok(())
    }

    fn provides_prior(&self) -> bool {
        false
    }

    fn prior_number(&self, _ordinal: Ordinal) -> Option<i64> {
        None
    }

    fn prior_bytes(&self, _ordinal: Ordinal) -> Option<&[u8]> {
        None
    }

    fn end(&mut self, last: Hour) -> Result<(), Refused>;
}

pub fn number_cell(state: u8, number: i64) -> Cell<'static> {
    cell_of(ColumnKind::Number, state, number, &[], &[])
}

fn cell_of<'a>(kind: ColumnKind, state: u8, number: i64, heap: &'a [u8], spans: &[(u32, u32)]) -> Cell<'a> {
    match State::from_bits(state) {
        State::Value => match kind {
            ColumnKind::Number => Cell::Value(Value::Number(number)),
            ColumnKind::Bytes => {
                let (start, length) = spans.get(number as usize).copied().unwrap_or((0, 0));
                Cell::Value(Value::Bytes(&heap[start as usize..(start + length) as usize]))
            }
        },
        State::Missing => Cell::Missing(reason_of(number)),
        State::Unrecorded => Cell::Unrecorded,
        State::Absent => Cell::Absent,
    }
}

#[derive(Debug)]
struct Prior {
    kind: ColumnKind,
    numbers: Vec<i64>,
    states: Vec<u8>,
    heap: Vec<u8>,
    spans: Vec<(u32, u32)>,
    dead: usize,
    dense: Vec<i64>,
}

impl Prior {
    fn new() -> Self {
        Self { kind: ColumnKind::Number, numbers: Vec::new(), states: Vec::new(), heap: Vec::new(), spans: Vec::new(), dead: 0, dense: Vec::new() }
    }

    fn cell(&self, at: usize) -> Cell<'_> {
        cell_of(self.kind, self.states[at], self.numbers[at], &self.heap, &self.spans)
    }

    fn compact(&mut self) {
        let live = self.heap.len().saturating_sub(self.dead);
        let mut next_heap = Vec::with_capacity(live);
        let mut next_spans = Vec::with_capacity(self.states.len());
        for (ord, &st) in self.states.iter().enumerate() {
            if st == VALUE {
                let (start, length) = self.spans.get(self.numbers[ord] as usize).copied().unwrap_or((0, 0));
                let begin = next_heap.len() as u32;
                next_heap.extend_from_slice(&self.heap[start as usize..(start + length) as usize]);
                self.numbers[ord] = next_spans.len() as i64;
                next_spans.push((begin, length));
            }
        }
        self.heap = next_heap;
        self.spans = next_spans;
        self.dead = 0;
    }

    fn emit_snapshot<S: EpochSink + ?Sized>(&self, keys: usize, sink: &mut S) -> Result<(), Refused> {
        match self.kind {
            ColumnKind::Number => sink.snapshot_numbers(&self.states[..keys], &self.numbers[..keys]),
            ColumnKind::Bytes => sink.snapshot_bytes(&self.states[..keys], &self.numbers[..keys], &self.heap, &self.spans),
        }
    }

    fn emit_snapshot_owned<S: EpochSink + ?Sized>(&mut self, keys: usize, sink: &mut S) -> Result<(), Refused> {
        match self.kind {
            ColumnKind::Number => sink.snapshot_numbers(&self.states[..keys], &self.numbers[..keys]),
            ColumnKind::Bytes => {
                self.states.truncate(keys);
                let states = std::mem::take(&mut self.states);
                let heap = std::mem::take(&mut self.heap);
                sink.snapshot_bytes_owned(states, &self.numbers[..keys], heap, &self.spans)
            }
        }
    }

    fn decode_snapshot_chunks(&mut self, bytes: &mut Bytes<'_>, keys: usize, filter: Option<&ChunkRange>) -> Result<(), Refused> {
        let chunks = bytes.count()?;
        if chunks != keys.div_ceil(CHUNK) {
            return Err(Refused::damaged("an epoch's snapshot", "holds another number of chunks than its keys need"));
        }
        let mut lengths = *bytes;
        for _ in 0..chunks {
            bytes.count()?;
        }
        self.numbers.clear();
        self.numbers.reserve(keys);
        self.states.clear();
        if self.kind == ColumnKind::Bytes {
            self.spans.reserve(keys);
            self.heap.reserve(bytes.remaining());
        }
        let mut planes = false;
        for chunk in 0..chunks {
            let length = lengths.count()?;
            let held = CHUNK.min(keys - chunk * CHUNK);
            let raw_chunk = bytes.raw(length)?;
            if let Some(range) = filter
                && !(range.start as usize..range.end as usize).contains(&chunk)
            {
                let start = self.numbers.len();
                if !planes {
                    self.states.resize(start, VALUE);
                    planes = true;
                }
                self.states.resize(start + held, ABSENT);
                self.numbers.resize(start + held, 0);
                continue;
            }
            let mut part = Bytes::new(raw_chunk);
            let flags = part.u8()?;
            let start = self.numbers.len();
            if flags & (PLANE | ALL_ABSENT) != 0 && !planes {
                self.states.resize(start, VALUE);
                planes = true;
            }
            if flags & ALL_ABSENT != 0 {
                self.states.resize(start + held, ABSENT);
                self.numbers.resize(start + held, 0);
                part.finish("a snapshot chunk")?;
                continue;
            }
            if flags & PLANE != 0 {
                part.plane(held, &mut self.states)?;
                let numbered = self.states[start..start + held].iter().filter(|&&state| carries(state)).count();
                self.dense.clear();
                if flags & VARINT_NUMS != 0 {
                    part.unpack_zigzag_varint(numbered, &mut self.dense)?;
                } else {
                    part.unpack_signed(numbered, &mut self.dense)?;
                }
                let mut dense = self.dense.iter();
                for &state in &self.states[start..start + held] {
                    self.numbers.push(if carries(state) { dense.next().copied().unwrap_or(0) } else { 0 });
                }
            } else {
                if planes {
                    self.states.resize(start + held, VALUE);
                }
                if flags & VARINT_NUMS != 0 {
                    part.unpack_zigzag_varint(held, &mut self.numbers)?;
                } else {
                    part.unpack_signed(held, &mut self.numbers)?;
                }
            }
            if self.kind == ColumnKind::Bytes {
                if !planes {
                    let mut total_bytes = 0usize;
                    for at in start..start + held {
                        let length = usize::try_from(self.numbers[at]).map_err(|_| Refused::damaged("an epoch's snapshot", "holds a negative length"))?;
                        total_bytes = total_bytes.checked_add(length).ok_or_else(|| Refused::damaged("an epoch's snapshot", "bytes length overflow"))?;
                    }
                    let chunk_bytes = part.raw(total_bytes)?;
                    let heap_base = self.heap.len() as u32;
                    self.heap.extend_from_slice(chunk_bytes);
                    self.spans.reserve(held);
                    let mut cursor = heap_base;
                    for at in start..start + held {
                        let length = self.numbers[at] as u32;
                        let span_idx = self.spans.len() as i64;
                        self.spans.push((cursor, length));
                        self.numbers[at] = span_idx;
                        cursor += length;
                    }
                } else {
                    let mut total_bytes = 0usize;
                    let mut value_count = 0usize;
                    for at in start..start + held {
                        if self.states[at] == VALUE {
                            let length = usize::try_from(self.numbers[at]).map_err(|_| Refused::damaged("an epoch's snapshot", "holds a negative length"))?;
                            total_bytes = total_bytes.checked_add(length).ok_or_else(|| Refused::damaged("an epoch's snapshot", "bytes length overflow"))?;
                            value_count += 1;
                        }
                    }
                    let chunk_bytes = part.raw(total_bytes)?;
                    let heap_base = self.heap.len() as u32;
                    self.heap.extend_from_slice(chunk_bytes);
                    self.spans.reserve(value_count);
                    let mut cursor = heap_base;
                    for at in start..start + held {
                        if self.states[at] == VALUE {
                            let length = self.numbers[at] as u32;
                            let span_idx = self.spans.len() as i64;
                            self.spans.push((cursor, length));
                            self.numbers[at] = span_idx;
                            cursor += length;
                        }
                    }
                }
            }
            part.finish("a snapshot chunk")?;
        }
        if !planes {
            self.states.resize(self.numbers.len(), VALUE);
        }
        Ok(())
    }
}

fn numbered(plane: &[u8], count: usize) -> usize {
    let full = count / 4;
    let unset: usize = plane[..full].iter().map(|&byte| (byte & 0xAA).count_ones() as usize).sum();
    let rest = (full * 4..count).filter(|&at| carries((plane[at / 4] >> ((at % 4) * 2)) & 3)).count();
    full * 4 - unset + rest
}

#[derive(Clone, Copy, Debug)]
struct PartHead {
    start: usize,
    after: Hour,
    through: Hour,
    count: usize,
}

#[derive(Debug, Default)]
struct Run {
    groups: Vec<(Hour, usize)>,
    group: usize,
    at: usize,
    ordinals: Vec<Ordinal>,
    planed: bool,
    states: Vec<u8>,
    numbers: Vec<i64>,
    numbers_read: usize,
    edits: Vec<u8>,
    edits_at: usize,
    dict_blob: Vec<u8>,
    dict_spans: Vec<(u32, u32)>,
    dict_ids: Vec<u32>,
    dict_fronts: Vec<u64>,
    dict_backs: Vec<u64>,
    dict_at: usize,
    use_dict: bool,
}

impl Run {
    fn held_bytes(&self) -> usize {
        self.groups.capacity() * std::mem::size_of::<(Hour, usize)>()
            + self.ordinals.capacity() * std::mem::size_of::<Ordinal>()
            + self.states.capacity()
            + self.numbers.capacity() * 8
            + self.edits.capacity()
            + self.dict_blob.capacity()
            + self.dict_spans.capacity() * std::mem::size_of::<(u32, u32)>()
            + self.dict_ids.capacity() * 4
            + self.dict_fronts.capacity() * 8
            + self.dict_backs.capacity() * 8
    }

    fn parse(&mut self, raw: &[u8], kind: ColumnKind, head: PartHead, filter: Option<&ChunkRange>) -> Result<(), Refused> {
        let bad = |detail: &'static str| Refused::damaged("an epoch's change run", detail);
        let count = head.count;
        let mut bytes = Bytes::new(raw.get(head.start..).ok_or_else(|| bad("starts beyond its part"))?);
        let mode = bytes.u8()?;
        self.groups.clear();
        self.ordinals.clear();
        self.states.clear();
        self.numbers.clear();
        self.edits.clear();
        self.dict_blob.clear();
        self.dict_spans.clear();
        self.dict_ids.clear();
        self.dict_fronts.clear();
        self.dict_backs.clear();
        self.group = 0;
        self.at = 0;
        self.numbers_read = 0;
        self.edits_at = 0;
        self.dict_at = 0;
        self.use_dict = false;
        match mode {
            RUN_HOUR_MAJOR => {
                let days = bytes.count()?;
                let mut total = 0u64;
                for _ in 0..days {
                    total = total.checked_add(bytes.varint()?).ok_or_else(|| bad("counts beyond its changes"))?;
                    if total > count as u64 {
                        return Err(bad("counts beyond its changes"));
                    }
                }
                let groups = bytes.count()?;
                self.groups.reserve(groups.min(count).min(bytes.remaining()));
                let mut prev_hour = i64::from(head.after);
                let mut held_total = 0usize;
                for _ in 0..groups {
                    let delta = bytes.zigzag()?;
                    let hour = prev_hour.checked_add(delta).ok_or_else(|| bad("names an hour out of range"))?;
                    if hour <= prev_hour {
                        return Err(bad("holds hours out of order"));
                    }
                    let held = bytes.count()?;
                    let at = Hour::try_from(hour).map_err(|_| bad("names an hour out of range"))?;
                    if at <= head.after || at > head.through {
                        return Err(bad("holds a change outside its part"));
                    }
                    prev_hour = hour;
                    held_total = held_total.checked_add(held).ok_or_else(|| bad("holds more changes than its entry"))?;
                    if held_total > count {
                        return Err(bad("holds more changes than its entry"));
                    }
                    self.groups.push((at, held));
                }
                if held_total != count {
                    return Err(bad("holds another number of changes than its entry"));
                }
                let mut key_deltas = Vec::with_capacity(count.min(bytes.remaining()));
                bytes.unpack_varint(count, &mut key_deltas)?;
                self.ordinals.reserve(count);
                let mut at = 0usize;
                for &(_, held) in &self.groups {
                    let mut key = 0u64;
                    for &delta in &key_deltas[at..at + held] {
                        key = key.checked_add(delta).ok_or_else(|| bad("names a key out of range"))?;
                        self.ordinals.push(Ordinal::try_from(key).map_err(|_| bad("names a key out of range"))?);
                    }
                    at += held;
                }
                let planed = bytes.u8()? != 0;
                self.planed = planed;
                let numbered_count = if planed {
                    let plane_slice = bytes.raw(plane_bytes(count))?;
                    self.states.reserve(count);
                    for i in 0..count {
                        self.states.push((plane_slice[i / 4] >> ((i % 4) * 2)) & 3);
                    }
                    numbered(plane_slice, count)
                } else {
                    count
                };
                let num_mode = bytes.u8()?;
                self.numbers.reserve(numbered_count.min(bytes.remaining()));
                match num_mode {
                    NUM_PACKED => bytes.unpack_signed(numbered_count, &mut self.numbers)?,
                    NUM_VARINT_D1 => bytes.unpack_zigzag_varint(numbered_count, &mut self.numbers)?,
                    NUM_VARINT_D2 => {
                        bytes.unpack_zigzag_varint(numbered_count, &mut self.numbers)?;
                        let mut prev: HashMap<Ordinal, i64> = HashMap::new();
                        let mut ni = 0usize;
                        for i in 0..count {
                            let state = if planed { self.states[i] } else { VALUE };
                            if carries(state) {
                                let ord = self.ordinals[i];
                                if state == VALUE {
                                    let entry = prev.entry(ord).or_insert(0);
                                    let d1 = entry.wrapping_add(self.numbers[ni]);
                                    *entry = d1;
                                    self.numbers[ni] = d1;
                                } else {
                                    prev.insert(ord, 0);
                                }
                                ni += 1;
                            } else {
                                prev.insert(self.ordinals[i], 0);
                            }
                        }
                    }
                    _ => return Err(bad("names an unknown number encoding")),
                }
                if kind == ColumnKind::Bytes {
                    let edit_mode = bytes.u8()?;
                    let value_edits = if planed {
                        self.states.iter().filter(|&&s| s == VALUE).count()
                    } else {
                        count
                    };
                    match edit_mode {
                        EDITS_INLINE => {
                            let rest = bytes.raw(bytes.remaining())?;
                            self.edits.extend_from_slice(rest);
                        }
                        EDITS_DICT => {
                            let dict_len = bytes.count()?;
                            self.dict_spans.reserve(dict_len.min(bytes.remaining()));
                            for _ in 0..dict_len {
                                let blob = bytes.blob()?;
                                let start = u32::try_from(self.dict_blob.len()).map_err(|_| bad("dictionary exceeds 4 GiB"))?;
                                let len = u32::try_from(blob.len()).map_err(|_| bad("dictionary entry exceeds 4 GiB"))?;
                                self.dict_blob.extend_from_slice(blob);
                                self.dict_spans.push((start, len));
                            }
                            let mut ids = Vec::with_capacity(value_edits.min(bytes.remaining()));
                            bytes.unpack_varint(value_edits, &mut ids)?;
                            self.dict_ids.reserve(ids.len());
                            for id in ids {
                                let idx = usize::try_from(id).ok().filter(|&i| i < dict_len).ok_or_else(|| bad("names a dictionary entry out of range"))?;
                                self.dict_ids.push(idx as u32);
                            }
                            self.dict_fronts.reserve(value_edits.min(bytes.remaining()));
                            bytes.unpack_varint(value_edits, &mut self.dict_fronts)?;
                            self.dict_backs.reserve(value_edits.min(bytes.remaining()));
                            bytes.unpack_varint(value_edits, &mut self.dict_backs)?;
                            self.use_dict = true;
                        }
                        _ => return Err(bad("names an unknown byte edit encoding")),
                    }
                }
                bytes.finish("an epoch's change run")?;
                Ok(())
            }
            RUN_KEY_MAJOR_D1 | RUN_KEY_MAJOR_D2 => {
                if kind != ColumnKind::Number {
                    return Err(bad("uses key-major layout on a non-number column"));
                }
                let use_d2 = mode == RUN_KEY_MAJOR_D2;
                let num_chunks = bytes.count()?;
                let mut meta = Vec::with_capacity(num_chunks.min(bytes.remaining()));
                let mut total = 0usize;
                for _ in 0..num_chunks {
                    let c_count = bytes.count()?;
                    let c_len = bytes.count()?;
                    total = total.checked_add(c_count).ok_or_else(|| bad("overflows change count"))?;
                    meta.push((c_count, c_len));
                }
                if total != count {
                    return Err(bad("holds another number of changes than its entry"));
                }
                let mut kept_entries: Vec<(Hour, Ordinal, u8, i64)> = Vec::new();
                let mut any_marked = false;
                for (chunk_idx, &(c_count, c_len)) in meta.iter().enumerate() {
                    let slice = bytes.raw(c_len)?;
                    if c_count == 0 {
                        if !slice.is_empty() {
                            return Err(bad("has bytes in an empty chunk"));
                        }
                        continue;
                    }
                    if let Some(range) = filter
                        && !(range.start as usize..range.end as usize).contains(&chunk_idx)
                    {
                        continue;
                    }
                    let mut cb = Bytes::new(slice);
                    let active_keys = cb.count()?;
                    let base_ord = chunk_idx
                        .checked_mul(CHUNK)
                        .and_then(|v| Ordinal::try_from(v).ok())
                        .ok_or_else(|| bad("names a chunk out of range"))?;
                    let mut key_counts = Vec::with_capacity(active_keys.min(c_count).min(cb.remaining()));
                    let mut ord = base_ord;
                    let mut key_total = 0usize;
                    for j in 0..active_keys {
                        let delta = cb.varint_u32()?;
                        ord = if j == 0 {
                            base_ord.checked_add(delta).ok_or_else(|| bad("names a key out of range"))?
                        } else {
                            ord.checked_add(delta).ok_or_else(|| bad("names a key out of range"))?
                        };
                        if (ord - base_ord) as usize >= CHUNK {
                            return Err(bad("names a key outside its chunk"));
                        }
                        let kcnt = cb.count()?;
                        if kcnt == 0 {
                            return Err(bad("names an active key with no changes"));
                        }
                        key_total = key_total.checked_add(kcnt).ok_or_else(|| bad("overflows chunk count"))?;
                        key_counts.push((ord, kcnt));
                    }
                    if key_total != c_count {
                        return Err(bad("holds another number of chunk changes than its header"));
                    }
                    let c_marked = cb.u8()? != 0;
                    any_marked |= c_marked;
                    let c_plane = if c_marked { cb.raw(plane_bytes(c_count))? } else { &[] };
                    let mut hours_out = Vec::with_capacity(c_count.min(cb.remaining()));
                    let mut states_out = Vec::with_capacity(c_count.min(cb.remaining()));
                    let mut ci = 0usize;
                    for &(_, kcnt) in &key_counts {
                        let mut prev_h = i64::from(head.after);
                        let mut prev_hd = 1i64;
                        for _ in 0..kcnt {
                            let hdd = cb.zigzag()?;
                            let hd = prev_hd.checked_add(hdd).ok_or_else(|| bad("names an hour out of range"))?;
                            let h_i64 = prev_h.checked_add(hd).ok_or_else(|| bad("names an hour out of range"))?;
                            let h = Hour::try_from(h_i64).map_err(|_| bad("names an hour out of range"))?;
                            if h <= head.after || h > head.through || h_i64 <= prev_h {
                                return Err(bad("holds a change outside its part or out of hour order"));
                            }
                            prev_h = h_i64;
                            prev_hd = hd;
                            hours_out.push(h);
                            let st = if c_marked { (c_plane[ci / 4] >> ((ci % 4) * 2)) & 3 } else { VALUE };
                            states_out.push(st);
                            ci += 1;
                        }
                    }
                    kept_entries.reserve(c_count);
                    let mut pos = 0usize;
                    for &(kord, kcnt) in &key_counts {
                        let mut prev_d1 = 0i64;
                        for _ in 0..kcnt {
                            let st = states_out[pos];
                            let val = if carries(st) {
                                let raw_v = cb.zigzag()?;
                                if use_d2 {
                                    if st == VALUE {
                                        let d1 = prev_d1.wrapping_add(raw_v);
                                        prev_d1 = d1;
                                        d1
                                    } else {
                                        prev_d1 = 0;
                                        raw_v
                                    }
                                } else {
                                    raw_v
                                }
                            } else {
                                prev_d1 = 0;
                                0
                            };
                            kept_entries.push((hours_out[pos], kord, st, val));
                            pos += 1;
                        }
                    }
                    cb.finish("a key-major change chunk")?;
                }
                bytes.finish("an epoch's change run")?;
                if kept_entries.is_empty() {
                    self.planed = false;
                    return Ok(());
                }
                let n = kept_entries.len();
                let span_i64 = i64::from(head.through) - i64::from(head.after);
                let use_counting = span_i64 > 0
                    && usize::try_from(span_i64).is_ok_and(|s| s <= n.saturating_mul(4).max(4096));
                if use_counting {
                    let span = span_i64 as usize;
                    let mut counts = vec![0u32; span];
                    for &(h, _, _, _) in &kept_entries {
                        let slot = (h - head.after - 1) as usize;
                        counts[slot] += 1;
                    }
                    let mut offsets = vec![0usize; span];
                    let mut acc = 0usize;
                    for (slot, &c) in counts.iter().enumerate() {
                        if c > 0 {
                            self.groups.push((head.after + 1 + slot as Hour, c as usize));
                            offsets[slot] = acc;
                            acc += c as usize;
                        }
                    }
                    self.ordinals.resize(n, 0);
                    self.planed = any_marked;
                    let mut tmp_vals = vec![0i64; n];
                    if any_marked {
                        self.states.resize(n, VALUE);
                    }
                    for (h, ord, st, val) in kept_entries {
                        let slot = (h - head.after - 1) as usize;
                        let dst = offsets[slot];
                        offsets[slot] = dst + 1;
                        self.ordinals[dst] = ord;
                        if any_marked {
                            self.states[dst] = st;
                        }
                        tmp_vals[dst] = val;
                    }
                    if any_marked {
                        self.numbers.reserve(n);
                        for i in 0..n {
                            if carries(self.states[i]) {
                                self.numbers.push(tmp_vals[i]);
                            }
                        }
                    } else {
                        self.numbers = tmp_vals;
                    }
                } else {
                    kept_entries.sort_unstable_by_key(|&(h, ord, _, _)| (h, ord));
                    self.ordinals.reserve(n);
                    self.planed = any_marked;
                    if any_marked {
                        self.states.reserve(n);
                    }
                    self.numbers.reserve(n);
                    let mut i = 0usize;
                    while i < n {
                        let h = kept_entries[i].0;
                        let start = i;
                        while i < n && kept_entries[i].0 == h {
                            let (_, ord, st, val) = kept_entries[i];
                            self.ordinals.push(ord);
                            if any_marked {
                                self.states.push(st);
                                if carries(st) {
                                    self.numbers.push(val);
                                }
                            } else {
                                self.numbers.push(val);
                            }
                            i += 1;
                        }
                        self.groups.push((h, i - start));
                    }
                }
                Ok(())
            }
            _ => Err(bad("names an unknown change run mode")),
        }
    }
}

#[derive(Debug, Default)]
struct Scratch {
    groups: Vec<(Hour, usize)>,
    ordinals: Vec<Ordinal>,
    states: Vec<u8>,
    deltas: Vec<i64>,
    values: Vec<i64>,
    bytes_buf: Vec<u8>,
}

thread_local! {
    static CURSOR_SCRATCH: std::cell::Cell<Scratch> = std::cell::Cell::new(Scratch::default());
}

#[derive(Debug)]
pub struct EpochCursor<P> {
    parts: Vec<P>,
    heads: Vec<PartHead>,
    part_count: usize,
    streaming: bool,
    chunks: Option<ChunkRange>,
    first: Hour,
    keys: usize,
    snapshot: Range<usize>,
    prior: Prior,
    part: usize,
    run: Run,
    through: Hour,
    decoded: u64,
}

impl<P> Default for EpochCursor<P> {
    fn default() -> Self {
        EpochCursor { parts: Vec::new(), heads: Vec::new(), part_count: 0, streaming: false, chunks: None, first: 0, keys: 0, snapshot: 0..0, prior: Prior::new(), part: 0, run: Run::default(), through: 0, decoded: 0 }
    }
}

impl<P: AsRef<[u8]>> EpochCursor<P> {
    pub fn open<S: EpochSink + ?Sized>(parts: Vec<P>, sink: &mut S) -> Result<EpochCursor<P>, Refused> {
        let mut cursor = EpochCursor { parts, ..EpochCursor::default() };
        cursor.reopen(sink)?;
        Ok(cursor)
    }

    pub fn parts_mut(&mut self) -> &mut Vec<P> {
        &mut self.parts
    }

    pub fn reopen<S: EpochSink + ?Sized>(&mut self, sink: &mut S) -> Result<(), Refused> {
        let (head, rest) = self.parts.split_first().ok_or_else(|| Refused::damaged("an epoch", "names no parts"))?;
        let mut bytes = open_section(SectionKind::Epoch, head.as_ref())?;
        let kind = ColumnKind::from_tag(bytes.u8()?).ok_or_else(|| Refused::damaged("an epoch", "names an unknown column kind"))?;
        let first = bytes.hour()?;
        let span = bytes.varint_u32()?;
        let through = Hour::try_from(i64::from(first) + i64::from(span)).map_err(|_| Refused::damaged("an epoch", "ends out of range"))?;
        let keys = bytes.count()?;
        let count = bytes.count()?;
        let snapshot_bytes = bytes.count()?;
        if keys > snapshot_bytes.saturating_mul(CHUNK).saturating_add(CHUNK) || count > bytes.remaining().saturating_mul(8) {
            return Err(Refused::damaged("an epoch", "counts more keys or changes than its bytes can hold"));
        }
        let snapshot = bytes.at();
        bytes.raw(snapshot_bytes)?;
        let snapshot = snapshot..bytes.at();
        let heads = &mut self.heads;
        heads.clear();
        heads.push(PartHead { start: bytes.at(), after: first, through, count });
        let mut last = through;
        for part in rest {
            let mut bytes = open_section(SectionKind::EpochPart, part.as_ref())?;
            let part_kind = ColumnKind::from_tag(bytes.u8()?).ok_or_else(|| Refused::damaged("an epoch's part", "names an unknown column kind"))?;
            let after = bytes.hour()?;
            let span = bytes.varint_u32()?;
            let through = Hour::try_from(i64::from(after) + i64::from(span)).map_err(|_| Refused::damaged("an epoch's part", "ends out of range"))?;
            let count = bytes.count()?;
            if part_kind != kind || after != last || count > bytes.remaining().saturating_mul(8) {
                return Err(Refused::damaged("an epoch's part", format!("does not continue the epoch of hour {first} from hour {last}")));
            }
            heads.push(PartHead { start: bytes.at(), after, through, count });
            last = through;
        }
        self.prior.kind = kind;
        self.first = first;
        self.keys = keys;
        self.snapshot = snapshot;
        self.part_count = self.heads.len();
        self.streaming = false;
        self.restart(sink)
    }

    pub fn kind(&self) -> ColumnKind {
        self.prior.kind
    }

    pub fn first(&self) -> Hour {
        self.first
    }

    pub fn last(&self) -> Hour {
        self.heads.last().map_or(self.first, |head| head.through)
    }

    pub fn keys(&self) -> usize {
        self.keys
    }

    pub fn current_cell(&self, ordinal: Ordinal) -> Cell<'_> {
        let at = ordinal as usize;
        if at >= self.prior.states.len() {
            return Cell::Absent;
        }
        self.prior.cell(at)
    }

    pub fn changes(&self) -> usize {
        self.heads.iter().map(|head| head.count).sum()
    }

    pub fn through(&self) -> Hour {
        self.through
    }

    pub fn decoded(&self) -> u64 {
        self.decoded
    }

    pub fn next_change(&self) -> Option<Hour> {
        self.run.groups.get(self.run.group).map(|&(hour, _)| hour).or_else(|| {
            (self.part + 1 < self.part_count).then(|| self.heads[self.part].through.saturating_add(1))
        })
    }

    pub fn done(&self) -> bool {
        self.part + 1 == self.part_count && self.run.group == self.run.groups.len()
    }

    pub fn held(&self) -> usize {
        let parts: usize = self.parts.iter().map(|part| part.as_ref().len()).sum();
        let prior = &self.prior;
        let prior = prior.numbers.capacity() * 8 + prior.states.capacity() + prior.heap.capacity() + prior.spans.capacity() * 8 + prior.dense.capacity() * 8;
        let run = self.run.held_bytes() + self.heads.capacity() * std::mem::size_of::<PartHead>();
        parts + prior + run + std::mem::size_of::<Self>()
    }

    pub fn restart<S: EpochSink + ?Sized>(&mut self, sink: &mut S) -> Result<(), Refused> {
        let head = self.heads[0];
        let keys = self.keys;
        sink.begin(self.prior.kind, self.first, head.through, keys, head.count)?;
        let raw = self.parts[0].as_ref();
        let prior = &mut self.prior;
        prior.numbers.clear();
        prior.states.clear();
        prior.heap.clear();
        prior.spans.clear();
        prior.dead = 0;
        let mut snapshot = Bytes::new(&raw[self.snapshot.clone()]);
        prior.decode_snapshot_chunks(&mut snapshot, keys, self.chunks.as_ref())?;
        snapshot.finish("an epoch's snapshot")?;
        if sink.provides_prior() {
            prior.emit_snapshot_owned(keys, sink)?;
            *prior = Prior { kind: prior.kind, ..Prior::new() };
        } else {
            prior.emit_snapshot(keys, sink)?;
        }
        self.part = 0;
        self.through = self.first;
        self.run.parse(raw, self.prior.kind, head, self.chunks.as_ref())?;
        self.finish_part()
    }

    pub fn advance<S: EpochSink + ?Sized>(&mut self, upto: Hour, sink: &mut S) -> Result<(), Refused> {
        loop {
            while let Some(&(hour, _)) = self.run.groups.get(self.run.group) {
                if hour > upto {
                    self.through = self.through.max(upto);
                    return Ok(());
                }
                self.group(upto, sink)?;
            }
            match self.heads.get(self.part + 1) {
                Some(&head) if upto > self.heads[self.part].through => {
                    self.part += 1;
                    sink.part(head.after, head.through, head.count)?;
                    self.run.parse(self.parts[self.part].as_ref(), self.prior.kind, head, self.chunks.as_ref())?;
                    self.finish_part()?;
                }
                _ => break,
            }
        }
        self.through = self.through.max(upto);
        Ok(())
    }

    pub fn current_part_bounds(&self) -> (Hour, Hour, usize) {
        let head = self.heads[self.part];
        (head.after, head.through, head.count)
    }

    fn finish_part(&self) -> Result<(), Refused> {
        check_part_end(self.part, &self.run)
    }

    fn group<S: EpochSink + ?Sized>(&mut self, upto: Hour, sink: &mut S) -> Result<(), Refused> {
        let ord_range = self.chunks.as_ref().map(|range| ((range.start as usize).saturating_mul(CHUNK), (range.end as usize).saturating_mul(CHUNK)));
        CURSOR_SCRATCH.with(|buffer| {
            let mut scratch = buffer.take();
            let result = decode_group(self.part, &mut self.run, &mut self.prior, &mut scratch, &mut self.decoded, upto, ord_range, sink);
            buffer.set(scratch);
            result
        })
    }
}

fn check_part_end(part: usize, run: &Run) -> Result<(), Refused> {
    if run.group < run.groups.len() {
        return Ok(());
    }
    let what = if part == 0 { "an epoch" } else { "an epoch's part" };
    if run.use_dict {
        if run.dict_at == run.dict_ids.len() {
            return Ok(());
        }
        return Err(Refused::damaged(what, "has unread byte edits after its end"));
    }
    if run.edits_at == run.edits.len() {
        return Ok(());
    }
    Err(Refused::damaged(what, format!("has {} bytes after its end", run.edits.len().saturating_sub(run.edits_at))))
}

fn decode_group<S: EpochSink + ?Sized>(
    part: usize,
    run: &mut Run,
    prior: &mut Prior,
    scratch: &mut Scratch,
    decoded: &mut u64,
    upto: Hour,
    ord_range: Option<(usize, usize)>,
    sink: &mut S,
) -> Result<(), Refused> {
    let bad = |detail: &'static str| Refused::damaged("an epoch's change run", detail);
    let (_, mut held) = run.groups[run.group];
    let start = run.at;
    let mut end = run.group + 1;
    let sink_prior = sink.provides_prior();
    while let Some(&(at, more)) = run.groups.get(end) {
        if at > upto || held >= BATCH {
            break;
        }
        held += more;
        end += 1;
    }
    let planed = run.planed;
    match prior.kind {
        ColumnKind::Number => {
            let Scratch { groups: kept_groups, ordinals: kept_ords, states, deltas: kept_deltas, values, .. } = scratch;
            let raw_ordinals = &run.ordinals[start..start + held];
            let needs_filter = ord_range.is_some_and(|(lo, hi)| raw_ordinals.iter().any(|&ord| (ord as usize) < lo || (ord as usize) >= hi));
            let (groups_slice, ordinals_slice, states_slice, deltas_slice) = if needs_filter {
                let (lo, hi) = ord_range.expect("checked");
                kept_groups.clear();
                kept_ords.clear();
                states.clear();
                kept_deltas.clear();
                let mut offset = 0usize;
                for &(hour, count) in &run.groups[run.group..end] {
                    let mut kept = 0usize;
                    for i in 0..count {
                        let idx = start + offset + i;
                        let ord = run.ordinals[idx];
                        let st = if planed { run.states[idx] } else { VALUE };
                        let has_num = carries(st);
                        let raw_val = if has_num {
                            let v = run.numbers[run.numbers_read];
                            run.numbers_read += 1;
                            v
                        } else {
                            0
                        };
                        let ord_usize = ord as usize;
                        if ord_usize >= lo && ord_usize < hi {
                            kept_ords.push(ord);
                            states.push(st);
                            if has_num {
                                kept_deltas.push(raw_val);
                            }
                            kept += 1;
                        }
                    }
                    if kept > 0 {
                        kept_groups.push((hour, kept));
                    }
                    offset += count;
                }
                (kept_groups.as_slice(), kept_ords.as_slice(), states.as_slice(), kept_deltas.as_slice())
            } else {
                let st_slice = if planed {
                    &run.states[start..start + held]
                } else {
                    states.clear();
                    states.resize(held, VALUE);
                    states.as_slice()
                };
                let numbered = if planed { st_slice.iter().filter(|&&state| carries(state)).count() } else { held };
                let num_slice = &run.numbers[run.numbers_read..run.numbers_read + numbered];
                run.numbers_read += numbered;
                (&run.groups[run.group..end], raw_ordinals, st_slice, num_slice)
            };
            if !ordinals_slice.is_empty() {
                if !sink_prior {
                    let top = ordinals_slice.iter().copied().max().unwrap_or(0) as usize;
                    if top >= prior.numbers.len() {
                        prior.numbers.resize(top + 1, 0);
                        prior.states.resize(top + 1, ABSENT);
                    }
                }
                if sink_prior {
                    sink.number_deltas(groups_slice, ordinals_slice, states_slice, deltas_slice)?;
                } else {
                    values.clear();
                    if planed {
                        let mut delta = deltas_slice.iter();
                        for (&ordinal, &state) in ordinals_slice.iter().zip(states_slice.iter()) {
                            let ordinal = ordinal as usize;
                            let raw = if carries(state) { delta.next().copied().unwrap_or(0) } else { 0 };
                            let number = if state == VALUE && prior.states[ordinal] == VALUE { prior.numbers[ordinal].wrapping_add(raw) } else { raw };
                            prior.numbers[ordinal] = number;
                            prior.states[ordinal] = state;
                            values.push(number);
                        }
                    } else {
                        for (&ordinal, &raw) in ordinals_slice.iter().zip(deltas_slice.iter()) {
                            let ordinal = ordinal as usize;
                            let number = if prior.states[ordinal] == VALUE { prior.numbers[ordinal].wrapping_add(raw) } else { raw };
                            prior.numbers[ordinal] = number;
                            prior.states[ordinal] = VALUE;
                            values.push(number);
                        }
                    }
                    sink.number_run(groups_slice, ordinals_slice, states_slice, values)?;
                }
            }
        }
        ColumnKind::Bytes => {
            let Scratch { bytes_buf, .. } = scratch;
            let use_dict = run.use_dict;
            let mut edits = Bytes::new(if use_dict { &[] } else { &run.edits[run.edits_at..] });
            let mut offset = 0usize;
            for &(hour, count) in &run.groups[run.group..end] {
                for i in 0..count {
                    let at = start + offset + i;
                    let key = run.ordinals[at] as usize;
                    let state = if planed { run.states[at] } else { VALUE };
                    let raw = if carries(state) {
                        let v = run.numbers[run.numbers_read];
                        run.numbers_read += 1;
                        v
                    } else {
                        0
                    };
                    if let Some((lo, hi)) = ord_range
                        && (key < lo || key >= hi)
                    {
                        if state == VALUE {
                            if use_dict {
                                if run.dict_at >= run.dict_ids.len() {
                                    return Err(bad("lacks a byte edit"));
                                }
                                run.dict_at += 1;
                            } else {
                                let _ = edits.count()?;
                                let _ = edits.count()?;
                                let _ = edits.blob()?;
                            }
                        }
                        continue;
                    }
                    let mut next_edit = || -> Result<(usize, usize, &[u8]), Refused> {
                        if use_dict {
                            let di = run.dict_at;
                            if di >= run.dict_ids.len() {
                                return Err(bad("lacks a byte edit"));
                            }
                            run.dict_at += 1;
                            let keep_front = usize::try_from(run.dict_fronts[di]).map_err(|_| bad("keeps more of a value than it held"))?;
                            let keep_back = usize::try_from(run.dict_backs[di]).map_err(|_| bad("keeps more of a value than it held"))?;
                            let (ds, dl) = run.dict_spans[run.dict_ids[di] as usize];
                            let middle = &run.dict_blob[ds as usize..(ds + dl) as usize];
                            Ok((keep_front, keep_back, middle))
                        } else {
                            let keep_front = edits.count()?;
                            let keep_back = edits.count()?;
                            let middle = edits.blob()?;
                            Ok((keep_front, keep_back, middle))
                        }
                    };
                    if sink_prior {
                        let ordinal = key as Ordinal;
                        let cell = match State::from_bits(state) {
                            State::Value => {
                                let (keep_front, keep_back, middle) = next_edit()?;
                                let prev = sink.prior_bytes(ordinal).unwrap_or(&[]);
                                if keep_front.checked_add(keep_back).is_none_or(|sum| sum > prev.len()) {
                                    return Err(bad("keeps more of a value than it held"));
                                }
                                bytes_buf.clear();
                                bytes_buf.extend_from_slice(&prev[..keep_front]);
                                bytes_buf.extend_from_slice(middle);
                                bytes_buf.extend_from_slice(&prev[prev.len() - keep_back..]);
                                Cell::Value(Value::Bytes(bytes_buf))
                            }
                            State::Missing => Cell::Missing(reason_of(raw)),
                            State::Unrecorded => Cell::Unrecorded,
                            State::Absent => Cell::Absent,
                        };
                        sink.change(hour, ordinal, cell)?;
                        continue;
                    }
                    if key >= prior.numbers.len() {
                        prior.numbers.resize(key + 1, 0);
                        prior.states.resize(key + 1, ABSENT);
                    }
                    let (old_start, old_len) = if prior.states[key] == VALUE {
                        prior.spans.get(prior.numbers[key] as usize).copied().unwrap_or((0, 0))
                    } else {
                        (0, 0)
                    };
                    let number = if state != VALUE {
                        raw
                    } else {
                        let (keep_front, keep_back, middle) = next_edit()?;
                        if keep_front.checked_add(keep_back).is_none_or(|sum| sum > old_len as usize) {
                            return Err(bad("keeps more of a value than it held"));
                        }
                        let begin = prior.heap.len();
                        let start = old_start as usize;
                        let end = start + old_len as usize;
                        prior.heap.extend_from_within(start..start + keep_front);
                        prior.heap.extend_from_slice(middle);
                        prior.heap.extend_from_within(end - keep_back..end);
                        prior.spans.push((begin as u32, (prior.heap.len() - begin) as u32));
                        (prior.spans.len() - 1) as i64
                    };
                    if prior.states[key] == VALUE {
                        prior.dead = prior.dead.saturating_add(old_len as usize);
                    }
                    prior.numbers[key] = number;
                    prior.states[key] = state;
                    sink.change(hour, key as Ordinal, prior.cell(key))?;
                    if prior.dead >= 64 * 1024 && prior.dead.saturating_mul(2) > prior.heap.len() {
                        prior.compact();
                    }
                }
                offset += count;
            }
            if !use_dict {
                run.edits_at += edits.at();
            }
        }
    }
    run.at += held;
    run.group = end;
    *decoded += held as u64;
    check_part_end(part, run)
}

impl EpochCursor<Vec<u8>> {
    pub fn reopen_streaming<S: EpochSink + ?Sized>(
        &mut self,
        part_count: usize,
        mut load_part: impl FnMut(usize, &mut Vec<u8>) -> Result<(), Refused>,
        sink: &mut S,
    ) -> Result<(), Refused> {
        if part_count == 0 {
            return Err(Refused::damaged("an epoch", "names no parts"));
        }
        self.parts.truncate(1);
        if self.parts.is_empty() {
            self.parts.push(Vec::new());
        }
        load_part(0, &mut self.parts[0])?;
        self.reopen(sink)?;
        self.part_count = part_count;
        self.streaming = true;
        if self.run.group == self.run.groups.len() {
            self.parts[0] = Vec::new();
        }
        Ok(())
    }

    pub fn restart_streaming<S: EpochSink + ?Sized>(
        &mut self,
        load_part: impl FnMut(usize, &mut Vec<u8>) -> Result<(), Refused>,
        sink: &mut S,
    ) -> Result<(), Refused> {
        if !self.streaming {
            return self.restart(sink);
        }
        if self.part != 0 || self.parts[0].is_empty() {
            return self.reopen_streaming(self.part_count, load_part, sink);
        }
        self.restart(sink)
    }

    pub fn advance_streaming<S: EpochSink + ?Sized>(
        &mut self,
        upto: Hour,
        mut load_part: impl FnMut(usize, &mut Vec<u8>) -> Result<(), Refused>,
        mut check_part: impl FnMut(usize, Hour, Hour, usize) -> Result<(), Refused>,
        sink: &mut S,
    ) -> Result<(), Refused> {
        if !self.streaming {
            return self.advance(upto, sink);
        }
        loop {
            while let Some(&(hour, _)) = self.run.groups.get(self.run.group) {
                if hour > upto {
                    self.through = self.through.max(upto);
                    return Ok(());
                }
                self.group(upto, sink)?;
            }
            if !self.parts[0].is_empty() {
                self.finish_part()?;
                self.parts[0] = Vec::new();
            }
            if self.part + 1 < self.part_count && upto > self.heads[self.part].through {
                let next_part = self.part + 1;
                let prev_through = self.heads[self.part].through;
                load_part(next_part, &mut self.parts[0])?;
                let mut bytes = open_section(SectionKind::EpochPart, &self.parts[0])?;
                let part_kind = ColumnKind::from_tag(bytes.u8()?).ok_or_else(|| Refused::damaged("an epoch's part", "names an unknown column kind"))?;
                let after = bytes.hour()?;
                let span = bytes.varint_u32()?;
                let through = Hour::try_from(i64::from(after) + i64::from(span)).map_err(|_| Refused::damaged("an epoch's part", "ends out of range"))?;
                let count = bytes.count()?;
                if part_kind != self.prior.kind || after != prev_through || count > bytes.remaining().saturating_mul(8) {
                    return Err(Refused::damaged("an epoch's part", format!("does not continue the epoch of hour {} from hour {prev_through}", self.first)));
                }
                check_part(next_part, after, through, count)?;
                let head = PartHead { start: bytes.at(), after, through, count };
                self.heads.push(head);
                self.part = next_part;
                sink.part(head.after, head.through, head.count)?;
                self.run.parse(&self.parts[0], self.prior.kind, head, self.chunks.as_ref())?;
                self.finish_part()?;
                if self.run.group == self.run.groups.len() {
                    self.parts[0] = Vec::new();
                }
            } else {
                break;
            }
        }
        self.through = self.through.max(upto);
        Ok(())
    }
}

pub fn decode_parts_streaming<S: EpochSink + ?Sized>(
    part_count: usize,
    upto: Hour,
    chunks: Option<ChunkRange>,
    mut read_part: impl FnMut(usize, &mut Vec<u8>) -> Result<(), Refused>,
    sink: &mut S,
) -> Result<Hour, Refused> {
    let mut cursor = EpochCursor { chunks, ..EpochCursor::default() };
    cursor.reopen_streaming(part_count, &mut read_part, sink)?;
    cursor.advance_streaming(upto, read_part, |_, _, _, _| Ok(()), sink)?;
    let last = cursor.last();
    sink.end(last)?;
    Ok(last)
}

pub fn decode_parts_into<S: EpochSink + ?Sized>(parts: &[&[u8]], chunks: ChunkRange, sink: &mut S) -> Result<(), Refused> {
    debug_assert!(chunks.start <= chunks.end, "a chunk range runs forward");
    let filter = (chunks != (0..u32::MAX)).then_some(chunks);
    let mut cursor = EpochCursor { parts: parts.to_vec(), chunks: filter, ..EpochCursor::default() };
    cursor.reopen(sink)?;
    cursor.advance(Hour::MAX, sink)?;
    sink.end(cursor.last())
}

pub(crate) struct EpochBuild {
    epoch: Epoch,
    snapshot: Vec<u8>,
    changes: Vec<u8>,
}

impl Default for EpochBuild {
    fn default() -> Self {
        EpochBuild {
            epoch: Epoch {
                kind: ColumnKind::Number,
                first: 0,
                last: 0,
                chunks: 0..0,
                snapshot: Snapshot::default(),
                changes: Changes::default(),
                days: Vec::new(),
                heap: Vec::new(),
                spans: Vec::new(),
            },
            snapshot: Vec::new(),
            changes: Vec::new(),
        }
    }
}

impl EpochBuild {
    fn number(&mut self, cell: Cell<'_>) -> (u8, i64) {
        match cell {
            Cell::Value(Value::Number(number)) => (VALUE, number),
            Cell::Value(Value::Bytes(bytes)) => (VALUE, self.epoch.push_bytes(bytes)),
            Cell::Missing(reason) => (State::Missing as u8, reason_slot(reason)),
            Cell::Unrecorded => (State::Unrecorded as u8, 0),
            Cell::Absent => (ABSENT, 0),
        }
    }

    pub(crate) fn finish(self) -> Epoch {
        let EpochBuild { mut epoch, snapshot, changes } = self;
        epoch.snapshot.states = snapshot.iter().any(|&state| state != VALUE).then_some(snapshot);
        epoch.changes.states = changes.iter().any(|&state| state != VALUE).then_some(changes);
        epoch.index_days();
        epoch
    }
}

impl EpochSink for EpochBuild {
    fn begin(&mut self, kind: ColumnKind, first: Hour, through: Hour, keys: usize, changes: usize) -> Result<(), Refused> {
        let epoch = &mut self.epoch;
        epoch.kind = kind;
        epoch.first = first;
        epoch.last = through;
        epoch.chunks = chunks_of(keys);
        epoch.snapshot.numbers.reserve(keys);
        self.snapshot.reserve(keys);
        epoch.changes.hours.reserve(changes);
        epoch.changes.keys.reserve(changes);
        epoch.changes.numbers.reserve(changes);
        self.changes.reserve(changes);
        Ok(())
    }

    fn snapshot(&mut self, _ordinal: Ordinal, cell: Cell<'_>) -> Result<(), Refused> {
        let (state, number) = self.number(cell);
        self.epoch.snapshot.numbers.push(number);
        self.snapshot.push(state);
        Ok(())
    }

    fn part(&mut self, _after: Hour, through: Hour, changes: usize) -> Result<(), Refused> {
        self.epoch.last = through;
        self.epoch.changes.hours.reserve(changes);
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: Ordinal, cell: Cell<'_>) -> Result<(), Refused> {
        let (state, number) = self.number(cell);
        let changes = &mut self.epoch.changes;
        changes.hours.push(hour);
        changes.keys.push(ordinal);
        changes.numbers.push(number);
        self.changes.push(state);
        Ok(())
    }

    fn snapshot_numbers(&mut self, states: &[u8], numbers: &[i64]) -> Result<(), Refused> {
        self.epoch.snapshot.numbers.extend_from_slice(numbers);
        self.snapshot.extend_from_slice(states);
        Ok(())
    }

    fn numbers(&mut self, hour: Hour, ordinals: &[Ordinal], states: &[u8], values: &[i64]) -> Result<(), Refused> {
        let changes = &mut self.epoch.changes;
        changes.hours.resize(changes.hours.len() + ordinals.len(), hour);
        changes.keys.extend_from_slice(ordinals);
        changes.numbers.extend_from_slice(values);
        self.changes.extend_from_slice(states);
        Ok(())
    }

    fn end(&mut self, last: Hour) -> Result<(), Refused> {
        self.epoch.last = self.epoch.last.max(last);
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct ChangeRun {
    first: Hour,
    groups: Vec<(Hour, u32)>,
    keys: Vec<Ordinal>,
    states: Vec<u8>,
    marked: bool,
    numbers: Vec<i64>,
    edits: Out,
}

impl ChangeRun {
    pub fn new(first: Hour) -> ChangeRun {
        ChangeRun { first, groups: Vec::new(), keys: Vec::new(), states: Vec::new(), marked: false, numbers: Vec::new(), edits: Out::new() }
    }

    pub(crate) fn memory_bytes(&self) -> usize {
        self.groups.capacity() * size_of::<(Hour, u32)>()
            + self.keys.capacity() * size_of::<Ordinal>()
            + self.states.capacity()
            + self.numbers.capacity() * 8
            + self.edits.bytes.capacity()
    }

    pub fn first(&self) -> Hour {
        self.first
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn buffered_bytes(&self) -> usize {
        self.memory_bytes()
    }

    pub fn push(&mut self, hour: Hour, key: Ordinal, cell: Cell<'_>, prior: Cell<'_>) {
        debug_assert!(hour > self.first, "a change run holds hours after its snapshot");
        match self.groups.last_mut() {
            Some((at, held)) if *at == hour => {
                debug_assert!(self.keys.last().is_some_and(|&last| last < key), "changes within an hour arrive in key order");
                *held += 1;
            }
            _ => {
                debug_assert!(self.groups.last().is_none_or(|&(at, _)| at < hour), "changes arrive in hour order");
                self.groups.push((hour, 1));
            }
        }
        self.keys.push(key);
        let state = cell.state() as u8;
        self.marked |= state != VALUE;
        self.states.push(state);
        let number = match (cell, prior) {
            (Cell::Value(Value::Number(now)), Cell::Value(Value::Number(before))) => now.wrapping_sub(before),
            (Cell::Value(Value::Number(now)), _) => now,
            (Cell::Value(Value::Bytes(now)), prior) => {
                let before: &[u8] = match prior {
                    Cell::Value(Value::Bytes(before)) => before,
                    _ => &[],
                };
                let front = now.iter().zip(before).take_while(|(a, b)| a == b).count();
                let back = now[front..].iter().rev().zip(before[front..].iter().rev()).take_while(|(a, b)| a == b).count();
                self.edits.varint(front as u64);
                self.edits.varint(back as u64);
                self.edits.blob(&now[front..now.len() - back]);
                0
            }
            (Cell::Missing(reason), _) => crate::cell::reason_slot(reason),
            (Cell::Unrecorded | Cell::Absent, _) => return,
        };
        self.numbers.push(number);
    }

    fn encode_key_major(&self, out: &mut Out) -> bool {
        let count = self.keys.len();
        if count < 64 {
            return false;
        }
        let max_key = self.keys.iter().copied().max().unwrap_or(0) as usize;
        let num_chunks = max_key / CHUNK + 1;
        let (key_spans, entries): (Vec<(Ordinal, usize, usize)>, Vec<(Hour, u8, i64)>) = if max_key < count.saturating_mul(4).max(4096) {
            let mut counts = vec![0u32; max_key + 1];
            for &k in &self.keys {
                counts[k as usize] += 1;
            }
            let active_keys = counts.iter().filter(|&&c| c > 0).count();
            if count < active_keys.saturating_mul(3) || num_chunks > active_keys.saturating_mul(2).max(16) {
                return false;
            }
            let mut offsets = vec![0usize; max_key + 1];
            let mut spans = Vec::with_capacity(active_keys);
            let mut acc = 0usize;
            for (k, &c) in counts.iter().enumerate() {
                if c > 0 {
                    offsets[k] = acc;
                    spans.push((k as Ordinal, acc, c as usize));
                    acc += c as usize;
                }
            }
            let mut entries = vec![(0 as Hour, VALUE, 0i64); count];
            let mut idx = 0usize;
            let mut ni = 0usize;
            for &(hour, held) in &self.groups {
                for _ in 0..held {
                    let k = self.keys[idx] as usize;
                    let st = self.states[idx];
                    let val = if carries(st) {
                        let v = self.numbers[ni];
                        ni += 1;
                        v
                    } else {
                        0
                    };
                    let dst = offsets[k];
                    offsets[k] = dst + 1;
                    entries[dst] = (hour, st, val);
                    idx += 1;
                }
            }
            (spans, entries)
        } else {
            let mut order: Vec<(Ordinal, u32)> = self.keys.iter().enumerate().map(|(i, &k)| (k, i as u32)).collect();
            order.sort_unstable();
            let mut active_keys = 0usize;
            let mut prev = None;
            for &(k, _) in &order {
                if prev != Some(k) {
                    active_keys += 1;
                    prev = Some(k);
                }
            }
            if count < active_keys.saturating_mul(3) || num_chunks > active_keys.saturating_mul(2).max(16) {
                return false;
            }
            let mut flat = Vec::with_capacity(count);
            let mut idx = 0usize;
            let mut ni = 0usize;
            for &(hour, held) in &self.groups {
                for _ in 0..held {
                    let st = self.states[idx];
                    let val = if carries(st) {
                        let v = self.numbers[ni];
                        ni += 1;
                        v
                    } else {
                        0
                    };
                    flat.push((hour, st, val));
                    idx += 1;
                }
            }
            let mut spans = Vec::with_capacity(active_keys);
            let mut entries = Vec::with_capacity(count);
            let mut pos = 0usize;
            while pos < order.len() {
                let k = order[pos].0;
                let start = entries.len();
                while pos < order.len() && order[pos].0 == k {
                    entries.push(flat[order[pos].1 as usize]);
                    pos += 1;
                }
                spans.push((k, start, entries.len() - start));
            }
            (spans, entries)
        };

        let mut d1_size = 0usize;
        let mut d2_size = 0usize;
        for &(_, start, len) in &key_spans {
            let mut prev_d1 = 0i64;
            for &(_, st, val) in &entries[start..start + len] {
                if st == VALUE {
                    let u1 = ((val << 1) ^ (val >> 63)) as u64;
                    let d2 = val.wrapping_sub(prev_d1);
                    let u2 = ((d2 << 1) ^ (d2 >> 63)) as u64;
                    d1_size += Out::varint_len(u1);
                    d2_size += Out::varint_len(u2);
                    prev_d1 = val;
                } else if carries(st) {
                    let u1 = ((val << 1) ^ (val >> 63)) as u64;
                    d1_size += Out::varint_len(u1);
                    d2_size += Out::varint_len(u1);
                    prev_d1 = 0;
                } else {
                    prev_d1 = 0;
                }
            }
        }
        let use_d2 = d2_size < d1_size;
        out.u8(if use_d2 { RUN_KEY_MAJOR_D2 } else { RUN_KEY_MAJOR_D1 });
        out.varint(num_chunks as u64);

        let mut chunk_bufs: Vec<(usize, Out)> = Vec::with_capacity(num_chunks);
        let mut span_pos = 0usize;
        let mut chunk_states = Vec::new();
        for chunk_idx in 0..num_chunks {
            let base_ord = (chunk_idx * CHUNK) as Ordinal;
            let end_ord = base_ord.saturating_add(CHUNK as Ordinal);
            let span_start = span_pos;
            let mut c_count = 0usize;
            while span_pos < key_spans.len() && key_spans[span_pos].0 < end_ord {
                c_count += key_spans[span_pos].2;
                span_pos += 1;
            }
            let mut cb = Out::new();
            if c_count == 0 {
                chunk_bufs.push((0, cb));
                continue;
            }
            let chunk_keys = &key_spans[span_start..span_pos];
            cb.varint(chunk_keys.len() as u64);
            let mut prev_ord = base_ord;
            for (j, &(kord, _, kcnt)) in chunk_keys.iter().enumerate() {
                let delta = if j == 0 { kord - base_ord } else { kord - prev_ord };
                cb.varint(u64::from(delta));
                cb.varint(kcnt as u64);
                prev_ord = kord;
            }
            chunk_states.clear();
            chunk_states.reserve(c_count);
            let mut c_marked = false;
            for &(_, start, len) in chunk_keys {
                for &(_, st, _) in &entries[start..start + len] {
                    c_marked |= st != VALUE;
                    chunk_states.push(st);
                }
            }
            cb.u8(u8::from(c_marked));
            if c_marked {
                cb.plane(&chunk_states);
            }
            for &(_, start, len) in chunk_keys {
                let mut prev_h = i64::from(self.first);
                let mut prev_hd = 1i64;
                for &(h, _, _) in &entries[start..start + len] {
                    let h_i64 = i64::from(h);
                    let hd = h_i64 - prev_h;
                    cb.zigzag(hd - prev_hd);
                    prev_h = h_i64;
                    prev_hd = hd;
                }
            }
            for &(_, start, len) in chunk_keys {
                let mut prev_d1 = 0i64;
                for &(_, st, val) in &entries[start..start + len] {
                    if st == VALUE {
                        if use_d2 {
                            cb.zigzag(val.wrapping_sub(prev_d1));
                            prev_d1 = val;
                        } else {
                            cb.zigzag(val);
                        }
                    } else if carries(st) {
                        prev_d1 = 0;
                        cb.zigzag(val);
                    } else {
                        prev_d1 = 0;
                    }
                }
            }
            chunk_bufs.push((c_count, cb));
        }
        for &(c_count, ref cb) in &chunk_bufs {
            out.varint(c_count as u64);
            out.varint(cb.len() as u64);
        }
        for (_, cb) in chunk_bufs {
            out.raw(&cb.bytes);
        }
        true
    }

    pub fn encode(&self, kind: ColumnKind, last: Hour, out: &mut Out) {
        if kind == ColumnKind::Number && self.encode_key_major(out) {
            return;
        }
        out.u8(RUN_HOUR_MAJOR);
        let days = ((last - self.first).max(0) as usize).div_ceil(HOURS_A_DAY as usize);
        out.varint(days as u64);
        let mut group = 0usize;
        let mut seen = 0u64;
        for day in 0..days {
            let end = self.first + HOURS_A_DAY * (day as Hour + 1);
            let mut through = seen;
            while let Some(&(hour, held)) = self.groups.get(group) {
                if hour > end {
                    break;
                }
                through += u64::from(held);
                group += 1;
            }
            out.varint(through - seen);
            seen = through;
        }
        out.varint(self.groups.len() as u64);
        let mut hour = self.first;
        for &(at, held) in &self.groups {
            out.zigzag(i64::from(at) - i64::from(hour));
            out.varint(u64::from(held));
            hour = at;
        }
        let mut deltas = Vec::with_capacity(self.keys.len());
        let mut at = 0usize;
        for &(_, held) in &self.groups {
            let mut previous = None;
            for &key in &self.keys[at..at + held as usize] {
                deltas.push(match previous {
                    None => u64::from(key),
                    Some(previous) => u64::from(key - previous),
                });
                previous = Some(key);
            }
            at += held as usize;
        }
        out.pack_varint(&deltas);
        if self.marked {
            out.u8(1);
            out.plane(&self.states);
        } else {
            out.u8(0);
        }
        let packed_size = Out::pack_signed_size(&self.numbers);
        let d1_size = Out::zigzag_varint_size(&self.numbers);
        if kind == ColumnKind::Number && !self.numbers.is_empty() {
            let mut d2_nums = Vec::with_capacity(self.numbers.len());
            let mut prev: HashMap<Ordinal, i64> = HashMap::new();
            let mut ni = 0usize;
            for i in 0..self.keys.len() {
                let st = self.states[i];
                let ord = self.keys[i];
                if carries(st) {
                    let v = self.numbers[ni];
                    ni += 1;
                    if st == VALUE {
                        let entry = prev.entry(ord).or_insert(0);
                        let d2 = v.wrapping_sub(*entry);
                        *entry = v;
                        d2_nums.push(d2);
                    } else {
                        prev.insert(ord, 0);
                        d2_nums.push(v);
                    }
                } else {
                    prev.insert(ord, 0);
                }
            }
            let d2_size = Out::zigzag_varint_size(&d2_nums);
            if d2_size < d1_size && d2_size < packed_size {
                out.u8(NUM_VARINT_D2);
                out.pack_zigzag_varint(&d2_nums);
            } else if d1_size < packed_size {
                out.u8(NUM_VARINT_D1);
                out.pack_zigzag_varint(&self.numbers);
            } else {
                out.u8(NUM_PACKED);
                out.pack_signed(&self.numbers);
            }
        } else if d1_size < packed_size {
            out.u8(NUM_VARINT_D1);
            out.pack_zigzag_varint(&self.numbers);
        } else {
            out.u8(NUM_PACKED);
            out.pack_signed(&self.numbers);
        }
        if kind == ColumnKind::Bytes {
            self.encode_edits(out);
        }
    }

    fn encode_edits(&self, out: &mut Out) {
        if self.edits.bytes.is_empty() {
            out.u8(EDITS_INLINE);
            return;
        }
        let value_edits = if self.marked {
            self.states.iter().filter(|&&s| s == VALUE).count()
        } else {
            self.keys.len()
        };
        if value_edits >= 4 {
            let mut reader = Bytes::new(&self.edits.bytes);
            let mut dict_map: HashMap<&[u8], u64> = HashMap::new();
            let mut dict: Vec<&[u8]> = Vec::new();
            let mut ids = Vec::with_capacity(value_edits);
            let mut fronts = Vec::with_capacity(value_edits);
            let mut backs = Vec::with_capacity(value_edits);
            let mut dict_payload = 0usize;
            let mut parsed = true;
            for _ in 0..value_edits {
                let (Ok(front), Ok(back), Ok(mid)) = (reader.varint(), reader.varint(), reader.blob()) else {
                    parsed = false;
                    break;
                };
                fronts.push(front);
                backs.push(back);
                let id = match dict_map.get(mid) {
                    Some(&id) => id,
                    None => {
                        let id = dict.len() as u64;
                        dict_map.insert(mid, id);
                        dict.push(mid);
                        dict_payload += Out::varint_len(mid.len() as u64) + mid.len();
                        id
                    }
                };
                ids.push(id);
            }
            if parsed && reader.remaining() == 0 && dict.len().saturating_mul(2) < ids.len() {
                let estimated = Out::varint_len(dict.len() as u64)
                    + dict_payload
                    + ids.iter().map(|&v| Out::varint_len(v)).sum::<usize>()
                    + fronts.iter().map(|&v| Out::varint_len(v)).sum::<usize>()
                    + backs.iter().map(|&v| Out::varint_len(v)).sum::<usize>();
                if estimated < self.edits.bytes.len() {
                    out.u8(EDITS_DICT);
                    out.varint(dict.len() as u64);
                    for mid in dict {
                        out.blob(mid);
                    }
                    out.pack_varint(&ids);
                    out.pack_varint(&fronts);
                    out.pack_varint(&backs);
                    return;
                }
            }
        }
        out.u8(EDITS_INLINE);
        out.raw(&self.edits.bytes);
    }
}

pub fn encode_snapshot_numbers(states: &[u8], number_at: impl Fn(usize) -> i64) -> Vec<u8> {
    let keys = states.len();
    let mut out = Out::new();
    let chunks = keys.div_ceil(CHUNK);
    out.varint(chunks as u64);
    let mut parts = Vec::with_capacity(chunks);
    let mut dense = Vec::with_capacity(CHUNK);
    for chunk in 0..chunks {
        let range = chunk * CHUNK..(chunk * CHUNK + CHUNK).min(keys);
        let mut part = Out::new();
        let plain = states[range.clone()].iter().all(|&state| state == VALUE);
        if states[range.clone()].iter().all(|&state| state == ABSENT) {
            part.u8(ALL_ABSENT);
            out.varint(part.len() as u64);
            parts.push(part);
            continue;
        }
        part.u8(if plain { 0 } else { PLANE });
        if !plain {
            part.plane(&states[range.clone()]);
        }
        dense.clear();
        for at in range {
            if plain || carries(states[at]) {
                dense.push(number_at(at));
            }
        }
        let num_flag = write_snapshot_nums(&mut part, &dense);
        part.bytes[0] |= num_flag;
        out.varint(part.len() as u64);
        parts.push(part);
    }
    for part in parts {
        out.raw(&part.bytes);
    }
    out.bytes
}

pub fn encode_snapshot_bytes(
    states: &[u8],
    spans: &[(u32, u32)],
    heap: &[u8],
    missing: &std::collections::HashMap<Ordinal, crate::ids::StringId>,
) -> Vec<u8> {
    let keys = states.len();
    let mut out = Out::new();
    let chunks = keys.div_ceil(CHUNK);
    out.varint(chunks as u64);
    let mut parts = Vec::with_capacity(chunks);
    let mut lengths = Vec::with_capacity(CHUNK);
    for chunk in 0..chunks {
        let range = chunk * CHUNK..(chunk * CHUNK + CHUNK).min(keys);
        let mut part = Out::new();
        let plain = states[range.clone()].iter().all(|&state| state == VALUE);
        if states[range.clone()].iter().all(|&state| state == ABSENT) {
            part.u8(ALL_ABSENT);
            out.varint(part.len() as u64);
            parts.push(part);
            continue;
        }
        part.u8(if plain { 0 } else { PLANE });
        if !plain {
            part.plane(&states[range.clone()]);
        }
        lengths.clear();
        for at in range.clone() {
            if plain || carries(states[at]) {
                if states[at] == VALUE {
                    lengths.push(i64::from(spans[at].1));
                } else {
                    lengths.push(missing.get(&(at as Ordinal)).map_or(0, |id| reason_slot(*id)));
                }
            }
        }
        let num_flag = write_snapshot_nums(&mut part, &lengths);
        part.bytes[0] |= num_flag;
        for at in range {
            if states[at] == VALUE {
                let (offset, len) = spans[at];
                if len > 0 {
                    let start = offset as usize;
                    part.raw(&heap[start..start + len as usize]);
                }
            }
        }
        out.varint(part.len() as u64);
        parts.push(part);
    }
    for part in parts {
        out.raw(&part.bytes);
    }
    out.bytes
}

pub fn encode_snapshot(kind: ColumnKind, numbers: &[i64], states: &[u8], values: &[Vec<u8>]) -> Vec<u8> {
    let keys = numbers.len();
    let mut out = Out::new();
    let chunks = keys.div_ceil(CHUNK);
    out.varint(chunks as u64);
    let mut parts = Vec::with_capacity(chunks);
    for chunk in 0..chunks {
        let range = chunk * CHUNK..(chunk * CHUNK + CHUNK).min(keys);
        let mut part = Out::new();
        let plain = states[range.clone()].iter().all(|&state| state == VALUE);
        if states[range.clone()].iter().all(|&state| state == ABSENT) {
            part.u8(ALL_ABSENT);
            out.varint(part.len() as u64);
            parts.push(part);
            continue;
        }
        part.u8(if plain { 0 } else { PLANE });
        if !plain {
            part.plane(&states[range.clone()]);
        }
        let numbered = range.clone().filter(|&at| plain || carries(states[at]));
        match kind {
            ColumnKind::Number => {
                let dense: Vec<i64> = numbered.map(|at| numbers[at]).collect();
                let num_flag = write_snapshot_nums(&mut part, &dense);
                part.bytes[0] |= num_flag;
            }
            ColumnKind::Bytes => {
                let lengths: Vec<i64> = numbered
                    .map(|at| if states[at] == VALUE { values[at].len() as i64 } else { numbers[at] })
                    .collect();
                let num_flag = write_snapshot_nums(&mut part, &lengths);
                part.bytes[0] |= num_flag;
                for at in range {
                    if states[at] == VALUE {
                        part.raw(&values[at]);
                    }
                }
            }
        }
        out.varint(part.len() as u64);
        parts.push(part);
    }
    for part in parts {
        out.raw(&part.bytes);
    }
    out.bytes
}

pub fn encode_snapshot_sparse_numbers(keys: usize, sorted: &[(Ordinal, u8, i64)]) -> Vec<u8> {
    let mut out = Out::new();
    let chunks = keys.div_ceil(CHUNK);
    out.varint(chunks as u64);
    let mut parts = Vec::with_capacity(chunks);
    let mut dense = Vec::with_capacity(CHUNK);
    let mut pos = 0usize;
    let mut chunk_states = [ABSENT; CHUNK];
    let mut chunk_vals = [0i64; CHUNK];
    for chunk in 0..chunks {
        let base = chunk * CHUNK;
        let end = (base + CHUNK).min(keys);
        let len = end - base;
        let start_pos = pos;
        while pos < sorted.len() && (sorted[pos].0 as usize) < end {
            pos += 1;
        }
        let mut part = Out::new();
        if start_pos == pos {
            part.u8(ALL_ABSENT);
            out.varint(part.len() as u64);
            parts.push(part);
            continue;
        }
        chunk_states[..len].fill(ABSENT);
        let mut value_count = 0usize;
        for &(ord, st, val) in &sorted[start_pos..pos] {
            let off = ord as usize - base;
            chunk_states[off] = st;
            chunk_vals[off] = val;
            if st == VALUE {
                value_count += 1;
            }
        }
        let plain = value_count == len;
        part.u8(if plain { 0 } else { PLANE });
        if !plain {
            part.plane(&chunk_states[..len]);
        }
        dense.clear();
        for off in 0..len {
            if plain || carries(chunk_states[off]) {
                dense.push(chunk_vals[off]);
            }
        }
        let num_flag = write_snapshot_nums(&mut part, &dense);
        part.bytes[0] |= num_flag;
        out.varint(part.len() as u64);
        parts.push(part);
    }
    for part in parts {
        out.raw(&part.bytes);
    }
    out.bytes
}

pub fn encode_snapshot_sparse_bytes(keys: usize, sorted: &[(Ordinal, u8, i64, &[u8])]) -> Vec<u8> {
    let mut out = Out::new();
    let chunks = keys.div_ceil(CHUNK);
    out.varint(chunks as u64);
    let mut parts = Vec::with_capacity(chunks);
    let mut lengths = Vec::with_capacity(CHUNK);
    let mut pos = 0usize;
    let mut chunk_states = [ABSENT; CHUNK];
    for chunk in 0..chunks {
        let base = chunk * CHUNK;
        let end = (base + CHUNK).min(keys);
        let len = end - base;
        let start_pos = pos;
        while pos < sorted.len() && (sorted[pos].0 as usize) < end {
            pos += 1;
        }
        let mut part = Out::new();
        if start_pos == pos {
            part.u8(ALL_ABSENT);
            out.varint(part.len() as u64);
            parts.push(part);
            continue;
        }
        chunk_states[..len].fill(ABSENT);
        let mut value_count = 0usize;
        for &(ord, st, _, _) in &sorted[start_pos..pos] {
            let off = ord as usize - base;
            chunk_states[off] = st;
            if st == VALUE {
                value_count += 1;
            }
        }
        let plain = value_count == len;
        part.u8(if plain { 0 } else { PLANE });
        if !plain {
            part.plane(&chunk_states[..len]);
        }
        lengths.clear();
        for &(_, st, meta, bytes) in &sorted[start_pos..pos] {
            if plain || carries(st) {
                if st == VALUE {
                    lengths.push(bytes.len() as i64);
                } else {
                    lengths.push(meta);
                }
            }
        }
        let num_flag = write_snapshot_nums(&mut part, &lengths);
        part.bytes[0] |= num_flag;
        for &(_, st, _, bytes) in &sorted[start_pos..pos] {
            if st == VALUE && !bytes.is_empty() {
                part.raw(bytes);
            }
        }
        out.varint(part.len() as u64);
        parts.push(part);
    }
    for part in parts {
        out.raw(&part.bytes);
    }
    out.bytes
}

pub struct SnapshotBuilder {
    lengths: Vec<usize>,
    body: Out,
    scratch: Vec<i64>,
}

impl SnapshotBuilder {
    pub fn new(keys: usize) -> Self {
        let chunks = keys.div_ceil(CHUNK);
        Self { lengths: Vec::with_capacity(chunks), body: Out::new(), scratch: Vec::with_capacity(CHUNK) }
    }

    pub fn push_absent(&mut self) {
        self.body.u8(ALL_ABSENT);
        self.lengths.push(1);
    }

    pub fn push_absent_many(&mut self, count: usize) {
        self.body.bytes.resize(self.body.bytes.len() + count, ALL_ABSENT);
        self.lengths.resize(self.lengths.len() + count, 1);
    }

    pub fn push_dense_numbers(&mut self, states: &[u8], number_at: impl Fn(usize) -> i64) {
        if states.iter().all(|&s| s == ABSENT) {
            self.push_absent();
            return;
        }
        let start = self.body.len();
        let plain = states.iter().all(|&s| s == VALUE);
        self.body.u8(if plain { 0 } else { PLANE });
        if !plain {
            self.body.plane(states);
        }
        self.scratch.clear();
        for (at, &st) in states.iter().enumerate() {
            if plain || carries(st) {
                self.scratch.push(number_at(at));
            }
        }
        let num_flag = write_snapshot_nums(&mut self.body, &self.scratch);
        self.body.bytes[start] |= num_flag;
        self.lengths.push(self.body.len() - start);
    }

    pub fn push_dense_bytes(
        &mut self,
        states: &[u8],
        spans: &[(u32, u32)],
        heap: &[u8],
        missing: &std::collections::HashMap<u16, crate::ids::StringId>,
        base_local: u16,
    ) {
        if states.iter().all(|&s| s == ABSENT) {
            self.push_absent();
            return;
        }
        let start = self.body.len();
        let plain = states.iter().all(|&s| s == VALUE);
        self.body.u8(if plain { 0 } else { PLANE });
        if !plain {
            self.body.plane(states);
        }
        self.scratch.clear();
        for (at, &st) in states.iter().enumerate() {
            if plain || carries(st) {
                if st == VALUE {
                    self.scratch.push(i64::from(spans[at].1));
                } else {
                    let key = base_local + at as u16;
                    self.scratch.push(missing.get(&key).map_or(0, |id| reason_slot(*id)));
                }
            }
        }
        let num_flag = write_snapshot_nums(&mut self.body, &self.scratch);
        self.body.bytes[start] |= num_flag;
        for (at, &st) in states.iter().enumerate() {
            if st == VALUE {
                let (offset, len) = spans[at];
                if len > 0 {
                    let s = offset as usize;
                    self.body.raw(&heap[s..s + len as usize]);
                }
            }
        }
        self.lengths.push(self.body.len() - start);
    }

    pub fn push_sparse_numbers(&mut self, len: usize, entries: &[(u16, u8, i64)]) {
        if entries.is_empty() {
            self.push_absent();
            return;
        }
        let start = self.body.len();
        let mut chunk_states = [ABSENT; CHUNK];
        let mut value_count = 0usize;
        for &(off, st, _) in entries {
            chunk_states[usize::from(off)] = st;
            if st == VALUE {
                value_count += 1;
            }
        }
        let plain = value_count == len;
        self.body.u8(if plain { 0 } else { PLANE });
        if !plain {
            self.body.plane(&chunk_states[..len]);
        }
        self.scratch.clear();
        for &(_, st, val) in entries {
            if plain || carries(st) {
                self.scratch.push(val);
            }
        }
        let num_flag = write_snapshot_nums(&mut self.body, &self.scratch);
        self.body.bytes[start] |= num_flag;
        self.lengths.push(self.body.len() - start);
    }

    pub fn push_sparse_bytes(&mut self, len: usize, entries: &[(u16, u8, i64, &[u8])]) {
        if entries.is_empty() {
            self.push_absent();
            return;
        }
        let start = self.body.len();
        let mut chunk_states = [ABSENT; CHUNK];
        let mut value_count = 0usize;
        for &(off, st, _, _) in entries {
            chunk_states[usize::from(off)] = st;
            if st == VALUE {
                value_count += 1;
            }
        }
        let plain = value_count == len;
        self.body.u8(if plain { 0 } else { PLANE });
        if !plain {
            self.body.plane(&chunk_states[..len]);
        }
        self.scratch.clear();
        for &(_, st, meta, bytes) in entries {
            if plain || carries(st) {
                if st == VALUE {
                    self.scratch.push(bytes.len() as i64);
                } else {
                    self.scratch.push(meta);
                }
            }
        }
        let num_flag = write_snapshot_nums(&mut self.body, &self.scratch);
        self.body.bytes[start] |= num_flag;
        for &(_, st, _, bytes) in entries {
            if st == VALUE && !bytes.is_empty() {
                self.body.raw(bytes);
            }
        }
        self.lengths.push(self.body.len() - start);
    }

    pub fn finish(self) -> Vec<u8> {
        let mut header = Out::new();
        header.varint(self.lengths.len() as u64);
        for len in self.lengths {
            header.varint(len as u64);
        }
        let mut bytes = self.body.bytes;
        let hdr_len = header.bytes.len();
        let body_len = bytes.len();
        bytes.reserve_exact(hdr_len);
        bytes.resize(body_len + hdr_len, 0);
        bytes.copy_within(..body_len, hdr_len);
        bytes[..hdr_len].copy_from_slice(&header.bytes);
        bytes
    }
}

pub fn encode_epoch(kind: ColumnKind, first: Hour, last: Hour, keys: usize, snapshot: &[u8], run: &ChangeRun) -> Vec<u8> {
    let mut run_out = Out::new();
    run.encode(kind, last, &mut run_out);
    let mut out = Out::new();
    out.bytes.reserve_exact(1 + 48 + snapshot.len() + run_out.bytes.len());
    out.u8(SectionKind::Epoch.tag());
    out.u8(kind.tag());
    out.zigzag(i64::from(first));
    out.varint((last - first) as u64);
    out.varint(keys as u64);
    out.varint(run.len() as u64);
    out.varint(snapshot.len() as u64);
    out.raw(snapshot);
    out.raw(&run_out.bytes);
    out.bytes
}

pub fn encode_epoch_owned(kind: ColumnKind, first: Hour, last: Hour, keys: usize, mut snapshot: Vec<u8>, run: &ChangeRun) -> Vec<u8> {
    let (header, run_bytes) = encode_epoch_parts(kind, first, last, keys, snapshot.len(), run);
    let hdr_len = header.len();
    let snap_len = snapshot.len();
    snapshot.reserve_exact(hdr_len + run_bytes.len());
    snapshot.resize(snap_len + hdr_len, 0);
    snapshot.copy_within(..snap_len, hdr_len);
    snapshot[..hdr_len].copy_from_slice(&header);
    snapshot.extend_from_slice(&run_bytes);
    snapshot
}

pub(crate) fn encode_epoch_parts(kind: ColumnKind, first: Hour, last: Hour, keys: usize, snapshot_len: usize, run: &ChangeRun) -> (Vec<u8>, Vec<u8>) {
    let mut run_out = Out::new();
    run.encode(kind, last, &mut run_out);
    let mut header = Out::new();
    header.u8(SectionKind::Epoch.tag());
    header.u8(kind.tag());
    header.zigzag(i64::from(first));
    header.varint((last - first) as u64);
    header.varint(keys as u64);
    header.varint(run.len() as u64);
    header.varint(snapshot_len as u64);
    (header.bytes, run_out.bytes)
}

pub(crate) fn head_snapshot_range(raw: &[u8]) -> Result<Range<usize>, Refused> {
    let mut bytes = open_section(SectionKind::Epoch, raw)?;
    bytes.u8()?;
    bytes.zigzag()?;
    bytes.varint()?;
    bytes.varint()?;
    bytes.varint()?;
    let length = bytes.count()?;
    let start = bytes.at();
    bytes.raw(length)?;
    Ok(start..bytes.at())
}

pub fn encode_part(kind: ColumnKind, after: Hour, through: Hour, run: &ChangeRun) -> Vec<u8> {
    debug_assert!(run.first() == after, "a part's change run starts after the part before it");
    let mut out = Out::new();
    out.u8(SectionKind::EpochPart.tag());
    out.u8(kind.tag());
    out.zigzag(i64::from(after));
    out.varint((through - after) as u64);
    out.varint(run.len() as u64);
    run.encode(kind, through, &mut out);
    out.bytes
}

pub(crate) struct StoredRun {
    pub(crate) kind: ColumnKind,
    pub(crate) after: Hour,
    pub(crate) through: Hour,
    pub(crate) run: ChangeRun,
}

pub(crate) fn stored_run(raw: &[u8]) -> Result<StoredRun, Refused> {
    let head = raw.first() == Some(&SectionKind::Epoch.tag());
    let (kind, after, through, start, count) = if head {
        let mut bytes = open_section(SectionKind::Epoch, raw)?;
        let kind = ColumnKind::from_tag(bytes.u8()?).ok_or_else(|| Refused::damaged("an epoch", "names an unknown column kind"))?;
        let first = bytes.hour()?;
        let through = Hour::try_from(i64::from(first) + i64::from(bytes.varint_u32()?)).map_err(|_| Refused::damaged("an epoch", "ends out of range"))?;
        bytes.count()?;
        let count = bytes.count()?;
        let snapshot = bytes.count()?;
        bytes.raw(snapshot)?;
        (kind, first, through, bytes.at(), count)
    } else {
        let mut bytes = open_section(SectionKind::EpochPart, raw)?;
        let kind = ColumnKind::from_tag(bytes.u8()?).ok_or_else(|| Refused::damaged("an epoch's part", "names an unknown column kind"))?;
        let after = bytes.hour()?;
        let through = Hour::try_from(i64::from(after) + i64::from(bytes.varint_u32()?)).map_err(|_| Refused::damaged("an epoch's part", "ends out of range"))?;
        let count = bytes.count()?;
        (kind, after, through, bytes.at(), count)
    };
    let mut parsed = Run::default();
    parsed.parse(raw, kind, PartHead { start, after, through, count }, None)?;
    let groups = parsed.groups.iter().map(|&(hour, held)| (hour, held as u32)).collect();
    let keys = parsed.ordinals;
    let states = if parsed.planed { parsed.states } else { vec![VALUE; count] };
    let marked = parsed.planed;
    let numbers = parsed.numbers;
    let edits = if parsed.use_dict {
        let mut expanded = Out::new();
        for i in 0..parsed.dict_ids.len() {
            let (ds, dl) = parsed.dict_spans[parsed.dict_ids[i] as usize];
            expanded.varint(parsed.dict_fronts[i]);
            expanded.varint(parsed.dict_backs[i]);
            expanded.blob(&parsed.dict_blob[ds as usize..(ds + dl) as usize]);
        }
        expanded
    } else {
        Out { bytes: parsed.edits }
    };
    Ok(StoredRun { kind, after, through, run: ChangeRun { first: after, groups, keys, states, marked, numbers, edits } })
}

impl ChangeRun {
    pub(crate) fn discard_last_hour(&mut self, hour: Hour, kind: ColumnKind) -> Result<bool, Refused> {
        let Some(&(at, count)) = self.groups.last() else { return Ok(false) };
        if at != hour {
            return Ok(false);
        }
        let keep = self.len() - count as usize;
        if kind == ColumnKind::Bytes {
            let mut edits = Bytes::new(&self.edits.bytes);
            for &state in &self.states[..keep] {
                if state == VALUE {
                    edits.count()?;
                    edits.count()?;
                    edits.blob()?;
                }
            }
            self.edits.bytes.truncate(edits.at());
        }
        self.groups.pop();
        self.keys.truncate(keep);
        self.states.truncate(keep);
        self.numbers.truncate(self.states.iter().filter(|&&state| carries(state)).count());
        Ok(true)
    }

    pub(crate) fn append(&mut self, later: ChangeRun) {
        self.groups.extend(later.groups);
        self.keys.extend(later.keys);
        self.states.extend(later.states);
        self.marked |= later.marked;
        self.numbers.extend(later.numbers);
        self.edits.bytes.extend(later.edits.bytes);
    }
}
