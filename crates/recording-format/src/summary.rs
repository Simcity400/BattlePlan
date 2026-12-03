use crate::bits::{Bytes, Out};
use crate::cell::State;
use crate::envelope::{SectionKind, open_section, section};
use crate::ids::{HOURS_A_DAY, Hour};
use crate::keys::{unzig128, zig128};
use crate::refused::Refused;

pub const LEVELS: u8 = 4;

pub const FANOUT: Hour = 16;

pub fn bucket_hours(level: u8) -> Hour {
    HOURS_A_DAY * FANOUT.pow(u32::from(level))
}

pub fn bucket_of(run_first: Hour, level: u8, hour: Hour) -> Hour {
    let length = bucket_hours(level);
    run_first + (hour - run_first).div_euclid(length) * length
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Values {
    pub first: i64,
    pub last: i64,
    pub min: i64,
    pub max: i64,
    pub sum: i128,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Summary {
    pub recorded: u32,
    pub missing: u32,
    pub unrecorded: u32,
    pub absent: u32,
    pub values: Option<Values>,
}

impl Summary {
    pub fn hours(&self) -> u32 {
        self.recorded + self.missing + self.unrecorded + self.absent
    }

    pub fn add(&mut self, state: State, value: i64, hours: u32) {
        if hours == 0 {
            return;
        }
        match state {
            State::Value => {
                self.recorded += hours;
                let total = i128::from(value) * i128::from(hours);
                self.values = Some(match self.values {
                    None => Values { first: value, last: value, min: value, max: value, sum: total },
                    Some(held) => Values { first: held.first, last: value, min: held.min.min(value), max: held.max.max(value), sum: held.sum + total },
                });
            }
            State::Missing => self.missing += hours,
            State::Unrecorded => self.unrecorded += hours,
            State::Absent => self.absent += hours,
        }
    }

    pub fn merge(&mut self, later: &Summary) {
        self.recorded += later.recorded;
        self.missing += later.missing;
        self.unrecorded += later.unrecorded;
        self.absent += later.absent;
        self.values = match (self.values, later.values) {
            (None, values) | (values, None) => values,
            (Some(early), Some(late)) => Some(Values {
                first: early.first,
                last: late.last,
                min: early.min.min(late.min),
                max: early.max.max(late.max),
                sum: early.sum + late.sum,
            }),
        };
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bucket {
    pub first: Hour,
    pub last: Hour,
    pub columns: Vec<Vec<Summary>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SummaryBlock {
    pub level: u8,
    pub columns: Vec<u32>,
    pub buckets: Vec<Bucket>,
}

impl SummaryBlock {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Out::new();
        SummaryBlock::encode_head(&mut out, self.level, &self.columns, self.buckets.len());
        for bucket in &self.buckets {
            SummaryBlock::encode_bucket(&mut out, bucket);
        }
        section(SectionKind::Summary, &out.bytes)
    }

    pub(crate) fn encode_head(out: &mut Out, level: u8, columns: &[u32], buckets: usize) {
        out.u8(level);
        out.varint(columns.len() as u64);
        for &column in columns {
            out.varint(u64::from(column));
        }
        out.varint(buckets as u64);
    }

    pub(crate) fn encode_bucket(out: &mut Out, bucket: &Bucket) {
        out.zigzag(i64::from(bucket.first));
        out.varint((bucket.last - bucket.first) as u64);
        let keys = bucket.columns.first().map_or(0, Vec::len);
        out.varint(keys as u64);
        for summaries in &bucket.columns {
            debug_assert!(summaries.len() == keys, "every column of a bucket covers the same keys");
            let counters: [fn(&Summary) -> u32; 4] = [|s| s.recorded, |s| s.missing, |s| s.unrecorded, |s| s.absent];
            for count in counters {
                let counts: Vec<u64> = summaries.iter().map(|summary| u64::from(count(summary))).collect();
                out.pack(&counts);
            }
            let held: Vec<Values> = summaries.iter().filter_map(|summary| summary.values).collect();
            let readers: [fn(&Values) -> i64; 4] = [|v| v.first, |v| v.last, |v| v.min, |v| v.max];
            for value in readers {
                let numbers: Vec<i64> = held.iter().map(value).collect();
                out.pack_signed(&numbers);
            }
            for values in &held {
                out.varint128(zig128(values.sum));
            }
        }
    }

    pub fn decode(raw: &[u8]) -> Result<SummaryBlock, Refused> {
        let bad = |detail: &'static str| Refused::damaged("a summary block", detail);
        let mut bytes = open_section(SectionKind::Summary, raw)?;
        let level = bytes.u8()?;
        if level >= LEVELS {
            return Err(bad("names a level this format does not have"));
        }
        let count = bytes.count()?;
        let mut columns = Vec::with_capacity(count.min(bytes.remaining()));
        for _ in 0..count {
            columns.push(bytes.varint_u32()?);
        }
        let count = bytes.count()?;
        let mut buckets = Vec::with_capacity(count.min(bytes.remaining()));
        for _ in 0..count {
            let first = bytes.hour()?;
            let span = bytes.varint_u32()?;
            let last = Hour::try_from(i64::from(first) + i64::from(span)).map_err(|_| bad("ends out of range"))?;
            let keys = bytes.count()?;
            if keys > bytes.remaining().saturating_mul(8).saturating_add(64) {
                return Err(bad("counts more keys than its bytes can hold"));
            }
            let mut held = Vec::with_capacity(columns.len());
            for _ in 0..columns.len() {
                held.push(read_column(&mut bytes, keys)?);
            }
            buckets.push(Bucket { first, last, columns: held });
        }
        bytes.finish("a summary block")?;
        Ok(SummaryBlock { level, columns, buckets })
    }
}

fn read_column(bytes: &mut Bytes<'_>, keys: usize) -> Result<Vec<Summary>, Refused> {
    let mut counts = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for held in &mut counts {
        bytes.unpack(keys, held)?;
    }
    let narrow = |count: u64| u32::try_from(count).map_err(|_| Refused::damaged("a summary block", "counts more hours than a run holds"));
    let mut summaries = Vec::with_capacity(keys);
    for at in 0..keys {
        summaries.push(Summary {
            recorded: narrow(counts[0][at])?,
            missing: narrow(counts[1][at])?,
            unrecorded: narrow(counts[2][at])?,
            absent: narrow(counts[3][at])?,
            values: None,
        });
    }
    let valued = summaries.iter().filter(|summary| summary.recorded > 0).count();
    let mut planes = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for plane in &mut planes {
        bytes.unpack_signed(valued, plane)?;
    }
    let mut next = 0usize;
    for summary in summaries.iter_mut().filter(|summary| summary.recorded > 0) {
        let sum = unzig128(bytes.varint128()?);
        summary.values = Some(Values { first: planes[0][next], last: planes[1][next], min: planes[2][next], max: planes[3][next], sum });
        next += 1;
    }
    Ok(summaries)
}

#[derive(Clone, Debug)]
pub(crate) struct Pyramid {
    run_first: Hour,
    since: Vec<Hour>,
    levels: Vec<Vec<Summary>>,
    starts: Vec<Hour>,
    done: Vec<Vec<Bucket>>,
}

impl Pyramid {
    pub(crate) fn new(run_first: Hour, first: Hour) -> Pyramid {
        Pyramid {
            run_first,
            since: Vec::new(),
            levels: vec![Vec::new(); LEVELS as usize],
            starts: (0..LEVELS).map(|level| bucket_of(run_first, level, first).max(first)).collect(),
            done: vec![Vec::new(); LEVELS as usize],
        }
    }

    pub(crate) fn resumed(run_first: Hour, since: Hour, keys: usize, levels: Vec<Vec<Summary>>, starts: Vec<Hour>) -> Pyramid {
        Pyramid { run_first, since: vec![since; keys], levels, starts, done: vec![Vec::new(); LEVELS as usize] }
    }

    pub(crate) fn grow(&mut self, keys: usize) {
        let held = self.since.len();
        if held < keys {
            self.since.resize(keys, self.starts[0]);
            for (level, summaries) in self.levels.iter_mut().enumerate() {
                let below = if level == 0 { self.starts[0] } else { self.starts[level - 1] };
                let before = (below - self.starts[level]).max(0) as u32;
                let mut absent = Summary::default();
                absent.add(State::Absent, 0, before);
                summaries.resize(held, Summary::default());
                summaries.resize(keys, absent);
            }
        }
    }

    pub(crate) fn fold(&mut self, ordinal: usize, through: Hour, state: State, value: i64) {
        self.grow(ordinal + 1);
        let from = self.since[ordinal];
        if through >= from {
            self.levels[0][ordinal].add(state, value, (through - from + 1) as u32);
        }
        self.since[ordinal] = from.max(through + 1);
    }

    pub(crate) fn ends_bucket(&self, hour: Hour) -> bool {
        (hour - self.run_first + 1).rem_euclid(bucket_hours(0)) == 0
    }

    pub(crate) fn close(&mut self, last: Hour) {
        self.close_level(0, last);
    }

    fn close_level(&mut self, level: usize, last: Hour) {
        let keys = self.since.len();
        let summaries = std::mem::replace(&mut self.levels[level], vec![Summary::default(); keys]);
        if level + 1 < LEVELS as usize {
            let above = &mut self.levels[level + 1];
            above.resize(keys, Summary::default());
            for (held, summary) in above.iter_mut().zip(&summaries) {
                held.merge(summary);
            }
        }
        self.done[level].push(Bucket { first: self.starts[level], last, columns: vec![summaries] });
        self.starts[level] = last + 1;
        let next = level + 1;
        if next < LEVELS as usize && (last - self.run_first + 1).rem_euclid(bucket_hours(next as u8)) == 0 {
            self.close_level(next, last);
        }
    }

    pub(crate) fn finish(&mut self, last: Hour) {
        let keys = self.since.len();
        for level in 0..LEVELS as usize {
            if self.starts[level] <= last {
                let summaries = std::mem::replace(&mut self.levels[level], vec![Summary::default(); keys]);
                if level + 1 < LEVELS as usize {
                    let above = &mut self.levels[level + 1];
                    above.resize(keys, Summary::default());
                    for (held, summary) in above.iter_mut().zip(&summaries) {
                        held.merge(summary);
                    }
                }
                self.done[level].push(Bucket { first: self.starts[level], last, columns: vec![summaries] });
                self.starts[level] = last + 1;
            }
        }
    }

    pub(crate) fn take(&mut self, level: usize) -> Vec<Bucket> {
        std::mem::take(&mut self.done[level])
    }

    pub(crate) fn keys(&self) -> usize {
        self.since.len()
    }

    pub(crate) fn since(&self, ordinal: usize) -> Hour {
        self.since.get(ordinal).copied().unwrap_or(self.starts[0])
    }
}
