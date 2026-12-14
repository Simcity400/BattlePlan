use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use dataset::chart_read::{self, Read};
use dataset::closed::{CHUNK_BUCKETS, ClosedBuckets, ClosedChunk};
use dataset::fold::refusal_of;
use dataset::level::{Bucket, Held, RECORDED, Sum, bucket_of, bucket_start};
use dataset::live::GAP;
use dataset::stream::Dark;
use dataset::Instance;
use replay_columnar::manifest::Status;
use timeline::Span;
use views::series::Kept;
use views::{Base, Gain, Scope, Slice, Window};
use widget_data::model::series::flag;

use crate::store::{reach, window_at};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    pub hours: u32,
    pub recorded: u32,
    pub unrecorded: u32,
    pub gap: u32,
}

pub struct Walked {
    pub first: BTreeMap<u64, Held>,
    pub hours: Vec<(i32, Vec<(u64, Held)>)>,
}

pub type Shut = (BTreeMap<u64, Bucket>, Coverage);

#[derive(Clone, Debug, Default)]
pub struct ShutChunks {
    pub chunks: Vec<(i64, Arc<ClosedChunk>)>,
    pub coverage: Vec<Coverage>,
}

pub trait Buckets {
    fn span(&self) -> Span;

    fn closed(&mut self, shift: u32, buckets: Range<i64>, going: &dyn Fn() -> bool) -> Result<Option<ShutChunks>, String>;

    fn hours(&mut self, from: i32, through: i32) -> Result<Walked, String>;
}

const COMPACT_SMALL_CHUNKS: usize = 16;

#[derive(Default)]
struct ShutStore {
    chunks: BTreeMap<i64, Arc<ClosedChunk>>,
    coverage: BTreeMap<i64, Coverage>,
}

impl ShutStore {
    fn contains(&self, bucket: i64) -> bool {
        self.coverage.contains_key(&bucket)
    }

    fn insert_range(&mut self, buckets: Range<i64>, shut: ShutChunks) {
        for (bucket, covered) in buckets.zip(shut.coverage) {
            self.coverage.insert(bucket, covered);
        }
        for (first, chunk) in shut.chunks {
            if !chunk.is_empty() {
                self.chunks.insert(first, chunk);
            }
        }
        self.compact_small_runs();
    }

    fn insert_single(&mut self, bucket: i64, chunk: Arc<ClosedChunk>, covered: Coverage) {
        self.coverage.insert(bucket, covered);
        if !chunk.is_empty() {
            self.chunks.insert(bucket, chunk);
        }
        self.compact_small_runs();
    }

    fn compact_small_runs(&mut self) {
        let mut run_keys: Vec<i64> = Vec::new();
        let mut run_chunks: Vec<Arc<ClosedChunk>> = Vec::new();
        let mut run_len = 0usize;
        let mut expected_next: Option<i64> = None;
        let mut to_merge: Vec<(i64, Vec<i64>, Vec<Arc<ClosedChunk>>)> = Vec::new();

        for (&first, chunk) in &self.chunks {
            let len = chunk.len();
            let contiguous = expected_next == Some(first);
            let small = len < CHUNK_BUCKETS / 2;
            if small && (run_keys.is_empty() || (contiguous && run_len + len <= CHUNK_BUCKETS)) {
                run_keys.push(first);
                run_chunks.push(Arc::clone(chunk));
                run_len += len;
                expected_next = Some(first + len as i64);
                continue;
            }
            if run_keys.len() >= COMPACT_SMALL_CHUNKS {
                to_merge.push((run_keys[0], std::mem::take(&mut run_keys), std::mem::take(&mut run_chunks)));
            } else {
                run_keys.clear();
                run_chunks.clear();
            }
            run_len = 0;
            expected_next = None;
            if small {
                run_keys.push(first);
                run_chunks.push(Arc::clone(chunk));
                run_len = len;
                expected_next = Some(first + len as i64);
            }
        }
        if run_keys.len() >= COMPACT_SMALL_CHUNKS {
            to_merge.push((run_keys[0], run_keys, run_chunks));
        }

        for (first, keys, chunks) in to_merge {
            let merged = Arc::new(ClosedChunk::merge(&chunks));
            for key in keys {
                self.chunks.remove(&key);
            }
            self.chunks.insert(first, merged);
        }
    }

    fn slice(&self, range: Range<i64>, lost: &impl Fn(i64) -> String) -> Result<ClosedBuckets, String> {
        if range.is_empty() {
            return Ok(ClosedBuckets::default());
        }
        let mut slices: Vec<(Arc<ClosedChunk>, u8, u8)> = Vec::new();
        let mut cursor = range.start;
        for (&first, chunk) in self.chunks.range(..range.end) {
            let end = first + chunk.len() as i64;
            if end <= cursor {
                continue;
            }
            if first > cursor {
                return Err(lost(cursor));
            }
            let skip = (cursor - first) as u8;
            let take = (end.min(range.end) - cursor) as u8;
            slices.push((Arc::clone(chunk), skip, take));
            cursor += i64::from(take);
            if cursor >= range.end {
                break;
            }
        }
        if cursor < range.end {
            return Err(lost(cursor));
        }
        Ok(ClosedBuckets::from_slices(slices))
    }

    fn coarsen_from(&mut self, src: &ShutStore, src_shift: u32, dst_shift: u32, branch_first: i32) {
        if dst_shift <= src_shift || src.coverage.is_empty() {
            return;
        }
        let d = dst_shift - src_shift;
        let fine_branch_first = bucket_of(branch_first, src_shift);
        let Some((&first_fine, _)) = src.coverage.first_key_value() else { return };
        let Some((&last_fine, _)) = src.coverage.last_key_value() else { return };
        let first_coarse = first_fine >> d;
        let last_coarse = last_fine >> d;
        let mut runs: Vec<Range<i64>> = Vec::new();
        let mut run_start: Option<i64> = None;
        for coarse in first_coarse..=last_coarse {
            if self.coverage.contains_key(&coarse) {
                if let Some(s) = run_start.take() {
                    runs.push(s..coarse);
                }
                continue;
            }
            let fine_lo = (coarse << d).max(fine_branch_first);
            let fine_hi = (coarse + 1) << d;
            let expected = (fine_hi - fine_lo) as usize;
            let mut sum = Coverage::default();
            let mut count = 0usize;
            for (_, cov) in src.coverage.range(fine_lo..fine_hi) {
                sum.hours += cov.hours;
                sum.recorded += cov.recorded;
                sum.unrecorded += cov.unrecorded;
                sum.gap += cov.gap;
                count += 1;
            }
            if count == expected {
                self.coverage.insert(coarse, sum);
                if run_start.is_none() {
                    run_start = Some(coarse);
                }
            } else if let Some(s) = run_start.take() {
                runs.push(s..coarse);
            }
        }
        if let Some(s) = run_start {
            runs.push(s..last_coarse + 1);
        }
        if runs.is_empty() {
            return;
        }
        let src_chunks: Vec<(i64, Arc<ClosedChunk>)> = src.chunks.iter().map(|(&k, v)| (k, Arc::clone(v))).collect();
        for range in runs {
            for (first, chunk) in ClosedChunk::coarsen(&src_chunks, src_shift, dst_shift, branch_first, range, true) {
                if !chunk.is_empty() {
                    self.chunks.insert(first, chunk);
                }
            }
        }
        self.compact_small_runs();
    }

    fn stats(&self) -> (usize, usize, usize) {
        let buckets = self.coverage.len();
        let entries: usize = self.chunks.values().map(|c| c.runs_count()).sum();
        let bytes = self.coverage.len() * (std::mem::size_of::<(i64, Coverage)>() + 16)
            + self.chunks.len() * (std::mem::size_of::<(i64, Arc<ClosedChunk>)>() + 16)
            + self.chunks.values().map(|c| c.bytes()).sum::<usize>();
        (buckets, entries, bytes)
    }
}

#[derive(Default)]
pub struct Stock {
    shut: ShutStore,
    open: Option<Open>,
    kept: Arc<Kept>,
    pub form_cursor: Option<recorder_forms::windows::SeriesCursor>,
    pub reader_cursor: Option<crate::reader_windows::ReaderCursor>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StockMemory {
    pub shut_buckets: usize,
    pub shut_entries: usize,
    pub shut_bytes: usize,
    pub open_entries: usize,
    pub open_bytes: usize,
    pub kept_held: usize,
    pub kept_bytes: usize,
    pub cursor_bytes: usize,
}

impl StockMemory {
    pub fn total_bytes(self) -> usize {
        self.shut_bytes + self.open_bytes + self.kept_bytes + self.cursor_bytes
    }
}

impl Stock {
    pub fn coarsen_from(&mut self, src: &Stock, src_shift: u32, dst_shift: u32, branch_first: i32) {
        self.shut.coarsen_from(&src.shut, src_shift, dst_shift, branch_first);
    }

    pub fn drop_active_state(&mut self) {
        self.open = None;
        self.kept.clear();
        self.form_cursor = None;
        self.reader_cursor = None;
    }

    pub fn kept_held(&self) -> usize {
        self.kept.held()
    }

    pub fn memory(&self) -> StockMemory {
        let (shut_buckets, shut_entries, shut_bytes) = self.shut.stats();
        let (open_entries, open_bytes) = self.open.as_ref().map_or((0, 0), |open| {
            let changes_entries: usize = open.changes.iter().map(|(_, c)| c.len()).sum();
            let entries = open.entered.len() + changes_entries;
            let bytes = open.entered.len() * (std::mem::size_of::<(u64, Held)>() + 16)
                + open.changes.capacity() * std::mem::size_of::<(i32, Vec<(u64, Held)>)>()
                + changes_entries * std::mem::size_of::<(u64, Held)>();
            (entries, bytes)
        });
        let cursor_bytes = self.form_cursor.as_ref().map_or(0, recorder_forms::windows::SeriesCursor::bytes)
            + self.reader_cursor.as_ref().map_or(0, crate::reader_windows::ReaderCursor::bytes);
        StockMemory {
            shut_buckets,
            shut_entries,
            shut_bytes,
            open_entries,
            open_bytes,
            kept_held: self.kept.held(),
            kept_bytes: self.kept.bytes(),
            cursor_bytes,
        }
    }
}

struct Open {
    bucket: i64,
    first: i32,
    edge: i32,
    entered: BTreeMap<u64, Held>,
    changes: Vec<(i32, Vec<(u64, Held)>)>,
    window: Arc<Window>,
}

fn coverage_of_timeline(timeline: &[(i32, Vec<(u64, Held)>)], first: i32, last: i32) -> Coverage {
    let mut coverage = Coverage { hours: u32::try_from(i64::from(last) - i64::from(first) + 1).unwrap_or(0), ..Coverage::default() };
    let mut count = |from: i32, to: i32, held: &Held| {
        let (lo, hi) = (from.max(first), to.min(last));
        if lo > hi {
            return;
        }
        let hours = u32::try_from(i64::from(hi) - i64::from(lo) + 1).unwrap_or(0);
        match held {
            Held::Dark(Dark::Gap(_)) => coverage.gap += hours,
            Held::Dark(Dark::Blind(_)) => coverage.unrecorded += hours,
            _ => coverage.recorded += hours,
        }
    };
    let mut light: Option<(i32, &Held)> = None;
    for (hour, changes) in timeline {
        if *hour > last {
            break;
        }
        if let Some((_, now)) = changes.iter().find(|(key, _)| *key == RECORDED) {
            if let Some((since, was)) = light {
                count(since, hour - 1, was);
            }
            light = Some((*hour, now));
        }
    }
    if let Some((since, was)) = light {
        count(since, last, was);
    }
    coverage
}

pub struct Charted {
    pub first: i32,
    pub last: i32,
    pub shift: u32,
    pub slice: Slice,
    pub coverage: Vec<Coverage>,
}

pub fn shape(span: Span, scope: &Scope, hour: i32) -> (i32, i32, u32) {
    let (first, last) = reach(span, scope, hour);
    (first, last, window_at(span, scope, last).1)
}

#[derive(Clone, Debug)]
pub enum Kind {
    Read(u32),
    Dark(Dark),
}

#[derive(Clone, Debug)]
pub struct Piece {
    pub first: i32,
    pub last: i32,
    pub kind: Kind,
}

fn blind(status: Status) -> Kind {
    Kind::Dark(Dark::Blind(Arc::from(refusal_of(status))))
}

pub fn pieces_of(standings: &recording::Standings) -> Vec<Piece> {
    standings
        .runs
        .iter()
        .map(|run| {
            let kind = match &run.stood {
                recording::Stood::Gap(_) => Kind::Dark(Dark::Gap(Arc::from(GAP))),
                recording::Stood::NotHeld { .. } => blind(Status::NotRecorded),
                recording::Stood::Held { run: held, standing } => match standing {
                    recording::Standing::Complete => Kind::Read(held.0),
                    recording::Standing::Truncated { missing } => blind(Status::Truncated { missing: *missing }),
                    recording::Standing::NotRecorded(_) => blind(Status::NotRecorded),
                    recording::Standing::Unavailable(_) | recording::Standing::Withheld(_) => blind(Status::Unavailable { reason: 0 }),
                },
            };
            Piece { first: run.first, last: run.last, kind }
        })
        .collect()
}

fn content(sum: &Sum) -> bool {
    sum.flags & !(flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER) != 0
}

pub fn shown(mut buckets: BTreeMap<u64, Bucket>) -> BTreeMap<u64, Bucket> {
    buckets.retain(|_, bucket| content(&bucket.sum));
    buckets
}

pub fn chart(source: &mut dyn Buckets, instance: &Instance, scope: &Scope, hour: i32, stock: &mut Stock, going: &dyn Fn() -> bool) -> Result<Option<Charted>, String> {
    let span = source.span();
    let (first, last, shift) = shape(span, scope, hour);
    let (a, b) = (bucket_of(first, shift), bucket_of(last, shift));
    let edge = i32::try_from(bucket_start(b, shift)).unwrap_or(i32::MAX).max(span.first());
    let ahead = b.saturating_add((b - a).max(1));
    stock.kept.keep(a..ahead);
    if let Some(open) = stock.open.take_if(|open| (a..b).contains(&open.bucket) && !stock.shut.contains(open.bucket)) {
        let bucket_end = i32::try_from(bucket_start(open.bucket + 1, shift)).unwrap_or(i32::MAX) - 1;
        let through = open.window.through();
        let mut changes = open.changes;
        let mut ok = true;
        if bucket_end > through {
            match source.hours(through, bucket_end) {
                Ok(walked) => changes.extend(walked.hours.into_iter().skip(1)),
                Err(_) => ok = false,
            }
        }
        if ok {
            let mut timeline: Vec<(i32, Vec<(u64, Held)>)> = Vec::with_capacity(changes.len() + 1);
            if !open.entered.is_empty() {
                timeline.push((open.edge - 1, open.entered.into_iter().collect()));
            }
            timeline.extend(changes);
            if let Ok(mut chunks) = chart_read::closed_chunks_of(span, open.edge, &timeline, shift, open.bucket..open.bucket + 1, true)
                && let Some((_, chunk)) = chunks.pop()
            {
                let covered = coverage_of_timeline(&timeline, open.edge, bucket_end);
                stock.shut.insert_single(open.bucket, chunk, covered);
            }
        }
    }
    let mut at = a;
    while at < b {
        if stock.shut.contains(at) {
            at += 1;
            continue;
        }
        let end = (at..b).find(|bucket| stock.shut.contains(*bucket)).unwrap_or(b);
        let Some(read) = source.closed(shift, at..end, going)? else { return Ok(None) };
        stock.shut.insert_range(at..end, read);
        at = end;
    }
    if !going() {
        return Ok(None);
    }
    let lost = |bucket: i64| format!("{instance} lost bucket {bucket} of its window");
    let coverage = (a..b).map(|bucket| stock.shut.coverage.get(&bucket).copied().ok_or_else(|| lost(bucket))).collect::<Result<Vec<Coverage>, String>>()?;
    let reused = stock.open.as_mut().filter(|open| open.bucket == b && open.first == first);
    let window = match reused {
        Some(open) => {
            let through = open.window.through();
            if last > through {
                let more: Vec<(i32, Vec<(u64, Held)>)> = source.hours(through, last)?.hours.into_iter().skip(1).collect();
                open.changes.extend(more.iter().cloned());
                if !open.window.extend(last, gains_of(more)) {
                    return Err(format!("{instance} could not carry its open bucket on from hour {through} to {last}"));
                }
            }
            Arc::clone(&open.window)
        }
        None => {
            let closed = stock.shut.slice(a..b, &lost)?;
            let opened = edge > span.first();
            let walked = source.hours(if opened { edge - 1 } else { edge }, last)?;
            let (entered, hours) = if opened { (walked.first, walked.hours.into_iter().skip(1).collect::<Vec<_>>()) } else { (BTreeMap::new(), walked.hours) };
            let saved_entered = entered.clone();
            let saved_hours = hours.clone();
            let read = Read::assembled(shift, a, closed, entered, edge, last);
            let window = Window::keeping(Base::Series(Box::new(read)), first, last, gains_of(hours), Arc::clone(&stock.kept));
            stock.open = Some(Open { bucket: b, first, edge, entered: saved_entered, changes: saved_hours, window: Arc::clone(&window) });
            window
        }
    };
    Ok(Some(Charted { first, last, shift, slice: Slice { window, through: last }, coverage }))
}

fn gains_of(hours: impl IntoIterator<Item = (i32, Vec<(u64, Held)>)>) -> Vec<(i32, Gain)> {
    hours.into_iter().map(|(hour, changes)| (hour, Gain::Series(chart_read::Gain::Hour { hour, changes }))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_drop_active_state_clears_open_kept_and_cursors() {
        let mut stock = Stock::default();
        let span = Span::new(0, 64).unwrap();
        let read = Read::assembled(0, 0, ClosedBuckets::default(), BTreeMap::new(), 0, 10);
        let window = Window::keeping(Base::Series(Box::new(read)), span.first(), 10, Vec::new(), Arc::clone(&stock.kept));
        let mut entered = BTreeMap::new();
        entered.insert(1, Held::Value(42));
        stock.open = Some(Open { bucket: 0, first: 0, edge: 0, entered, changes: Vec::new(), window });
        assert!(stock.memory().open_bytes > 0);
        stock.drop_active_state();
        let mem = stock.memory();
        assert_eq!(mem.open_bytes, 0);
        assert_eq!(mem.kept_held, 0);
        assert_eq!(mem.cursor_bytes, 0);
    }
}
