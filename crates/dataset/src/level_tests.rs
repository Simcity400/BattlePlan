use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use timeline::{CacheKey, Span, StreamCursor, StreamWriter, ViewKey};
use widget_core::model::series::flag;

use crate::level::{self, Bucket, Held, LEVELS, LevelReader, Sum, bucket_of, level_span};
use crate::stream::{Dark, Decoder, Reading};
use crate::stream_out::SeriesOut;
use crate::stream_replay::SeriesReplay;

pub(crate) const ABSENT: &str = "Scores holds no row for this country at this hour";
const WHY: [&str; 3] = ["the total was not recorded", "the inputs were not complete", GAP];
const GAP: &str = "No session was recorded at this hour";
const BOUND: [&str; 2] = ["some losses have no recorded country", "raids in a gap are not counted"];

#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    Set(u8, u8),
    Missing(u8, u8),
    AtLeast(u8, u8, u8),
    Gone(u8),
}

#[derive(Clone, Debug)]
pub(crate) enum Hour {
    Lit { fresh: bool, ops: Vec<Op> },
    Blind(u8),
    Gap,
}

fn hour() -> impl Strategy<Value = Hour> {
    let op = prop_oneof![6 => (0..6u8, 0..5u8).prop_map(|(k, v)| Op::Set(k, v)), 1 => (0..6u8, 0..2u8).prop_map(|(k, w)| Op::Missing(k, w)), 1 => (0..6u8, 0..5u8, 0..2u8).prop_map(|(k, v, w)| Op::AtLeast(k, v, w)), 1 => (0..6u8).prop_map(Op::Gone)];
    prop_oneof![
        30 => (proptest::bool::weighted(0.03), proptest::collection::vec(op, 0..3)).prop_map(|(fresh, ops)| Hour::Lit { fresh, ops }),
        1 => (0..3u8).prop_map(Hour::Blind),
        1 => Just(Hour::Gap),
    ]
}

pub(crate) fn plan() -> impl Strategy<Value = (i32, Vec<Hour>)> {
    (0..9_000i32, proptest::collection::vec(hour(), 1..1_400))
}

pub(crate) fn write(first: i32, hours: &[Hour], seeds: &[i32]) -> Vec<(i32, Vec<u8>)> {
    let mut out = SeriesOut::new(ABSENT);
    let mut held: BTreeMap<u8, ()> = BTreeMap::new();
    let mut stream = Vec::new();
    for (i, planned) in hours.iter().enumerate() {
        let hour = first + i32::try_from(i).unwrap_or(0);
        out.begin(hour);
        match planned {
            Hour::Gap => out.dark(Dark::Gap(Arc::from(GAP))),
            Hour::Blind(w) => out.dark(Dark::Blind(Arc::from(WHY[usize::from(*w)]))),
            Hour::Lit { fresh, ops } => {
                let listing = out.lit() || *fresh;
                if listing {
                    for &k in held.keys() {
                        out.set(u64::from(k), Reading::Value(100 + i64::from(k)));
                    }
                }
                for op in ops {
                    match *op {
                        Op::Set(k, v) => {
                            held.insert(k, ());
                            out.set(u64::from(k), Reading::Value(i64::from(v)));
                        }
                        Op::Missing(k, w) => {
                            held.insert(k, ());
                            out.set(u64::from(k), Reading::Missing(Arc::from(WHY[usize::from(w)])));
                        }
                        Op::AtLeast(k, v, w) => {
                            held.insert(k, ());
                            out.set(u64::from(k), Reading::AtLeast(i64::from(v), Arc::from(BOUND[usize::from(w)])));
                        }
                        Op::Gone(k) => {
                            held.remove(&k);
                            out.gone(u64::from(k));
                        }
                    }
                }
            }
        }
        if matches!(planned, Hour::Gap | Hour::Blind(_)) {
            held.clear();
        }
        let mut bytes = Vec::new();
        if hour == first || seeds.contains(&hour) {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        stream.push((hour, bytes));
    }
    stream
}

type Read = BTreeMap<(usize, i64), BTreeMap<u64, Bucket>>;

fn read(levels: &[[Vec<(i32, Vec<u8>)>; LEVELS.len()]]) -> Result<Read, TestCaseError> {
    let mut out = Read::new();
    for l in 0..LEVELS.len() {
        let mut reader = LevelReader::default();
        for chunk in levels {
            for (bucket, bytes) in &chunk[l] {
                reader.entry(i64::from(*bucket), bytes, |at, b| {
                    out.insert((l, at), b);
                }).map_err(|e| TestCaseError::fail(format!("level {l} bucket {bucket} does not decode: {e}")))?;
            }
        }
        reader.finish(|at, b| {
            out.insert((l, at), b);
        });
    }
    Ok(out)
}

pub(crate) fn oracle(replay: &SeriesReplay) -> BTreeMap<u64, Held> {
    let mut state: BTreeMap<u64, Held> = BTreeMap::new();
    if replay.dark().is_none() {
        for (&key, (reading, _)) in &replay.lines {
            state.insert(key, Held::of(reading));
        }
    }
    state.insert(level::RECORDED, match replay.dark() {
        Some(dark) => Held::Dark(dark.clone()),
        None => Held::Value(1),
    });
    state
}

fn direct(stream: &[(i32, Vec<u8>)]) -> BTreeMap<(usize, i64), BTreeMap<u64, Sum>> {
    let mut decoder = Decoder::default();
    let mut replay = SeriesReplay::default();
    let mut out: BTreeMap<(usize, i64), BTreeMap<u64, (Sum, Option<Held>)>> = BTreeMap::new();
    let all: Vec<u64> = {
        let mut d = Decoder::default();
        let mut keys: Vec<u64> = stream.iter().flat_map(|(h, b)| d.hour(*h, b).unwrap()).filter_map(|r| match r {
            crate::stream::Record::Set { key, .. } => Some(key),
            _ => None,
        }).collect();
        keys.push(level::RECORDED);
        keys.sort_unstable();
        keys.dedup();
        keys
    };
    for (hour, bytes) in stream {
        let records = decoder.hour(*hour, bytes).unwrap();
        replay.hour(*hour, &records, |_| {});
        let state = oracle(&replay);
        for (l, &shift) in LEVELS.iter().enumerate() {
            let at = out.entry((l, bucket_of(*hour, shift))).or_default();
            for &key in &all {
                let held = state.get(&key).cloned().unwrap_or_default();
                let (sum, first) = at.entry(key).or_insert((Sum::EMPTY, None));
                *sum = crate::testing::summed(*sum, first, &held);
            }
        }
    }
    out.into_iter().map(|(at, buckets)| (at, buckets.into_iter().map(|(k, (s, _))| (k, s)).filter(|(_, s)| s.flags & !(flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER) != 0).collect())).collect()
}

fn verified(name: &str, span: Span, entries: &[(i32, Vec<u8>)]) -> Result<(), TestCaseError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!("dataset-levels-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("level.bptl");
    let key = CacheKey::new(b"levels".to_vec(), 1, ViewKey::new(name), 1);
    let result = (|| {
        let (first, rest) = entries.split_first().ok_or_else(|| TestCaseError::fail("a level has no entry"))?;
        prop_assert_eq!(first.0, span.first());
        let mut writer = StreamWriter::create(&path, &key, span, &first.1).unwrap();
        for (bucket, bytes) in rest {
            writer.append_hour(*bucket, bytes).map_err(|e| TestCaseError::fail(format!("{name}: bucket {bucket}: {e}")))?;
        }
        writer.close().unwrap();
        let mut cursor = StreamCursor::open(&path, &key, span).unwrap();
        prop_assert_eq!(cursor.verify().unwrap(), None, "{} verifies", name);
        let mut back = Vec::new();
        cursor.each_hour(span.first(), span.last(), |at, bytes| back.push((at, bytes.to_vec()))).unwrap();
        prop_assert_eq!(&back, &entries.to_vec(), "{} reads back", name);
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn check(first: i32, hours: &[Hour], cuts: &[u16]) -> Result<(), TestCaseError> {
    let last = first + i32::try_from(hours.len()).unwrap_or(1) - 1;
    let span = Span::new(first, last).unwrap();
    let mut starts: Vec<i32> = cuts.iter().map(|c| first + i32::from(*c)).filter(|h| *h > first && *h <= last).collect();
    starts.sort_unstable();
    starts.dedup();
    let whole = write(first, hours, &[]);
    let parts = write(first, hours, &starts);
    let one = level::build(span, &whole).unwrap();
    let mut firsts = vec![first];
    firsts.extend(&starts);
    let chunks: Vec<Span> = firsts.iter().enumerate().map(|(i, &f)| Span::new(f, firsts.get(i + 1).map_or(last, |n| n - 1)).unwrap()).collect();
    let mut built = Vec::new();
    for chunk in &chunks {
        let hours: Vec<(i32, Vec<u8>)> = parts.iter().filter(|(h, _)| chunk.contains(*h)).cloned().collect();
        let levels = level::build(*chunk, &hours).unwrap();
        for (l, &shift) in LEVELS.iter().enumerate() {
            verified(&format!("level {shift} of {}..{}", chunk.first(), chunk.last()), level_span(*chunk, shift), &levels[l])?;
        }
        built.push(levels);
    }
    let expected = direct(&whole);
    let states: BTreeMap<i32, BTreeMap<u64, Held>> = {
        let mut d = Decoder::default();
        let mut replay = SeriesReplay::default();
        whole.iter().map(|(h, b)| {
            replay.hour(*h, &d.hour(*h, b).unwrap(), |_| {});
            (*h, oracle(&replay))
        }).collect()
    };
    let from_one = read(std::slice::from_ref(&one))?;
    let from_chunks = read(&built)?;
    for (l, &shift) in LEVELS.iter().enumerate() {
        for bucket in bucket_of(first, shift)..=bucket_of(last, shift) {
            let want = expected.get(&(l, bucket)).cloned().unwrap_or_default();
            for (name, got) in [("one piece", &from_one), ("in chunks", &from_chunks)] {
                let got = got.get(&(l, bucket)).cloned().unwrap_or_default();
                let sums: BTreeMap<u64, Sum> = got.iter().filter(|(_, b)| b.sum.flags & !(flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER) != 0).map(|(k, b)| (*k, b.sum)).collect();
                prop_assert_eq!(&sums, &want, "level {} bucket {} built {} against the hour stream (cuts {:?})", shift, bucket, name, starts);
            }
            let end = i32::try_from(level::bucket_start(bucket + 1, shift) - 1).unwrap_or(last).min(last);
            let begin = i32::try_from(level::bucket_start(bucket, shift)).unwrap_or(first).max(first);
            let truth = &states[&end];
            for (name, got) in [("one piece", &from_one), ("in chunks", &from_chunks)] {
                for (key, b) in got.get(&(l, bucket)).into_iter().flatten() {
                    let want = truth.get(key).cloned().unwrap_or_default();
                    prop_assert_eq!(&b.end, &want, "level {} bucket {} key {} built {}: the end state is the state at the bucket's last hour", shift, bucket, key, name);
                    let first = (begin..=end).find_map(|h| states[&h].get(key).filter(|held| held.missing().is_some()).cloned());
                    prop_assert_eq!(&b.reason, &first.as_ref().and_then(Held::missing).cloned(), "level {} bucket {} key {} built {} (cuts {:?}): the reason is the bucket's first missing reason", shift, bucket, key, name, starts);
                    let dark = match first {
                        Some(Held::Dark(dark)) => Some(dark),
                        _ => None,
                    };
                    prop_assert_eq!(&b.dark, &dark, "level {} bucket {} key {} built {} (cuts {:?}): a darkness names its kind and its text", shift, bucket, key, name, starts);
                }
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(48), failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn every_level_holds_one_answer_with_the_hour_stream((first, hours) in plan(), cuts in proptest::collection::vec(0..1_400u16, 0..4)) {
        check(first, &hours, &cuts)?;
    }
}

#[test]
fn a_bucket_that_is_partly_missing_is_never_an_exact_segment() {
    let mut hours = vec![Hour::Lit { fresh: false, ops: vec![Op::Set(1, 3)] }];
    hours.extend((0..3).map(|_| Hour::Lit { fresh: false, ops: Vec::new() }));
    hours.push(Hour::Lit { fresh: false, ops: vec![Op::Missing(1, 1)] });
    hours.push(Hour::Lit { fresh: false, ops: vec![Op::Set(1, 4)] });
    hours.push(Hour::Blind(0));
    hours.extend((0..9).map(|_| Hour::Lit { fresh: false, ops: vec![Op::Set(1, 4)] }));
    let stream = write(0, &hours, &[]);
    let built = level::build(Span::new(0, 15).unwrap(), &stream).unwrap();
    let got = read(std::slice::from_ref(&built)).unwrap();
    let bucket = &got[&(0, 0)][&1];
    assert!(bucket.sum.flags & flag::MISSING != 0 && bucket.sum.flags & flag::EXACT != 0, "exact for part, missing for part: {:?}", bucket.sum);
    assert_eq!((bucket.sum.first, bucket.sum.last, bucket.sum.min, bucket.sum.max), (3, 4, 3, 4));
    assert_eq!(bucket.reason.as_deref(), Some(WHY[1]), "the bucket keeps the first missing reason for its tooltip");
    assert!(bucket.sum.flags & flag::ABSENT != 0, "the hour the table was not complete holds no line: nothing then says who is there");
    assert!(!bucket.sum.summary().whole(), "the chart's summary of it is not a whole exact segment, so it is drawn broken where the hours were missing");
    let light = &got[&(0, 0)][&level::RECORDED];
    assert!(light.sum.flags & flag::MISSING != 0 && light.reason.as_deref() == Some(WHY[0]), "the recorded key marks the dark hour with its reason, for the chart's gap: {light:?}");
    check(0, &hours, &[7]).unwrap();
}

#[test]
fn a_series_key_cannot_silently_alias_recording_coverage() {
    let stream = emitted(0..16, |hour, out| {
        out.lit();
        if hour == 0 {
            out.set(level::RECORDED, Reading::Value(9));
        }
    });
    let refused = level::build(Span::new(0, 15).unwrap(), &stream).expect_err("a series key equal to the coverage marker is refused, not overwritten");
    assert!(refused.to_string().contains("coverage"), "the refusal names why: {refused}");
}

#[test]
fn a_stream_with_an_empty_initial_seed_cannot_verify_as_recorded() {
    let stream = emitted(0..16, |_, _| {});
    let refused = level::build(Span::new(0, 15).unwrap(), &stream).expect_err("a first hour that is neither lit nor dark is refused");
    assert!(refused.to_string().contains("neither"), "the refusal names why: {refused}");
}

#[test]
fn a_bucket_keeps_its_entering_missing_reason_across_chunk_cuts() {
    let mut hours: Vec<Hour> = vec![Hour::Lit { fresh: false, ops: vec![Op::Missing(1, 0)] }];
    hours.extend((1..4).map(|_| Hour::Lit { fresh: false, ops: Vec::new() }));
    hours.push(Hour::Lit { fresh: false, ops: vec![Op::Set(1, 7)] });
    hours.extend((5..10).map(|_| Hour::Lit { fresh: false, ops: Vec::new() }));
    hours.extend((10..20).map(|_| Hour::Blind(1)));
    hours.push(Hour::Lit { fresh: false, ops: vec![Op::Set(1, 7)] });
    hours.extend((21..32).map(|_| Hour::Lit { fresh: false, ops: Vec::new() }));
    for cuts in [&[][..], &[4], &[20], &[4, 20]] {
        let got = chunked(0, &hours, cuts);
        assert_eq!(got[&(0, 0)][&1].reason.as_deref(), Some(WHY[0]), "cuts {cuts:?}: a bucket that begins missing keeps the reason it entered with");
        assert_eq!(got[&(0, 1)][&level::RECORDED].reason.as_deref(), Some(WHY[1]), "cuts {cuts:?}: a bucket that begins dark keeps the darkness's reason");
    }
}

#[test]
fn a_closed_dark_bucket_does_not_call_a_recorded_blind_stretch_a_session_gap() {
    let mut hours: Vec<Hour> = (0..16).map(|i| Hour::Lit { fresh: false, ops: if i == 0 { vec![Op::Set(1, 3)] } else { Vec::new() } }).collect();
    hours.extend((16..20).map(|_| Hour::Gap));
    hours.extend((20..27).map(|_| Hour::Blind(0)));
    hours.extend((27..48).map(|_| Hour::Gap));
    hours.push(Hour::Lit { fresh: false, ops: vec![Op::Missing(1, 0)] });
    hours.extend((49..56).map(|_| Hour::Lit { fresh: false, ops: Vec::new() }));
    hours.push(Hour::Lit { fresh: false, ops: vec![Op::Missing(1, 1)] });
    hours.extend((57..64).map(|_| Hour::Lit { fresh: false, ops: Vec::new() }));
    for cuts in [&[][..], &[24], &[36, 52]] {
        let got = chunked(0, &hours, cuts);
        let mixed = &got[&(0, 1)][&level::RECORDED];
        assert!(mixed.sum.varied(), "cuts {cuts:?}: a gap, a blind recorded stretch and a gap in one bucket say their explanation varies: {mixed:?}");
        assert!(!got[&(0, 2)][&level::RECORDED].sum.varied(), "cuts {cuts:?}: a bucket dark for one reason names it");
        assert!(got[&(0, 3)][&1].sum.varied(), "cuts {cuts:?}: two missing reasons for one key in one bucket say so too");
        assert_eq!(got[&(0, 3)][&1].sum.summary().flags & level::VARIED, 0, "the chart's summary is never handed the store's own flag");
    }
}

fn emitted(hours: std::ops::Range<i32>, mut each: impl FnMut(i32, &mut SeriesOut)) -> Vec<(i32, Vec<u8>)> {
    let mut out = SeriesOut::new(ABSENT);
    hours
        .map(|hour| {
            out.begin(hour);
            each(hour, &mut out);
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect()
}

fn chunked(first: i32, hours: &[Hour], starts: &[i32]) -> Read {
    let last = first + i32::try_from(hours.len()).unwrap_or(1) - 1;
    let stream = write(first, hours, starts);
    let mut firsts = vec![first];
    firsts.extend(starts);
    let built: Vec<_> = firsts
        .iter()
        .enumerate()
        .map(|(i, &f)| {
            let chunk = Span::new(f, firsts.get(i + 1).map_or(last, |n| n - 1)).unwrap();
            let hours: Vec<(i32, Vec<u8>)> = stream.iter().filter(|(h, _)| chunk.contains(*h)).cloned().collect();
            level::build(chunk, &hours).unwrap()
        })
        .collect();
    read(&built).unwrap()
}

fn fnv(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

fn exact_plan() -> Vec<Hour> {
    (0..600)
        .map(|i: u32| match i % 97 {
            40..=42 => Hour::Gap,
            70 => Hour::Blind(1),
            _ => {
                let k = u8::try_from(i % 6).unwrap_or(0);
                let ops = match i % 11 {
                    3 => vec![Op::Missing(k, u8::from(i % 2 == 0))],
                    7 => vec![Op::Gone(k)],
                    _ => vec![Op::Set(k, u8::try_from(i % 5).unwrap_or(0)), Op::Set((k + 1) % 6, u8::try_from(i % 3).unwrap_or(0))],
                };
                Hour::Lit { fresh: i % 211 == 0, ops }
            }
        })
        .collect()
}

#[test]
fn a_series_without_a_lower_bound_stores_exactly_the_bytes_it_stored_before_lower_bounds_existed() {
    let hours = exact_plan();
    let stream = write(0, &hours, &[256, 512]);
    let levels: Vec<[Vec<(i32, Vec<u8>)>; LEVELS.len()]> = [(0, 255), (256, 511), (512, 599)].iter().map(|&(a, z)| level::build(Span::new(a, z).unwrap(), &stream[usize::try_from(a).unwrap()..=usize::try_from(z).unwrap()]).unwrap()).collect();
    let hour_bytes: Vec<u8> = stream.iter().flat_map(|(_, b)| b.iter().copied()).collect();
    let level_bytes: Vec<u8> = levels.iter().flat_map(|chunk| chunk.iter().flat_map(|level| level.iter().flat_map(|(_, b)| b.iter().copied()))).collect();
    let counted = (hour_bytes.len(), fnv(hour_bytes), level_bytes.len(), fnv(level_bytes));
    assert_eq!(counted, (3_327, 16_351_254_506_487_491_365, 6_546, 252_460_640_026_169_312), "the hour stream and its three levels of a series holding values, missing readings, absences, a gap and a blind hour, but no lower bound");
}

#[test]
fn retrying_a_refused_optional_seed_preserves_the_builders_reason_table() {
    let mut hours: Vec<Hour> = (0..16).map(|_| Hour::Lit { fresh: false, ops: Vec::new() }).collect();
    hours[0] = Hour::Lit { fresh: false, ops: vec![Op::Set(1, 3), Op::Set(2, 4)] };
    hours[1] = Hour::Lit { fresh: false, ops: vec![Op::Missing(1, 0)] };
    let stream = write(0, &hours, &[]);
    let mut builder = level::LevelBuilder::new(Span::new(0, 15).unwrap());
    for (hour, bytes) in &stream[..9] {
        builder.hour(*hour, bytes).unwrap();
    }
    let mut bare = widget_core::model::Writer::default();
    bare.u8(0);
    bare.str(ABSENT);
    assert!(builder.hour(9, &bare.bytes).is_err(), "a bare seed is refused");
    let mut valid = widget_core::model::Writer::default();
    valid.u8(5);
    valid.u64(2);
    valid.u64(1);
    builder.hour(9, &valid.bytes).expect("a valid hour 9 that names the reason defined at hour 1 is accepted after the refusal, as by a clean builder");
}

#[test]
fn a_binary_scaled_series_above_9223_round_trips_exactly_through_hours_every_level_and_chart_reads() {
    use widget_core::{Fixed, Scale};

    let scale = Scale::Binary(15);
    let v_lo = -20_000 * 32_768 - 1;
    let v_mid = 50_000 * 32_768 + 1;
    let v_hi = 1_234_567 * 32_768 + 32_767;
    let v_max = i64::MAX;
    let last = 4_200;
    let stream = emitted(0..last + 1, |hour, out| {
        out.lit();
        let val = match hour {
            0 => v_mid,
            10 => v_hi,
            300 => v_lo,
            4_100 => v_max,
            _ => return,
        };
        out.set(7, Reading::Value(val));
    });
    let chunk = Span::new(0, last).unwrap();
    let levels = level::build(chunk, &stream).unwrap();

    let mut decoder = crate::stream::Decoder::default();
    let mut pop = level::Population::default();
    for (hour, bytes) in &stream {
        let records = decoder.hour(*hour, bytes).unwrap();
        pop.hour(*hour, &records);
        let want = match *hour {
            0..10 => v_mid,
            10..300 => v_hi,
            300..4_100 => v_lo,
            _ => v_max,
        };
        assert_eq!(pop.state[&7].scaled_by(scale), Fixed::from_ratio(i128::from(want), 32_768), "hour {hour}");
    }

    let got = read(std::slice::from_ref(&levels)).unwrap();
    let b_shift4 = &got[&(0, 0)][&7];
    assert_eq!(b_shift4.sum.extent(), (v_mid, v_hi));
    assert_eq!(b_shift4.sum.summary_at(scale).min, scale.plotted(v_mid));
    assert_eq!(b_shift4.sum.summary_at(scale).max, scale.plotted(v_hi));
    assert_eq!(b_shift4.end.scaled_by(scale), Fixed::from_ratio(i128::from(v_hi), 32_768));

    let b_shift8 = &got[&(1, 1)][&7];
    assert_eq!(b_shift8.sum.extent(), (v_lo, v_hi));
    assert_eq!(b_shift8.end.scaled_by(scale), Fixed::from_ratio(i128::from(v_lo), 32_768));

    let b_shift12 = &got[&(2, 0)][&7];
    assert_eq!(b_shift12.sum.extent(), (v_lo, v_hi));
    assert_eq!(b_shift12.sum.summary_at(scale).first, scale.plotted(v_mid));
    assert_eq!(b_shift12.sum.summary_at(scale).last, scale.plotted(v_lo));

    let b_shift12_tail = &got[&(2, 1)][&7];
    assert_eq!(b_shift12_tail.sum.extent(), (v_lo, v_max));
    assert_eq!(b_shift12_tail.end.scaled_by(scale), Fixed::from_ratio(i128::from(v_max), 32_768));

    struct SliceSource {
        chunks: Vec<Span>,
        hours: Vec<(i32, Vec<u8>)>,
        levels: [Vec<(i32, Vec<u8>)>; LEVELS.len()],
    }
    impl crate::chart_read::Source for SliceSource {
        fn chunks(&self) -> &[Span] {
            &self.chunks
        }
        fn hours(&mut self, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
            let shows = through.min(self.chunks[0].last());
            self.hours.iter().filter(|(h, _)| (from..=shows).contains(h)).for_each(|(h, b)| each(*h, b));
            Ok(shows)
        }
        fn level(&mut self, level: usize, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
            let span = level::level_span(self.chunks[0], LEVELS[level]);
            let shows = through.min(span.last());
            self.levels[level].iter().filter(|(b, _)| (from..=shows).contains(b)).for_each(|(b, bytes)| each(*b, bytes));
            Ok(shows)
        }
    }

    let mut source = SliceSource { chunks: vec![chunk], hours: stream, levels };
    for shift in [0, 4, 8, 12] {
        let read = crate::chart_read::read(&mut source, None, 0, last, shift).unwrap();
        assert_eq!(read.edge.population.state[&7].scaled_by(scale), Fixed::from_ratio(i128::from(v_max), 32_768), "shift {shift} edge");
        if shift == 12 {
            assert_eq!(read.closed[0][&7].sum.extent(), (v_lo, v_hi));
        }
    }
}
