use crate::bits::{Bytes, plane_bytes};
use crate::bundle::MAX_BUNDLE_COLS;
use crate::cell::{Birth, Cell, ColumnKind, OPTIONAL_NONE, State, Value};
use crate::envelope::{SectionKind, open_section};
use crate::epoch::{
    CHUNK, EpochSink, RUN_KEY_MAJOR_D1, RUN_KEY_MAJOR_D1_SCALED, RUN_KEY_MAJOR_D2, RUN_KEY_MAJOR_D2_SCALED, RUN_KEY_MAJOR_HOUR_DELTA,
};
use crate::ids::{Hour, Ordinal};
use crate::refused::Refused;

const VALUE: u8 = State::Value as u8;
const MISSING: u8 = State::Missing as u8;
const ABSENT: u8 = State::Absent as u8;

const COL_MODE_D2: u8 = 1;
const COL_MODE_HOUR_DELTA: u8 = 2;
const COL_MODE_D1_SCALED: u8 = 3;
const COL_MODE_D2_SCALED: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactMap {
    Plain(u8),
    Alive(Hour),
    Optional32,
}

impl CompactMap {
    #[inline]
    pub fn width(self) -> u8 {
        match self {
            Self::Plain(w) => w,
            Self::Alive(_) | Self::Optional32 => 4,
        }
    }
}

#[inline]
fn map_cell(map: CompactMap, st: u8, num: i64) -> Result<Option<(u8, u64)>, Refused> {
    if st == MISSING {
        return Ok(None);
    }
    if st != VALUE {
        return Ok(Some((st, 0)));
    }
    match map {
        CompactMap::Plain(w) => Ok(Some((VALUE, mask_word(w, num as u64)))),
        CompactMap::Alive(run_first) => match Birth::from_number(num, run_first) {
            Some(Birth::At(h)) => Ok(Some((VALUE, u64::from(h as u32)))),
            Some(Birth::BeforeStretch) => Ok(Some((VALUE, u64::from(run_first as u32)))),
            None => Err(Refused::damaged("an epoch", format!("an alive value ({num}) names no birth"))),
        },
        CompactMap::Optional32 => {
            if num == OPTIONAL_NONE {
                Ok(Some((MISSING, 0)))
            } else {
                Ok(Some((VALUE, u64::from(num as u32))))
            }
        }
    }
}

#[inline]
fn carries(state: u8) -> bool {
    state <= MISSING
}

#[inline]
fn mask_word(width: u8, v: u64) -> u64 {
    match width {
        1 => v & 0xff,
        2 => v & 0xffff,
        4 => v & 0xffff_ffff,
        _ => v,
    }
}

#[derive(Clone, Debug)]
pub enum CompactVals {
    One(Vec<u8>),
    Two(Vec<u16>),
    Four(Vec<u32>),
    Eight(Vec<u64>),
}

impl CompactVals {
    fn zeroed(width: u8, len: usize) -> Self {
        match width {
            1 => Self::One(vec![0; len]),
            2 => Self::Two(vec![0; len]),
            4 => Self::Four(vec![0; len]),
            _ => Self::Eight(vec![0; len]),
        }
    }

    fn from_snapshot(width: u8, states: &[u8], numbers: &[i64]) -> Self {
        let len = states.len();
        match width {
            1 => {
                let mut out = Vec::with_capacity(len);
                for (&st, &n) in states.iter().zip(numbers) {
                    out.push(if st == VALUE { n as u8 } else { 0 });
                }
                Self::One(out)
            }
            2 => {
                let mut out = Vec::with_capacity(len);
                for (&st, &n) in states.iter().zip(numbers) {
                    out.push(if st == VALUE { n as u16 } else { 0 });
                }
                Self::Two(out)
            }
            4 => {
                let mut out = Vec::with_capacity(len);
                for (&st, &n) in states.iter().zip(numbers) {
                    out.push(if st == VALUE { n as u32 } else { 0 });
                }
                Self::Four(out)
            }
            _ => {
                let mut out = Vec::with_capacity(len);
                for (&st, &n) in states.iter().zip(numbers) {
                    out.push(if st == VALUE { n as u64 } else { 0 });
                }
                Self::Eight(out)
            }
        }
    }

    fn from_snapshot_mapped(map: CompactMap, states: &mut [u8], numbers: &[i64]) -> Result<Self, Refused> {
        let len = states.len();
        match map {
            CompactMap::Plain(w) => Ok(Self::from_snapshot(w, states, numbers)),
            CompactMap::Alive(run_first) => {
                let mut out = Vec::with_capacity(len);
                for (st, &n) in states.iter_mut().zip(numbers) {
                    if *st == VALUE {
                        let h = match Birth::from_number(n, run_first) {
                            Some(Birth::At(h)) => h as u32,
                            Some(Birth::BeforeStretch) => run_first as u32,
                            None => return Err(Refused::damaged("an epoch", format!("an alive value ({n}) names no birth"))),
                        };
                        out.push(h);
                    } else {
                        out.push(0);
                    }
                }
                Ok(Self::Four(out))
            }
            CompactMap::Optional32 => {
                let mut out = Vec::with_capacity(len);
                for (st, &n) in states.iter_mut().zip(numbers) {
                    if *st == VALUE && n == OPTIONAL_NONE {
                        *st = MISSING;
                        out.push(0);
                    } else if *st == VALUE {
                        out.push(n as u32);
                    } else {
                        out.push(0);
                    }
                }
                Ok(Self::Four(out))
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct RawCompactEpoch {
    pub first: Hour,
    pub last: Hour,
    pub through: Hour,
    pub snap_keys: usize,
    pub keys_count: usize,
    pub changes_count: usize,
    pub snap_vals: CompactVals,
    pub snap_states: Option<Vec<u8>>,
    pub hour_offsets: Vec<u32>,
    pub keys: Vec<u16>,
    pub xor_vals: CompactVals,
    pub xor_states: Option<Vec<u8>>,
}

impl RawCompactEpoch {
    pub(crate) fn extend_last(&mut self, entry_last: Hour) {
        if entry_last <= self.last {
            return;
        }
        let span = (i64::from(entry_last) - i64::from(self.first)) as usize;
        if span <= usize::from(u16::MAX) && span + 2 > self.hour_offsets.len() {
            let total = self.keys.len() as u32;
            self.hour_offsets.resize(span + 2, total);
            self.last = entry_last;
        }
    }
}

struct SnapCapture {
    numbers: Vec<i64>,
    states: Vec<u8>,
    has_missing: bool,
}

impl SnapCapture {
    fn new(keys: usize) -> Self {
        Self { numbers: vec![0; keys], states: vec![ABSENT; keys], has_missing: false }
    }
}

impl EpochSink for SnapCapture {
    fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, _keys: usize, _changes: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn snapshot(&mut self, ordinal: Ordinal, cell: Cell<'_>) -> Result<(), Refused> {
        let ord = ordinal as usize;
        if ord >= self.states.len() {
            return Ok(());
        }
        match cell {
            Cell::Value(Value::Number(n)) => {
                self.states[ord] = VALUE;
                self.numbers[ord] = n;
            }
            Cell::Missing(_) => {
                self.has_missing = true;
                self.states[ord] = MISSING;
                self.numbers[ord] = 0;
            }
            Cell::Unrecorded => {
                self.states[ord] = State::Unrecorded as u8;
                self.numbers[ord] = 0;
            }
            Cell::Absent => {
                self.states[ord] = ABSENT;
                self.numbers[ord] = 0;
            }
            Cell::Value(Value::Bytes(_)) => {
                self.has_missing = true;
            }
        }
        Ok(())
    }

    fn snapshot_absent(&mut self, from: Ordinal, count: usize) -> Result<(), Refused> {
        let start = from as usize;
        let end = start.saturating_add(count).min(self.states.len());
        self.states[start..end].fill(ABSENT);
        self.numbers[start..end].fill(0);
        Ok(())
    }

    fn snapshot_numbers(&mut self, states: &[u8], numbers: &[i64]) -> Result<(), Refused> {
        let n = states.len().min(self.states.len());
        self.states[..n].copy_from_slice(&states[..n]);
        self.numbers[..n].copy_from_slice(&numbers[..n]);
        if states[..n].contains(&MISSING) {
            self.has_missing = true;
        }
        Ok(())
    }

    fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn change(&mut self, _hour: Hour, _ordinal: Ordinal, _cell: Cell<'_>) -> Result<(), Refused> {
        Ok(())
    }

    fn end(&mut self, _last: Hour) -> Result<(), Refused> {
        Ok(())
    }
}

fn scatter_compact(
    first: Hour,
    through: Hour,
    snap_keys: usize,
    changes_count: usize,
    map: CompactMap,
    mut snap_states_in: Vec<u8>,
    mut snap_numbers_in: Vec<i64>,
    chunk_events: Vec<(Vec<(u16, u16, u8, u64)>, bool)>,
) -> Result<RawCompactEpoch, Refused> {
    let width = map.width();
    let span = (i64::from(through) - i64::from(first)).max(0) as usize;
    let mut counts = vec![0u32; span + 1];
    let mut total = 0usize;
    let mut any_state_xor = false;
    let mut keys_count = snap_keys;
    for (evs, has_st) in &chunk_events {
        any_state_xor |= *has_st;
        total += evs.len();
        for &(hoff, k, ..) in evs {
            counts[hoff as usize] += 1;
            let need = usize::from(k) + 1;
            if need > keys_count {
                keys_count = need;
            }
        }
    }
    if keys_count > snap_states_in.len() {
        snap_states_in.resize(keys_count, ABSENT);
        snap_numbers_in.resize(keys_count, 0);
    }
    let mut hour_offsets = vec![0u32; span + 2];
    let mut acc = 0u32;
    for d in 0..=span {
        hour_offsets[d] = acc;
        acc += counts[d];
    }
    hour_offsets[span + 1] = acc;
    let mut write_pos = hour_offsets[..=span].to_vec();
    let mut keys = vec![0u16; total];
    let mut xor_vals = CompactVals::zeroed(width, total);
    let mut xor_states = any_state_xor.then(|| vec![0u8; total]);
    match (&mut xor_vals, &mut xor_states) {
        (CompactVals::One(dst), None) => {
            for (evs, _) in chunk_events {
                for (hoff, k, _, xv) in evs {
                    let p = write_pos[hoff as usize] as usize;
                    write_pos[hoff as usize] = (p + 1) as u32;
                    keys[p] = k;
                    dst[p] = xv as u8;
                }
            }
        }
        (CompactVals::One(dst), Some(xs)) => {
            for (evs, _) in chunk_events {
                for (hoff, k, xst, xv) in evs {
                    let p = write_pos[hoff as usize] as usize;
                    write_pos[hoff as usize] = (p + 1) as u32;
                    keys[p] = k;
                    dst[p] = xv as u8;
                    xs[p] = xst;
                }
            }
        }
        (CompactVals::Two(dst), None) => {
            for (evs, _) in chunk_events {
                for (hoff, k, _, xv) in evs {
                    let p = write_pos[hoff as usize] as usize;
                    write_pos[hoff as usize] = (p + 1) as u32;
                    keys[p] = k;
                    dst[p] = xv as u16;
                }
            }
        }
        (CompactVals::Two(dst), Some(xs)) => {
            for (evs, _) in chunk_events {
                for (hoff, k, xst, xv) in evs {
                    let p = write_pos[hoff as usize] as usize;
                    write_pos[hoff as usize] = (p + 1) as u32;
                    keys[p] = k;
                    dst[p] = xv as u16;
                    xs[p] = xst;
                }
            }
        }
        (CompactVals::Four(dst), None) => {
            for (evs, _) in chunk_events {
                for (hoff, k, _, xv) in evs {
                    let p = write_pos[hoff as usize] as usize;
                    write_pos[hoff as usize] = (p + 1) as u32;
                    keys[p] = k;
                    dst[p] = xv as u32;
                }
            }
        }
        (CompactVals::Four(dst), Some(xs)) => {
            for (evs, _) in chunk_events {
                for (hoff, k, xst, xv) in evs {
                    let p = write_pos[hoff as usize] as usize;
                    write_pos[hoff as usize] = (p + 1) as u32;
                    keys[p] = k;
                    dst[p] = xv as u32;
                    xs[p] = xst;
                }
            }
        }
        (CompactVals::Eight(dst), None) => {
            for (evs, _) in chunk_events {
                for (hoff, k, _, xv) in evs {
                    let p = write_pos[hoff as usize] as usize;
                    write_pos[hoff as usize] = (p + 1) as u32;
                    keys[p] = k;
                    dst[p] = xv;
                }
            }
        }
        (CompactVals::Eight(dst), Some(xs)) => {
            for (evs, _) in chunk_events {
                for (hoff, k, xst, xv) in evs {
                    let p = write_pos[hoff as usize] as usize;
                    write_pos[hoff as usize] = (p + 1) as u32;
                    keys[p] = k;
                    dst[p] = xv;
                    xs[p] = xst;
                }
            }
        }
    }
    let snap_vals = CompactVals::from_snapshot_mapped(map, &mut snap_states_in, &snap_numbers_in)?;
    let snap_states = (!snap_states_in.iter().all(|&s| s == VALUE)).then_some(snap_states_in);
    Ok(RawCompactEpoch {
        first,
        last: through,
        through,
        snap_keys,
        keys_count,
        changes_count,
        snap_vals,
        snap_states,
        hour_offsets,
        keys,
        xor_vals,
        xor_states,
    })
}

pub(crate) struct CompactBuilder {
    pub first: Hour,
    pub through: Hour,
    pub snap_keys: usize,
    pub part0_changes: usize,
    pub total_changes: usize,
    map: CompactMap,
    snap_states: Vec<u8>,
    snap_numbers: Vec<i64>,
    end_states: Vec<u8>,
    end_numbers: Vec<i64>,
    chunks: Vec<(Vec<(u16, u16, u8, u64)>, bool)>,
}

impl CompactBuilder {
    fn new(
        first: Hour,
        through: Hour,
        snap_keys: usize,
        part0_changes: usize,
        map: CompactMap,
        snap_states: Vec<u8>,
        snap_numbers: Vec<i64>,
        need_end: bool,
        end_updates: &[Vec<(u16, u8, i64)>],
        chunks: Vec<(Vec<(u16, u16, u8, u64)>, bool)>,
    ) -> Self {
        let (end_states, end_numbers) = if need_end {
            let mut max_len = snap_states.len();
            for list in end_updates {
                for &(k, _, _) in list {
                    let need = usize::from(k) + 1;
                    if need > max_len {
                        max_len = need;
                    }
                }
            }
            let mut es = snap_states.clone();
            let mut en = snap_numbers.clone();
            if max_len > es.len() {
                es.resize(max_len, ABSENT);
                en.resize(max_len, 0);
            }
            for list in end_updates {
                for &(k, st, num) in list {
                    es[usize::from(k)] = st;
                    en[usize::from(k)] = num;
                }
            }
            (es, en)
        } else {
            (Vec::new(), Vec::new())
        };
        Self {
            first,
            through,
            snap_keys,
            part0_changes,
            total_changes: part0_changes,
            map,
            snap_states,
            snap_numbers,
            end_states,
            end_numbers,
            chunks,
        }
    }

    pub(crate) fn append_part_n(&mut self, raw: &[u8], expected_through: Hour, expected_count: usize) -> Result<bool, Refused> {
        let parsed = crate::epoch::parse_number_part_n(raw, self.through)?;
        if parsed.through != expected_through || parsed.count != expected_count {
            return Err(Refused::damaged("an epoch", format!("differs from its directory entry at hour {}", self.first)));
        }
        let span = i64::from(parsed.through) - i64::from(self.first);
        if span < 0 || span > i64::from(u16::MAX) {
            return Ok(false);
        }
        let mut evs = Vec::with_capacity(parsed.count);
        let mut any_st = false;
        let mut at = 0usize;
        let mut ni = 0usize;
        let first_i64 = i64::from(self.first);
        for &(hour, grp_count) in &parsed.groups {
            let hoff = (i64::from(hour) - first_i64) as u16;
            for _ in 0..grp_count {
                let ord = parsed.ordinals[at];
                if ord > u32::from(u16::MAX) {
                    return Ok(false);
                }
                let st = parsed.states.as_ref().map_or(VALUE, |s| s[at]);
                at += 1;
                let raw_v = if carries(st) {
                    let v = parsed.numbers[ni];
                    ni += 1;
                    v
                } else {
                    0
                };
                if st == MISSING {
                    return Ok(false);
                }
                let ki = ord as usize;
                if ki >= self.end_states.len() {
                    self.end_states.resize(ki + 1, ABSENT);
                    self.end_numbers.resize(ki + 1, 0);
                }
                let cur_st = self.end_states[ki];
                let cur_num = self.end_numbers[ki];
                let new_num = if st == VALUE && cur_st == VALUE {
                    cur_num.wrapping_add(raw_v)
                } else if st == VALUE {
                    raw_v
                } else {
                    0
                };
                let Some((cur_mst, cur_mword)) = map_cell(self.map, cur_st, cur_num)? else {
                    return Ok(false);
                };
                let Some((new_mst, new_mword)) = map_cell(self.map, st, new_num)? else {
                    return Ok(false);
                };
                let xv = cur_mword ^ new_mword;
                let xst = cur_mst ^ new_mst;
                if xv != 0 || xst != 0 {
                    evs.push((hoff, ord as u16, xst, xv));
                    any_st |= xst != 0;
                }
                self.end_states[ki] = st;
                self.end_numbers[ki] = new_num;
            }
        }
        if !evs.is_empty() {
            self.chunks.push((evs, any_st));
        }
        self.through = parsed.through;
        self.total_changes += parsed.count;
        Ok(true)
    }

    pub(crate) fn finish(self, entry_last: Hour) -> Result<RawCompactEpoch, Refused> {
        let mut raw = scatter_compact(
            self.first,
            self.through,
            self.snap_keys,
            self.total_changes,
            self.map,
            self.snap_states,
            self.snap_numbers,
            self.chunks,
        )?;
        raw.extend_last(entry_last);
        Ok(raw)
    }
}

pub(crate) fn build_epoch_compact_part0(raw: &[u8], map: CompactMap, need_end: bool) -> Result<Option<CompactBuilder>, Refused> {
    let bad = |detail: &'static str| Refused::damaged("an epoch", detail);
    let mut bytes = open_section(SectionKind::Epoch, raw)?;
    let kind = ColumnKind::from_tag(bytes.u8()?).ok_or_else(|| bad("names an unknown column kind"))?;
    if kind != ColumnKind::Number {
        return Ok(None);
    }
    let first = bytes.hour()?;
    let span = bytes.varint_u32()?;
    if span == 0 || span > u32::from(u16::MAX) {
        return Ok(None);
    }
    let through = Hour::try_from(i64::from(first) + i64::from(span)).map_err(|_| bad("ends out of range"))?;
    let keys = bytes.count()?;
    if keys > usize::from(u16::MAX) {
        return Ok(None);
    }
    let count = bytes.count()?;
    let snapshot_bytes = bytes.count()?;
    if keys > snapshot_bytes.saturating_mul(CHUNK).saturating_add(CHUNK) || count > bytes.remaining().saturating_mul(8) {
        return Err(bad("counts more keys or changes than its bytes can hold"));
    }
    let snapshot_raw = bytes.raw(snapshot_bytes)?;
    let mut snap = SnapCapture::new(keys);
    let _ = crate::epoch::decode_snapshot_into(ColumnKind::Number, snapshot_raw, keys, None, &mut snap)?;
    if snap.has_missing {
        return Ok(None);
    }
    if count == 0 {
        return Ok(Some(CompactBuilder::new(first, through, keys, 0, map, snap.states, snap.numbers, need_end, &[], Vec::new())));
    }

    let mode = bytes.u8()?;
    let (use_d2, use_hour_delta, is_scaled) = match mode {
        RUN_KEY_MAJOR_D1 => (false, false, false),
        RUN_KEY_MAJOR_D2 => (true, false, false),
        RUN_KEY_MAJOR_HOUR_DELTA => (false, true, false),
        RUN_KEY_MAJOR_D1_SCALED => (false, false, true),
        RUN_KEY_MAJOR_D2_SCALED => (true, false, true),
        _ => return Ok(None),
    };
    let scale = if is_scaled {
        let s = bytes.varint()?;
        if s <= 1 {
            return Err(bad("holds an invalid key-major scale"));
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
    let mut chunks_to_decode: Vec<(usize, usize, &[u8])> = Vec::with_capacity(num_chunks);
    for (chunk_idx, &(c_count, c_len)) in meta.iter().enumerate() {
        let slice = bytes.raw(c_len)?;
        if c_count == 0 {
            if !slice.is_empty() {
                return Err(bad("has bytes in an empty chunk"));
            }
            continue;
        }
        chunks_to_decode.push((chunk_idx, c_count, slice));
    }

    let snap_states_ref = &snap.states;
    let snap_numbers_ref = &snap.numbers;
    let first_i64 = i64::from(first);
    let through_i64 = i64::from(through);

    type ChunkRes = Option<(Vec<(u16, u16, u8, u64)>, bool, Vec<(u16, u8, i64)>)>;
    let decode_chunk = |&(chunk_idx, c_count, slice): &(usize, usize, &[u8])| -> Result<ChunkRes, Refused> {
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
            if ord > u32::from(u16::MAX) {
                return Ok(None);
            }
            let kcnt = cb.count()?;
            if kcnt == 0 {
                return Err(bad("names an active key with no changes"));
            }
            key_total = key_total.checked_add(kcnt).ok_or_else(|| bad("overflows chunk count"))?;
            key_counts.push((ord as u16, kcnt));
        }
        if key_total != c_count {
            return Err(bad("holds another number of chunk changes than its header"));
        }
        let c_marked = cb.u8()? != 0;
        let c_plane = if c_marked { cb.raw(plane_bytes(c_count))? } else { &[] };
        let mut hours_off = Vec::with_capacity(c_count.min(cb.remaining()));
        for &(_, kcnt) in &key_counts {
            let mut prev_h = first_i64;
            let mut prev_hd = 1i64;
            for _ in 0..kcnt {
                let hdd = cb.zigzag()?;
                let hd = prev_hd.checked_add(hdd).ok_or_else(|| bad("names an hour out of range"))?;
                let h_i64 = prev_h.checked_add(hd).ok_or_else(|| bad("names an hour out of range"))?;
                if h_i64 <= prev_h || h_i64 > through_i64 {
                    return Err(bad("holds a change outside its part or out of hour order"));
                }
                prev_h = h_i64;
                prev_hd = hd;
                hours_off.push((h_i64 - first_i64) as u16);
            }
        }
        let mut evs = Vec::with_capacity(c_count);
        let mut end_upd = if need_end { Vec::with_capacity(key_counts.len()) } else { Vec::new() };
        let mut any_st = false;
        let mut pos = 0usize;
        if !c_marked && !use_d2 && !use_hour_delta && scale.is_none() && matches!(map, CompactMap::Plain(_)) {
            let width = map.width();
            for &(kord, kcnt) in &key_counts {
                let ki = kord as usize;
                let (mut cur_st, mut cur_num) = if ki < snap_states_ref.len() {
                    (snap_states_ref[ki], snap_numbers_ref[ki])
                } else {
                    (ABSENT, 0)
                };
                let mut cur_word = if cur_st == VALUE { mask_word(width, cur_num as u64) } else { 0 };
                for j in 0..kcnt {
                    let hoff = hours_off[pos + j];
                    let val = cb.zigzag()?;
                    let new_num = if cur_st == VALUE { cur_num.wrapping_add(val) } else { val };
                    let new_word = mask_word(width, new_num as u64);
                    let xv = cur_word ^ new_word;
                    let xst = cur_st ^ VALUE;
                    if xv != 0 || xst != 0 {
                        evs.push((hoff, kord, xst, xv));
                        any_st |= xst != 0;
                    }
                    cur_st = VALUE;
                    cur_num = new_num;
                    cur_word = new_word;
                }
                if need_end {
                    end_upd.push((kord, cur_st, cur_num));
                }
                pos += kcnt;
            }
        } else {
            for &(kord, kcnt) in &key_counts {
                let ki = kord as usize;
                let (mut cur_st, mut cur_num) = if ki < snap_states_ref.len() {
                    (snap_states_ref[ki], snap_numbers_ref[ki])
                } else {
                    (ABSENT, 0)
                };
                let Some((mut cur_mst, mut cur_mword)) = map_cell(map, cur_st, cur_num)? else {
                    return Ok(None);
                };
                let mut prev_d1 = 0i64;
                let mut prev_val_h: Option<i64> = None;
                for j in 0..kcnt {
                    let ci = pos + j;
                    let hoff = hours_off[ci];
                    let st = if c_marked { (c_plane[ci / 4] >> ((ci % 4) * 2)) & 3 } else { VALUE };
                    if st == MISSING {
                        return Ok(None);
                    }
                    let val = if use_hour_delta {
                        if st == VALUE {
                            let h_i64 = first_i64 + i64::from(hoff);
                            let v = match prev_val_h {
                                Some(ph) => h_i64 - ph,
                                None => cb.zigzag()?,
                            };
                            prev_val_h = Some(h_i64);
                            v
                        } else {
                            prev_val_h = None;
                            0
                        }
                    } else if carries(st) {
                        let raw_v = cb.zigzag()?;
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
                        0
                    };
                    let new_num = if st == VALUE && cur_st == VALUE {
                        cur_num.wrapping_add(val)
                    } else if st == VALUE {
                        val
                    } else {
                        0
                    };
                    let Some((new_mst, new_mword)) = map_cell(map, st, new_num)? else {
                        return Ok(None);
                    };
                    let xv = cur_mword ^ new_mword;
                    let xst = cur_mst ^ new_mst;
                    if xv != 0 || xst != 0 {
                        evs.push((hoff, kord, xst, xv));
                        any_st |= xst != 0;
                    }
                    cur_st = st;
                    cur_num = new_num;
                    cur_mst = new_mst;
                    cur_mword = new_mword;
                }
                if need_end {
                    end_upd.push((kord, cur_st, cur_num));
                }
                pos += kcnt;
            }
        }
        Ok(Some((evs, any_st, end_upd)))
    };

    let parts: Vec<ChunkRes> = if chunks_to_decode.len() >= 2 && count >= 16_384 && crate::allow_inner_par(count, 200_000) {
        use rayon::prelude::*;
        chunks_to_decode.par_iter().map(decode_chunk).collect::<Result<Vec<_>, Refused>>()?
    } else {
        chunks_to_decode.iter().map(decode_chunk).collect::<Result<Vec<_>, Refused>>()?
    };
    let mut unwrapped = Vec::with_capacity(parts.len());
    let mut all_end = Vec::with_capacity(if need_end { parts.len() } else { 0 });
    for p in parts {
        let Some((evs, any_st, end_upd)) = p else {
            return Ok(None);
        };
        unwrapped.push((evs, any_st));
        if need_end {
            all_end.push(end_upd);
        }
    }
    Ok(Some(CompactBuilder::new(first, through, keys, count, map, snap.states, snap.numbers, need_end, &all_end, unwrapped)))
}

pub(crate) fn build_bundle_compact_part0(
    section_raw: &[u8],
    requests: &[(u16, CompactMap, bool)],
) -> Result<Option<Vec<Option<CompactBuilder>>>, Refused> {
    if requests.is_empty() || section_raw.first().copied() != Some(SectionKind::Bundle.tag()) {
        return Ok(None);
    }
    let bad = |detail: &'static str| Refused::damaged("a table bundle", detail);
    let mut bytes = open_section(SectionKind::Bundle, section_raw)?;
    let first = bytes.hour()?;
    let max_span = bytes.varint_u32()?;
    if max_span == 0 || max_span > u32::from(u16::MAX) {
        return Ok(None);
    }
    let max_through = Hour::try_from(i64::from(first) + i64::from(max_span)).map_err(|_| bad("ends out of range"))?;
    let keys = bytes.varint_u32()? as usize;
    if keys > usize::from(u16::MAX) {
        return Ok(None);
    }
    let num_cols = bytes.count()?;
    if !(2..=MAX_BUNDLE_COLS).contains(&num_cols) {
        return Err(bad("names an invalid column slot"));
    }
    for &(slot, _, _) in requests {
        if usize::from(slot) >= num_cols {
            return Err(bad("names an invalid column slot"));
        }
    }

    let mut col_spans = [0u32; MAX_BUNDLE_COLS];
    let mut col_changes = [0usize; MAX_BUNDLE_COLS];
    let mut snap_lens = [0usize; MAX_BUNDLE_COLS];
    let mut col_modes = [0u8; MAX_BUNDLE_COLS];
    let mut col_scales = [0u64; MAX_BUNDLE_COLS];
    for c in 0..num_cols {
        let col_span = bytes.varint_u32()?;
        if col_span > max_span {
            return Err(bad("column span exceeds bundle span"));
        }
        col_spans[c] = col_span;
        col_changes[c] = bytes.count()?;
        snap_lens[c] = bytes.count()?;
        let mode = bytes.u8()?;
        if mode > COL_MODE_D2_SCALED {
            return Err(bad("names an unknown column value mode"));
        }
        let scale = if mode == COL_MODE_D1_SCALED || mode == COL_MODE_D2_SCALED {
            let s = bytes.varint()?;
            if s <= 1 {
                return Err(bad("holds an invalid column value scale"));
            }
            s
        } else {
            0
        };
        col_modes[c] = mode;
        col_scales[c] = scale;
    }

    let num_chunks = bytes.count()?;
    let mut chunk_meta = Vec::with_capacity(num_chunks.min(bytes.remaining()));
    for _ in 0..num_chunks {
        let ev_count = bytes.count()?;
        let c_len = bytes.count()?;
        chunk_meta.push((ev_count, c_len));
    }

    let mut col_snaps: [&[u8]; MAX_BUNDLE_COLS] = [&[]; MAX_BUNDLE_COLS];
    for (c, &len) in snap_lens[..num_cols].iter().enumerate() {
        col_snaps[c] = bytes.raw(len)?;
    }

    let valid_mask = if num_cols == 64 { u64::MAX } else { (1u64 << num_cols) - 1 };
    let mut snaps: Vec<SnapCapture> = Vec::with_capacity(requests.len());
    let mut active_targets: Vec<(usize, usize, u64, Hour, CompactMap, bool, Option<i128>, bool, bool)> = Vec::with_capacity(requests.len());
    for (t_idx, &(slot, map, need_end)) in requests.iter().enumerate() {
        let slot_idx = usize::from(slot);
        let through = Hour::try_from(i64::from(first) + i64::from(col_spans[slot_idx])).map_err(|_| bad("ends out of range"))?;
        let mut cap = SnapCapture::new(keys);
        let _ = crate::epoch::decode_snapshot_into(ColumnKind::Number, col_snaps[slot_idx], keys, None, &mut cap)?;
        let usable = !cap.has_missing && col_changes[slot_idx] > 0;
        snaps.push(cap);
        if usable {
            let mode = col_modes[slot_idx];
            let scale = (mode == COL_MODE_D1_SCALED || mode == COL_MODE_D2_SCALED).then(|| i128::from(col_scales[slot_idx]));
            let use_d2 = mode == COL_MODE_D2 || mode == COL_MODE_D2_SCALED;
            let use_hour_delta = mode == COL_MODE_HOUR_DELTA;
            active_targets.push((t_idx, slot_idx, 1u64 << slot_idx, through, map, need_end, scale, use_d2, use_hour_delta));
        }
    }

    let mut chunks_to_decode: Vec<(usize, usize, &[u8])> = Vec::with_capacity(num_chunks);
    for (chunk_idx, &(ev_count, c_len)) in chunk_meta.iter().enumerate() {
        let slice = bytes.raw(c_len)?;
        if ev_count == 0 {
            if !slice.is_empty() {
                return Err(bad("has bytes in an empty chunk"));
            }
            continue;
        }
        chunks_to_decode.push((chunk_idx, ev_count, slice));
    }

    let mut out: Vec<Option<CompactBuilder>> = (0..requests.len()).map(|_| None).collect();
    if active_targets.is_empty() {
        for (t_idx, (&(slot, map, need_end), snap)) in requests.iter().zip(snaps).enumerate() {
            if !snap.has_missing {
                let slot_idx = usize::from(slot);
                let through = Hour::try_from(i64::from(first) + i64::from(col_spans[slot_idx])).map_err(|_| bad("ends out of range"))?;
                out[t_idx] = Some(CompactBuilder::new(first, through, keys, col_changes[slot_idx], map, snap.states, snap.numbers, need_end, &[], Vec::new()));
            }
        }
        return Ok(Some(out));
    }

    let first_i64 = i64::from(first);
    let max_through_i64 = i64::from(max_through);
    let n_act = active_targets.len();
    let mut slot_to_active = [u8::MAX; MAX_BUNDLE_COLS];
    let mut active_chunk_mask = 0u64;
    for (a_idx, &(_, slot_idx, target_bit, ..)) in active_targets.iter().enumerate() {
        slot_to_active[slot_idx] = a_idx as u8;
        active_chunk_mask |= target_bit;
    }

    let snaps_ref = &snaps;
    type ColChunkOut = Option<(Vec<(u16, u16, u8, u64)>, bool, Vec<(u16, u8, i64)>)>;
    let decode_chunk = |&(chunk_idx, ev_count, slice): &(usize, usize, &[u8])| -> Result<Vec<ColChunkOut>, Refused> {
        let mut cb = Bytes::new(slice);
        let active_keys = cb.count()?;
        let base_ord = chunk_idx
            .checked_mul(CHUNK)
            .and_then(|v| Ordinal::try_from(v).ok())
            .ok_or_else(|| bad("names a chunk out of range"))?;
        if ev_count > cb.remaining() {
            return Err(bad("counts more chunk events than its bytes can hold"));
        }
        let mut key_counts = Vec::with_capacity(active_keys.min(ev_count).min(cb.remaining()));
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
            if ord > u32::from(u16::MAX) {
                return Ok((0..n_act).map(|_| None).collect());
            }
            let kcnt = cb.count()?;
            if kcnt == 0 {
                return Err(bad("names an active key with no events"));
            }
            key_total = key_total.checked_add(kcnt).ok_or_else(|| bad("overflows chunk count"))?;
            key_counts.push((ord as u16, kcnt));
        }
        if key_total != ev_count {
            return Err(bad("holds another number of chunk events than its header"));
        }

        let mut shared_hoff = Vec::with_capacity(ev_count.min(cb.remaining()));
        for &(_, kcnt) in &key_counts {
            let mut prev_h = first_i64;
            let mut prev_hd = 1i64;
            for _ in 0..kcnt {
                let hdd = cb.zigzag()?;
                let hd = prev_hd.checked_add(hdd).ok_or_else(|| bad("names an hour out of range"))?;
                let h_i64 = prev_h.checked_add(hd).ok_or_else(|| bad("names an hour out of range"))?;
                if h_i64 <= prev_h || h_i64 > max_through_i64 {
                    return Err(bad("holds an event outside its epoch or out of order"));
                }
                prev_h = h_i64;
                prev_hd = hd;
                shared_hoff.push((h_i64 - first_i64) as u16);
            }
        }

        let mut per_act_events: Vec<Vec<(u16, u16)>> = (0..n_act).map(|_| Vec::new()).collect();
        let mut present_mask = 0u64;
        let mut u_at = 0usize;
        for &(kord, kcnt) in &key_counts {
            for _ in 0..kcnt {
                let mask = cb.varint()?;
                if mask == 0 || (mask & !valid_mask) != 0 {
                    return Err(bad("holds an invalid column mask"));
                }
                present_mask |= mask;
                let mut hit = mask & active_chunk_mask;
                if hit != 0 {
                    let hoff = shared_hoff[u_at];
                    let h = first + i32::from(hoff);
                    while hit != 0 {
                        let bit = hit.trailing_zeros() as usize;
                        hit &= hit - 1;
                        let a_idx = usize::from(slot_to_active[bit]);
                        if h > active_targets[a_idx].3 {
                            return Err(bad("holds an event past its column span"));
                        }
                        per_act_events[a_idx].push((kord, hoff));
                    }
                }
                u_at += 1;
            }
        }
        drop(shared_hoff);

        let mut results: Vec<ColChunkOut> = (0..n_act).map(|_| Some((Vec::new(), false, Vec::new()))).collect();
        if (present_mask & active_chunk_mask) == 0 {
            return Ok(results);
        }

        let mut plane_lens: [(usize, usize, usize); MAX_BUNDLE_COLS] = [(0, 0, 0); MAX_BUNDLE_COLS];
        let mut plane_count = 0usize;
        for c in 0..num_cols {
            if (present_mask & (1u64 << c)) != 0 {
                let st_len = cb.count()?;
                let val_len = cb.count()?;
                plane_lens[plane_count] = (c, st_len, val_len);
                plane_count += 1;
            }
        }
        let mut slot_planes: [(&[u8], &[u8]); MAX_BUNDLE_COLS] = [(&[], &[]); MAX_BUNDLE_COLS];
        for &(c, st_len, val_len) in &plane_lens[..plane_count] {
            let st_s = cb.raw(st_len)?;
            let val_s = cb.raw(val_len)?;
            slot_planes[c] = (st_s, val_s);
        }

        for a_idx in 0..n_act {
            let act_evs = &per_act_events[a_idx];
            if act_evs.is_empty() {
                continue;
            }
            let (t_idx, slot_idx, _, _, map, need_end, target_scale, use_d2, use_hour_delta) = active_targets[a_idx];
            let (slot_st_slice, slot_val_slice) = slot_planes[slot_idx];
            let mut st_bytes = Bytes::new(slot_st_slice);
            let c_marked = st_bytes.u8()? != 0;
            let c_plane = if c_marked { st_bytes.raw(act_evs.len().div_ceil(4))? } else { &[] };
            let mut val_bytes = Bytes::new(slot_val_slice);

            let snap = &snaps_ref[t_idx];
            let mut out_evs = Vec::with_capacity(act_evs.len());
            let mut end_upd = Vec::new();
            let mut any_st = false;
            let mut aborted = false;
            let mut i = 0usize;
            if !c_marked && !use_d2 && !use_hour_delta && target_scale.is_none() && matches!(map, CompactMap::Plain(_)) {
                let width = map.width();
                while i < act_evs.len() {
                    let kord = act_evs[i].0;
                    let ki = kord as usize;
                    let (mut cur_st, mut cur_num) = if ki < snap.states.len() {
                        (snap.states[ki], snap.numbers[ki])
                    } else {
                        (ABSENT, 0)
                    };
                    let mut cur_word = if cur_st == VALUE { mask_word(width, cur_num as u64) } else { 0 };
                    while i < act_evs.len() && act_evs[i].0 == kord {
                        let hoff = act_evs[i].1;
                        let val = val_bytes.zigzag()?;
                        let new_num = if cur_st == VALUE { cur_num.wrapping_add(val) } else { val };
                        let new_word = mask_word(width, new_num as u64);
                        let xv = cur_word ^ new_word;
                        let xst = cur_st ^ VALUE;
                        if xv != 0 || xst != 0 {
                            out_evs.push((hoff, kord, xst, xv));
                            any_st |= xst != 0;
                        }
                        cur_st = VALUE;
                        cur_num = new_num;
                        cur_word = new_word;
                        i += 1;
                    }
                    if need_end {
                        end_upd.push((kord, cur_st, cur_num));
                    }
                }
            } else {
                while i < act_evs.len() {
                    let kord = act_evs[i].0;
                    let ki = kord as usize;
                    let (mut cur_st, mut cur_num) = if ki < snap.states.len() {
                        (snap.states[ki], snap.numbers[ki])
                    } else {
                        (ABSENT, 0)
                    };
                    let Some((mut cur_mst, mut cur_mword)) = map_cell(map, cur_st, cur_num)? else {
                        aborted = true;
                        break;
                    };
                    let mut prev_d1 = 0i64;
                    let mut prev_val_h: Option<i64> = None;
                    while i < act_evs.len() && act_evs[i].0 == kord {
                        let hoff = act_evs[i].1;
                        let st = if c_marked { (c_plane[i / 4] >> ((i % 4) * 2)) & 3 } else { VALUE };
                        if st == MISSING {
                            aborted = true;
                            break;
                        }
                        let val = if use_hour_delta {
                            if st == VALUE {
                                let h_i64 = first_i64 + i64::from(hoff);
                                let v = match prev_val_h {
                                    Some(ph) => h_i64 - ph,
                                    None => val_bytes.zigzag()?,
                                };
                                prev_val_h = Some(h_i64);
                                v
                            } else {
                                prev_val_h = None;
                                0
                            }
                        } else if carries(st) {
                            let raw_v = val_bytes.zigzag()?;
                            let d1_unscaled = if use_d2 {
                                let d1 = prev_d1.wrapping_add(raw_v);
                                prev_d1 = d1;
                                d1
                            } else {
                                raw_v
                            };
                            if let Some(s) = target_scale {
                                i128::from(d1_unscaled)
                                    .checked_mul(s)
                                    .and_then(|v| i64::try_from(v).ok())
                                    .ok_or_else(|| bad("scaled bundle delta overflows i64"))?
                            } else {
                                d1_unscaled
                            }
                        } else {
                            prev_d1 = 0;
                            0
                        };
                        let new_num = if st == VALUE && cur_st == VALUE {
                            cur_num.wrapping_add(val)
                        } else if st == VALUE {
                            val
                        } else {
                            0
                        };
                        let Some((new_mst, new_mword)) = map_cell(map, st, new_num)? else {
                            aborted = true;
                            break;
                        };
                        let xv = cur_mword ^ new_mword;
                        let xst = cur_mst ^ new_mst;
                        if xv != 0 || xst != 0 {
                            out_evs.push((hoff, kord, xst, xv));
                            any_st |= xst != 0;
                        }
                        cur_st = st;
                        cur_num = new_num;
                        cur_mst = new_mst;
                        cur_mword = new_mword;
                        i += 1;
                    }
                    if aborted {
                        break;
                    }
                    if need_end {
                        end_upd.push((kord, cur_st, cur_num));
                    }
                }
            }
            results[a_idx] = if aborted { None } else { Some((out_evs, any_st, end_upd)) };
        }
        Ok(results)
    };

    let total_union_events: usize = chunks_to_decode.iter().map(|&(_, ev_count, _)| ev_count).sum();
    let chunk_results: Vec<Vec<ColChunkOut>> = if chunks_to_decode.len() >= 2 && total_union_events >= 16_384 && crate::allow_inner_par(total_union_events, 200_000) {
        use rayon::prelude::*;
        chunks_to_decode.par_iter().map(decode_chunk).collect::<Result<Vec<_>, Refused>>()?
    } else {
        chunks_to_decode.iter().map(decode_chunk).collect::<Result<Vec<_>, Refused>>()?
    };

    let mut per_act_chunks: Vec<Option<(Vec<(Vec<(u16, u16, u8, u64)>, bool)>, Vec<Vec<(u16, u8, i64)>>)>> =
        (0..n_act).map(|_| Some((Vec::with_capacity(chunk_results.len()), Vec::new()))).collect();
    for cr in chunk_results {
        for (a_idx, item) in cr.into_iter().enumerate() {
            match (item, &mut per_act_chunks[a_idx]) {
                (Some((evs, any_st, end_upd)), Some((list, ends))) => {
                    if !evs.is_empty() {
                        list.push((evs, any_st));
                    }
                    if !end_upd.is_empty() {
                        ends.push(end_upd);
                    }
                }
                (None, slot) => *slot = None,
                _ => {}
            }
        }
    }

    let mut snap_opts: Vec<Option<SnapCapture>> = snaps.into_iter().map(Some).collect();
    for (a_idx, &(t_idx, slot_idx, _, through, map, need_end, ..)) in active_targets.iter().enumerate() {
        if let Some((chunks, ends)) = per_act_chunks[a_idx].take() {
            let snap = snap_opts[t_idx].take().expect("snap present");
            out[t_idx] = Some(CompactBuilder::new(first, through, keys, col_changes[slot_idx], map, snap.states, snap.numbers, need_end, &ends, chunks));
        }
    }
    for (t_idx, (&(slot, map, need_end), snap_opt)) in requests.iter().zip(snap_opts).enumerate() {
        if out[t_idx].is_none()
            && let Some(snap) = snap_opt
            && !snap.has_missing
            && col_changes[usize::from(slot)] == 0
        {
            let slot_idx = usize::from(slot);
            let through = Hour::try_from(i64::from(first) + i64::from(col_spans[slot_idx])).map_err(|_| bad("ends out of range"))?;
            out[t_idx] = Some(CompactBuilder::new(first, through, keys, 0, map, snap.states, snap.numbers, need_end, &[], Vec::new()));
        }
    }

    Ok(Some(out))
}
