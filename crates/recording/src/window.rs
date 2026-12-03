use std::ops::RangeInclusive;
use std::sync::Arc;

use recording_format::{LEVELS, State, bucket_hours};

use crate::batch::{Ctx, Scope};
use crate::plane::{ABSENT, MISSING, Plane, UNRECORDED, VALUE};
use crate::scan::standing_segments;
use crate::source::{RunInfo, SummaryBlock, TableInfo};
use crate::{Bucket, Buckets, ColumnId, Hour, Key, Line, Refusal, Scalar, Summary};

const DAY: Hour = 24;

fn number(plane: &Plane, ordinal: usize) -> i64 {
    match plane.scalar(ordinal) {
        Scalar::Int(value) => value,
        Scalar::Uint(value) => value as i64,
        Scalar::Bool(value) => i64::from(value),
        Scalar::Bytes(_) => 0,
    }
}

fn add(summary: &mut Summary, plane: &Plane, ordinal: usize, values: bool, hours: Hour) {
    if hours <= 0 {
        return;
    }
    let hours = hours as u32;
    match plane.state(ordinal) {
        ABSENT => summary.add(State::Absent, 0, hours),
        _ if !values => summary.add(State::Unrecorded, 0, hours),
        VALUE => summary.add(State::Value, number(plane, ordinal), hours),
        MISSING => summary.add(State::Missing, 0, hours),
        UNRECORDED => summary.add(State::Unrecorded, 0, hours),
        _ => summary.add(State::Absent, 0, hours),
    }
}

struct Wanted<'a> {
    ordinals: &'a [Option<u32>],
    slot: Vec<usize>,
}

impl<'a> Wanted<'a> {
    fn new(ordinals: &'a [Option<u32>]) -> Self {
        let top = ordinals.iter().flatten().max().map_or(0, |&top| top as usize + 1);
        let mut slot = vec![usize::MAX; top];
        for (at, ordinal) in ordinals.iter().enumerate() {
            if let Some(ordinal) = ordinal {
                slot[*ordinal as usize] = at;
            }
        }
        Self { ordinals, slot }
    }

    fn of(&self, ordinal: u32) -> Option<usize> {
        self.slot.get(ordinal as usize).copied().filter(|&at| at != usize::MAX)
    }
}

fn fold(ctx: &Ctx<'_>, run: &RunInfo, info: &TableInfo, column: ColumnId, low: Hour, high: Hour, wanted: &Wanted<'_>, sums: &mut [Summary]) -> Result<(), Refusal> {
    for (first, last, values) in standing_segments(info, low, high) {
        let (_, mut epoch) = ctx.epoch_at(run, info, column, first)?;
        let mut plane = Plane::new(epoch.snapshot.kind);
        plane.assign(&epoch.snapshot);
        let mut cursor = epoch.changes.through(first);
        plane.apply(&epoch.changes, 0..cursor);
        let mut since = vec![first; wanted.ordinals.len()];
        loop {
            let stop = last.min(epoch.last);
            while cursor < epoch.changes.len() && epoch.changes.hours[cursor] <= stop {
                let hour = epoch.changes.hours[cursor];
                let ordinal = epoch.changes.ordinals[cursor];
                if let Some(at) = wanted.of(ordinal) {
                    add(&mut sums[at], &plane, ordinal as usize, values, hour - since[at]);
                    since[at] = hour;
                }
                plane.apply(&epoch.changes, cursor..cursor + 1);
                cursor += 1;
            }
            if stop >= last {
                break;
            }
            let next = epoch.last + 1;
            let entry = ctx.entry(run, info, column, next)?;
            epoch = ctx.epoch(run.id, column, &entry)?;
            for (at, ordinal) in wanted.ordinals.iter().enumerate() {
                let Some(ordinal) = ordinal else { continue };
                let ordinal = *ordinal as usize;
                if plane.cell(ordinal) != epoch.snapshot.cell(ordinal) {
                    add(&mut sums[at], &plane, ordinal, values, next - since[at]);
                    since[at] = next;
                }
            }
            plane.assign(&epoch.snapshot);
            cursor = 0;
        }
        for (at, ordinal) in wanted.ordinals.iter().enumerate() {
            match ordinal {
                Some(ordinal) => add(&mut sums[at], &plane, *ordinal as usize, values, last + 1 - since[at]),
                None => sums[at].add(State::Absent, 0, (last - first + 1) as u32),
            }
        }
    }
    Ok(())
}

fn stored(ctx: &Ctx<'_>, run: &RunInfo, info: &TableInfo, position: u32, hour: Hour, last: Hour) -> Result<Option<(Arc<SummaryBlock>, usize, usize)>, Refusal> {
    for level in (0..LEVELS).rev() {
        let length = bucket_hours(level);
        if (hour - run.first).rem_euclid(length) != 0 {
            continue;
        }
        let at = info.summaries.partition_point(|entry| (entry.level, entry.first) <= (level, hour));
        let Some(entry) = at.checked_sub(1).map(|at| &info.summaries[at]).filter(|entry| entry.level == level && entry.last >= hour) else { continue };
        let block = ctx.summary(run.id, info.table, entry)?;
        let Some(column) = block.columns.iter().position(|&held| held == position) else { continue };
        let Ok(index) = block.buckets.binary_search_by_key(&hour, |bucket| bucket.first) else { continue };
        if block.buckets[index].last > last {
            continue;
        }
        return Ok(Some((block, index, column)));
    }
    Ok(None)
}

fn absent(sums: &mut [Summary], hours: Hour) {
    if hours > 0 {
        sums.iter_mut().for_each(|sum| sum.add(State::Absent, 0, hours as u32));
    }
}

fn opened(ctx: &Ctx<'_>, run: &RunInfo, info: &TableInfo, column: ColumnId) -> Result<Option<Hour>, Refusal> {
    for year in 0..info.years {
        if let Some(entry) = ctx.page(run.id, column, year)?.epochs.first() {
            return Ok(Some(entry.first));
        }
    }
    Ok(None)
}

fn stores_none(kind: Option<crate::Kind>) -> bool {
    matches!(kind, Some(crate::Kind::OptionalI32 | crate::Kind::OptionalU32 | crate::Kind::OptionalI64 | crate::Kind::OptionalU64))
}

fn fill(ctx: &Ctx<'_>, run: &RunInfo, info: &TableInfo, column: ColumnId, low: Hour, high: Hour, wanted: &Wanted<'_>, sums: &mut [Summary]) -> Result<(), Refusal> {
    let Some(opened) = opened(ctx, run, info, column)? else {
        absent(sums, high - low + 1);
        return Ok(());
    };
    if opened > high {
        absent(sums, high - low + 1);
        return Ok(());
    }
    let low = if opened > low {
        absent(sums, opened - low);
        opened
    } else {
        low
    };
    let position = info.position(column.field).filter(|_| !stores_none(info.kind(column.field)));
    let Some(position) = position else {
        return fold(ctx, run, info, column, low, high, wanted, sums);
    };
    let mut hour = low;
    let mut pending: Option<Hour> = None;
    while hour <= high {
        match stored(ctx, run, info, position, hour, high)? {
            Some((block, index, at)) => {
                if let Some(from) = pending.take() {
                    fold(ctx, run, info, column, from, hour - 1, wanted, sums)?;
                }
                let bucket = &block.buckets[index];
                let hours = (bucket.last - bucket.first + 1) as u32;
                let held = &bucket.columns[at];
                for (slot, ordinal) in wanted.ordinals.iter().enumerate() {
                    match ordinal.and_then(|ordinal| held.get(ordinal as usize)) {
                        Some(summary) => sums[slot].merge(summary),
                        None => sums[slot].add(State::Absent, 0, hours),
                    }
                }
                hour = bucket.last + 1;
            }
            None => {
                pending.get_or_insert(hour);
                let next = run.first + ((hour - run.first).div_euclid(DAY) + 1) * DAY;
                hour = next.min(high + 1);
            }
        }
    }
    if let Some(from) = pending {
        fold(ctx, run, info, column, from, high, wanted, sums)?;
    }
    Ok(())
}

pub(crate) fn window(ctx: &Ctx<'_>, line: &Line, column: ColumnId, scope: &Scope, hours: RangeInclusive<Hour>, buckets: u32) -> Result<Buckets, Refusal> {
    let resolved = ctx.line(line)?;
    let (start, end) = (*hours.start(), *hours.end());
    if buckets == 0 || start > end {
        return Err(Refusal::refused("empty window", "a window was asked of no hours or no buckets"));
    }
    let length = i64::from(end) - i64::from(start) + 1;
    let bounds: Vec<Hour> = (0..=i64::from(buckets)).map(|bucket| start + ((bucket * length) / i64::from(buckets)) as Hour).collect();
    let count = buckets as usize;
    let stretches = &resolved.line.stretches;
    let keys: Vec<Key> = match scope {
        Scope::Listed(listed) => {
            let mut keys = listed.to_vec();
            keys.sort_unstable();
            keys.dedup();
            keys
        }
        Scope::All => {
            let mut keys = Vec::new();
            for stretch in stretches.iter().filter(|stretch| stretch.last >= start && stretch.first <= end) {
                if ctx.table(stretch.run, column.table).is_ok() {
                    keys.extend_from_slice(&ctx.keys(stretch.run, column.table)?.keys);
                }
            }
            keys.sort_unstable();
            keys.dedup();
            keys
        }
        Scope::Owned(_) | Scope::Chunks(_) => {
            return Err(Refusal::refused("window by owner or chunk", "a chart window spans sessions whose ordinals and owners differ; it is read for listed keys or every key"));
        }
    };
    let mut per_bucket = Vec::with_capacity(keys.len() * count);
    for _ in &keys {
        for bucket in 0..count {
            per_bucket.push(Bucket { first: bounds[bucket], last: bounds[bucket + 1] - 1, ..Bucket::default() });
        }
    }
    let mut covered = vec![0i64; count];
    let bucket_of = |hour: Hour| bounds.partition_point(|&bound| bound <= hour).saturating_sub(1).min(count - 1);
    for stretch in stretches.iter() {
        let low = stretch.first.max(start);
        let high = stretch.last.min(end);
        if low > high {
            continue;
        }
        let table = ctx.table(stretch.run, column.table);
        let map = match &table {
            Ok(_) => Some(ctx.keys(stretch.run, column.table)?),
            Err(_) => None,
        };
        let ordinals: Vec<Option<u32>> = keys.iter().map(|&key| map.as_ref().and_then(|map| map.ordinal(key))).collect();
        let wanted = Wanted::new(&ordinals);
        for bucket in bucket_of(low)..=bucket_of(high) {
            let first = low.max(bounds[bucket]);
            let last = high.min(bounds[bucket + 1] - 1);
            if first > last {
                continue;
            }
            covered[bucket] += i64::from(last - first + 1);
            let mut sums = vec![Summary::default(); keys.len()];
            match &table {
                Ok((run, info)) => fill(ctx, run, info, column, first, last, &wanted, &mut sums)?,
                Err(_) => sums.iter_mut().for_each(|sum| sum.add(State::Unrecorded, 0, (last - first + 1) as u32)),
            }
            for (key, sum) in sums.iter().enumerate() {
                per_bucket[key * count + bucket].summary.merge(sum);
            }
        }
    }
    let through = resolved.frontier().through;
    for bucket in 0..count {
        let (first, last) = (bounds[bucket], bounds[bucket + 1] - 1);
        let total = i64::from(last) - i64::from(first) + 1;
        let beyond = if resolved.live && last > through { i64::from(last) - i64::from(through.max(first - 1)) } else { 0 };
        let gap = (total - covered[bucket] - beyond).max(0);
        for key in 0..keys.len() {
            let held = &mut per_bucket[key * count + bucket];
            held.beyond = beyond as u32;
            held.gap = gap as u32;
        }
    }
    Ok(Buckets { keys, buckets, per_bucket })
}
