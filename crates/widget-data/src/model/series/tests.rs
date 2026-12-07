use std::collections::HashMap;
use std::sync::Arc;

use proptest::prelude::*;

use super::*;
use crate::value::Bound;

const ORIGIN: i32 = 60_759_360;

fn reason(text: &str) -> Reason {
    Reason::new(text).unwrap()
}

#[derive(Clone, Debug)]
enum Gen {
    Value(i64, u8),
    Zero,
    Partial(i64),
    NotRecorded,
    NotApplicable,
    Pending,
}

impl Gen {
    fn value(&self) -> Value {
        match *self {
            Gen::Value(u, s) => Value::known(Fixed::new(i128::from(u), s).unwrap()),
            Gen::Zero => Value::Zero,
            Gen::Partial(u) => Value::partial(Fixed::integer(i128::from(u)), reason("3 days not recorded"), Bound::AtLeast),
            Gen::NotRecorded => Value::NotRecorded(reason("Game not running")),
            Gen::NotApplicable => Value::NotApplicable(reason("No navy")),
            Gen::Pending => Value::Pending(reason("Reading")),
        }
    }
}

fn arb_gen() -> impl Strategy<Value = Gen> {
    prop_oneof![
        6 => (-50_000i64..50_000, 0u8..3).prop_map(|(u, s)| Gen::Value(u, s)),
        1 => Just(Gen::Zero),
        1 => (0i64..900).prop_map(Gen::Partial),
        1 => Just(Gen::NotRecorded),
        1 => Just(Gen::NotApplicable),
        1 => Just(Gen::Pending),
    ]
}

#[derive(Clone, Debug)]
struct Spec {
    covered: u32,
    lines: Vec<Vec<(u32, Gen)>>,
}

fn spec(max_hours: u32) -> impl Strategy<Value = Spec> {
    (1u32..max_hours, prop::collection::vec(prop::collection::vec((1u32..600, arb_gen()), 0..60), 1..4)).prop_map(|(covered, lines)| {
        let lines = lines
            .into_iter()
            .map(|steps| {
                let mut at = 0u32;
                let mut out = Vec::new();
                for (k, (step, g)) in steps.into_iter().enumerate() {
                    at = if k == 0 { step - 1 } else { at + step };
                    if at >= covered {
                        break;
                    }
                    out.push((at, g));
                }
                out
            })
            .collect();
        Spec { covered, lines }
    })
}

fn key(i: usize) -> RowKey {
    RowKey::new(format!("L{i}"))
}

fn built(s: &Spec) -> Series {
    let mut series = Series::new(ORIGIN, ORIGIN + s.covered as i32 - 1).unwrap();
    for i in 0..s.lines.len() {
        series.add_line(key(i)).unwrap();
    }
    let mut all: Vec<(u32, usize, &Gen)> = s.lines.iter().enumerate().flat_map(|(i, p)| p.iter().map(move |(at, g)| (*at, i, g))).collect();
    all.sort_by_key(|(at, i, _)| (*at, *i));
    for (at, i, g) in all {
        series.record(i, ORIGIN + at as i32, &g.value()).unwrap();
    }
    series.finish();
    series
}

fn stepped(s: &Spec, stride: u32) -> Series {
    let mut series = Series::new(ORIGIN, ORIGIN).unwrap();
    for i in 0..s.lines.len() {
        series.add_line(key(i)).unwrap();
    }
    let first: Vec<(usize, &Gen)> = s.lines.iter().enumerate().filter_map(|(i, p)| p.first().filter(|(at, _)| *at == 0).map(|(_, g)| (i, g))).collect();
    for (i, g) in first {
        series.record(i, ORIGIN, &g.value()).unwrap();
    }
    series.finish();
    let mut hour = ORIGIN;
    let last = ORIGIN + s.covered as i32 - 1;
    while hour < last {
        let next = (hour + stride as i32).min(last);
        let mut step = series.step(next).unwrap();
        for (i, points) in s.lines.iter().enumerate() {
            for (at, g) in points {
                let h = ORIGIN + *at as i32;
                if h > hour && h <= next {
                    step.reading(&key(i), h, &g.value()).unwrap();
                }
            }
        }
        let delta = step.finish();
        let bytes = delta.to_bytes();
        let back = SeriesDelta::from_bytes(&bytes).unwrap();
        assert_eq!(back, delta);
        series.change(&back).unwrap();
        hour = next;
    }
    series
}

#[derive(Clone, Copy, PartialEq)]
enum Hour {
    Value(f32, bool),
    Missing,
    Absent,
}

fn hours(s: &Spec, line: usize) -> Vec<Hour> {
    let mut out = Vec::with_capacity(s.covered as usize);
    let mut state = Hour::Absent;
    let mut points = s.lines[line].iter().peekable();
    for h in 0..s.covered {
        while let Some((at, g)) = points.peek() {
            if *at != h {
                break;
            }
            let v = g.value();
            state = match &v {
                Value::NotRecorded(_) | Value::Pending(_) => Hour::Missing,
                Value::NotApplicable(_) => Hour::Absent,
                other => {
                    let f = other.measured().unwrap();
                    Hour::Value((f.units() as f64 / 10f64.powi(i32::from(f.scale()))) as f32, matches!(other, Value::Partial { .. }))
                }
            };
            points.next();
        }
        out.push(state);
    }
    out
}

fn reference(hs: &[Hour], lo: u64, hi: u64) -> Summary {
    let hi = hi.min(hs.len() as u64);
    if lo >= hi {
        return Summary::EMPTY;
    }
    let span = &hs[lo as usize..hi as usize];
    let values: Vec<(usize, f32, bool)> = span.iter().enumerate().filter_map(|(i, h)| if let Hour::Value(v, p) = h { Some((i, *v, *p)) } else { None }).collect();
    let mut flags = 0;
    if !values.is_empty() {
        flags |= flag::VALUE;
    }
    if values.iter().any(|v| v.2) {
        flags |= flag::PARTIAL;
    }
    if span.contains(&Hour::Missing) {
        flags |= flag::MISSING;
    }
    if span.contains(&Hour::Absent) {
        flags |= flag::ABSENT;
    }
    let (first_i, last_i) = match (values.first(), values.last()) {
        (Some(f), Some(l)) => (f.0, l.0),
        _ => (span.len(), 0),
    };
    if values.iter().any(|v| !v.2) {
        flags |= flag::EXACT;
    }
    let gap = |h: &Hour| !matches!(h, Hour::Value(..));
    if values.is_empty() || span[..first_i].iter().any(gap) {
        flags |= flag::BREAK_BEFORE;
    }
    if values.is_empty() || span[last_i + 1..].iter().any(gap) {
        flags |= flag::BREAK_AFTER;
    }
    let pick = |partial: bool, f: fn(f32, f32) -> f32| values.iter().filter(|v| v.2 == partial).map(|v| v.1).reduce(f).unwrap_or_default();
    Summary {
        first: values.first().map_or(0.0, |v| v.1),
        last: values.last().map_or(0.0, |v| v.1),
        min: pick(false, f32::min),
        max: pick(false, f32::max),
        partial_min: pick(true, f32::min),
        partial_max: pick(true, f32::max),
        flags,
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn every_bucket_equals_bucketing_the_raw_readings_directly(s in spec(21_000), queries in prop::collection::vec((0u32..17, any::<u32>()), 24)) {
        let series = built(&s);
        for (li, line) in series.lines().iter().enumerate() {
            let hs = hours(&s, li);
            for &(shift, pick) in &queries {
                let n = (u64::from(s.covered) >> shift) + 1;
                let b = u64::from(pick) % n;
                let got = line.history.bucket(shift, b);
                let want = reference(&hs, b << shift, (b + 1) << shift);
                prop_assert_eq!(got, want, "shift {} bucket {}", shift, b);
            }
        }
    }

    #[test]
    fn a_window_of_buckets_and_a_range_summary_match_the_reference(s in spec(21_000), shift in 0u32..15, from in any::<u32>(), width in 1usize..300) {
        let series = built(&s);
        let line = &series.lines()[0].history;
        let hs = hours(&s, 0);
        let n = (u64::from(s.covered) >> shift) + 1;
        let first = u64::from(from) % n;
        let mut out = Vec::new();
        line.buckets(shift, first, width, &mut out);
        prop_assert_eq!(out.len(), width);
        for (i, got) in out.iter().enumerate() {
            let b = first + i as u64;
            prop_assert_eq!(*got, reference(&hs, b << shift, (b + 1) << shift), "shift {} bucket {}", shift, b);
        }
        let lo = first << shift;
        let hi = (first + width as u64) << shift;
        prop_assert_eq!(line.range(lo, hi, shift), reference(&hs, lo, hi));
    }

    #[test]
    fn a_range_with_unaligned_ends_summarises_exactly_the_hours_asked_for(s in spec(21_000), shift in 0u32..15, from in any::<u32>(), len in 1u32..40_000) {
        let series = built(&s);
        let line = &series.lines()[0].history;
        let hs = hours(&s, 0);
        let lo = u64::from(from % s.covered);
        let hi = lo + u64::from(len);
        prop_assert_eq!(line.range(lo, hi, shift), reference(&hs, lo, hi), "{}..{} at shift {}", lo, hi, shift);
    }

    #[test]
    fn appending_hour_by_hour_builds_the_same_series_as_building_it_at_once(s in spec(9_000), stride in 1u32..60) {
        let once = built(&s);
        let walked = stepped(&s, stride);
        prop_assert_eq!(&walked, &once);
        for (a, b) in walked.lines().iter().zip(once.lines()) {
            for shift in [0, 3, 4, 7, 12, 13] {
                for k in 0..4u64 {
                    prop_assert_eq!(a.history.bucket(shift, k), b.history.bucket(shift, k));
                }
            }
        }
    }

    #[test]
    fn a_diff_takes_any_series_to_any_later_one_and_round_trips(s in spec(9_000), cut in 0u32..9_000, drop in any::<bool>()) {
        let full = built(&s);
        let cut = cut % s.covered;
        let early = Spec { covered: cut + 1, lines: s.lines.iter().map(|l| l.iter().filter(|(at, _)| *at <= cut).cloned().collect()).collect() };
        let mut a = built(&early);
        let mut b = full;
        if drop && b.lines().len() > 1 {
            let mut step = b.step(b.hour()).unwrap();
            step.remove(&key(0));
            b.change(&step.finish()).unwrap();
        }
        let d = a.diff(&b);
        prop_assert!(d.reset.is_none() && d.replaced.is_empty(), "an append is never a rewrite: {:?}", d.replaced.len());
        let back = SeriesDelta::from_bytes(&d.to_bytes()).unwrap();
        a.change(&back).unwrap();
        prop_assert_eq!(&a, &b);
        prop_assert!(a.diff(&a).is_empty());
    }

    #[test]
    fn a_rewritten_history_travels_as_a_replacement(s in spec(6_000)) {
        let a = built(&s);
        let mut other = s;
        other.lines[0] = vec![(0, Gen::Value(7, 0))];
        let b = built(&other);
        let d = a.diff(&b);
        let mut c = a;
        c.change(&SeriesDelta::from_bytes(&d.to_bytes()).unwrap()).unwrap();
        prop_assert_eq!(&c, &b);
    }

    #[test]
    fn full_state_and_keyframes_round_trip(s in spec(21_000)) {
        let a = built(&s);
        prop_assert_eq!(&Series::from_bytes(&a.to_bytes()).unwrap(), &a);
        let mut store: HashMap<u64, Arc<Block>> = HashMap::new();
        let mut w = Writer::default();
        a.encode_keyframe(&mut w, &mut |b| {
            let again = Block::from_bytes(&b.to_bytes(), u32::MAX).unwrap();
            assert_eq!(again.id(), b.id());
            store.insert(b.id(), b.clone());
        });
        let back = Series::decode_keyframe(&mut Reader::new(&w.bytes), &|id| store.get(&id).cloned()).unwrap();
        prop_assert_eq!(&back, &a);
        for (x, y) in back.lines().iter().zip(a.lines()) {
            prop_assert_eq!(x.history.bucket(BLOCK_SHIFT + FAN, 0), y.history.bucket(BLOCK_SHIFT + FAN, 0));
        }
        let missing = Series::decode_keyframe(&mut Reader::new(&w.bytes), &|_| None);
        prop_assert!(store.is_empty() || matches!(missing, Err(CodecError::MissingBlock(_))));
    }

    #[test]
    fn decoding_any_bytes_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
        let _ = Series::from_bytes(&bytes);
        let _ = SeriesDelta::from_bytes(&bytes);
        let _ = Block::from_bytes(&bytes, 4);
    }

    #[test]
    fn a_history_extends_exactly_the_histories_it_was_appended_to(s in spec(9_000), cut in 0u32..9_000, line in 0usize..3, nudge in 1i64..5) {
        let cut = cut % s.covered;
        let early = Spec { covered: cut + 1, lines: s.lines.iter().map(|l| l.iter().filter(|(at, _)| *at <= cut).cloned().collect()).collect() };
        let (a, b) = (built(&early), stepped(&s, 37));
        for (x, y) in a.lines().iter().zip(b.lines()) {
            prop_assert!(y.history.extends(&x.history), "a stepped history extends its earlier self");
            prop_assert!(x.history.extends(&x.history));
        }
        let line = line % s.lines.len();
        let mut other = s;
        let Some(i) = other.lines[line].iter().position(|(at, g)| *at <= cut && matches!(g, Gen::Value(..))) else { return Ok(()) };
        if let Gen::Value(u, sc) = other.lines[line][i].1 {
            other.lines[line][i].1 = Gen::Value(u + nudge, sc);
        }
        let changed = built(&other);
        prop_assert!(!changed.lines()[line].history.extends(&a.lines()[line].history), "a corrected reading is not an extension");
        prop_assert!(!a.lines()[line].history.extends(&changed.lines()[line].history));
    }

    #[test]
    fn exact_readings_are_the_recorded_values_at_their_own_hour(s in spec(9_000), probe in any::<u32>()) {
        let a = built(&s);
        let at = probe % s.covered;
        let hour = ORIGIN + at as i32;
        let want = s.lines[0].iter().rev().find(|(p, _)| *p <= at);
        let got = a.value_at(&key(0), hour);
        match (want, got) {
            (None, None) => {}
            (Some((p, g)), Some((h, v))) => {
                prop_assert_eq!(h, ORIGIN + *p as i32);
                prop_assert_eq!(v, g.value());
            }
            (w, g) => prop_assert!(false, "{:?} vs {:?}", w, g),
        }
    }
}

const FAN: u32 = 2;

#[test]
fn a_missing_value_is_never_a_zero_point() {
    let mut s = Series::new(ORIGIN, ORIGIN + 10).unwrap();
    let l = s.add_line(key(0)).unwrap();
    s.record(l, ORIGIN, &Value::Zero).unwrap();
    s.record(l, ORIGIN + 3, &Value::NotRecorded(reason("Game not running"))).unwrap();
    s.finish();
    let h = &s.lines()[0].history;
    assert!(h.bucket(0, 0).has_value());
    assert!(!h.bucket(0, 3).has_value() && h.bucket(0, 3).is_missing());
    let pair = h.bucket(1, 1);
    assert!(pair.has_value() && pair.breaks_after(), "a bucket holding the last reading and the gap breaks after it");
    assert_eq!(s.value_at(&key(0), ORIGIN + 5).map(|(h, v)| (h, v.is_absent())), Some((ORIGIN + 3, true)));
}

#[test]
fn a_range_inside_one_bucket_reads_only_its_own_hours() {
    let mut s = Series::new(ORIGIN, ORIGIN + 15).unwrap();
    let l = s.add_line(key(0)).unwrap();
    s.record(l, ORIGIN, &Value::known(Fixed::integer(100))).unwrap();
    s.record(l, ORIGIN + 1, &Value::known(Fixed::integer(1))).unwrap();
    s.finish();
    let r = s.lines()[0].history.range(1, 2, BASE_SHIFT);
    assert_eq!((r.min, r.max, r.first, r.last), (1.0, 1.0, 1.0, 1.0), "{r:?}");
}

#[test]
fn a_run_ends_only_at_a_reading_never_at_a_storage_block_edge() {
    let span = 3 * BLOCK_HOURS + 500;
    let mut s = Series::new(ORIGIN, ORIGIN + span as i32).unwrap();
    let l = s.add_line(key(0)).unwrap();
    let seven = Value::known(Fixed::integer(7));
    s.record(l, ORIGIN, &Value::Zero).unwrap();
    s.record(l, ORIGIN + 2 * BLOCK_HOURS as i32 + 100, &seven).unwrap();
    s.record(l, ORIGIN + 3 * BLOCK_HOURS as i32, &seven).unwrap();
    s.finish();
    let h = &s.lines()[0].history;
    let runs = |lo: u64, hi: u64| {
        let mut out = Vec::new();
        h.runs(lo, hi, |a, z, r| out.push((a, z, r.and_then(Reading::drawn))));
        out
    };
    let (b, end) = (u64::from(BLOCK_HOURS), h.filled());
    assert_eq!(runs(0, end), [(0, 2 * b + 100, Some(0.0)), (2 * b + 100, 3 * b, Some(7.0)), (3 * b, end, Some(7.0))]);
    assert_eq!(runs(100, 2 * b + 200), [(100, 2 * b + 100, Some(0.0)), (2 * b + 100, 2 * b + 200, Some(7.0))]);
}

#[test]
fn a_matching_fingerprint_never_stands_in_for_comparing_the_readings() {
    let one = |at: i32, units: i64| {
        let mut s = Series::new(ORIGIN, ORIGIN + 63).unwrap();
        let l = s.add_line(key(0)).unwrap();
        s.record(l, ORIGIN + at, &Value::known(Fixed::integer(i128::from(units)))).unwrap();
        s.finish();
        s
    };
    let (a, b) = (one(0, 0), one(1, -6_292_305_170_961_785_279));
    let (a, b) = (&a.lines()[0].history, &b.lines()[0].history);
    assert!(!b.extends(a) && !a.extends(b), "a different reading is not an extension, whatever its fingerprint");
    let mut x = Series::new(ORIGIN, ORIGIN + BLOCK_HOURS as i32 + 3).unwrap();
    let mut y = x.clone();
    for (s, v) in [(&mut x, 5), (&mut y, 6)] {
        let l = s.add_line(key(0)).unwrap();
        s.record(l, ORIGIN, &Value::known(Fixed::integer(v))).unwrap();
        s.finish();
    }
    assert!(!y.lines()[0].history.extends(&x.lines()[0].history), "independently sealed blocks are compared by content");
    let mut z = x.clone();
    let mut step = z.step(z.hour() + 2).unwrap();
    step.reading(&key(0), z.hour() + 2, &Value::known(Fixed::integer(7))).unwrap();
    z.change(&step.finish()).unwrap();
    assert!(z.lines()[0].history.extends(&x.lines()[0].history));
}

#[test]
fn a_window_of_buckets_far_past_the_coverage_is_empty() {
    let mut s = Series::new(ORIGIN, ORIGIN + 15).unwrap();
    let l = s.add_line(key(0)).unwrap();
    s.record(l, ORIGIN, &Value::known(Fixed::integer(4))).unwrap();
    s.finish();
    let h = &s.lines()[0].history;
    assert_eq!(h.bucket(3, 1 << 61), Summary::EMPTY);
    let mut out = Vec::new();
    h.buckets(3, 1 << 61, 2, &mut out);
    assert_eq!(out, vec![Summary::EMPTY; 2], "the window's start does not wrap to the first hours");
}

#[test]
fn a_partial_reading_is_kept_apart_from_the_exact_extremes() {
    let mut s = Series::new(ORIGIN, ORIGIN + 15).unwrap();
    let l = s.add_line(key(0)).unwrap();
    s.record(l, ORIGIN, &Value::known(Fixed::integer(10))).unwrap();
    s.record(l, ORIGIN + 2, &Value::partial(Fixed::integer(100), reason("3 days not recorded"), Bound::AtLeast)).unwrap();
    s.finish();
    let b = s.lines()[0].history.bucket(BASE_SHIFT, 0);
    assert_eq!((b.min, b.max), (10.0, 10.0), "the exact extremes come from exact readings only");
    assert!(b.is_partial() && b.is_exact());
    assert_eq!((b.partial_min, b.partial_max), (100.0, 100.0));
    assert_eq!((b.drawn_min(), b.drawn_max()), (10.0, 100.0));
    let only = s.lines()[0].history.bucket(0, 3);
    assert!(only.is_partial() && !only.is_exact());
    let (_, v) = s.value_at(&key(0), ORIGIN + 3).unwrap();
    assert!(matches!(v, Value::Partial { bound: Bound::AtLeast, .. }), "hover still reads the partial reading as partial");
}

#[test]
fn a_refused_reading_leaves_the_series_unchanged_and_an_unknown_line_is_an_error() {
    let mut s = Series::new(ORIGIN, ORIGIN + 10).unwrap();
    let l = s.add_line(key(0)).unwrap();
    s.record(l, ORIGIN + 3, &Value::known(Fixed::integer(1))).unwrap();
    let before = s.clone();
    let fresh = Value::partial(Fixed::integer(4), reason("a reason the series has not seen"), Bound::Partial);
    assert!(matches!(s.record(l, ORIGIN + 3, &fresh), Err(SeriesError::OutOfOrder { .. })));
    assert!(matches!(s.record(l, ORIGIN + 11, &fresh), Err(SeriesError::Future { .. })));
    assert_eq!(s, before);
    assert_eq!(s.to_bytes(), before.to_bytes(), "a refusal does not intern the reason");
    assert!(matches!(s.record(7, ORIGIN + 4, &Value::Zero), Err(SeriesError::NoLine { line: 7 })));
    assert_eq!(s, before);
}

#[test]
fn damaged_reading_bytes_are_refused_without_overflow_and_a_block_holds_at_most_its_hours() {
    let mut w = Writer::default();
    w.u8(0);
    w.i128(i128::MAX);
    let mut prev = 1i128;
    assert_eq!(history::read_reading(&mut Reader::new(&w.bytes), &mut prev, 0), Err(CodecError::BadNumber));
    let mut w = Writer::default();
    w.usize(1);
    w.i64(i64::MIN);
    assert_eq!(read_stamped(&mut Reader::new(&w.bytes), i32::MAX, 0), Err(CodecError::BadNumber));
    let mut w = Writer::default();
    w.u64(0);
    w.opt::<u8>(&None, |_, _| {});
    w.usize(BLOCK_HOURS as usize + 1);
    assert_eq!(Block::from_bytes(&w.bytes, 0).map(|b| b.count()), Err(CodecError::BadNumber), "a block claiming more points than hours is refused before reading them");
}

#[test]
fn ten_years_of_hourly_readings_stay_compact() {
    let hours = 87_600u32;
    let mut s = Series::new(ORIGIN, ORIGIN + hours as i32 - 1).unwrap();
    for i in 0..20 {
        let l = s.add_line(key(i)).unwrap();
        let mut v = 1_000_000i64;
        for h in 0..hours {
            v += i64::from((h * 7 + i as u32 * 13) % 11) - 5;
            s.record(l, ORIGIN + h as i32, &Value::known(Fixed::integer(i128::from(v)))).unwrap();
        }
    }
    s.finish();
    let full = s.to_bytes().len();
    let mut w = Writer::default();
    let mut blocks = 0usize;
    s.encode_keyframe(&mut w, &mut |b| blocks += b.encoded_len());
    assert!(w.bytes.len() < full / 20, "a keyframe naming its blocks is {} bytes against {} in full", w.bytes.len(), full);
    assert!(s.memory() < 16 << 20, "the model holds {} bytes", s.memory());
    let mut step = s.step(s.hour() + 1).unwrap();
    for i in 0..20 {
        step.reading(&key(i), s.hour() + 1, &Value::known(Fixed::integer(7))).unwrap();
    }
    let d = step.finish();
    assert!(d.to_bytes().len() < 300, "an hour's delta for 20 series is {} bytes", d.to_bytes().len());
}

#[test]
fn a_delta_with_a_reading_a_line_cannot_take_is_refused_and_leaves_the_series_unchanged() {
    let mut s = Series::new(ORIGIN, ORIGIN + 10).unwrap();
    let l = s.add_line(key(0)).unwrap();
    s.record(l, ORIGIN, &Value::Zero).unwrap();
    s.record(l, ORIGIN + 3, &Value::Zero).unwrap();
    s.finish();
    let r = Reading::Value { units: 1, scale: 0, bound: None, reason: 0 };
    let to = |hours: &[i32]| hours.iter().map(|h| (ORIGIN + h, r)).collect::<Stamped>();
    let step = |appended: Vec<(RowKey, Stamped)>| SeriesDelta { hour: Some(ORIGIN + 12), appended, ..SeriesDelta::default() };
    let bad = [
        step(vec![(key(0), to(&[5]))]),
        step(vec![(key(0), to(&[13]))]),
        step(vec![(key(0), to(&[12, 11]))]),
        step(vec![(key(1), to(&[-1]))]),
        step(vec![(key(1), to(&[11])), (key(0), to(&[10]))]),
        step(vec![(key(0), to(&[11])), (key(0), to(&[11]))]),
        SeriesDelta { replaced: vec![(key(0), 7, to(&[2, 11]))], ..SeriesDelta::default() },
    ];
    for d in bad {
        let mut c = s.clone();
        assert_eq!(c.change(&d), Err(DeltaError::Reading), "{d:?}");
        assert_eq!(c, s, "{d:?}");
        assert_eq!((c.position(&key(0)), c.position(&key(1))), (Some(0), None), "{d:?}");
    }
    let mut c = s.clone();
    c.change(&SeriesDelta { removed: vec![key(0)], ..step(vec![(key(1), to(&[11])), (key(0), to(&[2, 12]))]) }).unwrap();
    assert_eq!((c.hour(), c.value_at(&key(0), ORIGIN + 2).map(|(h, _)| h)), (ORIGIN + 12, Some(ORIGIN + 2)), "a removed line may come back with any history");
}

fn windowed_from(full: &History, covered: u64, shift: u32, first: u64, edge: u64) -> History {
    let count = usize::try_from(edge.saturating_sub(first << shift) >> shift).unwrap_or(0);
    let mut sums = Vec::new();
    full.buckets(shift, first, count, &mut sums);
    let enter = edge.checked_sub(1).and_then(|e| full.at(e)).filter(|_| edge > 0);
    let mut h = History::windowed(shift, first, sums, None, enter, edge);
    for p in full.points().into_iter().filter(|p| u64::from(p.at) >= edge) {
        h.push(p).unwrap();
    }
    h.fill(covered);
    h
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn a_window_held_at_its_shift_answers_as_the_readings_do(s in spec(9_000), shift in 1u32..10, first_pick in any::<u32>(), edge_pick in any::<u32>()) {
        let series = built(&s);
        let covered = series.covered();
        for line in series.lines() {
            let full = &line.history;
            let buckets = covered >> shift;
            let first = u64::from(first_pick) % (buckets + 1);
            let edge_bucket = first + u64::from(edge_pick) % (buckets + 1 - first);
            let edge = edge_bucket << shift;
            let held = windowed_from(full, covered, shift, first, edge);
            for s2 in shift..shift + 4 {
                let from = (first << shift) >> s2;
                for b in from..=(covered.saturating_sub(1) >> s2) {
                    if (b << s2) < (first << shift) {
                        continue;
                    }
                    prop_assert_eq!(held.bucket(s2, b), full.bucket(s2, b), "bucket {} at shift {} (window from {} at shift {}, edge {})", b, s2, first, shift, edge);
                }
            }
            let lo = first << shift;
            prop_assert_eq!(held.range(lo, covered, shift), full.range(lo, covered, shift), "the window's range");
            prop_assert_eq!(held.last(), full.last(), "the open edge's last reading");
            for hour in [edge, covered.saturating_sub(1)] {
                if hour >= edge && hour < covered {
                    prop_assert_eq!(held.at(hour), full.at(hour), "the reading at an edge hour");
                }
            }
        }
    }
}

#[test]
fn a_held_window_s_range_folds_summaries_in_proportion_to_the_log_of_its_length() {
    let mut folds = Vec::new();
    for buckets in [1_024u64, 65_536] {
        let shift = 3;
        let reading = |b: u64| Reading::Value { units: i128::from(b % 97) - 40, scale: 0, bound: (b % 13 == 0).then_some(Bound::Partial), reason: 0 };
        let sums: Vec<Summary> = (0..buckets).map(|b| if b % 29 == 0 { Summary::held(None) } else { Summary::held(Some(&reading(b))) }).collect();
        let held = History::windowed(shift, 0, sums.clone(), None, None, buckets << shift);
        let _ = held.range(0, buckets << shift, shift);
        for (lo, hi) in [(1, buckets - 1), (buckets / 3, buckets / 3 + 5), (7, buckets / 2)] {
            history::THENS.with(|n| n.set(0));
            let got = held.range(lo << shift, hi << shift, shift);
            folds.push(history::THENS.with(std::cell::Cell::get));
            let lo = usize::try_from(lo).unwrap();
            let hi = usize::try_from(hi).unwrap();
            assert_eq!(got, sums[lo..hi].iter().fold(Summary::EMPTY, |s, b| s.then(*b)), "the range from bucket {lo} to {hi} of {buckets}");
        }
    }
    assert!(folds.iter().all(|&n| n <= 40), "a range over a held window folds at most two summaries a level: {folds:?}");
}

fn windowed_series(full: &Series, shift: u32, edge: u64) -> Series {
    let mut out = Series::new(full.origin(), full.hour()).unwrap();
    out.reasons = full.reasons().to_vec();
    for line in full.lines() {
        let count = usize::try_from(edge >> shift).unwrap_or(0);
        let mut sums = Vec::new();
        line.history.buckets(shift, 0, count, &mut sums);
        let enter = edge.checked_sub(1).and_then(|e| line.history.at(e)).map(|p| (full.hour_of(u64::from(p.at)), full.value(&p.reading)));
        let i = out.add_window(line.key.clone(), shift, full.origin(), sums, None, enter.as_ref().map(|(h, v)| (*h, v))).unwrap();
        for p in line.history.points().into_iter().filter(|p| u64::from(p.at) >= edge) {
            let v = full.value(&p.reading);
            out.record(i, full.hour_of(u64::from(p.at)), &v).unwrap();
        }
    }
    out.finish();
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn a_windowed_series_round_trips_and_steps_by_what_its_edge_appended(s in spec(6_000), shift in 1u32..9, step in 1u32..300) {
        let full = built(&s);
        let edge = ((full.covered() >> shift) << shift).saturating_sub(1 << shift);
        let a = windowed_series(&full, shift, edge);
        prop_assert_eq!(a.shift(), shift);
        prop_assert_eq!(&Series::from_bytes(&a.to_bytes()).unwrap(), &a, "the series codec keeps the window");
        let mut store: HashMap<u64, Arc<Block>> = HashMap::new();
        let mut w = Writer::default();
        a.encode_keyframe(&mut w, &mut |b| {
            store.insert(b.id(), Arc::clone(b));
        });
        let back = Series::decode_keyframe(&mut Reader::new(&w.bytes), &|id| store.get(&id).cloned()).unwrap();
        prop_assert_eq!(&back, &a, "the keyframe codec keeps the window");
        let mut next = a.clone();
        let hour = a.hour() + i32::try_from(step).unwrap();
        let delta = {
            let mut st = next.step(hour).unwrap();
            st.reading(&a.lines()[0].key, hour, &Value::known(Fixed::integer(7))).unwrap();
            st.finish()
        };
        prop_assert!(delta.reset.is_none(), "a step past the edge appends; it does not send the window again");
        next.change(&delta).unwrap();
        let diffed = a.diff(&next);
        prop_assert!(diffed.reset.is_none() && !diffed.appended.is_empty(), "the diff of a step is what the edge appended");
        let mut replayed = a.clone();
        replayed.change(&diffed).unwrap();
        prop_assert_eq!(&replayed, &next);
        let moved = windowed_series(&full, shift + 1, ((full.covered() >> (shift + 1)) << (shift + 1)).saturating_sub(2 << shift));
        prop_assert!(a.diff(&moved).reset.is_some(), "a new window is sent whole");
    }
}

#[test]
fn an_hourly_window_is_given_as_its_readings_so_the_picture_is_the_hourly_truth() {
    let mut s = Series::new(ORIGIN, ORIGIN + 100).unwrap();
    assert_eq!(s.add_window(key(0), 0, ORIGIN, vec![Summary::EMPTY; 4], None, None), Err(SeriesError::Hourly { key: key(0) }));
    assert!(s.add_window(key(0), 1, ORIGIN, vec![Summary::EMPTY; 4], None, None).is_ok(), "a window of two-hour buckets is held as summaries");
}

#[test]
fn a_prefix_range_cannot_report_a_value_from_an_excluded_hour() {
    let mut s = Series::new(ORIGIN, ORIGIN + 15).unwrap();
    let l = s.add_line(key(0)).unwrap();
    s.record(l, ORIGIN, &Value::known(Fixed::integer(100))).unwrap();
    s.record(l, ORIGIN + 1, &Value::NotRecorded(reason("The score was not read."))).unwrap();
    s.finish();
    let full = &s.lines()[0].history;
    let held = windowed_from(full, 16, 4, 0, 16);
    let inside = held.range(1, 2, 0);
    assert!(!inside.has_value(), "hours 1..2 hold no value, and the bucket's 100 is at hour 0: {inside:?}");
    assert_eq!(inside.flags & flag::COARSE, flag::COARSE, "the answer says those hours are held only as a coarser summary: {inside:?}");
    assert_eq!(held.range(0, 16, 0), full.bucket(4, 0), "the whole bucket is still answered");
    assert_eq!(held.range(0, 32, 0).flags & flag::COARSE, 0, "a range covering whole buckets is exact");
}

#[test]
fn adding_new_countries_in_one_step_uses_linear_key_lookups() {
    let s = Series::new(ORIGIN, ORIGIN).unwrap();
    let mut step = s.step(ORIGIN + 1).unwrap();
    PROBES.with(|p| p.set(0));
    for i in 0..1_500 {
        step.reading(&key(i), ORIGIN + 1, &Value::known(Fixed::integer(i128::try_from(i).unwrap()))).unwrap();
    }
    let probes = PROBES.with(std::cell::Cell::get);
    assert!(probes <= 2 * 1_500, "1,500 new keys in one step cost {probes} key probes");
    let delta = step.finish();
    assert_eq!(delta.appended.len(), 1_500);
}

#[test]
fn series_round_trips_exact_binary_scaled_readings_above_the_i64_decimal_limit() {
    let scale = Scale::Binary(15);
    let lo_raw = 50_000 * 32_768 + 1;
    let hi_raw = 1_000_000 * 32_768 + 32_767;
    let huge_raw = i64::MAX;
    let lo = scale.fixed(lo_raw).unwrap();
    let hi = scale.fixed(hi_raw).unwrap();
    let huge = scale.fixed(huge_raw).unwrap();
    assert!(i64::try_from(lo.units()).is_err(), "above the old 9,223 fuel i64 decimal limit");

    let mut s = Series::new(ORIGIN, ORIGIN + 31).unwrap();
    let sum = Summary::held(Some(&Reading::Value { units: lo.units(), scale: lo.scale(), bound: None, reason: 0 }))
        .then(Summary::held(Some(&Reading::Value { units: hi.units(), scale: hi.scale(), bound: None, reason: 0 })));
    let exact = Exact::scaled(scale, vec![(lo_raw, hi_raw)]);
    let enter = Value::known(hi);
    let line = s.add_window(key(0), 4, ORIGIN, vec![sum], Some(exact), Some((ORIGIN + 15, &enter))).unwrap();
    s.record(line, ORIGIN + 16, &Value::known(huge)).unwrap();
    s.finish();

    assert_eq!(s.lines()[0].history.prefix().unwrap().extent(0), Some((lo, hi)));
    assert_eq!(s.value_at(&key(0), ORIGIN + 16), Some((ORIGIN + 16, Value::known(huge))));
    let back = Series::from_bytes(&s.to_bytes()).unwrap();
    assert_eq!(back, s);
    assert_eq!(back.lines()[0].history.prefix().unwrap().extent(0), Some((lo, hi)));
    assert_eq!(back.value_at(&key(0), ORIGIN + 16), Some((ORIGIN + 16, Value::known(huge))));

    let mut step = s.step(ORIGIN + 32).unwrap();
    step.reading(&key(0), ORIGIN + 32, &Value::known(lo)).unwrap();
    let delta = SeriesDelta::from_bytes(&step.finish().to_bytes()).unwrap();
    s.change(&delta).unwrap();
    assert_eq!(s.value_at(&key(0), ORIGIN + 32), Some((ORIGIN + 32, Value::known(lo))));
}
