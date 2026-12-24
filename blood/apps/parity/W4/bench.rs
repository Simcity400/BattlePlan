use crate::fit::Ruled;
use crate::marks::Pictures;
use scene_marks::Fades;
use std::fmt::Write as _;
use std::time::Instant;
use widget_core::body::{Body, Subject};
use widget_core::model::{Darkness, Paint, RowKey};
use widget_core::value::{Reason, Text};
use widget_core::{Ctx, Family, Fixed, Format, FrameContent, Panel, TextValue, Valid, Value};
use widget_models::timeline::model::TimelineBuilder;
use widget_models::timeline::window::Zoom as Span;
use widget_time_chart::{Form, TimeChart, TimeChartBuilder, Who, Zoom};
use widget_timeline::Timeline;
use widget_timeline::layout::TimelineTarget;

const BEGIN: i32 = 60_759_371;
const REACH: i32 = 8760;
const HOURS: i32 = 105_000;
const SOFT: Fades = Fades { enter: 0.1, exit: 0.12 };

struct Shape {
    name: &'static str,
    form: Form,
    lines: u64,
    every: i32,
    log: bool,
    falls: bool,
}

fn known(t: &str) -> TextValue {
    TextValue::Known(Text::new(t).unwrap())
}

fn say(name: &str, what: &str, took: &mut [u64], out: &mut String) {
    took.sort_unstable();
    let ns = took[took.len() / 2];
    writeln!(out, "{name} {what}: {} builds, all {}.{} us", took.len(), ns / 1000, ns / 100 % 10).unwrap();
}

fn model(s: &Shape, hours: i32) -> Valid<widget_time_chart::TimeChartModel> {
    let mut b = match s.form {
        Form::Lines => TimeChartBuilder::lines(BEGIN, BEGIN + hours, "Losses", Format::Integer),
        Form::Stacked => TimeChartBuilder::stacked(BEGIN, BEGIN + hours, "Losses", Format::Integer),
        Form::Share => TimeChartBuilder::share(BEGIN, BEGIN + hours, "Losses", Format::Integer),
    };
    b.log(s.log);
    for i in 0..s.lines {
        let (mut at, mut k, mut readings) = (0, i as i64 * 7919, Vec::new());
        while at <= hours {
            k = (k * 1_103_515_245 + 12345) % 2_147_483_648;
            let units = if s.falls && k % 4 == 0 { 0 } else { 100 + i as i64 * 10 + k % 900 };
            readings.push((BEGIN + at, Value::known(Fixed::integer(i128::from(units)))));
            at += s.every;
        }
        let _ = b.line(&format!("C{i}"), Who::new(known(&format!("Country {i}")), Paint::Series((i % 9) as u8))).readings(readings);
    }
    b.build().unwrap()
}

fn empty<F: Family>() -> Panel<F> {
    let subject = Subject { subject: "x".to_owned(), things: "y".to_owned(), loading_label: None, pinned: false };
    let mut panel = Panel::<F>::new(FrameContent { title: "Title".to_owned(), ..Default::default() }, subject, (1600.0, 900.0));
    panel.set_body(Body::Picture);
    panel
}

fn built<F: Family>(panel: &mut Panel<F>, cx: &Ctx<'_>, change: impl FnOnce(&mut F::State)) -> u64 {
    let mut state = panel.state().clone();
    change(&mut state);
    panel.set_state(state);
    let begun = Instant::now();
    if panel.needs_rebuild(cx) {
        let _ = panel.rebuild(cx, SOFT);
    }
    u64::try_from(begun.elapsed().as_nanos()).unwrap()
}

fn chart(s: &Shape, out: &mut String) {
    let looks = crate::fit::looks();
    let (tokens, styles) = &looks[0];
    let cx = &Ctx::new(tokens, styles, &Ruled, 0).with_art(&Pictures);
    let mut panel = empty::<TimeChart>();
    let _ = panel.set_model(model(s, HOURS), None);
    let from = HOURS / 2;
    let window = |a: i32, z: i32| Some(Zoom::Window(BEGIN + a, BEGIN + z));
    let first = built(&mut panel, cx, |st| st.zoom = window(from, from + REACH));
    say(s.name, "first", &mut [first], out);
    for (what, sign) in [("later", 1), ("earlier", -1)] {
        let mut took: Vec<u64> = (1..161).map(|k| { let at = from + sign * k * (REACH / 200); built(&mut panel, cx, |st| st.zoom = window(at, at + REACH)) }).collect();
        say(s.name, what, &mut took, out);
        built(&mut panel, cx, |st| st.zoom = window(from, from + REACH));
    }
    let mut took: Vec<u64> = (1..161).map(|k| built(&mut panel, cx, |st| st.zoom = window(from - k * 20, from + REACH + k * 20))).collect();
    say(s.name, "zoom", &mut took, out);
    let mut took: Vec<u64> = (0..20).map(|k| { let at = (k * 7919 * 13) % (HOURS - REACH); built(&mut panel, cx, |st| st.zoom = window(at, at + REACH)) }).collect();
    say(s.name, "far", &mut took, out);
    built(&mut panel, cx, |st| st.zoom = window(from, from + REACH));
    let mut took: Vec<u64> = (0..60).map(|k| built(&mut panel, cx, |st| {
        st.over = Some(widget_time_chart::ChartTarget::Plot);
        st.hover = Some(BEGIN + from + 1000 + k * 7);
        st.pointer_x = Some(300.0 + k as f32);
        st.pointer_y = Some(400.0);
    })).collect();
    say(s.name, "pointer", &mut took, out);
    if s.lines > 50 {
        return;
    }
    built(&mut panel, cx, |st| { *st = Default::default(); st.zoom = window(HOURS - REACH, HOURS); });
    let mut took: Vec<u64> = (1..24).map(|k| {
        let _ = panel.set_model(model(s, HOURS + k), None);
        built(&mut panel, cx, |st| st.zoom = window(HOURS - REACH, HOURS + k))
    }).collect();
    say(s.name, "hour", &mut took[..8].to_vec(), out);
    say(s.name, "quiet hour", &mut took.split_off(8), out);
}

fn timeline(count: i32, hours: i32) -> Valid<widget_models::timeline::model::TimelineModel> {
    let mut b = TimelineBuilder::new(BEGIN + hours, BEGIN);
    b.gap(BEGIN + 60_000, Some(BEGIN + 60_100), Darkness::Gap, Reason::new("off").unwrap());
    for i in 0..count {
        let _ = b.lane(&format!("war {i}"), known(&format!("War {i}"))).blank(known("Peace"));
    }
    for i in 0..count {
        for k in 0..200 {
            let _ = b.run(&format!("war {i}"), &format!("run {k}"), BEGIN + k * 500 + i, Some(BEGIN + k * 500 + i + 400)).label(known(&format!("run {k}")));
        }
    }
    b.build().unwrap()
}

fn lanes(name: &str, count: i32, out: &mut String) {
    let looks = crate::fit::looks();
    let (tokens, styles) = &looks[0];
    let cx = &Ctx::new(tokens, styles, &Ruled, 0).with_art(&Pictures);
    let mut panel = empty::<Timeline>();
    let _ = panel.set_model(timeline(count, HOURS), None);
    let span = |span: i32, end: i32| Some(Span { span, end: Some(BEGIN + end) });
    let first = built(&mut panel, cx, |st| st.zoom = span(9000, 62_000));
    say(name, "first", &mut [first], out);
    for what in ["drag", "blank", "gap", "zoom", "far"] {
        let lane = || RowKey::from("war 5");
        let hover = match what {
            "blank" => Some(TimelineTarget::Blank(lane(), BEGIN + 80 * 500 + 5 + 401)),
            "gap" => Some(TimelineTarget::Gap(lane(), BEGIN + 60_000)),
            _ => None,
        };
        built(&mut panel, cx, |st| { st.list.hover = hover; st.zoom = span(9000, 62_000); });
        let mut took: Vec<u64> = (1..61).map(|k| built(&mut panel, cx, |st| st.zoom = match what {
            "zoom" => span(9000 + 20 * k, 62_000 + k * 10),
            "far" => span(9000, 9000 + (k * 7919 * 13) % (HOURS - 9000)),
            _ => span(9000, 62_000 + k * 40),
        })).collect();
        say(name, what, &mut took, out);
    }
    built(&mut panel, cx, |st| { st.list.hover = None; st.zoom = span(9000, HOURS); });
    let mut took: Vec<u64> = (1..13).map(|k| {
        let _ = panel.set_model(timeline(count, HOURS + k), None);
        built(&mut panel, cx, |st| st.zoom = Some(Span { span: 9000, end: None }))
    }).collect();
    say(name, "hour", &mut took, out);
}

pub fn bench(which: &str) -> String {
    let mut out = String::new();
    let shape = |name, form, lines, every, log, falls| Shape { name, form, lines, every, log, falls };
    let all = [
        shape("lines12", Form::Lines, 12, 24, false, false),
        shape("lines450", Form::Lines, 450, 24, false, false),
        shape("sparse450", Form::Lines, 450, 5000, false, false),
        shape("log12", Form::Lines, 12, 24, true, false),
        shape("falls12", Form::Lines, 12, 24, true, true),
        shape("log450", Form::Lines, 450, 24, true, false),
        shape("stack8", Form::Stacked, 8, 24, false, false),
        shape("stack450", Form::Stacked, 450, 24, false, false),
        shape("share8", Form::Share, 8, 24, false, false),
    ];
    for s in all.iter().filter(|s| s.name == which) {
        chart(s, &mut out);
    }
    match which {
        "lanes450" => lanes(which, 450, &mut out),
        "lanes20" => lanes(which, 20, &mut out),
        _ => {}
    }
    out
}
