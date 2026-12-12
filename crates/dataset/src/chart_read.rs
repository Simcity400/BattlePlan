use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use timeline::Span;

use crate::closed::{ClosedBuckets, ClosedChunk};
use crate::level::{Bucket, Held, LEVELS, LevelReader, Population, RECORDED, Sum, bucket_of, bucket_start, level_span};
use crate::stream::{Decoder, Record, SEGMENT_SHIFT, segment_starts};

pub trait Source {
    fn chunks(&self) -> &[Span];

    fn hours(&mut self, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String>;

    fn level(&mut self, level: usize, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub level_entries: u64,
    pub level_bytes: u64,
    pub window_records: u64,
    pub warm_records: u64,
    pub hour_entries: u64,
    pub hour_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub from: i32,
    pub through: Option<i32>,
    pub shift: u32,
    decoder: Decoder,
    pub population: Population,
    keys: Option<BTreeSet<u64>>,
}

#[derive(Clone, Debug)]
pub struct Read {
    pub shift: u32,
    pub first: i64,
    pub closed: ClosedBuckets,
    pub entered: BTreeMap<u64, Held>,
    pub edge: Edge,
    pub gains: Vec<Gain>,
    pub cost: Cost,
}

#[derive(Clone, Debug, Default)]
pub struct Appended {
    pub gains: Vec<Gain>,
    pub cost: Cost,
    pub failed: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gain {
    Hour { hour: i32, changes: Vec<(u64, Held)> },
    Closed { bucket: i64 },
}

impl Read {
    pub fn assembled(shift: u32, first: i64, closed: ClosedBuckets, entered: BTreeMap<u64, Held>, from: i32, through: i32) -> Read {
        let edge = Edge { from, through: Some(through), shift, decoder: Decoder::default(), population: Population::default(), keys: None };
        Read { shift, first, closed, entered, edge, gains: Vec::new(), cost: Cost::default() }
    }

    pub fn hourly(&self) -> Option<BTreeMap<u64, Vec<(i32, Held)>>> {
        if self.shift != 0 {
            return None;
        }
        let mut out: BTreeMap<u64, Vec<(i32, Held)>> = BTreeMap::new();
        let mut was: BTreeMap<u64, Held> = BTreeMap::new();
        for i in 0..self.closed.len() {
            let hour = self.closed.to_map(i);
            let at = i32::try_from(self.first + i as i64).ok()?;
            let keys: BTreeSet<u64> = hour.keys().chain(was.keys()).copied().collect();
            for key in keys {
                let now = hour.get(&key).map_or(Held::Absent, |b| b.end.clone());
                let before = was.get(&key).cloned().unwrap_or_default();
                if now != before || i == 0 && now != Held::Absent {
                    out.entry(key).or_default().push((at, now.clone()));
                }
                if now == Held::Absent {
                    was.remove(&key);
                } else {
                    was.insert(key, now);
                }
            }
        }
        Some(out)
    }
}

pub fn level_for(shift: u32) -> Option<usize> {
    LEVELS.iter().rposition(|&l| l <= shift)
}

fn wanted(keys: Option<&BTreeSet<u64>>, key: u64) -> bool {
    key == RECORDED || keys.is_none_or(|k| k.contains(&key))
}

fn dark_of(held: &Held) -> Option<crate::stream::Dark> {
    match held {
        Held::Dark(dark) => Some(dark.clone()),
        _ => None,
    }
}

struct Window {
    first: i64,
    per: usize,
    skip: usize,
    pieces: Vec<BTreeMap<u64, Vec<(usize, Bucket)>>>,
}

impl Window {
    fn put(&mut self, unit: i64, parts: BTreeMap<u64, Bucket>, keys: Option<&BTreeSet<u64>>, cost: &mut Cost) {
        let n = parts.len() as u64;
        let slot = usize::try_from(unit - self.first).ok().and_then(|rel| Some((rel % self.per, self.pieces.get_mut(rel / self.per)?)));
        let Some((index, slot)) = slot else {
            cost.warm_records += n;
            return;
        };
        cost.window_records += n;
        for (key, b) in parts {
            if wanted(keys, key) {
                slot.entry(key).or_default().push((index, b));
            }
        }
    }

    fn finish(self) -> Vec<BTreeMap<u64, Bucket>> {
        let (per, skip) = (self.per, self.skip);
        self.pieces
            .into_iter()
            .enumerate()
            .map(|(target, parts)| {
                let from = if target == 0 { skip } else { 0 };
                parts
                    .into_iter()
                    .map(|(key, mut pieces)| {
                        pieces.sort_by_key(|(i, _)| *i);
                        let (mut sum, mut reason, mut dark, mut end, mut next) = (Sum::EMPTY, None, None, Held::Absent, from);
                        for (i, b) in pieces {
                            if i > next {
                                sum = sum.then(Sum::held(&Held::Absent));
                            }
                            sum = sum.then(b.sum).vary(crate::level::unlike((reason.as_ref(), dark.as_ref()), (b.reason.as_ref(), b.dark.as_ref())));
                            reason = reason.or(b.reason);
                            dark = dark.or(b.dark);
                            end = b.end;
                            next = i + 1;
                        }
                        if next < per {
                            sum = sum.then(Sum::held(&Held::Absent));
                            end = Held::Absent;
                        }
                        (key, Bucket { sum, end, reason, dark })
                    })
                    .collect()
            })
            .collect()
    }
}

fn unseeded(records: &[Record], hour: i32, required: bool) -> Option<String> {
    (required && !records.iter().any(|r| matches!(r, Record::Seed { .. }))).then(|| format!("the hour stream holds no seed at {hour}, where a read must start"))
}

fn short(shows: i32, needs: i32) -> Result<(), String> {
    if shows < needs {
        return Err(format!("the hour stream shows through {shows}, and the window needs hour {needs}: it is not stored that far yet"));
    }
    Ok(())
}

pub fn read(source: &mut dyn Source, keys: Option<&BTreeSet<u64>>, first: i32, last: i32, shift: u32) -> Result<Read, String> {
    let chunks = source.chunks().to_vec();
    let branch = match (chunks.first(), chunks.last()) {
        (Some(a), Some(z)) => Span::new(a.first(), z.last()).ok_or("an empty branch")?,
        _ => return Err("the branch has no chunk".into()),
    };
    if !branch.contains(first) || !branch.contains(last) || first > last {
        return Err(format!("the window {first}..{last} is not inside the branch {}..{}", branch.first(), branch.last()));
    }
    let (a, b) = (bucket_of(first, shift), bucket_of(last, shift));
    let window_hour = i32::try_from(bucket_start(a, shift)).unwrap_or(i32::MIN).max(branch.first());
    let edge_from = i32::try_from(bucket_start(b, shift)).unwrap_or(i32::MIN).max(branch.first());
    let start = crate::chunk_of(&chunks, window_hour).ok_or("the window starts outside the branch")?;
    let mut cost = Cost::default();
    let level = level_for(shift);
    let unit_shift = level.map_or(0, |l| LEVELS[l]);
    let per = 1usize << (shift - unit_shift);
    let unit_first = bucket_start(a, shift) >> unit_shift;
    let skip = usize::try_from((i64::from(branch.first()) >> unit_shift) - unit_first).unwrap_or(0);
    let mut window = Window { first: unit_first, per, skip, pieces: vec![BTreeMap::new(); usize::try_from(b - a).unwrap_or(0)] };
    let mut decoder = Decoder::default();
    let mut failed: Result<(), String> = Ok(());
    let population = match level {
        Some(level) => {
            let mut reader = LevelReader::only(keys);
            let stop = (bucket_start(b, shift) >> unit_shift) - 1;
            for (chunk, span) in chunks.iter().enumerate().skip(start) {
                let span = level_span(*span, unit_shift);
                let through = i64::from(span.last()).min(stop);
                if through < i64::from(span.first()) {
                    break;
                }
                let through = i32::try_from(through).unwrap_or(span.last());
                let shows = source.level(level, chunk, span.first(), through, &mut |at, bytes| {
                    cost.level_entries += 1;
                    cost.level_bytes += bytes.len() as u64;
                    if failed.is_ok() {
                        failed = reader.entry(i64::from(at), bytes, |unit, parts| window.put(unit, parts, keys, &mut cost)).map_err(|e| e.to_string());
                    }
                })?;
                failed.clone()?;
                if shows < through {
                    return Err(format!("the level of 2^{unit_shift} hours shows through bucket {shows}, and the window needs bucket {through}: it is not stored that far yet"));
                }
                let needs = i64::from(chunks[chunk].last()).min(i64::from(edge_from) - 1);
                if let Ok(needs) = i32::try_from(needs)
                    && needs >= chunks[chunk].first()
                {
                    short(
                        source.hours(chunk, needs, needs, &mut |_, bytes| {
                            cost.hour_entries += 1;
                            cost.hour_bytes += bytes.len() as u64;
                        })?,
                        needs,
                    )?;
                }
            }
            reader.finish(|unit, parts| window.put(unit, parts, keys, &mut cost));
            let edge_chunk = crate::chunk_of(&chunks, edge_from).ok_or("the open bucket is outside the branch")?;
            let segment = i32::try_from((i64::from(edge_from) >> SEGMENT_SHIFT) << SEGMENT_SHIFT).unwrap_or(edge_from).max(chunks[edge_chunk].first());
            if segment < edge_from {
                let mut population = Population::default().only(keys);
                let shows = source.hours(edge_chunk, segment, edge_from - 1, &mut |hour, bytes| {
                    cost.hour_entries += 1;
                    cost.hour_bytes += bytes.len() as u64;
                    if failed.is_err() {
                        return;
                    }
                    match decoder.hour(hour, bytes) {
                        Ok(records) if let Some(why) = unseeded(&records, hour, hour == segment) => failed = Err(why),
                        Ok(records) => drop(population.hour(hour, &records)),
                        Err(e) => failed = Err(e.to_string()),
                    }
                })?;
                failed.clone()?;
                short(shows, edge_from - 1)?;
                population
            } else {
                Population::resume(reader.carried, reader.absent).only(keys)
            }
        }
        None => {
            let mut population = Population::default().only(keys);
            let checkpoint = i32::try_from((i64::from(window_hour) >> SEGMENT_SHIFT) << SEGMENT_SHIFT).unwrap_or(window_hour);
            for (chunk, span) in chunks.iter().enumerate().skip(start) {
                let Ok(through) = i32::try_from(i64::from(span.last()).min(i64::from(edge_from) - 1)) else { break };
                if through < span.first() {
                    break;
                }
                let from = if chunk == start { checkpoint.max(span.first()) } else { span.first() };
                if from > through {
                    break;
                }
                let shows = source.hours(chunk, from, through, &mut |hour, bytes| {
                    cost.hour_entries += 1;
                    cost.hour_bytes += bytes.len() as u64;
                    if failed.is_err() {
                        return;
                    }
                    match decoder.hour(hour, bytes) {
                        Ok(records) if let Some(why) = unseeded(&records, hour, hour == from || segment_starts(hour)) => failed = Err(why),
                        Ok(records) => {
                            population.hour(hour, &records);
                            let parts: BTreeMap<u64, Bucket> = population.state.iter().filter(|(_, h)| **h != Held::Absent).map(|(k, h)| (*k, Bucket { sum: Sum::held(h), end: h.clone(), reason: h.missing().cloned(), dark: dark_of(h) })).collect();
                            window.put(i64::from(hour), parts, keys, &mut cost);
                        }
                        Err(e) => failed = Err(e.to_string()),
                    }
                })?;
                failed.clone()?;
                short(shows, through)?;
            }
            population
        }
    };
    let entered: BTreeMap<u64, Held> = population.state.iter().filter(|(k, h)| wanted(keys, **k) && **h != Held::Absent).map(|(k, h)| (*k, h.clone())).collect();
    let closed = ClosedBuckets::from_maps(window.finish());
    let mut edge = Edge { from: edge_from, through: None, shift, decoder, population, keys: keys.cloned() };
    let mut gains = Vec::new();
    edge.extend(source, last, &mut cost, &mut gains)?;
    Ok(Read { shift, first: a, closed, entered, edge, gains, cost })
}

impl Edge {
    fn extend(&mut self, source: &mut dyn Source, through: i32, cost: &mut Cost, gains: &mut Vec<Gain>) -> Result<(), String> {
        let chunks = source.chunks().to_vec();
        while self.through.is_none_or(|at| at < through) {
            let next = self.through.map_or(self.from, |at| at + 1);
            let chunk = crate::chunk_of(&chunks, next).ok_or("an hour outside the branch")?;
            let (first, last) = (chunks[chunk].first(), through.min(chunks[chunk].last()));
            let mut failed: Result<(), String> = Ok(());
            let shows = source.hours(chunk, next, last, &mut |hour, bytes| {
                cost.hour_entries += 1;
                cost.hour_bytes += bytes.len() as u64;
                if failed.is_err() {
                    return;
                }
                match self.decoder.hour(hour, bytes) {
                    Ok(records) if let Some(why) = unseeded(&records, hour, hour == first || segment_starts(hour)) => {
                        self.decoder.rewind();
                        failed = Err(why);
                    }
                    Ok(records) => {
                        if hour > self.from && i64::from(hour) & ((1i64 << self.shift) - 1) == 0 {
                            gains.push(Gain::Closed { bucket: bucket_of(hour, self.shift) - 1 });
                            self.from = hour;
                        }
                        let keys = self.keys.as_ref();
                        let changes = self.population.hour(hour, &records).into_iter().filter(|(k, _)| wanted(keys, *k)).collect();
                        gains.push(Gain::Hour { hour, changes });
                        self.through = Some(hour);
                    }
                    Err(e) => failed = Err(e.to_string()),
                }
            })?;
            failed?;
            if i64::from(shows) < i64::from(next) - 1 {
                return Err(format!("the hour stream shows through {shows}, and the edge needs hour {} first: it is not stored that far yet", i64::from(next) - 1));
            }
            if shows < last {
                break;
            }
        }
        Ok(())
    }

    pub fn append(&mut self, source: &mut dyn Source, hour: i32) -> Appended {
        let mut appended = Appended::default();
        appended.failed = self.extend(source, hour, &mut appended.cost, &mut appended.gains).err();
        appended
    }
}

pub type Changes = [(i32, Vec<(u64, Held)>)];

struct Running<'a> {
    changes: &'a Changes,
    next: usize,
    state: BTreeMap<u64, Held>,
}

impl<'a> Running<'a> {
    fn new(changes: &'a Changes) -> Self {
        Self { changes, next: 0, state: BTreeMap::new() }
    }

    fn hour(&mut self, hour: i32) -> &'a [(u64, Held)] {
        let mut now: &'a [(u64, Held)] = &[];
        while let Some((at, changes)) = self.changes.get(self.next).filter(|(at, _)| *at <= hour) {
            for (key, held) in changes {
                if *held == Held::Absent {
                    self.state.remove(key);
                } else {
                    self.state.insert(*key, held.clone());
                }
            }
            if *at == hour {
                now = changes;
            }
            self.next += 1;
        }
        now
    }

    fn shown(&self) -> Vec<(u64, Held)> {
        self.state.iter().map(|(key, held)| (*key, held.clone())).collect()
    }
}

pub fn chunk_first(branch: Span, hour: i32) -> Option<i32> {
    let chunks = crate::chunks(branch);
    crate::chunk_of(&chunks, hour).map(|chunk| chunks[chunk].first())
}

pub fn closed_chunks_of(branch: Span, from: i32, changes: &Changes, shift: u32, buckets: std::ops::Range<i64>, shown_only: bool) -> Result<Vec<(i64, Arc<ClosedChunk>)>, String> {
    ClosedChunk::from_changes(branch, from, changes, shift, buckets, shown_only)
}

pub fn closed_of(branch: Span, from: i32, changes: &Changes, shift: u32, buckets: std::ops::Range<i64>) -> Result<Vec<BTreeMap<u64, Bucket>>, String> {
    if buckets.is_empty() {
        return Ok(Vec::new());
    }
    let (a, b) = (buckets.start, buckets.end);
    let window_hour = i32::try_from(bucket_start(a, shift)).unwrap_or(i32::MIN).max(branch.first());
    if !branch.contains(window_hour) {
        return Err("the window starts outside the branch".to_owned());
    }
    if from > window_hour {
        return Err(format!("the change points start at hour {from}, after the window starts at {window_hour}"));
    }
    let mut running = Running::new(changes);
    let mut out = Vec::with_capacity(usize::try_from(b - a).unwrap_or(0));
    for bucket in a..b {
        let lo = i32::try_from(bucket_start(bucket, shift)).unwrap_or(i32::MIN).max(branch.first());
        let hi = i32::try_from(bucket_start(bucket + 1, shift) - 1).unwrap_or(i32::MAX).min(branch.last());
        if lo > hi {
            out.push(BTreeMap::new());
            continue;
        }
        running.hour(lo);
        let mut acc: BTreeMap<u64, (Sum, Held, i32, Option<Arc<str>>, Option<crate::stream::Dark>, bool)> = running
            .state
            .iter()
            .filter(|(_, held)| **held != Held::Absent)
            .map(|(&key, held)| (key, (Sum::EMPTY, held.clone(), lo, held.missing().cloned(), dark_of(held), false)))
            .collect();
        while let Some((at, list)) = running.changes.get(running.next).filter(|(at, _)| *at <= hi) {
            let h = *at;
            for (key, next) in list {
                if *next == Held::Absent {
                    running.state.remove(key);
                } else {
                    running.state.insert(*key, next.clone());
                }
                let entry = acc.entry(*key).or_insert_with(|| (Sum::EMPTY, Held::Absent, lo, None, None, false));
                if entry.1 == *next {
                    continue;
                }
                if h > entry.2 {
                    entry.0 = entry.0.then(Sum::held(&entry.1));
                }
                let next_reason = next.missing();
                let next_dark = dark_of(next);
                entry.5 |= crate::level::unlike((entry.3.as_ref(), entry.4.as_ref()), (next_reason, next_dark.as_ref()));
                if entry.3.is_none() {
                    entry.3 = next_reason.cloned();
                }
                if entry.4.is_none() {
                    entry.4 = next_dark;
                }
                entry.1 = next.clone();
                entry.2 = h;
            }
            running.next += 1;
        }
        let finished = acc
            .into_iter()
            .map(|(key, (sum, state, _, reason, dark, varied))| {
                let sum = sum.then(Sum::held(&state)).vary(varied);
                (key, Bucket { sum, end: state, reason, dark })
            })
            .collect();
        out.push(finished);
    }
    Ok(out)
}

pub fn walked_of(changes: &Changes, from: i32, through: i32) -> (BTreeMap<u64, Held>, Vec<(i32, Vec<(u64, Held)>)>, BTreeMap<u64, Held>) {
    let mut running = Running::new(changes);
    let mut first = BTreeMap::new();
    let mut hours = Vec::with_capacity(usize::try_from(i64::from(through) - i64::from(from) + 1).unwrap_or(0));
    for hour in from..=through {
        let now = running.hour(hour);
        if hour == from {
            first = running.state.clone();
            hours.push((hour, running.shown()));
        } else {
            hours.push((hour, now.to_vec()));
        }
    }
    (first, hours, running.state)
}
