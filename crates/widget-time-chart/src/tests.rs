use std::collections::HashMap;
use std::sync::Arc;

use game_model::calendar::{GameDate, engine_hour};
use proptest::prelude::*;
use scene_marks::record::kind;
use scene_marks::{Fades, Point, Rect, Role, Scene};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use widget_core::model::series::Block;
use widget_core::model::{Codec, Model, Paint, Reader, RowKey, Writer};
use widget_core::testing::MonoMeasure;
use widget_core::tooltip::TipValue;
use widget_core::value::{Bound, Reason};
use widget_core::{Art, Clock, Ctx, Family, Fixed, Format, Input, Intent, Mods, Nav, NumberFormat, Out, Picture, Pose, Value};

use crate::{ChartLayout, ChartState, ChartTarget, TimeChart, TimeChartBuilder, TimeChartDelta, TimeChartModel, Who, time_ticks};

const H1936: i32 = 60_759_360;

struct Kit {
    tokens: Tokens,
    styles: FamilyStyles,
    text: MonoMeasure,
}

impl Kit {
    fn new() -> Self {
        Kit { tokens: Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
    }

    fn cx(&self) -> Ctx<'_> {
        Ctx::new(&self.tokens, &self.styles, &self.text, 0)
    }
}

fn known(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn reason(r: &str) -> Reason {
    Reason::new(r).unwrap()
}

fn who(name: &str, slot: u8) -> Who {
    Who::named(name, Paint::Series(slot))
}

fn hour(year: i32, month: u8, day: u8) -> i32 {
    engine_hour(GameDate { year, month, day, hour: 1 }).unwrap()
}

struct Drawn {
    layout: ChartLayout,
    scene: Scene,
    picture: Picture<ChartTarget>,
    first: scene_marks::Patch,
    pose: Pose,
}

fn draw(kit: &Kit, m: &TimeChartModel, next: Option<&TimeChartModel>, state: &ChartState, w: f32, h: f32) -> Drawn {
    let cx = kit.cx();
    let layout = TimeChart::layout(m, next, state, Rect::new(0.0, 0.0, w, h), &cx);
    let mut out = Out::new();
    TimeChart::marks(m, &layout, state, &cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    let mut pose = Pose::new();
    pose.apply(&picture, &Clock::still(0.0), &kit.tokens, &mut scene);
    let first = scene.patch();
    Drawn { layout, scene, picture, first, pose }
}

fn power(head: i32) -> TimeChartModel {
    let start = H1936 + 12;
    let mut b = TimeChartBuilder::lines(start, head, "Political power", Format::Number(NumberFormat::new(1)));
    b.line("GER", who("German Reich", 0)).readings([(start, known(0)), (start + 100 * 24, known(-10)), (start + 500 * 24, known(220)), (head, known(22))]);
    b.build().unwrap()
}

fn y_ticks(l: &ChartLayout) -> Vec<f64> {
    l.y_ticks.iter().map(|(d, _)| d.to_f64()).collect()
}

#[test]
fn picks_four_or_five_value_ticks_at_default_size_and_names_the_start_year() {
    let kit = Kit::new();
    let m = power(hour(1941, 9, 15));
    let wide = draw(&kit, &m, None, &ChartState::default(), 958.0, 314.0);
    assert_eq!(y_ticks(&wide.layout), vec![0.0, 50.0, 100.0, 150.0, 200.0]);
    assert_eq!(wide.layout.time_ticks[0].0.label.as_deref(), Some("1936"));
    let small = draw(&kit, &m, None, &ChartState::default(), 476.0, 186.0);
    assert_eq!(y_ticks(&small.layout), vec![0.0, 100.0, 200.0]);
    assert!(small.layout.axis.lo < 0.0, "room below zero for a negative reading");
}

#[test]
fn a_whole_number_axis_keeps_whole_ticks_and_a_decimal_one_keeps_fractions() {
    let kit = Kit::new();
    let model = |top: i64, format: Format| {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + 200 * 24, "Nuclear arsenal", format);
        b.step();
        b.line("USA", who("United States", 0)).readings([(H1936, known(0)), (H1936 + 200 * 24, known(top))]);
        b.build().unwrap()
    };
    for (top, want) in [(2, vec![0.0, 1.0, 2.0]), (1, vec![0.0, 1.0]), (0, vec![0.0, 1.0]), (10, vec![0.0, 5.0, 10.0])] {
        assert_eq!(y_ticks(&draw(&kit, &model(top, Format::Integer), None, &ChartState::default(), 722.0, 378.0).layout), want, "top {top}");
    }
    let fractional = draw(&kit, &model(2, Format::Number(NumberFormat::new(2))), None, &ChartState::default(), 722.0, 378.0);
    assert!(y_ticks(&fractional.layout).iter().any(|t| t.fract() != 0.0));
}

fn percent(v: i64, min: Option<i64>, max: Option<i64>) -> TimeChartModel {
    let base = H1936;
    let mut b = TimeChartBuilder::lines(base, base + 50, "Fuel received", Format::Integer);
    b.full(Fixed::integer(100));
    if let Some(m) = min {
        b.min(Fixed::integer(i128::from(m)));
    }
    if let Some(m) = max {
        b.max(Fixed::integer(i128::from(m)));
    }
    b.line("army", who("Army", 0)).reading(base + 50, known(v));
    b.build().unwrap()
}

#[test]
fn a_percent_axis_grows_past_its_full_mark_and_never_clips_and_bounds_are_honoured() {
    let kit = Kit::new();
    let at = |m: &TimeChartModel| draw(&kit, m, None, &ChartState::default(), 600.0, 220.0).layout.axis;
    let a = at(&percent(60, None, None));
    assert_eq!((a.lo, a.hi), (0.0, 100.0));
    assert!(at(&percent(120, None, None)).hi >= 120.0);
    let bounded = at(&percent(60, Some(20), Some(80)));
    assert_eq!((bounded.lo, bounded.hi), (20.0, 80.0));
}

fn crowded() -> TimeChartModel {
    let h0 = H1936;
    let play = H1936 + 400 * 24;
    let mut b = TimeChartBuilder::lines(h0, play, "Political power", Format::Integer);
    b.line("GER", who("German Reich", 0).art(Art::new("flag:GER", "GER"))).readings([(h0, known(10)), (h0 + 100 * 24, known(-25)), (play, known(50))]);
    b.line("ENG", who("United Kingdom", 1)).readings([(h0, known(20)), (play, known(51))]);
    b.marker("m1", h0 + 50 * 24, "Early").art(Art::new("icon:1", "E"));
    b.marker("m2", h0 + 52 * 24, "Crowded").art(Art::new("icon:2", "C"));
    b.gap(h0 + 200 * 24, Some(h0 + 210 * 24), "Game not running");
    b.build().unwrap()
}

#[test]
fn crowded_markers_fall_back_to_ticks_gaps_band_and_close_end_labels_part() {
    let kit = Kit::new();
    let m = crowded();
    let d = draw(&kit, &m, None, &ChartState::default(), 800.0, 260.0);
    let l = &d.layout;
    assert!(l.axis.lo < 0.0 && l.axis.hi < 200.0);
    assert_eq!(l.markers.len(), 2);
    assert!(l.markers[0].icon.is_some() && l.markers[1].icon.is_none(), "the second marker is too close for an icon");
    assert_eq!(l.gaps.len(), 1);
    assert_eq!(l.labels.len(), 2);
    let ys = d.picture.stacks[0].place(0.0, d.pose.domain(crate::axis_key()).unwrap());
    assert!((ys[0] - ys[1]).abs() >= kit.styles.time_chart.end_label_height + kit.styles.time_chart.end_label_gap - 1e-3, "{ys:?}");
    assert_eq!(d.picture.wants.art.len(), 2, "missing flag and icon art ask for themselves");
}

#[test]
fn readings_are_unrepresentable_in_the_future_inside_a_gap_or_twice_an_hour() {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "V", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936 + 11, known(1));
    assert!(matches!(b.build(), Err(crate::BuildError::Series(widget_core::model::SeriesError::Future { .. }))));
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "V", Format::Integer);
    b.gap(H1936 + 2, Some(H1936 + 4), "Game not running");
    b.line("A", who("A", 0)).reading(H1936 + 3, known(1));
    assert!(matches!(b.build(), Err(crate::BuildError::ReadingInGap { .. })));
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "V", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936 + 3, known(1)).reading(H1936 + 3, known(2));
    assert!(matches!(b.build(), Err(crate::BuildError::TwoReadingsAtOneHour { .. })));
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "V", Format::Integer);
    b.line("A", who("A", 0));
    b.line("A", who("A", 1));
    assert!(matches!(b.build(), Err(crate::BuildError::DuplicateKey(_))));
}

#[test]
fn a_single_unread_hour_keeps_a_visible_hittable_band() {
    let kit = Kit::new();
    let end = H1936 + 24 * 365 * 3;
    let mut b = TimeChartBuilder::lines(H1936, end, "Factories", Format::Integer);
    b.gap(H1936 + 5000, Some(H1936 + 5000), "Game not running");
    b.line("A", who("A", 0)).readings([(H1936, known(5)), (H1936 + 5001, known(6))]);
    let d = draw(&kit, &b.build().unwrap(), None, &ChartState::default(), 600.0, 240.0);
    let g = &d.layout.gaps[0];
    assert!((g.x1 - g.x0) * d.layout.px_per_hour >= kit.styles.time_chart.min_gap_width - 1e-3);
}

fn gappy() -> TimeChartModel {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Manpower", Format::Integer);
    b.line("A", who("Arvenia", 0)).readings([
        (H1936, known(10)),
        (H1936 + 20, Value::partial(Fixed::integer(30), reason("2 days not recorded"), Bound::AtLeast)),
        (H1936 + 40, Value::NotRecorded(reason("Country unread"))),
        (H1936 + 60, known(50)),
    ]);
    b.line("B", who("Belmar", 1)).readings([(H1936, known(80)), (H1936 + 70, known(90))]);
    b.build().unwrap()
}

#[test]
fn hover_reads_exact_recorded_values_and_names_a_missing_reading_by_its_reason() {
    let kit = Kit::new();
    let m = gappy();
    let state = ChartState { hover: Some(H1936 + 30), ..ChartState::default() };
    let d = draw(&kit, &m, None, &state, 600.0, 240.0);
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 30)).unwrap();
    assert_eq!(tip.rows[0].value, TipValue::Partial { exact: "30".into(), reason: "2 days not recorded".into() });
    assert_eq!(tip.rows[1].value, TipValue::Exact("80".into()), "a held reading is the recorded one, never an interpolation towards 90");
    let gap = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 45)).unwrap();
    assert_eq!(gap.rows[0].value, TipValue::NotRecorded("Country unread".into()));
    let points = d.scene.semantics().into_iter().filter(|n| n.role == Role::Point).count();
    assert_eq!(points, 1);
}

#[test]
fn keyboard_steps_along_recorded_changes_and_announces_each_reading() {
    let kit = Kit::new();
    let m = gappy();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    let mut state = ChartState::default();
    let key = |nav| Input::Key { nav, mods: Mods::default(), time_ms: 0 };
    let mut seen = Vec::new();
    let (s, _) = TimeChart::reduce(&m, &d.layout, &state, &key(Nav::Down), &kit.cx());
    state = s;
    let (s, _) = TimeChart::reduce(&m, &d.layout, &state, &key(Nav::Home), &kit.cx());
    state = s;
    seen.push(state.cursor.unwrap());
    for _ in 0..4 {
        let (s, intents) = TimeChart::reduce(&m, &d.layout, &state, &key(Nav::Right), &kit.cx());
        let moved = s.cursor != state.cursor;
        state = s;
        seen.push(state.cursor.unwrap());
        assert_eq!(moved, intents.iter().any(|i| matches!(i, Intent::Announce(t) if t.starts_with("Arvenia"))), "{intents:?}");
    }
    assert_eq!(seen, vec![H1936, H1936 + 20, H1936 + 40, H1936 + 60, H1936 + 60]);
}

#[test]
fn a_zoomed_window_scales_from_its_own_span_and_wheel_and_drag_move_it() {
    let kit = Kit::new();
    let m = power(hour(1941, 9, 15));
    let zoom = (H1936 + 24 * 400, H1936 + 24 * 500);
    let state = ChartState { zoom: Some(zoom), ..ChartState::default() };
    let d = draw(&kit, &m, None, &state, 800.0, 300.0);
    assert_eq!(d.layout.window, ((zoom.0 - m.series.origin()) as f32, (zoom.1 - m.series.origin()) as f32));
    assert!(d.layout.axis.hi > 200.0, "the zoomed window holds the 220 reading");
    assert!(d.layout.labels.is_empty(), "end labels belong to the head, which is out of view");
    let plot = d.layout.plot;
    let mid = Point::new(plot.centre().x, plot.centre().y);
    let (wheeled, _) = TimeChart::reduce(&m, &d.layout, &state, &Input::Wheel { at: mid, delta: Point::new(0.0, -1.0) }, &kit.cx());
    let (a, z) = wheeled.zoom.unwrap();
    assert!(z - a < zoom.1 - zoom.0, "wheel up zooms in");
    let press = Input::Press { at: mid, over: Some(ChartTarget::Hour(0)), button: widget_core::Button::Primary };
    let (s, _) = TimeChart::reduce(&m, &d.layout, &state, &press, &kit.cx());
    let (s, _) = TimeChart::reduce(&m, &d.layout, &s, &Input::Move { at: Point::new(mid.x - 80.0, mid.y), over: None }, &kit.cx());
    assert!(s.zoom.unwrap().0 > zoom.0, "dragging left pans later in time");
    let (s, _) = TimeChart::reduce(&m, &d.layout, &s, &Input::Key { nav: Nav::Escape, mods: Mods::default(), time_ms: 0 }, &kit.cx());
    assert_eq!(s.zoom, None);
}

#[test]
fn clicking_a_marker_seeks_to_its_hour_and_a_legend_entry_focuses_its_series() {
    let kit = Kit::new();
    let m = crowded();
    let d = draw(&kit, &m, None, &ChartState::default(), 800.0, 260.0);
    let rel = |t| Input::Release { at: Point::new(0.0, 0.0), over: Some(t), button: widget_core::Button::Primary };
    let (_, intents) = TimeChart::reduce(&m, &d.layout, &ChartState::default(), &rel(ChartTarget::Marker(RowKey::from("m1"))), &kit.cx());
    assert_eq!(intents, vec![Intent::Seek { hour: H1936 + 50 * 24 }]);
    let (s, _) = TimeChart::reduce(&m, &d.layout, &ChartState::default(), &rel(ChartTarget::Legend(RowKey::from("ENG"))), &kit.cx());
    assert_eq!(s.focus, Some(RowKey::from("ENG")));
    let dimmed = draw(&kit, &m, None, &s, 800.0, 260.0);
    assert!(dimmed.layout.line(&RowKey::from("GER")).unwrap().opacity < 1.0);
}

#[test]
fn time_ticks_label_days_months_and_years_as_today() {
    let st = FamilyStyles::at(Scale::ONE).time_chart;
    let days = time_ticks(hour(1936, 3, 1), hour(1936, 3, 20), 600.0, &st);
    let labels: Vec<&str> = days.iter().filter_map(|t| t.label.as_deref()).collect();
    assert!(labels[0].ends_with("Mar 1936"), "{labels:?}");
    assert!(labels[1..].iter().all(|l| !l.contains("1936")), "{labels:?}");
    let months = time_ticks(hour(1936, 3, 1), hour(1937, 2, 1), 600.0, &st);
    let labels: Vec<&str> = months.iter().filter_map(|t| t.label.as_deref()).collect();
    assert_eq!(labels, vec!["Apr 1936", "Jul", "Oct", "1937"]);
    let years = time_ticks(H1936, hour(1946, 1, 1), 600.0, &st);
    assert_eq!(years.first().and_then(|t| t.label.as_deref()), Some("1936"));
    assert!(years.iter().all(|t| t.major));
}

fn wave(e: usize, h: i32) -> i64 {
    let x = f64::from(h - H1936);
    let s = e as f64 * 1.37;
    (1000.0 * (1.0 + 0.3 * (x * 0.0011 + s).sin() + 0.1 * (x * 0.013 + s * 2.1).sin())).round() as i64
}

fn chart(n: usize, start: i32, end: i32, every: i32, trailing: Option<u32>) -> TimeChartModel {
    let mut b = TimeChartBuilder::lines(start, end, "Divisions", Format::Integer);
    if let Some(d) = trailing {
        b.trailing_days(d);
    }
    for e in 0..n {
        let mut line = b.line(&format!("C{e:02}"), who(&format!("Country {e}"), (e % 20) as u8));
        let mut h = start;
        while h <= end {
            line = line.reading(h, known(wave(e, h)));
            h += every;
        }
    }
    b.build().unwrap()
}

fn step_to(m: &TimeChartModel, to: i32, every: i32) -> TimeChartDelta {
    let mut st = m.step(to).unwrap();
    let n = m.series.lines().len();
    let mut h = m.hour() + 1;
    while h <= to {
        if (h - m.series.origin()) % every == 0 {
            for e in 0..n {
                st.reading_at(&format!("C{e:02}"), h, &known(wave(e, h)));
            }
        }
        h += 1;
    }
    st.finish().unwrap()
}

#[test]
fn the_delta_from_one_hour_to_the_next_rebuilds_the_next_model_and_stays_small() {
    let a = chart(20, H1936, H1936 + 24 * 300, 1, None);
    let d = step_to(&a, a.hour() + 1, 1);
    let bytes = d.to_bytes();
    let mut b = a.clone();
    b.apply(&TimeChartDelta::from_bytes(&bytes).unwrap()).unwrap();
    assert_eq!(b, chart(20, H1936, H1936 + 24 * 300 + 1, 1, None));
    assert!(bytes.len() < 400, "an hour of 20 series is {} bytes", bytes.len());
    assert_eq!(TimeChartModel::from_bytes(&b.to_bytes()).unwrap(), b);
    let mut store: HashMap<u64, Arc<Block>> = HashMap::new();
    let mut w = Writer::default();
    b.encode_keyframe(&mut w, &mut |blk| {
        store.insert(blk.id(), blk.clone());
    });
    let back = TimeChartModel::decode_keyframe(&mut Reader::new(&w.bytes), &|id| store.get(&id).cloned()).unwrap();
    assert_eq!(back, b);
    assert_eq!(a.diff(&b).series.appended.len(), 20);
}

fn presented(scene: &mut Scene, p: &mut scene_marks::Presented) {
    p.apply(&scene.patch());
}

fn run(kit: &Kit, models: &[TimeChartModel], w: f32, h: f32, mut each: impl FnMut(usize, &scene_marks::Patch, &ChartLayout)) -> Scene {
    let cx = kit.cx();
    let mut scene = Scene::new();
    let mut pose = Pose::new();
    let state = ChartState::default();
    let body = Rect::new(0.0, 0.0, w, h);
    for (i, m) in models.iter().enumerate() {
        let layout = TimeChart::layout(m, models.get(i + 1), &state, body, &cx);
        let mut out = Out::new().holding(scene.held());
        TimeChart::marks(m, &layout, &state, &cx, &mut out);
        let (build, picture) = out.finish();
        scene.reconcile(build, Fades::NONE);
        let clock = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0 / 60.0, playing: true, reduced: false, reset: false };
        pose.apply(&picture, &clock, &kit.tokens, &mut scene);
        let patch = scene.patch();
        each(i, &patch, &layout);
    }
    scene
}

#[test]
fn a_top_speed_step_patches_new_history_and_slots_only() {
    let kit = Kit::new();
    let mut models = vec![chart(20, H1936, H1936 + 24 * 365 * 4, 24, None)];
    for _ in 0..40 {
        let last = models.last().unwrap();
        let mut next = last.clone();
        next.apply(&step_to(last, last.hour() + 24, 24)).unwrap();
        models.push(next);
    }
    let mut max = 0usize;
    let mut records = 0usize;
    run(&kit, &models, 600.0, 320.0, |i, p, _| {
        if i > 1 {
            max = max.max(p.bytes());
            records = records.max(p.records.len());
        }
    });
    assert!(max <= 24 * 1024, "a top-speed step patched {max} bytes");
    assert!(records <= 20 * 20, "a top-speed step rewrote {records} records for 20 series");
}

#[test]
fn a_domain_change_alone_is_slot_writes() {
    let kit = Kit::new();
    let m = chart(5, H1936, H1936 + 24 * 400, 24, Some(60));
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 300.0);
    let mut scene = d.scene;
    let mut picture = d.picture;
    picture.domains[0].target.1 *= 3.0;
    let mut pose = d.pose;
    let clock = Clock { dt: 0.05, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false };
    pose.apply(&picture, &clock, &kit.tokens, &mut scene);
    let p = scene.patch();
    assert!(p.records.is_empty() && !p.slots.is_empty(), "{} records, {} slots", p.records.len(), p.slots.len());
}

#[derive(Clone, Debug)]
enum G {
    V(i64),
    Partial(i64),
    Missing,
    Na,
}

fn arb_g() -> impl Strategy<Value = G> {
    prop_oneof![6 => (-500i64..5000).prop_map(G::V), 1 => (0i64..400).prop_map(G::Partial), 1 => Just(G::Missing), 1 => Just(G::Na)]
}

impl G {
    fn value(&self) -> Value {
        match self {
            G::V(v) => known(*v),
            G::Partial(v) => Value::partial(Fixed::integer(i128::from(*v)), reason("unread days"), Bound::Partial),
            G::Missing => Value::NotRecorded(reason("Game not running")),
            G::Na => Value::NotApplicable(reason("No navy")),
        }
    }
}

fn arb_chart() -> impl Strategy<Value = (TimeChartModel, Vec<Vec<(i32, G)>>)> {
    (1i32..20_000, prop::collection::vec(prop::collection::vec((1i32..400, arb_g()), 0..40), 1..5), 0u8..3, any::<bool>(), prop::option::of(1u32..400)).prop_map(|(span, lines, form, step, days)| {
        let end = H1936 + span;
        let mut b = match form {
            0 => TimeChartBuilder::lines(H1936, end, "Value", Format::Integer),
            1 => TimeChartBuilder::stacked(H1936, end, "Value", Format::Integer),
            _ => TimeChartBuilder::share(H1936, end, "Value", Format::Integer),
        };
        if step {
            b.step();
        }
        if let Some(d) = days {
            b.trailing_days(d);
        }
        let mut kept = Vec::new();
        for (i, steps) in lines.into_iter().enumerate() {
            let mut h = H1936;
            let mut pts = Vec::new();
            for (k, (d, g)) in steps.into_iter().enumerate() {
                h = if k == 0 { H1936 + d - 1 } else { h + d };
                if h > end {
                    break;
                }
                pts.push((h, g));
            }
            b.line(&format!("L{i}"), who(&format!("Line {i}"), i as u8)).readings(pts.iter().map(|(h, g)| (*h, g.value())));
            kept.push(pts);
        }
        (b.build().unwrap(), kept)
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn any_chart_at_any_size_draws_the_same_bytes_twice((m, _) in arb_chart(), w in 1.0f32..1800.0, h in 1.0f32..900.0, hover in prop::option::of(0i32..20_000)) {
        let kit = Kit::new();
        let state = ChartState { hover: hover.map(|x| H1936 + x), pointer_y: Some(h * 0.5), ..ChartState::default() };
        let a = draw(&kit, &m, None, &state, w, h);
        let b = draw(&kit, &m, None, &state, w, h);
        prop_assert_eq!(&a.first, &b.first);
    }

    #[test]
    fn no_line_is_drawn_across_a_missing_hour((m, lines) in arb_chart(), w in 200.0f32..1800.0) {
        let kit = Kit::new();
        prop_assume!(m.spec().form == crate::Form::Lines && lines.len() == 1);
        let d = draw(&kit, &m, None, &ChartState::default(), w, 400.0);
        let mut p = scene_marks::Presented::default();
        p.apply(&d.first);
        let line = &m.series.lines()[0].history;
        let s = d.layout.shift;
        for (r, slot) in p.draw_list() {
            if r.kind != kind::CAPSULE || slot.scale[0] == 1.0 || slot.scale[1] == 1.0 {
                continue;
            }
            let (a, b) = (r.a[0].min(r.a[2]), r.a[0].max(r.a[2]));
            if b - a <= 0.0 {
                continue;
            }
            let (ba, bb) = ((a.max(0.0) as u64) >> s, (b.max(0.0) as u64) >> s);
            for bucket in ba..=bb {
                let sum = line.bucket(s, bucket);
                prop_assert!(sum.has_value(), "a segment from {} to {} crosses bucket {} with no value", a, b, bucket);
            }
            if s == 0 {
                for h in (a.ceil() as u64)..=(b.floor() as u64) {
                    prop_assert!(line.bucket(0, h).has_value(), "a segment from {} to {} crosses unread hour {}", a, b, h);
                }
            }
        }
    }

    #[test]
    fn the_domain_holds_every_drawn_value((m, _) in arb_chart(), w in 120.0f32..1600.0, h in 120.0f32..900.0) {
        let kit = Kit::new();
        let d = draw(&kit, &m, None, &ChartState::default(), w, h);
        let mut p = scene_marks::Presented::default();
        p.apply(&d.first);
        let plot = d.layout.plot;
        let eps = 0.5;
        for (r, slot) in p.draw_list() {
            if !matches!(r.kind, kind::CAPSULE | kind::RECT) || slot.scale[0] == 1.0 || slot.scale[1] == 1.0 {
                continue;
            }
            for (x, y) in [(r.a[0], r.a[1]), (r.a[2], r.a[3])] {
                let px = x * slot.scale[0] + slot.translate[0];
                let py = y * slot.scale[1] + slot.translate[1];
                if px >= plot.x0 && px <= plot.x1 {
                    prop_assert!(py >= plot.y0 - eps && py <= plot.y1 + eps, "value {} drew at {} outside {:?}", y, py, plot);
                }
            }
        }
    }

    #[test]
    fn a_kept_history_presents_what_a_fresh_build_would((m, _) in arb_chart(), w in 200.0f32..1200.0, more in 1i32..300) {
        let kit = Kit::new();
        let mut later = m.clone();
        let st = m.step(m.hour() + more).unwrap();
        later.apply(&st.finish().unwrap()).unwrap();
        let mut kept = scene_marks::Presented::default();
        let mut scene = run(&kit, &[m.clone(), later.clone()], w, 300.0, |_, _, _| {});
        presented(&mut scene, &mut kept);
        let cx = kit.cx();
        let state = ChartState::default();
        let body = Rect::new(0.0, 0.0, w, 300.0);
        let l = TimeChart::layout(&later, None, &state, body, &cx);
        let mut out = Out::new();
        TimeChart::marks(&later, &l, &state, &cx, &mut out);
        let (build, picture) = out.finish();
        let mut fresh = Scene::new();
        fresh.reconcile(build, Fades::NONE);
        Pose::new().apply(&picture, &Clock::still(0.0), &kit.tokens, &mut fresh);
        let mut pf = scene_marks::Presented::default();
        presented(&mut fresh, &mut pf);
        let key = |v: Vec<(scene_marks::record::Record, scene_marks::record::SlotRecord)>| {
            let mut v: Vec<_> = v.into_iter().map(|(r, _)| (r.kind, r.a.map(f32::to_bits), r.color)).collect();
            v.sort_unstable();
            v
        };
        prop_assert_eq!(key(scene.draw_list()), key(fresh.draw_list()));
    }
}
