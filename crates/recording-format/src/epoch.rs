use std::ops::Range;

use crate::bits::{Bytes, Out, packed, packed_bytes, plane_bytes, unpack_range};
use crate::cell::{Cell, ColumnKind, State, Value, reason_of, reason_slot};
use crate::envelope::{SectionKind, open_section};
use crate::ids::{HOURS_A_DAY, Hour, Ordinal};
use crate::refused::Refused;

pub const CHUNK: usize = 1024;

const BATCH: usize = 4 * CHUNK;

pub type ChunkRange = Range<u32>;

pub fn chunks_of(keys: usize) -> ChunkRange {
    0..keys.div_ceil(CHUNK) as u32
}

const VALUE: u8 = State::Value as u8;
const ABSENT: u8 = State::Absent as u8;
const PLANE: u8 = 1;
const ALL_ABSENT: u8 = 2;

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
    live_bytes: usize,
}

impl Prior {
    fn new() -> Self {
        Self { kind: ColumnKind::Number, numbers: Vec::new(), states: Vec::new(), heap: Vec::new(), spans: Vec::new(), live_bytes: 0 }
    }

    fn cell(&self, at: usize) -> Cell<'_> {
        cell_of(self.kind, self.states[at], self.numbers[at], &self.heap, &self.spans)
    }

    fn push_bytes(&mut self, value: &[u8]) -> i64 {
        let start = self.heap.len() as u32;
        self.heap.extend_from_slice(value);
        self.spans.push((start, value.len() as u32));
        self.live_bytes += value.len();
        (self.spans.len() - 1) as i64
    }

    fn compact_bytes(&mut self) {
        if self.heap.len() <= 64 * 1024 || self.heap.len() <= self.live_bytes.saturating_mul(2) {
            return;
        }
        let mut heap = Vec::with_capacity(self.live_bytes);
        let mut spans = Vec::with_capacity(self.numbers.len());
        let mut live = 0usize;
        for (at, &state) in self.states.iter().enumerate() {
            if state == VALUE {
                if let Some(&(start, len)) = self.spans.get(self.numbers[at] as usize) {
                    let begin = heap.len() as u32;
                    let s = start as usize;
                    let e = s + len as usize;
                    heap.extend_from_slice(&self.heap[s..e]);
                    spans.push((begin, len));
                    self.numbers[at] = (spans.len() - 1) as i64;
                    live += len as usize;
                }
            }
        }
        self.heap = heap;
        self.spans = spans;
        self.live_bytes = live;
    }

    fn emit_snapshot<S: EpochSink + ?Sized>(&self, keys: usize, sink: &mut S) -> Result<(), Refused> {
        match self.kind {
            ColumnKind::Number => sink.snapshot_numbers(&self.states, &self.numbers),
            ColumnKind::Bytes => {
                let mut ordinal = 0;
                while ordinal < keys {
                    let absent = self.states[ordinal..].iter().take_while(|&&state| state == ABSENT).count();
                    if absent > 0 {
                        sink.snapshot_absent(ordinal as Ordinal, absent)?;
                        ordinal += absent;
                    } else {
                        sink.snapshot(ordinal as Ordinal, self.cell(ordinal))?;
                        ordinal += 1;
                    }
                }
                Ok(())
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
        self.live_bytes = 0;
        let mut dense = Vec::new();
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
                dense.clear();
                part.unpack_signed(numbered, &mut dense)?;
                let mut dense_iter = dense.iter();
                for &state in &self.states[start..start + held] {
                    self.numbers.push(if carries(state) { dense_iter.next().copied().unwrap_or(0) } else { 0 });
                }
            } else {
                if planes {
                    self.states.resize(start + held, VALUE);
                }
                part.unpack_signed(held, &mut self.numbers)?;
            }
            if self.kind == ColumnKind::Bytes {
                for at in start..start + held {
                    let state = if planes { self.states[at] } else { VALUE };
                    if state == VALUE {
                        let length = usize::try_from(self.numbers[at]).map_err(|_| Refused::damaged("an epoch's snapshot", "holds a negative length"))?;
                        let value = part.raw(length)?;
                        self.numbers[at] = self.push_bytes(value);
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

    fn decode_snapshot(&mut self, bytes: &mut Bytes<'_>, keys: usize) -> Result<(), Refused> {
        self.decode_snapshot_chunks(bytes, keys, None)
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
    key_width: u32,
    keys: Range<usize>,
    planed: bool,
    plane: Range<usize>,
    base: i64,
    number_width: u32,
    numbers: Range<usize>,
    numbers_read: usize,
    edits: usize,
}

impl Run {
    fn parse(&mut self, raw: &[u8], head: PartHead) -> Result<(), Refused> {
        let bad = |detail: &'static str| Refused::damaged("an epoch's change run", detail);
        let count = head.count;
        let mut bytes = Bytes::new(raw.get(head.start..).ok_or_else(|| bad("starts beyond its part"))?);
        let days = bytes.count()?;
        let mut total = 0u64;
        for _ in 0..days {
            total += bytes.varint()?;
            if total > count as u64 {
                return Err(bad("counts beyond its changes"));
            }
        }
        let groups = bytes.count()?;
        self.groups.clear();
        self.groups.reserve(groups.min(count));
        let mut hour = i64::from(head.after);
        let mut held_total = 0usize;
        for _ in 0..groups {
            hour += bytes.zigzag()?;
            let held = bytes.count()?;
            let at = Hour::try_from(hour).map_err(|_| bad("names an hour out of range"))?;
            if at <= head.after || at > head.through {
                return Err(bad("holds a change outside its part"));
            }
            held_total += held;
            if held_total > count {
                return Err(bad("holds more changes than its entry"));
            }
            self.groups.push((at, held));
        }
        if held_total != count {
            return Err(bad("holds another number of changes than its entry"));
        }
        let key_width = bytes.width()?;
        let keys = head.start + bytes.at();
        bytes.raw(packed_bytes(count, key_width))?;
        let keys = keys..head.start + bytes.at();
        let planed = bytes.u8()? != 0;
        let plane = head.start + bytes.at();
        let numbered = if planed { numbered(bytes.raw(plane_bytes(count))?, count) } else { count };
        let plane = plane..head.start + bytes.at();
        let base = bytes.zigzag()?;
        let number_width = bytes.width()?;
        let numbers = head.start + bytes.at();
        bytes.raw(packed_bytes(numbered, number_width))?;
        self.group = 0;
        self.at = 0;
        self.key_width = key_width;
        self.keys = keys;
        self.planed = planed;
        self.plane = plane;
        self.base = base;
        self.number_width = number_width;
        self.numbers = numbers..head.start + bytes.at();
        self.numbers_read = 0;
        self.edits = head.start + bytes.at();
        Ok(())
    }
}

#[derive(Debug, Default)]
struct Scratch {
    keys: Vec<u64>,
    ordinals: Vec<Ordinal>,
    states: Vec<u8>,
    deltas: Vec<i64>,
    values: Vec<i64>,
    bytes_buf: Vec<u8>,
}

thread_local! {
    static CURSOR_SCRATCH: std::cell::RefCell<Scratch> = std::cell::RefCell::new(Scratch::default());
}

#[derive(Debug)]
pub struct EpochCursor<P> {
    parts: Vec<P>,
    heads: Vec<PartHead>,
    part_count: usize,
    streaming: bool,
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
        EpochCursor { parts: Vec::new(), heads: Vec::new(), part_count: 0, streaming: false, first: 0, keys: 0, snapshot: 0..0, prior: Prior::new(), part: 0, run: Run::default(), through: 0, decoded: 0 }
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
        let prior = prior.numbers.capacity() * 8 + prior.states.capacity() + prior.heap.capacity() + prior.spans.capacity() * 8;
        let run = self.run.groups.capacity() * std::mem::size_of::<(Hour, usize)>() + self.heads.capacity() * std::mem::size_of::<PartHead>();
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
        prior.live_bytes = 0;
        let mut snapshot = Bytes::new(&raw[self.snapshot.clone()]);
        prior.decode_snapshot(&mut snapshot, keys)?;
        snapshot.finish("an epoch's snapshot")?;
        prior.emit_snapshot(keys, sink)?;
        if sink.provides_prior() {
            prior.numbers = Vec::new();
            prior.states = Vec::new();
            prior.heap = Vec::new();
            prior.spans = Vec::new();
            prior.live_bytes = 0;
        }
        self.part = 0;
        self.through = self.first;
        self.run.parse(raw, head)?;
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
                    self.run.parse(self.parts[self.part].as_ref(), head)?;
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
        if self.run.group < self.run.groups.len() {
            return Ok(());
        }
        let slot = if self.streaming { 0 } else { self.part };
        let length = self.parts[slot].as_ref().len();
        if self.run.edits == length {
            return Ok(());
        }
        let what = if self.part == 0 { "an epoch" } else { "an epoch's part" };
        Err(Refused::damaged(what, format!("has {} bytes after its end", length.saturating_sub(self.run.edits))))
    }

    fn group<S: EpochSink + ?Sized>(&mut self, upto: Hour, sink: &mut S) -> Result<(), Refused> {
        let bad = |detail: &'static str| Refused::damaged("an epoch's change run", detail);
        let EpochCursor { parts, part, streaming, run, prior, decoded, .. } = self;
        let raw = parts[if *streaming { 0 } else { *part }].as_ref();
        let (hour, mut held) = run.groups[run.group];
        let start = run.at;
        let mut end = run.group + 1;
        let sink_prior = sink.provides_prior();
        if prior.kind == ColumnKind::Number && !sink_prior {
            while let Some(&(at, more)) = run.groups.get(end) {
                if at > upto || held >= BATCH {
                    break;
                }
                held += more;
                end += 1;
            }
        }
        let planed = run.planed;
        let plane = &raw[run.plane.clone()];
        let state_at = |at: usize| if planed { (plane[at / 4] >> ((at % 4) * 2)) & 3 } else { VALUE };
        let key_bytes = &raw[run.keys.clone()];
        let number_bytes = &raw[run.numbers.clone()];
        let (key_width, number_width, base) = (run.key_width, run.number_width, run.base);
        match prior.kind {
            ColumnKind::Number => {
                CURSOR_SCRATCH.with(|cell| {
                    let mut guard = cell.borrow_mut();
                    let Scratch { keys, ordinals, states, deltas, values, .. } = &mut *guard;
                    keys.clear();
                    unpack_range(key_bytes, key_width, start..start + held, keys, |delta| delta);
                    let mut top = 0u64;
                    let mut at = 0;
                    for &(_, count) in &run.groups[run.group..end] {
                        let mut key = 0u64;
                        for slot in &mut keys[at..at + count] {
                            key = key.saturating_add(*slot);
                            *slot = key;
                        }
                        top = top.max(key);
                        at += count;
                    }
                    let top = Ordinal::try_from(top).map_err(|_| bad("names a key out of range"))? as usize;
                    if !sink_prior && held > 0 && top >= prior.numbers.len() {
                        prior.numbers.resize(top + 1, 0);
                        prior.states.resize(top + 1, ABSENT);
                    }
                    ordinals.clear();
                    ordinals.extend(keys.iter().map(|&key| key as Ordinal));
                    states.clear();
                    if planed {
                        states.extend((start..start + held).map(state_at));
                    } else {
                        states.resize(held, VALUE);
                    }
                    let numbered = if planed { states.iter().filter(|&&state| carries(state)).count() } else { held };
                    deltas.clear();
                    unpack_range(number_bytes, number_width, run.numbers_read..run.numbers_read + numbered, deltas, |delta| base.wrapping_add(delta as i64));
                    run.numbers_read += numbered;
                    values.clear();
                    if sink_prior {
                        let mut last: Option<(Ordinal, u8, i64)> = None;
                        if planed {
                            let mut delta = deltas.iter();
                            for (&ordinal, &state) in ordinals.iter().zip(states.iter()) {
                                let raw = if carries(state) { delta.next().copied().unwrap_or(0) } else { 0 };
                                let prev = match last {
                                    Some((prev_ord, prev_state, prev_val)) if prev_ord == ordinal => (prev_state == VALUE).then_some(prev_val),
                                    _ => sink.prior_number(ordinal),
                                };
                                let number = match (state == VALUE, prev) {
                                    (true, Some(p)) => p.wrapping_add(raw),
                                    _ => raw,
                                };
                                last = Some((ordinal, state, number));
                                values.push(number);
                            }
                        } else {
                            for (&ordinal, &raw) in ordinals.iter().zip(deltas.iter()) {
                                let prev = match last {
                                    Some((prev_ord, prev_state, prev_val)) if prev_ord == ordinal => (prev_state == VALUE).then_some(prev_val),
                                    _ => sink.prior_number(ordinal),
                                };
                                let number = match prev {
                                    Some(p) => p.wrapping_add(raw),
                                    None => raw,
                                };
                                last = Some((ordinal, VALUE, number));
                                values.push(number);
                            }
                        }
                    } else if planed {
                        let mut delta = deltas.iter();
                        for (&ordinal, &state) in ordinals.iter().zip(states.iter()) {
                            let ordinal = ordinal as usize;
                            let raw = if carries(state) { delta.next().copied().unwrap_or(0) } else { 0 };
                            let number = if state == VALUE && prior.states[ordinal] == VALUE { prior.numbers[ordinal].wrapping_add(raw) } else { raw };
                            prior.numbers[ordinal] = number;
                            prior.states[ordinal] = state;
                            values.push(number);
                        }
                    } else {
                        for (&ordinal, &raw) in ordinals.iter().zip(deltas.iter()) {
                            let ordinal = ordinal as usize;
                            let number = if prior.states[ordinal] == VALUE { prior.numbers[ordinal].wrapping_add(raw) } else { raw };
                            prior.numbers[ordinal] = number;
                            prior.states[ordinal] = VALUE;
                            values.push(number);
                        }
                    }
                    sink.number_run(&run.groups[run.group..end], ordinals, states, values)
                })?;
            }
            ColumnKind::Bytes => {
                let mut edits = Bytes::new(&raw[run.edits..]);
                let mut key = 0u64;
                if sink_prior {
                    CURSOR_SCRATCH.with(|cell| {
                        let mut guard = cell.borrow_mut();
                        let buf = &mut guard.bytes_buf;
                        for at in start..start + held {
                            key = key.saturating_add(packed(key_bytes, key_width, at));
                            let ordinal = Ordinal::try_from(key).map_err(|_| bad("names a key out of range"))?;
                            let state = state_at(at);
                            let raw = if carries(state) {
                                run.numbers_read += 1;
                                base.wrapping_add(packed(number_bytes, number_width, run.numbers_read - 1) as i64)
                            } else {
                                0
                            };
                            let cell = match State::from_bits(state) {
                                State::Value => {
                                    let keep_front = edits.count()?;
                                    let keep_back = edits.count()?;
                                    let middle = edits.blob()?;
                                    let prev = sink.prior_bytes(ordinal).unwrap_or(&[]);
                                    if keep_front + keep_back > prev.len() {
                                        return Err(bad("keeps more of a value than it held"));
                                    }
                                    buf.clear();
                                    buf.extend_from_slice(&prev[..keep_front]);
                                    buf.extend_from_slice(middle);
                                    buf.extend_from_slice(&prev[prev.len() - keep_back..]);
                                    Cell::Value(Value::Bytes(buf))
                                }
                                State::Missing => Cell::Missing(reason_of(raw)),
                                State::Unrecorded => Cell::Unrecorded,
                                State::Absent => Cell::Absent,
                            };
                            sink.change(hour, ordinal, cell)?;
                        }
                        Ok(())
                    })?;
                    run.edits += edits.at();
                } else {
                    for at in start..start + held {
                        key = key.saturating_add(packed(key_bytes, key_width, at));
                        let key = Ordinal::try_from(key).map_err(|_| bad("names a key out of range"))? as usize;
                        if key >= prior.numbers.len() {
                            prior.numbers.resize(key + 1, 0);
                            prior.states.resize(key + 1, ABSENT);
                        }
                        let state = state_at(at);
                        let raw = if carries(state) {
                            run.numbers_read += 1;
                            base.wrapping_add(packed(number_bytes, number_width, run.numbers_read - 1) as i64)
                        } else {
                            0
                        };
                        let old_len = if prior.states[key] == VALUE {
                            prior.spans.get(prior.numbers[key] as usize).map_or(0, |&(_, len)| len as usize)
                        } else {
                            0
                        };
                        let number = if state != VALUE {
                            prior.live_bytes = prior.live_bytes.saturating_sub(old_len);
                            raw
                        } else {
                            let keep_front = edits.count()?;
                            let keep_back = edits.count()?;
                            let middle = edits.blob()?;
                            let (start, length) = if prior.states[key] == VALUE { prior.spans.get(prior.numbers[key] as usize).copied().unwrap_or((0, 0)) } else { (0, 0) };
                            if keep_front + keep_back > length as usize {
                                return Err(bad("keeps more of a value than it held"));
                            }
                            let begin = prior.heap.len();
                            let start = start as usize;
                            let end = start + length as usize;
                            prior.heap.extend_from_within(start..start + keep_front);
                            prior.heap.extend_from_slice(middle);
                            prior.heap.extend_from_within(end - keep_back..end);
                            let new_len = prior.heap.len() - begin;
                            prior.live_bytes = prior.live_bytes.saturating_sub(old_len) + new_len;
                            prior.spans.push((begin as u32, new_len as u32));
                            (prior.spans.len() - 1) as i64
                        };
                        prior.numbers[key] = number;
                        prior.states[key] = state;
                        sink.change(hour, key as Ordinal, prior.cell(key))?;
                    }
                    prior.compact_bytes();
                    run.edits += edits.at();
                }
            }
        }
        run.at += held;
        run.group = end;
        *decoded += held as u64;
        self.finish_part()
    }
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
        let mut bytes = open_section(SectionKind::Epoch, &self.parts[0])?;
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
        self.heads.clear();
        self.heads.push(PartHead { start: bytes.at(), after: first, through, count });
        self.prior.kind = kind;
        self.first = first;
        self.keys = keys;
        self.snapshot = snapshot;
        self.part_count = part_count;
        self.streaming = true;
        self.restart(sink)?;
        if self.run.group == self.run.groups.len() {
            self.parts[0] = Vec::new();
        }
        Ok(())
    }

    pub fn restart_streaming<S: EpochSink + ?Sized>(
        &mut self,
        mut load_part: impl FnMut(usize, &mut Vec<u8>) -> Result<(), Refused>,
        sink: &mut S,
    ) -> Result<(), Refused> {
        if !self.streaming {
            return self.restart(sink);
        }
        if self.part != 0 || self.parts[0].is_empty() {
            load_part(0, &mut self.parts[0])?;
            self.heads.truncate(1);
        }
        self.restart(sink)?;
        if self.run.group == self.run.groups.len() {
            self.parts[0] = Vec::new();
        }
        Ok(())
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
                if next_part == self.heads.len() {
                    self.heads.push(head);
                } else {
                    self.heads[next_part] = head;
                }
                self.part = next_part;
                sink.part(head.after, head.through, head.count)?;
                self.run.parse(&self.parts[0], head)?;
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

fn check_part_end(raw: &[u8], part: usize, run: &Run) -> Result<(), Refused> {
    if run.group < run.groups.len() {
        return Ok(());
    }
    let length = raw.len();
    if run.edits == length {
        return Ok(());
    }
    let what = if part == 0 { "an epoch" } else { "an epoch's part" };
    Err(Refused::damaged(what, format!("has {} bytes after its end", length.saturating_sub(run.edits))))
}

fn decode_group<S: EpochSink + ?Sized>(
    raw: &[u8],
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
    let (hour, mut held) = run.groups[run.group];
    let start = run.at;
    let mut end = run.group + 1;
    if prior.kind == ColumnKind::Number {
        while let Some(&(at, more)) = run.groups.get(end) {
            if at > upto || held >= BATCH {
                break;
            }
            held += more;
            end += 1;
        }
    }
    let planed = run.planed;
    let plane = &raw[run.plane.clone()];
    let state_at = |at: usize| if planed { (plane[at / 4] >> ((at % 4) * 2)) & 3 } else { VALUE };
    let key_bytes = &raw[run.keys.clone()];
    let number_bytes = &raw[run.numbers.clone()];
    let (key_width, number_width, base) = (run.key_width, run.number_width, run.base);
    match prior.kind {
        ColumnKind::Number => {
            let Scratch { keys, ordinals, states, deltas, values, .. } = scratch;
            keys.clear();
            unpack_range(key_bytes, key_width, start..start + held, keys, |delta| delta);
            let mut top = 0u64;
            let mut at = 0;
            for &(_, count) in &run.groups[run.group..end] {
                let mut key = 0u64;
                for slot in &mut keys[at..at + count] {
                    key = key.saturating_add(*slot);
                    *slot = key;
                }
                top = top.max(key);
                at += count;
            }
            let top = Ordinal::try_from(top).map_err(|_| bad("names a key out of range"))? as usize;
            if held > 0 && top >= prior.numbers.len() {
                prior.numbers.resize(top + 1, 0);
                prior.states.resize(top + 1, ABSENT);
            }
            ordinals.clear();
            ordinals.extend(keys.iter().map(|&key| key as Ordinal));
            states.clear();
            if planed {
                states.extend((start..start + held).map(state_at));
            } else {
                states.resize(held, VALUE);
            }
            let numbered = if planed { states.iter().filter(|&&state| carries(state)).count() } else { held };
            deltas.clear();
            unpack_range(number_bytes, number_width, run.numbers_read..run.numbers_read + numbered, deltas, |delta| base.wrapping_add(delta as i64));
            run.numbers_read += numbered;
            values.clear();
            if planed {
                let mut delta = deltas.iter();
                for (&ordinal, &state) in ordinals.iter().zip(states.iter()) {
                    let ordinal = ordinal as usize;
                    let raw = if carries(state) { delta.next().copied().unwrap_or(0) } else { 0 };
                    let number = if state == VALUE && prior.states[ordinal] == VALUE { prior.numbers[ordinal].wrapping_add(raw) } else { raw };
                    prior.numbers[ordinal] = number;
                    prior.states[ordinal] = state;
                    values.push(number);
                }
            } else {
                for (&ordinal, &raw) in ordinals.iter().zip(deltas.iter()) {
                    let ordinal = ordinal as usize;
                    let number = if prior.states[ordinal] == VALUE { prior.numbers[ordinal].wrapping_add(raw) } else { raw };
                    prior.numbers[ordinal] = number;
                    prior.states[ordinal] = VALUE;
                    values.push(number);
                }
            }
            sink.number_run(&run.groups[run.group..end], ordinals, states, values)?;
        }
        ColumnKind::Bytes => {
            let mut edits = Bytes::new(&raw[run.edits..]);
            let mut key = 0u64;
            for at in start..start + held {
                key = key.saturating_add(packed(key_bytes, key_width, at));
                let key = Ordinal::try_from(key).map_err(|_| bad("names a key out of range"))? as usize;
                let state = state_at(at);
                let raw = if carries(state) {
                    run.numbers_read += 1;
                    base.wrapping_add(packed(number_bytes, number_width, run.numbers_read - 1) as i64)
                } else {
                    0
                };
                if let Some((lo, hi)) = ord_range
                    && (key < lo || key >= hi)
                {
                    if state == VALUE {
                        let _ = edits.count()?;
                        let _ = edits.count()?;
                        let _ = edits.blob()?;
                    }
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
                    let keep_front = edits.count()?;
                    let keep_back = edits.count()?;
                    let middle = edits.blob()?;
                    if keep_front + keep_back > old_len as usize {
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
                    prior.live_bytes = prior.live_bytes.saturating_sub(old_len as usize);
                }
                if state == VALUE {
                    prior.live_bytes += prior.spans[number as usize].1 as usize;
                }
                prior.numbers[key] = number;
                prior.states[key] = state;
                sink.change(hour, key as Ordinal, prior.cell(key))?;
                prior.compact_bytes();
            }
            run.edits += edits.at();
        }
    }
    run.at += held;
    run.group = end;
    *decoded += held as u64;
    check_part_end(raw, part, run)
}

pub fn decode_parts_streaming<S: EpochSink + ?Sized>(
    part_count: usize,
    upto: Hour,
    chunks: Option<ChunkRange>,
    mut read_part: impl FnMut(usize, &mut Vec<u8>) -> Result<(), Refused>,
    sink: &mut S,
) -> Result<Hour, Refused> {
    if part_count == 0 {
        return Err(Refused::damaged("an epoch", "names no parts"));
    }
    let ord_range = chunks.as_ref().map(|r| ((r.start as usize).saturating_mul(CHUNK), (r.end as usize).saturating_mul(CHUNK)));
    let mut raw = Vec::new();
    read_part(0, &mut raw)?;
    let (kind, first, through, keys, count, snapshot_range, run_start) = {
        let mut bytes = open_section(SectionKind::Epoch, &raw)?;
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
        let snapshot_start = bytes.at();
        bytes.raw(snapshot_bytes)?;
        let snapshot_range = snapshot_start..bytes.at();
        (kind, first, through, keys, count, snapshot_range, bytes.at())
    };
    let mut prior = Prior::new();
    prior.kind = kind;
    sink.begin(kind, first, through, keys, count)?;
    {
        let mut snapshot = Bytes::new(&raw[snapshot_range]);
        prior.decode_snapshot_chunks(&mut snapshot, keys, chunks.as_ref())?;
        snapshot.finish("an epoch's snapshot")?;
    }
    prior.emit_snapshot(keys, sink)?;
    let mut run = Run::default();
    let mut scratch = Scratch::default();
    let mut decoded = 0u64;
    run.parse(&raw, PartHead { start: run_start, after: first, through, count })?;
    check_part_end(&raw, 0, &run)?;
    while let Some(&(hour, _)) = run.groups.get(run.group) {
        if hour > upto {
            break;
        }
        decode_group(&raw, 0, &mut run, &mut prior, &mut scratch, &mut decoded, upto, ord_range, sink)?;
    }
    let mut last = through;
    if part_count > 1 && raw.capacity() > (2 << 20) {
        raw = Vec::new();
    }
    for part_idx in 1..part_count {
        if upto <= last {
            break;
        }
        raw.clear();
        read_part(part_idx, &mut raw)?;
        let (after, through, count, run_start) = {
            let mut bytes = open_section(SectionKind::EpochPart, &raw)?;
            let part_kind = ColumnKind::from_tag(bytes.u8()?).ok_or_else(|| Refused::damaged("an epoch's part", "names an unknown column kind"))?;
            let after = bytes.hour()?;
            let span = bytes.varint_u32()?;
            let through = Hour::try_from(i64::from(after) + i64::from(span)).map_err(|_| Refused::damaged("an epoch's part", "ends out of range"))?;
            let count = bytes.count()?;
            if part_kind != kind || after != last || count > bytes.remaining().saturating_mul(8) {
                return Err(Refused::damaged("an epoch's part", format!("does not continue the epoch of hour {first} from hour {last}")));
            }
            (after, through, count, bytes.at())
        };
        sink.part(after, through, count)?;
        run.parse(&raw, PartHead { start: run_start, after, through, count })?;
        check_part_end(&raw, part_idx, &run)?;
        while let Some(&(hour, _)) = run.groups.get(run.group) {
            if hour > upto {
                break;
            }
            decode_group(&raw, part_idx, &mut run, &mut prior, &mut scratch, &mut decoded, upto, ord_range, sink)?;
        }
        last = through;
    }
    sink.end(last)?;
    Ok(last)
}

pub fn decode_parts_into<S: EpochSink + ?Sized>(parts: &[&[u8]], chunks: ChunkRange, sink: &mut S) -> Result<(), Refused> {
    debug_assert!(chunks.start <= chunks.end, "a chunk range runs forward");
    let mut cursor = EpochCursor::open(parts.to_vec(), sink)?;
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
        self.groups.capacity() * std::mem::size_of::<(Hour, u32)>()
            + self.keys.capacity() * std::mem::size_of::<Ordinal>()
            + self.states.capacity()
            + self.numbers.capacity() * std::mem::size_of::<i64>()
            + self.edits.bytes.capacity()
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

    pub fn encode(&self, last: Hour, out: &mut Out) {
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
        out.pack(&deltas);
        if self.marked {
            out.u8(1);
            out.plane(&self.states);
        } else {
            out.u8(0);
        }
        out.pack_signed(&self.numbers);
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
        part.pack_signed(&dense);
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
        part.pack_signed(&lengths);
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
                part.pack_signed(&dense);
            }
            ColumnKind::Bytes => {
                let lengths: Vec<i64> = numbered
                    .map(|at| if states[at] == VALUE { values[at].len() as i64 } else { numbers[at] })
                    .collect();
                part.pack_signed(&lengths);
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
        part.pack_signed(&dense);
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
        part.pack_signed(&lengths);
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
        self.body.pack_signed(&self.scratch);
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
        self.body.pack_signed(&self.scratch);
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
        self.body.pack_signed(&self.scratch);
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
        self.body.pack_signed(&self.scratch);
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
    run.encode(last, &mut run_out);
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
    run.encode(last, &mut run_out);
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
    run.encode(through, &mut out);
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
    parsed.parse(raw, PartHead { start, after, through, count })?;
    let mut deltas = Vec::with_capacity(count);
    unpack_range(&raw[parsed.keys.clone()], parsed.key_width, 0..count, &mut deltas, |delta| delta);
    let mut keys = Vec::with_capacity(count);
    let mut at = 0;
    for &(_, held) in &parsed.groups {
        let mut key = 0u64;
        for &delta in &deltas[at..at + held] {
            key = key.saturating_add(delta);
            keys.push(Ordinal::try_from(key).map_err(|_| Refused::damaged("an epoch's change run", "names a key out of range"))?);
        }
        at += held;
    }
    let plane = &raw[parsed.plane.clone()];
    let states: Vec<u8> = if parsed.planed { (0..count).map(|at| (plane[at / 4] >> ((at % 4) * 2)) & 3).collect() } else { vec![VALUE; count] };
    let numbered = states.iter().filter(|&&state| carries(state)).count();
    let mut numbers = Vec::with_capacity(numbered);
    let base = parsed.base;
    unpack_range(&raw[parsed.numbers.clone()], parsed.number_width, 0..numbered, &mut numbers, |delta| base.wrapping_add(delta as i64));
    let groups = parsed.groups.iter().map(|&(hour, held)| (hour, held as u32)).collect();
    let marked = states.iter().any(|&state| state != VALUE);
    let edits = Out { bytes: raw[parsed.edits..].to_vec() };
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
