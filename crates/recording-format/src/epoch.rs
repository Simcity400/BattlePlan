use std::collections::HashMap;
use std::ops::Range;

use crate::bits::{Bytes, Out, plane_all_zero, plane_bytes, plane_count_carries};
use crate::cell::{Cell, ColumnKind, State, Value, reason_of, reason_slot};
use crate::envelope::{SectionKind, open_section};
use crate::ids::{HOURS_A_DAY, Hour, Ordinal};
use crate::refused::Refused;

pub use recording_index::{ALL_CHUNKS, CHUNK, ChunkRange, chunks_of};

const BATCH: usize = 4 * CHUNK;

type FastMap<K, V> = HashMap<K, V, foldhash::fast::FixedState>;

const VALUE: u8 = State::Value as u8;
const ABSENT: u8 = State::Absent as u8;
const PLANE: u8 = 1;
const ALL_ABSENT: u8 = 2;
const VARINT_NUMS: u8 = 4;
const BYTES_SPLIT_4: u8 = 8;
const BYTES_SPLIT_8: u8 = 16;
const BYTES_TRANS_LIST: u8 = BYTES_SPLIT_4 | BYTES_SPLIT_8;
const DELTA_NUMS: u8 = 32;
const BYTES_SNAP_VDICT: u8 = 64;
const SCALED_NUMS: u8 = 128;

const TRANS_U32_DELTA: u8 = 0;
const TRANS_U64_HANDLE: u8 = 1;

fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    if a == 0 {
        return b;
    }
    if b == 0 {
        return a;
    }
    let shift = (a | b).trailing_zeros();
    a >>= a.trailing_zeros();
    loop {
        b >>= b.trailing_zeros();
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        b -= a;
        if b == 0 {
            return a << shift;
        }
    }
}

pub(crate) fn affine_scale_of(dense: &[i64]) -> Option<(i64, u64)> {
    if dense.len() < 4 {
        return None;
    }
    let base = dense[0];
    let mut g = 0u128;
    for &v in &dense[1..] {
        let d = i128::from(v) - i128::from(base);
        if d != 0 {
            g = gcd_u128(g, d.unsigned_abs());
            if g == 1 {
                return None;
            }
        }
    }
    if g <= 1 {
        return None;
    }
    let scale = u64::try_from(g).ok()?;
    Some((base, scale))
}

pub(crate) fn delta_gcd_of<I: Iterator<Item = i64>>(values: I) -> Option<u64> {
    let mut g = 0u128;
    let mut count = 0usize;
    for v in values {
        if v != 0 {
            count += 1;
            g = gcd_u128(g, i128::from(v).unsigned_abs());
            if g == 1 {
                return None;
            }
        }
    }
    if g <= 1 || count < 2 {
        return None;
    }
    u64::try_from(g).ok()
}

fn try_encode_u64_handle_list<'a, I>(slices: I, total: usize) -> Option<Vec<u8>>
where
    I: Iterator<Item = &'a [u8]> + Clone,
{
    let words = total / 8;
    let mut lo_deltas = Vec::with_capacity(words);
    let mut hi_deltas = Vec::with_capacity(words);
    let mut prev_lo = 0u32;
    let mut prev_hi = 0u32;
    for slice in slices {
        for w in slice.chunks_exact(8) {
            let lo = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            let hi = u32::from_le_bytes([w[4], w[5], w[6], w[7]]);
            lo_deltas.push(i64::from(lo.wrapping_sub(prev_lo) as i32));
            hi_deltas.push(i64::from(hi.wrapping_sub(prev_hi) as i32));
            prev_lo = lo;
            prev_hi = hi;
        }
    }
    let lo_sz = Out::zigzag_varint_size(&lo_deltas);
    let hi_sz = Out::zigzag_varint_size(&hi_deltas);
    let est = 1 + Out::varint_len(lo_sz as u64) + lo_sz + Out::varint_len(hi_sz as u64) + hi_sz;
    if est + Out::varint_len(est as u64) >= total.saturating_mul(3) / 4 {
        return None;
    }
    let mut buf = Out::new();
    buf.bytes.reserve(est);
    buf.u8(TRANS_U64_HANDLE);
    buf.pack_zigzag_varint(&lo_deltas);
    buf.pack_zigzag_varint(&hi_deltas);
    Some(buf.bytes)
}

fn try_encode_u32_delta_list<'a, I>(slices: I, total: usize) -> Option<Vec<u8>>
where
    I: Iterator<Item = &'a [u8]> + Clone,
{
    let words = total / 4;
    let mut deltas = Vec::with_capacity(words);
    let mut prev = 0u32;
    for slice in slices {
        for w in slice.chunks_exact(4) {
            let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            deltas.push(i64::from(v.wrapping_sub(prev) as i32));
            prev = v;
        }
    }
    let sz = Out::zigzag_varint_size(&deltas);
    let est = 1 + Out::varint_len(sz as u64) + sz;
    if est + Out::varint_len(est as u64) >= total.saturating_mul(3) / 4 {
        return None;
    }
    let mut buf = Out::new();
    buf.bytes.reserve(est);
    buf.u8(TRANS_U32_DELTA);
    buf.pack_zigzag_varint(&deltas);
    Some(buf.bytes)
}

fn write_snapshot_bytes<'a, I>(out: &mut Out, slices: I) -> u8
where
    I: Iterator<Item = &'a [u8]> + Clone,
{
    let mut total = 0usize;
    let mut mod8 = true;
    let mut mod4 = true;
    for slice in slices.clone() {
        let len = slice.len();
        total += len;
        if len & 7 != 0 {
            mod8 = false;
            if len & 3 != 0 {
                mod4 = false;
            }
        }
    }
    if total >= 32 && mod8 {
        if let Some(encoded) = try_encode_u64_handle_list(slices.clone(), total) {
            out.varint(encoded.len() as u64);
            out.raw(&encoded);
            return BYTES_TRANS_LIST;
        }
    } else if total >= 32 && mod4 {
        if let Some(encoded) = try_encode_u32_delta_list(slices.clone(), total) {
            out.varint(encoded.len() as u64);
            out.raw(&encoded);
            return BYTES_TRANS_LIST;
        }
    }
    let (flag, stride) = if total >= 64 && mod8 {
        let mut zeros = 0usize;
        let words = total / 8;
        for slice in slices.clone() {
            for word in slice.chunks_exact(8) {
                zeros += usize::from(word[2] == 0)
                    + usize::from(word[3] == 0)
                    + usize::from(word[5] == 0)
                    + usize::from(word[6] == 0)
                    + usize::from(word[7] == 0);
            }
        }
        if zeros * 2 >= words * 5 {
            (BYTES_SPLIT_8, 8usize)
        } else {
            (0, 0)
        }
    } else if total >= 64 && mod4 {
        let mut zeros = 0usize;
        let words = total / 4;
        for slice in slices.clone() {
            for word in slice.chunks_exact(4) {
                zeros += usize::from(word[2] == 0) + usize::from(word[3] == 0);
            }
        }
        if zeros >= words {
            (BYTES_SPLIT_4, 4usize)
        } else {
            (0, 0)
        }
    } else {
        (0, 0)
    };
    if stride == 0 {
        out.bytes.reserve(total);
        for slice in slices {
            if !slice.is_empty() {
                out.raw(slice);
            }
        }
        return 0;
    }
    let count = total / stride;
    let base = out.bytes.len();
    out.bytes.resize(base + total, 0);
    let dst = &mut out.bytes[base..base + total];
    let mut idx = 0usize;
    for slice in slices {
        for word in slice.chunks_exact(stride) {
            for lane in 0..stride {
                dst[lane * count + idx] = word[lane];
            }
            idx += 1;
        }
    }
    flag
}

fn append_snapshot_bytes_list(heap: &mut Vec<u8>, encoded: &[u8], total_bytes: usize) -> Result<u32, Refused> {
    let heap_base = u32::try_from(heap.len()).map_err(|_| Refused::damaged("an epoch's snapshot", "bytes heap exceeds 4 GiB"))?;
    let next_len = heap.len().checked_add(total_bytes).ok_or_else(|| Refused::damaged("an epoch's snapshot", "bytes heap overflow"))?;
    if next_len > u32::MAX as usize {
        return Err(Refused::damaged("an epoch's snapshot", "bytes heap exceeds 4 GiB"));
    }
    let mut sub = Bytes::new(encoded);
    let tag = sub.u8()?;
    match tag {
        TRANS_U32_DELTA => {
            if !total_bytes.is_multiple_of(4) {
                return Err(Refused::damaged("an epoch's snapshot", "u32 list length is not aligned"));
            }
            let words = total_bytes / 4;
            let mut deltas = Vec::with_capacity(words.min(sub.remaining()));
            sub.unpack_zigzag_varint(words, &mut deltas)?;
            sub.finish("a u32 list snapshot")?;
            heap.reserve(total_bytes);
            let mut prev = 0u32;
            for d in deltas {
                let step = i32::try_from(d).map_err(|_| Refused::damaged("an epoch's snapshot", "u32 list delta out of range"))?;
                prev = prev.wrapping_add(step as u32);
                heap.extend_from_slice(&prev.to_le_bytes());
            }
        }
        TRANS_U64_HANDLE => {
            if !total_bytes.is_multiple_of(8) {
                return Err(Refused::damaged("an epoch's snapshot", "u64 list length is not aligned"));
            }
            let words = total_bytes / 8;
            let mut lo_deltas = Vec::with_capacity(words.min(sub.remaining()));
            let mut hi_deltas = Vec::with_capacity(words.min(sub.remaining()));
            sub.unpack_zigzag_varint(words, &mut lo_deltas)?;
            sub.unpack_zigzag_varint(words, &mut hi_deltas)?;
            sub.finish("a u64 handle list snapshot")?;
            heap.reserve(total_bytes);
            let mut prev_lo = 0u32;
            let mut prev_hi = 0u32;
            for (dl, dh) in lo_deltas.into_iter().zip(hi_deltas) {
                let sl = i32::try_from(dl).map_err(|_| Refused::damaged("an epoch's snapshot", "u64 lo delta out of range"))?;
                let sh = i32::try_from(dh).map_err(|_| Refused::damaged("an epoch's snapshot", "u64 hi delta out of range"))?;
                prev_lo = prev_lo.wrapping_add(sl as u32);
                prev_hi = prev_hi.wrapping_add(sh as u32);
                heap.extend_from_slice(&prev_lo.to_le_bytes());
                heap.extend_from_slice(&prev_hi.to_le_bytes());
            }
        }
        _ => return Err(Refused::damaged("an epoch's snapshot", "names an unknown bytes list transform")),
    }
    Ok(heap_base)
}

fn append_snapshot_bytes(heap: &mut Vec<u8>, chunk_bytes: &[u8], flags: u8) -> Result<u32, Refused> {
    let split = flags & (BYTES_SPLIT_4 | BYTES_SPLIT_8);
    let heap_base = u32::try_from(heap.len()).map_err(|_| Refused::damaged("an epoch's snapshot", "bytes heap exceeds 4 GiB"))?;
    let next_len = heap.len().checked_add(chunk_bytes.len()).ok_or_else(|| Refused::damaged("an epoch's snapshot", "bytes heap overflow"))?;
    if next_len > u32::MAX as usize {
        return Err(Refused::damaged("an epoch's snapshot", "bytes heap exceeds 4 GiB"));
    }
    match split {
        0 => heap.extend_from_slice(chunk_bytes),
        BYTES_SPLIT_4 | BYTES_SPLIT_8 => {
            let stride = if split == BYTES_SPLIT_8 { 8usize } else { 4usize };
            if !chunk_bytes.len().is_multiple_of(stride) {
                return Err(Refused::damaged("an epoch's snapshot", "split bytes length is not aligned to stride"));
            }
            let count = chunk_bytes.len() / stride;
            let base = heap.len();
            heap.resize(base + chunk_bytes.len(), 0);
            let dst = &mut heap[base..base + chunk_bytes.len()];
            for idx in 0..count {
                let off = idx * stride;
                for lane in 0..stride {
                    dst[off + lane] = chunk_bytes[lane * count + idx];
                }
            }
        }
        _ => return Err(Refused::damaged("an epoch's snapshot", "names an unknown bytes split flag")),
    }
    Ok(heap_base)
}

const RUN_HOUR_MAJOR: u8 = 0;
pub(crate) const RUN_KEY_MAJOR_D1: u8 = 1;
pub(crate) const RUN_KEY_MAJOR_D2: u8 = 2;
const RUN_KEY_MAJOR_BYTES: u8 = 3;
pub(crate) const RUN_KEY_MAJOR_HOUR_DELTA: u8 = 4;
pub(crate) const RUN_KEY_MAJOR_D1_SCALED: u8 = 5;
pub(crate) const RUN_KEY_MAJOR_D2_SCALED: u8 = 6;

const BYTES_KM_FBM: u8 = 0;
const BYTES_KM_VDICT: u8 = 1;
const BYTES_KM_TXOR: u8 = 2;
const BYTES_KM_SPARSE: u8 = 3;

const NUM_PACKED: u8 = 0;
const NUM_VARINT_D1: u8 = 1;
const NUM_VARINT_D2: u8 = 2;

const EDITS_INLINE: u8 = 0;
const EDITS_DICT: u8 = 1;

const MAX_TXOR_LEN: usize = 256;
const MAX_VDICT_BYTES: usize = 128 << 20;

fn snapshot_delta_size(dense: &[i64]) -> usize {
    if dense.len() < 4 {
        return usize::MAX;
    }
    let mut prev = 0i64;
    let mut dl = 0usize;
    for &v in dense {
        let d = v.wrapping_sub(prev);
        prev = v;
        let zz = ((d << 1) ^ (d >> 63)) as u64;
        dl += Out::varint_len(zz);
    }
    dl + Out::varint_len(dl as u64)
}

fn snapshot_nums_size(dense: &[i64]) -> usize {
    let packed_len = Out::pack_signed_size(dense);
    let varint_len = Out::zigzag_varint_size(dense);
    let varint_total = varint_len + Out::varint_len(varint_len as u64);
    let delta_total = snapshot_delta_size(dense);
    packed_len.min(varint_total).min(delta_total)
}

fn write_snapshot_nums_inner(out: &mut Out, dense: &[i64]) -> u8 {
    let packed_len = Out::pack_signed_size(dense);
    let varint_len = Out::zigzag_varint_size(dense);
    let varint_total = varint_len + Out::varint_len(varint_len as u64);
    let delta_total = snapshot_delta_size(dense);
    if delta_total < varint_total && delta_total < packed_len {
        let mut prev = 0i64;
        let mut deltas = Vec::with_capacity(dense.len());
        for &v in dense {
            deltas.push(v.wrapping_sub(prev));
            prev = v;
        }
        out.pack_zigzag_varint(&deltas);
        VARINT_NUMS | DELTA_NUMS
    } else if varint_total < packed_len {
        out.pack_zigzag_varint(dense);
        VARINT_NUMS
    } else {
        out.pack_signed(dense);
        0
    }
}

fn write_snapshot_nums(out: &mut Out, dense: &[i64]) -> u8 {
    if let Some((base, scale)) = affine_scale_of(dense) {
        let raw_cost = snapshot_nums_size(dense);
        let scale_i128 = i128::from(scale);
        let base_i128 = i128::from(base);
        let mut scaled = Vec::with_capacity(dense.len());
        let mut fits = true;
        for &v in dense {
            let q = (i128::from(v) - base_i128) / scale_i128;
            match i64::try_from(q) {
                Ok(qv) => scaled.push(qv),
                Err(_) => {
                    fits = false;
                    break;
                }
            }
        }
        if fits {
            let zz_base = ((base << 1) ^ (base >> 63)) as u64;
            let hdr_cost = Out::varint_len(zz_base) + Out::varint_len(scale);
            if hdr_cost + snapshot_nums_size(&scaled) < raw_cost {
                out.zigzag(base);
                out.varint(scale);
                return SCALED_NUMS | write_snapshot_nums_inner(out, &scaled);
            }
        }
    }
    write_snapshot_nums_inner(out, dense)
}

fn write_snapshot_bytes_chunk(part: &mut Out, flag_pos: usize, nums: &[i64], vals: &[(&[u8], usize)]) {
    let total_raw: usize = vals.iter().map(|&(s, _)| s.len()).sum();
    if vals.len() >= 4 && total_raw >= 32 {
        let mut seen: FastMap<&[u8], u32> = FastMap::with_capacity_and_hasher(vals.len(), Default::default());
        let mut unique: Vec<&[u8]> = Vec::with_capacity(vals.len());
        let mut dict_expanded = 0usize;
        for &(slice, _) in vals {
            if !seen.contains_key(slice) {
                dict_expanded = dict_expanded.saturating_add(slice.len());
                seen.insert(slice, 0);
                unique.push(slice);
            }
        }
        if unique.len().saturating_mul(4) <= vals.len().saturating_mul(3) && dict_expanded <= MAX_VDICT_BYTES {
            unique.sort_unstable();
            for (i, &slice) in unique.iter().enumerate() {
                seen.insert(slice, i as u32);
            }
            let mut dict_out = Out::new();
            dict_out.varint(unique.len() as u64);
            let mut prev: &[u8] = &[];
            for &entry in &unique {
                let shared = prev.iter().zip(entry).take_while(|(a, b)| a == b).count();
                let suffix = &entry[shared..];
                dict_out.varint(shared as u64);
                dict_out.varint(suffix.len() as u64);
                dict_out.raw(suffix);
                prev = entry;
            }
            let mut dict_nums = nums.to_vec();
            for &(slice, num_idx) in vals {
                dict_nums[num_idx] = i64::from(seen[slice]);
            }
            let vdict_cost = snapshot_nums_size(&dict_nums) + dict_out.len();
            let raw_cost = snapshot_nums_size(nums) + total_raw;
            if vdict_cost < raw_cost {
                let num_flag = write_snapshot_nums_inner(part, &dict_nums);
                part.raw(&dict_out.bytes);
                part.bytes[flag_pos] |= num_flag | BYTES_SNAP_VDICT;
                return;
            }
        }
    }
    let num_flag = write_snapshot_nums_inner(part, nums);
    let split_flag = write_snapshot_bytes(part, vals.iter().map(|&(s, _)| s));
    part.bytes[flag_pos] |= num_flag | split_flag;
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

    fn push_bytes(&mut self, value: &[u8]) -> Result<i64, Refused> {
        let start = u32::try_from(self.heap.len()).map_err(|_| Refused::damaged("an epoch", "byte heap exceeds 4 GiB"))?;
        let len = u32::try_from(value.len()).map_err(|_| Refused::damaged("an epoch", "byte cell exceeds 4 GiB"))?;
        let _end = self.heap.len().checked_add(value.len()).and_then(|end| u32::try_from(end).ok()).ok_or_else(|| Refused::damaged("an epoch", "byte heap exceeds 4 GiB"))?;
        self.heap.extend_from_slice(value);
        self.spans.push((start, len));
        Ok((self.spans.len() - 1) as i64)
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
pub(crate) struct Prior {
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
            if flags & DELTA_NUMS != 0 && flags & VARINT_NUMS == 0 {
                return Err(Refused::damaged("an epoch's snapshot", "uses delta flag without varint"));
            }
            if flags & SCALED_NUMS != 0 && self.kind == ColumnKind::Bytes {
                return Err(Refused::damaged("an epoch's snapshot", "uses scaled flag on a bytes column"));
            }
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
                let affine = if flags & SCALED_NUMS != 0 {
                    let base = part.zigzag()?;
                    let scale = part.varint()?;
                    if scale <= 1 {
                        return Err(Refused::damaged("an epoch's snapshot", "holds an invalid affine scale"));
                    }
                    Some((i128::from(base), i128::from(scale)))
                } else {
                    None
                };
                let numbered = self.states[start..start + held].iter().filter(|&&state| carries(state)).count();
                self.dense.clear();
                if flags & VARINT_NUMS != 0 {
                    part.unpack_zigzag_varint(numbered, &mut self.dense)?;
                    if flags & DELTA_NUMS != 0 {
                        let mut acc = 0i64;
                        for v in &mut self.dense {
                            acc = acc.wrapping_add(*v);
                            *v = acc;
                        }
                    }
                } else {
                    part.unpack_signed(numbered, &mut self.dense)?;
                }
                if let Some((base, scale)) = affine {
                    for v in &mut self.dense {
                        let raw = i128::from(*v)
                            .checked_mul(scale)
                            .and_then(|p| base.checked_add(p))
                            .and_then(|r| i64::try_from(r).ok())
                            .ok_or_else(|| Refused::damaged("an epoch's snapshot", "scaled number overflows i64"))?;
                        *v = raw;
                    }
                }
                let mut dense = self.dense.iter();
                for &state in &self.states[start..start + held] {
                    self.numbers.push(if carries(state) { dense.next().copied().unwrap_or(0) } else { 0 });
                }
            } else {
                if planes {
                    self.states.resize(start + held, VALUE);
                }
                let affine = if flags & SCALED_NUMS != 0 {
                    let base = part.zigzag()?;
                    let scale = part.varint()?;
                    if scale <= 1 {
                        return Err(Refused::damaged("an epoch's snapshot", "holds an invalid affine scale"));
                    }
                    Some((i128::from(base), i128::from(scale)))
                } else {
                    None
                };
                if flags & VARINT_NUMS != 0 {
                    part.unpack_zigzag_varint(held, &mut self.numbers)?;
                    if flags & DELTA_NUMS != 0 {
                        let mut acc = 0i64;
                        for v in &mut self.numbers[start..start + held] {
                            acc = acc.wrapping_add(*v);
                            *v = acc;
                        }
                    }
                } else {
                    part.unpack_signed(held, &mut self.numbers)?;
                }
                if let Some((base, scale)) = affine {
                    for v in &mut self.numbers[start..start + held] {
                        let raw = i128::from(*v)
                            .checked_mul(scale)
                            .and_then(|p| base.checked_add(p))
                            .and_then(|r| i64::try_from(r).ok())
                            .ok_or_else(|| Refused::damaged("an epoch's snapshot", "scaled number overflows i64"))?;
                        *v = raw;
                    }
                }
            }
            if self.kind == ColumnKind::Bytes {
                if flags & BYTES_SNAP_VDICT != 0 {
                    if flags & (BYTES_SPLIT_4 | BYTES_SPLIT_8) != 0 {
                        return Err(Refused::damaged("an epoch's snapshot", "combines bytes split and vdict"));
                    }
                    let dict_count = part.count()?;
                    if dict_count > held {
                        return Err(Refused::damaged("an epoch's snapshot", "vdict exceeds chunk key count"));
                    }
                    let span_base = self.spans.len();
                    self.spans.reserve(dict_count);
                    let mut prev_span = (0u32, 0u32);
                    let mut dict_expanded = 0usize;
                    for _ in 0..dict_count {
                        let shared = part.count()?;
                        let suffix_len = part.count()?;
                        if shared > prev_span.1 as usize {
                            return Err(Refused::damaged("an epoch's snapshot", "vdict prefix exceeds prior entry"));
                        }
                        let suffix = part.raw(suffix_len)?;
                        let entry_len = shared
                            .checked_add(suffix_len)
                            .ok_or_else(|| Refused::damaged("an epoch's snapshot", "vdict entry length overflow"))?;
                        dict_expanded = dict_expanded
                            .checked_add(entry_len)
                            .ok_or_else(|| Refused::damaged("an epoch's snapshot", "vdict decoded size overflow"))?;
                        if dict_expanded > MAX_VDICT_BYTES {
                            return Err(Refused::damaged("an epoch's snapshot", "vdict exceeds decoded size budget"));
                        }
                        let next_heap = self
                            .heap
                            .len()
                            .checked_add(entry_len)
                            .ok_or_else(|| Refused::damaged("an epoch's snapshot", "bytes heap overflow"))?;
                        if next_heap > u32::MAX as usize {
                            return Err(Refused::damaged("an epoch's snapshot", "bytes heap exceeds 4 GiB"));
                        }
                        let heap_start = self.heap.len() as u32;
                        if shared > 0 {
                            let ps = prev_span.0 as usize;
                            self.heap.extend_from_within(ps..ps + shared);
                        }
                        self.heap.extend_from_slice(suffix);
                        let entry_u32 = entry_len as u32;
                        self.spans.push((heap_start, entry_u32));
                        prev_span = (heap_start, entry_u32);
                    }
                    for at in start..start + held {
                        if !planes || self.states[at] == VALUE {
                            let idx = usize::try_from(self.numbers[at])
                                .map_err(|_| Refused::damaged("an epoch's snapshot", "holds a negative vdict index"))?;
                            if idx >= dict_count {
                                return Err(Refused::damaged("an epoch's snapshot", "vdict index out of range"));
                            }
                            self.numbers[at] = (span_base + idx) as i64;
                        }
                    }
                } else if !planes {
                    let mut total_bytes = 0usize;
                    for at in start..start + held {
                        let length = usize::try_from(self.numbers[at]).map_err(|_| Refused::damaged("an epoch's snapshot", "holds a negative length"))?;
                        total_bytes = total_bytes.checked_add(length).ok_or_else(|| Refused::damaged("an epoch's snapshot", "bytes length overflow"))?;
                    }
                    let heap_base = if flags & BYTES_TRANS_LIST == BYTES_TRANS_LIST {
                        let enc_len = part.count()?;
                        let enc = part.raw(enc_len)?;
                        append_snapshot_bytes_list(&mut self.heap, enc, total_bytes)?
                    } else {
                        let chunk_bytes = part.raw(total_bytes)?;
                        append_snapshot_bytes(&mut self.heap, chunk_bytes, flags)?
                    };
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
                    let heap_base = if flags & BYTES_TRANS_LIST == BYTES_TRANS_LIST {
                        let enc_len = part.count()?;
                        let enc = part.raw(enc_len)?;
                        append_snapshot_bytes_list(&mut self.heap, enc, total_bytes)?
                    } else {
                        let chunk_bytes = part.raw(total_bytes)?;
                        append_snapshot_bytes(&mut self.heap, chunk_bytes, flags)?
                    };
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
            } else if flags & (BYTES_SPLIT_4 | BYTES_SPLIT_8 | BYTES_SNAP_VDICT) != 0 {
                return Err(Refused::damaged("an epoch's snapshot", "uses bytes flags on a number column"));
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum BytesEditMode {
    #[default]
    Inline,
    Dict,
    KmFbm,
    KmVdict,
    KmTxor,
    KmSparse,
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
    bytes_mode: BytesEditMode,
    km_spans: Vec<(u32, u32)>,
    km_at: usize,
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
            + self.km_spans.capacity() * std::mem::size_of::<(u32, u32)>()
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
        self.km_spans.clear();
        self.group = 0;
        self.at = 0;
        self.numbers_read = 0;
        self.edits_at = 0;
        self.dict_at = 0;
        self.km_at = 0;
        self.bytes_mode = BytesEditMode::Inline;
        match mode {
            RUN_HOUR_MAJOR => {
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
                            self.bytes_mode = BytesEditMode::Dict;
                        }
                        _ => return Err(bad("names an unknown byte edit encoding")),
                    }
                }
                bytes.finish("an epoch's change run")?;
                Ok(())
            }
            RUN_KEY_MAJOR_D1 | RUN_KEY_MAJOR_D2 | RUN_KEY_MAJOR_HOUR_DELTA | RUN_KEY_MAJOR_D1_SCALED | RUN_KEY_MAJOR_D2_SCALED => {
                if kind != ColumnKind::Number {
                    return Err(bad("uses key-major layout on a non-number column"));
                }
                let use_d2 = mode == RUN_KEY_MAJOR_D2 || mode == RUN_KEY_MAJOR_D2_SCALED;
                let use_hour_delta = mode == RUN_KEY_MAJOR_HOUR_DELTA;
                let scale = if mode == RUN_KEY_MAJOR_D1_SCALED || mode == RUN_KEY_MAJOR_D2_SCALED {
                    let s = bytes.varint()?;
                    if s <= 1 {
                        return Err(bad("holds an invalid key-major value scale"));
                    }
                    Some(i128::from(s))
                } else {
                    None
                };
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
                        let mut prev_val_h: Option<i64> = None;
                        for _ in 0..kcnt {
                            let st = states_out[pos];
                            let val = if use_hour_delta {
                                if st == VALUE {
                                    let h_i64 = i64::from(hours_out[pos]);
                                    let v = match prev_val_h {
                                        Some(ph) => h_i64 - ph,
                                        None => cb.zigzag()?,
                                    };
                                    prev_val_h = Some(h_i64);
                                    v
                                } else if carries(st) {
                                    prev_val_h = None;
                                    cb.zigzag()?
                                } else {
                                    prev_val_h = None;
                                    0
                                }
                            } else if carries(st) {
                                let raw_v = cb.zigzag()?;
                                if st == VALUE {
                                    let d1_unscaled = if use_d2 {
                                        let d1 = prev_d1.wrapping_add(raw_v);
                                        prev_d1 = d1;
                                        d1
                                    } else {
                                        raw_v
                                    };
                                    if let Some(s) = scale {
                                        i128::from(d1_unscaled)
                                            .checked_mul(s)
                                            .and_then(|v| i64::try_from(v).ok())
                                            .ok_or_else(|| bad("scaled key-major delta overflows i64"))?
                                    } else {
                                        d1_unscaled
                                    }
                                } else {
                                    prev_d1 = 0;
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
            RUN_KEY_MAJOR_BYTES => {
                if kind != ColumnKind::Bytes {
                    return Err(bad("uses key-major bytes layout on a non-bytes column"));
                }
                let sub = bytes.u8()?;
                let bytes_mode = match sub {
                    BYTES_KM_FBM => BytesEditMode::KmFbm,
                    BYTES_KM_VDICT => BytesEditMode::KmVdict,
                    BYTES_KM_TXOR => BytesEditMode::KmTxor,
                    BYTES_KM_SPARSE => BytesEditMode::KmSparse,
                    _ => return Err(bad("names an unknown key-major bytes codec")),
                };
                self.bytes_mode = bytes_mode;
                if bytes_mode == BytesEditMode::KmVdict {
                    let dict_len = bytes.count()?;
                    self.dict_spans.reserve(dict_len.min(bytes.remaining()));
                    let mut prev_span: (u32, u32) = (0, 0);
                    for _ in 0..dict_len {
                        let lcp = bytes.count()?;
                        let suffix = bytes.blob()?;
                        if lcp > prev_span.1 as usize {
                            return Err(bad("front-codes past previous dictionary entry"));
                        }
                        let entry_len = lcp.checked_add(suffix.len()).ok_or_else(|| bad("dictionary entry exceeds 4 GiB"))?;
                        if self.dict_blob.len().checked_add(entry_len).is_none_or(|n| n > MAX_VDICT_BYTES) {
                            return Err(bad("dictionary exceeds size limit"));
                        }
                        let start = u32::try_from(self.dict_blob.len()).map_err(|_| bad("dictionary exceeds 4 GiB"))?;
                        if lcp > 0 {
                            let ps = prev_span.0 as usize;
                            self.dict_blob.extend_from_within(ps..ps + lcp);
                        }
                        self.dict_blob.extend_from_slice(suffix);
                        let len = u32::try_from(entry_len).map_err(|_| bad("dictionary entry exceeds 4 GiB"))?;
                        prev_span = (start, len);
                        self.dict_spans.push(prev_span);
                    }
                }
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
                let mut kept: Vec<(Hour, Ordinal, u8, i64, u32, u32)> = Vec::new();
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
                        if j > 0 && delta == 0 {
                            return Err(bad("names duplicate keys in a chunk"));
                        }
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
                    if c_count > cb.remaining() {
                        return Err(bad("counts more chunk changes than its bytes can hold"));
                    }
                    let mut states_out = Vec::with_capacity(c_count);
                    let mut reasons_out = Vec::new();
                    let mut value_events = 0usize;
                    for ci in 0..c_count {
                        let st = if c_marked { (c_plane[ci / 4] >> ((ci % 4) * 2)) & 3 } else { VALUE };
                        states_out.push(st);
                        if st == VALUE {
                            value_events += 1;
                        } else if st == State::Missing as u8 {
                            reasons_out.push(cb.zigzag()?);
                        }
                    }
                    let mut hours_out = Vec::with_capacity(c_count);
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
                        }
                    }

                    let mut val_meta: Vec<(u32, u32)> = Vec::with_capacity(value_events);
                    match bytes_mode {
                        BytesEditMode::KmFbm => {
                            for _ in 0..value_events {
                                let edit_start = cb.at();
                                let _ = cb.count()?;
                                let _ = cb.count()?;
                                let _ = cb.blob()?;
                                let edit_slice = &slice[edit_start..cb.at()];
                                let dst_start = u32::try_from(self.edits.len()).map_err(|_| bad("byte edits exceed 4 GiB"))?;
                                let dst_len = u32::try_from(edit_slice.len()).map_err(|_| bad("byte edit exceeds 4 GiB"))?;
                                self.edits.extend_from_slice(edit_slice);
                                val_meta.push((dst_start, dst_len));
                            }
                        }
                        BytesEditMode::KmVdict => {
                            let dict_len = self.dict_spans.len();
                            let mut pos = 0usize;
                            for &(_, kcnt) in &key_counts {
                                let mut prev_id = 0i64;
                                for _ in 0..kcnt {
                                    if states_out[pos] == VALUE {
                                        let did = prev_id.checked_add(cb.zigzag()?).ok_or_else(|| bad("dictionary id overflow"))?;
                                        let idx = usize::try_from(did).ok().filter(|&i| i < dict_len).ok_or_else(|| bad("names a dictionary entry out of range"))?;
                                        prev_id = did;
                                        val_meta.push((idx as u32, 0));
                                    }
                                    pos += 1;
                                }
                            }
                        }
                        BytesEditMode::KmTxor => {
                            let tags = cb.raw(value_events)?;
                            let mut xor_lens = Vec::new();
                            let mut len_counts = [0usize; MAX_TXOR_LEN + 1];
                            for &t in tags {
                                match t {
                                    0 => {
                                        let ln = cb.count()?;
                                        if ln == 0 || ln > MAX_TXOR_LEN {
                                            return Err(bad("names an invalid txor length"));
                                        }
                                        xor_lens.push(ln);
                                        len_counts[ln] += 1;
                                    }
                                    1 => {}
                                    _ => return Err(bad("names an unknown txor tag")),
                                }
                            }
                            let mut plane_slices: Vec<&[u8]> = vec![&[]; MAX_TXOR_LEN + 1];
                            for (ln, &cnt) in len_counts.iter().enumerate() {
                                if cnt > 0 {
                                    let bytes_need = ln.checked_mul(cnt).ok_or_else(|| bad("txor plane overflow"))?;
                                    plane_slices[ln] = cb.raw(bytes_need)?;
                                }
                            }
                            let mut len_cursor = [0usize; MAX_TXOR_LEN + 1];
                            let mut xi = 0usize;
                            for &t in tags {
                                let dst_start = u32::try_from(self.edits.len()).map_err(|_| bad("byte edits exceed 4 GiB"))?;
                                if t == 0 {
                                    let ln = xor_lens[xi];
                                    xi += 1;
                                    let item_idx = len_cursor[ln];
                                    len_cursor[ln] = item_idx + 1;
                                    let cnt = len_counts[ln];
                                    let planes = plane_slices[ln];
                                    self.edits.push(0);
                                    for b in 0..ln {
                                        self.edits.push(planes[b * cnt + item_idx]);
                                    }
                                    let dst_len = u32::try_from(1 + ln).map_err(|_| bad("byte edit exceeds 4 GiB"))?;
                                    val_meta.push((dst_start, dst_len));
                                } else {
                                    let lit = cb.blob()?;
                                    self.edits.push(1);
                                    self.edits.extend_from_slice(lit);
                                    let dst_len = u32::try_from(1 + lit.len()).map_err(|_| bad("byte edit exceeds 4 GiB"))?;
                                    val_meta.push((dst_start, dst_len));
                                }
                            }
                        }
                        BytesEditMode::KmSparse => {
                            for _ in 0..value_events {
                                let patch_start = cb.at();
                                let tag = cb.u8()?;
                                match tag {
                                    0 => {
                                        let runs = cb.count()?;
                                        for _ in 0..runs {
                                            let _ = cb.count()?;
                                            let _ = cb.blob()?;
                                        }
                                    }
                                    1 => {
                                        let _ = cb.count()?;
                                        let _ = cb.count()?;
                                        let _ = cb.blob()?;
                                    }
                                    2 => {
                                        let ops = cb.count()?;
                                        for _ in 0..ops {
                                            let code = cb.varint()?;
                                            let len = usize::try_from(code >> 1).map_err(|_| bad("sparse copy length overflow"))?;
                                            if (code & 1) == 0 {
                                                let _ = cb.raw(len)?;
                                            } else {
                                                let _ = cb.zigzag()?;
                                            }
                                        }
                                    }
                                    _ => return Err(bad("names an unknown sparse patch tag")),
                                }
                                let patch_slice = &slice[patch_start..cb.at()];
                                let dst_start = u32::try_from(self.edits.len()).map_err(|_| bad("byte edits exceed 4 GiB"))?;
                                let dst_len = u32::try_from(patch_slice.len()).map_err(|_| bad("byte edit exceeds 4 GiB"))?;
                                self.edits.extend_from_slice(patch_slice);
                                val_meta.push((dst_start, dst_len));
                            }
                        }
                        BytesEditMode::Inline | BytesEditMode::Dict => unreachable!(),
                    }
                    cb.finish("a key-major bytes chunk")?;

                    kept.reserve(c_count);
                    let mut pos = 0usize;
                    let mut ri = 0usize;
                    let mut vi = 0usize;
                    for &(kord, kcnt) in &key_counts {
                        for _ in 0..kcnt {
                            let st = states_out[pos];
                            let (num, m0, m1) = if st == VALUE {
                                let (a, b) = val_meta[vi];
                                vi += 1;
                                (0i64, a, b)
                            } else if st == State::Missing as u8 {
                                let r = reasons_out[ri];
                                ri += 1;
                                (r, 0, 0)
                            } else {
                                (0i64, 0, 0)
                            };
                            kept.push((hours_out[pos], kord, st, num, m0, m1));
                            pos += 1;
                        }
                    }
                }
                bytes.finish("an epoch's change run")?;
                if kept.is_empty() {
                    self.planed = false;
                    return Ok(());
                }
                kept.sort_unstable_by_key(|&(h, ord, ..)| (h, ord));
                let n = kept.len();
                self.ordinals.reserve(n);
                self.planed = any_marked;
                if any_marked {
                    self.states.reserve(n);
                }
                self.numbers.reserve(n);
                let mut i = 0usize;
                while i < n {
                    let h = kept[i].0;
                    let start = i;
                    while i < n && kept[i].0 == h {
                        let (_, ord, st, num, m0, m1) = kept[i];
                        self.ordinals.push(ord);
                        if any_marked {
                            self.states.push(st);
                        }
                        if carries(st) {
                            self.numbers.push(num);
                        }
                        if st == VALUE {
                            if bytes_mode == BytesEditMode::KmVdict {
                                self.dict_ids.push(m0);
                            } else {
                                self.km_spans.push((m0, m1));
                            }
                        }
                        i += 1;
                    }
                    self.groups.push((h, i - start));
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
    match run.bytes_mode {
        BytesEditMode::Inline => {
            if run.edits_at == run.edits.len() {
                return Ok(());
            }
            Err(Refused::damaged(what, format!("has {} bytes after its end", run.edits.len().saturating_sub(run.edits_at))))
        }
        BytesEditMode::Dict | BytesEditMode::KmVdict => {
            if run.dict_at == run.dict_ids.len() {
                return Ok(());
            }
            Err(Refused::damaged(what, "has unread byte edits after its end"))
        }
        BytesEditMode::KmFbm | BytesEditMode::KmTxor | BytesEditMode::KmSparse => {
            if run.km_at == run.km_spans.len() {
                return Ok(());
            }
            Err(Refused::damaged(what, "has unread byte edits after its end"))
        }
    }
}

fn apply_sparse_patch(prev: &[u8], raw_patch: &[u8], out: &mut Vec<u8>) -> Result<(), Refused> {
    let bad = |detail: &'static str| Refused::damaged("a sparse byte patch", detail);
    let mut patch = Bytes::new(raw_patch);
    let tag = patch.u8()?;
    out.clear();
    match tag {
        0 => {
            out.extend_from_slice(prev);
            let runs = patch.count()?;
            let mut pos = 0usize;
            for _ in 0..runs {
                let skip = patch.count()?;
                pos = pos.checked_add(skip).ok_or_else(|| bad("skips past end of value"))?;
                let data = patch.blob()?;
                let end = pos.checked_add(data.len()).ok_or_else(|| bad("writes past end of value"))?;
                if end > out.len() {
                    return Err(bad("writes past end of value"));
                }
                out[pos..end].copy_from_slice(data);
                pos = end;
            }
        }
        1 => {
            let keep_front = patch.count()?;
            let keep_back = patch.count()?;
            let middle = patch.blob()?;
            if keep_front.checked_add(keep_back).is_none_or(|sum| sum > prev.len()) {
                return Err(bad("keeps more of a value than it held"));
            }
            out.extend_from_slice(&prev[..keep_front]);
            out.extend_from_slice(middle);
            out.extend_from_slice(&prev[prev.len() - keep_back..]);
        }
        2 => {
            let ops = patch.count()?;
            let mut prev_pos = 0i64;
            for _ in 0..ops {
                let code = patch.varint()?;
                let len = usize::try_from(code >> 1).map_err(|_| bad("op length overflow"))?;
                if out.len().checked_add(len).is_none_or(|n| n > MAX_VDICT_BYTES) {
                    return Err(bad("patch output exceeds size limit"));
                }
                if (code & 1) == 0 {
                    out.extend_from_slice(patch.raw(len)?);
                } else {
                    let delta = patch.zigzag()?;
                    if delta < 0 {
                        return Err(bad("rewinds prior copy cursor"));
                    }
                    let src_i64 = prev_pos.checked_add(delta).ok_or_else(|| bad("copy offset overflow"))?;
                    let src = usize::try_from(src_i64).map_err(|_| bad("copy offset negative"))?;
                    let end = src.checked_add(len).ok_or_else(|| bad("copy range overflow"))?;
                    if end > prev.len() {
                        return Err(bad("copies past end of prior value"));
                    }
                    out.extend_from_slice(&prev[src..end]);
                    prev_pos = i64::try_from(end).map_err(|_| bad("copy end overflow"))?;
                }
            }
        }
        _ => return Err(bad("names an unknown patch tag")),
    }
    patch.finish("a sparse byte patch")
}

fn apply_txor_patch(prev: &[u8], raw_patch: &[u8], out: &mut Vec<u8>) -> Result<(), Refused> {
    let bad = |detail: &'static str| Refused::damaged("a txor byte patch", detail);
    let (&tag, rest) = raw_patch.split_first().ok_or_else(|| bad("is empty"))?;
    out.clear();
    match tag {
        0 => {
            if rest.len() != prev.len() {
                return Err(bad("xor length differs from prior value"));
            }
            out.reserve(rest.len());
            for (&a, &b) in prev.iter().zip(rest) {
                out.push(a ^ b);
            }
            Ok(())
        }
        1 => {
            out.extend_from_slice(rest);
            Ok(())
        }
        _ => Err(bad("names an unknown txor tag")),
    }
}

fn apply_bytes_value(
    mode: BytesEditMode,
    run: &mut Run,
    prev: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), Refused> {
    let bad = |detail: &'static str| Refused::damaged("an epoch's change run", detail);
    match mode {
        BytesEditMode::Inline => {
            let mut edits = Bytes::new(&run.edits[run.edits_at..]);
            let keep_front = edits.count()?;
            let keep_back = edits.count()?;
            let middle = edits.blob()?;
            let consumed = edits.at();
            if keep_front.checked_add(keep_back).is_none_or(|sum| sum > prev.len()) {
                return Err(bad("keeps more of a value than it held"));
            }
            out.clear();
            out.extend_from_slice(&prev[..keep_front]);
            out.extend_from_slice(middle);
            out.extend_from_slice(&prev[prev.len() - keep_back..]);
            run.edits_at += consumed;
            Ok(())
        }
        BytesEditMode::Dict => {
            let di = run.dict_at;
            if di >= run.dict_ids.len() {
                return Err(bad("lacks a byte edit"));
            }
            run.dict_at += 1;
            let keep_front = usize::try_from(run.dict_fronts[di]).map_err(|_| bad("keeps more of a value than it held"))?;
            let keep_back = usize::try_from(run.dict_backs[di]).map_err(|_| bad("keeps more of a value than it held"))?;
            let (ds, dl) = run.dict_spans[run.dict_ids[di] as usize];
            let middle = &run.dict_blob[ds as usize..(ds + dl) as usize];
            if keep_front.checked_add(keep_back).is_none_or(|sum| sum > prev.len()) {
                return Err(bad("keeps more of a value than it held"));
            }
            out.clear();
            out.extend_from_slice(&prev[..keep_front]);
            out.extend_from_slice(middle);
            out.extend_from_slice(&prev[prev.len() - keep_back..]);
            Ok(())
        }
        BytesEditMode::KmFbm => {
            let ki = run.km_at;
            if ki >= run.km_spans.len() {
                return Err(bad("lacks a byte edit"));
            }
            run.km_at += 1;
            let (es, el) = run.km_spans[ki];
            let mut sub = Bytes::new(&run.edits[es as usize..(es + el) as usize]);
            let keep_front = sub.count()?;
            let keep_back = sub.count()?;
            let middle = sub.blob()?;
            sub.finish("a key-major byte edit")?;
            if keep_front.checked_add(keep_back).is_none_or(|sum| sum > prev.len()) {
                return Err(bad("keeps more of a value than it held"));
            }
            out.clear();
            out.extend_from_slice(&prev[..keep_front]);
            out.extend_from_slice(middle);
            out.extend_from_slice(&prev[prev.len() - keep_back..]);
            Ok(())
        }
        BytesEditMode::KmVdict => {
            let di = run.dict_at;
            if di >= run.dict_ids.len() {
                return Err(bad("lacks a byte edit"));
            }
            run.dict_at += 1;
            let (ds, dl) = run.dict_spans[run.dict_ids[di] as usize];
            out.clear();
            out.extend_from_slice(&run.dict_blob[ds as usize..(ds + dl) as usize]);
            Ok(())
        }
        BytesEditMode::KmTxor => {
            let ki = run.km_at;
            if ki >= run.km_spans.len() {
                return Err(bad("lacks a byte edit"));
            }
            run.km_at += 1;
            let (es, el) = run.km_spans[ki];
            apply_txor_patch(prev, &run.edits[es as usize..(es + el) as usize], out)
        }
        BytesEditMode::KmSparse => {
            let ki = run.km_at;
            if ki >= run.km_spans.len() {
                return Err(bad("lacks a byte edit"));
            }
            run.km_at += 1;
            let (es, el) = run.km_spans[ki];
            apply_sparse_patch(prev, &run.edits[es as usize..(es + el) as usize], out)
        }
    }
}

fn skip_bytes_value(mode: BytesEditMode, run: &mut Run) -> Result<(), Refused> {
    let bad = |detail: &'static str| Refused::damaged("an epoch's change run", detail);
    match mode {
        BytesEditMode::Inline => {
            let mut edits = Bytes::new(&run.edits[run.edits_at..]);
            let _ = edits.count()?;
            let _ = edits.count()?;
            let _ = edits.blob()?;
            run.edits_at += edits.at();
            Ok(())
        }
        BytesEditMode::Dict | BytesEditMode::KmVdict => {
            if run.dict_at >= run.dict_ids.len() {
                return Err(bad("lacks a byte edit"));
            }
            run.dict_at += 1;
            Ok(())
        }
        BytesEditMode::KmFbm | BytesEditMode::KmTxor | BytesEditMode::KmSparse => {
            if run.km_at >= run.km_spans.len() {
                return Err(bad("lacks a byte edit"));
            }
            run.km_at += 1;
            Ok(())
        }
    }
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
                for gi in run.group..end {
                let (hour, count) = run.groups[gi];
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
            let mode = run.bytes_mode;
            let mut offset = 0usize;
            for gi in run.group..end {
                let (hour, count) = run.groups[gi];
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
                            skip_bytes_value(mode, run)?;
                        }
                        continue;
                    }
                    if sink_prior {
                        let ordinal = key as Ordinal;
                        let cell = match State::from_bits(state) {
                            State::Value => {
                                let prev = sink.prior_bytes(ordinal).unwrap_or(&[]);
                                apply_bytes_value(mode, run, prev, bytes_buf)?;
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
                        let prev = &prior.heap[old_start as usize..(old_start + old_len) as usize];
                        apply_bytes_value(mode, run, prev, bytes_buf)?;
                        let begin = prior.heap.len();
                        prior.heap.extend_from_slice(bytes_buf);
                        prior.spans.push((begin as u32, bytes_buf.len() as u32));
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

pub(crate) fn decode_snapshot_into<S: EpochSink + ?Sized>(
    kind: ColumnKind,
    snapshot_raw: &[u8],
    keys: usize,
    filter: Option<&ChunkRange>,
    sink: &mut S,
) -> Result<Option<Prior>, Refused> {
    let mut prior = Prior { kind, ..Prior::new() };
    let mut snapshot = Bytes::new(snapshot_raw);
    prior.decode_snapshot_chunks(&mut snapshot, keys, filter)?;
    snapshot.finish("an epoch's snapshot")?;
    if sink.provides_prior() {
        prior.emit_snapshot_owned(keys, sink)?;
        Ok(None)
    } else {
        prior.emit_snapshot(keys, sink)?;
        Ok(Some(prior))
    }
}

pub(crate) fn prior_number_from<S: EpochSink + ?Sized>(prior: Option<&Prior>, sink: &S, ord: Ordinal) -> Option<i64> {
    match prior {
        Some(p) => {
            let at = ord as usize;
            (at < p.states.len() && p.states[at] == VALUE).then(|| p.numbers[at])
        }
        None => sink.prior_number(ord),
    }
}

pub(crate) fn update_prior_numbers(prior: &mut Option<Prior>, ordinals: &[Ordinal], states: &[u8], values: &[i64]) {
    let Some(p) = prior.as_mut() else { return };
    for ((&ord, &st), &val) in ordinals.iter().zip(states).zip(values) {
        let at = ord as usize;
        if at >= p.numbers.len() {
            p.numbers.resize(at + 1, 0);
            p.states.resize(at + 1, ABSENT);
        }
        p.states[at] = st;
        p.numbers[at] = val;
    }
}

fn prior_bytes_from<'a, S: EpochSink + ?Sized>(prior: Option<&'a Prior>, sink: &'a S, ord: Ordinal) -> &'a [u8] {
    match prior {
        Some(p) => {
            let at = ord as usize;
            if at < p.states.len() && p.states[at] == VALUE {
                let (s, l) = p.spans.get(p.numbers[at] as usize).copied().unwrap_or((0, 0));
                &p.heap[s as usize..(s + l) as usize]
            } else {
                &[]
            }
        }
        None => sink.prior_bytes(ord).unwrap_or(&[]),
    }
}

fn update_prior_bytes(prior: &mut Option<Prior>, ord: Ordinal, st: u8, num: i64, bytes: Option<&[u8]>) {
    let Some(p) = prior.as_mut() else { return };
    let at = ord as usize;
    if at >= p.numbers.len() {
        p.numbers.resize(at + 1, 0);
        p.states.resize(at + 1, ABSENT);
    }
    if p.states[at] == VALUE {
        let (_, old_len) = p.spans.get(p.numbers[at] as usize).copied().unwrap_or((0, 0));
        p.dead = p.dead.saturating_add(old_len as usize);
    }
    if let Some(data) = bytes {
        let begin = p.heap.len() as u32;
        p.heap.extend_from_slice(data);
        p.spans.push((begin, data.len() as u32));
        p.numbers[at] = (p.spans.len() - 1) as i64;
        p.states[at] = VALUE;
    } else {
        p.numbers[at] = num;
        p.states[at] = st;
    }
    if p.dead >= 64 * 1024 && p.dead.saturating_mul(2) > p.heap.len() {
        p.compact();
    }
}

#[derive(Default)]
struct SeekScratch {
    key_counts: Vec<(Ordinal, usize)>,
    states_out: Vec<u8>,
    reasons_out: Vec<i64>,
    dict_blob: Vec<u8>,
    dict_spans: Vec<(u32, u32)>,
    cur_buf: Vec<u8>,
    next_buf: Vec<u8>,
    xor_lens: Vec<usize>,
}

thread_local! {
    static SEEK_SCRATCH: std::cell::Cell<SeekScratch> = std::cell::Cell::new(SeekScratch::default());
}

fn skip_fbm_edit(cb: &mut Bytes<'_>) -> Result<(), Refused> {
    let _ = cb.count()?;
    let _ = cb.count()?;
    let _ = cb.blob()?;
    Ok(())
}

fn apply_sparse_patch_in_place(
    cb: &mut Bytes<'_>,
    cur: &mut Vec<u8>,
    scratch: &mut Vec<u8>,
    bad: impl Fn(&'static str) -> Refused,
) -> Result<(), Refused> {
    let tag = cb.u8()?;
    match tag {
        0 => {
            let runs = cb.count()?;
            let mut pos = 0usize;
            for _ in 0..runs {
                let skip = cb.count()?;
                pos = pos.checked_add(skip).ok_or_else(|| bad("skips past end of value"))?;
                let data = cb.blob()?;
                let end = pos.checked_add(data.len()).ok_or_else(|| bad("writes past end of value"))?;
                if end > cur.len() {
                    return Err(bad("writes past end of value"));
                }
                cur[pos..end].copy_from_slice(data);
                pos = end;
            }
        }
        1 => {
            let keep_front = cb.count()?;
            let keep_back = cb.count()?;
            let middle = cb.blob()?;
            let old_len = cur.len();
            if keep_front.checked_add(keep_back).is_none_or(|sum| sum > old_len) {
                return Err(bad("keeps more of a value than it held"));
            }
            if keep_front == 0 && keep_back == 0 {
                cur.clear();
                cur.extend_from_slice(middle);
            } else if keep_front + middle.len() + keep_back == old_len {
                cur[keep_front..keep_front + middle.len()].copy_from_slice(middle);
            } else {
                scratch.clear();
                scratch.extend_from_slice(&cur[..keep_front]);
                scratch.extend_from_slice(middle);
                scratch.extend_from_slice(&cur[old_len - keep_back..]);
                std::mem::swap(cur, scratch);
            }
        }
        2 => {
            scratch.clear();
            let ops = cb.count()?;
            let mut prev_pos = 0i64;
            for _ in 0..ops {
                let code = cb.varint()?;
                let len = usize::try_from(code >> 1).map_err(|_| bad("op length overflow"))?;
                if scratch.len().checked_add(len).is_none_or(|n| n > MAX_VDICT_BYTES) {
                    return Err(bad("patch output exceeds size limit"));
                }
                if (code & 1) == 0 {
                    scratch.extend_from_slice(cb.raw(len)?);
                } else {
                    let delta = cb.zigzag()?;
                    if delta < 0 {
                        return Err(bad("rewinds prior copy cursor"));
                    }
                    let src_i64 = prev_pos.checked_add(delta).ok_or_else(|| bad("copy offset overflow"))?;
                    let src = usize::try_from(src_i64).map_err(|_| bad("copy offset negative"))?;
                    let end = src.checked_add(len).ok_or_else(|| bad("copy range overflow"))?;
                    if end > cur.len() {
                        return Err(bad("copies past end of prior value"));
                    }
                    scratch.extend_from_slice(&cur[src..end]);
                    prev_pos = i64::try_from(end).map_err(|_| bad("copy cursor overflow"))?;
                }
            }
            std::mem::swap(cur, scratch);
        }
        _ => return Err(bad("names an unknown sparse patch tag")),
    }
    Ok(())
}

fn skip_sparse_patch(cb: &mut Bytes<'_>, bad: impl Fn(&'static str) -> Refused) -> Result<(), Refused> {
    let tag = cb.u8()?;
    match tag {
        0 => {
            let runs = cb.count()?;
            for _ in 0..runs {
                let _ = cb.count()?;
                let _ = cb.blob()?;
            }
        }
        1 => {
            let _ = cb.count()?;
            let _ = cb.count()?;
            let _ = cb.blob()?;
        }
        2 => {
            let ops = cb.count()?;
            for _ in 0..ops {
                let code = cb.varint()?;
                let len = usize::try_from(code >> 1).map_err(|_| bad("sparse copy length overflow"))?;
                if (code & 1) == 0 {
                    let _ = cb.raw(len)?;
                } else {
                    let _ = cb.zigzag()?;
                }
            }
        }
        _ => return Err(bad("names an unknown sparse patch tag")),
    }
    Ok(())
}

fn seek_run_into<S: EpochSink + Sync + ?Sized>(
    raw: &[u8],
    kind: ColumnKind,
    head: PartHead,
    filter: Option<&ChunkRange>,
    upto: Hour,
    prior: &mut Option<Prior>,
    sink: &mut S,
) -> Result<(), Refused> {
    let bad = |detail: &'static str| Refused::damaged("an epoch's change run", detail);
    if head.count == 0 || upto <= head.after {
        return Ok(());
    }
    let mut bytes = Bytes::new(&raw[head.start..]);
    let mode = bytes.u8()?;
    match mode {
        RUN_HOUR_MAJOR => {
            let mut run = Run::default();
            run.parse(raw, kind, head, filter)?;
            let ord_range = filter.map(|r| (r.start as usize * CHUNK, r.end.saturating_mul(CHUNK as u32) as usize));
            let mut scratch = CURSOR_SCRATCH.take();
            let mut local_prior = prior.take().unwrap_or_else(|| Prior { kind, ..Prior::new() });
            let mut decoded = 0u64;
            let mut result = Ok(());
            while run.groups.get(run.group).is_some_and(|&(hour, _)| hour <= upto) {
                result = decode_group(0, &mut run, &mut local_prior, &mut scratch, &mut decoded, upto, ord_range, sink);
                if result.is_err() {
                    break;
                }
            }
            CURSOR_SCRATCH.set(scratch);
            if !sink.provides_prior() {
                *prior = Some(local_prior);
            }
            result
        }
        RUN_KEY_MAJOR_D1 | RUN_KEY_MAJOR_D2 | RUN_KEY_MAJOR_HOUR_DELTA | RUN_KEY_MAJOR_D1_SCALED | RUN_KEY_MAJOR_D2_SCALED => {
            if kind != ColumnKind::Number {
                return Err(bad("uses key-major layout on a non-number column"));
            }
            let use_d2 = mode == RUN_KEY_MAJOR_D2 || mode == RUN_KEY_MAJOR_D2_SCALED;
            let use_hour_delta = mode == RUN_KEY_MAJOR_HOUR_DELTA;
            let scale = if mode == RUN_KEY_MAJOR_D1_SCALED || mode == RUN_KEY_MAJOR_D2_SCALED {
                let s = bytes.varint()?;
                if s <= 1 {
                    return Err(bad("holds an invalid key-major value scale"));
                }
                Some(i128::from(s))
            } else {
                None
            };
            let num_chunks = bytes.count()?;
            let mut meta = Vec::with_capacity(num_chunks.min(bytes.remaining()));
            let mut total = 0usize;
            for _ in 0..num_chunks {
                let c_count = bytes.count()?;
                let c_len = bytes.count()?;
                total = total.checked_add(c_count).ok_or_else(|| bad("overflows change count"))?;
                meta.push((c_count, c_len));
            }
            if total != head.count {
                return Err(bad("holds another number of changes than its entry"));
            }
            let mut chunks_to_decode: Vec<(usize, usize, &[u8])> = Vec::with_capacity(num_chunks);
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
                chunks_to_decode.push((chunk_idx, c_count, slice));
            }
            type ParChunkOut = (Vec<Ordinal>, Vec<u8>, Vec<i64>, Vec<bool>);
            let decode_chunk = |chunk_idx: usize, c_count: usize, slice: &[u8]| -> Result<ParChunkOut, Refused> {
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
                let c_plane = if c_marked { cb.raw(plane_bytes(c_count))? } else { &[] };
                if !c_marked && !use_hour_delta {
                    let after_i64 = i64::from(head.after);
                    let through_i64 = i64::from(head.through);
                    let upto_i64 = i64::from(upto);
                    let mut apply_counts = Vec::with_capacity(key_counts.len());
                    let mut last_applied_key = 0usize;
                    let mut any_applied = false;
                    for (ki, &(_, kcnt)) in key_counts.iter().enumerate() {
                        let apply_cnt = cb.count_hours_le(
                            kcnt,
                            after_i64,
                            through_i64,
                            upto_i64,
                            "an epoch",
                            "holds a change outside its part or out of hour order",
                        )? as usize;
                        if apply_cnt > 0 {
                            any_applied = true;
                            last_applied_key = ki;
                        }
                        apply_counts.push(apply_cnt);
                    }
                    if !any_applied {
                        return Ok((Vec::new(), Vec::new(), Vec::new(), Vec::new()));
                    }
                    let mut out_ords = Vec::with_capacity(last_applied_key + 1);
                    let mut out_states = Vec::with_capacity(last_applied_key + 1);
                    let mut out_vals = Vec::with_capacity(last_applied_key + 1);
                    let mut out_is_delta = Vec::with_capacity(last_applied_key + 1);
                    if !use_d2 && scale.is_none() {
                        for (&(kord, kcnt), &apply_cnt) in key_counts[..=last_applied_key].iter().zip(&apply_counts[..=last_applied_key]) {
                            if apply_cnt > 0 {
                                let cur_val = cb.sum_zigzags(apply_cnt)?;
                                if kcnt > apply_cnt {
                                    cb.skip_varints(kcnt - apply_cnt)?;
                                }
                                out_ords.push(kord);
                                out_states.push(VALUE);
                                out_vals.push(cur_val);
                                out_is_delta.push(true);
                            } else {
                                cb.skip_varints(kcnt)?;
                            }
                        }
                    } else if use_d2 && scale.is_none() {
                        for (&(kord, kcnt), &apply_cnt) in key_counts[..=last_applied_key].iter().zip(&apply_counts[..=last_applied_key]) {
                            if apply_cnt > 0 {
                                let cur_val = cb.sum_d2_zigzags(apply_cnt)?;
                                if kcnt > apply_cnt {
                                    cb.skip_varints(kcnt - apply_cnt)?;
                                }
                                out_ords.push(kord);
                                out_states.push(VALUE);
                                out_vals.push(cur_val);
                                out_is_delta.push(true);
                            } else {
                                cb.skip_varints(kcnt)?;
                            }
                        }
                    } else if let Some(s) = scale {
                        for (&(kord, kcnt), &apply_cnt) in key_counts[..=last_applied_key].iter().zip(&apply_counts[..=last_applied_key]) {
                            if apply_cnt > 0 {
                                let cur_val = if use_d2 {
                                    cb.sum_d2_zigzags_scaled(apply_cnt, s, "an epoch's change run", "scaled key-major delta overflows i64")?
                                } else {
                                    cb.sum_zigzags_scaled(apply_cnt, s, "an epoch's change run", "scaled key-major delta overflows i64")?
                                };
                                if kcnt > apply_cnt {
                                    cb.skip_varints(kcnt - apply_cnt)?;
                                }
                                out_ords.push(kord);
                                out_states.push(VALUE);
                                out_vals.push(cur_val);
                                out_is_delta.push(true);
                            } else {
                                cb.skip_varints(kcnt)?;
                            }
                        }
                    }
                    return Ok((out_ords, out_states, out_vals, out_is_delta));
                }
                if c_marked && !use_hour_delta {
                    let after_i64 = i64::from(head.after);
                    let through_i64 = i64::from(head.through);
                    let upto_i64 = i64::from(upto);
                    let mut apply_counts = Vec::with_capacity(key_counts.len());
                    let mut last_applied_key = 0usize;
                    let mut any_applied = false;
                    for (ki, &(_, kcnt)) in key_counts.iter().enumerate() {
                        let apply_cnt = cb.count_hours_le(
                            kcnt,
                            after_i64,
                            through_i64,
                            upto_i64,
                            "an epoch",
                            "holds a change outside its part or out of hour order",
                        )? as usize;
                        if apply_cnt > 0 {
                            any_applied = true;
                            last_applied_key = ki;
                        }
                        apply_counts.push(apply_cnt);
                    }
                    if !any_applied {
                        return Ok((Vec::new(), Vec::new(), Vec::new(), Vec::new()));
                    }
                    let mut out_ords = Vec::with_capacity(last_applied_key + 1);
                    let mut out_states = Vec::with_capacity(last_applied_key + 1);
                    let mut out_vals = Vec::with_capacity(last_applied_key + 1);
                    let mut out_is_delta = Vec::with_capacity(last_applied_key + 1);
                    let mut pos = 0usize;
                    for (&(kord, kcnt), &apply_cnt) in key_counts[..=last_applied_key].iter().zip(&apply_counts[..=last_applied_key]) {
                        if apply_cnt == 0 {
                            let to_skip = plane_count_carries(c_plane, pos, kcnt);
                            if to_skip > 0 {
                                cb.skip_varints(to_skip)?;
                            }
                            pos += kcnt;
                            continue;
                        }
                        if plane_all_zero(c_plane, pos, apply_cnt) {
                            let cur_val = match (use_d2, scale) {
                                (false, None) => cb.sum_zigzags(apply_cnt)?,
                                (true, None) => cb.sum_d2_zigzags(apply_cnt)?,
                                (false, Some(s)) => cb.sum_zigzags_scaled(apply_cnt, s, "an epoch's change run", "scaled key-major delta overflows i64")?,
                                (true, Some(s)) => cb.sum_d2_zigzags_scaled(apply_cnt, s, "an epoch's change run", "scaled key-major delta overflows i64")?,
                            };
                            if kcnt > apply_cnt {
                                let to_skip = plane_count_carries(c_plane, pos + apply_cnt, kcnt - apply_cnt);
                                if to_skip > 0 {
                                    cb.skip_varints(to_skip)?;
                                }
                            }
                            out_ords.push(kord);
                            out_states.push(VALUE);
                            out_vals.push(cur_val);
                            out_is_delta.push(true);
                            pos += kcnt;
                            continue;
                        }
                        let mut cur_st = VALUE;
                        let mut cur_val = 0i64;
                        let mut is_delta = true;
                        let mut prev_d1 = 0i64;
                        for j in 0..apply_cnt {
                            let st = (c_plane[(pos + j) / 4] >> (((pos + j) % 4) * 2)) & 3;
                            let val = if carries(st) {
                                let raw_v = cb.zigzag()?;
                                if st == VALUE {
                                    let d1_unscaled = if use_d2 {
                                        let d1 = prev_d1.wrapping_add(raw_v);
                                        prev_d1 = d1;
                                        d1
                                    } else {
                                        raw_v
                                    };
                                    if let Some(s) = scale {
                                        i128::from(d1_unscaled)
                                            .checked_mul(s)
                                            .and_then(|v| i64::try_from(v).ok())
                                            .ok_or_else(|| bad("scaled key-major delta overflows i64"))?
                                    } else {
                                        d1_unscaled
                                    }
                                } else {
                                    prev_d1 = 0;
                                    raw_v
                                }
                            } else {
                                prev_d1 = 0;
                                0
                            };
                            if st == VALUE && cur_st == VALUE {
                                cur_val = cur_val.wrapping_add(val);
                            } else {
                                cur_val = val;
                                cur_st = st;
                                is_delta = false;
                            }
                        }
                        if kcnt > apply_cnt {
                            let to_skip = plane_count_carries(c_plane, pos + apply_cnt, kcnt - apply_cnt);
                            if to_skip > 0 {
                                cb.skip_varints(to_skip)?;
                            }
                        }
                        out_ords.push(kord);
                        out_states.push(cur_st);
                        out_vals.push(cur_val);
                        out_is_delta.push(is_delta);
                        pos += kcnt;
                    }
                    return Ok((out_ords, out_states, out_vals, out_is_delta));
                }
                if !c_marked && use_hour_delta {
                    let mut spans: Vec<Option<i64>> = Vec::with_capacity(key_counts.len());
                    let mut last_applied_key = 0usize;
                    let mut any_applied = false;
                    for (ki, &(_, kcnt)) in key_counts.iter().enumerate() {
                        let mut prev_h = i64::from(head.after);
                        let mut prev_hd = 1i64;
                        let mut first_h = 0i64;
                        let mut last_h: Option<i64> = None;
                        for j in 0..kcnt {
                            let hdd = cb.zigzag()?;
                            let hd = prev_hd.checked_add(hdd).ok_or_else(|| bad("names an hour out of range"))?;
                            let h_i64 = prev_h.checked_add(hd).ok_or_else(|| bad("names an hour out of range"))?;
                            let h = Hour::try_from(h_i64).map_err(|_| bad("names an hour out of range"))?;
                            if h <= head.after || h > head.through || h_i64 <= prev_h {
                                return Err(bad("holds a change outside its part or out of hour order"));
                            }
                            prev_h = h_i64;
                            prev_hd = hd;
                            if j == 0 {
                                first_h = h_i64;
                            }
                            if h <= upto {
                                last_h = Some(h_i64);
                            }
                        }
                        if let Some(lh) = last_h {
                            any_applied = true;
                            last_applied_key = ki;
                            spans.push(Some(lh - first_h));
                        } else {
                            spans.push(None);
                        }
                    }
                    if !any_applied {
                        return Ok((Vec::new(), Vec::new(), Vec::new(), Vec::new()));
                    }
                    let mut out_ords = Vec::with_capacity(last_applied_key + 1);
                    let mut out_states = Vec::with_capacity(last_applied_key + 1);
                    let mut out_vals = Vec::with_capacity(last_applied_key + 1);
                    let mut out_is_delta = Vec::with_capacity(last_applied_key + 1);
                    for (&(kord, _), &span) in key_counts[..=last_applied_key].iter().zip(&spans[..=last_applied_key]) {
                        if let Some(dh) = span {
                            let v0 = cb.zigzag()?;
                            out_ords.push(kord);
                            out_states.push(VALUE);
                            out_vals.push(v0.wrapping_add(dh));
                            out_is_delta.push(true);
                        } else {
                            cb.skip_varint()?;
                        }
                    }
                    return Ok((out_ords, out_states, out_vals, out_is_delta));
                }
                let mut hours_out = Vec::with_capacity(c_count.min(cb.remaining()));
                let mut states_out = Vec::with_capacity(c_count.min(cb.remaining()));
                let mut ci = 0usize;
                let mut last_applied_key = 0usize;
                let mut any_applied = false;
                for (ki, &(_, kcnt)) in key_counts.iter().enumerate() {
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
                        if h <= upto {
                            any_applied = true;
                            last_applied_key = ki;
                        }
                        let st = if c_marked { (c_plane[ci / 4] >> ((ci % 4) * 2)) & 3 } else { VALUE };
                        states_out.push(st);
                        ci += 1;
                    }
                }
                if !any_applied {
                    return Ok((Vec::new(), Vec::new(), Vec::new(), Vec::new()));
                }
                let mut out_ords = Vec::with_capacity(last_applied_key + 1);
                let mut out_states = Vec::with_capacity(last_applied_key + 1);
                let mut out_vals = Vec::with_capacity(last_applied_key + 1);
                let mut out_is_delta = Vec::with_capacity(last_applied_key + 1);
                let mut pos = 0usize;
                for &(kord, kcnt) in &key_counts[..=last_applied_key] {
                    let key_hours = &hours_out[pos..pos + kcnt];
                    let apply_cnt = key_hours.partition_point(|&h| h <= upto);
                    let mut cur_st = VALUE;
                    let mut cur_val = 0i64;
                    let mut is_delta = true;
                    let mut prev_d1 = 0i64;
                    let mut prev_val_h: Option<i64> = None;
                    for j in 0..kcnt {
                        let st = states_out[pos + j];
                        if j < apply_cnt {
                            let val = if use_hour_delta {
                                if st == VALUE {
                                    let h_i64 = i64::from(key_hours[j]);
                                    let v = match prev_val_h {
                                        Some(ph) => h_i64 - ph,
                                        None => cb.zigzag()?,
                                    };
                                    prev_val_h = Some(h_i64);
                                    v
                                } else if carries(st) {
                                    prev_val_h = None;
                                    cb.zigzag()?
                                } else {
                                    prev_val_h = None;
                                    0
                                }
                            } else if carries(st) {
                                let raw_v = cb.zigzag()?;
                                if st == VALUE {
                                    let d1_unscaled = if use_d2 {
                                        let d1 = prev_d1.wrapping_add(raw_v);
                                        prev_d1 = d1;
                                        d1
                                    } else {
                                        raw_v
                                    };
                                    if let Some(s) = scale {
                                        i128::from(d1_unscaled)
                                            .checked_mul(s)
                                            .and_then(|v| i64::try_from(v).ok())
                                            .ok_or_else(|| bad("scaled key-major delta overflows i64"))?
                                    } else {
                                        d1_unscaled
                                    }
                                } else {
                                    prev_d1 = 0;
                                    raw_v
                                }
                            } else {
                                prev_d1 = 0;
                                0
                            };
                            if st == VALUE && cur_st == VALUE {
                                cur_val = cur_val.wrapping_add(val);
                            } else {
                                cur_val = val;
                                cur_st = st;
                                is_delta = false;
                            }
                        } else if use_hour_delta {
                            if st == VALUE {
                                if prev_val_h.is_none() {
                                    cb.skip_varint()?;
                                }
                                prev_val_h = Some(i64::from(key_hours[j]));
                            } else if carries(st) {
                                prev_val_h = None;
                                cb.skip_varint()?;
                            } else {
                                prev_val_h = None;
                            }
                        } else if carries(st) {
                            cb.skip_varint()?;
                        }
                    }
                    if apply_cnt > 0 {
                        out_ords.push(kord);
                        out_states.push(cur_st);
                        out_vals.push(cur_val);
                        out_is_delta.push(is_delta);
                    }
                    pos += kcnt;
                }
                Ok((out_ords, out_states, out_vals, out_is_delta))
            };
            let results: Result<Vec<ParChunkOut>, Refused> = if chunks_to_decode.len() >= 2 && head.count >= 8_192 && crate::allow_inner_par(head.count, 200_000) {
                use rayon::prelude::*;
                chunks_to_decode
                    .par_iter()
                    .map(|&(chunk_idx, c_count, slice)| decode_chunk(chunk_idx, c_count, slice))
                    .collect()
            } else {
                chunks_to_decode
                    .iter()
                    .map(|&(chunk_idx, c_count, slice)| decode_chunk(chunk_idx, c_count, slice))
                    .collect()
            };
            for (ords, states, mut vals, is_delta) in results? {
                if ords.is_empty() {
                    continue;
                }
                for i in 0..ords.len() {
                    if is_delta[i]
                        && let Some(p) = prior_number_from(prior.as_ref(), sink, ords[i])
                    {
                        vals[i] = p.wrapping_add(vals[i]);
                    }
                }
                update_prior_numbers(prior, &ords, &states, &vals);
                sink.numbers(upto, &ords, &states, &vals)?;
            }
            Ok(())
        }
        RUN_KEY_MAJOR_BYTES => {
            if kind != ColumnKind::Bytes {
                return Err(bad("uses key-major bytes layout on a non-bytes column"));
            }
            let sub = bytes.u8()?;
            let bytes_mode = match sub {
                BYTES_KM_FBM => BytesEditMode::KmFbm,
                BYTES_KM_VDICT => BytesEditMode::KmVdict,
                BYTES_KM_TXOR => BytesEditMode::KmTxor,
                BYTES_KM_SPARSE => BytesEditMode::KmSparse,
                _ => return Err(bad("names an unknown key-major bytes codec")),
            };
            let mut sc = SEEK_SCRATCH.take();
            let result = (|| -> Result<(), Refused> {
                sc.dict_blob.clear();
                sc.dict_spans.clear();
                if bytes_mode == BytesEditMode::KmVdict {
                    let dict_len = bytes.count()?;
                    sc.dict_spans.reserve(dict_len.min(bytes.remaining()));
                    let mut prev_span: (u32, u32) = (0, 0);
                    for _ in 0..dict_len {
                        let lcp = bytes.count()?;
                        let suffix = bytes.blob()?;
                        if lcp > prev_span.1 as usize {
                            return Err(bad("front-codes past previous dictionary entry"));
                        }
                        let entry_len = lcp.checked_add(suffix.len()).ok_or_else(|| bad("dictionary entry exceeds 4 GiB"))?;
                        if sc.dict_blob.len().checked_add(entry_len).is_none_or(|n| n > MAX_VDICT_BYTES) {
                            return Err(bad("dictionary exceeds size limit"));
                        }
                        let start = u32::try_from(sc.dict_blob.len()).map_err(|_| bad("dictionary exceeds 4 GiB"))?;
                        if lcp > 0 {
                            let ps = prev_span.0 as usize;
                            sc.dict_blob.extend_from_within(ps..ps + lcp);
                        }
                        sc.dict_blob.extend_from_slice(suffix);
                        let len = u32::try_from(entry_len).map_err(|_| bad("dictionary entry exceeds 4 GiB"))?;
                        prev_span = (start, len);
                        sc.dict_spans.push(prev_span);
                    }
                }
                let num_chunks = bytes.count()?;
                let mut meta = Vec::with_capacity(num_chunks.min(bytes.remaining()));
                let mut total = 0usize;
                for _ in 0..num_chunks {
                    let c_count = bytes.count()?;
                    let c_len = bytes.count()?;
                    total = total.checked_add(c_count).ok_or_else(|| bad("overflows change count"))?;
                    meta.push((c_count, c_len));
                }
                if total != head.count {
                    return Err(bad("holds another number of changes than its entry"));
                }
                let mut chunks_to_decode: Vec<(usize, usize, &[u8])> = Vec::with_capacity(num_chunks);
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
                    chunks_to_decode.push((chunk_idx, c_count, slice));
                }
                if chunks_to_decode.len() >= 2 && head.count >= 8_192 && crate::allow_inner_par(head.count, 200_000) {
                    use rayon::prelude::*;
                    let dict_spans = &sc.dict_spans;
                    let prior_ref = prior.as_ref();
                    let sink_ref: &S = &*sink;
                    type ChunkBytesOut = (Vec<(Ordinal, u8, i64, usize, usize)>, Vec<u8>);
                    let results: Result<Vec<ChunkBytesOut>, Refused> = chunks_to_decode
                        .par_iter()
                        .map(|&(chunk_idx, c_count, slice)| {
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
                                if j > 0 && delta == 0 {
                                    return Err(bad("names duplicate keys in a chunk"));
                                }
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
                            let c_plane = if c_marked { cb.raw(plane_bytes(c_count))? } else { &[] };
                            if c_count > cb.remaining() {
                                return Err(bad("counts more chunk changes than its bytes can hold"));
                            }
                            let mut states_out = Vec::with_capacity(c_count);
                            let mut reasons_out = Vec::new();
                            let mut value_events = 0usize;
                            for ci in 0..c_count {
                                let st = if c_marked { (c_plane[ci / 4] >> ((ci % 4) * 2)) & 3 } else { VALUE };
                                states_out.push(st);
                                if st == VALUE {
                                    value_events += 1;
                                } else if st == State::Missing as u8 {
                                    reasons_out.push(cb.zigzag()?);
                                }
                            }
                            let after_i64 = i64::from(head.after);
                            let through_i64 = i64::from(head.through);
                            let upto_i64 = i64::from(upto);
                            let mut apply_counts = Vec::with_capacity(key_counts.len());
                            let mut last_applied_key = 0usize;
                            let mut any_applied = false;
                            for (ki, &(_, kcnt)) in key_counts.iter().enumerate() {
                                let apply_cnt = cb.count_hours_le(
                                    kcnt,
                                    after_i64,
                                    through_i64,
                                    upto_i64,
                                    "an epoch",
                                    "holds a change outside its part or out of hour order",
                                )? as usize;
                                if apply_cnt > 0 {
                                    any_applied = true;
                                    last_applied_key = ki;
                                }
                                apply_counts.push(apply_cnt);
                            }
                            if !any_applied {
                                return Ok((Vec::new(), Vec::new()));
                            }
                            let mut entries = Vec::with_capacity(last_applied_key + 1);
                            let mut blob = Vec::new();
                            let mut cur_buf = Vec::new();
                            let mut next_buf = Vec::new();
                            match bytes_mode {
                                BytesEditMode::KmVdict => {
                                    let dict_len = dict_spans.len();
                                    let mut pos = 0usize;
                                    let mut ri = 0usize;
                                    for (&(kord, kcnt), &apply_cnt) in key_counts[..=last_applied_key].iter().zip(&apply_counts[..=last_applied_key]) {
                                        if !c_marked {
                                            if apply_cnt > 0 {
                                                let mut prev_id = 0i64;
                                                let mut final_dict = 0usize;
                                                for _ in 0..apply_cnt {
                                                    let delta = cb.zigzag()?;
                                                    let did = prev_id.checked_add(delta).ok_or_else(|| bad("dictionary id overflow"))?;
                                                    let idx = usize::try_from(did).ok().filter(|&i| i < dict_len).ok_or_else(|| bad("names a dictionary entry out of range"))?;
                                                    prev_id = did;
                                                    final_dict = idx;
                                                }
                                                if kcnt > apply_cnt {
                                                    cb.skip_varints(kcnt - apply_cnt)?;
                                                }
                                                let (ds, dl) = dict_spans[final_dict];
                                                entries.push((kord, VALUE, 0, ds as usize, dl as usize));
                                            } else {
                                                cb.skip_varints(kcnt)?;
                                            }
                                            pos += kcnt;
                                            continue;
                                        }
                                        let mut prev_id = 0i64;
                                        let mut final_st = ABSENT;
                                        let mut final_dict = 0usize;
                                        let mut final_reason = 0i64;
                                        for j in 0..kcnt {
                                            let st = states_out[pos + j];
                                            if st == VALUE {
                                                if j < apply_cnt {
                                                    let delta = cb.zigzag()?;
                                                    let did = prev_id.checked_add(delta).ok_or_else(|| bad("dictionary id overflow"))?;
                                                    let idx = usize::try_from(did).ok().filter(|&i| i < dict_len).ok_or_else(|| bad("names a dictionary entry out of range"))?;
                                                    prev_id = did;
                                                    final_st = VALUE;
                                                    final_dict = idx;
                                                } else {
                                                    cb.skip_varint()?;
                                                }
                                            } else if st == State::Missing as u8 {
                                                let r = reasons_out[ri];
                                                ri += 1;
                                                if j < apply_cnt {
                                                    final_st = st;
                                                    final_reason = r;
                                                }
                                            } else if j < apply_cnt {
                                                final_st = st;
                                            }
                                        }
                                        if apply_cnt > 0 {
                                            if final_st == VALUE {
                                                let (ds, dl) = dict_spans[final_dict];
                                                entries.push((kord, VALUE, 0, ds as usize, dl as usize));
                                            } else {
                                                entries.push((kord, final_st, final_reason, 0, 0));
                                            }
                                        }
                                        pos += kcnt;
                                    }
                                }
                                BytesEditMode::KmFbm => {
                                    let mut pos = 0usize;
                                    let mut ri = 0usize;
                                    for (&(kord, kcnt), &apply_cnt) in key_counts[..=last_applied_key].iter().zip(&apply_counts[..=last_applied_key]) {
                                        let mut final_st = ABSENT;
                                        let mut final_reason = 0i64;
                                        if apply_cnt > 0 {
                                            cur_buf.clear();
                                            cur_buf.extend_from_slice(prior_bytes_from(prior_ref, sink_ref, kord));
                                        }
                                        for j in 0..kcnt {
                                            let st = states_out[pos + j];
                                            if st == VALUE {
                                                if j < apply_cnt {
                                                    let keep_front = cb.count()?;
                                                    let keep_back = cb.count()?;
                                                    let middle = cb.blob()?;
                                                    let old_len = cur_buf.len();
                                                    if keep_front.checked_add(keep_back).is_none_or(|sum| sum > old_len) {
                                                        return Err(bad("keeps more of a value than it held"));
                                                    }
                                                    if keep_front == 0 && keep_back == 0 {
                                                        cur_buf.clear();
                                                        cur_buf.extend_from_slice(middle);
                                                    } else if keep_front == 0 && middle.is_empty() {
                                                        cur_buf.copy_within(old_len - keep_back..old_len, 0);
                                                        cur_buf.truncate(keep_back);
                                                    } else if keep_back == 0 {
                                                        cur_buf.truncate(keep_front);
                                                        cur_buf.extend_from_slice(middle);
                                                    } else if keep_front + middle.len() + keep_back == old_len {
                                                        cur_buf[keep_front..keep_front + middle.len()].copy_from_slice(middle);
                                                    } else {
                                                        next_buf.clear();
                                                        next_buf.extend_from_slice(&cur_buf[..keep_front]);
                                                        next_buf.extend_from_slice(middle);
                                                        next_buf.extend_from_slice(&cur_buf[old_len - keep_back..]);
                                                        std::mem::swap(&mut cur_buf, &mut next_buf);
                                                    }
                                                    final_st = VALUE;
                                                } else {
                                                    skip_fbm_edit(&mut cb)?;
                                                }
                                            } else if st == State::Missing as u8 {
                                                let r = reasons_out[ri];
                                                ri += 1;
                                                if j < apply_cnt {
                                                    cur_buf.clear();
                                                    final_st = st;
                                                    final_reason = r;
                                                }
                                            } else if j < apply_cnt {
                                                cur_buf.clear();
                                                final_st = st;
                                            }
                                        }
                                        if apply_cnt > 0 {
                                            if final_st == VALUE {
                                                let s = blob.len();
                                                blob.extend_from_slice(&cur_buf);
                                                entries.push((kord, VALUE, 0, s, cur_buf.len()));
                                            } else {
                                                entries.push((kord, final_st, final_reason, 0, 0));
                                            }
                                        }
                                        pos += kcnt;
                                    }
                                }
                                BytesEditMode::KmSparse => {
                                    let mut pos = 0usize;
                                    let mut ri = 0usize;
                                    for (&(kord, kcnt), &apply_cnt) in key_counts[..=last_applied_key].iter().zip(&apply_counts[..=last_applied_key]) {
                                        let mut final_st = ABSENT;
                                        let mut final_reason = 0i64;
                                        if apply_cnt > 0 {
                                            cur_buf.clear();
                                            cur_buf.extend_from_slice(prior_bytes_from(prior_ref, sink_ref, kord));
                                        }
                                        for j in 0..kcnt {
                                            let st = states_out[pos + j];
                                            if st == VALUE {
                                                if j < apply_cnt {
                                                    apply_sparse_patch_in_place(&mut cb, &mut cur_buf, &mut next_buf, bad)?;
                                                    final_st = VALUE;
                                                } else {
                                                    skip_sparse_patch(&mut cb, bad)?;
                                                }
                                            } else if st == State::Missing as u8 {
                                                let r = reasons_out[ri];
                                                ri += 1;
                                                if j < apply_cnt {
                                                    cur_buf.clear();
                                                    final_st = st;
                                                    final_reason = r;
                                                }
                                            } else if j < apply_cnt {
                                                cur_buf.clear();
                                                final_st = st;
                                            }
                                        }
                                        if apply_cnt > 0 {
                                            if final_st == VALUE {
                                                let s = blob.len();
                                                blob.extend_from_slice(&cur_buf);
                                                entries.push((kord, VALUE, 0, s, cur_buf.len()));
                                            } else {
                                                entries.push((kord, final_st, final_reason, 0, 0));
                                            }
                                        }
                                        pos += kcnt;
                                    }
                                }
                                BytesEditMode::KmTxor => {
                                    let tags = cb.raw(value_events)?;
                                    let mut xor_lens = Vec::new();
                                    let mut len_counts = [0usize; MAX_TXOR_LEN + 1];
                                    for &t in tags {
                                        match t {
                                            0 => {
                                                let ln = cb.count()?;
                                                if ln == 0 || ln > MAX_TXOR_LEN {
                                                    return Err(bad("names an invalid txor length"));
                                                }
                                                xor_lens.push(ln);
                                                len_counts[ln] += 1;
                                            }
                                            1 => {}
                                            _ => return Err(bad("names an unknown txor tag")),
                                        }
                                    }
                                    let mut plane_slices: [&[u8]; MAX_TXOR_LEN + 1] = [&[]; MAX_TXOR_LEN + 1];
                                    for (ln, &cnt) in len_counts.iter().enumerate() {
                                        if cnt > 0 {
                                            let bytes_need = ln.checked_mul(cnt).ok_or_else(|| bad("txor plane overflow"))?;
                                            plane_slices[ln] = cb.raw(bytes_need)?;
                                        }
                                    }
                                    let mut len_cursor = [0usize; MAX_TXOR_LEN + 1];
                                    let mut xi = 0usize;
                                    let mut ti = 0usize;
                                    let mut pos = 0usize;
                                    let mut ri = 0usize;
                                    for (&(kord, kcnt), &apply_cnt) in key_counts[..=last_applied_key].iter().zip(&apply_counts[..=last_applied_key]) {
                                        let mut final_st = ABSENT;
                                        let mut final_reason = 0i64;
                                        if apply_cnt > 0 {
                                            cur_buf.clear();
                                            cur_buf.extend_from_slice(prior_bytes_from(prior_ref, sink_ref, kord));
                                        }
                                        for j in 0..kcnt {
                                            let st = states_out[pos + j];
                                            if st == VALUE {
                                                let t = tags[ti];
                                                ti += 1;
                                                if t == 0 {
                                                    let ln = xor_lens[xi];
                                                    xi += 1;
                                                    let item_idx = len_cursor[ln];
                                                    len_cursor[ln] = item_idx + 1;
                                                    if j < apply_cnt {
                                                        if ln != cur_buf.len() {
                                                            return Err(bad("xor length differs from prior value"));
                                                        }
                                                        let cnt = len_counts[ln];
                                                        let planes = plane_slices[ln];
                                                        for b in 0..ln {
                                                            cur_buf[b] ^= planes[b * cnt + item_idx];
                                                        }
                                                        final_st = VALUE;
                                                    }
                                                } else {
                                                    let lit = cb.blob()?;
                                                    if j < apply_cnt {
                                                        cur_buf.clear();
                                                        cur_buf.extend_from_slice(lit);
                                                        final_st = VALUE;
                                                    }
                                                }
                                            } else if st == State::Missing as u8 {
                                                let r = reasons_out[ri];
                                                ri += 1;
                                                if j < apply_cnt {
                                                    cur_buf.clear();
                                                    final_st = st;
                                                    final_reason = r;
                                                }
                                            } else if j < apply_cnt {
                                                cur_buf.clear();
                                                final_st = st;
                                            }
                                        }
                                        if apply_cnt > 0 {
                                            if final_st == VALUE {
                                                let s = blob.len();
                                                blob.extend_from_slice(&cur_buf);
                                                entries.push((kord, VALUE, 0, s, cur_buf.len()));
                                            } else {
                                                entries.push((kord, final_st, final_reason, 0, 0));
                                            }
                                        }
                                        pos += kcnt;
                                    }
                                }
                                BytesEditMode::Inline | BytesEditMode::Dict => unreachable!(),
                            }
                            Ok((entries, blob))
                        })
                        .collect();
                    let is_vdict = bytes_mode == BytesEditMode::KmVdict;
                    for (entries, blob) in results? {
                        let src: &[u8] = if is_vdict { &sc.dict_blob } else { &blob };
                        for (kord, final_st, final_reason, s, len) in entries {
                            match State::from_bits(final_st) {
                                State::Value => {
                                    let data = &src[s..s + len];
                                    update_prior_bytes(prior, kord, VALUE, 0, Some(data));
                                    sink.change(upto, kord, Cell::Value(Value::Bytes(data)))?;
                                }
                                State::Missing => {
                                    update_prior_bytes(prior, kord, final_st, final_reason, None);
                                    sink.change(upto, kord, Cell::Missing(reason_of(final_reason)))?;
                                }
                                State::Unrecorded => {
                                    update_prior_bytes(prior, kord, final_st, 0, None);
                                    sink.change(upto, kord, Cell::Unrecorded)?;
                                }
                                State::Absent => {
                                    update_prior_bytes(prior, kord, final_st, 0, None);
                                    sink.change(upto, kord, Cell::Absent)?;
                                }
                            }
                        }
                    }
                    return Ok(());
                }
                for &(chunk_idx, c_count, slice) in &chunks_to_decode {
                    let mut cb = Bytes::new(slice);
                    let active_keys = cb.count()?;
                    let base_ord = chunk_idx
                        .checked_mul(CHUNK)
                        .and_then(|v| Ordinal::try_from(v).ok())
                        .ok_or_else(|| bad("names a chunk out of range"))?;
                    sc.key_counts.clear();
                    sc.key_counts.reserve(active_keys.min(c_count).min(cb.remaining()));
                    let mut ord = base_ord;
                    let mut key_total = 0usize;
                    for j in 0..active_keys {
                        let delta = cb.varint_u32()?;
                        if j > 0 && delta == 0 {
                            return Err(bad("names duplicate keys in a chunk"));
                        }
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
                        sc.key_counts.push((ord, kcnt));
                    }
                    if key_total != c_count {
                        return Err(bad("holds another number of chunk changes than its header"));
                    }
                    let c_marked = cb.u8()? != 0;
                    let c_plane = if c_marked { cb.raw(plane_bytes(c_count))? } else { &[] };
                    if c_count > cb.remaining() {
                        return Err(bad("counts more chunk changes than its bytes can hold"));
                    }
                    sc.states_out.clear();
                    sc.reasons_out.clear();
                    let mut value_events = 0usize;
                    if c_marked {
                        sc.states_out.reserve(c_count);
                        for ci in 0..c_count {
                            let st = (c_plane[ci / 4] >> ((ci % 4) * 2)) & 3;
                            sc.states_out.push(st);
                            if st == VALUE {
                                value_events += 1;
                            } else if st == State::Missing as u8 {
                                sc.reasons_out.push(cb.zigzag()?);
                            }
                        }
                    } else {
                        value_events = c_count;
                    }
                    let after_i64 = i64::from(head.after);
                    let through_i64 = i64::from(head.through);
                    let upto_i64 = i64::from(upto);
                    let mut apply_counts = Vec::with_capacity(sc.key_counts.len());
                    let mut last_applied_key = 0usize;
                    let mut any_applied = false;
                    for (ki, &(_, kcnt)) in sc.key_counts.iter().enumerate() {
                        let apply_cnt = cb.count_hours_le(
                            kcnt,
                            after_i64,
                            through_i64,
                            upto_i64,
                            "an epoch",
                            "holds a change outside its part or out of hour order",
                        )? as usize;
                        if apply_cnt > 0 {
                            any_applied = true;
                            last_applied_key = ki;
                        }
                        apply_counts.push(apply_cnt);
                    }
                    if !any_applied {
                        continue;
                    }
                    match bytes_mode {
                        BytesEditMode::KmVdict => {
                            let dict_len = sc.dict_spans.len();
                            let mut pos = 0usize;
                            let mut ri = 0usize;
                            for (&(kord, kcnt), &apply_cnt) in sc.key_counts[..=last_applied_key].iter().zip(&apply_counts[..=last_applied_key]) {
                                let mut prev_id = 0i64;
                                let mut final_st = ABSENT;
                                let mut final_dict = 0usize;
                                let mut final_reason = 0i64;
                                if !c_marked {
                                    for _ in 0..apply_cnt {
                                        let delta = cb.zigzag()?;
                                        let did = prev_id.checked_add(delta).ok_or_else(|| bad("dictionary id overflow"))?;
                                        let idx = usize::try_from(did).ok().filter(|&i| i < dict_len).ok_or_else(|| bad("names a dictionary entry out of range"))?;
                                        prev_id = did;
                                        final_st = VALUE;
                                        final_dict = idx;
                                    }
                                    if kcnt > apply_cnt {
                                        cb.skip_varints(kcnt - apply_cnt)?;
                                    }
                                } else {
                                    for j in 0..apply_cnt {
                                        let st = sc.states_out[pos + j];
                                        if st == VALUE {
                                            let delta = cb.zigzag()?;
                                            let did = prev_id.checked_add(delta).ok_or_else(|| bad("dictionary id overflow"))?;
                                            let idx = usize::try_from(did).ok().filter(|&i| i < dict_len).ok_or_else(|| bad("names a dictionary entry out of range"))?;
                                            prev_id = did;
                                            final_st = VALUE;
                                            final_dict = idx;
                                        } else if st == State::Missing as u8 {
                                            let r = sc.reasons_out[ri];
                                            ri += 1;
                                            final_st = st;
                                            final_reason = r;
                                        } else {
                                            final_st = st;
                                        }
                                    }
                                    if kcnt > apply_cnt {
                                        let mut val_skip = 0usize;
                                        for j in apply_cnt..kcnt {
                                            let st = sc.states_out[pos + j];
                                            if st == VALUE {
                                                val_skip += 1;
                                            } else if st == State::Missing as u8 {
                                                ri += 1;
                                            }
                                        }
                                        if val_skip > 0 {
                                            cb.skip_varints(val_skip)?;
                                        }
                                    }
                                }
                                if apply_cnt > 0 {
                                    match State::from_bits(final_st) {
                                        State::Value => {
                                            let (ds, dl) = sc.dict_spans[final_dict];
                                            let data = &sc.dict_blob[ds as usize..(ds + dl) as usize];
                                            update_prior_bytes(prior, kord, VALUE, 0, Some(data));
                                            sink.change(upto, kord, Cell::Value(Value::Bytes(data)))?;
                                        }
                                        State::Missing => {
                                            update_prior_bytes(prior, kord, final_st, final_reason, None);
                                            sink.change(upto, kord, Cell::Missing(reason_of(final_reason)))?;
                                        }
                                        State::Unrecorded => {
                                            update_prior_bytes(prior, kord, final_st, 0, None);
                                            sink.change(upto, kord, Cell::Unrecorded)?;
                                        }
                                        State::Absent => {
                                            update_prior_bytes(prior, kord, final_st, 0, None);
                                            sink.change(upto, kord, Cell::Absent)?;
                                        }
                                    }
                                }
                                pos += kcnt;
                            }
                        }
                        BytesEditMode::KmFbm => {
                            let mut pos = 0usize;
                            let mut ri = 0usize;
                            for (&(kord, kcnt), &apply_cnt) in sc.key_counts[..=last_applied_key].iter().zip(&apply_counts[..=last_applied_key]) {
                                let mut final_st = ABSENT;
                                let mut final_reason = 0i64;
                                if apply_cnt > 0 {
                                    sc.cur_buf.clear();
                                    sc.cur_buf.extend_from_slice(prior_bytes_from(prior.as_ref(), sink, kord));
                                }
                                for j in 0..kcnt {
                                    let st = if c_marked { sc.states_out[pos + j] } else { VALUE };
                                    if st == VALUE {
                                        if j < apply_cnt {
                                            let keep_front = cb.count()?;
                                            let keep_back = cb.count()?;
                                            let middle = cb.blob()?;
                                            let old_len = sc.cur_buf.len();
                                            if keep_front.checked_add(keep_back).is_none_or(|sum| sum > old_len) {
                                                return Err(bad("keeps more of a value than it held"));
                                            }
                                            if keep_front == 0 && keep_back == 0 {
                                                sc.cur_buf.clear();
                                                sc.cur_buf.extend_from_slice(middle);
                                            } else if keep_front == 0 && middle.is_empty() {
                                                sc.cur_buf.copy_within(old_len - keep_back..old_len, 0);
                                                sc.cur_buf.truncate(keep_back);
                                            } else if keep_back == 0 {
                                                sc.cur_buf.truncate(keep_front);
                                                sc.cur_buf.extend_from_slice(middle);
                                            } else if keep_front + middle.len() + keep_back == old_len {
                                                sc.cur_buf[keep_front..keep_front + middle.len()].copy_from_slice(middle);
                                            } else {
                                                sc.next_buf.clear();
                                                sc.next_buf.extend_from_slice(&sc.cur_buf[..keep_front]);
                                                sc.next_buf.extend_from_slice(middle);
                                                sc.next_buf.extend_from_slice(&sc.cur_buf[old_len - keep_back..]);
                                                std::mem::swap(&mut sc.cur_buf, &mut sc.next_buf);
                                            }
                                            final_st = VALUE;
                                        } else {
                                            skip_fbm_edit(&mut cb)?;
                                        }
                                    } else if st == State::Missing as u8 {
                                        let r = sc.reasons_out[ri];
                                        ri += 1;
                                        if j < apply_cnt {
                                            sc.cur_buf.clear();
                                            final_st = st;
                                            final_reason = r;
                                        }
                                    } else if j < apply_cnt {
                                        sc.cur_buf.clear();
                                        final_st = st;
                                    }
                                }
                                if apply_cnt > 0 {
                                    match State::from_bits(final_st) {
                                        State::Value => {
                                            update_prior_bytes(prior, kord, VALUE, 0, Some(&sc.cur_buf));
                                            sink.change(upto, kord, Cell::Value(Value::Bytes(&sc.cur_buf)))?;
                                        }
                                        State::Missing => {
                                            update_prior_bytes(prior, kord, final_st, final_reason, None);
                                            sink.change(upto, kord, Cell::Missing(reason_of(final_reason)))?;
                                        }
                                        State::Unrecorded => {
                                            update_prior_bytes(prior, kord, final_st, 0, None);
                                            sink.change(upto, kord, Cell::Unrecorded)?;
                                        }
                                        State::Absent => {
                                            update_prior_bytes(prior, kord, final_st, 0, None);
                                            sink.change(upto, kord, Cell::Absent)?;
                                        }
                                    }
                                }
                                pos += kcnt;
                            }
                        }
                        BytesEditMode::KmSparse => {
                            let mut pos = 0usize;
                            let mut ri = 0usize;
                            for (&(kord, kcnt), &apply_cnt) in sc.key_counts[..=last_applied_key].iter().zip(&apply_counts[..=last_applied_key]) {
                                let mut final_st = ABSENT;
                                let mut final_reason = 0i64;
                                if apply_cnt > 0 {
                                    sc.cur_buf.clear();
                                    sc.cur_buf.extend_from_slice(prior_bytes_from(prior.as_ref(), sink, kord));
                                }
                                for j in 0..kcnt {
                                    let st = if c_marked { sc.states_out[pos + j] } else { VALUE };
                                    if st == VALUE {
                                        if j < apply_cnt {
                                            apply_sparse_patch_in_place(&mut cb, &mut sc.cur_buf, &mut sc.next_buf, bad)?;
                                            final_st = VALUE;
                                        } else {
                                            skip_sparse_patch(&mut cb, bad)?;
                                        }
                                    } else if st == State::Missing as u8 {
                                        let r = sc.reasons_out[ri];
                                        ri += 1;
                                        if j < apply_cnt {
                                            sc.cur_buf.clear();
                                            final_st = st;
                                            final_reason = r;
                                        }
                                    } else if j < apply_cnt {
                                        sc.cur_buf.clear();
                                        final_st = st;
                                    }
                                }
                                if apply_cnt > 0 {
                                    match State::from_bits(final_st) {
                                        State::Value => {
                                            update_prior_bytes(prior, kord, VALUE, 0, Some(&sc.cur_buf));
                                            sink.change(upto, kord, Cell::Value(Value::Bytes(&sc.cur_buf)))?;
                                        }
                                        State::Missing => {
                                            update_prior_bytes(prior, kord, final_st, final_reason, None);
                                            sink.change(upto, kord, Cell::Missing(reason_of(final_reason)))?;
                                        }
                                        State::Unrecorded => {
                                            update_prior_bytes(prior, kord, final_st, 0, None);
                                            sink.change(upto, kord, Cell::Unrecorded)?;
                                        }
                                        State::Absent => {
                                            update_prior_bytes(prior, kord, final_st, 0, None);
                                            sink.change(upto, kord, Cell::Absent)?;
                                        }
                                    }
                                }
                                pos += kcnt;
                            }
                        }
                        BytesEditMode::KmTxor => {
                            let tags = cb.raw(value_events)?;
                            sc.xor_lens.clear();
                            let mut len_counts = [0usize; MAX_TXOR_LEN + 1];
                            for &t in tags {
                                match t {
                                    0 => {
                                        let ln = cb.count()?;
                                        if ln == 0 || ln > MAX_TXOR_LEN {
                                            return Err(bad("names an invalid txor length"));
                                        }
                                        sc.xor_lens.push(ln);
                                        len_counts[ln] += 1;
                                    }
                                    1 => {}
                                    _ => return Err(bad("names an unknown txor tag")),
                                }
                            }
                            let mut plane_slices: [&[u8]; MAX_TXOR_LEN + 1] = [&[]; MAX_TXOR_LEN + 1];
                            for (ln, &cnt) in len_counts.iter().enumerate() {
                                if cnt > 0 {
                                    let bytes_need = ln.checked_mul(cnt).ok_or_else(|| bad("txor plane overflow"))?;
                                    plane_slices[ln] = cb.raw(bytes_need)?;
                                }
                            }
                            let mut len_cursor = [0usize; MAX_TXOR_LEN + 1];
                            let mut xi = 0usize;
                            let mut ti = 0usize;
                            let mut pos = 0usize;
                            let mut ri = 0usize;
                            for (&(kord, kcnt), &apply_cnt) in sc.key_counts[..=last_applied_key].iter().zip(&apply_counts[..=last_applied_key]) {
                                let mut final_st = ABSENT;
                                let mut final_reason = 0i64;
                                if apply_cnt > 0 {
                                    sc.cur_buf.clear();
                                    sc.cur_buf.extend_from_slice(prior_bytes_from(prior.as_ref(), sink, kord));
                                }
                                for j in 0..kcnt {
                                    let st = if c_marked { sc.states_out[pos + j] } else { VALUE };
                                    if st == VALUE {
                                        let t = tags[ti];
                                        ti += 1;
                                        if t == 0 {
                                            let ln = sc.xor_lens[xi];
                                            xi += 1;
                                            let item_idx = len_cursor[ln];
                                            len_cursor[ln] = item_idx + 1;
                                            if j < apply_cnt {
                                                if ln != sc.cur_buf.len() {
                                                    return Err(bad("xor length differs from prior value"));
                                                }
                                                let cnt = len_counts[ln];
                                                let planes = plane_slices[ln];
                                                for b in 0..ln {
                                                    sc.cur_buf[b] ^= planes[b * cnt + item_idx];
                                                }
                                                final_st = VALUE;
                                            }
                                        } else {
                                            let lit = cb.blob()?;
                                            if j < apply_cnt {
                                                sc.cur_buf.clear();
                                                sc.cur_buf.extend_from_slice(lit);
                                                final_st = VALUE;
                                            }
                                        }
                                    } else if st == State::Missing as u8 {
                                        let r = sc.reasons_out[ri];
                                        ri += 1;
                                        if j < apply_cnt {
                                            sc.cur_buf.clear();
                                            final_st = st;
                                            final_reason = r;
                                        }
                                    } else if j < apply_cnt {
                                        sc.cur_buf.clear();
                                        final_st = st;
                                    }
                                }
                                if apply_cnt > 0 {
                                    match State::from_bits(final_st) {
                                        State::Value => {
                                            update_prior_bytes(prior, kord, VALUE, 0, Some(&sc.cur_buf));
                                            sink.change(upto, kord, Cell::Value(Value::Bytes(&sc.cur_buf)))?;
                                        }
                                        State::Missing => {
                                            update_prior_bytes(prior, kord, final_st, final_reason, None);
                                            sink.change(upto, kord, Cell::Missing(reason_of(final_reason)))?;
                                        }
                                        State::Unrecorded => {
                                            update_prior_bytes(prior, kord, final_st, 0, None);
                                            sink.change(upto, kord, Cell::Unrecorded)?;
                                        }
                                        State::Absent => {
                                            update_prior_bytes(prior, kord, final_st, 0, None);
                                            sink.change(upto, kord, Cell::Absent)?;
                                        }
                                    }
                                }
                                pos += kcnt;
                            }
                        }
                        BytesEditMode::Inline | BytesEditMode::Dict => unreachable!(),
                    }
                }
                Ok(())
            })();
            SEEK_SCRATCH.set(sc);
            result
        }
        _ => Err(bad("names an unknown change run mode")),
    }
}

pub(crate) fn seek_epoch_part0<S: EpochSink + Sync + ?Sized>(
    raw: &[u8],
    filter: Option<&ChunkRange>,
    upto: Hour,
    sink: &mut S,
) -> Result<(ColumnKind, Hour, Hour, usize, usize, Option<Prior>), Refused> {
    let mut bytes = open_section(SectionKind::Epoch, raw)?;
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
    let snapshot_raw = bytes.raw(snapshot_bytes)?;
    let head = PartHead { start: bytes.at(), after: first, through, count };
    sink.begin(kind, first, through, keys, count)?;
    let mut prior = decode_snapshot_into(kind, snapshot_raw, keys, filter, sink)?;
    seek_run_into(raw, kind, head, filter, upto, &mut prior, sink)?;
    Ok((kind, first, through, keys, count, prior))
}

pub(crate) fn seek_epoch_part_n<S: EpochSink + Sync + ?Sized>(
    raw: &[u8],
    expected_kind: ColumnKind,
    prev_through: Hour,
    filter: Option<&ChunkRange>,
    upto: Hour,
    prior: &mut Option<Prior>,
    sink: &mut S,
) -> Result<(Hour, usize), Refused> {
    let mut bytes = open_section(SectionKind::EpochPart, raw)?;
    let part_kind = ColumnKind::from_tag(bytes.u8()?).ok_or_else(|| Refused::damaged("an epoch's part", "names an unknown column kind"))?;
    let after = bytes.hour()?;
    let span = bytes.varint_u32()?;
    let through = Hour::try_from(i64::from(after) + i64::from(span)).map_err(|_| Refused::damaged("an epoch's part", "ends out of range"))?;
    let count = bytes.count()?;
    if part_kind != expected_kind || after != prev_through || count > bytes.remaining().saturating_mul(8) {
        return Err(Refused::damaged("an epoch's part", format!("does not continue from hour {prev_through}")));
    }
    let head = PartHead { start: bytes.at(), after, through, count };
    sink.part(after, through, count)?;
    seek_run_into(raw, expected_kind, head, filter, upto, prior, sink)?;
    Ok((through, count))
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
    fn number(&mut self, cell: Cell<'_>) -> Result<(u8, i64), Refused> {
        Ok(match cell {
            Cell::Value(Value::Number(number)) => (VALUE, number),
            Cell::Value(Value::Bytes(bytes)) => (VALUE, self.epoch.push_bytes(bytes)?),
            Cell::Missing(reason) => (State::Missing as u8, reason_slot(reason)),
            Cell::Unrecorded => (State::Unrecorded as u8, 0),
            Cell::Absent => (ABSENT, 0),
        })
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
        let (state, number) = self.number(cell)?;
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
        let (state, number) = self.number(cell)?;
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

const FAR: i32 = i32::MIN;

#[derive(Clone, Debug, Default)]
struct Deltas {
    near: Vec<i32>,
    far: Vec<i64>,
}

impl Deltas {
    fn push(&mut self, delta: i64) {
        match i32::try_from(delta) {
            Ok(near) if near != FAR => self.near.push(near),
            _ => {
                self.near.push(FAR);
                self.far.push(delta);
            }
        }
    }

    fn iter(&self) -> impl Iterator<Item = i64> + '_ {
        let mut far = self.far.iter().copied();
        self.near.iter().map(move |&near| if near == FAR { far.next().expect("a far delta per mark") } else { i64::from(near) })
    }

    fn truncate(&mut self, count: usize) {
        self.near.truncate(count);
        self.far.truncate(self.near.iter().filter(|&&near| near == FAR).count());
    }

    fn append(&mut self, later: Deltas) {
        self.near.extend(later.near);
        self.far.extend(later.far);
    }

    fn memory_bytes(&self) -> usize {
        self.near.capacity() * size_of::<i32>() + self.far.capacity() * size_of::<i64>()
    }
}

impl FromIterator<i64> for Deltas {
    fn from_iter<I: IntoIterator<Item = i64>>(deltas: I) -> Self {
        let mut far = Vec::new();
        let near = deltas
            .into_iter()
            .map(|delta| match i32::try_from(delta) {
                Ok(near) if near != FAR => near,
                _ => {
                    far.push(delta);
                    FAR
                }
            })
            .collect();
        Self { near, far }
    }
}

fn in_key_order<T: Copy>(keys: &[Ordinal], events: Vec<T>) -> Vec<T> {
    if keys.is_sorted() {
        return events;
    }
    let most = keys.iter().copied().max().unwrap_or(0) as usize;
    if most > keys.len().saturating_mul(4).max(4096) {
        let mut order: Vec<u32> = (0..keys.len() as u32).collect();
        order.sort_by_key(|&at| keys[at as usize]);
        return order.into_iter().map(|at| events[at as usize]).collect();
    }
    let mut next = vec![0_u32; most + 2];
    for &key in keys {
        next[key as usize + 1] += 1;
    }
    for at in 1..next.len() {
        next[at] += next[at - 1];
    }
    let mut ordered = events.clone();
    for (&key, event) in keys.iter().zip(events) {
        let at = &mut next[key as usize];
        ordered[*at as usize] = event;
        *at += 1;
    }
    ordered
}

#[derive(Clone, Debug)]
pub struct ChangeRun {
    first: Hour,
    groups: Vec<(Hour, u32)>,
    keys: Vec<Ordinal>,
    marked: Option<Vec<u8>>,
    numbers: Deltas,
    edits: Out,
}

fn apply_fbm_slice(prev: &[u8], edit_slice: &[u8], out: &mut Vec<u8>) -> bool {
    let mut er = Bytes::new(edit_slice);
    let (Ok(front), Ok(back), Ok(mid)) = (er.count(), er.count(), er.blob()) else {
        return false;
    };
    if er.remaining() != 0 || front.checked_add(back).is_none_or(|sum| sum > prev.len()) {
        return false;
    }
    out.clear();
    out.extend_from_slice(&prev[..front]);
    out.extend_from_slice(mid);
    out.extend_from_slice(&prev[prev.len() - back..]);
    true
}

struct SparseScratch {
    runs: Vec<(usize, usize)>,
    ops: Vec<(bool, usize, usize)>,
    table: Vec<u64>,
    epoch: u32,
    best_buf: Out,
    shift_buf: Out,
}

impl SparseScratch {
    fn new() -> Self {
        Self {
            runs: Vec::new(),
            ops: Vec::new(),
            table: Vec::new(),
            epoch: 0,
            best_buf: Out::new(),
            shift_buf: Out::new(),
        }
    }

    fn consider_shift(&mut self, next: &[u8], limit: usize) {
        let candidate = &mut self.shift_buf;
        candidate.bytes.clear();
        candidate.u8(2);
        candidate.varint(self.ops.len() as u64);
        let mut prev_pos = 0i64;
        for &(is_copy, pos, len) in &self.ops {
            if is_copy {
                candidate.varint(((len as u64) << 1) | 1);
                candidate.zigzag(pos as i64 - prev_pos);
                prev_pos = (pos + len) as i64;
            } else {
                candidate.varint((len as u64) << 1);
                candidate.raw(&next[pos..pos + len]);
            }
        }
        if candidate.bytes.len() < limit {
            std::mem::swap(candidate, &mut self.best_buf);
        }
    }
}

fn encode_sparse_patch(prev: &[u8], next: &[u8], fbm_slice: &[u8], scratch: &mut SparseScratch, out: &mut Out) {
    scratch.best_buf.bytes.clear();
    if prev.len() == next.len() && !next.is_empty() {
        scratch.runs.clear();
        let mut i = 0usize;
        while i < next.len() {
            if prev[i] == next[i] {
                i += 1;
                continue;
            }
            let start = i;
            while i < next.len() && prev[i] != next[i] {
                i += 1;
            }
            if let Some(last) = scratch.runs.last_mut()
                && start <= last.1 + 2
            {
                last.1 = i;
            } else {
                scratch.runs.push((start, i));
            }
        }
        let mut est = 1 + Out::varint_len(scratch.runs.len() as u64);
        let mut pos = 0usize;
        for &(s, e) in &scratch.runs {
            let len = e - s;
            est += Out::varint_len((s - pos) as u64) + Out::varint_len(len as u64) + len;
            pos = e;
        }
        if est < 1 + fbm_slice.len() {
            scratch.best_buf.u8(0);
            scratch.best_buf.varint(scratch.runs.len() as u64);
            let mut pos = 0usize;
            for &(s, e) in &scratch.runs {
                scratch.best_buf.varint((s - pos) as u64);
                scratch.best_buf.blob(&next[s..e]);
                pos = e;
            }
        }
    }
    let limit = if scratch.best_buf.bytes.is_empty() { 1 + fbm_slice.len() } else { scratch.best_buf.bytes.len() };
    if prev.len() >= 16 && (16..=MAX_VDICT_BYTES).contains(&next.len()) && limit >= 24
        && (scratch.best_buf.bytes.is_empty() || limit.saturating_mul(8) > next.len())
    {
        let mut best: Option<(usize, usize, usize, usize)> = None;
        for p_off in 0..=5usize {
            if p_off + 8 > prev.len() {
                break;
            }
            for n_off in 0..=5usize {
                if n_off + 8 > next.len() || (p_off == 0 && n_off == 0) {
                    continue;
                }
                if prev[p_off..p_off + 8] == next[n_off..n_off + 8] {
                    let head_match = 8
                        + prev[p_off + 8..]
                            .iter()
                            .zip(&next[n_off + 8..])
                            .take_while(|(a, b)| a == b)
                            .count();
                    let p_rem = prev.len() - (p_off + head_match);
                    let n_rem = next.len() - (n_off + head_match);
                    let tail_match = prev[prev.len() - p_rem..]
                        .iter()
                        .rev()
                        .zip(next[next.len() - n_rem..].iter().rev())
                        .take_while(|(a, b)| a == b)
                        .count();
                    let total_match = head_match + tail_match;
                    if total_match >= prev.len() / 2 && best.is_none_or(|b| total_match > b.2 + b.3) {
                        best = Some((p_off, n_off, head_match, tail_match));
                    }
                }
            }
        }
        if let Some((p_off, n_off, head_match, tail_match)) = best {
            scratch.ops.clear();
            if n_off > 0 {
                scratch.ops.push((false, 0, n_off));
            }
            scratch.ops.push((true, p_off, head_match));
            let mid_start = n_off + head_match;
            let mid_end = next.len() - tail_match;
            if mid_end > mid_start {
                scratch.ops.push((false, mid_start, mid_end - mid_start));
            }
            if tail_match > 0 {
                scratch.ops.push((true, prev.len() - tail_match, tail_match));
            }
            scratch.consider_shift(next, limit);
        }
    }
    let eff_limit = if scratch.best_buf.bytes.is_empty() { limit } else { scratch.best_buf.bytes.len() };
    let try_shifted = prev.len() >= 16
        && prev.len() <= (64 << 10)
        && next.len() >= 16
        && next.len() <= (64 << 10)
        && eff_limit >= 24
        && (scratch.best_buf.bytes.is_empty() || eff_limit.saturating_mul(8) > next.len());
    if try_shifted {
        const MIN_MATCH: usize = 6;
        let front = prev.iter().zip(next).take_while(|(a, b)| a == b).count();
        let rem_prev = prev.len() - front;
        let rem_next = next.len() - front;
        if rem_prev >= MIN_MATCH && rem_next >= MIN_MATCH {
            let mut table_bits = 7u32;
            while (1usize << table_bits) < rem_prev.saturating_mul(2) && table_bits < 14 {
                table_bits += 1;
            }
            let table_len = 1usize << table_bits;
            let mask = table_len - 1;
            if scratch.table.len() < table_len {
                scratch.table.resize(table_len, 0);
            }
            scratch.epoch = scratch.epoch.wrapping_add(1);
            if scratch.epoch == 0 {
                scratch.epoch = 1;
                scratch.table.fill(0);
            }
            let epoch_tag = u64::from(scratch.epoch) << 32;
            let hash6 = |s: &[u8]| -> usize {
                let w = u64::from(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
                    | (u64::from(u16::from_le_bytes([s[4], s[5]])) << 32);
                ((w.wrapping_mul(0x9e37_79b9_7f4a_7c15)) >> (64 - table_bits)) as usize & mask
            };
            let prev_end = prev.len() - MIN_MATCH;
            for p in front..=prev_end {
                let h = hash6(&prev[p..p + MIN_MATCH]);
                scratch.table[h] = epoch_tag | (p as u64);
            }
            scratch.ops.clear();
            if front > 0 {
                scratch.ops.push((true, 0, front));
            }
            let mut matched_bytes = front;
            let mut lit_start = front;
            let mut n_cur = front;
            let mut prev_pos = front;
            while n_cur + MIN_MATCH <= next.len() {
                let h = hash6(&next[n_cur..n_cur + MIN_MATCH]);
                let entry = scratch.table[h];
                let p = (entry & 0xffff_ffff) as usize;
                if (entry & !0xffff_ffff) == epoch_tag
                    && p >= prev_pos
                    && &prev[p..p + MIN_MATCH] == &next[n_cur..n_cur + MIN_MATCH]
                {
                    let mut p_s = p;
                    let mut n_s = n_cur;
                    while p_s > prev_pos && n_s > lit_start && prev[p_s - 1] == next[n_s - 1] {
                        p_s -= 1;
                        n_s -= 1;
                    }
                    let mut ml = (n_cur - n_s) + MIN_MATCH;
                    while n_s + ml < next.len() && p_s + ml < prev.len() && next[n_s + ml] == prev[p_s + ml] {
                        ml += 1;
                    }
                    if n_s > lit_start {
                        scratch.ops.push((false, lit_start, n_s - lit_start));
                    }
                    scratch.ops.push((true, p_s, ml));
                    matched_bytes += ml;
                    prev_pos = p_s + ml;
                    n_cur = n_s + ml;
                    lit_start = n_cur;
                } else {
                    n_cur += 1;
                }
            }
            if lit_start < next.len() {
                scratch.ops.push((false, lit_start, next.len() - lit_start));
            }
            if matched_bytes > front + MIN_MATCH {
                scratch.consider_shift(next, eff_limit);
            }
        }
    }
    if !scratch.best_buf.bytes.is_empty() {
        out.raw(&scratch.best_buf.bytes);
        return;
    }
    out.u8(1);
    out.raw(fbm_slice);
}

impl ChangeRun {
    pub fn new(first: Hour) -> ChangeRun {
        ChangeRun { first, groups: Vec::new(), keys: Vec::new(), marked: None, numbers: Deltas::default(), edits: Out::new() }
    }

    pub(crate) fn memory_bytes(&self) -> usize {
        self.groups.capacity() * size_of::<(Hour, u32)>()
            + self.keys.capacity() * size_of::<Ordinal>()
            + self.marked.as_ref().map_or(0, Vec::capacity)
            + self.numbers.memory_bytes()
            + self.edits.bytes.capacity()
    }

    pub fn first(&self) -> Hour {
        self.first
    }

    fn state(&self, at: usize) -> u8 {
        self.marked.as_ref().map_or(VALUE, |states| states[at])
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

    pub(crate) fn byte_edit_cost(now: &[u8], prior: Cell<'_>, edits: Option<&mut Out>) -> u64 {
        let before: &[u8] = match prior {
            Cell::Value(Value::Bytes(before)) => before,
            _ => &[],
        };
        let front = now.iter().zip(before).take_while(|(a, b)| a == b).count();
        let back = now[front..].iter().rev().zip(before[front..].iter().rev()).take_while(|(a, b)| a == b).count();
        let mid = &now[front..now.len() - back];
        if let Some(edits) = edits {
            edits.varint(front as u64);
            edits.varint(back as u64);
            edits.blob(mid);
        }
        (mid.len() as u64).saturating_add(crate::close::CloseRule::NUMBER_BYTES)
    }

    pub fn push(&mut self, hour: Hour, key: Ordinal, cell: Cell<'_>, prior: Cell<'_>) -> u64 {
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
        if state != VALUE {
            self.marked.get_or_insert_with(|| vec![VALUE; self.keys.len() - 1]);
        }
        if let Some(states) = &mut self.marked {
            states.push(state);
        }
        let (number, delta_cost) = match (cell, prior) {
            (Cell::Value(Value::Number(now)), Cell::Value(Value::Number(before))) => (now.wrapping_sub(before), crate::close::CloseRule::NUMBER_BYTES),
            (Cell::Value(Value::Number(now)), _) => (now, crate::close::CloseRule::NUMBER_BYTES),
            (Cell::Value(Value::Bytes(now)), prior) => (0, Self::byte_edit_cost(now, prior, Some(&mut self.edits))),
            (Cell::Missing(reason), _) => (crate::cell::reason_slot(reason), crate::close::CloseRule::NUMBER_BYTES),
            (Cell::Unrecorded | Cell::Absent, _) => return crate::close::CloseRule::NUMBER_BYTES,
        };
        self.numbers.push(number);
        delta_cost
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
            let mut numbers = self.numbers.iter();
            for &(hour, held) in &self.groups {
                for _ in 0..held {
                    let k = self.keys[idx] as usize;
                    let st = self.state(idx);
                    let val = if carries(st) {
                        let v = numbers.next().expect("a number per carrying change");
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
            let mut numbers = self.numbers.iter();
            for &(hour, held) in &self.groups {
                for _ in 0..held {
                    let st = self.state(idx);
                    let val = if carries(st) {
                        let v = numbers.next().expect("a number per carrying change");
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

        let scale_opt = delta_gcd_of(entries.iter().filter_map(|&(_, st, val)| (st == VALUE).then_some(val)));
        let scale_i128 = scale_opt.map(i128::from);
        let mut d1_size = 0usize;
        let mut d2_size = 0usize;
        let mut d1_scaled_size = scale_opt.map_or(usize::MAX, Out::varint_len);
        let mut d2_scaled_size = scale_opt.map_or(usize::MAX, Out::varint_len);
        let mut hd_size = 0usize;
        let mut hd_saved = 0usize;
        let mut hour_delta_ok = true;
        for &(_, start, len) in &key_spans {
            let mut prev_d1 = 0i64;
            let mut prev_sd1 = 0i64;
            let mut prev_val_h: Option<i64> = None;
            for &(h, st, val) in &entries[start..start + len] {
                if st == VALUE {
                    let u1 = ((val << 1) ^ (val >> 63)) as u64;
                    let d2 = val.wrapping_sub(prev_d1);
                    let u2 = ((d2 << 1) ^ (d2 >> 63)) as u64;
                    d1_size += Out::varint_len(u1);
                    d2_size += Out::varint_len(u2);
                    prev_d1 = val;
                    if let Some(s) = scale_i128 {
                        let sv = (i128::from(val) / s) as i64;
                        let su1 = ((sv << 1) ^ (sv >> 63)) as u64;
                        let sd2 = sv.wrapping_sub(prev_sd1);
                        let su2 = ((sd2 << 1) ^ (sd2 >> 63)) as u64;
                        d1_scaled_size = d1_scaled_size.saturating_add(Out::varint_len(su1));
                        d2_scaled_size = d2_scaled_size.saturating_add(Out::varint_len(su2));
                        prev_sd1 = sv;
                    }
                    let h_i64 = i64::from(h);
                    match prev_val_h {
                        Some(ph) => {
                            if val == h_i64 - ph {
                                hd_saved += 1;
                            } else {
                                hour_delta_ok = false;
                            }
                        }
                        None => hd_size += Out::varint_len(u1),
                    }
                    prev_val_h = Some(h_i64);
                } else if carries(st) {
                    let u1 = ((val << 1) ^ (val >> 63)) as u64;
                    let len1 = Out::varint_len(u1);
                    d1_size += len1;
                    d2_size += len1;
                    if scale_i128.is_some() {
                        d1_scaled_size = d1_scaled_size.saturating_add(len1);
                        d2_scaled_size = d2_scaled_size.saturating_add(len1);
                    }
                    hd_size += len1;
                    prev_d1 = 0;
                    prev_sd1 = 0;
                    prev_val_h = None;
                } else {
                    prev_d1 = 0;
                    prev_sd1 = 0;
                    prev_val_h = None;
                }
            }
        }
        let best_unscaled = d1_size.min(d2_size);
        let best_scaled = d1_scaled_size.min(d2_scaled_size);
        let use_hour_delta = hour_delta_ok && hd_saved > 0 && hd_size < best_unscaled && hd_size < best_scaled;
        let use_scaled = !use_hour_delta && scale_opt.is_some() && best_scaled < best_unscaled;
        let use_d2 = if use_scaled { d2_scaled_size < d1_scaled_size } else { !use_hour_delta && d2_size < d1_size };
        let mode = if use_hour_delta {
            RUN_KEY_MAJOR_HOUR_DELTA
        } else if use_scaled {
            if use_d2 { RUN_KEY_MAJOR_D2_SCALED } else { RUN_KEY_MAJOR_D1_SCALED }
        } else if use_d2 {
            RUN_KEY_MAJOR_D2
        } else {
            RUN_KEY_MAJOR_D1
        };
        out.u8(mode);
        if use_scaled {
            out.varint(scale_opt.expect("scale present"));
        }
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
                let mut prev_val_h: Option<i64> = None;
                for &(h, st, val) in &entries[start..start + len] {
                    if use_hour_delta {
                        if st == VALUE {
                            if prev_val_h.is_none() {
                                cb.zigzag(val);
                            }
                            prev_val_h = Some(i64::from(h));
                        } else if carries(st) {
                            prev_val_h = None;
                            cb.zigzag(val);
                        } else {
                            prev_val_h = None;
                        }
                    } else if st == VALUE {
                        let v = if use_scaled { (i128::from(val) / scale_i128.expect("scale")) as i64 } else { val };
                        if use_d2 {
                            cb.zigzag(v.wrapping_sub(prev_d1));
                            prev_d1 = v;
                        } else {
                            cb.zigzag(v);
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

    pub(crate) fn extract_numeric_events(&self) -> Vec<(Ordinal, Hour, u8, i64)> {
        let mut events = Vec::with_capacity(self.keys.len());
        let mut idx = 0usize;
        let mut numbers = self.numbers.iter();
        for &(hour, held) in &self.groups {
            for _ in 0..held {
                let ord = self.keys[idx];
                let st = self.state(idx);
                let val = if carries(st) {
                    let v = numbers.next().expect("a number per carrying change");
                    v
                } else {
                    0
                };
                events.push((ord, hour, st, val));
                idx += 1;
            }
        }
        in_key_order(&self.keys, events)
    }

    fn encode_key_major_bytes(&self, snapshot: Option<(&[u8], usize)>, out: &mut Out) -> bool {
        let count = self.keys.len();
        if count < 16 {
            return false;
        }
        let max_key = self.keys.iter().copied().max().unwrap_or(0) as usize;
        let num_chunks = max_key / CHUNK + 1;

        let mut fbm_spans: Vec<(u32, u32)> = Vec::new();
        {
            let mut er = Bytes::new(&self.edits.bytes);
            for at in 0..self.keys.len() {
                if self.state(at) == VALUE {
                    let start = er.at();
                    let (Ok(_), Ok(_), Ok(_)) = (er.count(), er.count(), er.blob()) else {
                        return false;
                    };
                    let len = er.at() - start;
                    let (Ok(s32), Ok(l32)) = (u32::try_from(start), u32::try_from(len)) else {
                        return false;
                    };
                    fbm_spans.push((s32, l32));
                }
            }
            if er.remaining() != 0 {
                return false;
            }
        }

        let mut flat: Vec<(Ordinal, Hour, u8, i64, u32, u32)> = Vec::with_capacity(count);
        let mut idx = 0usize;
        let mut numbers = self.numbers.iter();
        let mut fi = 0usize;
        for &(hour, held) in &self.groups {
            for _ in 0..held {
                let ord = self.keys[idx];
                let st = self.state(idx);
                let val = if carries(st) {
                    let v = numbers.next().expect("a number per carrying change");
                    v
                } else {
                    0
                };
                let (fs, fl) = if st == VALUE {
                    let sp = fbm_spans[fi];
                    fi += 1;
                    sp
                } else {
                    (0, 0)
                };
                flat.push((ord, hour, st, val, fs, fl));
                idx += 1;
            }
        }
        let flat = in_key_order(&self.keys, flat);

        let mut key_spans: Vec<(Ordinal, usize, usize)> = Vec::new();
        let mut pos = 0usize;
        while pos < flat.len() {
            let k = flat[pos].0;
            let start = pos;
            while pos < flat.len() && flat[pos].0 == k {
                pos += 1;
            }
            key_spans.push((k, start, pos - start));
        }
        let active_keys = key_spans.len();
        let has_snapshot = snapshot.is_some();
        if (!has_snapshot && count < active_keys.saturating_mul(2))
            || count < 4
            || num_chunks > active_keys.saturating_mul(2).max(16)
        {
            return false;
        }

        let mut snap_prior: Option<Prior> = None;
        if let Some((snap_raw, snap_keys)) = snapshot {
            let mut prior = Prior { kind: ColumnKind::Bytes, ..Prior::new() };
            let mut sb = Bytes::new(snap_raw);
            if prior.decode_snapshot_chunks(&mut sb, snap_keys, None).is_ok() && sb.remaining() == 0 {
                snap_prior = Some(prior);
            }
        }

        let mut sub_codec = BYTES_KM_FBM;
        let mut vdict_sorted: Vec<Vec<u8>> = Vec::new();
        let mut vdict_index: FastMap<Vec<u8>, u32> = FastMap::default();
        let mut sparse_scratch = SparseScratch::new();
        let mut sparse_cache = Out::new();
        let mut sparse_spans: Vec<(u32, u32)> = Vec::new();
        let mut sparse_cached = true;
        const SPARSE_CACHE_LIMIT: usize = 32 << 20;

        if let Some(ref prior) = snap_prior {
            let mut n_val = 0usize;
            let mut same_len_small = 0usize;
            let mut same_len_bytes = 0usize;
            let mut same_len_diff_bytes = 0usize;
            let mut fbm_bytes = 0usize;
            let mut sparse_est_bytes = 0usize;
            let mut vdict_alive = true;
            let mut vdict_set: FastMap<Vec<u8>, ()> = FastMap::default();
            let mut vdict_raw_bytes = 0usize;
            let mut cur_buf = Vec::new();
            let mut next_buf = Vec::new();
            let mut patch_tmp = Out::new();
            let mut replay_ok = true;

            'analyze: for &(kord, start, len) in &key_spans {
                cur_buf.clear();
                let k = kord as usize;
                if k < prior.states.len() && prior.states[k] == VALUE {
                    let (ps, pl) = prior.spans.get(prior.numbers[k] as usize).copied().unwrap_or((0, 0));
                    cur_buf.extend_from_slice(&prior.heap[ps as usize..(ps + pl) as usize]);
                }
                for &(_, _, st, _, fs, fl) in &flat[start..start + len] {
                    if st != VALUE {
                        cur_buf.clear();
                        continue;
                    }
                    let edit_slice = &self.edits.bytes[fs as usize..(fs + fl) as usize];
                    if !apply_fbm_slice(&cur_buf, edit_slice, &mut next_buf) {
                        replay_ok = false;
                        break 'analyze;
                    }
                    n_val += 1;
                    fbm_bytes += fl as usize;
                    if cur_buf.len() == next_buf.len() && (1..=MAX_TXOR_LEN).contains(&next_buf.len()) {
                        same_len_small += 1;
                        same_len_bytes += next_buf.len();
                        same_len_diff_bytes += cur_buf.iter().zip(&next_buf).filter(|(a, b)| a != b).count();
                    }
                    if sparse_cached {
                        let before = sparse_cache.bytes.len();
                        encode_sparse_patch(&cur_buf, &next_buf, edit_slice, &mut sparse_scratch, &mut sparse_cache);
                        let plen = sparse_cache.bytes.len() - before;
                        sparse_est_bytes += plen;
                        if sparse_cache.bytes.len() <= SPARSE_CACHE_LIMIT
                            && let (Ok(bs), Ok(pl)) = (u32::try_from(before), u32::try_from(plen))
                        {
                            sparse_spans.push((bs, pl));
                        } else {
                            sparse_cached = false;
                            sparse_cache.bytes = Vec::new();
                            sparse_spans = Vec::new();
                        }
                    } else {
                        patch_tmp.bytes.clear();
                        encode_sparse_patch(&cur_buf, &next_buf, edit_slice, &mut sparse_scratch, &mut patch_tmp);
                        sparse_est_bytes += patch_tmp.bytes.len();
                    }
                    if vdict_alive {
                        if !vdict_set.contains_key(&next_buf) {
                            vdict_raw_bytes += next_buf.len() + 2;
                            vdict_set.insert(next_buf.clone(), ());
                        }
                        if (n_val >= 256 && vdict_set.len().saturating_mul(2) > n_val) || vdict_raw_bytes > (32 << 20) {
                            vdict_alive = false;
                            vdict_set.clear();
                            vdict_set.shrink_to_fit();
                        }
                    }
                    std::mem::swap(&mut cur_buf, &mut next_buf);
                }
            }

            if replay_ok && n_val >= 4 {
                let txor_ok = n_val >= 16
                    && same_len_small.saturating_mul(10) >= n_val.saturating_mul(8)
                    && same_len_bytes > 0
                    && same_len_diff_bytes.saturating_mul(100) <= same_len_bytes.saturating_mul(35);
                let txor_est = if txor_ok {
                    same_len_diff_bytes.saturating_add(n_val.saturating_mul(2))
                } else {
                    usize::MAX
                };
                let mut vdict_est = usize::MAX;
                if n_val >= 16 && vdict_alive && !vdict_set.is_empty() && vdict_set.len().saturating_mul(2) < n_val {
                    vdict_sorted = vdict_set.into_keys().collect();
                    vdict_sorted.sort_unstable();
                    let mut dict_bytes = 0usize;
                    let mut prev: &[u8] = &[];
                    for v in &vdict_sorted {
                        let lcp = prev.iter().zip(v.iter()).take_while(|(a, b)| a == b).count();
                        dict_bytes += Out::varint_len(lcp as u64) + Out::varint_len((v.len() - lcp) as u64) + (v.len() - lcp);
                        prev = v;
                    }
                    let id_bytes = n_val.saturating_mul(Out::varint_len(vdict_sorted.len() as u64).min(2));
                    let total = dict_bytes.saturating_add(id_bytes);
                    if total < fbm_bytes.saturating_mul(92) / 100 {
                        vdict_est = total;
                    }
                }
                let sparse_est = if sparse_est_bytes < fbm_bytes.saturating_mul(92) / 100 {
                    sparse_est_bytes
                } else {
                    usize::MAX
                };
                let best = txor_est.min(vdict_est).min(sparse_est);
                if best < usize::MAX {
                    if vdict_est == best {
                        sub_codec = BYTES_KM_VDICT;
                        vdict_index.reserve(vdict_sorted.len());
                        for (i, v) in vdict_sorted.iter().enumerate() {
                            vdict_index.insert(v.clone(), i as u32);
                        }
                    } else if txor_est == best {
                        sub_codec = BYTES_KM_TXOR;
                        vdict_sorted.clear();
                    } else {
                        sub_codec = BYTES_KM_SPARSE;
                        vdict_sorted.clear();
                    }
                } else {
                    vdict_sorted.clear();
                }
            }
        }
        if sub_codec == BYTES_KM_FBM && count < active_keys.saturating_mul(2) {
            return false;
        }
        if sub_codec != BYTES_KM_SPARSE {
            sparse_cached = false;
            sparse_cache.bytes = Vec::new();
            sparse_spans = Vec::new();
        }

        out.u8(RUN_KEY_MAJOR_BYTES);
        out.u8(sub_codec);
        if sub_codec == BYTES_KM_VDICT {
            out.varint(vdict_sorted.len() as u64);
            let mut prev: &[u8] = &[];
            for v in &vdict_sorted {
                let lcp = prev.iter().zip(v.iter()).take_while(|(a, b)| a == b).count();
                out.varint(lcp as u64);
                out.blob(&v[lcp..]);
                prev = v;
            }
        }
        out.varint(num_chunks as u64);

        let mut chunk_bufs: Vec<(usize, Out)> = Vec::with_capacity(num_chunks);
        let mut span_pos = 0usize;
        let mut sparse_emit_idx = 0usize;
        let mut chunk_states = Vec::new();
        let mut cur_buf = Vec::new();
        let mut next_buf = Vec::new();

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
                for &(_, _, st, ..) in &flat[start..start + len] {
                    c_marked |= st != VALUE;
                    chunk_states.push(st);
                }
            }
            cb.u8(u8::from(c_marked));
            if c_marked {
                cb.plane(&chunk_states);
                for &(_, start, len) in chunk_keys {
                    for &(_, _, st, val, ..) in &flat[start..start + len] {
                        if st == State::Missing as u8 {
                            cb.zigzag(val);
                        }
                    }
                }
            }
            for &(_, start, len) in chunk_keys {
                let mut prev_h = i64::from(self.first);
                let mut prev_hd = 1i64;
                for &(_, h, ..) in &flat[start..start + len] {
                    let h_i64 = i64::from(h);
                    let hd = h_i64 - prev_h;
                    cb.zigzag(hd - prev_hd);
                    prev_h = h_i64;
                    prev_hd = hd;
                }
            }

            match sub_codec {
                BYTES_KM_FBM => {
                    for &(_, start, len) in chunk_keys {
                        for &(_, _, st, _, fs, fl) in &flat[start..start + len] {
                            if st == VALUE {
                                cb.raw(&self.edits.bytes[fs as usize..(fs + fl) as usize]);
                            }
                        }
                    }
                }
                BYTES_KM_VDICT => {
                    let prior = snap_prior.as_ref().expect("snapshot decoded");
                    for &(kord, start, len) in chunk_keys {
                        cur_buf.clear();
                        let k = kord as usize;
                        if k < prior.states.len() && prior.states[k] == VALUE {
                            let (ps, pl) = prior.spans.get(prior.numbers[k] as usize).copied().unwrap_or((0, 0));
                            cur_buf.extend_from_slice(&prior.heap[ps as usize..(ps + pl) as usize]);
                        }
                        let mut prev_id = 0i64;
                        for &(_, _, st, _, fs, fl) in &flat[start..start + len] {
                            if st != VALUE {
                                cur_buf.clear();
                                continue;
                            }
                            let edit_slice = &self.edits.bytes[fs as usize..(fs + fl) as usize];
                            apply_fbm_slice(&cur_buf, edit_slice, &mut next_buf);
                            let did = i64::from(*vdict_index.get(&next_buf).expect("value in dictionary"));
                            cb.zigzag(did - prev_id);
                            prev_id = did;
                            std::mem::swap(&mut cur_buf, &mut next_buf);
                        }
                    }
                }
                BYTES_KM_TXOR => {
                    let prior = snap_prior.as_ref().expect("snapshot decoded");
                    let mut tags = Vec::new();
                    let mut xor_lens = Vec::new();
                    let mut buckets: Vec<Vec<Vec<u8>>> = vec![Vec::new(); MAX_TXOR_LEN + 1];
                    let mut lits: Vec<Vec<u8>> = Vec::new();
                    for &(kord, start, len) in chunk_keys {
                        cur_buf.clear();
                        let k = kord as usize;
                        if k < prior.states.len() && prior.states[k] == VALUE {
                            let (ps, pl) = prior.spans.get(prior.numbers[k] as usize).copied().unwrap_or((0, 0));
                            cur_buf.extend_from_slice(&prior.heap[ps as usize..(ps + pl) as usize]);
                        }
                        for &(_, _, st, _, fs, fl) in &flat[start..start + len] {
                            if st != VALUE {
                                cur_buf.clear();
                                continue;
                            }
                            let edit_slice = &self.edits.bytes[fs as usize..(fs + fl) as usize];
                            apply_fbm_slice(&cur_buf, edit_slice, &mut next_buf);
                            if cur_buf.len() == next_buf.len() && (1..=MAX_TXOR_LEN).contains(&next_buf.len()) {
                                let ln = next_buf.len();
                                tags.push(0u8);
                                xor_lens.push(ln);
                                let xor: Vec<u8> = cur_buf.iter().zip(&next_buf).map(|(&a, &b)| a ^ b).collect();
                                buckets[ln].push(xor);
                            } else {
                                tags.push(1u8);
                                lits.push(next_buf.clone());
                            }
                            std::mem::swap(&mut cur_buf, &mut next_buf);
                        }
                    }
                    cb.raw(&tags);
                    for ln in xor_lens {
                        cb.varint(ln as u64);
                    }
                    for (ln, items) in buckets.iter().enumerate() {
                        if items.is_empty() {
                            continue;
                        }
                        for b in 0..ln {
                            for item in items {
                                cb.u8(item[b]);
                            }
                        }
                    }
                    for lit in lits {
                        cb.blob(&lit);
                    }
                }
                BYTES_KM_SPARSE => {
                    if sparse_cached {
                        for &(_, start, len) in chunk_keys {
                            for &(_, _, st, ..) in &flat[start..start + len] {
                                if st == VALUE {
                                    let (bs, pl) = sparse_spans[sparse_emit_idx];
                                    sparse_emit_idx += 1;
                                    cb.raw(&sparse_cache.bytes[bs as usize..(bs + pl) as usize]);
                                }
                            }
                        }
                    } else {
                        let prior = snap_prior.as_ref().expect("snapshot decoded");
                        for &(kord, start, len) in chunk_keys {
                            cur_buf.clear();
                            let k = kord as usize;
                            if k < prior.states.len() && prior.states[k] == VALUE {
                                let (ps, pl) = prior.spans.get(prior.numbers[k] as usize).copied().unwrap_or((0, 0));
                                cur_buf.extend_from_slice(&prior.heap[ps as usize..(ps + pl) as usize]);
                            }
                            for &(_, _, st, _, fs, fl) in &flat[start..start + len] {
                                if st != VALUE {
                                    cur_buf.clear();
                                    continue;
                                }
                                let edit_slice = &self.edits.bytes[fs as usize..(fs + fl) as usize];
                                apply_fbm_slice(&cur_buf, edit_slice, &mut next_buf);
                                encode_sparse_patch(&cur_buf, &next_buf, edit_slice, &mut sparse_scratch, &mut cb);
                                std::mem::swap(&mut cur_buf, &mut next_buf);
                            }
                        }
                    }
                }
                _ => unreachable!(),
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
        self.encode_with_snapshot(kind, last, None, out);
    }

    pub(crate) fn encode_with_snapshot(&self, kind: ColumnKind, _last: Hour, snapshot: Option<(&[u8], usize)>, out: &mut Out) {
        if kind == ColumnKind::Number && self.encode_key_major(out) {
            return;
        }
        if kind == ColumnKind::Bytes && self.encode_key_major_bytes(snapshot, out) {
            return;
        }
        out.u8(RUN_HOUR_MAJOR);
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
        if let Some(states) = &self.marked {
            out.u8(1);
            out.plane(states);
        } else {
            out.u8(0);
        }
        let deltas: Vec<i64> = self.numbers.iter().collect();
        let packed_size = Out::pack_signed_size(&deltas);
        let d1_size = Out::zigzag_varint_size(&deltas);
        if kind == ColumnKind::Number && !deltas.is_empty() {
            let mut d2_nums = Vec::with_capacity(deltas.len());
            let mut prev: FastMap<Ordinal, i64> = FastMap::default();
            let mut numbers = self.numbers.iter();
            for i in 0..self.keys.len() {
                let st = self.state(i);
                let ord = self.keys[i];
                if carries(st) {
                    let v = numbers.next().expect("a number per carrying change");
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
                out.pack_zigzag_varint(&deltas);
            } else {
                out.u8(NUM_PACKED);
                out.pack_signed(&deltas);
            }
        } else if d1_size < packed_size {
            out.u8(NUM_VARINT_D1);
            out.pack_zigzag_varint(&deltas);
        } else {
            out.u8(NUM_PACKED);
            out.pack_signed(&deltas);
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
        let value_edits = self.marked.as_ref().map_or(self.keys.len(), |states| states.iter().filter(|&&s| s == VALUE).count());
        if value_edits >= 4 {
            let mut reader = Bytes::new(&self.edits.bytes);
            let mut dict_map: FastMap<&[u8], u64> = FastMap::default();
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
        let mut vals = Vec::with_capacity(CHUNK);
        for at in range {
            if plain || carries(states[at]) {
                if states[at] == VALUE {
                    let (offset, len) = spans[at];
                    let start = offset as usize;
                    vals.push((&heap[start..start + len as usize], lengths.len()));
                    lengths.push(i64::from(len));
                } else {
                    lengths.push(missing.get(&(at as Ordinal)).map_or(0, |id| reason_slot(*id)));
                }
            }
        }
        write_snapshot_bytes_chunk(&mut part, 0, &lengths, &vals);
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
        let numbered = range.filter(|&at| plain || carries(states[at]));
        match kind {
            ColumnKind::Number => {
                let dense: Vec<i64> = numbered.map(|at| numbers[at]).collect();
                let num_flag = write_snapshot_nums(&mut part, &dense);
                part.bytes[0] |= num_flag;
            }
            ColumnKind::Bytes => {
                let mut lengths = Vec::with_capacity(CHUNK);
                let mut vals = Vec::with_capacity(CHUNK);
                for at in numbered {
                    if states[at] == VALUE {
                        vals.push((values[at].as_slice(), lengths.len()));
                        lengths.push(values[at].len() as i64);
                    } else {
                        lengths.push(numbers[at]);
                    }
                }
                write_snapshot_bytes_chunk(&mut part, 0, &lengths, &vals);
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
        let mut vals = Vec::with_capacity(pos - start_pos);
        for &(_, st, meta, bytes) in &sorted[start_pos..pos] {
            if plain || carries(st) {
                if st == VALUE {
                    vals.push((bytes, lengths.len()));
                    lengths.push(bytes.len() as i64);
                } else {
                    lengths.push(meta);
                }
            }
        }
        write_snapshot_bytes_chunk(&mut part, 0, &lengths, &vals);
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
        let mut vals = Vec::with_capacity(states.len());
        for (at, &st) in states.iter().enumerate() {
            if plain || carries(st) {
                if st == VALUE {
                    let (offset, len) = spans[at];
                    let s = offset as usize;
                    vals.push((&heap[s..s + len as usize], self.scratch.len()));
                    self.scratch.push(i64::from(len));
                } else {
                    let key = base_local + at as u16;
                    self.scratch.push(missing.get(&key).map_or(0, |id| reason_slot(*id)));
                }
            }
        }
        write_snapshot_bytes_chunk(&mut self.body, start, &self.scratch, &vals);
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
        let mut vals = Vec::with_capacity(entries.len());
        for &(_, st, meta, bytes) in entries {
            if plain || carries(st) {
                if st == VALUE {
                    vals.push((bytes, self.scratch.len()));
                    self.scratch.push(bytes.len() as i64);
                } else {
                    self.scratch.push(meta);
                }
            }
        }
        write_snapshot_bytes_chunk(&mut self.body, start, &self.scratch, &vals);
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
    run.encode_with_snapshot(kind, last, Some((snapshot, keys)), &mut run_out);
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
    let (header, run_bytes) = encode_epoch_parts(kind, first, last, keys, &snapshot, run);
    let hdr_len = header.len();
    let snap_len = snapshot.len();
    snapshot.reserve_exact(hdr_len + run_bytes.len());
    snapshot.resize(snap_len + hdr_len, 0);
    snapshot.copy_within(..snap_len, hdr_len);
    snapshot[..hdr_len].copy_from_slice(&header);
    snapshot.extend_from_slice(&run_bytes);
    snapshot
}

pub(crate) fn encode_epoch_parts(kind: ColumnKind, first: Hour, last: Hour, keys: usize, snapshot: &[u8], run: &ChangeRun) -> (Vec<u8>, Vec<u8>) {
    let mut run_out = Out::new();
    run.encode_with_snapshot(kind, last, Some((snapshot, keys)), &mut run_out);
    let mut header = Out::new();
    header.u8(SectionKind::Epoch.tag());
    header.u8(kind.tag());
    header.zigzag(i64::from(first));
    header.varint((last - first) as u64);
    header.varint(keys as u64);
    header.varint(run.len() as u64);
    header.varint(snapshot.len() as u64);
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
    let (kind, after, through, start, count, snap_info) = if head {
        let mut bytes = open_section(SectionKind::Epoch, raw)?;
        let kind = ColumnKind::from_tag(bytes.u8()?).ok_or_else(|| Refused::damaged("an epoch", "names an unknown column kind"))?;
        let first = bytes.hour()?;
        let through = Hour::try_from(i64::from(first) + i64::from(bytes.varint_u32()?)).map_err(|_| Refused::damaged("an epoch", "ends out of range"))?;
        let keys_n = bytes.count()?;
        let count = bytes.count()?;
        let snap_len = bytes.count()?;
        let snap_start = bytes.at();
        bytes.raw(snap_len)?;
        (kind, first, through, bytes.at(), count, Some((snap_start..bytes.at(), keys_n)))
    } else {
        let mut bytes = open_section(SectionKind::EpochPart, raw)?;
        let kind = ColumnKind::from_tag(bytes.u8()?).ok_or_else(|| Refused::damaged("an epoch's part", "names an unknown column kind"))?;
        let after = bytes.hour()?;
        let through = Hour::try_from(i64::from(after) + i64::from(bytes.varint_u32()?)).map_err(|_| Refused::damaged("an epoch's part", "ends out of range"))?;
        let count = bytes.count()?;
        (kind, after, through, bytes.at(), count, None)
    };
    let mut parsed = Run::default();
    parsed.parse(raw, kind, PartHead { start, after, through, count }, None)?;
    let groups = parsed.groups.iter().map(|&(hour, held)| (hour, held as u32)).collect();
    let keys = std::mem::take(&mut parsed.ordinals);
    let marked = parsed.planed.then(|| std::mem::take(&mut parsed.states));
    let numbers = parsed.numbers.iter().copied().collect();
    let edits = match parsed.bytes_mode {
        BytesEditMode::Inline => Out { bytes: std::mem::take(&mut parsed.edits) },
        BytesEditMode::Dict => {
            let mut expanded = Out::new();
            for i in 0..parsed.dict_ids.len() {
                let (ds, dl) = parsed.dict_spans[parsed.dict_ids[i] as usize];
                expanded.varint(parsed.dict_fronts[i]);
                expanded.varint(parsed.dict_backs[i]);
                expanded.blob(&parsed.dict_blob[ds as usize..(ds + dl) as usize]);
            }
            expanded
        }
        BytesEditMode::KmFbm => {
            let mut expanded = Out::new();
            for &(es, el) in &parsed.km_spans {
                expanded.raw(&parsed.edits[es as usize..(es + el) as usize]);
            }
            expanded
        }
        BytesEditMode::KmVdict | BytesEditMode::KmTxor | BytesEditMode::KmSparse => {
            let (snap_range, snap_keys) = snap_info.ok_or_else(|| Refused::damaged("an epoch's part", "uses a head-only bytes codec"))?;
            let mut prior = Prior { kind: ColumnKind::Bytes, ..Prior::new() };
            let mut sb = Bytes::new(&raw[snap_range]);
            prior.decode_snapshot_chunks(&mut sb, snap_keys, None)?;
            sb.finish("an epoch's snapshot")?;
            let mut expanded = Out::new();
            let mut next_buf = Vec::new();
            let mode = parsed.bytes_mode;
            for i in 0..count {
                let k = keys[i] as usize;
                let st = marked.as_ref().map_or(VALUE, |states| states[i]);
                if k >= prior.numbers.len() {
                    prior.numbers.resize(k + 1, 0);
                    prior.states.resize(k + 1, ABSENT);
                }
                let (old_start, old_len) = if prior.states[k] == VALUE {
                    prior.spans.get(prior.numbers[k] as usize).copied().unwrap_or((0, 0))
                } else {
                    (0, 0)
                };
                if st == VALUE {
                    let prev = &prior.heap[old_start as usize..(old_start + old_len) as usize];
                    apply_bytes_value(mode, &mut parsed, prev, &mut next_buf)?;
                    let front = next_buf.iter().zip(prev).take_while(|(a, b)| a == b).count();
                    let back = next_buf[front..].iter().rev().zip(prev[front..].iter().rev()).take_while(|(a, b)| a == b).count();
                    expanded.varint(front as u64);
                    expanded.varint(back as u64);
                    expanded.blob(&next_buf[front..next_buf.len() - back]);
                    if prior.states[k] == VALUE {
                        prior.dead = prior.dead.saturating_add(old_len as usize);
                    }
                    let begin = prior.heap.len();
                    prior.heap.extend_from_slice(&next_buf);
                    prior.spans.push((begin as u32, next_buf.len() as u32));
                    prior.numbers[k] = (prior.spans.len() - 1) as i64;
                    prior.states[k] = VALUE;
                    if prior.dead >= 64 * 1024 && prior.dead.saturating_mul(2) > prior.heap.len() {
                        prior.compact();
                    }
                } else {
                    if prior.states[k] == VALUE {
                        prior.dead = prior.dead.saturating_add(old_len as usize);
                    }
                    prior.states[k] = st;
                }
            }
            expanded
        }
    };
    Ok(StoredRun { kind, after, through, run: ChangeRun { first: after, groups, keys, marked, numbers, edits } })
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
            for at in 0..keep {
                if self.state(at) == VALUE {
                    edits.count()?;
                    edits.count()?;
                    edits.blob()?;
                }
            }
            self.edits.bytes.truncate(edits.at());
        }
        self.groups.pop();
        self.keys.truncate(keep);
        if let Some(states) = &mut self.marked {
            states.truncate(keep);
        }
        self.numbers.truncate(self.marked.as_ref().map_or(keep, |states| states.iter().filter(|&&state| carries(state)).count()));
        Ok(true)
    }

    pub(crate) fn append(&mut self, later: ChangeRun) {
        let held = self.keys.len();
        self.groups.extend(later.groups);
        self.keys.extend(later.keys);
        if self.marked.is_some() || later.marked.is_some() {
            let states = self.marked.get_or_insert_with(|| vec![VALUE; held]);
            match later.marked {
                Some(later) => states.extend(later),
                None => states.resize(self.keys.len(), VALUE),
            }
        }
        self.numbers.append(later.numbers);
        self.edits.bytes.extend(later.edits.bytes);
    }
}

pub(crate) struct ParsedNumberPart {
    pub through: Hour,
    pub count: usize,
    pub groups: Vec<(Hour, usize)>,
    pub ordinals: Vec<Ordinal>,
    pub states: Option<Vec<u8>>,
    pub numbers: Vec<i64>,
}

pub(crate) fn parse_number_part_n(raw: &[u8], prev_through: Hour) -> Result<ParsedNumberPart, Refused> {
    let mut bytes = open_section(SectionKind::EpochPart, raw)?;
    let part_kind = ColumnKind::from_tag(bytes.u8()?).ok_or_else(|| Refused::damaged("an epoch's part", "names an unknown column kind"))?;
    let after = bytes.hour()?;
    let span = bytes.varint_u32()?;
    let through = Hour::try_from(i64::from(after) + i64::from(span)).map_err(|_| Refused::damaged("an epoch's part", "ends out of range"))?;
    let count = bytes.count()?;
    if part_kind != ColumnKind::Number || after != prev_through || count > bytes.remaining().saturating_mul(8) {
        return Err(Refused::damaged("an epoch's part", format!("does not continue from hour {prev_through}")));
    }
    let head = PartHead { start: bytes.at(), after, through, count };
    let mut run = Run::default();
    run.parse(raw, ColumnKind::Number, head, None)?;
    Ok(ParsedNumberPart {
        through,
        count,
        groups: run.groups,
        ordinals: run.ordinals,
        states: run.planed.then_some(run.states),
        numbers: run.numbers,
    })
}
