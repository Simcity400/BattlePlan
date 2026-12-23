use crate::bits::{Bytes, plane_all_zero, plane_bytes, plane_count_carries};
use crate::cell::{Cell, State, Value, reason_of};
use crate::epoch::{CHUNK, ChunkRange, EpochSink, Prior};
use crate::ids::{Hour, Ordinal};
use crate::refused::Refused;
use recording_index::RowSet;

const VALUE: u8 = State::Value as u8;
const MISSING: u8 = State::Missing as u8;
const HOURS_A_CHANGE: usize = 8;

fn carries(state: u8) -> bool {
    state <= MISSING
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window<'w> {
    pub chunks: Option<ChunkRange>,
    pub only: Option<&'w RowSet>,
    pub after: Hour,
    pub through: Hour,
}

impl Window<'_> {
    pub fn at(chunks: Option<ChunkRange>, hour: Hour) -> Window<'static> {
        Window { chunks, only: None, after: hour, through: hour }
    }

    pub(crate) fn check(&self) -> Result<(), Refused> {
        if self.through < self.after {
            let detail = format!("a stretch was asked for that ends at hour {}, before it starts at hour {}", self.through, self.after);
            return Err(Refused::Io { kind: std::io::ErrorKind::InvalidInput, detail });
        }
        Ok(())
    }

    pub(crate) fn wants_chunk(&self, chunk: usize) -> bool {
        self.chunks.as_ref().is_none_or(|range| (range.start as usize..range.end as usize).contains(&chunk))
            && self.only.is_none_or(|only| {
                let first = only.partition_point(|&ordinal| (ordinal as usize) < chunk * CHUNK);
                only.get(first).is_some_and(|&ordinal| (ordinal as usize) < (chunk + 1) * CHUNK)
            })
    }

    pub(crate) fn wants(&self, ordinal: Ordinal) -> bool {
        self.chunks.as_ref().is_none_or(|range| range.contains(&(ordinal / CHUNK as u32))) && self.only.is_none_or(|only| only.binary_search(&ordinal).is_ok())
    }

}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Steps {
    pub second: bool,
    pub hours: bool,
    pub scale: Option<i128>,
}

#[derive(Clone, Copy)]
struct KeyRun {
    ordinal: Ordinal,
    before: u32,
    within: u32,
    total: u32,
}

pub(crate) struct ColumnRuns<'b> {
    keys: Vec<KeyRun>,
    hours: Vec<Hour>,
    plane: &'b [u8],
    values: Bytes<'b>,
}

#[derive(Default)]
pub(crate) struct Cells {
    ordinals: Vec<Ordinal>,
    states: Vec<u8>,
    values: Vec<i64>,
}

impl Cells {
    fn reserve(&mut self, more: usize) {
        self.ordinals.reserve(more);
        self.states.reserve(more);
        self.values.reserve(more);
    }

    fn push(&mut self, ordinal: Ordinal, walk: &Walk) {
        self.ordinals.push(ordinal);
        self.states.push(walk.state);
        self.values.push(walk.value);
    }
}

#[derive(Default)]
pub(crate) struct ChunkCells {
    pub(crate) changes: usize,
    before: Cells,
    within: Cells,
    hours: Vec<Hour>,
}

struct Walk {
    state: u8,
    value: i64,
    step: i64,
    last_hour: Option<Hour>,
}

impl Walk {
    fn change(&mut self, state: u8, value: i64) {
        if state == VALUE && self.state == VALUE {
            self.value = self.value.wrapping_add(value);
        } else {
            self.value = value;
            self.state = state;
        }
    }

    fn step(&mut self, state: u8, steps: Steps, hour: impl FnOnce() -> Hour, values: &mut Bytes<'_>, what: &'static str) -> Result<(), Refused> {
        if state != VALUE {
            self.step = 0;
            self.last_hour = None;
            let value = if carries(state) { values.zigzag()? } else { 0 };
            self.change(state, value);
            return Ok(());
        }
        let value = if steps.hours {
            let hour = hour();
            match self.last_hour.replace(hour) {
                Some(last) => i64::from(hour) - i64::from(last),
                None => values.zigzag()?,
            }
        } else {
            let raw = values.zigzag()?;
            let step = if steps.second {
                self.step = self.step.wrapping_add(raw);
                self.step
            } else {
                raw
            };
            match steps.scale {
                Some(scale) => i128::from(step).checked_mul(scale).and_then(|value| i64::try_from(value).ok()).ok_or_else(|| Refused::damaged(what, "scaled key-major delta overflows i64"))?,
                None => step,
            }
        };
        self.change(VALUE, value);
        Ok(())
    }
}

fn state_at(plane: &[u8], at: usize) -> u8 {
    if plane.is_empty() { VALUE } else { (plane[at / 4] >> ((at % 4) * 2)) & 3 }
}

fn skip_values(plane: &[u8], at: usize, count: usize, steps: Steps, mut open: bool, values: &mut Bytes<'_>) -> Result<(), Refused> {
    let stored = if steps.hours {
        (at..at + count)
            .filter(|&at| {
                let state = state_at(plane, at);
                let named = if state == VALUE { !open } else { carries(state) };
                open = state == VALUE;
                named
            })
            .count()
    } else if plane.is_empty() {
        count
    } else {
        plane_count_carries(plane, at, count)
    };
    if stored > 0 { values.skip_varints(stored) } else { Ok(()) }
}

impl ColumnRuns<'_> {
    pub(crate) fn read(mut self, steps: Steps, prior: &Prior, says: &Says) -> Result<ChunkCells, Refused> {
        let what = says.what;
        let mut out = ChunkCells { changes: self.keys.iter().map(|key| key.total as usize).sum(), ..ChunkCells::default() };
        let Some(last) = self.keys.iter().rposition(|key| key.before + key.within > 0) else { return Ok(out) };
        out.before.reserve(last + 1);
        let events = self.keys.iter().map(|key| key.within as usize).sum();
        out.within.reserve(events);
        out.hours.reserve(events);
        let values = &mut self.values;
        let (mut at, mut hour_at) = (0usize, 0usize);
        for key in &self.keys[..=last] {
            let (before, within, total) = (key.before as usize, key.within as usize, key.total as usize);
            if before + within == 0 {
                skip_values(self.plane, at, total, steps, false, values)?;
                at += total;
                continue;
            }
            let (state, value) = prior.number(key.ordinal);
            let mut walk = Walk { state, value, step: 0, last_hour: None };
            let plain = !steps.hours && before > 0 && (self.plane.is_empty() || plane_all_zero(self.plane, at, before));
            if plain {
                let (sum, step) = match (steps.second, steps.scale) {
                    (false, None) => (values.sum_zigzags(before)?, 0),
                    (true, None) => values.sum_d2_zigzags(before)?,
                    (false, Some(scale)) => (values.sum_zigzags_scaled(before, scale, what, "scaled key-major delta overflows i64")?, 0),
                    (true, Some(scale)) => values.sum_d2_zigzags_scaled(before, scale, what, "scaled key-major delta overflows i64")?,
                };
                walk.step = step;
                walk.change(VALUE, sum);
            } else {
                for event in 0..before {
                    walk.step(state_at(self.plane, at + event), steps, || self.hours[hour_at + event], values, what)?;
                }
                if steps.hours {
                    hour_at += before;
                }
            }
            if before > 0 {
                out.before.push(key.ordinal, &walk);
            }
            let named = &self.hours[hour_at..hour_at + within];
            out.hours.extend_from_slice(named);
            hour_at += within;
            if self.plane.is_empty() && walk.state == VALUE && !steps.second && !steps.hours && steps.scale.is_none() {
                out.within.ordinals.resize(out.within.ordinals.len() + within, key.ordinal);
                out.within.states.resize(out.within.states.len() + within, VALUE);
                for _ in 0..within {
                    walk.value = walk.value.wrapping_add(values.zigzag()?);
                    out.within.values.push(walk.value);
                }
            } else {
                for (event, &hour) in named.iter().enumerate() {
                    walk.step(state_at(self.plane, at + before + event), steps, || hour, values, what)?;
                    out.within.push(key.ordinal, &walk);
                }
            }
            let rest = total - before - within;
            if rest > 0 {
                skip_values(self.plane, at + before + within, rest, steps, walk.last_hour.is_some(), values)?;
            }
            at += total;
        }
        if last + 1 == self.keys.len() {
            values.finish(says.chunk)?;
        }
        Ok(out)
    }
}

pub(crate) struct Says {
    pub what: &'static str,
    chunk: &'static str,
    idle: &'static str,
    total: &'static str,
    order: &'static str,
}

pub(crate) const RUN: Says = Says {
    what: "an epoch's change run",
    chunk: "a key-major change chunk",
    idle: "names an active key with no changes",
    total: "holds another number of chunk changes than its header",
    order: "holds a change outside its part or out of hour order",
};
pub(crate) const BYTES_RUN: Says = Says { chunk: "a key-major bytes chunk", ..RUN };
pub(crate) const BUNDLE: Says = Says {
    what: "a table bundle",
    chunk: "a table bundle chunk",
    idle: "names an active key with no events",
    total: "holds another number of chunk events than its header",
    order: "holds an event outside its epoch or out of order",
};

#[derive(Clone, Copy)]
pub(crate) struct Bounds {
    pub after: Hour,
    pub through: Hour,
}

fn chunk_keys(bytes: &mut Bytes<'_>, chunk: usize, count: usize, says: &Says) -> Result<Vec<(Ordinal, usize)>, Refused> {
    let bad = |detail: &'static str| Refused::damaged(says.what, detail);
    let active = bytes.count()?;
    let base = chunk.checked_mul(CHUNK).and_then(|base| Ordinal::try_from(base).ok()).ok_or_else(|| bad("names a chunk out of range"))?;
    let mut keys = Vec::with_capacity(active.min(count).min(bytes.remaining()));
    let (mut ordinal, mut total) = (base, 0usize);
    for key in 0..active {
        let step = bytes.varint_u32()?;
        if key > 0 && step == 0 {
            return Err(bad("names duplicate keys in a chunk"));
        }
        ordinal = ordinal.checked_add(step).ok_or_else(|| bad("names a key out of range"))?;
        if (ordinal - base) as usize >= CHUNK {
            return Err(bad("names a key outside its chunk"));
        }
        let changes = bytes.count()?;
        if changes == 0 {
            return Err(bad(says.idle));
        }
        total = total.checked_add(changes).ok_or_else(|| bad("overflows chunk count"))?;
        keys.push((ordinal, changes));
    }
    if total != count {
        return Err(bad(says.total));
    }
    Ok(keys)
}

pub(crate) fn column_chunk<'b>(slice: &'b [u8], chunk: usize, count: usize, bounds: Bounds, window: &Window<'_>, steps: Steps) -> Result<ColumnRuns<'b>, Refused> {
    let mut bytes = Bytes::new(slice);
    let held = chunk_keys(&mut bytes, chunk, count, &RUN)?;
    let marked = bytes.u8()? != 0;
    let plane = if marked { bytes.raw(plane_bytes(count))? } else { &[] };
    let mut hours = Vec::new();
    let mut keys = Vec::with_capacity(held.len());
    for (ordinal, changes) in held {
        let (before, within) = if window.wants(ordinal) {
            let from = if steps.hours { bounds.after } else { window.after };
            bytes.split_hours(changes, bounds.after, bounds.through, window.after, from, window.through, &mut hours, RUN.what, RUN.order)?
        } else {
            bytes.skip_varints(changes)?;
            (0, 0)
        };
        keys.push(KeyRun { ordinal, before, within, total: changes as u32 });
    }
    Ok(ColumnRuns { keys, hours, plane, values: bytes })
}

pub(crate) struct Wanted<'t> {
    pub slots: &'t [usize],
    pub steps: &'t [Steps],
    pub ends: &'t [Hour],
    pub still: u64,
    pub columns: usize,
}

pub(crate) fn bundle_chunk<'b>(slice: &'b [u8], chunk: usize, count: usize, bounds: Bounds, window: &Window<'_>, wanted: &Wanted<'_>) -> Result<Vec<Option<ColumnRuns<'b>>>, Refused> {
    const NONE: u8 = u8::MAX;
    let bad = |detail: &'static str| Refused::damaged(BUNDLE.what, detail);
    let mut bytes = Bytes::new(slice);
    if count > bytes.remaining() {
        return Err(bad("counts more chunk events than its bytes can hold"));
    }
    let held = chunk_keys(&mut bytes, chunk, count, &BUNDLE)?;
    let every = wanted.ends.iter().any(|&end| end < bounds.through);
    let by_hour = every || wanted.steps.iter().any(|steps| steps.hours);
    let (from, upto) = (if by_hour { bounds.after } else { window.after }, if every { bounds.through } else { window.through });
    let mut hours: Vec<Hour> = Vec::new();
    let mut splits = Vec::with_capacity(held.len());
    for &(ordinal, changes) in &held {
        let start = hours.len();
        splits.push(if every {
            bytes.split_hours(changes, bounds.after, bounds.through, bounds.after, from, upto, &mut hours, BUNDLE.what, BUNDLE.order)?;
            let through = |hour: Hour| hours[start..].partition_point(|&held| held <= hour) as u32;
            let before = through(window.after);
            if window.wants(ordinal) { (before, through(window.through) - before) } else { (0, 0) }
        } else if window.wants(ordinal) {
            bytes.split_hours(changes, bounds.after, bounds.through, window.after, from, upto, &mut hours, BUNDLE.what, BUNDLE.order)?
        } else {
            bytes.skip_varints(changes)?;
            (0, 0)
        });
    }
    let valid = if wanted.columns == 64 { u64::MAX } else { (1u64 << wanted.columns) - 1 };
    let mut target_of = [NONE; 64];
    let mut mine = 0u64;
    for (target, &slot) in wanted.slots.iter().enumerate() {
        target_of[slot] = target as u8;
        mine |= 1 << slot;
    }
    let mut runs: Vec<(Vec<KeyRun>, Vec<Hour>)> = wanted.slots.iter().map(|_| (Vec::with_capacity(held.len()), Vec::new())).collect();
    let mut present = 0u64;
    let mut counts = [[0u32; 3]; 64];
    let mut hour_at = 0usize;
    for (&(ordinal, changes), &(before, within)) in held.iter().zip(&splits) {
        let mut touched = 0u64;
        for (part, events) in [before as usize, within as usize, changes - (before + within) as usize].into_iter().enumerate() {
            let named = every || part == 1 || (part == 0 && by_hour);
            let mut event = 0;
            while event < events {
                let from = bytes.at();
                let mask = bytes.varint()?;
                if mask == 0 || mask & !valid != 0 {
                    return Err(bad("holds an invalid column mask"));
                }
                present |= mask;
                let same = 1 + bytes.repeats(bytes.at() - from, events - event - 1);
                let latest = if named { hours[hour_at + event + same - 1] } else { Hour::MIN };
                let mut hit = mask & mine;
                touched |= hit;
                while hit != 0 {
                    let slot = hit.trailing_zeros() as usize;
                    hit &= hit - 1;
                    counts[slot][part] += same as u32;
                    let target = usize::from(target_of[slot]);
                    if latest > wanted.ends[target] {
                        return Err(bad("holds an event past its column span"));
                    }
                    if part == 1 || (part == 0 && wanted.steps[target].hours) {
                        runs[target].1.extend_from_slice(&hours[hour_at + event..hour_at + event + same]);
                    }
                }
                event += same;
            }
            if named {
                hour_at += events;
            }
        }
        while touched != 0 {
            let slot = touched.trailing_zeros() as usize;
            touched &= touched - 1;
            let [before, within, rest] = std::mem::take(&mut counts[slot]);
            runs[usize::from(target_of[slot])].0.push(KeyRun { ordinal, before, within, total: before + within + rest });
        }
    }
    if present & wanted.still != 0 {
        return Err(bad(OTHER_COUNT));
    }
    let mut lengths = Vec::with_capacity(present.count_ones() as usize);
    for slot in (0..wanted.columns).filter(|slot| present & (1 << slot) != 0) {
        lengths.push((slot, bytes.count()?, bytes.count()?));
    }
    let mut planes: Vec<Option<(&[u8], Bytes<'_>)>> = wanted.slots.iter().map(|_| None).collect();
    for (slot, states, values) in lengths {
        let (states, values) = (bytes.raw(states)?, bytes.raw(values)?);
        if target_of[slot] != NONE {
            planes[usize::from(target_of[slot])] = Some((states, Bytes::new(values)));
        }
    }
    bytes.finish(BUNDLE.chunk)?;
    runs.into_iter()
        .zip(planes)
        .map(|((keys, hours), held)| {
            let Some((states, values)) = held else { return Ok(None) };
            let mut states = Bytes::new(states);
            let marked = states.u8()? != 0;
            let total: usize = keys.iter().map(|key| key.total as usize).sum();
            let plane = if marked { states.raw(plane_bytes(total))? } else { &[] };
            states.finish(BUNDLE.chunk)?;
            Ok(Some(ColumnRuns { keys, hours, plane, values }))
        })
        .collect()
}

pub(crate) const OTHER_COUNT: &str = "extracted a different change count than declared";

pub(crate) fn give<S: EpochSink + ?Sized>(chunks: Vec<ChunkCells>, window: &Window<'_>, more: bool, prior: &mut Prior, sink: &mut S) -> Result<(), Refused> {
    let count: usize = chunks.iter().map(|chunk| chunk.hours.len()).sum();
    for chunk in &chunks {
        for cells in [&chunk.before, &chunk.within].into_iter().filter(|_| more) {
            prior.set_numbers(&cells.ordinals, &cells.states, &cells.values);
        }
        if !chunk.before.ordinals.is_empty() {
            sink.numbers(window.after, &chunk.before.ordinals, &chunk.before.states, &chunk.before.values)?;
        }
    }
    if count == 0 {
        return Ok(());
    }
    sink.window()?;
    let hours = || chunks.iter().flat_map(|chunk| &chunk.hours);
    let (first, last) = hours().fold((Hour::MAX, Hour::MIN), |(first, last), &hour| (first.min(hour), last.max(hour)));
    if last.abs_diff(first) as usize / HOURS_A_CHANGE > count {
        let mut order: Vec<(Hour, u32, u32)> = Vec::with_capacity(count);
        for (chunk, held) in chunks.iter().enumerate() {
            order.extend(held.hours.iter().enumerate().map(|(at, &hour)| (hour, chunk as u32, at as u32)));
        }
        order.sort_unstable();
        let groups: Vec<(Hour, usize)> = order.chunk_by(|a, b| a.0 == b.0).map(|group| (group[0].0, group.len())).collect();
        let cells = || order.iter().map(|&(_, chunk, at)| (&chunks[chunk as usize].within, at as usize));
        let ordinals: Vec<Ordinal> = cells().map(|(cells, at)| cells.ordinals[at]).collect();
        let states: Vec<u8> = cells().map(|(cells, at)| cells.states[at]).collect();
        let values: Vec<i64> = cells().map(|(cells, at)| cells.values[at]).collect();
        return sink.number_run(&groups, &ordinals, &states, &values);
    }
    let mut next = vec![0usize; last.abs_diff(first) as usize + 1];
    hours().for_each(|&hour| next[hour.abs_diff(first) as usize] += 1);
    let groups: Vec<(Hour, usize)> = (first..=last).zip(&next).filter(|&(_, &held)| held > 0).map(|(hour, &held)| (hour, held)).collect();
    let mut start = 0;
    for held in &mut next {
        start += std::mem::replace(held, start);
    }
    let (mut ordinals, mut states, mut values) = (vec![0; count], vec![VALUE; count], vec![0; count]);
    for chunk in &chunks {
        let cells = &chunk.within;
        for (((&hour, &ordinal), &state), &value) in chunk.hours.iter().zip(&cells.ordinals).zip(&cells.states).zip(&cells.values) {
            let at = &mut next[hour.abs_diff(first) as usize];
            (ordinals[*at], states[*at], values[*at]) = (ordinal, state, value);
            *at += 1;
        }
    }
    sink.number_run(&groups, &ordinals, &states, &values)
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Edits {
    Ends,
    Words,
    Bits,
    Pieces,
}

pub(crate) struct Words<'b> {
    coded: Vec<(usize, &'b [u8])>,
    bytes: Vec<u8>,
    spans: Vec<(usize, usize)>,
}

impl<'b> Words<'b> {
    pub(crate) fn open(bytes: &mut Bytes<'b>, what: &'static str) -> Result<Self, Refused> {
        let bad = |detail: &'static str| Refused::damaged(what, detail);
        let count = bytes.count()?;
        let mut coded = Vec::with_capacity(count.min(bytes.remaining()));
        let (mut last, mut total) = (0usize, 0usize);
        for _ in 0..count {
            let shared = bytes.count()?;
            let rest = bytes.blob()?;
            if shared > last {
                return Err(bad("front-codes past previous dictionary entry"));
            }
            last = shared.checked_add(rest.len()).ok_or_else(|| bad("dictionary entry exceeds 4 GiB"))?;
            total = total.checked_add(last).filter(|&total| total <= crate::epoch::MAX_VDICT_BYTES).ok_or_else(|| bad("dictionary exceeds size limit"))?;
            coded.push((shared, rest));
        }
        Ok(Self { coded, bytes: Vec::new(), spans: Vec::new() })
    }

    pub(crate) fn spell(&mut self, chunks: &[ByteChunk]) {
        let mut named = vec![false; self.coded.len()];
        for cells in chunks.iter().flat_map(|chunk| [&chunk.before, &chunk.within]) {
            cells.states.iter().zip(&cells.spans).filter(|&(&state, _)| state == VALUE).for_each(|(_, &(word, _))| named[word] = true);
        }
        let Some(top) = named.iter().rposition(|&named| named) else { return };
        self.spans.resize(top + 1, (0, 0));
        let mut word = Vec::new();
        for (at, &(shared, rest)) in self.coded[..=top].iter().enumerate() {
            word.truncate(shared);
            word.extend_from_slice(rest);
            if named[at] {
                self.spans[at] = (self.bytes.len(), word.len());
                self.bytes.extend_from_slice(&word);
            }
        }
    }
}

#[derive(Default)]
struct ByteCells {
    ordinals: Vec<Ordinal>,
    states: Vec<u8>,
    reasons: Vec<i64>,
    spans: Vec<(usize, usize)>,
}

#[derive(Default)]
pub(crate) struct ByteChunk {
    before: ByteCells,
    within: ByteCells,
    hours: Vec<Hour>,
    heap: Vec<u8>,
}

struct Transposed<'b> {
    tags: &'b [u8],
    lengths: Vec<usize>,
    counts: Vec<usize>,
    planes: Vec<&'b [u8]>,
    used: Vec<usize>,
    at: usize,
    differing: usize,
}

const LONGEST: usize = crate::epoch::MAX_TXOR_LEN;

impl<'b> Transposed<'b> {
    fn open(bytes: &mut Bytes<'b>, values: usize, bad: &dyn Fn(&'static str) -> Refused) -> Result<Self, Refused> {
        let tags = bytes.raw(values)?;
        let (mut lengths, mut counts) = (Vec::new(), vec![0usize; LONGEST + 1]);
        for &tag in tags {
            match tag {
                0 => {
                    let length = bytes.count()?;
                    if length == 0 || length > LONGEST {
                        return Err(bad("names an invalid txor length"));
                    }
                    lengths.push(length);
                    counts[length] += 1;
                }
                1 => {}
                _ => return Err(bad("names an unknown txor tag")),
            }
        }
        let planes = counts.iter().enumerate().map(|(length, &count)| bytes.raw(length.checked_mul(count).ok_or_else(|| bad("txor plane overflow"))?)).collect::<Result<_, Refused>>()?;
        Ok(Self { tags, lengths, counts, planes, used: vec![0; LONGEST + 1], at: 0, differing: 0 })
    }

    fn next(&mut self, bytes: &mut Bytes<'b>, value: Option<&mut Vec<u8>>, bad: &dyn Fn(&'static str) -> Refused) -> Result<(), Refused> {
        let tag = self.tags[self.at];
        self.at += 1;
        if tag != 0 {
            let whole = bytes.blob()?;
            if let Some(value) = value {
                value.clear();
                value.extend_from_slice(whole);
            }
            return Ok(());
        }
        let length = self.lengths[self.differing];
        self.differing += 1;
        let item = self.used[length];
        self.used[length] += 1;
        let Some(value) = value else { return Ok(()) };
        if value.len() != length {
            return Err(bad("xor length differs from prior value"));
        }
        let (count, plane) = (self.counts[length], self.planes[length]);
        value.iter_mut().enumerate().for_each(|(at, byte)| *byte ^= plane[at * count + item]);
        Ok(())
    }
}

fn keep_ends(bytes: &mut Bytes<'_>, value: &mut Vec<u8>, bad: &dyn Fn(&'static str) -> Refused) -> Result<(), Refused> {
    let (front, back) = (bytes.count()?, bytes.count()?);
    let middle = bytes.blob()?;
    if front.checked_add(back).is_none_or(|kept| kept > value.len()) {
        return Err(bad("keeps more of a value than it held"));
    }
    let (held, start) = (value.len(), front + middle.len());
    value.resize(held.max(start + back), 0);
    value.copy_within(held - back..held, start);
    value.truncate(start + back);
    value[front..start].copy_from_slice(middle);
    Ok(())
}

pub(crate) fn byte_chunk(slice: &[u8], chunk: usize, count: usize, bounds: Bounds, window: &Window<'_>, edits: Edits, words: Option<&Words<'_>>, prior: &Prior) -> Result<ByteChunk, Refused> {
    let bad = |detail: &'static str| Refused::damaged(BYTES_RUN.what, detail);
    let mut bytes = Bytes::new(slice);
    let keys = chunk_keys(&mut bytes, chunk, count, &BYTES_RUN)?;
    let marked = bytes.u8()? != 0;
    let plane = if marked { bytes.raw(plane_bytes(count))? } else { &[] };
    if count > bytes.remaining() {
        return Err(bad("counts more chunk changes than its bytes can hold"));
    }
    let mut values = 0;
    let mut reasons = Vec::new();
    for at in 0..count {
        match state_at(plane, at) {
            VALUE => values += 1,
            MISSING => reasons.push(bytes.zigzag()?),
            _ => {}
        }
    }
    let mut hours = Vec::new();
    let mut splits = Vec::with_capacity(keys.len());
    for &(ordinal, changes) in &keys {
        splits.push(if window.wants(ordinal) {
            bytes.split_hours(changes, bounds.after, bounds.through, window.after, window.after, window.through, &mut hours, BYTES_RUN.what, BYTES_RUN.order)?
        } else {
            bytes.skip_varints(changes)?;
            (0, 0)
        });
    }
    let mut out = ByteChunk { hours, ..ByteChunk::default() };
    let Some(last) = splits.iter().rposition(|&(before, within)| before + within > 0) else { return Ok(out) };
    let mut transposed = if matches!(edits, Edits::Bits) { Some(Transposed::open(&mut bytes, values, &bad)?) } else { None };
    let (mut value, mut spare) = (Vec::new(), Vec::new());
    let (mut at, mut reason_at) = (0usize, 0usize);
    for (&(ordinal, changes), &(before, within)) in keys[..=last].iter().zip(&splits) {
        let (before, applied) = (before as usize, (before + within) as usize);
        if applied > 0 && !matches!(edits, Edits::Words) {
            let held = prior.bytes(ordinal);
            value.clear();
            value.reserve(held.len() + bytes.remaining());
            value.extend_from_slice(held);
        }
        let (mut word, mut span) = (0i64, (0usize, 0usize));
        for event in 0..changes {
            let state = state_at(plane, at + event);
            let wanted = event < applied;
            let mut reason = 0;
            if state == VALUE {
                match (edits, &mut transposed) {
                    (Edits::Words, _) if wanted => {
                        word = word.checked_add(bytes.zigzag()?).ok_or_else(|| bad("dictionary id overflow"))?;
                        span.0 = usize::try_from(word).ok().filter(|&word| words.is_some_and(|words| word < words.coded.len())).ok_or_else(|| bad("names a dictionary entry out of range"))?;
                    }
                    (Edits::Words, _) => bytes.skip_varint()?,
                    (Edits::Bits, Some(transposed)) => transposed.next(&mut bytes, wanted.then_some(&mut value), &bad)?,
                    (Edits::Pieces, _) if wanted => crate::epoch::apply_sparse_patch_in_place(&mut bytes, &mut value, &mut spare, bad)?,
                    (Edits::Pieces, _) => crate::epoch::skip_sparse_patch(&mut bytes, bad)?,
                    _ if wanted => keep_ends(&mut bytes, &mut value, &bad)?,
                    _ => {
                        bytes.skip_varints(2)?;
                        bytes.blob()?;
                    }
                }
            } else {
                if state == MISSING {
                    reason = reasons[reason_at];
                    reason_at += 1;
                }
                if wanted {
                    value.clear();
                }
            }
            if !wanted || event + 1 < before {
                continue;
            }
            if state == VALUE && !matches!(edits, Edits::Words) {
                span = (out.heap.len(), value.len());
                if within == 0 && out.heap.is_empty() {
                    std::mem::swap(&mut out.heap, &mut value);
                } else {
                    out.heap.extend_from_slice(&value);
                }
            }
            let cells = if event < before { &mut out.before } else { &mut out.within };
            cells.ordinals.push(ordinal);
            cells.states.push(state);
            cells.reasons.push(reason);
            cells.spans.push(span);
        }
        at += changes;
    }
    if last + 1 == keys.len() {
        bytes.finish(BYTES_RUN.chunk)?;
    }
    Ok(out)
}

pub(crate) fn give_bytes<S: EpochSink + ?Sized>(chunks: &[ByteChunk], words: Option<&Words<'_>>, window: &Window<'_>, more: bool, prior: &mut Prior, sink: &mut S) -> Result<(), Refused> {
    let mut hand = |chunk: &ByteChunk, cells: &ByteCells, at: usize, hour: Hour, sink: &mut S| {
        let cell = match State::from_bits(cells.states[at]) {
            State::Value => {
                let (held, (start, length)) = words.map_or((&chunk.heap, cells.spans[at]), |words| (&words.bytes, words.spans[cells.spans[at].0]));
                Cell::Value(Value::Bytes(&held[start..start + length]))
            }
            State::Missing => Cell::Missing(reason_of(cells.reasons[at])),
            State::Unrecorded => Cell::Unrecorded,
            State::Absent => Cell::Absent,
        };
        if more {
            prior.set_bytes(cells.ordinals[at], cells.states[at], cells.reasons[at], cell)?;
        }
        sink.change(hour, cells.ordinals[at], cell)
    };
    for chunk in chunks {
        for at in 0..chunk.before.ordinals.len() {
            hand(chunk, &chunk.before, at, window.after, sink)?;
        }
    }
    let mut order: Vec<(Hour, u32, u32)> = Vec::with_capacity(chunks.iter().map(|chunk| chunk.hours.len()).sum());
    for (chunk, held) in chunks.iter().enumerate() {
        order.extend(held.hours.iter().enumerate().map(|(at, &hour)| (hour, chunk as u32, at as u32)));
    }
    if order.is_empty() {
        return Ok(());
    }
    order.sort_unstable();
    sink.window()?;
    for (hour, chunk, at) in order {
        let chunk = &chunks[chunk as usize];
        hand(chunk, &chunk.within, at as usize, hour, sink)?;
    }
    Ok(())
}
