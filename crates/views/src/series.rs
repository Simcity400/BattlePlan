use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::chart_read::{self, Read};
use dataset::level::{Held, RECORDED, bucket_start};
use widget_core::model::series::{Summary, flag};
use widget_core::model::{Cell, Paint, Row, RowKey, TableDelta, Valid};
use widget_core::{Fixed, Format, TextValue, Value};
use widget_time_chart::{TimeChartBuilder, TimeChartModel, Who};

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

pub fn line_key(key: u64) -> String {
    key.to_string()
}

fn reason(text: &str) -> widget_core::Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
}

const UNSCALED: &str = "The stored value does not fit the chart's number at this scale.";

pub fn value(look: &Look, held: &Held) -> Value {
    match held {
        Held::Value(v) => Fixed::new(i128::from(*v), look.decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        Held::Missing(why) => Value::NotRecorded(reason(why)),
        Held::Absent => Value::NotApplicable(reason(look.absent)),
    }
}

fn paint(index: usize) -> Paint {
    Paint::Series(u8::try_from(index % 20).unwrap_or(0))
}

fn dark_only(sum: &Summary) -> bool {
    sum.flags & flag::VALUE == 0 && sum.flags & flag::MISSING != 0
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

pub fn gaps(read: &Read, gains: &[(i32, Gain)]) -> Vec<(i32, Option<i32>, Arc<str>)> {
    let mut out: Vec<(i32, Option<i32>, Arc<str>)> = Vec::new();
    let span = |i: usize| {
        let at = read.first + i as i64;
        (i32::try_from(bucket_start(at, read.shift)).unwrap_or(i32::MIN), i32::try_from(bucket_start(at + 1, read.shift) - 1).unwrap_or(i32::MAX))
    };
    for (i, bucket) in read.closed.iter().enumerate() {
        let Some(b) = bucket.get(&RECORDED).filter(|b| dark_only(&b.sum.summary())) else { continue };
        let (first, last) = span(i);
        match out.last_mut() {
            Some((_, Some(end), _)) if *end + 1 == first => *end = last,
            _ => out.push((first, Some(last), b.reason.clone().unwrap_or_else(|| Arc::from(UNREASONED)))),
        }
    }
    let at = edge(read);
    if let Some(Held::Missing(why)) = read.entered.get(&RECORDED) {
        match out.last_mut() {
            Some((_, end @ Some(_), _)) if end.is_some_and(|e| e + 1 == at) => *end = None,
            _ => out.push((at, None, Arc::clone(why))),
        }
    }
    for (_, gain) in gains {
        let Gain::Series(chart_read::Gain::Hour { hour, changes }) = gain else { continue };
        let Some((_, held)) = changes.iter().find(|(k, _)| *k == RECORDED) else { continue };
        let open = out.last().is_some_and(|g| g.1.is_none());
        match held {
            Held::Missing(why) if !open => out.push((*hour, None, Arc::clone(why))),
            Held::Value(_) | Held::Absent if open => {
                if let Some(g) = out.last_mut() {
                    g.1 = Some(hour - 1);
                }
            }
            _ => {}
        }
    }
    out
}

pub fn chart(look: &Look, slice: &Slice, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let read = read_of(slice)?;
    let shift = read.shift;
    let origin = origin(read);
    let hour = hour.min(slice.through);
    let edge = edge(read);
    let (gains, spans) = slice.window.gains(i32::MIN, hour, |g| (g.to_vec(), gaps(read, g)));
    let mut changed: BTreeMap<u64, Vec<(i32, Value)>> = BTreeMap::new();
    for (_, gain) in &gains {
        if let Gain::Series(chart_read::Gain::Hour { hour, changes }) = gain {
            for (key, held) in changes.iter().filter(|(k, _)| *k != RECORDED) {
                changed.entry(*key).or_default().push((*hour, value(look, held)));
            }
        }
    }
    let hourly = if shift == 0 { read.hourly() } else { None };
    let mut keys: BTreeSet<u64> = read.entered.keys().copied().chain(changed.keys().copied()).collect();
    for bucket in &read.closed {
        keys.extend(bucket.keys().copied());
    }
    keys.remove(&RECORDED);
    let mut b = TimeChartBuilder::lines(origin, hour.max(origin), look.measure, look.format.clone());
    if look.step {
        b.step();
    }
    for (first, last, why) in &spans {
        b.gap(*first, *last, why);
    }
    for (index, key) in keys.into_iter().enumerate() {
        let mut readings = changed.remove(&key).unwrap_or_default();
        let who = Who::named(&(look.name)(key), paint(index));
        let line_key = line_key(key);
        if let Some(hourly) = hourly.as_ref().filter(|_| !read.closed.is_empty()) {
            let mut before: Vec<(i32, Value)> = hourly.get(&key).map(|h| h.iter().map(|(at, held)| (*at, value(look, held))).collect()).unwrap_or_default();
            before.append(&mut readings);
            b.line(&line_key, who).readings(before);
            continue;
        }
        if read.closed.is_empty() {
            if let Some(held) = read.entered.get(&key).filter(|_| readings.first().is_none_or(|(at, _)| *at > origin)) {
                readings.insert(0, (origin, value(look, held)));
            }
            b.line(&line_key, who).readings(readings);
            continue;
        }
        let sums: Vec<Summary> = read.closed.iter().map(|m| m.get(&key).map_or(Summary::EMPTY, |b| b.sum.summary_scaled(look.decimals))).collect();
        let enter = read.entered.get(&key).map(|held| (edge - 1, value(look, held)));
        b.line(&line_key, who).window(shift, origin, sums, enter).readings(readings);
    }
    b.build().map_err(|e| e.to_string())
}

pub fn step(look: &Look, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let base = model.hour();
    let mut fresh: Vec<u64> = Vec::new();
    let delta = {
        let mut s = model.step(hour).map_err(|e| e.to_string())?;
        let mut open = model.gap_spans().last().is_some_and(|g| g.last.is_none());
        for (_, gain) in gains {
            let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain else { continue };
            if *at <= base || *at > hour {
                continue;
            }
            for (key, held) in changes {
                if *key == RECORDED {
                    match held {
                        Held::Missing(why) if !open => {
                            s.gap_begins(*at, why);
                            open = true;
                        }
                        Held::Value(_) | Held::Absent if open => {
                            s.gap_ends(at - 1);
                            open = false;
                        }
                        _ => {}
                    }
                    continue;
                }
                let line = line_key(*key);
                if model.series.line(&RowKey::new(line.clone())).is_none() && !fresh.contains(key) {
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
