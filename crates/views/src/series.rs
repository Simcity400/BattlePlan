use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use dataset::chart_read::{self, Read};
use dataset::level::{Bucket, Held, RECORDED, bucket_start};
use widget_core::model::series::{Exact, Summary, flag};
use widget_core::model::{Cell, Paint, Row, RowKey, TableDelta, Valid};
use widget_core::{Fixed, Format, TextValue, Value};
use dataset::stream::Dark;
use widget_time_chart::{Darkness, TimeChartBuilder, TimeChartModel, Who};

use crate::window::{Base, Gain, Slice};

#[derive(Clone, Debug)]
pub struct Look {
    pub measure: &'static str,
    pub format: Format,
    pub decimals: u8,
    pub step: bool,
    pub absent: &'static str,
    pub name: fn(u64) -> String,
}

const NOT_SERIES: &str = "This chart reads a series window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
const NO_NAME: &str = "The recording holds no name for this series.";
pub const VARIES: &str = "The recording gives more than one reason in these hours; a finer read shows each.";

pub fn line_key(key: u64) -> String {
    key.to_string()
}

fn reason(text: &str) -> widget_core::Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
}

fn said(why: &Arc<str>) -> Arc<str> {
    if why.trim().is_empty() { Arc::from(UNREASONED) } else { Arc::clone(why) }
}

const UNSCALED: &str = "The stored value does not fit the chart's number at this scale.";

pub fn value(look: &Look, held: &Held) -> Value {
    match held {
        Held::Value(v) => Fixed::new(i128::from(*v), look.decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        Held::Missing(why) => Value::NotRecorded(reason(why)),
        Held::Dark(dark) => Value::NotRecorded(reason(dark.reason())),
        Held::Absent => Value::NotApplicable(reason(look.absent)),
    }
}

fn paint(index: usize) -> Paint {
    Paint::Series(u8::try_from(index % 20).unwrap_or(0))
}

const BREAKS: u8 = flag::BREAK_BEFORE | flag::BREAK_AFTER;

fn dark_only(sum: &Summary) -> bool {
    sum.flags & flag::VALUE == 0 && sum.flags & flag::MISSING != 0
}

fn explained(dark: &Dark) -> (Darkness, Arc<str>) {
    let kind = match dark {
        Dark::Gap(_) => Darkness::Gap,
        Dark::Blind(_) => Darkness::Blind,
    };
    (kind, said(dark.reason()))
}

fn band_of(coverage: &Bucket) -> (Darkness, Arc<str>) {
    let varies = (Darkness::Varies, Arc::from(VARIES));
    if coverage.sum.varied() {
        return varies;
    }
    let Some(first) = coverage.dark.as_ref().map(explained) else { return varies };
    match &coverage.end {
        Held::Dark(end) if explained(end) != first => varies,
        _ => first,
    }
}

fn held(coverage: Option<&Bucket>, own: Option<&Bucket>, decimals: u8) -> Summary {
    let mut sum = own.map_or(Summary { flags: flag::ABSENT | BREAKS, ..Summary::EMPTY }, |b| b.sum.summary_scaled(decimals));
    let Some(lit) = coverage.map(|c| c.sum.flags) else { return sum };
    if lit & flag::MISSING == 0 {
        return sum;
    }
    let seen_absent = lit & flag::VALUE != 0 && sum.flags & (flag::VALUE | flag::MISSING) == 0;
    sum.flags = (sum.flags & !flag::ABSENT) | flag::MISSING | if seen_absent { flag::ABSENT } else { 0 };
    sum
}

fn read_of(slice: &Slice) -> Result<&Read, String> {
    match &slice.window.base {
        Base::Series(read) => Ok(read),
        Base::History { .. } => Err(NOT_SERIES.to_owned()),
    }
}

pub fn origin(read: &Read) -> i32 {
    i32::try_from(bucket_start(read.first, read.shift)).unwrap_or(i32::MIN)
}

fn edge(read: &Read) -> i32 {
    i32::try_from(bucket_start(read.first + read.closed.len() as i64, read.shift)).unwrap_or(i32::MAX)
}

type Band = (i32, Option<i32>, Darkness, Arc<str>);

fn coverage_changes(bands: &mut Vec<Band>, hour: i32, held: &Held) {
    let open = bands.last_mut().filter(|g| g.1.is_none());
    let now = match held {
        Held::Dark(dark) => Some(explained(dark)),
        Held::Missing(_) | Held::Value(_) | Held::Absent => None,
    };
    match (now, open) {
        (Some((kind, why)), None) => bands.push((hour, None, kind, why)),
        (Some((kind, why)), Some(g)) if g.2 == kind && g.3 == why => {}
        (Some((kind, why)), Some(g)) if g.0 == hour => (g.2, g.3) = (kind, why),
        (Some((kind, why)), Some(g)) => {
            g.1 = Some(hour - 1);
            bands.push((hour, None, kind, why));
        }
        (None, Some(g)) if g.0 == hour => {
            bands.pop();
        }
        (None, Some(g)) => g.1 = Some(hour - 1),
        (None, None) => {}
    }
}

pub fn gaps(read: &Read, first: i32, gains: &[(i32, Gain)]) -> Vec<Band> {
    let mut out: Vec<Band> = Vec::new();
    let span = |i: usize| {
        let at = read.first + i as i64;
        (i32::try_from(bucket_start(at, read.shift)).unwrap_or(i32::MIN).max(first), i32::try_from(bucket_start(at + 1, read.shift) - 1).unwrap_or(i32::MAX))
    };
    for (i, bucket) in read.closed.iter().enumerate() {
        let Some(b) = bucket.get(&RECORDED).filter(|b| dark_only(&b.sum.summary())) else { continue };
        let (first, last) = span(i);
        let (kind, why) = band_of(b);
        match out.last_mut() {
            Some((_, Some(end), k, r)) if *end + 1 == first && *k == kind && *r == why => *end = last,
            _ => out.push((first, Some(last), kind, why)),
        }
    }
    let at = edge(read).max(first);
    if let Some(Held::Dark(dark)) = read.entered.get(&RECORDED) {
        let (kind, why) = explained(dark);
        match out.last_mut() {
            Some((_, end @ Some(_), k, r)) if end.is_some_and(|e| e + 1 == at) && *k == kind && *r == why => *end = None,
            _ => out.push((at, None, kind, why)),
        }
    }
    for (_, gain) in gains {
        let Gain::Series(chart_read::Gain::Hour { hour, changes }) = gain else { continue };
        if let Some((_, held)) = changes.iter().find(|(k, _)| *k == RECORDED) {
            coverage_changes(&mut out, *hour, held);
        }
    }
    out
}

fn meet(order: &mut Vec<u64>, seen: &mut HashSet<u64>, key: u64) {
    if key != RECORDED && seen.insert(key) {
        order.push(key);
    }
}

pub fn chart(look: &Look, slice: &Slice, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let read = read_of(slice)?;
    let shift = read.shift;
    let origin = origin(read);
    let hour = hour.min(slice.through);
    let edge = edge(read);
    let first = slice.window.first.max(origin);
    let (gains, spans) = slice.window.gains(None, hour, |g| (g.to_vec(), gaps(read, first, g)));
    let mut order: Vec<u64> = Vec::new();
    let mut seen: HashSet<u64> = HashSet::new();
    for bucket in &read.closed {
        bucket.keys().for_each(|&k| meet(&mut order, &mut seen, k));
    }
    read.entered.keys().for_each(|&k| meet(&mut order, &mut seen, k));
    let held_keys = order.len();
    let mut changed: BTreeMap<u64, Vec<(i32, Value)>> = BTreeMap::new();
    for (_, gain) in &gains {
        if let Gain::Series(chart_read::Gain::Hour { hour, changes }) = gain {
            for (key, held) in changes.iter().filter(|(k, _)| *k != RECORDED) {
                meet(&mut order, &mut seen, *key);
                changed.entry(*key).or_default().push((*hour, value(look, held)));
            }
        }
    }
    let hourly = if shift == 0 { read.hourly() } else { None };
    let mut b = TimeChartBuilder::lines(origin, hour.max(origin), look.measure, look.format.clone());
    if look.step {
        b.step();
    }
    if first > origin {
        b.first(first);
    }
    for (first, last, kind, why) in &spans {
        b.gap(*first, *last, *kind, why);
    }
    for (index, key) in order.into_iter().enumerate() {
        let mut readings = changed.remove(&key).unwrap_or_default();
        let who = Who::named(&(look.name)(key), paint(index));
        let line_key = line_key(key);
        if let Some(hourly) = hourly.as_ref().filter(|_| !read.closed.is_empty()) {
            let mut before: Vec<(i32, Value)> = hourly.get(&key).map(|h| h.iter().map(|(at, held)| (*at, value(look, held))).collect()).unwrap_or_default();
            before.append(&mut readings);
            b.line(&line_key, who).readings(before);
            continue;
        }
        if read.closed.is_empty() || index >= held_keys {
            if let Some(held) = read.entered.get(&key).filter(|_| readings.first().is_none_or(|(at, _)| *at > origin)) {
                readings.insert(0, (origin, value(look, held)));
            }
            b.line(&line_key, who).readings(readings);
            continue;
        }
        let sums: Vec<Summary> = read.closed.iter().map(|m| held(m.get(&RECORDED), m.get(&key), look.decimals)).collect();
        let exact = Exact::new(look.decimals, read.closed.iter().map(|m| m.get(&key).map_or((0, 0), |b| (b.sum.min, b.sum.max))).collect());
        let enter = read.entered.get(&key).map(|held| (edge - 1, value(look, held)));
        b.line(&line_key, who).window(shift, origin, sums, Some(exact), enter).readings(readings);
    }
    b.build().map_err(|e| e.to_string())
}

#[cfg(test)]
thread_local! {
    pub(crate) static KEY_PROBES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn probe<T>(cost: u64, found: T) -> T {
    #[cfg(test)]
    KEY_PROBES.with(|p| p.set(p.get() + cost));
    #[cfg(not(test))]
    let _ = cost;
    found
}

pub fn step(look: &Look, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let base = model.hour();
    let mut fresh: Vec<u64> = Vec::new();
    let mut met: HashSet<u64> = HashSet::new();
    let delta = {
        let mut s = model.step(hour).map_err(|e| e.to_string())?;
        let mut bands: Vec<Band> = model.gap_spans().last().filter(|g| g.last.is_none()).map(|g| (g.first, None, g.kind, Arc::from(g.reason.as_str()))).into_iter().collect();
        for (_, gain) in gains {
            let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain else { continue };
            if *at <= base || *at > hour {
                continue;
            }
            for (key, held) in changes {
                if *key == RECORDED {
                    let before = bands.last().cloned();
                    coverage_changes(&mut bands, *at, held);
                    let now = bands.last().cloned();
                    if before != now {
                        if before.is_some_and(|b| b.1.is_none()) {
                            s.gap_ends(at - 1);
                        }
                        if let Some((first, None, kind, why)) = now.filter(|n| n.0 == *at) {
                            s.gap_begins(first, kind, &why);
                        }
                    }
                    continue;
                }
                let line = line_key(*key);
                if model.series.line(&RowKey::new(line.clone())).is_none() && probe(1, met.insert(*key)) {
                    fresh.push(*key);
                }
                s.reading_at(&line, *at, &value(look, held));
            }
        }
        let mut delta = s.finish().map_err(|e| e.to_string())?;
        let count = model.looks.len();
        delta.looks = TableDelta {
            inserted: fresh
                .iter()
                .enumerate()
                .map(|(i, &key)| Row {
                    key: RowKey::new(line_key(key)),
                    cells: vec![Cell::Text(TextValue::from_option(Some((look.name)(key).as_str()), reason(NO_NAME))), Cell::Paint(paint(count + i)), Cell::Empty, Cell::Int(0)],
                })
                .collect(),
            ..TableDelta::default()
        };
        delta
    };
    model.apply(&delta).map_err(|e| e.to_string())
}
