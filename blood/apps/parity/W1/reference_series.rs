use crate::p::{Draws, p};
use crate::value::{recorded, v};
use std::fmt::Write as _;
use widget_data::fixed::Scale;
use widget_data::model::RowKey;
use widget_data::model::series::{Exact, History, Point, Reading, Series, Summary};
use widget_data::value::Value;

fn reading(series: &Series, x: Option<Reading>) -> String {
    x.map_or("-".to_owned(), |x| format!("{}{}", v(&series.value(&x)), p(&x.drawn())))
}
fn point(series: &Series, x: Option<Point>) -> String {
    x.map_or("-".to_owned(), |x| format!("{}={}", x.at, reading(series, Some(x.reading))))
}
fn sum(s: Summary) -> String {
    let floats = [s.first, s.last, s.min, s.max, s.partial_min, s.partial_max, s.drawn_min(), s.drawn_max()];
    format!("{}:{}{}", s.flags, floats.map(|x| p(&x)).join(","), if s.whole() { "w" } else { "" })
}
fn a_sum(d: &mut Draws) -> Summary {
    let base = d.below(1000) as f32;
    let one = Summary { first: base, last: base + 1.0, min: base - 1.0, max: base + 2.0, partial_min: 0.0, partial_max: 0.0, flags: 1 | 64 };
    match d.below(5) {
        0 => Summary { flags: 4 | 16 | 32, ..Summary::EMPTY },
        1 => Summary { partial_min: base - 3.0, partial_max: base, flags: 1 | 2 | 64 | 16, ..one },
        2 => Summary { flags: 8 | 16 | 32, ..Summary::EMPTY },
        _ => one,
    }
}
fn made(x: Result<usize, impl std::fmt::Display>) -> String {
    match x {
        Ok(at) => at.to_string(),
        Err(why) => format!("!{why}"),
    }
}
fn ask(d: &mut Draws, out: &mut String, series: &Series, history: &History) {
    let covered = series.covered();
    writeln!(out, "holds {} {} {}", history.filled(), history.count(), point(series, history.last())).unwrap();
    for _ in 0..12 {
        let hour = d.below(covered + 20);
        writeln!(out, "at {} {} {}", point(series, history.at(hour)), point(series, history.after(hour)), point(series, history.before(hour))).unwrap();
        let shift = d.below(15) as u32;
        let b = d.below((covered >> shift) + 2);
        writeln!(out, "bucket {}", sum(history.bucket(shift, b))).unwrap();
        let from = d.below(covered + 5);
        let until = from + d.below(covered + 5 - from) + d.below(3);
        writeln!(out, "range {}", sum(history.range(from, until, d.below(6) as u32))).unwrap();
        let end = (from + d.below(300)).min(until);
        let mut runs = String::new();
        history.runs(from, end, |a, z, x| runs += &format!(" {a}-{z}:{}", reading(series, x.copied())));
        writeln!(out, "runs{runs}").unwrap();
    }
}
pub fn series(d: &mut Draws, out: &mut String) {
    for _ in 0..700 {
        let origin = d.hour();
        let mut series = Series::new(origin, origin + d.below(9000) as i32).unwrap();
        let covered = series.covered();
        let lines = d.below(3) + 1;
        for line in 0..lines {
            let key = RowKey::from(["a", "b\"", "c", "a"][(line + d.below(2)) as usize]);
            if d.one_in(2) {
                let shift = d.below(7) as u32;
                let steps = d.below((covered >> shift).min(200) + 1);
                let sums: Vec<Summary> = (0..steps).map(|_| a_sum(d)).collect();
                let units: Vec<(i64, i64)> = (0..steps).map(|_| { let low = d.amount(); (low, low + d.below(1000) as i64) }).collect();
                let exact = d.one_in(2).then(|| Exact { scale: Scale::Binary(3), units: units.into_boxed_slice() });
                let before = if d.one_in(3) { d.below(70) } else { d.below(3) << shift };
                let first = origin + before as i32;
                let entering = d.one_in(2);
                let held: Value = recorded(d);
                let at = first + d.below(steps + 3) as i32;
                writeln!(out, "window {}", made(series.add_window(key, shift, first, sums, exact, entering.then_some((at, &held))))).unwrap();
            } else {
                writeln!(out, "line {}", made(series.add_line(key))).unwrap();
            }
        }
        for line in 0..series.lines().len() {
            let mut hour = origin + series.lines()[line].history.filled() as i32;
            let dense = d.one_in(3);
            for _ in 0..d.below(60) {
                let x = recorded(d);
                let made = series.record(line, hour, &x);
                writeln!(out, "record {}", made.map_or_else(|why| format!("!{why}"), |()| "ok".to_owned())).unwrap();
                hour = hour.saturating_add(if d.one_in(20) { -1 } else { d.below(if dense { 3 } else { 400 }) as i32 });
            }
        }
        writeln!(out, "stray {}", series.record(9, origin, &Value::Zero).unwrap_err()).unwrap();
        if let Some(line) = series.lines().first() {
            let key = line.key.clone();
            writeln!(out, "early {}", series.record(0, origin - 1, &Value::Zero).unwrap_err()).unwrap();
            if d.one_in(2) {
                series.finish();
            }
            writeln!(out, "shift {} {} {} {}", series.shift(), p(&series.offset(origin - 1)), series.hour_of(d.below(100)), p(&series.position(&key))).unwrap();
            let asked = series.value_at(&key, origin + d.below(covered) as i32);
            writeln!(out, "value {}", asked.map_or("-".to_owned(), |(at, x)| format!("{at} {}", v(&x)))).unwrap();
        }
        for line in series.lines() {
            ask(d, out, &series, &line.history);
            if let Some(window) = line.history.prefix() {
                let at = d.below(window.sums.len() as u64 + 2) as usize;
                let until = at + d.below(40) as usize;
                writeln!(out, "fold {} {} {} {}", window.start(), window.end(), sum(window.fold(at, until)), window.extent(at).map_or("-".to_owned(), |(low, high)| format!("{low} {high}"))).unwrap();
            }
        }
    }
    writeln!(out, "backwards {}", Series::new(5, 4).unwrap_err()).unwrap();
}
