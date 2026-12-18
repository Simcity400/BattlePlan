use crate::bits::{Bytes, Out};
use crate::cell::{Cell, ColumnKind, OwnedCell, State, Value, reason_of, reason_slot};
use crate::envelope::{SectionKind, open_section, section};
use crate::ids::{Hour, Key};
use crate::keys::{read_keys_split, write_keys_split};
use crate::refused::Refused;

const VALUE: u8 = State::Value as u8;
const LOG_NUM_PACKED: u8 = 0;
const LOG_NUM_VARINT: u8 = 1;
const LOG_NUM_DELTA: u8 = 2;
const LOG_NUM_SCALED_BIT: u8 = 0x80;

fn write_log_numbers_inner(out: &mut Out, numbers: &[i64], allow_delta: bool, flag_bit: u8) {
    let packed_len = Out::pack_signed_size(numbers);
    let varint_len = Out::zigzag_varint_size(numbers);
    let varint_total = varint_len + Out::varint_len(varint_len as u64);
    if allow_delta && numbers.len() >= 4 {
        let mut deltas = Vec::with_capacity(numbers.len());
        let mut prev = 0i64;
        for &v in numbers {
            deltas.push(v.wrapping_sub(prev));
            prev = v;
        }
        let delta_len = Out::zigzag_varint_size(&deltas);
        let delta_total = delta_len + Out::varint_len(delta_len as u64);
        if delta_total < varint_total && delta_total < packed_len {
            out.u8(LOG_NUM_DELTA | flag_bit);
            out.pack_zigzag_varint(&deltas);
            return;
        }
    }
    if varint_total < packed_len {
        out.u8(LOG_NUM_VARINT | flag_bit);
        out.pack_zigzag_varint(numbers);
    } else {
        out.u8(LOG_NUM_PACKED | flag_bit);
        out.pack_signed(numbers);
    }
}

fn log_numbers_size(numbers: &[i64], allow_delta: bool) -> usize {
    let packed_len = Out::pack_signed_size(numbers);
    let varint_len = Out::zigzag_varint_size(numbers);
    let mut best = packed_len.min(varint_len + Out::varint_len(varint_len as u64));
    if allow_delta && numbers.len() >= 4 {
        let mut prev = 0i64;
        let mut dl = 0usize;
        for &v in numbers {
            let d = v.wrapping_sub(prev);
            prev = v;
            let zz = ((d << 1) ^ (d >> 63)) as u64;
            dl += Out::varint_len(zz);
        }
        best = best.min(dl + Out::varint_len(dl as u64));
    }
    best
}

fn write_log_numbers(out: &mut Out, numbers: &[i64], allow_delta: bool) {
    if allow_delta
        && let Some((base, scale)) = crate::epoch::affine_scale_of(numbers)
    {
        let raw_cost = log_numbers_size(numbers, allow_delta);
        let base_i128 = i128::from(base);
        let scale_i128 = i128::from(scale);
        let mut scaled = Vec::with_capacity(numbers.len());
        let mut fits = true;
        for &v in numbers {
            match i64::try_from((i128::from(v) - base_i128) / scale_i128) {
                Ok(q) => scaled.push(q),
                Err(_) => {
                    fits = false;
                    break;
                }
            }
        }
        if fits {
            let zz_base = ((base << 1) ^ (base >> 63)) as u64;
            let hdr_cost = Out::varint_len(zz_base) + Out::varint_len(scale);
            if hdr_cost + log_numbers_size(&scaled, allow_delta) < raw_cost {
                let mode_pos = out.bytes.len();
                out.u8(0);
                out.zigzag(base);
                out.varint(scale);
                let inner_pos = out.bytes.len();
                write_log_numbers_inner(out, &scaled, allow_delta, LOG_NUM_SCALED_BIT);
                let mode = out.bytes.remove(inner_pos);
                out.bytes[mode_pos] = mode;
                return;
            }
        }
    }
    write_log_numbers_inner(out, numbers, allow_delta, 0);
}

fn read_log_numbers(bytes: &mut Bytes<'_>, count: usize, out: &mut Vec<i64>, what: &'static str) -> Result<(), Refused> {
    let raw_mode = bytes.u8()?;
    let scaled = (raw_mode & LOG_NUM_SCALED_BIT) != 0;
    let mode = raw_mode & !LOG_NUM_SCALED_BIT;
    let affine = if scaled {
        let base = bytes.zigzag()?;
        let scale = bytes.varint()?;
        if scale <= 1 {
            return Err(Refused::damaged(what, "holds an invalid affine scale"));
        }
        Some((i128::from(base), i128::from(scale)))
    } else {
        None
    };
    let start = out.len();
    match mode {
        LOG_NUM_PACKED => bytes.unpack_signed(count, out)?,
        LOG_NUM_VARINT => bytes.unpack_zigzag_varint(count, out)?,
        LOG_NUM_DELTA => {
            bytes.unpack_zigzag_varint(count, out)?;
            let mut prev = 0i64;
            for v in &mut out[start..] {
                prev = prev.wrapping_add(*v);
                *v = prev;
            }
        }
        _ => return Err(Refused::damaged(what, "names an unknown number encoding")),
    }
    if let Some((base, scale)) = affine {
        for v in &mut out[start..] {
            *v = i128::from(*v)
                .checked_mul(scale)
                .and_then(|p| base.checked_add(p))
                .and_then(|r| i64::try_from(r).ok())
                .ok_or_else(|| Refused::damaged(what, "scaled log number overflows i64"))?;
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plane {
    pub numbers: Vec<i64>,
    pub states: Option<Vec<u8>>,
}

impl Plane {
    fn state(&self, at: usize) -> u8 {
        self.states.as_ref().map_or(VALUE, |states| states[at])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogRows {
    pub first_row: u64,
    pub born: Vec<Hour>,
    pub keys: Vec<Key>,
    pub kinds: Vec<ColumnKind>,
    pub fields: Vec<Plane>,
    pub heap: Vec<u8>,
    pub spans: Vec<(u32, u32)>,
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

fn push_span(heap: &mut Vec<u8>, spans: &mut Vec<(u32, u32)>, value: &[u8]) -> i64 {
    let start = heap.len() as u32;
    heap.extend_from_slice(value);
    spans.push((start, value.len() as u32));
    (spans.len() - 1) as i64
}

impl LogRows {
    pub fn rows(&self) -> usize {
        self.born.len()
    }

    pub fn cell(&self, row: usize, field: usize) -> Cell<'_> {
        let plane = &self.fields[field];
        cell_of(self.kinds[field], plane.state(row), plane.numbers[row], &self.heap, &self.spans)
    }

    pub fn born_through(&self, hour: Hour) -> usize {
        self.born.partition_point(|&born| born <= hour)
    }

    pub fn decode(raw: &[u8]) -> Result<LogRows, Refused> {
        let mut bytes = open_section(SectionKind::LogRows, raw)?;
        let first_row = bytes.varint()?;
        let count = bytes.count()?;
        let born = read_hours(&mut bytes, count, "a log block")?;
        let mut keys = Vec::with_capacity(count.min(bytes.remaining()));
        read_keys_split(&mut bytes, count, false, &mut keys, "a log block")?;
        let fields = bytes.count()?;
        let mut rows = LogRows { first_row, born, keys, kinds: Vec::new(), fields: Vec::new(), heap: Vec::new(), spans: Vec::new() };
        for _ in 0..fields {
            let kind = ColumnKind::from_tag(bytes.u8()?).ok_or_else(|| Refused::damaged("a log block", "names an unknown column kind"))?;
            let mut plane = Plane::default();
            if bytes.u8()? != 0 {
                let mut states = Vec::with_capacity(count);
                bytes.plane(count, &mut states)?;
                plane.states = Some(states);
            }
            read_log_numbers(&mut bytes, count, &mut plane.numbers, "a log block")?;
            if kind == ColumnKind::Bytes {
                for at in 0..count {
                    if plane.state(at) == VALUE {
                        let length = usize::try_from(plane.numbers[at]).map_err(|_| Refused::damaged("a log block", "holds a negative length"))?;
                        let value = bytes.raw(length)?;
                        plane.numbers[at] = push_span(&mut rows.heap, &mut rows.spans, value);
                    }
                }
            }
            rows.kinds.push(kind);
            rows.fields.push(plane);
        }
        bytes.finish("a log block")?;
        Ok(rows)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Amendments {
    pub hours: Vec<Hour>,
    pub rows: Vec<u64>,
    pub fields: Vec<u16>,
    pub states: Option<Vec<u8>>,
    pub numbers: Vec<i64>,
    pub kinds: Vec<ColumnKind>,
    pub heap: Vec<u8>,
    pub spans: Vec<(u32, u32)>,
}

impl Amendments {
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn through(&self, hour: Hour) -> usize {
        self.hours.partition_point(|&at| at <= hour)
    }

    pub fn cell(&self, at: usize) -> Cell<'_> {
        let state = self.states.as_ref().map_or(VALUE, |states| states[at]);
        let kind = self.kinds.get(self.fields[at] as usize).copied().unwrap_or(ColumnKind::Number);
        cell_of(kind, state, self.numbers[at], &self.heap, &self.spans)
    }

    pub fn decode(raw: &[u8], kinds: &[ColumnKind]) -> Result<Amendments, Refused> {
        let bad = |detail: &'static str| Refused::damaged("a log's amendments", detail);
        let mut bytes = open_section(SectionKind::LogAmendments, raw)?;
        let count = bytes.count()?;
        let hours = read_hours(&mut bytes, count, "a log's amendments")?;
        let low = bytes.varint()?;
        let mut offsets = Vec::with_capacity(count);
        bytes.unpack(count, &mut offsets)?;
        let rows = offsets.into_iter().map(|offset| low + offset).collect();
        let mut fields64 = Vec::with_capacity(count);
        bytes.unpack(count, &mut fields64)?;
        let fields = fields64
            .into_iter()
            .map(|field| u16::try_from(field).ok().filter(|&field| (field as usize) < kinds.len()).ok_or_else(|| bad("names a field out of range")))
            .collect::<Result<Vec<u16>, Refused>>()?;
        let states = if bytes.u8()? != 0 {
            let mut states = Vec::with_capacity(count);
            bytes.plane(count, &mut states)?;
            Some(states)
        } else {
            None
        };
        let mut numbers = Vec::with_capacity(count);
        read_log_numbers(&mut bytes, count, &mut numbers, "a log's amendments")?;
        let mut amendments = Amendments { hours, rows, fields, states, numbers, kinds: kinds.to_vec(), heap: Vec::new(), spans: Vec::new() };
        for at in 0..count {
            let state = amendments.states.as_ref().map_or(VALUE, |states| states[at]);
            if state == VALUE && kinds[amendments.fields[at] as usize] == ColumnKind::Bytes {
                let value = bytes.blob()?;
                amendments.numbers[at] = push_span(&mut amendments.heap, &mut amendments.spans, value);
            }
        }
        bytes.finish("a log's amendments")?;
        Ok(amendments)
    }
}

fn read_hours(bytes: &mut Bytes<'_>, count: usize, what: &'static str) -> Result<Vec<Hour>, Refused> {
    let groups = bytes.count()?;
    let mut hours = Vec::with_capacity(count);
    let mut hour = 0i64;
    for _ in 0..groups {
        hour += bytes.zigzag()?;
        let held = bytes.count()?;
        let at = Hour::try_from(hour).map_err(|_| Refused::damaged(what, "names an hour out of range"))?;
        if hours.len() + held > count {
            return Err(Refused::damaged(what, "holds more hours than entries"));
        }
        hours.extend(std::iter::repeat_n(at, held));
    }
    if hours.len() != count {
        return Err(Refused::damaged(what, "holds fewer hours than entries"));
    }
    Ok(hours)
}

fn write_hours(out: &mut Out, hours: &[Hour]) {
    let mut groups: Vec<(Hour, u64)> = Vec::new();
    for &hour in hours {
        match groups.last_mut() {
            Some((at, held)) if *at == hour => *held += 1,
            _ => groups.push((hour, 1)),
        }
    }
    out.varint(groups.len() as u64);
    let mut last = 0i64;
    for (hour, held) in groups {
        out.zigzag(i64::from(hour) - last);
        out.varint(held);
        last = i64::from(hour);
    }
}

fn plane_of<'a>(cells: impl Iterator<Item = &'a OwnedCell> + Clone, kind: ColumnKind, out: &mut Out, inline_bytes: bool) {
    let states: Vec<u8> = cells.clone().map(|cell| cell.state() as u8).collect();
    let marked = states.iter().any(|&state| state != VALUE);
    out.u8(u8::from(marked));
    if marked {
        out.plane(&states);
    }
    let numbers: Vec<i64> = cells
        .clone()
        .map(|cell| match cell {
            OwnedCell::Number(value) => *value,
            OwnedCell::Bytes(value) => value.len() as i64,
            OwnedCell::Missing(reason) => reason_slot(*reason),
            OwnedCell::Unrecorded | OwnedCell::Absent => 0,
        })
        .collect();
    write_log_numbers(out, &numbers, kind == ColumnKind::Number);
    if inline_bytes && kind == ColumnKind::Bytes {
        for cell in cells {
            if let OwnedCell::Bytes(value) = cell {
                out.raw(value);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct LogBlockWriter {
    first_row: u64,
    kinds: Vec<ColumnKind>,
    born: Vec<Hour>,
    keys: Vec<Key>,
    cells: Vec<Vec<OwnedCell>>,
}

impl LogBlockWriter {
    pub fn new(first_row: u64, kinds: Vec<ColumnKind>) -> LogBlockWriter {
        let cells = vec![Vec::new(); kinds.len()];
        LogBlockWriter { first_row, kinds, born: Vec::new(), keys: Vec::new(), cells }
    }

    pub fn first_row(&self) -> u64 {
        self.first_row
    }

    pub fn rows(&self) -> usize {
        self.born.len()
    }

    pub fn first_hour(&self) -> Option<Hour> {
        self.born.first().copied()
    }

    pub fn last_hour(&self) -> Option<Hour> {
        self.born.last().copied()
    }

    pub fn push(&mut self, hour: Hour, key: Key, cells: &[Cell<'_>]) -> u64 {
        debug_assert!(self.born.last().is_none_or(|&last| last <= hour), "log rows are born in hour order");
        self.born.push(hour);
        self.keys.push(key);
        for (field, column) in self.cells.iter_mut().enumerate() {
            column.push(cells.get(field).map_or(OwnedCell::Unrecorded, Cell::owned));
        }
        self.first_row + self.born.len() as u64 - 1
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Out::new();
        out.varint(self.first_row);
        out.varint(self.born.len() as u64);
        write_hours(&mut out, &self.born);
        write_keys_split(&self.keys, &mut out);
        out.varint(self.kinds.len() as u64);
        for (kind, cells) in self.kinds.iter().zip(&self.cells) {
            out.u8(kind.tag());
            plane_of(cells.iter(), *kind, &mut out, true);
        }
        section(SectionKind::LogRows, &out.bytes)
    }
}

#[derive(Clone, Debug, Default)]
pub struct AmendWriter {
    entries: Vec<(Hour, u64, u16, OwnedCell)>,
}

impl AmendWriter {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn push(&mut self, hour: Hour, row: u64, field: u16, cell: Cell<'_>) {
        debug_assert!(self.entries.last().is_none_or(|&(last, ..)| last <= hour), "amendments arrive in hour order");
        self.entries.push((hour, row, field, cell.owned()));
    }

    pub fn span(&self) -> Option<(Hour, Hour, u64, u64)> {
        let first = self.entries.first()?.0;
        let last = self.entries.last()?.0;
        let low = self.entries.iter().map(|entry| entry.1).min()?;
        let high = self.entries.iter().map(|entry| entry.1).max()?;
        Some((first, last, low, high))
    }

    pub fn settle(&mut self) {
        self.entries.sort_by_key(|&(hour, row, field, _)| (hour, row, field));
        self.entries.dedup_by(|later, earlier| (later.0, later.1, later.2) == (earlier.0, earlier.1, earlier.2) && {
            earlier.3 = later.3.clone();
            true
        });
    }

    pub fn encode(&mut self, kinds: &[ColumnKind]) -> Vec<u8> {
        self.settle();
        let mut out = Out::new();
        out.varint(self.entries.len() as u64);
        let hours: Vec<Hour> = self.entries.iter().map(|entry| entry.0).collect();
        write_hours(&mut out, &hours);
        let low = self.entries.iter().map(|entry| entry.1).min().unwrap_or(0);
        out.varint(low);
        let rows: Vec<u64> = self.entries.iter().map(|entry| entry.1 - low).collect();
        out.pack(&rows);
        let fields: Vec<u64> = self.entries.iter().map(|entry| u64::from(entry.2)).collect();
        out.pack(&fields);
        plane_of(self.entries.iter().map(|entry| &entry.3), ColumnKind::Number, &mut out, false);
        for (_, _, field, cell) in &self.entries {
            if let OwnedCell::Bytes(value) = cell
                && kinds.get(*field as usize) == Some(&ColumnKind::Bytes)
            {
                out.blob(value);
            }
        }
        self.entries.clear();
        section(SectionKind::LogAmendments, &out.bytes)
    }
}
