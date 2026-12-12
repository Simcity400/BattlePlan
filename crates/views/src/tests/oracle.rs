use std::sync::Arc;

use dataset::stream::{Dark, Reading as Stored};
use widget_data::model::RowKey;
use widget_data::{Fixed, Value};
use widget_models::time_chart::{Answer, Composition, Darkness, TimeChartModel};

use super::{Played, score_look, series_hours};

const CASES: u64 = 64;
const KEYS: [u64; 3] = [5, 7, 9];
const MISSING: [&str; 2] = ["the made-up score input was not read", "the made-up ledger was closed"];
const GAP: &str = "the made-up recorder was not attached";
const BLIND: &str = "the made-up score input was blind";
const VALUES: [i64; 5] = [0, 2, 3, 16_777_216, 16_777_217];

#[derive(Clone, Debug, PartialEq)]
enum Fact {
    Value(i64),
    Missing(&'static str),
    Absent,
    Dark(Darkness),
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    fn pick<T: Copy>(&mut self, all: &[T]) -> T {
        all[usize::try_from(self.below(all.len() as u64)).unwrap_or(0)]
    }
}

struct Truth {
    hours: Vec<Vec<Fact>>,
}

impl Truth {
    fn generate(rng: &mut Rng, n: usize) -> Truth {
        let mut hours: Vec<Vec<Fact>> = Vec::with_capacity(n);
        let mut state: Vec<Fact> = vec![Fact::Absent; KEYS.len()];
        let mut dark: Option<Darkness> = None;
        let (dark_odds, change_odds) = (rng.below(8), 5 + rng.below(30));
        for _ in 0..n {
            dark = match dark {
                Some(kind) if !rng.chance(25) => Some(kind),
                Some(_) => None,
                None if rng.below(100) < dark_odds => Some(if rng.chance(50) { Darkness::Gap } else { Darkness::Blind }),
                None => None,
            };
            if let Some(kind) = dark {
                state.fill(Fact::Absent);
                hours.push(vec![Fact::Dark(kind); KEYS.len()]);
                continue;
            }
            for s in &mut state {
                if rng.chance(change_odds) {
                    *s = match rng.below(10) {
                        0..=5 => Fact::Value(rng.pick(&VALUES)),
                        6 | 7 => Fact::Missing(rng.pick(&MISSING)),
                        _ => Fact::Absent,
                    };
                }
            }
            hours.push(state.clone());
        }
        Truth { hours }
    }

    fn at(&self, hour: i32, key: usize) -> &Fact {
        &self.hours[usize::try_from(hour).unwrap()][key]
    }

    fn lit_absent_since(&self, hour: i32, key: usize, first: i32) -> i32 {
        let mut s = hour;
        while s > first && *self.at(s - 1, key) == Fact::Absent {
            s -= 1;
        }
        s
    }

    fn write(&self) -> super::Hours {
        let last = i32::try_from(self.hours.len()).unwrap() - 1;
        series_hours(0, last, |hour, out| {
            let facts = &self.hours[usize::try_from(hour).unwrap()];
            if let Some(Fact::Dark(kind)) = facts.first() {
                out.dark(if *kind == Darkness::Gap { Dark::Gap(Arc::from(GAP)) } else { Dark::Blind(Arc::from(BLIND)) });
                return;
            }
            out.lit();
            for (fact, key) in facts.iter().zip(KEYS) {
                match fact {
                    Fact::Value(v) => out.set(key, Stored::Value(*v)),
                    Fact::Missing(why) => out.set(key, Stored::Missing(Arc::from(*why))),
                    Fact::Absent | Fact::Dark(_) => out.gone(key),
                }
            }
        })
    }
}

fn integer(v: i64) -> Fixed {
    Fixed::integer(i128::from(v))
}

fn sound(truth: &Truth, m: &TimeChartModel, how: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    for (k, key) in KEYS.iter().enumerate() {
        let row = RowKey::new(key.to_string());
        for hour in m.first()..=m.hour() {
            let fact = truth.at(hour, k);
            let answer = m.answer(&row, hour);
            let mut bad = |why: String| wrong.push(format!("{how}: key {key} at {hour}: {why}; truth {fact:?}, answer {answer:?}"));
            match &answer {
                None => {
                    if (m.first()..=m.hour()).any(|h| matches!(truth.at(h, k), Fact::Value(_) | Fact::Missing(_))) {
                        bad("a key the window lists has no line".into());
                    }
                }
                Some(Answer::Dark { kind, .. }) => {
                    if *fact != Fact::Dark(*kind) {
                        bad("dark where the truth is not dark of that kind".into());
                    }
                }
                Some(Answer::At { value, .. }) => {
                    if !matches!(fact, Fact::Value(v) if value.measured() == Some(integer(*v))) {
                        bad("a value where the truth is not exactly it".into());
                    }
                }
                Some(Answer::Listed { value, .. }) => {
                    if !matches!((fact, value), (Fact::Missing(why), Value::NotRecorded(r)) if r.as_str() == *why) {
                        bad("listed without a value where the truth is not".into());
                    }
                }
                Some(Answer::Absent { onset: (a, z), .. }) => {
                    let since = truth.lit_absent_since(hour, k, m.first());
                    if *fact != Fact::Absent {
                        bad("absent where the truth lists the key or is dark".into());
                    } else if !(*a..=*z).contains(&since) {
                        bad(format!("absent with an onset in {a}..={z}, and the truth's onset is {since}"));
                    }
                }
                Some(Answer::Held { first, last, sum, exact, partly }) => {
                    let span: Vec<&Fact> = (*first..=*last).map(|h| truth.at(h, k)).collect();
                    let values: Vec<i64> = span.iter().filter_map(|f| if let Fact::Value(v) = f { Some(*v) } else { None }).collect();
                    let dark = span.iter().any(|f| matches!(f, Fact::Dark(_)));
                    let missing = span.iter().any(|f| matches!(f, Fact::Missing(_)));
                    let absent = span.iter().any(|f| **f == Fact::Absent);
                    if !(*first..=*last).contains(&hour) {
                        bad("a held span that does not contain its hour".into());
                    }
                    if *partly != dark {
                        bad(format!("partly {partly}, and the truth is dark in the span: {dark}"));
                    }
                    if sum.has_value() != !values.is_empty() {
                        bad("a held value where the truth has none, or none where it has one".into());
                    }
                    if let (Some((lo, hi)), Some(min), Some(max)) = (exact, values.iter().min(), values.iter().max())
                        && (*lo != integer(*min) || *hi != integer(*max))
                    {
                        bad(format!("a held range {lo:?}..{hi:?}, and the truth's is {min}..{max}"));
                    }
                    if sum.is_missing() != missing {
                        bad("a listed-without-value qualification the truth lacks, or omits".into());
                    }
                    if !dark && sum.is_absent() != absent {
                        bad("an absence qualification the truth lacks, or omits".into());
                    }
                }
            }
            if matches!(fact, Fact::Dark(_)) && !matches!(answer, Some(Answer::Dark { .. } | Answer::Held { partly: true, .. }) | None) {
                wrong.push(format!("{how}: key {key} at {hour}: the truth is dark and the answer is {answer:?}"));
            }
        }
        wrong.extend(reads(m, &row, how));
    }
    for hour in m.first()..=m.hour() {
        let Some(Composition::Exact) = m.held_column(hour) else { continue };
        for (k, key) in KEYS.iter().enumerate() {
            let Some(Answer::Held { last, sum, .. }) = m.answer(&RowKey::new(key.to_string()), hour) else { continue };
            let drawn = (sum.has_value() && !sum.breaks_after()).then_some(sum.last);
            let truth = match truth.at(last, k) {
                Fact::Value(v) => Some(*v as f32),
                _ => None,
            };
            if drawn != truth {
                wrong.push(format!("{how}: the held column at {hour} draws key {key} as {drawn:?}, and the truth at its end hour {last} is {truth:?}"));
            }
        }
    }
    wrong
}

fn valued(a: Option<&Answer>) -> bool {
    matches!(a, Some(Answer::At { .. })) || matches!(a, Some(Answer::Held { sum, .. }) if sum.has_value())
}

fn reads(m: &TimeChartModel, key: &RowKey, how: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    let (first, last) = (m.first(), m.hour());
    let answers: Vec<Option<Answer>> = (first..=last).map(|h| m.answer(key, h)).collect();
    if answers.iter().all(Option::is_none) {
        return wrong;
    }
    let at = |h: i32| answers.get(usize::try_from(h - first).ok()?).cloned().flatten();
    let changes: Vec<i32> = (first..=last).filter(|h| *h == first || at(*h) != at(h - 1)).collect();
    for h in first - 1..=last {
        let ahead = changes.iter().copied().find(|c| *c > h);
        if m.change_hour(key, h, true) != ahead {
            wrong.push(format!("{how}: key {} after {h}: the next change is {:?}, and the answers change at {ahead:?}", key.as_str(), m.change_hour(key, h, true)));
        }
        let back = changes.iter().rev().copied().find(|c| *c < h + 1);
        if h + 1 <= last + 1 && m.change_hour(key, h + 1, false) != back {
            wrong.push(format!("{how}: key {} before {}: the previous change is {:?}, and the answers change at {back:?}", key.as_str(), h + 1, m.change_hour(key, h + 1, false)));
        }
    }
    let Some(trace) = m.trace(key) else { return wrong };
    for shift in [0u32, m.floor(), m.floor() + 2] {
        let (lo, hi) = (m.offset(first).unwrap() >> shift, m.offset(last).unwrap() >> shift);
        for b in lo..=hi {
            let (a, z) = (m.hour_of(b << shift).max(first), m.hour_of(((b + 1) << shift) - 1).min(last));
            let drawn = trace.range(m.offset(a).unwrap(), m.offset(z).unwrap() + 1, shift).has_value();
            let said = (a..=z).any(|h| valued(at(h).as_ref()));
            if drawn != said {
                wrong.push(format!("{how}: key {} in {a}..={z} at shift {shift}: the trace draws a value {drawn}, and the answers hold one {said}", key.as_str()));
            }
        }
    }
    wrong
}

#[test]
fn every_answer_of_a_projected_or_stepped_chart_is_sound_against_the_hourly_truth() {
    let look = score_look();
    let mut failed: Vec<(u64, String)> = Vec::new();
    for case in 0..CASES {
        let mut rng = Rng(case);
        let n = 48 + usize::try_from(rng.below(260)).unwrap();
        let truth = Truth::generate(&mut rng, n);
        let mut source = truth.write();
        let last = i32::try_from(n).unwrap() - 1;
        let shift = rng.pick(&[0u32, 4, 8]);
        let first = i32::try_from(rng.below(u64::try_from(last / 2).unwrap())).unwrap();
        let from = first + i32::try_from(rng.below(u64::try_from(last - first + 1).unwrap())).unwrap();
        let to = (from + 1 + i32::try_from(rng.below(u64::try_from(last - from + 1).unwrap())).unwrap()).min(last);
        let mut played = Played::open(&mut source, first, from, shift);
        let mut stepped = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(from), from).unwrap();
        let mut wrong = sound(&truth, &stepped, "projected at the playhead");
        let gains = if to > from { played.extend(&mut source, to) } else { Vec::new() };
        crate::series::step(&look, &crate::series::Lines::default(), &played.slice(to), &mut stepped, &gains, to).unwrap();
        let projected = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(to), to).unwrap();
        wrong.extend(sound(&truth, &stepped, "stepped"));
        wrong.extend(sound(&truth, &projected, "projected after the step"));
        if *stepped != *projected {
            wrong.push("the stepped and projected models differ".into());
        }
        failed.extend(wrong.into_iter().map(|w| (case, format!("(hours {n}, shift {shift}, window from {first}, playhead {from} then {to}) {w}"))));
    }
    let mut kinds: Vec<String> = failed.iter().map(|(_, w)| w.split(": ").nth(2).unwrap_or_default().split(';').next().unwrap_or_default().to_owned()).collect();
    kinds.sort();
    kinds.dedup();
    let cases: std::collections::BTreeSet<u64> = failed.iter().map(|(c, _)| *c).collect();
    assert!(failed.is_empty(), "{} wrong answers in cases {cases:?}; kinds {kinds:#?}; first: {:#?}", failed.len(), &failed[..failed.len().min(8)]);
}
