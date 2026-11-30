use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use timeline::Span;
use widget_core::model::series::flag;

use crate::chart_read::{self, Gain, Source, level_for};
use crate::level::{self, Held, LEVELS, RECORDED, Sum, bucket_of, bucket_start};
use crate::level_tests::{Hour, oracle, plan, write};
use crate::stream::Decoder;
use crate::stream_replay::SeriesReplay;

type Entries = Vec<(i32, Vec<u8>)>;

struct Memory {
    chunks: Vec<Span>,
    hours: Vec<Entries>,
    levels: Vec<[Entries; LEVELS.len()]>,
}

fn serve(entries: &Entries, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> i32 {
    let mut shows = from - 1;
    for (at, bytes) in entries.iter().filter(|(at, _)| (from..=through).contains(at)) {
        each(*at, bytes);
        shows = *at;
    }
    shows
}

impl Source for Memory {
    fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    fn hours(&mut self, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        Ok(serve(&self.hours[chunk], from, through, each))
    }

    fn level(&mut self, level: usize, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        Ok(serve(&self.levels[chunk][level], from, through, each))
    }
}

fn memory(first: i32, plan: &[Hour], cuts: &[u16]) -> (Memory, Entries) {
    let last = first + i32::try_from(plan.len()).unwrap_or(1) - 1;
    let mut starts: Vec<i32> = cuts.iter().map(|c| first + i32::from(*c)).filter(|h| *h > first && *h <= last).collect();
    starts.sort_unstable();
    starts.dedup();
    let parts = write(first, plan, &starts);
    let mut firsts = vec![first];
    firsts.extend(&starts);
    let chunks: Vec<Span> = firsts.iter().enumerate().map(|(i, &f)| Span::new(f, firsts.get(i + 1).map_or(last, |n| n - 1)).unwrap()).collect();
    let hours: Vec<Entries> = chunks.iter().map(|c| parts.iter().filter(|(h, _)| c.contains(*h)).cloned().collect()).collect();
    let levels = chunks.iter().zip(&hours).map(|(c, h)| level::build(*c, h).unwrap()).collect();
    (Memory { chunks, hours, levels }, write(first, plan, &[]))
}

fn direct(stream: &Entries, window: i32, last: i32, shift: u32) -> (BTreeMap<i64, BTreeMap<u64, Sum>>, BTreeMap<u64, Held>) {
    let mut decoder = Decoder::default();
    let mut replay = SeriesReplay::default();
    let mut sums: BTreeMap<i64, BTreeMap<u64, Sum>> = BTreeMap::new();
    let mut keys: BTreeSet<u64> = BTreeSet::from([RECORDED]);
    let mut scan = SeriesReplay::default();
    let mut d = Decoder::default();
    for (hour, bytes) in stream {
        scan.hour(*hour, &d.hour(*hour, bytes).unwrap(), |_| {});
        keys.extend(scan.lines.keys().copied());
    }
    let mut state = BTreeMap::new();
    let open = bucket_of(last, shift);
    for (hour, bytes) in stream.iter().filter(|(h, _)| *h <= last) {
        replay.hour(*hour, &decoder.hour(*hour, bytes).unwrap(), |_| {});
        state = oracle(&replay);
        if *hour >= window && bucket_of(*hour, shift) < open {
            let at = sums.entry(bucket_of(*hour, shift)).or_default();
            for &key in &keys {
                let sum = at.entry(key).or_insert(Sum::EMPTY);
                *sum = sum.then(Sum::held(&state.get(&key).cloned().unwrap_or_default()));
            }
        }
    }
    for b in sums.values_mut() {
        b.retain(|_, s| s.flags & !(flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER) != 0);
    }
    (sums, state)
}

fn check(first: i32, hours: &[Hour], cuts: &[u16], a: u16, b: u16, shift: u32) -> Result<(), TestCaseError> {
    let (mut source, stream) = memory(first, hours, cuts);
    let last_hour = first + i32::try_from(hours.len()).unwrap_or(1) - 1;
    let n = i32::try_from(hours.len()).unwrap_or(1);
    let (lo, hi) = (first + i32::from(a) % n, first + i32::from(b) % n);
    let (from, to) = (lo.min(hi), lo.max(hi));
    let read = chart_read::read(&mut source, None, from, to, shift).map_err(TestCaseError::fail)?;
    let window = i32::try_from(bucket_start(bucket_of(from, shift), shift)).unwrap_or(first).max(first);
    let (want, lines) = direct(&stream, window, to, shift);
    for (i, got) in read.closed.iter().enumerate() {
        let bucket = read.first + i as i64;
        let got: BTreeMap<u64, Sum> = got.iter().filter(|(_, b)| b.sum.flags & !(flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER) != 0).map(|(k, b)| (*k, b.sum)).collect();
        let expected = want.get(&bucket).cloned().unwrap_or_default();
        prop_assert_eq!(&got, &expected, "window {}..{} at shift {}: bucket {} (chunks {:?})", from, to, shift, bucket, source.chunks.iter().map(|c| c.first()).collect::<Vec<_>>());
    }
    let edge: BTreeMap<u64, Held> = read.edge.population.state.iter().filter(|(_, h)| **h != Held::Absent).map(|(k, h)| (*k, h.clone())).collect();
    prop_assert_eq!(&edge, &lines, "window {}..{} at shift {}: the open edge holds the hour's state", from, to, shift);
    let per = level_for(shift).map_or(1u64 << shift, |l| 1u64 << (shift - LEVELS[l]));
    prop_assert!(per <= 16, "a bucket at shift {} folds {} stored records per key", shift, per);
    let keys = want.values().map(|b| b.len() as u64).max().unwrap_or(0) + 1;
    prop_assert!(read.cost.window_records <= per * keys * read.closed.len() as u64 + per * keys, "window records {} for {} buckets of {} keys", read.cost.window_records, read.closed.len(), keys);
    if level_for(shift).is_none() {
        let segment = 1u64 << crate::stream::SEGMENT_SHIFT;
        let span = u64::try_from(to - window + 1).unwrap_or(0);
        prop_assert!(read.cost.hour_entries < span + segment, "a window of {} hours at shift {} read {} hour entries: it starts at the segment seed, not the chunk start", span, shift, read.cost.hour_entries);
    }
    if to < last_hour {
        let mut edge = read.edge;
        let (gains, _) = edge.append(&mut source, to + 1).map_err(TestCaseError::fail)?;
        prop_assert!(gains.iter().any(|g| matches!(g, Gain::Hour { hour, .. } if *hour == to + 1)), "appending an hour gains that hour");
        let closes = bucket_of(to + 1, shift) != bucket_of(to, shift);
        prop_assert_eq!(gains.iter().any(|g| matches!(g, Gain::Closed { .. })), closes, "the open bucket closes exactly when the hour starts a new one");
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(48), failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn a_window_read_at_any_shift_is_the_hour_stream_bucketed((first, hours) in plan(), cuts in proptest::collection::vec(0..1_400u16, 0..4), a in any::<u16>(), b in any::<u16>(), shift in 0..14u32) {
        check(first, &hours, &cuts, a, b, shift)?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(48), failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn an_hourly_window_reads_as_the_hours_themselves((first, hours) in plan(), cuts in proptest::collection::vec(0..1_400u16, 0..4), a in any::<u16>(), b in any::<u16>()) {
        let (mut source, stream) = memory(first, &hours, &cuts);
        let n = i32::try_from(hours.len()).unwrap_or(1);
        let (lo, hi) = (first + i32::from(a) % n, first + i32::from(b) % n);
        let (from, to) = (lo.min(hi), lo.max(hi));
        let read = chart_read::read(&mut source, None, from, to, 0).map_err(TestCaseError::fail)?;
        let hourly = read.hourly().ok_or_else(|| TestCaseError::fail("an hourly read gives its hours"))?;
        let mut d = Decoder::default();
        let mut replay = SeriesReplay::default();
        let mut want: BTreeMap<u64, Vec<(i32, Held)>> = BTreeMap::new();
        let mut was: BTreeMap<u64, Held> = BTreeMap::new();
        for (hour, bytes) in stream.iter().filter(|(h, _)| *h < to) {
            replay.hour(*hour, &d.hour(*hour, bytes).unwrap(), |_| {});
            let now = oracle(&replay);
            if *hour == from {
                was.clear();
            }
            if *hour >= from {
                for key in now.keys().chain(was.keys()).copied().collect::<BTreeSet<u64>>() {
                    let (x, y) = (was.get(&key).cloned().unwrap_or_default(), now.get(&key).cloned().unwrap_or_default());
                    if x != y || *hour == from && y != Held::Absent {
                        want.entry(key).or_default().push((*hour, y));
                    }
                }
            }
            was = now;
        }
        prop_assert_eq!(&hourly, &want, "window {}..{}", from, to);
    }
}
