use std::ops::RangeInclusive;

use crate::batch::{Ctx, Scope};
use crate::reader::unreadable;
use crate::{Bucket, Buckets, ColumnId, Hour, Key, Line, Refusal, Summary};

fn align_down(hour: i64, width: i64) -> i64 {
    hour - hour.rem_euclid(width)
}

pub(crate) fn cover(low: i64, high: i64, widest: u32, levels: &[u32]) -> Option<Vec<(u32, i64, u32)>> {
    let mut pieces: Vec<(u32, i64, u32)> = Vec::new();
    let mut at = low;
    while at <= high {
        let width = levels.iter().rev().copied().filter(|&width| width <= widest && width > 0).find(|&width| at.rem_euclid(i64::from(width)) == 0 && at + i64::from(width) - 1 <= high)?;
        match pieces.last_mut() {
            Some((held, first, count)) if *held == width && *first + i64::from(*held) * i64::from(*count) == at => *count += 1,
            _ => pieces.push((width, at, 1)),
        }
        at += i64::from(width);
    }
    Some(pieces)
}

fn merge(into: &mut Bucket, from: &Bucket) {
    into.recorded += from.recorded;
    into.missing += from.missing;
    into.unrecorded += from.unrecorded;
    into.absent += from.absent;
    if let Some(value) = from.value {
        into.value = Some(match into.value {
            None => value,
            Some(held) => Summary { min: held.min.min(value.min), max: held.max.max(value.max), sum: held.sum + value.sum, last: value.last },
        });
    }
}

pub(crate) fn window(ctx: &Ctx<'_>, line: &Line, column: ColumnId, scope: &Scope, hours: RangeInclusive<Hour>, buckets: u32) -> Result<Buckets, Refusal> {
    let resolved = ctx.line(line)?;
    let (start, end) = (i64::from(*hours.start()), i64::from(*hours.end()));
    if buckets == 0 || start > end {
        return Err(Refusal::refused("empty window", "a window was asked of no hours or no buckets"));
    }
    let levels = ctx.inner.source.levels();
    let total = end - start + 1;
    let span = (total / i64::from(buckets)).max(1);
    let widest = levels.iter().rev().copied().find(|&width| width > 0 && i64::from(width) <= span).ok_or_else(|| Refusal::refused("no summary level", format!("the recording holds no summary as fine as {span} hours")))?;
    let width = i64::from(widest);
    let mut bounds: Vec<i64> = (0..i64::from(buckets)).map(|bucket| align_down(start + bucket * total / i64::from(buckets), width)).collect();
    bounds.push(align_down(end, width) + width);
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
            for stretch in stretches.iter().filter(|stretch| i64::from(stretch.last) >= bounds[0] && i64::from(stretch.first) < bounds[bounds.len() - 1]) {
                if ctx.table(stretch.run, column.table).is_ok() {
                    keys.extend_from_slice(&ctx.keys(stretch.run, column.table)?.keys);
                }
            }
            keys.sort_unstable();
            keys.dedup();
            keys
        }
        Scope::Owned(_) | Scope::Chunks(_) => return Err(Refusal::refused("window by owner or chunk", "a chart window is read for listed keys or every key")),
    };
    let count = buckets as usize;
    let mut per_bucket = Vec::with_capacity(keys.len() * count);
    for _ in &keys {
        for bucket in 0..count {
            per_bucket.push(Bucket { first: bounds[bucket] as Hour, last: (bounds[bucket + 1] - 1) as Hour, ..Bucket::default() });
        }
    }
    let mut covered = vec![0i64; count];
    let bucket_of = |hour: i64| bounds.partition_point(|&bound| bound <= hour).saturating_sub(1).min(count - 1);
    for stretch in stretches.iter() {
        let low = i64::from(stretch.first).max(bounds[0]);
        let high = i64::from(stretch.last).min(bounds[count] - 1);
        if low > high {
            continue;
        }
        if ctx.table(stretch.run, column.table).is_err() {
            for hour_bucket in bucket_of(low)..=bucket_of(high) {
                let first = low.max(bounds[hour_bucket]);
                let last = high.min(bounds[hour_bucket + 1] - 1);
                covered[hour_bucket] += last - first + 1;
                for key in 0..keys.len() {
                    per_bucket[key * count + hour_bucket].unrecorded += (last - first + 1) as u32;
                }
            }
            continue;
        }
        let map = ctx.keys(stretch.run, column.table)?;
        let ordinals: Vec<Option<u32>> = keys.iter().map(|&key| map.ordinal(key)).collect();
        let pieces = crate::window::cover(low, high, widest, levels).ok_or_else(|| Refusal::refused("no summary level", "the recording holds no hourly summary for a window's edge"))?;
        for (piece_width, first, blocks) in pieces {
            ctx.admit()?;
            let rows = ctx.inner.source.summary(stretch.run, column, piece_width, first as Hour, blocks).map_err(|error| Refusal::from(unreadable(&error)))?;
            for block in 0..blocks {
                let block_first = first + i64::from(block) * i64::from(piece_width);
                let bucket = bucket_of(block_first);
                covered[bucket] += i64::from(piece_width);
                for (key, ordinal) in ordinals.iter().enumerate() {
                    let into = &mut per_bucket[key * count + bucket];
                    match ordinal.and_then(|ordinal| rows.bucket(ordinal, block)) {
                        Some(from) => merge(into, from),
                        None => into.absent += piece_width,
                    }
                }
            }
        }
    }
    let through = i64::from(resolved.frontier().through);
    for bucket in 0..count {
        let (first, last) = (bounds[bucket], bounds[bucket + 1] - 1);
        let total = last - first + 1;
        let beyond = if resolved.live && last > through { last - through.max(first - 1) } else { 0 };
        let gap = (total - covered[bucket] - beyond).max(0);
        for key in 0..keys.len() {
            let held = &mut per_bucket[key * count + bucket];
            held.beyond = beyond as u32;
            held.gap = gap as u32;
        }
    }
    Ok(Buckets { keys, buckets, per_bucket })
}
