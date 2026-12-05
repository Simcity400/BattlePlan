use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use timeline::Span;
use widget_core::model::series::flag;

use crate::chart_read::{self, Gain, Source, level_for};
use crate::level::{self, Held, LEVELS, RECORDED, Sum, bucket_of, bucket_start, level_span};
use crate::level_tests::{Hour, Op, oracle, plan, write};
use crate::stream::Decoder;
use crate::stream_replay::SeriesReplay;

type Entries = Vec<(i32, Vec<u8>)>;

pub(crate) struct Memory {
    pub(crate) chunks: Vec<Span>,
    hours: Vec<Entries>,
    levels: Vec<[Entries; LEVELS.len()]>,
    pub(crate) shown: Vec<[Option<i32>; 1 + LEVELS.len()]>,
    pub(crate) fail: Option<usize>,
    garble: Option<(i32, Vec<u8>)>,
}

fn serve(entries: &Entries, span: Span, frontier: Option<i32>, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
    if let Some(hour) = [from, through].into_iter().find(|&hour| !span.contains(hour)) {
        return Err(format!("hour {hour} is outside the stored span {}..{}", span.first(), span.last()));
    }
    if from > through {
        return Err(format!("the stored hours are asked for {from}..{through}, a reversed range"));
    }
    let shows = through.min(frontier.unwrap_or(span.last()));
    for (at, bytes) in entries.iter().filter(|(at, _)| (from..=shows).contains(at)) {
        each(*at, bytes);
    }
    Ok(shows)
}

impl Source for Memory {
    fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    fn hours(&mut self, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        if self.fail == Some(chunk) {
            self.fail = None;
            return Err(format!("chunk {chunk} could not be opened"));
        }
        let garble = self.garble.take_if(|(at, _)| (from..=through).contains(at));
        serve(&self.hours[chunk], self.chunks[chunk], self.shown[chunk][0], from, through, &mut |at, bytes| {
            if let Some((_, prefix)) = garble.as_ref().filter(|(hour, _)| *hour == at) {
                let mut w = widget_core::model::Writer { bytes: prefix.clone() };
                w.bytes.extend_from_slice(bytes);
                w.u8(200);
                each(at, &w.bytes);
            } else {
                each(at, bytes);
            }
        })
    }

    fn level(&mut self, level: usize, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        serve(&self.levels[chunk][level], level_span(self.chunks[chunk], LEVELS[level]), self.shown[chunk][level + 1], from, through, each)
    }
}

pub(crate) fn memory(first: i32, plan: &[Hour], cuts: &[u16]) -> (Memory, Entries) {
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
    let shown = vec![[None; 1 + LEVELS.len()]; chunks.len()];
    (Memory { chunks, hours, levels, shown, fail: None, garble: None }, write(first, plan, &[]))
}

fn direct(stream: &Entries, window: i32, last: i32, shift: u32) -> (BTreeMap<i64, BTreeMap<u64, Sum>>, BTreeMap<u64, Held>) {
    let mut decoder = Decoder::default();
    let mut replay = SeriesReplay::default();
    let mut sums: BTreeMap<i64, BTreeMap<u64, (Sum, Option<Held>)>> = BTreeMap::new();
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
                let (sum, first) = at.entry(key).or_insert((Sum::EMPTY, None));
                *sum = crate::testing::summed(*sum, first, &state.get(&key).cloned().unwrap_or_default());
            }
        }
    }
    let sums = sums.into_iter().map(|(at, b)| (at, b.into_iter().map(|(k, (s, _))| (k, s)).filter(|(_, s)| s.flags & !(flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER) != 0).collect())).collect();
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
        let appended = edge.append(&mut source, to + 1);
        if let Some(why) = appended.failed {
            return Err(TestCaseError::fail(why));
        }
        let gains = appended.gains;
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

fn steady(hours: usize) -> Vec<Hour> {
    (0..hours).map(|i| Hour::Lit { fresh: false, ops: vec![Op::Set((i % 6) as u8, (i % 5) as u8)] }).collect()
}

struct Stored {
    _dir: Dir,
    chunks: Vec<Span>,
    files: Vec<Vec<timeline::StreamCursor>>,
}

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn stored(memory: &Memory) -> Stored {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = Dir(std::env::temp_dir().join(format!("dataset-chart-read-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))));
    std::fs::create_dir_all(&dir.0).unwrap();
    let mut files = Vec::new();
    for (c, chunk) in memory.chunks.iter().enumerate() {
        let mut each = Vec::new();
        for f in 0..=LEVELS.len() {
            let (span, entries) = if f == 0 { (*chunk, &memory.hours[c]) } else { (level_span(*chunk, LEVELS[f - 1]), &memory.levels[c][f - 1]) };
            let path = dir.0.join(format!("{c}-{f}.bptl"));
            let key = timeline::CacheKey::new(b"chart read".to_vec(), 1, timeline::ViewKey::new(format!("{c}-{f}")), 1);
            let (first, rest) = entries.split_first().unwrap();
            let mut writer = timeline::StreamWriter::create(&path, &key, span, &first.1).unwrap();
            for (at, bytes) in rest {
                writer.append_hour(*at, bytes).unwrap();
            }
            writer.close().unwrap();
            each.push(timeline::StreamCursor::open(&path, &key, span).unwrap());
        }
        files.push(each);
    }
    Stored { _dir: dir, chunks: memory.chunks.clone(), files }
}

impl Source for Stored {
    fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    fn hours(&mut self, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        self.files[chunk][0].each_hour(from, through, |at, bytes| each(at, bytes)).map(|p| p.shows).map_err(|e| e.to_string())
    }

    fn level(&mut self, level: usize, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        self.files[chunk][level + 1].each_hour(from, through, |at, bytes| each(at, bytes)).map(|p| p.shows).map_err(|e| e.to_string())
    }
}

fn hours_gained(gains: &[Gain]) -> Vec<i32> {
    gains
        .iter()
        .filter_map(|g| match g {
            Gain::Hour { hour, .. } => Some(*hour),
            Gain::Closed { .. } => None,
        })
        .collect()
}

#[test]
fn a_single_hour_at_a_segment_checkpoint_reads_from_the_store() {
    let (memory, _) = memory(0, &steady(1_000), &[]);
    let mut store = stored(&memory);
    for shift in [0, 4, 8] {
        let read = chart_read::read(&mut store, None, 256, 256, shift).unwrap_or_else(|e| panic!("shift {shift}: {e}"));
        assert_eq!(hours_gained(&read.gains), [256], "shift {shift}: the read gains the one hour it was asked for");
    }
    let (mut memory, _) = self::memory(0, &steady(1_000), &[]);
    assert_eq!(hours_gained(&chart_read::read(&mut memory, None, 256, 256, 0).unwrap().gains), [256], "the in-memory source refuses what the store refuses, so the two agree");
}

#[test]
fn a_window_can_start_at_the_minimum_representable_hour() {
    let (mut source, _) = memory(i32::MIN, &steady(100), &[40]);
    for (last, shift) in [(i32::MIN, 0), (i32::MIN, 4), (i32::MIN + 50, 0), (i32::MIN + 50, 4), (i32::MIN + 99, 8)] {
        let read = chart_read::read(&mut source, None, i32::MIN, last, shift).unwrap_or_else(|e| panic!("..{last} at shift {shift}: {e}"));
        let first = i32::try_from(bucket_start(bucket_of(last, shift), shift)).unwrap();
        assert_eq!(hours_gained(&read.gains), (first..=last).collect::<Vec<_>>(), "..{last} at shift {shift}: every hour of the open bucket once");
    }
}

#[test]
fn retrying_a_failed_cross_chunk_append_delivers_every_gain_once() {
    let (mut source, _) = memory(0, &steady(200), &[100]);
    let read = chart_read::read(&mut source, None, 0, 98, 0).unwrap();
    let mut edge = read.edge;
    let mut gained = hours_gained(&read.gains);
    source.fail = Some(1);
    for _ in 0..2 {
        let appended = edge.append(&mut source, 101);
        gained.extend(hours_gained(&appended.gains));
        if let Some(e) = appended.failed {
            assert!(e.contains("could not be opened"), "{e}");
        }
    }
    assert_eq!(gained, (98..=101).collect::<Vec<_>>(), "every hour is gained once, the one before the failed chunk included");
    let mut plan = steady(200);
    plan[99] = Hour::Lit { fresh: false, ops: vec![Op::Missing(1, 0)] };
    let (mut source, _) = memory(0, &plan, &[100]);
    let mut edge = chart_read::read(&mut source, None, 0, 98, 0).unwrap().edge;
    let mut garbage = widget_core::model::Writer::default();
    garbage.u8(9);
    garbage.str("a reason the hour does not hold");
    source.garble = Some((99, garbage.bytes));
    let failed = edge.append(&mut source, 99);
    assert!(failed.failed.is_some() && failed.gains.is_empty(), "an hour that does not decode is not gained");
    let retried = edge.append(&mut source, 99);
    assert_eq!((hours_gained(&retried.gains), retried.failed), (vec![99], None), "and the retry gains it");
    assert_eq!(edge.population.state.get(&1), Some(&Held::Missing(std::sync::Arc::from("the total was not recorded"))), "with the reason the hour holds: the failed decode left the reason table as it was");
}

#[test]
fn a_one_country_window_materializes_only_that_country_and_coverage() {
    let mut out = crate::stream_out::SeriesOut::new(crate::level_tests::ABSENT);
    let stream: Entries = (0..1_000)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            for key in 0..200u64 {
                if hour == 0 || i64::from(hour) % 200 == key as i64 {
                    out.set(key, crate::stream::Reading::Value(i64::from(hour) + key as i64));
                }
            }
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let chunk = Span::new(0, 999).unwrap();
    let levels = level::build(chunk, &stream).unwrap();
    let mut source = Memory { chunks: vec![chunk], hours: vec![stream], levels: vec![levels], shown: vec![[None; 1 + LEVELS.len()]], fail: None, garble: None };
    let keys = BTreeSet::from([5u64]);
    for (first, last, shift) in [(300, 700, 1), (0, 900, 4), (0, 990, 8)] {
        let read = chart_read::read(&mut source, Some(&keys), first, last, shift).unwrap();
        let per = level_for(shift).map_or(1u64 << shift, |l| 1u64 << (shift - LEVELS[l]));
        let buckets = read.closed.len() as u64 + 1;
        let segment = 1u64 << crate::stream::SEGMENT_SHIFT;
        assert!(read.cost.window_records <= 2 * per * buckets && read.cost.warm_records <= 2 * segment, "shift {shift}: {} window and {} warm-up records for one key and coverage over {buckets} buckets", read.cost.window_records, read.cost.warm_records);
        assert!(read.edge.population.state.keys().all(|k| *k == 5 || *k == RECORDED), "shift {shift}: the edge holds only the requested line and coverage: {:?}", read.edge.population.state.keys().collect::<Vec<_>>());
    }
}

#[test]
fn a_window_never_crosses_a_short_read_using_stale_or_future_state() {
    let plan: Vec<Hour> = (0..64).map(|i| Hour::Lit { fresh: false, ops: if i == 16 { vec![Op::Set(1, 4)] } else if i == 0 { vec![Op::Set(1, 1)] } else { Vec::new() } }).collect();
    let (mut source, _) = memory(0, &plan, &[]);
    source.shown[0][1] = Some(0);
    let behind = chart_read::read(&mut source, None, 0, 32, 4);
    assert!(behind.as_ref().is_err_and(|e| e.contains("shows")), "the hour file is ahead of the level: the read says so rather than carry the value of hour 15 across bucket 1: {:?}", behind.map(|r| r.entered));
    let (mut source, _) = memory(0, &plan, &[]);
    source.shown[0][0] = Some(0);
    let ahead = chart_read::read(&mut source, None, 0, 20, 4);
    assert!(ahead.as_ref().is_err_and(|e| e.contains("shows")), "a level ahead of the hour file does not serve hours the hour file does not have: {:?}", ahead.map(|r| r.closed.len()));
    assert!(chart_read::read(&mut source, None, 0, 5, 4).is_ok(), "a window inside what every file shows reads");
}

#[test]
fn a_quiet_blind_hour_stays_blind_when_resumed_from_a_level() {
    let mut plan = vec![Hour::Lit { fresh: false, ops: vec![Op::Set(1, 3)] }, Hour::Lit { fresh: false, ops: Vec::new() }];
    plan.extend((2..21).map(|_| Hour::Blind(0)));
    plan.extend((21..40).map(|_| Hour::Gap));
    plan.extend((40..48).map(|_| Hour::Lit { fresh: false, ops: Vec::new() }));
    let (mut source, stream) = memory(0, &plan, &[]);
    let mut decoder = Decoder::default();
    let mut replay = SeriesReplay::default();
    for (hour, bytes) in &stream {
        replay.hour(*hour, &decoder.hour(*hour, bytes).unwrap(), |_| {});
        for shift in [4, 8] {
            let read = chart_read::read(&mut source, None, 0, *hour, shift).unwrap();
            assert_eq!(read.edge.population.replay().dark(), replay.dark(), "hour {hour} at shift {shift}: the edge resumed at its bucket keeps the darkness and its kind");
        }
    }
}

#[test]
fn an_empty_interior_checkpoint_cannot_turn_a_held_score_into_an_absent_row() {
    let mut plan = vec![Hour::Lit { fresh: false, ops: vec![Op::Set(1, 3)] }];
    plan.extend((1..300).map(|_| Hour::Lit { fresh: false, ops: Vec::new() }));
    let (mut source, stream) = memory(0, &plan, &[]);
    let at = stream.iter().position(|(h, _)| *h == 256).unwrap();
    source.hours[0][at].1.clear();
    let mut tampered = stream;
    tampered[at].1.clear();
    let refused = level::build(Span::new(0, 299).unwrap(), &tampered).expect_err("a segment start without its seed cannot be baked");
    assert!(refused.to_string().contains("seed"), "the builder names the missing seed: {refused}");
    for (first, last, shift) in [(256, 256, 0), (256, 256, 4), (250, 260, 0), (0, 299, 4)] {
        let read = chart_read::read(&mut source, None, first, last, shift);
        assert!(read.as_ref().is_err_and(|e| e.contains("seed")), "{first}..{last} at shift {shift}: the read says the seed is missing rather than lose the held score: {:?}", read.map(|r| r.edge.population.state));
    }
}

#[test]
fn a_later_chunk_seed_cannot_vouch_for_an_earlier_chunks_hour_frontier() {
    let plan: Vec<Hour> = (0..20).map(|i| Hour::Lit { fresh: false, ops: vec![Op::Set(1, (i % 5) as u8)] }).collect();
    let (mut source, _) = memory(4_315, &plan, &[5]);
    source.shown[0][0] = Some(4_315);
    let read = chart_read::read(&mut source, None, 4_315, 4_320, 4);
    assert!(read.as_ref().is_err_and(|e| e.contains("shows")), "the first chunk's hour file shows only 4315: its level cannot be served on the strength of the next chunk's seed: {:?}", read.map(|r| r.closed.len()));
}

#[test]
fn retrying_a_failed_hour_containing_a_seed_restores_the_previous_reason_ids() {
    let mut plan = steady(200);
    plan[90] = Hour::Lit { fresh: false, ops: vec![Op::Missing(1, 0)] };
    plan[99] = Hour::Lit { fresh: false, ops: vec![Op::Missing(2, 0)] };
    let (mut source, _) = memory(0, &plan, &[]);
    let mut edge = chart_read::read(&mut source, None, 0, 98, 0).unwrap().edge;
    let mut garbage = widget_core::model::Writer::default();
    garbage.u8(0);
    garbage.str("a seed the hour does not hold");
    source.garble = Some((99, garbage.bytes));
    let failed = edge.append(&mut source, 99);
    assert!(failed.failed.is_some() && failed.gains.is_empty(), "an hour that does not decode is not gained");
    let retried = edge.append(&mut source, 99);
    assert_eq!((hours_gained(&retried.gains), retried.failed), (vec![99], None), "and the retry gains it");
    assert_eq!(edge.population.state.get(&2), Some(&Held::Missing(std::sync::Arc::from("the total was not recorded"))), "with the reason an earlier hour defined: the failed seed left the reason table as it was");
}

#[test]
fn an_interior_seed_without_visibility_cannot_certify_coverage() {
    let mut plan = vec![Hour::Lit { fresh: false, ops: vec![Op::Set(1, 3)] }];
    plan.extend((1..300).map(|_| Hour::Blind(0)));
    let (mut source, stream) = memory(0, &plan, &[]);
    let at = stream.iter().position(|(h, _)| *h == 256).unwrap();
    let mut header = widget_core::model::Writer::default();
    header.u8(0);
    header.str(crate::level_tests::ABSENT);
    source.hours[0][at].1 = header.bytes.clone();
    let mut tampered = stream;
    tampered[at].1 = header.bytes;
    let refused = level::build(Span::new(0, 299).unwrap(), &tampered).expect_err("a seed that says nothing about what is lit cannot be baked");
    assert!(refused.to_string().contains("neither lit nor dark"), "the builder names it: {refused}");
    let read = chart_read::read(&mut source, None, 256, 256, 0);
    assert!(read.as_ref().is_err_and(|e| e.contains("neither lit nor dark")), "a read starting there says so rather than report recorded coverage: {:?}", read.map(|r| r.edge.population.state));
}

#[test]
fn a_closed_chunk_frontier_probe_counts_its_hour_bytes() {
    let plan: Vec<Hour> = (0..20).map(|i| Hour::Lit { fresh: false, ops: vec![Op::Set(1, (i % 5) as u8)] }).collect();
    let (mut source, _) = memory(4_315, &plan, &[5]);
    let served = |source: &Memory, hours: &[i32]| -> u64 { source.hours.iter().flatten().filter(|(h, _)| hours.contains(h)).map(|(_, b)| b.len() as u64).sum() };
    let level_served: u64 = source.levels[0][0].iter().map(|(_, b)| b.len() as u64).sum();
    let read = chart_read::read(&mut source, None, 4_315, 4_320, 4).unwrap();
    assert!(served(&source, &[4_319]) > 0, "hour 4319 has a payload");
    assert!(level_served > 0, "chunk 0 has a level entry");
    assert_eq!(read.cost.hour_bytes, served(&source, &[4_319, 4_320]), "the read counts the bytes of every hour it was served: the probe of 4319 and the edge's 4320");
    assert_eq!(read.cost.level_bytes, level_served, "the read counts the bytes of every level entry it was served");
}

fn seed_header(sight: bool) -> Vec<u8> {
    let mut w = widget_core::model::Writer::default();
    w.u8(0);
    w.str(crate::level_tests::ABSENT);
    if sight {
        w.u8(1);
        w.u64(0);
    }
    w.bytes
}

#[test]
fn an_unscheduled_bare_seed_is_refused_on_append() {
    let (mut source, _) = memory(0, &steady(200), &[]);
    let at = source.hours[0].iter().position(|(h, _)| *h == 99).unwrap();
    source.hours[0][at].1 = seed_header(false);
    let mut edge = chart_read::read(&mut source, None, 0, 98, 0).unwrap().edge;
    let appended = edge.append(&mut source, 99);
    assert!(appended.failed.as_deref().is_some_and(|e| e.contains("neither lit nor dark")), "a seed that says nothing about what is lit is refused wherever it occurs: {:?}", appended.failed);
}

#[test]
fn a_second_seed_cannot_borrow_the_first_seeds_sight() {
    let (mut source, stream) = memory(0, &steady(300), &[]);
    let at = stream.iter().position(|(h, _)| *h == 256).unwrap();
    let mut twice = seed_header(true);
    twice.extend(seed_header(false));
    source.hours[0][at].1 = twice.clone();
    let mut tampered = stream;
    tampered[at].1 = twice;
    let refused = level::build(Span::new(0, 299).unwrap(), &tampered).expect_err("a second seed without its own mark cannot be baked");
    assert!(refused.to_string().contains("neither lit nor dark"), "the builder names it: {refused}");
    let read = chart_read::read(&mut source, None, 256, 256, 0);
    assert!(read.as_ref().is_err_and(|e| e.contains("neither lit nor dark")), "the read names it: {:?}", read.map(|r| r.edge.population.state));
}

#[test]
fn a_valid_edge_retry_uses_the_reason_from_before_two_refusals() {
    let mut plan = steady(200);
    plan[50] = Hour::Lit { fresh: false, ops: vec![Op::Missing(1, 0)] };
    let (mut source, _) = memory(0, &plan, &[]);
    let at = source.hours[0].iter().position(|(h, _)| *h == 99).unwrap();
    let mut edge = chart_read::read(&mut source, None, 0, 98, 0).unwrap().edge;
    let mut redefined = widget_core::model::Writer { bytes: seed_header(false) };
    redefined.u8(9);
    redefined.str("wrong table");
    source.hours[0][at].1 = redefined.bytes;
    assert!(edge.append(&mut source, 99).failed.is_some(), "a seed with no mark is refused");
    source.hours[0][at].1 = vec![200];
    assert!(edge.append(&mut source, 99).failed.is_some(), "a bad tag is refused");
    let mut valid = widget_core::model::Writer::default();
    valid.u8(5);
    valid.u64(1);
    valid.u64(1);
    source.hours[0][at].1 = valid.bytes;
    let appended = edge.append(&mut source, 99);
    assert_eq!(appended.failed, None);
    let changes: Vec<(u64, Held)> = appended
        .gains
        .into_iter()
        .flat_map(|g| match g {
            Gain::Hour { changes, .. } => changes,
            Gain::Closed { .. } => Vec::new(),
        })
        .collect();
    assert!(changes.contains(&(1, Held::Missing(std::sync::Arc::from("the total was not recorded")))), "the retry reads the reason defined before both refusals: {changes:?}");
}

#[test]
fn a_lower_bound_is_stored_summarised_across_buckets_and_read_back_at_every_zoom() {
    let lit = |ops: Vec<Op>| Hour::Lit { fresh: false, ops };
    let mut plan: Vec<Hour> = (0..64).map(|_| lit(Vec::new())).collect();
    plan[0] = lit(vec![Op::Set(1, 4), Op::Set(2, 3)]);
    plan[10] = lit(vec![Op::AtLeast(1, 2, 0)]);
    plan[20] = lit(vec![Op::AtLeast(1, 3, 0)]);
    plan[40] = lit(vec![Op::Set(1, 4)]);
    plan[50] = lit(vec![Op::Missing(1, 0)]);
    let (mut source, stream) = memory(0, &plan, &[16, 33]);
    let states = crate::testing::hour_states(&stream).unwrap();
    let bound = |v: i64| Held::AtLeast(v, std::sync::Arc::from("some losses have no recorded country"));
    assert_eq!(states[25].1.get(&1), Some(&bound(3)), "the hour stream stores the lower bound with its reason");
    assert_eq!(states[25].1.get(&2), Some(&Held::Value(3)), "beside an exact neighbour");
    let read = chart_read::read(&mut source, None, 0, 63, 4).unwrap();
    let sum = |bucket: usize| read.closed[bucket][&1].sum;
    assert!(sum(0).is_exact() && sum(0).is_partial(), "an exact hour then a bound: {:?}", sum(0));
    assert_eq!((sum(0).min, sum(0).max, sum(0).partial_min, sum(0).partial_max, sum(0).extent()), (4, 4, 2, 2, (2, 4)), "exact and bound extents are kept apart, and drawn together");
    assert!(sum(1).is_partial() && !sum(1).is_exact() && sum(1).flags & (flag::MISSING | flag::BREAK_BEFORE | flag::BREAK_AFTER) == 0, "a bucket of bounds only is partial and unbroken: {:?}", sum(1));
    assert_eq!((sum(1).first, sum(1).last, sum(1).extent()), (2, 3, (2, 3)));
    assert_eq!(read.closed[1][&1].reason, None, "a lower bound is a value, not a missing reading");
    assert_eq!(read.closed[1][&1].end, bound(3), "the bucket ends on the bound");
    assert!(sum(2).is_exact() && sum(2).is_partial(), "a bound then an exact hour again: {:?}", sum(2));
    assert!(!read.closed[0][&2].sum.is_partial(), "an exact neighbour is untouched");
    let summary = sum(1).summary();
    assert!(summary.is_partial() && !summary.is_exact() && (summary.drawn_min(), summary.drawn_max()) == (2.0, 3.0), "the chart's summary carries the bound: {summary:?}");
    for shift in [0, 4, 8, 12] {
        for (a, b) in [(0, 63), (12, 45), (25, 25)] {
            check(0, &plan, &[16, 33], a, b, shift).unwrap_or_else(|e| panic!("shift {shift}, window {a}..{b}: {e}"));
        }
    }
    let hourly = chart_read::read(&mut source, None, 0, 63, 0).unwrap().hourly().unwrap();
    assert_eq!(hourly[&1].iter().filter(|(_, h)| matches!(h, Held::AtLeast(..))).map(|(at, _)| *at).collect::<Vec<_>>(), [10, 20], "an hourly read gives each bound at its hour");
}
