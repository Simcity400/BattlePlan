use std::collections::{BTreeMap, BTreeSet};

use app_harness::family_page::JAN_1936;
use dataset::chart_read::{self, Gain, Read, Source};
use dataset::level::{self, Held, LEVELS, RECORDED};
use dataset::stream::Reading;
use dataset::stream_out::SeriesOut;
use scene_marks::Rect;
use timeline::Span;
use widget_core::model::series::Summary;
use widget_core::model::{Paint, Valid};
use widget_core::value::Reason;
use widget_core::{Ctx, Family, Fixed, Format, Value};
use widget_time_chart::{ChartState, TimeChart, TimeChartBuilder, TimeChartModel, Who};

fn thread_cpu_ns() -> u64 {
    platform::meter::precise_thread_ns()
}

const YEAR: i32 = 8_760;
const ABSENT: &str = "The bench holds no row for this country at this hour";

type Entries = Vec<(i32, Vec<u8>)>;

struct Memory {
    chunks: Vec<Span>,
    hours: Vec<Entries>,
    levels: Vec<[Entries; LEVELS.len()]>,
}

fn serve(entries: &Entries, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> i32 {
    let first = entries.first().map_or(from, |(at, _)| *at);
    let lo = usize::try_from(from - first).unwrap_or(0).min(entries.len());
    let hi = usize::try_from(through - first + 1).unwrap_or(0).min(entries.len());
    let mut shows = from - 1;
    for (at, bytes) in &entries[lo..hi.max(lo)] {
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

fn value(e: usize, h: i32) -> i64 {
    let x = f64::from(h - JAN_1936);
    let s = e as f64 * 1.37;
    (1_000.0 * (1.0 + 0.3 * (x * 0.0011 + s).sin() + 0.1 * (x * 0.013 + s * 2.1).sin())).round() as i64
}

fn recording(lines: usize, hourly: bool, years: i32) -> (Memory, Span) {
    let span = Span::new(JAN_1936, JAN_1936 + years * YEAR - 1).expect("a span");
    let chunks = dataset::chunks(span);
    let mut out = SeriesOut::new(ABSENT);
    let mut hours: Vec<Entries> = Vec::new();
    let mut levels = Vec::new();
    for chunk in &chunks {
        let mut kept = Entries::new();
        for h in chunk.first()..=chunk.last() {
            out.begin(h);
            out.lit();
            for e in 0..lines {
                if hourly || (h - JAN_1936).rem_euclid(24) == i32::try_from(e % 24).unwrap_or(0) || h == span.first() {
                    out.set(e as u64, Reading::Value(value(e, h)));
                }
            }
            let mut bytes = Vec::new();
            if h == chunk.first() {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            kept.push((h, bytes));
        }
        levels.push(level::build(*chunk, &kept).expect("levels build"));
        hours.push(kept);
    }
    (Memory { chunks, hours, levels }, span)
}

fn held_value(held: &Held) -> Value {
    match held {
        Held::Value(v) => Value::known(Fixed::integer(i128::from(*v))),
        Held::AtLeast(v, why) => Value::partial(Fixed::integer(i128::from(*v)), Reason::new(why.as_ref()).unwrap_or_else(|_| Reason::new("not recorded").expect("fixed")), widget_core::Bound::AtLeast),
        Held::Missing(why) => Value::NotRecorded(Reason::new(why.as_ref()).unwrap_or_else(|_| Reason::new("not recorded").expect("fixed"))),
        Held::Dark(dark) => Value::NotRecorded(Reason::new(dark.reason().as_ref()).unwrap_or_else(|_| Reason::new("not recorded").expect("fixed"))),
        Held::Absent => Value::NotApplicable(Reason::new(ABSENT).expect("fixed")),
    }
}

fn shift_for(hours: i32, px: f32) -> u32 {
    let per = hours as f32 / px;
    (0..31).find(|&s| (1u64 << s) as f32 >= per).unwrap_or(31)
}

fn project(read: &Read, last: i32, stacked: bool) -> Valid<TimeChartModel> {
    let shift = read.shift;
    let origin = i32::try_from(read.first << shift).expect("an hour");
    let mut b = if stacked { TimeChartBuilder::stacked(origin, last, "Score", Format::Integer) } else { TimeChartBuilder::lines(origin, last, "Score", Format::Integer) };
    b.step();
    let mut keys: BTreeSet<u64> = read.entered.keys().copied().collect();
    for bucket in &read.closed {
        keys.extend(bucket.keys().copied());
    }
    for g in &read.gains {
        if let Gain::Hour { changes, .. } = g {
            keys.extend(changes.iter().map(|(k, _)| *k));
        }
    }
    keys.remove(&RECORDED);
    for (i, key) in keys.into_iter().enumerate() {
        let who = Who::named(&format!("#{key}"), Paint::Series(u8::try_from(i % 20).unwrap_or(0)));
        let readings: Vec<(i32, Value)> = read
            .gains
            .iter()
            .filter_map(|g| match g {
                Gain::Hour { hour, changes } => changes.iter().find(|(k, _)| *k == key).map(|(_, h)| (*hour, held_value(h))),
                Gain::Closed { .. } => None,
            })
            .collect();
        if shift == 0 {
            b.line(&format!("{key}"), who).readings(readings);
            continue;
        }
        let sums: Vec<Summary> = read.closed.iter().map(|m| m.get(&key).map_or(Summary::EMPTY, |b| b.sum.summary())).collect();
        let enter = read.entered.get(&key).map(|h| (read.edge.from - 1, held_value(h)));
        b.line(&format!("{key}"), who).window(shift, origin, sums, None, enter).readings(readings);
    }
    b.build().expect("a windowed chart")
}

fn readings_of(memory: &Memory, from: i32, last: i32) -> BTreeMap<u64, Vec<(i32, Value)>> {
    let mut decoder = dataset::stream::Decoder::default();
    let mut population = level::Population::default();
    let mut per: BTreeMap<u64, Vec<(i32, Value)>> = BTreeMap::new();
    for entries in &memory.hours {
        for (h, bytes) in entries.iter().filter(|(h, _)| *h <= last) {
            let changes = population.hour(*h, &decoder.hour(*h, bytes).expect("decodes"));
            if *h == from {
                for (k, held) in population.state.iter().filter(|(k, _)| **k != RECORDED) {
                    per.entry(*k).or_default().push((*h, held_value(held)));
                }
            } else if *h > from {
                for (k, held) in changes.iter().filter(|(k, _)| *k != RECORDED) {
                    per.entry(*k).or_default().push((*h, held_value(held)));
                }
            }
        }
    }
    per
}

fn readings_model(per: &BTreeMap<u64, Vec<(i32, Value)>>, from: i32, last: i32, stacked: bool) -> Valid<TimeChartModel> {
    let mut b = if stacked { TimeChartBuilder::stacked(from, last, "Score", Format::Integer) } else { TimeChartBuilder::lines(from, last, "Score", Format::Integer) };
    b.step();
    for (i, (key, readings)) in per.iter().enumerate() {
        b.line(&format!("{key}"), Who::named(&format!("#{key}"), Paint::Series(u8::try_from(i % 20).unwrap_or(0)))).readings(readings.iter().cloned());
    }
    b.build().expect("a readings chart")
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, u64) {
    let t0 = thread_cpu_ns();
    let out = f();
    (out, thread_cpu_ns() - t0)
}

fn per_call<T>(mut f: impl FnMut() -> T) -> u64 {
    let t0 = thread_cpu_ns();
    let mut n = 0u64;
    while thread_cpu_ns() - t0 < 200_000_000 || n < 3 {
        std::hint::black_box(f());
        n += 1;
    }
    (thread_cpu_ns() - t0) / n
}

fn ms(ns: u64) -> f64 {
    ns as f64 / 1e6
}

fn kib(b: usize) -> f64 {
    b as f64 / 1024.0
}

fn step_once(model: &mut Valid<TimeChartModel>, edge: &mut chart_read::Edge, source: &mut Memory, hour: i32) -> u64 {
    let appended = edge.append(source, hour);
    assert_eq!(appended.failed, None, "an hour appends");
    let gains = appended.gains;
    let mut st = model.step(hour).expect("a step");
    for g in &gains {
        if let Gain::Hour { hour, changes } = g {
            for (k, h) in changes.iter().filter(|(k, _)| *k != RECORDED) {
                st.reading_at(&format!("{k}"), *hour, &held_value(h));
            }
        }
    }
    let delta = st.finish().expect("a delta");
    model.apply(&delta).expect("the delta applies");
    gains.len() as u64
}

pub fn run(cx: &Ctx<'_>) {
    let px = 500.0f32;
    let body = Rect::new(0.0, 0.0, px, 300.0);
    let state = ChartState::default();
    println!("--- series window: a ten-year window at {px} px");
    println!("{:<44} {:>10} {:>10} {:>11} {:>10} {:>11} {:>11} {:>12} {:>12}", "case", "records", "read ms", "project ms", "model KiB", "step us", "zoom ms", "pan ms", "before");
    for (lines, hourly) in [(20usize, false), (20, true), (200, false), (200, true)] {
        let (mut source, span) = recording(lines, hourly, 16);
        let last = span.last() - 2_000;
        let first = last - 10 * YEAR + 1;
        let shift = shift_for(10 * YEAR, px);
        for stacked in [false, true] {
            let read = chart_read::read(&mut source, None, first, last, shift).expect("a window reads");
            let model = project(&read, last, stacked);
            let small = lines * if hourly { 24 } else { 1 } <= 480;
            let per = small.then(|| readings_of(&source, first, last));
            let (mut read_ns, mut project_ns, mut before_ns, mut before_bytes) = (u64::MAX, u64::MAX, u64::MAX, 0usize);
            for _ in 0..3 {
                read_ns = read_ns.min(per_call(|| chart_read::read(&mut source, None, first, last, shift).expect("a window reads")));
                project_ns = project_ns.min(per_call(|| project(&read, last, stacked)));
                if let Some(per) = &per {
                    before_ns = before_ns.min(per_call(|| readings_model(per, first, last, stacked)));
                    before_bytes = readings_model(per, first, last, stacked).memory();
                }
            }
            let layout = TimeChart::layout(&model, None, &state, body, cx);
            assert!(layout.shift >= shift, "the layout draws no finer than the window");
            let mut held = model.clone();
            let mut edge = read.edge.clone();
            let steps = 1_500;
            let (_, step_ns) = timed(|| {
                for h in last + 1..=last + steps {
                    step_once(&mut held, &mut edge, &mut source, h);
                }
            });
            let month = shift_for(720, px);
            let zoom_ns = per_call(|| project(&chart_read::read(&mut source, None, last - 719, last, month).expect("a month reads"), last, stacked));
            let pan_ns = per_call(|| project(&chart_read::read(&mut source, None, first - 5 * YEAR, last - 5 * YEAR, shift).expect("a pan reads"), last - 5 * YEAR, stacked));
            let before = if small { format!("{:.1} ms {:.0} KiB", ms(before_ns), kib(before_bytes)) } else { "not built".to_owned() };
            let case = format!("{lines} lines, {} change, {}", if hourly { "hourly" } else { "daily" }, if stacked { "stacked" } else { "lines" });
            println!(
                "{:<44} {:>10} {:>10.2} {:>11.2} {:>10.1} {:>11.2} {:>11.2} {:>12.2} {:>12}",
                case,
                read.cost.window_records + read.cost.warm_records,
                ms(read_ns),
                ms(project_ns),
                kib(model.memory()),
                step_ns as f64 / 1e3 / steps as f64,
                ms(zoom_ns),
                ms(pan_ns),
                before
            );
        }
        drop(source);
    }
}
