use widget_core::Resolve;
use std::sync::Arc;

use proptest::prelude::*;
use scene_marks::{Color, Fades, Patch, Point, Rect, Role, Scene};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use widget_core::model::{Cell, Codec, CodecError, DeltaError, Model, Paint, RowKey, Valid};
use widget_core::testing::{Expected, KeptKit, MonoMeasure, Names, Poke, Refused, Step, expected_facts_hold, kept_matches_full};
use widget_core::tooltip::{TipRow, TipValue};
use widget_core::value::{Bound, Reason, Text};
use widget_core::{Art, ArtAtlas, Body, Clock, Ctx, Family, FrameContent, Intent, Nav, Out, Panel, Picture, Pose, Shown, Target, TextValue};

use crate::layout::{Mark, TimelineLayout, TimelineState, TimelineTarget};
use crate::model::{R, Since, TimelineBuilder, TimelineDelta, TimelineModel, Until, col, run_key};
use crate::{Timeline, Zoom};

const FIRST: i32 = 60_759_360;
const DAY: i32 = 24;
const YEAR: i32 = 24 * 365;

struct Kit {
    tokens: Tokens,
    styles: FamilyStyles,
    text: MonoMeasure,
}

impl Kit {
    fn new() -> Self {
        widget_frame::install();
        Kit { tokens: Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
    }

    fn cx(&self) -> Ctx<'_> {
        Ctx::new(&self.tokens, &self.styles, &self.text, 0)
    }
}

fn reason(r: &str) -> Reason {
    Reason::new(r).unwrap()
}

fn text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).unwrap())
}

fn v(m: TimelineModel) -> Valid<TimelineModel> {
    Valid::new(m).unwrap()
}

struct Drawn {
    layout: TimelineLayout,
    scene: Scene,
    picture: Picture<TimelineTarget>,
    patch: Patch,
}

fn draw_with(kit: &Kit, cx: &Ctx<'_>, m: &TimelineModel, next: Option<&TimelineModel>, state: &TimelineState, body: Rect) -> Drawn {
    let layout = Timeline::layout(m, next, state, body, cx);
    let mut out = Out::new();
    Timeline::marks(m, &layout, state, cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    Pose::new().apply(&picture, &Clock::still(0.0), &kit.tokens, &mut scene);
    let patch = scene.patch();
    Drawn { layout, scene, picture, patch }
}

fn draw(kit: &Kit, m: &TimelineModel, w: f32, h: f32) -> Drawn {
    draw_with(kit, &kit.cx(), m, None, &TimelineState::default(), Rect::new(0.0, 0.0, w, h))
}

fn reading(l: &TimelineLayout, subject: &str) -> Vec<(String, Shown)> {
    let mut d: Vec<(String, Shown)> = l.drawn().into_iter().filter(|d| &*d.subject == subject).map(|d| (d.fact, d.shown)).collect();
    d.sort();
    d
}

fn shown_as(l: &TimelineLayout, subject: &str, fact: &str) -> Option<Shown> {
    reading(l, subject).into_iter().find(|(f, _)| f == fact).map(|(_, s)| s)
}

fn wars(hour: i32) -> TimelineModel {
    let mut b = TimelineBuilder::new(hour, FIRST);
    b.lane("winter", text("Winter War")).flag(Art::new("flag:0", "ARV")).sub(text("Arvenia against Belmont"));
    b.lane("summer", text("Summer War")).flag(Art::new("flag:1", "BEL"));
    b.run("winter", "w", FIRST + 100 * DAY, Some(FIRST + 200 * DAY)).label(text("Winter War")).paint(Paint::Series(0));
    b.run("summer", "s", FIRST + 300 * DAY, None).label(text("Summer War")).paint(Paint::Series(1));
    b.build().unwrap().into_model()
}

#[test]
fn a_wide_frame_gives_long_lane_labels_and_outcomes_the_room_they_need_while_a_tile_keeps_its_plot() {
    let kit = Kit::new();
    let cx = kit.cx();
    let st = &kit.styles.timeline;
    let sub = "Invader 0% · Cavalry Leader 0% · Urban Assault Specialist 19% · Skilled Staffer 53%";
    let outcome = "241 fought · 99 won · 142 lost";
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    b.lane("career", text("Training")).sub(text(sub)).outcome(text(outcome));
    b.lane("command", text("Command"));
    b.run("command", "c", FIRST + 100 * DAY, None).label(text("Army 1")).paint(Paint::Series(0));
    let m = b.build().unwrap().into_model();
    let wide = draw(&kit, &m, 1600.0, 600.0).layout.geo;
    let sub_w = cx.text.width(sub, &cx.ty(st.sub_font));
    let outcome_w = cx.text.width(outcome, &cx.ty(st.outcome_font));
    assert!(wide.label.1 - wide.label.0 >= sub_w, "a wide frame shows the lane's whole line: {:?} for {sub_w}", wide.label);
    assert!(wide.outcome.is_some_and(|o| o.1 - o.0 >= outcome_w), "and its whole outcome: {:?} for {outcome_w}", wide.outcome);
    assert!(wide.plot.1 - wide.plot.0 >= kit.styles.frame.time_plot_least, "while the plot keeps its least: {:?}", wide.plot);
    let tile = draw(&kit, &m, 540.0, 300.0).layout.geo;
    assert!(tile.plot.1 - tile.plot.0 >= kit.styles.frame.named_time_plot_least - 1.0, "in a tile the long second line gives way to its title's width, so the plot keeps room to read: {:?} {:?}", tile.label, tile.plot);
}

#[test]
fn ended_runs_end_in_a_cap_points_take_their_colour_and_spread_apart() {
    let kit = Kit::new();
    let st = &kit.styles.timeline;
    let flag = |tag: &str| Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
    let mut b = TimelineBuilder::new(FIRST + 2 * YEAR, FIRST);
    b.lane("cmd", text("Command"));
    b.run("cmd", "a", FIRST, Some(FIRST + YEAR)).label(text("First Army")).paint(Paint::Series(0)).since(Since::HeldBefore);
    b.run("cmd", "b", FIRST + YEAR + 1, None).label(text("Second Army")).paint(Paint::Series(0));
    b.lane("traits", text("Traits"));
    b.event("traits", "x", FIRST + 300 * DAY).label(text("Invader")).paint(Paint::Series(1));
    b.event("traits", "y", FIRST + 300 * DAY).label(text("Trickster")).paint(Paint::Series(1));
    b.lane("war", text("Civil war in Arvenia")).flag(flag("ARV")).pair(text("Arvenia"), Some(flag("ARW"))).sub(text("Won by Arvenia"));
    b.run("war", "r", FIRST + 10 * DAY, Some(FIRST + 100 * DAY));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 1200.0, 300.0);
    let l = &d.layout;
    let cmd = l.placed(&RowKey::from("cmd")).unwrap();
    let rects: Vec<(Rect, Color)> = cmd.runs.iter().chain(&cmd.live).filter_map(|mk| if let Mark::Rect { rect, ink, .. } = mk { Some((l.to_panel(cmd, rect.from, true), *ink)) } else { None }).collect();
    let end = l.x(FIRST + YEAR + 1);
    let colour = Paint::Series(0).resolve(&kit.tokens);
    assert!(rects.iter().any(|(r, ink)| (r.x1 - end).abs() < 0.5 && r.width() > 0.0 && ink.a() == colour.a()), "the ended run closes with a cap in its full colour: {rects:?}");
    let traits = l.placed(&RowKey::from("traits")).unwrap();
    let diamonds: Vec<(f32, Color)> = traits.points.iter().flat_map(|p| p.marks.iter().filter_map(move |mk| if let Mark::Diamond { centre, fill, .. } = mk { Some((p.at, centre.x, *fill)) } else { None })).map(|(at, dx, fill)| (l.to_panel(traits, Rect::new(at, 0.0, at, 0.0), true).x0 + dx, fill)).collect();
    assert_eq!(diamonds.len(), 2);
    assert!(diamonds.iter().all(|(_, fill)| *fill == Paint::Series(1).resolve(&kit.tokens)), "a keyed event is drawn in its key's colour: {diamonds:?}");
    assert!((diamonds[1].0 - diamonds[0].0).abs() >= st.event_size * std::f32::consts::SQRT_2, "two events of one hour sit side by side, not over each other: {diamonds:?}");
    let mut b = TimelineBuilder::new(FIRST + 2 * YEAR, FIRST);
    b.lane("cmd", text("Command"));
    b.run("cmd", "a", FIRST, None).label(text("First Army")).paint(Paint::Series(0));
    b.lane("traits", text("Traits"));
    for (k, day) in [300, 306, 312, 318, 0, 0, 0, 20].into_iter().enumerate() {
        b.event("traits", &format!("t{k}"), FIRST + day * DAY).label(text(&format!("Trait {k}"))).paint(Paint::Series(1));
    }
    let close = b.build().unwrap().into_model();
    let spread = draw(&kit, &close, 1200.0, 300.0);
    let lane = spread.layout.placed(&RowKey::from("traits")).unwrap();
    let mut xs: Vec<f32> = lane.points.iter().flat_map(|p| p.marks.iter().filter_map(move |mk| if let Mark::Diamond { centre, .. } = mk { Some((p.at, centre.x)) } else { None })).map(|(at, dx)| spread.layout.to_panel(lane, Rect::new(at, 0.0, at, 0.0), true).x0 + dx).collect();
    xs.sort_by(f32::total_cmp);
    assert_eq!(xs.len(), 8);
    assert!(xs.windows(2).all(|w| w[1] - w[0] >= st.event_size * std::f32::consts::SQRT_2 - 0.01), "events a few days apart in a chain all sit side by side, none over its neighbour, however the chain groups, and a cluster held inside the plot's edge never pushes into the next: {xs:?}");
    let plot = spread.layout.geo.plot;
    assert!(xs.iter().all(|&x| x - st.event_size * std::f32::consts::FRAC_1_SQRT_2 >= plot.0 - 0.5), "a cluster at the window's start stays inside the plot: {xs:?} from {}", plot.0);
    let mut b = TimelineBuilder::new(FIRST + 2 * YEAR, FIRST);
    b.lane("cmd", text("Command"));
    b.run("cmd", "a", FIRST, None).label(text("First Army")).paint(Paint::Series(0));
    b.lane("caps", text("Capitulations"));
    for k in 0..9 {
        b.event("caps", &format!("c{k}"), FIRST + 360 * DAY).label(text(&format!("Capitulation {k}"))).paint(Paint::Series(1));
    }
    let dense = b.build().unwrap().into_model();
    let half = st.event_size * std::f32::consts::FRAC_1_SQRT_2;
    let (least, full) = (9.0 * (half + half), 8.0 * (half + half + st.mark_stroke) + half + half);
    let narrow = (150..900).step_by(2).map(|w| draw(&kit, &dense, w as f32, 300.0)).find(|d| (least..full).contains(&(d.layout.geo.plot.1 - d.layout.geo.plot.0))).expect("some width gives a plot that holds the diamonds only with a narrower gap");
    let lane = narrow.layout.placed(&RowKey::from("caps")).unwrap();
    let mut xs: Vec<f32> = lane.points.iter().flat_map(|p| p.marks.iter().filter_map(move |mk| if let Mark::Diamond { centre, .. } = mk { Some((p.at, centre.x)) } else { None })).map(|(at, dx)| narrow.layout.to_panel(lane, Rect::new(at, 0.0, at, 0.0), true).x0 + dx).collect();
    xs.sort_by(f32::total_cmp);
    let plot = narrow.layout.geo.plot;
    let inside: Vec<f32> = xs.iter().copied().filter(|&x| x - half >= plot.0 - 0.5 && x + half <= plot.1 + 0.5).collect();
    assert!(inside.len() >= 9, "in a narrow plot that holds every diamond, the gap between them shrinks so none is pushed past its edge: {xs:?} in {plot:?}");
    let mut b = TimelineBuilder::new(FIRST + 2 * YEAR, FIRST);
    b.lane("cmd", text("Command"));
    b.run("cmd", "a", FIRST, None).label(text("First Army")).paint(Paint::Series(0));
    b.lane("caps", text("Capitulations"));
    for k in 0..7 {
        b.event("caps", &format!("e{k}"), FIRST + (15 + 15 * k) * DAY).label(text(&format!("Capitulation {k}"))).paint(Paint::Series(1));
    }
    for (key, day) in [("past", 290), ("later", 292)] {
        b.event("caps", key, FIRST + day * DAY).label(text(key)).paint(Paint::Series(1));
    }
    let edge = b.build().unwrap().into_model();
    let state = TimelineState { zoom: Some(Zoom { span: 288 * DAY, end: Some(FIRST + 288 * DAY) }), ..TimelineState::default() };
    let (least, full) = (7.0 * (half + half), 6.0 * (half + half + st.mark_stroke) + half + half);
    let at_edge = (150..900).step_by(2).map(|w| draw_with(&kit, &kit.cx(), &edge, None, &state, Rect::new(0.0, 0.0, w as f32, 300.0))).find(|d| (least..full).contains(&(d.layout.geo.plot.1 - d.layout.geo.plot.0))).expect("some width squeezes the seven visible diamonds");
    let lane = at_edge.layout.placed(&RowKey::from("caps")).unwrap();
    let mut xs: Vec<f32> = lane.points.iter().flat_map(|p| p.marks.iter().filter_map(move |mk| if let Mark::Diamond { centre, .. } = mk { Some((p.at, centre.x)) } else { None })).map(|(at, dx)| at_edge.layout.to_panel(lane, Rect::new(at, 0.0, at, 0.0), true).x0 + dx).collect();
    xs.sort_by(f32::total_cmp);
    assert!(xs.len() > 7, "the events just past the window's edge are laid out too: {xs:?}");
    assert!(xs.windows(2).all(|w| w[1] - w[0] >= half + half - 0.01), "a diamond just past the window's edge keeps a full diamond clear of the squeezed group beside it: {xs:?} in {:?}", at_edge.layout.geo.plot);
    let war = l.placed(&RowKey::from("war")).unwrap();
    let flags: Vec<Rect> = war.head.iter().filter_map(|mk| if let Mark::Art { rect, .. } = mk { Some(*rect) } else { None }).collect();
    assert_eq!(flags.len(), 2);
    assert!(flags[1].centre().y < flags[0].centre().y, "the second flag sits on the title line, above the second line, while the first centres on the row: {flags:?}");
}

#[test]
fn the_builder_refuses_what_it_cannot_draw_by_name() {
    let mut b = TimelineBuilder::new(FIRST + 10, FIRST);
    b.lane("a", text("A"));
    b.lane("a", text("B"));
    assert_eq!(b.build().unwrap_err().row, Some(RowKey::from("a")));
    let mut b = TimelineBuilder::new(FIRST + 10, FIRST);
    b.lane("a", text("A"));
    b.run("a", "r", FIRST + 20, None);
    let r = b.build().unwrap_err();
    assert_eq!((r.row, r.column.as_deref()), (Some(run_key("a", "r")), Some(col::START)), "a run after the displayed hour is refused");
    let mut b = TimelineBuilder::new(FIRST + 10, FIRST);
    b.heading("h", text("Heading"));
    b.run("h", "r", FIRST, None);
    assert!(b.build().unwrap_err().rule.contains("heading"));
}

fn rebuilt(m: &TimelineModel, edit: impl FnOnce(&mut TimelineModel)) -> TimelineModel {
    let mut m = m.clone();
    edit(&mut m);
    m
}

fn set_run(m: &mut TimelineModel, key: &RowKey, r: R, cell: Cell) {
    let rows: Vec<_> = m.runs.rows().cloned().collect();
    let mut log = widget_core::model::Log::new(m.runs.columns().to_vec());
    for mut row in rows {
        if &row.key == key {
            row.cells[r.at()] = cell.clone();
        }
        log.append(row.key, row.cells).unwrap();
    }
    m.runs = log;
}

fn refused_models() -> Vec<(&'static str, TimelineModel, Option<&'static str>, Option<&'static str>, &'static str)> {
    let base = wars(FIRST + 400 * DAY);
    let w = run_key("winter", "w");
    let s = run_key("summer", "s");
    vec![
        ("a run that ends after the displayed hour", rebuilt(&base, |m| set_run(m, &w, R::End, Cell::Int(i64::from(FIRST + 500 * DAY)))), Some("winter\u{1f}w"), Some(col::END), "ends after the displayed hour"),
        ("a run that ends before it starts", rebuilt(&base, |m| set_run(m, &w, R::End, Cell::Int(i64::from(FIRST)))), Some("winter\u{1f}w"), Some(col::END), "ends before it starts"),
        ("an ongoing run with an unseen end", rebuilt(&base, |m| set_run(m, &s, R::Until, Cell::Int(1))), Some("summer\u{1f}s"), Some(col::UNTIL), "cannot be unseen"),
        ("a colour role as a run's paint", rebuilt(&base, |m| set_run(m, &s, R::Paint, Cell::Paint(Paint::Role(scene_style::ColourRole::Accent)))), Some("summer\u{1f}s"), Some(col::PAINT), "colour role"),
        ("a run on a lane the timeline does not hold", rebuilt(&base, |m| set_run(m, &s, R::Lane, Cell::Key(RowKey::from("autumn")))), Some("summer\u{1f}s"), Some(col::LANE), "does not hold"),
        ("a recording gap after the displayed hour", rebuilt(&base, |m| m.spec.0.gaps.push(crate::Gap { first: FIRST + 450 * DAY, last: None, kind: crate::Darkness::Gap, reason: reason("Not read") })), None, Some(col::GAPS), "after the displayed hour"),
        ("runs out of start order", rebuilt(&base, |m| set_run(m, &s, R::Start, Cell::Int(i64::from(FIRST + 10 * DAY)))), Some("summer\u{1f}s"), Some(col::START), "start order"),
        ("a run starting before the recording", rebuilt(&base, |m| set_run(m, &w, R::Start, Cell::Int(i64::from(FIRST - 1)))), Some("winter\u{1f}w"), Some(col::START), "before the recording"),
        ("a lane whose name is a picture", rebuilt(&base, |m| m.lanes.set(0, crate::L::Name.at(), Cell::Art(Art::new("x", "x")))), Some("winter"), Some(col::NAME), "wrong kind"),
        ("a lane key holding the run-key separator", rebuilt(&base, |m| {
            let cells = m.lanes.rows()[1].cells.clone();
            m.lanes.push(RowKey::from("autumn\u{1f}x"), cells).unwrap();
        }), Some("autumn\u{1f}x"), None, "separator"),
    ]
}

fn refused() -> Vec<Refused<TimelineModel>> {
    let from = v(wars(FIRST + 400 * DAY));
    let mut all = Vec::new();
    for (_, m, row, column, rule) in refused_models() {
        all.push(Refused::Bytes { bytes: m.to_bytes(), names: Names { row, column, rule } });
        all.push(Refused::Delta { from: from.clone(), delta: from.diff(&m), names: Names { row, column, rule } });
    }
    let mut hand = TimelineDelta::default();
    hand.runs.cells.push((run_key("winter", "w"), u32::try_from(R::Start.at()).unwrap(), Cell::Int(i64::from(FIRST + 101 * DAY))));
    all.push(Refused::Delta { from, delta: hand, names: Names { row: Some("winter\u{1f}w"), column: Some(col::START), rule: "fixed once recorded" } });
    all
}

#[test]
fn every_rule_refuses_its_bytes_and_its_delta_by_name_and_leaves_the_model_unchanged() {
    for (what, m, row, column, rule) in refused_models() {
        let r = m.check().expect_err(what);
        assert_eq!((r.row.as_ref().map(RowKey::as_str), r.column.as_deref()), (row, column), "{what}: {r}");
        assert!(r.rule.contains(rule), "{what}: {r}");
        assert!(matches!(Valid::<TimelineModel>::read(&m.to_bytes()), Err(CodecError::Refused(_))), "{what}: decoding refuses it");
        let start = v(wars(FIRST + 400 * DAY));
        let mut held = start.clone();
        match held.apply(&start.diff(&m)) {
            Err(DeltaError::Refused(r)) => assert!(r.rule.contains(rule), "{what}: refused as {r}"),
            other => panic!("{what}: the delta is not refused by name: {other:?}"),
        }
        assert_eq!(held, start, "{what}: a refused delta changes nothing");
    }
}

#[test]
fn an_open_run_ends_at_the_displayed_hour_and_nothing_after_the_playhead_is_drawn() {
    let kit = Kit::new();
    let opening = |hour| {
        let mut b = TimelineBuilder::new(hour, FIRST);
        b.lane("member", text("Member"));
        b.run("member", "alliance", FIRST, None);
        b.lane("idle", text("Slot 1")).blank(text("Idle"));
        b.build().unwrap().into_model()
    };
    let start = opening(FIRST);
    let later = opening(FIRST + 1);
    let paused = draw(&kit, &start, 340.0, 200.0);
    let playing = draw_with(&kit, &kit.cx(), &start, Some(&later), &TimelineState::default(), paused.layout.body);
    let running = draw(&kit, &later, 340.0, 200.0);
    let l = &paused.layout;
    assert_eq!(l.window, playing.layout.window);
    assert_eq!(l.window, running.layout.window, "pressing play leaves the opening day at the same scale");
    let right = |d: &Drawn| d.layout.hit_rects().into_iter().find(|(t, _)| matches!(t, TimelineTarget::Run(..))).unwrap().1.x1;
    assert!(right(&paused) < right(&running) && right(&running) < l.geo.plot.1, "an opening membership grows from its first hour");
    let idle = l.lane_rect(&l.lines[1]);
    let future = Point::new(l.x(FIRST + 5), idle.centre().y);
    assert!(!matches!(paused.scene.hit(future).and_then(|k| paused.picture.target(k)), Some(Target::Body(TimelineTarget::Blank(..)))), "empty space beyond the playhead cannot report an idle slot");

    let h = FIRST + 400 * DAY;
    let m = wars(h);
    let d = draw(&kit, &m, 640.0, 200.0);
    assert_eq!(d.layout.window.end, h + 1, "the campaign window ends at the end of the displayed hour");
    let live = &d.layout.placed(&RowKey::from("summer")).unwrap().live;
    let bar = live.iter().find_map(|mk| if let Mark::Rect { rect, .. } = mk { Some(*rect) } else { None }).unwrap();
    assert_eq!(bar.from.x1, (h + 1 - d.layout.origin) as f32, "the ongoing run reaches the playhead and no further");
    let p = d.layout.placed(&RowKey::from("summer")).unwrap();
    assert!(p.edge_at.is_some() && !p.edges.is_empty(), "an ongoing run has its leading edge at the playhead");
    let later = wars(h + 50 * DAY);
    let d = draw_with(&kit, &kit.cx(), &m, Some(&later), &TimelineState::default(), Rect::new(0.0, 0.0, 640.0, 200.0));
    let live = &d.layout.placed(&RowKey::from("summer")).unwrap().live;
    let bar = live.iter().find_map(|mk| if let Mark::Rect { rect, .. } = mk { Some(*rect) } else { None }).unwrap();
    assert_eq!((bar.from.x1, bar.to.x1), ((h + 1 - d.layout.origin) as f32, (h + 50 * DAY + 1 - d.layout.origin) as f32), "between readings it grows to the next reading's playhead");
    let mut other = later;
    other.spec.0.height = crate::Height::Compact;
    let d = draw_with(&kit, &kit.cx(), &m, Some(&other), &TimelineState::default(), Rect::new(0.0, 0.0, 640.0, 200.0));
    assert!(d.layout.next_window.is_none(), "a next reading of another form is not tweened toward");
    let back = wars(h - 10 * DAY);
    let d = draw_with(&kit, &kit.cx(), &m, Some(&back), &TimelineState::default(), Rect::new(0.0, 0.0, 640.0, 200.0));
    assert!(d.layout.next_window.is_none(), "nor is an earlier hour");
}

#[test]
fn a_finished_run_is_dimmed_and_an_ongoing_run_is_not() {
    let kit = Kit::new();
    let d = draw(&kit, &wars(FIRST + 400 * DAY), 640.0, 200.0);
    let alpha = |lane: &str, live: bool| {
        let p = d.layout.placed(&RowKey::from(lane)).unwrap();
        let marks = if live { &p.live } else { &p.runs };
        marks.iter().find_map(|mk| if let Mark::Rect { ink, .. } = mk { Some(ink.a()) } else { None }).unwrap()
    };
    assert!(alpha("winter", false) < alpha("summer", true));
}

fn gapped(hour: i32, since: Since, until: Until) -> TimelineModel {
    let mut b = TimelineBuilder::new(hour, FIRST);
    b.gap(FIRST + 150 * DAY, Some(FIRST + 160 * DAY), crate::Darkness::Gap, reason("The ideas were not read during these days."));
    b.lane("slot", text("Economy law"));
    b.run("slot", "a", FIRST, Some(FIRST + 200 * DAY)).label(text("Civilian Economy")).since(since).until(until);
    b.run("slot", "b", FIRST + 250 * DAY, Some(FIRST + 260 * DAY)).label(text("War Economy"));
    b.build().unwrap().into_model()
}

#[test]
fn hours_read_in_part_are_no_gap_and_draw_and_say_nothing() {
    let kit = Kit::new();
    let why = "The ideas were read in part in the hour of a load.";
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    b.gap(FIRST + 150 * DAY, Some(FIRST + 150 * DAY), crate::Darkness::Blind, reason(why));
    b.lane("slot", text("Economy law"));
    b.run("slot", "a", FIRST, Some(FIRST + 200 * DAY)).label(text("Civilian Economy"));
    let m = b.build().unwrap().into_model();
    assert!(m.spec.0.gaps.iter().all(|g| !g.kind.is_gap()), "an hour read in part is no gap, though the model keeps it for stepping");
    let d = draw(&kit, &m, 640.0, 200.0);
    let p = d.layout.placed(&RowKey::from("slot")).unwrap();
    assert!(!p.cache[0].speech.contains(why) && !p.cache[0].speech.contains("Not Recorded"), "{}", p.cache[0].speech);
    let keys: Vec<String> = crate::layout::legend_entries(&m, &crate::layout::series_of(&m, &kit.tokens), &[], &kit.cx()).into_iter().filter(|e| e.hatched).map(|e| e.label).collect();
    assert!(keys.is_empty(), "and nothing is hatched or keyed");
}

#[test]
fn a_run_across_a_recording_gap_is_plain_and_the_gap_is_hatched_across_all_lanes() {
    let kit = Kit::new();
    let m = gapped(FIRST + 400 * DAY, Since::Seen, Until::Seen);
    let d = draw(&kit, &m, 640.0, 200.0);
    assert_eq!(shown_as(&d.layout, "slot", "run a"), Some(Shown::Exact), "a run through a gap draws plain; the gap is its own mark");
    assert_eq!(shown_as(&d.layout, "slot", "run b"), Some(Shown::Exact));
    assert_eq!(shown_as(&d.layout, "gaps", &format!("gap {}", FIRST + 150 * DAY)), Some(Shown::Missing));
    let mut pieces: Vec<Rect> = d.layout.gaps.marks.iter().filter_map(|mk| if let Mark::Hatch { rect, .. } = mk { Some(rect.from) } else { None }).collect();
    pieces.sort_by(|a, b| a.y0.total_cmp(&b.y0));
    let lanes_end = d.layout.geo.rows_top + d.layout.extent;
    assert_eq!(pieces.first().map(|r| r.y0), Some(d.layout.geo.top), "the band starts at the top of the plot: {pieces:?}");
    assert!(pieces.iter().any(|r| r.y1 == lanes_end), "and crosses every lane: {pieces:?}");
    assert_eq!(pieces.last().map(|r| r.y1), Some(d.layout.geo.axis.y0), "down to the axis below the lanes: {pieces:?}");
    assert!(pieces.windows(2).all(|w| w[0].y1 == w[1].y0 && w[0].x0 == w[1].x0 && w[0].x1 == w[1].x1), "in pieces that meet exactly: {pieces:?}");
    let p = d.layout.placed(&RowKey::from("slot")).unwrap();
    assert!(p.cache[0].speech.contains(widget_core::body::STATE_NOT_RECORDED) && !p.cache[0].speech.contains("not read"), "{}", p.cache[0].speech);
    let tip = crate::tooltip(&m, &d.layout, &TimelineTarget::Run(RowKey::from("slot"), run_key("slot", "a"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == widget_core::body::STATE_NOT_RECORDED && matches!(&r.value, TipValue::Text(range) if !range.contains("not read"))), "{:?}", tip.rows);
}

#[test]
fn a_start_at_the_recordings_first_hour_is_its_earliest_date_and_an_unseen_end_keeps_its_gap_edge() {
    let kit = Kit::new();
    let m = gapped(FIRST + 400 * DAY, Since::HeldBefore, Until::Unseen);
    let f = crate::facts::run(&m, m.runs.row(&run_key("slot", "a")).unwrap()).unwrap();
    assert_eq!((f.start_shown(), f.end_shown()), (Shown::Exact, Shown::Exact), "the time before the recording is not missing data, and an unseen end draws plain");
    assert!(!f.speech("Economy law").contains("recording began"), "{}", f.speech("Economy law"));
    assert!(!f.speech("Economy law").contains(crate::facts::ENDED_UNSEEN), "the reason is never said");
    let d = draw(&kit, &m, 640.0, 200.0);
    let hatches = d.layout.placed(&RowKey::from("slot")).unwrap().runs.iter().filter(|mk| matches!(mk, Mark::Hatch { .. })).count();
    assert_eq!(hatches, 1, "only the unseen end carries a gap edge; the recording's first hour carries none");
    let tip = crate::tooltip(&m, &d.layout, &TimelineTarget::Run(RowKey::from("slot"), run_key("slot", "a"))).unwrap();
    assert!(!tip.rows.iter().any(|r| r.label == crate::facts::STARTED), "an exact start is said once, in the card's dates: {:?}", tip.rows);
    assert_eq!(tip.sub, Some(widget_core::date::format_date_range(FIRST, FIRST + 200 * DAY)));
    assert!(tip.rows.iter().any(|r| r.label == crate::facts::ENDED && matches!(&r.value, TipValue::Figure(_))) && tip.rows.iter().all(|r| !r.value.printed().0.contains(crate::facts::ENDED_UNSEEN)), "the unseen end shows its date and never its reason: {:?}", tip.rows);
}

#[test]
fn a_lane_name_that_is_not_recorded_is_drawn_and_said_as_missing() {
    let kit = Kit::new();
    let mut b = TimelineBuilder::new(FIRST + 100, FIRST);
    b.lane("x", TextValue::NotRecorded(reason("The subject's name was not read.")));
    b.lane("y", TextValue::Partial { text: Text::new("Gal").unwrap(), reason: reason("cut"), bound: Bound::Partial });
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 200.0);
    assert_eq!(shown_as(&d.layout, "x", "name"), Some(Shown::Missing));
    assert_eq!(shown_as(&d.layout, "y", "name"), Some(Shown::Exact));
    let x = d.layout.placed(&RowKey::from("x")).unwrap();
    assert!(x.spoken.2.contains(widget_core::missing::BLANK_VALUE) && !x.spoken.2.contains("not read"), "{}", x.spoken.2);
    assert!(!x.head.iter().any(|mk| matches!(mk, Mark::Hatch { .. })), "a missing name draws a dash, not a hatch");
}

fn kinds(hour: i32) -> TimelineModel {
    let mut b = TimelineBuilder::new(hour, FIRST);
    b.group("axis", text("Axis")).opens(true);
    b.lane("ger", text("Germany")).within("axis");
    b.lane("ita", text("Italy")).within("axis");
    b.heading("h", text("Others"));
    b.lane("jap", text("Japan"));
    b.run("axis", "a", FIRST + 10 * DAY, None);
    b.run("ger", "g", FIRST + 10 * DAY, None);
    b.run("ita", "i", FIRST + 40 * DAY, Some(FIRST + 90 * DAY));
    b.event("jap", "e", FIRST + 60 * DAY).label(text("Joined"));
    b.build().unwrap().into_model()
}

#[test]
fn a_closed_group_hides_its_lanes_and_headings_are_neither_navigable_nor_targets() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = kinds(FIRST + 200 * DAY);
    let mut p = panel((640.0, 300.0));
    p.set_model(v(m), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.layout().unwrap().lines.len(), 5);
    let _ = p.key(&cx, Nav::Home, widget_core::Mods::default(), 1);
    assert_eq!(p.state().list.focus, Some(TimelineTarget::Lane(RowKey::from("axis"))));
    let _ = p.key(&cx, Nav::Activate, widget_core::Mods::default(), 2);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.layout().unwrap().lines.len(), 3, "the group closed and hid its two lanes");
    let _ = p.key(&cx, Nav::Down, widget_core::Mods::default(), 3);
    assert_eq!(p.state().list.focus, Some(TimelineTarget::Lane(RowKey::from("jap"))), "the heading between is skipped");
}

#[test]
fn an_expanded_timeline_opens_its_shut_groups_where_they_fit_and_a_group_shut_there_stays_shut_only_there() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = TimelineBuilder::new(FIRST + 200 * DAY, FIRST);
    b.group("axis", text("Axis")).opens(false);
    b.lane("ger", text("Germany")).within("axis");
    b.lane("ita", text("Italy")).within("axis");
    b.heading("h", text("Others"));
    b.lane("jap", text("Japan"));
    b.run("axis", "a", FIRST + 10 * DAY, None);
    b.run("ger", "g", FIRST + 10 * DAY, None);
    b.run("ita", "i", FIRST + 40 * DAY, Some(FIRST + 90 * DAY));
    b.run("jap", "j", FIRST + 60 * DAY, None);
    let shut = b.build().unwrap().into_model();
    let lines = |state: &TimelineState, h: f32| draw_with(&kit, &cx, &shut, None, state, Rect::new(0.0, 0.0, 640.0, h)).layout.lines.len();
    assert_eq!(lines(&TimelineState::default(), 300.0), 3, "a tile keeps a shut group shut");
    let expanded = TimelineState { expanded: true, ..TimelineState::default() };
    assert_eq!(lines(&expanded, 300.0), 5, "expanded with room, the group opens to show its lanes");
    let opened = draw_with(&kit, &cx, &shut, None, &expanded, Rect::new(0.0, 0.0, 640.0, 300.0)).layout;
    assert!(opened.every, "the layout says it opened every group, so a click shuts one there");
    let wide = draw_with(&kit, &cx, &shut, None, &expanded, Rect::new(0.0, 0.0, 1600.0, 300.0)).layout;
    let label = wide.geo.label.1 - wide.geo.label.0;
    assert!(wide.natural.stretches && wide.natural.width.is_some_and(|w| w >= label + label && w < 1600.0), "its natural width keeps a lane at least as wide as its names, so growing it never squeezes its runs into a sliver, and it still spans its plate: {:?} for {label}", wide.natural);
    assert_eq!(lines(&TimelineState { shut: vec![RowKey::from("axis")], ..expanded.clone() }, 300.0), 3, "a group shut while expanded stays shut there");
    assert_eq!(lines(&TimelineState { flipped: vec![RowKey::from("axis")], ..TimelineState::default() }, 300.0), 5, "the tile's own choice is kept apart from the expanded one");
    assert_eq!(lines(&expanded, 90.0), 3, "expanded without room for its lanes, the group keeps the tile's choice rather than scroll");
}

#[test]
fn a_run_opens_its_linked_popup_and_otherwise_leaves_playback_alone() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = wars(FIRST + 400 * DAY);
    let mut p = panel((640.0, 200.0));
    p.set_model(v(m), None);
    p.rebuild(&cx, Fades::NONE);
    let (_, r) = p.layout().unwrap().hit_rects().into_iter().find(|(t, _)| matches!(t, TimelineTarget::Run(_, k) if *k == run_key("winter", "w"))).unwrap();
    let at = r.centre();
    let _ = p.pointer_move(&cx, at);
    let before = p.state().flipped.clone();
    let mut intents = p.press(&cx, at, widget_core::Button::Primary);
    intents.extend(p.release(&cx, at, widget_core::Button::Primary));
    assert!(intents.is_empty(), "{intents:?}");
    assert_eq!(p.tooltip().and_then(|tip| tip.click), None);
    assert_eq!(p.state().flipped, before);
    let cued = |p: &widget_core::Panel<Timeline>| p.layout().unwrap().placed.iter().find(|q| q.key == RowKey::from("winter")).is_some_and(|q| q.head.iter().any(|m| matches!(m, crate::layout::Mark::Text { text, .. } if text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>() == widget_core::paint::DRILL_CUE)));
    assert!(!cued(&p), "a lane whose click does nothing shows no cue");

    let mut linked = wars(FIRST + 400 * DAY);
    let lane = linked.lanes.position(&RowKey::from("winter")).unwrap();
    let text = |words: &str| Cell::Text(widget_core::TextValue::Known(widget_core::Text::new(words).unwrap()));
    linked.lanes.set(lane, crate::model::L::Detail.at(), text("wars:faction"));
    linked.lanes.set(lane, crate::model::L::Subject.at(), text("faction#7"));
    assert_eq!(crate::detail_of(&linked.lanes.rows()[lane]), Some(("wars:faction", "faction#7")));
    p.set_model(v(linked), None);
    p.rebuild(&cx, Fades::NONE);
    assert!(cued(&p), "a lane that opens its detail shows the cue at rest");
    let _ = p.pointer_move(&cx, at);
    let mut intents = p.press(&cx, at, widget_core::Button::Primary);
    intents.extend(p.release(&cx, at, widget_core::Button::Primary));
    assert_eq!(intents, vec![Intent::OpenDetail(widget_core::family::Open::new("wars:faction", "faction#7"))], "a run of a linked lane opens the lane's detail, not a seek");
}

#[test]
fn live_run_rebases_when_first_hour_changes() {
    let kit = Kit::new();
    let cx = kit.cx();
    let at = |first: i32| {
        let mut b = TimelineBuilder::new(FIRST + 99, FIRST + first);
        b.trailing(24);
        b.lane("l", text("Lane"));
        b.run("l", "r", FIRST + 80, None);
        b.build().unwrap().into_model()
    };
    let mut p = panel((640.0, 300.0));
    p.set_model(v(at(0)), None);
    p.rebuild(&cx, Fades::NONE);
    p.set_model(v(at(10)), None);
    p.rebuild(&cx, Fades::NONE);
    let kept = p.layout().unwrap();
    let mut q = panel((640.0, 300.0));
    q.set_model(v(at(10)), None);
    q.rebuild(&cx, Fades::NONE);
    let fresh = q.layout().unwrap();
    assert_eq!(kept.window, fresh.window);
    assert_eq!(kept.window, crate::Span { start: FIRST + 76, end: FIRST + 100 });
    let bar = |l: &TimelineLayout| {
        let p = l.placed(&RowKey::from("l")).unwrap();
        let r = p.live.iter().find_map(|mk| if let Mark::Rect { rect, .. } = mk { Some(rect.from) } else { None }).unwrap();
        l.to_panel(p, r, true).x0
    };
    assert_eq!(bar(kept), bar(fresh), "the kept run starts where a fresh build starts it");
    assert_eq!(summary(kept), summary(fresh));
}

#[test]
fn reset_reindexes_lane_even_when_run_key_matches() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = TimelineBuilder::new(FIRST + 9, FIRST);
    b.lane("A", text("A"));
    b.lane("A\u{1f}B", text("AB"));
    let r = b.build().unwrap_err();
    assert_eq!(r.row.as_ref().map(RowKey::as_str), Some("A\u{1f}B"), "a lane key holding the run-key separator is refused by name: {r}");
    assert!(r.rule.contains("separator"), "{r}");
    let unchecked = |lane: &str, id: &str| {
        let mut lanes = widget_core::model::Table::new(crate::LANES.iter().map(|k| widget_core::model::Column::new(*k, *k)).collect());
        for (key, name) in [("A", "A"), ("A\u{1f}B", "AB")] {
            let mut cells = vec![Cell::Empty; crate::LANES.len()];
            cells[crate::L::Name.at()] = Cell::Text(text(name));
            cells[crate::L::Kind.at()] = Cell::Int(0);
            lanes.push(RowKey::from(key), cells).unwrap();
        }
        let mut runs = widget_core::model::Log::new(crate::RUNS.iter().map(|k| widget_core::model::Column::new(*k, *k)).collect());
        let mut cells = vec![Cell::Int(0); crate::RUNS.len()];
        cells[R::Lane.at()] = Cell::Key(RowKey::from(lane));
        cells[R::Start.at()] = Cell::Int(i64::from(FIRST + 3));
        cells[R::End.at()] = Cell::Empty;
        cells[R::Label.at()] = Cell::Empty;
        cells[R::Paint.at()] = Cell::Empty;
        runs.append(run_key(lane, id), cells).unwrap();
        let mut m = TimelineBuilder::new(FIRST + 9, FIRST).build().unwrap().into_model();
        m.lanes = lanes;
        m.runs = runs;
        m
    };
    let (before, after) = (unchecked("A", "B\u{1f}r"), unchecked("A\u{1f}B", "r"));
    assert_eq!(before.runs.rows().next().unwrap().key, after.runs.rows().next().unwrap().key, "the two runs share one key");
    assert!(before.diff(&after).runs.reset.is_some(), "moving a run's lane is a reset");
    let body = Rect::new(0.0, 0.0, 640.0, 300.0);
    let state = TimelineState::default();
    let first = Timeline::layout(&before, None, &state, body, &cx);
    let kept = Timeline::relayout(&after, None, &state, body, &cx, widget_core::Previous { model: &before, next: None, state: &state, body, layout: first });
    let fresh = Timeline::layout(&after, None, &state, body, &cx);
    assert_eq!(reading(&kept, "A\u{1f}B"), reading(&fresh, "A\u{1f}B"), "a reset rebuilds the lane index");
    assert_eq!(summary(&kept), summary(&fresh));
}

#[test]
fn a_tiny_run_keeps_the_gap_edge_of_a_start_or_end_in_a_gap() {
    let kit = Kit::new();
    let from = |start: i32, since: Since, until: Until, event: bool| {
        let mut b = TimelineBuilder::new(FIRST + 50 * YEAR, FIRST);
        b.lane("l", text("Lane"));
        b.lane("span", text("Campaign"));
        b.run("span", "s", FIRST, None);
        let run = if event { b.event("l", "r", start) } else { b.run("l", "r", start, Some(start)) };
        let _ = run.since(since).until(until);
        b.build().unwrap().into_model()
    };
    let at = |since: Since, until: Until, event: bool| from(FIRST + 10 * YEAR, since, until, event);
    let visible = |m: &TimelineModel| {
        let d = draw(&kit, m, 640.0, 300.0);
        let p = d.layout.placed(&RowKey::from("l")).unwrap();
        let marks: Vec<Mark> = p.runs.iter().filter(|mk| !matches!(mk, Mark::Shown { .. } | Mark::Node { .. } | Mark::Own(_) | Mark::Area { .. })).cloned().collect();
        (shown_as(&d.layout, "l", "run r"), marks)
    };
    for event in [false, true] {
        let (exact_shown, exact) = visible(&at(Since::Seen, Until::Seen, event));
        assert_eq!(exact_shown, Some(Shown::Exact));
        let (held_shown, held) = visible(&from(FIRST, Since::HeldBefore, Until::Seen, event));
        assert_eq!(held_shown, Some(Shown::Exact), "event {event}: a run held when the recording began starts at its first recorded hour, by the owner's decision");
        assert_eq!(held, visible(&from(FIRST, Since::Seen, Until::Seen, event)).1, "event {event}: a tiny run held when the recording began draws its start plain, with no hatch");
        for (since, until) in [(Since::HeldBefore, Until::Seen), (Since::By, Until::Seen), (Since::Seen, Until::Unseen)] {
            let (shown, marks) = visible(&at(since, until, event));
            assert_eq!(shown, Some(Shown::Exact), "{since:?} {until:?} event {event}");
            assert_ne!(marks, exact, "{since:?} {until:?} event {event}: a start or end in a gap keeps its gap edge");
            assert!(marks.iter().any(|mk| matches!(mk, Mark::Hatch { rect, .. } if rect.from.width() > 0.0 && rect.from.height() > 0.0)), "the gap edge has area");
        }
    }
}

#[test]
fn off_window_run_has_no_drawn_reading() {
    let kit = Kit::new();
    let mut b = TimelineBuilder::new(FIRST + 99, FIRST);
    b.trailing(24);
    b.lane("l", text("Lane"));
    b.run("l", "old", FIRST + 3, Some(FIRST + 5));
    b.run("l", "now", FIRST + 90, None);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 300.0);
    assert_eq!(d.layout.window, crate::Span { start: FIRST + 76, end: FIRST + 100 });
    assert_eq!(shown_as(&d.layout, "l", "run old"), None, "a run wholly outside the window is not in the reading");
    assert_eq!(shown_as(&d.layout, "l", "run now"), Some(Shown::Exact));
    let p = d.layout.placed(&RowKey::from("l")).unwrap();
    let nodes = p.runs.iter().chain(&p.live).filter(|mk| matches!(mk, Mark::Node { .. })).count();
    assert_eq!(nodes, 1, "only the run in the window has a node");
    assert!(!d.layout.hit_rects().iter().any(|(t, _)| matches!(t, TimelineTarget::Run(_, k) if *k == run_key("l", "old"))), "nor a hit");
}

#[test]
fn late_campaign_event_has_positive_hit_width() {
    let kit = Kit::new();
    let h = FIRST + 438_000;
    let mut b = TimelineBuilder::new(h, FIRST);
    b.trailing(1);
    b.lane("l", text("Lane"));
    b.event("l", "e", h);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 1024.0, 300.0);
    let (_, r) = d.layout.hit_rects().into_iter().find(|(t, _)| matches!(t, TimelineTarget::Run(..))).expect("the event has a hit");
    assert!(r.width() > 0.0, "the event's hit has width: {r:?}");
    let got = d.scene.hit(r.centre()).and_then(|k| d.picture.target(k));
    assert_eq!(got, Some(Target::Body(TimelineTarget::Run(RowKey::from("l"), run_key("l", "e")))), "a click on the event's centre finds it");
}

#[test]
fn gap_hours_have_no_run_target() {
    let kit = Kit::new();
    let cx = kit.cx();
    let paused = "The collector was paused.";
    let mut b = TimelineBuilder::new(FIRST + 9, FIRST);
    b.gap(FIRST + 4, Some(FIRST + 5), crate::Darkness::Gap, reason(paused));
    b.lane("l", text("Lane"));
    b.run("l", "r", FIRST, None);
    let mut p = panel((640.0, 300.0));
    p.set_model(v(b.build().unwrap().into_model()), None);
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    let y = l.hit_rects().into_iter().find(|(t, _)| matches!(t, TimelineTarget::Run(..))).unwrap().1.centre().y;
    let x = f32::midpoint(l.x(FIRST + 4), l.x(FIRST + 6));
    let at = Point::new(x, y);
    let _ = p.pointer_move(&cx, at);
    let tip = p.tooltip().unwrap();
    let mut intents = p.press(&cx, at, widget_core::Button::Primary);
    intents.extend(p.release(&cx, at, widget_core::Button::Primary));
    assert!(intents.is_empty(), "a gap has no action: {intents:?}");
    assert!(matches!(p.state().list.hover, Some(TimelineTarget::Gap(_, h)) if h == FIRST + 4), "the gap hour is the gap target, not the run: {:?}", p.state().list.hover);
    assert_eq!(p.tooltip(), None, "a click hides the card until the pointer reaches another target");
    let gap = TipRow::new(widget_core::body::STATE_NOT_RECORDED, TipValue::Text(widget_core::date::format_hour_span(FIRST + 4, FIRST + 5)));
    assert_eq!(tip.rows, [gap], "the gap says Recording gap with its whole span, never its reason");
    let before = Point::new(f32::midpoint(p.layout().unwrap().x(FIRST + 1), p.layout().unwrap().x(FIRST + 2)), y);
    let _ = p.pointer_move(&cx, before);
    let mut intents = p.press(&cx, before, widget_core::Button::Primary);
    intents.extend(p.release(&cx, before, widget_core::Button::Primary));
    assert!(intents.is_empty(), "{intents:?}");
    assert_eq!(p.state().list.hover, Some(TimelineTarget::Run(RowKey::from("l"), run_key("l", "r"))));
}

#[test]
fn clicking_a_recording_gap_between_runs_never_seeks() {
    let kit = Kit::new();
    let cx = kit.cx();
    let paused = "The collector was paused.";
    let mut b = TimelineBuilder::new(FIRST + 9, FIRST);
    b.gap(FIRST + 4, Some(FIRST + 5), crate::Darkness::Gap, reason(paused));
    b.lane("l", text("Lane"));
    b.run("l", "r", FIRST + 1, Some(FIRST + 2));
    let mut p = panel((640.0, 300.0));
    p.set_model(v(b.build().unwrap().into_model()), None);
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    let band = l.lane_rect(&l.lines[0]);
    let x = f32::midpoint(l.x(FIRST + 5), l.x(FIRST + 6));
    let label = Point::new(l.body.x0 + 2.0, band.centre().y);
    for y in [band.centre().y, band.y0 + 1.0, band.y1 - 2.0] {
        let at = Point::new(x, y);
        let _ = p.pointer_move(&cx, at);
        let tip = p.tooltip().unwrap();
        let mut intents = p.press(&cx, at, widget_core::Button::Primary);
        intents.extend(p.release(&cx, at, widget_core::Button::Primary));
        assert!(intents.is_empty(), "a click on the hatched gap at {at:?} has no action: {intents:?}");
        assert_eq!(p.state().list.hover, Some(TimelineTarget::Gap(RowKey::from("l"), FIRST + 4)), "the gap is under {at:?}");
        let _ = p.pointer_leave(&cx);
        let gap = TipRow::new(widget_core::body::STATE_NOT_RECORDED, TipValue::Text(widget_core::date::format_hour_span(FIRST + 4, FIRST + 5)));
        assert_eq!(tip.rows, [gap], "the gap says Recording gap with its whole span at {at:?}, never its reason");
        assert!(tip.rows.iter().all(|r| !matches!(&r.value, TipValue::Text(t) if t.contains(paused))));
    }
    let _ = p.pointer_move(&cx, label);
    assert_eq!(p.state().list.hover, Some(TimelineTarget::Lane(RowKey::from("l"))), "the label column outside the hatch is still the lane");
}

fn sliding(hour: i32, run_end: Option<i32>) -> TimelineModel {
    let mut b = TimelineBuilder::new(hour, FIRST);
    b.trailing(100);
    b.lane("l", text("Lane"));
    b.run("l", "r", FIRST + 50, run_end);
    b.build().unwrap().into_model()
}

fn posed_at(l: &TimelineLayout, hour: i32, f: f32) -> f32 {
    let next = l.next_window.unwrap();
    let base = l.window.start;
    let mix = |a: i32, b: i32| f64::from(a - base) + f64::from(b - a) * f64::from(f);
    let (s, e) = (mix(l.window.start, next.start), mix(l.window.end, next.end));
    l.geo.plot.0 + ((f64::from(hour - base) - s) / (e - s) * f64::from(l.geo.plot.1 - l.geo.plot.0)) as f32
}

#[test]
fn a_closed_run_tooltip_follows_the_projected_window() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel((640.0, 200.0));
    p.set_model(v(sliding(FIRST + 99, Some(FIRST + 51))), Some(v(sliding(FIRST + 119, Some(FIRST + 51)))));
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    assert_eq!((l.window, l.next_window), (crate::Span { start: FIRST, end: FIRST + 100 }, Some(crate::Span { start: FIRST + 20, end: FIRST + 120 })));
    let y = l.hit_rects().into_iter().find(|(t, _)| matches!(t, TimelineTarget::Run(..))).unwrap().1.centre().y;
    let f = 0.5;
    let (x0, x1) = (posed_at(l, FIRST + 50, f), posed_at(l, FIRST + 52, f));
    p.pose(&cx, &Clock::still(f));
    let _ = p.pointer_move(&cx, Point::new(f32::midpoint(x0, x1), y));
    assert_eq!(p.state().list.hover, Some(TimelineTarget::Run(RowKey::from("l"), run_key("l", "r"))));
    let anchor = p.tooltip().unwrap().anchor;
    assert!((anchor.x0 - x0).abs() < 0.01 && (anchor.x1 - x1).abs() < 0.01, "the run is drawn at {x0}..{x1} and its tooltip points at {}..{}", anchor.x0, anchor.x1);
}

#[test]
fn a_live_run_end_is_picked_where_it_is_drawn_mid_tween() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel((640.0, 200.0));
    p.set_model(v(sliding(FIRST + 99, None)), Some(v(sliding(FIRST + 119, None))));
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    let y = l.hit_rects().into_iter().find(|(t, _)| matches!(t, TimelineTarget::Run(..))).unwrap().1.centre().y;
    let right = l.geo.plot.1;
    for f in [0.25, 0.5, 0.75] {
        assert!((posed_at(p.layout().unwrap(), FIRST + 100 + (20.0 * f) as i32, f) - right).abs() < 0.01, "the open run is drawn to the plot's end at {f}");
        p.pose(&cx, &Clock::still(f));
        let at = Point::new(right - 2.0, y);
        let _ = p.pointer_move(&cx, at);
        assert_eq!(p.state().list.hover, Some(TimelineTarget::Run(RowKey::from("l"), run_key("l", "r"))), "the grown end of the bar at {f} is the run");
        let anchor = p.tooltip().unwrap().anchor;
        assert!((anchor.x1 - right).abs() < 0.01, "the tooltip points at the bar's drawn end {right} at {f}, not {}", anchor.x1);
    }
}

#[test]
fn a_wheel_over_the_axis_zooms_around_the_pointer_and_horizontal_wheel_pans() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = wars(FIRST + 3 * YEAR);
    let mut p = panel((640.0, 200.0));
    p.set_model(v(m), None);
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    let at = Point::new(f32::midpoint(l.geo.plot.0, l.geo.plot.1), l.geo.axis.centre().y);
    let full = l.window;
    let _ = p.wheel(&cx, at, Point::new(0.0, -1.0), widget_core::Step::Free);
    p.rebuild(&cx, Fades::NONE);
    let zoomed = p.layout().unwrap().window;
    assert!(zoomed.hours() < full.hours() && zoomed.start > full.start && zoomed.end < full.end, "{zoomed:?} inside {full:?}");
    let _ = p.wheel(&cx, at, Point::new(-80.0, 0.0), widget_core::Step::Free);
    p.rebuild(&cx, Fades::NONE);
    let panned = p.layout().unwrap().window;
    assert!(panned.start < zoomed.start && panned.hours() == zoomed.hours(), "{panned:?}");
    for _ in 0..8 {
        let _ = p.wheel(&cx, at, Point::new(0.0, 1.0), widget_core::Step::Free);
    }
    p.rebuild(&cx, Fades::NONE);
    assert_eq!((p.state().zoom, p.layout().unwrap().window), (None, full), "zoomed out to the campaign");
}

#[test]
fn a_trailing_window_follows_the_playhead() {
    let kit = Kit::new();
    let mut m = wars(FIRST + 3 * YEAR);
    m.spec.0.scope = crate::Scope::Trailing(u32::try_from(YEAR).unwrap());
    let d = draw(&kit, &m, 640.0, 200.0);
    assert_eq!(d.layout.window, crate::Span { start: FIRST + 2 * YEAR + 1, end: FIRST + 3 * YEAR + 1 });
    let z = crate::window::settled(&m, Some(&Zoom { span: YEAR, end: Some(FIRST + 10 * YEAR) }), d.layout.room);
    assert_eq!(z, Some(Zoom { span: YEAR, end: None }), "a panned window past the playhead follows it again");
}

#[test]
fn consecutive_holders_with_the_same_name_stay_two_runs_and_only_interchangeable_tiny_runs_merge() {
    let kit = Kit::new();
    let mut b = TimelineBuilder::new(FIRST + 300, FIRST);
    b.lane("adv", text("Advisor"));
    b.run("adv", "1", FIRST, Some(FIRST + 99)).label(text("Same Name"));
    b.run("adv", "2", FIRST + 100, Some(FIRST + 200)).label(text("Same Name"));
    let near = b.build().unwrap().into_model();
    let d = draw(&kit, &near, 640.0, 200.0);
    let nodes = d.layout.placed(&RowKey::from("adv")).unwrap().runs.iter().filter(|mk| matches!(mk, Mark::Node { .. })).count();
    assert_eq!(nodes, 2, "two recorded holders are two runs even with one name");
    let mut b = TimelineBuilder::new(FIRST + 10 * YEAR, FIRST);
    b.lane("marks", text("Holders"));
    b.lane("span", text("Campaign"));
    b.run("span", "s", FIRST, None);
    b.run("marks", "c", FIRST + 2000, Some(FIRST + 2000)).label(text("Alpha"));
    b.run("marks", "d", FIRST + 2002, Some(FIRST + 2002)).label(text("Beta"));
    b.run("marks", "e", FIRST + 2004, Some(FIRST + 2004)).label(text("Beta"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 400.0, 200.0);
    let nodes = |lane: &str| d.layout.placed(&RowKey::from(lane)).unwrap().runs.iter().filter(|mk| matches!(mk, Mark::Node { .. })).count();
    assert_eq!(nodes("marks"), 2, "Alpha and Beta stay apart; the two Beta stretches merge at campaign zoom");
    assert_eq!(reading(&d.layout, "marks").iter().filter(|(f, _)| f.starts_with("run ")).count(), 3, "every run still says what it is");
}

#[test]
fn a_merged_mark_answers_with_its_last_run_wherever_it_is_drawn() {
    let kit = Kit::new();
    let size = (400.0, 200.0);
    let empty = {
        let mut b = TimelineBuilder::new(FIRST + 10 * YEAR, FIRST);
        b.lane("l", text("Lane"));
        b.lane("span", text("Campaign"));
        b.run("span", "s", FIRST, None);
        b.build().unwrap().into_model()
    };
    let grain = draw(&kit, &empty, size.0, size.1).layout.scale.unwrap().grain;
    let len = (grain * 0.75).floor() as i32;
    let members = ((f64::from(kit.styles.timeline.min_run) * grain / f64::from(len)).ceil() as i32 + 1).max(2);
    let mut b = TimelineBuilder::new(FIRST + 10 * YEAR, FIRST);
    b.lane("l", text("Lane"));
    b.run("l", "first", FIRST + 2000, Some(FIRST + 2000)).label(text("Same"));
    b.run("l", "second", FIRST + 2004, Some(FIRST + 2004)).label(text("Same"));
    b.lane("m", text("Wide"));
    b.lane("span", text("Campaign"));
    b.run("span", "s", FIRST, None);
    for i in 0..members {
        let start = FIRST + 30_000 + i * len;
        b.run("m", &format!("p{i}"), start, Some(start + len - 1)).label(text("Same"));
    }
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, size.0, size.1);
    let target = |p: Point| d.scene.hit(p).and_then(|k| d.picture.target(k));
    let nodes = |lane: &str| d.layout.placed(&RowKey::from(lane)).unwrap().runs.iter().filter(|mk| matches!(mk, Mark::Node { .. })).count();
    assert_eq!((nodes("l"), nodes("m")), (1, 1), "both lanes merged their runs into one mark");
    assert_eq!(reading(&d.layout, "m").iter().filter(|(f, _)| f.starts_with("run ")).count(), members as usize, "every merged run is still said");
    let tick = d.layout.hit_rects().into_iter().find(|(t, _)| t.lane() == &RowKey::from("l") && matches!(t, TimelineTarget::Run(..))).unwrap().1;
    assert_eq!(target(tick.centre()), Some(Target::Body(TimelineTarget::Run(RowKey::from("l"), run_key("l", "second")))), "a merged tick answers with its last run");
    let lane = d.layout.lane_rect(d.layout.line_of(&RowKey::from("m"), &m).unwrap());
    let last = Some(Target::Body(TimelineTarget::Run(RowKey::from("m"), run_key("m", &format!("p{}", members - 1)))));
    for i in 0..members {
        let start = FIRST + 30_000 + i * len;
        let x = f32::midpoint(d.layout.x(start), d.layout.x(start + len));
        assert_eq!(target(Point::new(x, lane.centre().y)), last, "the merged bar is one mark, drawn once, and answers with its last run over member {i}");
    }
}

#[test]
fn where_two_runs_meet_the_later_one_is_hit() {
    let kit = Kit::new();
    let mut b = TimelineBuilder::new(FIRST + 4 * YEAR, FIRST);
    b.lane("l", text("Lane"));
    b.run("l", "a", FIRST, Some(FIRST + 2 * YEAR - 1));
    b.run("l", "b", FIRST + 2 * YEAR, None);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 600.0, 200.0);
    let x = d.layout.x(FIRST + 2 * YEAR) + 0.5;
    let y = d.layout.hit_rects().iter().find(|(t, _)| matches!(t, TimelineTarget::Run(..))).unwrap().1.centre().y;
    let got = d.scene.hit(Point::new(x, y)).and_then(|k| d.picture.target(k));
    assert_eq!(got, Some(Target::Body(TimelineTarget::Run(RowKey::from("l"), run_key("l", "b")))));
}

fn click(p: &mut Panel<Timeline>, cx: &Ctx<'_>, at: Point) -> Vec<Intent> {
    let _ = p.pointer_move(cx, at);
    let mut intents = p.press(cx, at, widget_core::Button::Primary);
    intents.extend(p.release(cx, at, widget_core::Button::Primary));
    intents
}

fn plot_width(kit: &Kit, size: (f32, f32)) -> f32 {
    let mut b = TimelineBuilder::new(FIRST + 1000, FIRST);
    b.lane("l", text("Lane"));
    let m = b.build().unwrap().into_model();
    let l = Timeline::layout(&m, None, &TimelineState::default(), Rect::new(0.0, 0.0, size.0, size.1), &kit.cx());
    l.geo.plot.1 - l.geo.plot.0
}

#[test]
fn the_centre_of_each_event_targets_its_own_hour_with_a_nearby_later_event() {
    let kit = Kit::new();
    let cx = kit.cx();
    let size = (640.0, 200.0);
    let hours = (plot_width(&kit, size) * 1.2).ceil() as i32;
    let at = |later: i32| {
        let mut b = TimelineBuilder::new(FIRST + hours - 1, FIRST);
        b.lane("l", text("Lane"));
        b.lane("span", text("Campaign"));
        b.run("span", "s", FIRST, None);
        b.event("l", "early", FIRST + 40);
        b.event("l", "late", FIRST + 40 + later);
        let mut p = panel(size);
        p.set_model(v(b.build().unwrap().into_model()), None);
        p.rebuild(&cx, Fades::NONE);
        p
    };
    let p = at(1);
    let l = p.layout().unwrap();
    let per = (l.geo.plot.1 - l.geo.plot.0) / (l.window.hours() as f32);
    assert!((1.0..2.0).contains(&(1.0 / per)), "about one hour per pixel and at least one: {per} px per hour");
    let drawn = kit.styles.timeline.event_size * std::f32::consts::FRAC_1_SQRT_2;
    let later = ((drawn + 0.5) / per).ceil() as i32;
    let mut p = at(later);
    let l = p.layout().unwrap();
    let y = l.lane_rect(&l.lines[0]).centre().y;
    let (early, late) = (Point::new(l.x(FIRST + 40) + 0.5 * per, y), Point::new(l.x(FIRST + 40 + later) + 0.5 * per, y));
    assert!(late.x - early.x > drawn, "the later diamond ends before the earlier one's centre");
    for (point, key) in [(early, "early"), (late, "late")] {
        assert!(click(&mut p, &cx, point).is_empty());
        assert_eq!(p.state().list.hover, Some(TimelineTarget::Run(RowKey::from("l"), run_key("l", key))));
    }
}

#[test]
fn a_name_inside_a_span_takes_the_ink_that_reads_on_its_fill_in_both_themes() {
    let srgb = |c: Color| scene_style::Srgb8 { r: c.r(), g: c.g(), b: c.b() };
    for mode in [Mode::Dark, Mode::Light] {
        let kit = Kit { tokens: Tokens::resolve(Theme::built_in(mode), Scale::ONE), ..Kit::new() };
        let cx = kit.cx();
        let mut b = TimelineBuilder::new(FIRST + YEAR, FIRST);
        for (i, slot) in [0u8, 3, 4].into_iter().enumerate() {
            let lane = format!("l{i}");
            b.lane(&lane, text("Lane"));
            b.run(&lane, "done", FIRST, Some(FIRST + 150 * DAY)).label(text("Ended")).paint(Paint::Series(slot));
            b.run(&lane, "open", FIRST + 150 * DAY, None).label(text("Open")).paint(Paint::Series(slot));
        }
        let m = b.build().unwrap().into_model();
        let l = Timeline::layout(&m, None, &TimelineState::default(), Rect::new(0.0, 0.0, 640.0, 240.0), &cx);
        let (light, dark) = (cx.ink(kit.styles.timeline.fill_ink_light), cx.ink(kit.styles.timeline.fill_ink_dark));
        let mut checked = 0;
        for p in &l.placed {
            for marks in [&p.runs, &p.live] {
                let mut fill = None;
                for mk in marks.iter() {
                    match mk {
                        Mark::Rect { ink, .. } => fill = Some(*ink),
                        Mark::Text { ink, .. } => {
                            let f = fill.expect("a name inside a span follows the span");
                            let ground = widget_core::ctx::mix(cx.ink(scene_style::ColourRole::GlassPanelFlat), Color::rgba(f.r(), f.g(), f.b(), u8::MAX), f32::from(f.a()) / f32::from(u8::MAX));
                            let reads = |c: Color| scene_style::contrast_ratio(srgb(widget_core::ctx::over(c, ground)), srgb(ground));
                            let wanted = if reads(light) >= scene_style::text_floor() || reads(light) >= reads(dark) { light } else { dark };
                            assert_eq!(*ink, wanted, "{mode:?}: lane {} takes light ink where it reads as text on {ground:?}, else the ink that reads more", p.key.as_str());
                            checked += 1;
                        }
                        _ => {}
                    }
                }
            }
        }
        assert_eq!(checked, 6, "{mode:?}: every span carries its name inside");
    }
}

#[test]
fn a_name_inside_a_span_that_began_before_the_window_starts_where_the_span_is_seen() {
    let kit = Kit::new();
    let mut b = TimelineBuilder::new(FIRST + 2 * YEAR, FIRST);
    b.trailing(u32::try_from(YEAR / 2).unwrap());
    b.lane("l", text("Lane"));
    b.run("l", "long", FIRST, Some(FIRST + 2 * YEAR - 30 * DAY)).label(text("Eastern War")).paint(Paint::Series(0));
    let d = draw(&kit, &b.build().unwrap().into_model(), 640.0, 200.0);
    assert_eq!(shown_as(&d.layout, "l", "label long"), Some(Shown::Exact));
    let p = d.layout.placed(&RowKey::from("l")).unwrap();
    let (origin, text) = p.runs.iter().find_map(|mk| match mk { Mark::Text { origin, text, .. } => Some((origin.from, text.clone())), _ => None }).unwrap();
    let at = d.layout.to_panel(p, Rect::new(origin.x, 0.0, origin.x, 0.0), true).x0 + text.glyphs.first().map_or(0, |g| g.x) as f32;
    assert!(at >= d.layout.geo.plot.0, "the name starts inside the plot, at {at}, not at the span's unseen start (plot from {})", d.layout.geo.plot.0);
}

#[test]
fn a_run_icon_sits_at_the_start_of_its_bar_and_the_name_inside_follows_it() {
    let kit = Kit::new();
    let art = widget_core::Art::new("sprite/reign", "Reign");
    let model = |hour: i32| {
        let mut b = TimelineBuilder::new(hour, FIRST);
        for lane in ["icon", "plain", "short"] {
            b.lane(lane, text("Lane"));
            let end = if lane == "short" { FIRST + DAY } else { FIRST + YEAR - DAY };
            let run = b.run(lane, "long", FIRST, Some(end)).label(text("Long reign")).paint(Paint::Series(0));
            if lane != "plain" {
                let _ = run.icon(art.clone());
            }
        }
        b.build().unwrap().into_model()
    };
    let m = model(FIRST + YEAR);
    let d = draw(&kit, &m, 640.0, 200.0);
    let placed = |lane: &str| d.layout.placed(&RowKey::from(lane)).unwrap().clone();
    let px = |p: &crate::Placed, x: f32| d.layout.to_panel(p, Rect::new(x, 0.0, x, 0.0), true).x0;
    let name_x = |lane: &str| {
        let p = placed(lane);
        p.runs.iter().find_map(|mk| match mk { Mark::Text { origin, text, .. } => Some(px(&p, origin.from.x) + text.glyphs.first().map_or(0, |g| g.x) as f32), _ => None }).expect("the name is inside the bar")
    };
    let with = placed("icon");
    let bar = with.runs.iter().find_map(|mk| match mk { Mark::Rect { rect, .. } => Some(d.layout.to_panel(&with, rect.from, true)), _ => None }).unwrap();
    let drawn = with.arts.iter().find(|a| a.art == art).expect("the run's icon is drawn on its bar");
    let band = d.layout.to_panel(&with, Rect::new(0.0, 0.0, 0.0, 0.0), false).y0;
    let icon = Rect::new(px(&with, drawn.at) + drawn.rect.x0, band + drawn.rect.y0, px(&with, drawn.at) + drawn.rect.x1, band + drawn.rect.y1);
    assert!(icon.x0 > bar.x0 && icon.x1 < bar.x1 && icon.y0 >= bar.y0 && icon.y1 <= bar.y1, "the icon sits inside the bar: {icon:?} in {bar:?}");
    assert!(name_x("icon") >= icon.x1, "the name starts after the icon");
    assert!(name_x("plain") < name_x("icon"), "a bar without an icon starts its name at the bar's start");
    assert!(placed("plain").arts.is_empty() && !placed("plain").runs.iter().any(|mk| matches!(mk, Mark::Art { .. })), "a run without an icon draws none");
    assert!(placed("short").arts.is_empty(), "a bar narrower than an inside name draws no icon");
    let size = kit.styles.timeline.icon_size.min(kit.styles.timeline.bar_height);
    assert_eq!((drawn.rect.width(), drawn.rect.height()), (size, size), "the icon is drawn at its own size in pixels, never stretched by the window's hours");
    let mut state = TimelineState::default();
    state.zoom = Some(Zoom { span: 120 * DAY, end: Some(FIRST + 150 * DAY) });
    let zoomed = draw_with(&kit, &kit.cx(), &m, None, &state, Rect::new(0.0, 0.0, 640.0, 200.0));
    let z = zoomed.layout.placed(&RowKey::from("icon")).unwrap().arts.first().expect("still drawn when zoomed").rect;
    assert_eq!(z, drawn.rect, "zooming moves the icon with its bar and keeps its size");
    let missing = draw_with(&kit, &kit.cx().with_art(&NoSprites), &m, None, &TimelineState::default(), Rect::new(0.0, 0.0, 640.0, 200.0));
    assert_eq!(shown_as(&missing.layout, "icon", "art long"), Some(Shown::Missing), "a picture the app cannot show is its named placeholder and is read as missing");
    let present = draw_with(&kit, &kit.cx().with_art(&AllSprites), &m, None, &TimelineState::default(), Rect::new(0.0, 0.0, 640.0, 200.0));
    assert_eq!(shown_as(&present.layout, "icon", "art long"), None);
}

#[test]
fn a_runs_facts_follow_its_dates_in_the_hover_and_the_speech_with_one_column_per_label() {
    let kit = Kit::new();
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    b.gap(FIRST + 150 * DAY, Some(FIRST + 160 * DAY), crate::Darkness::Gap, reason("Not read"));
    b.lane("side", text("Arvenia"));
    b.run("side", "a", FIRST + 100 * DAY, Some(FIRST + 200 * DAY)).label(text("First term")).fact("Tag", text("ARV")).fact("Annexed by", text("Belmont"));
    b.run("side", "b", FIRST + 300 * DAY, None).label(text("Arvenia")).fact("Annexed by", TextValue::NotRecorded(reason("unread")));
    b.run("side", "c", FIRST + 350 * DAY, Some(FIRST + 360 * DAY)).label(text("Plain"));
    let m = b.build().unwrap().into_model();
    let facts: Vec<(String, String)> = m.runs.columns().iter().filter(|c| c.key.starts_with(col::FACT)).map(|c| (c.key.to_string(), c.label.to_string())).collect();
    assert_eq!(facts, [("fact:0", "Tag"), ("fact:1", "Annexed by")].map(|(k, l)| (k.to_owned(), l.to_owned())), "one column per label, in first-seen order");
    let d = draw(&kit, &m, 640.0, 200.0);
    let tip = |id: &str| crate::tooltip(&m, &d.layout, &TimelineTarget::Run(RowKey::from("side"), run_key("side", id))).unwrap();
    let a = tip("a");
    let labels: Vec<&str> = a.rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!((a.hour, a.sub.clone()), (None, Some(widget_core::date::format_date_range(FIRST + 100 * DAY, FIRST + 200 * DAY))), "the card heads with the dates the run held, never the replay hour");
    assert_eq!(labels, [crate::facts::LANE, crate::facts::DURATION, "Tag", "Annexed by", widget_core::body::STATE_NOT_RECORDED], "one row says how long it ran, and the facts follow before the gap: {:?}", a.rows);
    assert_eq!(a.rows[1].value, TipValue::Text("3 Months".to_owned()), "a hundred days and one hour read as months");
    assert_eq!(tip("b").sub, Some(format!("{} {}", crate::facts::SINCE, widget_core::date::format_day(FIRST + 300 * DAY))), "an ongoing run heads with since when");
    assert_eq!(a.rows[2].value, TipValue::Text("ARV".to_owned()));
    let b_tip = tip("b");
    assert_eq!(b_tip.title, "Arvenia");
    assert!(!b_tip.rows.iter().any(|r| r.label == crate::facts::LANE), "a run that already names the lane needs no second copy of its name");
    assert!(b_tip.rows.iter().any(|r| r.label == "Annexed by" && matches!(r.value, TipValue::NotRecorded)), "a fact the recording does not hold is shown as missing, never guessed: {:?}", b_tip.rows);
    assert!(!b_tip.rows.iter().any(|r| r.label == "Tag"), "a run without the fact shows no row for it: {:?}", b_tip.rows);
    assert!(!tip("c").rows.iter().any(|r| r.label == "Tag" || r.label == "Annexed by"));
    let p = d.layout.placed(&RowKey::from("side")).unwrap();
    assert!(p.cache[0].speech.contains("Tag ARV") && p.cache[0].speech.contains("Annexed by Belmont"), "the facts are spoken after the dates: {}", p.cache[0].speech);
    let back = Valid::<TimelineModel>::read(&m.to_bytes()).unwrap().into_model();
    assert_eq!(back, m, "the facts travel with the model");
    let wrong = rebuilt(&m, |m| {
        let rows: Vec<_> = m.runs.rows().cloned().collect();
        let mut log = widget_core::model::Log::new(m.runs.columns().to_vec());
        for mut row in rows {
            row.cells[crate::RUNS.len()] = Cell::Int(1);
            log.append(row.key, row.cells).unwrap();
        }
        m.runs = log;
    });
    let r = wrong.check().expect_err("a fact that is not text is refused");
    assert_eq!(r.column.as_deref(), Some(col::FACT), "{r}");
}

#[test]
fn a_blank_stretch_answers_with_the_lanes_state_and_its_dates_and_a_gap_keeps_its_own_hover() {
    let kit = Kit::new();
    let cx = kit.cx();
    let hour = FIRST + 200 * DAY;
    let mut b = TimelineBuilder::new(hour, FIRST);
    b.gap(FIRST + 70 * DAY, Some(FIRST + 80 * DAY - 1), crate::Darkness::Gap, reason("Not read"));
    b.lane("held", text("Spirit")).blank(text("Not held"));
    b.lane("plain", text("Other"));
    for lane in ["held", "plain"] {
        b.run(lane, "a", FIRST + 10 * DAY, Some(FIRST + 50 * DAY - 1)).label(text("Held"));
        b.run(lane, "b", FIRST + 100 * DAY, Some(FIRST + 120 * DAY - 1)).label(text("Held"));
    }
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 200.0);
    let mut blanks: Vec<i32> = d.layout.hit_rects().into_iter().filter_map(|(t, _)| match t {
        TimelineTarget::Blank(lane, first) if lane.as_str() == "held" => Some(first),
        TimelineTarget::Blank(lane, _) => panic!("only a lane with a blank state answers its blank hours: {lane:?}"),
        _ => None,
    }).collect();
    blanks.sort_unstable();
    assert_eq!(blanks, [FIRST, FIRST + 50 * DAY, FIRST + 80 * DAY, FIRST + 120 * DAY], "every stretch with no run, cut where the recording gap begins and resumed after it");
    let tip = crate::tooltip(&m, &d.layout, &TimelineTarget::Blank(RowKey::from("held"), FIRST + 50 * DAY)).unwrap();
    assert_eq!(tip.hour, None, "a blank stretch is dated by its own span, never by the replay hour");
    assert!(tip.rows.is_empty(), "its state and span are its whole card: {:?}", tip.rows);
    assert_eq!(tip.sub, Some(format!("Not held \u{b7} {}", widget_core::date::format_date_range(FIRST + 50 * DAY, FIRST + 70 * DAY - 1))), "a closed stretch gives its first and last day, ending the hour before the gap");
    let trailing = crate::tooltip(&m, &d.layout, &TimelineTarget::Blank(RowKey::from("held"), FIRST + 120 * DAY)).unwrap();
    assert_eq!(trailing.sub, Some(format!("Not held \u{b7} {} {}", crate::facts::SINCE, widget_core::date::format_day(FIRST + 120 * DAY))), "the stretch that reaches the playhead says since when");
    let target = |p: Point| d.scene.hit(p).and_then(|k| d.picture.target(k));
    let lane = d.layout.lane_rect(d.layout.line_of(&RowKey::from("held"), &m).unwrap());
    let y = lane.centre().y;
    assert_eq!(target(Point::new(f32::midpoint(d.layout.x(FIRST + 55 * DAY), d.layout.x(FIRST + 60 * DAY)), y)), Some(Target::Body(TimelineTarget::Blank(RowKey::from("held"), FIRST + 50 * DAY))));
    assert_eq!(target(Point::new(d.layout.x(FIRST + 75 * DAY), y)), Some(Target::Body(TimelineTarget::Gap(RowKey::from("held"), FIRST + 70 * DAY))), "an hour in a recording gap keeps the gap's own hover");
    assert!(matches!(target(Point::new(d.layout.x(FIRST + 30 * DAY), y)), Some(Target::Body(TimelineTarget::Run(..)))), "a run still answers over its own hours");
    let mut p = panel((640.0, 200.0));
    p.set_model(v(m), None);
    p.rebuild(&cx, Fades::NONE);
    let (_, r) = p.layout().unwrap().hit_rects().into_iter().find(|(t, _)| matches!(t, TimelineTarget::Blank(_, first) if *first == FIRST + 50 * DAY)).unwrap();
    assert!(click(&mut p, &cx, r.centre()).is_empty(), "a blank stretch has no action");
    assert_eq!(p.state().list.hover, Some(TimelineTarget::Blank(RowKey::from("held"), FIRST + 50 * DAY)));
}

#[test]
fn the_keyboard_steps_from_a_lane_into_its_runs_and_back_and_a_zoomed_window_follows_the_focused_run() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = TimelineBuilder::new(FIRST + 3 * YEAR, FIRST);
    b.lane("one", text("One"));
    b.lane("two", text("Two"));
    b.run("one", "a", FIRST + 10 * DAY, Some(FIRST + 90 * DAY)).label(text("First"));
    b.run("one", "b", FIRST + 2 * YEAR, None).label(text("Second"));
    b.run("two", "c", FIRST + 20 * DAY, None).label(text("Third"));
    let m = b.build().unwrap().into_model();
    let mut p = panel((640.0, 200.0));
    p.set_model(v(m), None);
    p.rebuild(&cx, Fades::NONE);
    let key = |p: &mut Panel<Timeline>, nav: Nav, t: u64| {
        let intents = p.key(&cx, nav, widget_core::Mods::default(), t);
        p.rebuild(&cx, Fades::NONE);
        intents
    };
    let run = |lane: &str, id: &str| Some(TimelineTarget::Run(RowKey::from(lane), run_key(lane, id)));
    let _ = key(&mut p, Nav::Home, 1);
    assert_eq!(p.state().list.focus, Some(TimelineTarget::Lane(RowKey::from("one"))));
    let _ = key(&mut p, Nav::Right, 2);
    assert_eq!(p.state().list.focus, run("one", "a"), "right steps from the lane into its first run");
    let ring = &p.layout().unwrap().focus.marks;
    assert!(matches!(ring.as_slice(), [Mark::Ring { .. }]), "the focused run carries the focus ring: {ring:?}");
    assert!(!p.layout().unwrap().placed(&RowKey::from("one")).unwrap().head.iter().any(|mk| matches!(mk, Mark::Ring { .. })), "and its lane does not");
    let _ = key(&mut p, Nav::Right, 3);
    assert_eq!(p.state().list.focus, run("one", "b"));
    let _ = key(&mut p, Nav::Right, 4);
    assert_eq!(p.state().list.focus, run("one", "b"), "the last run holds the focus");
    assert!(key(&mut p, Nav::Activate, 5).is_empty(), "Enter on a run with no popup leaves playback alone");
    let _ = key(&mut p, Nav::Left, 6);
    let _ = key(&mut p, Nav::Left, 7);
    assert_eq!(p.state().list.focus, Some(TimelineTarget::Lane(RowKey::from("one"))), "left from the first run returns to the lane");
    assert!(p.layout().unwrap().focus.marks.is_empty());
    let _ = key(&mut p, Nav::Right, 8);
    let _ = key(&mut p, Nav::Down, 9);
    assert_eq!(p.state().list.focus, Some(TimelineTarget::Lane(RowKey::from("two"))), "down from a run moves to the next lane");
    let l = p.layout().unwrap();
    let at = Point::new(l.geo.plot.0 + 1.0, l.geo.axis.centre().y);
    for _ in 0..4 {
        let _ = p.wheel(&cx, at, Point::new(0.0, -1.0), widget_core::Step::Free);
    }
    p.rebuild(&cx, Fades::NONE);
    let zoomed = p.layout().unwrap().window;
    assert!(zoomed.end < FIRST + 2 * YEAR, "zoomed into the start: {zoomed:?}");
    let _ = key(&mut p, Nav::Up, 10);
    let _ = key(&mut p, Nav::Right, 11);
    let _ = key(&mut p, Nav::Right, 12);
    assert_eq!(p.state().list.focus, run("one", "b"));
    let w = p.layout().unwrap().window;
    assert!(w.start <= FIRST + 2 * YEAR && FIRST + 2 * YEAR < w.end && w.hours() == zoomed.hours(), "the window pans to the focused run and keeps its span: {w:?}");
    let tip = Timeline::pointed(p.model().unwrap(), p.state(), p.layout().unwrap());
    assert_eq!(tip, run("one", "b"), "the focused run is the one whose tooltip shows");
}

#[test]
fn a_timeline_label_targets_its_run_inside_and_outside_the_bar() {
    let kit = Kit::new();
    let cx = kit.cx();
    let size = (640.0, 200.0);
    let hours = plot_width(&kit, size).ceil() as i32;
    let mut b = TimelineBuilder::new(FIRST + hours - 1, FIRST);
    b.lane("l", text("Lane"));
    b.run("l", "early", FIRST + 10, Some(FIRST + 12)).label(text("Ten"));
    b.run("l", "wide", FIRST + 100, Some(FIRST + 250)).label(text("Wide"));
    b.run("l", "late", FIRST + 300, Some(FIRST + 302));
    let mut p = panel(size);
    p.set_model(v(b.build().unwrap().into_model()), None);
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    assert_eq!(shown_as(l, "l", "label early"), Some(Shown::Exact), "the short run's label is printed in full after it");
    assert_eq!(shown_as(l, "l", "label wide"), Some(Shown::Exact), "the long run's label is printed inside it");
    let placed = l.placed(&RowKey::from("l")).unwrap();
    let mut texts: Vec<(Point, scene_marks::ShapedText)> = placed.runs.iter().filter_map(|mk| match mk {
        Mark::Text { origin, text, .. } => Some((origin.from, text.clone())),
        _ => None,
    }).collect();
    texts.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    let bar = |run: &str| placed.runs.iter().zip(placed.runs.iter().skip(1)).find_map(|(own, mk)| match (own, mk) {
        (Mark::Own(Some(TimelineTarget::Run(_, k))), Mark::Rect { rect, .. }) if k == &run_key("l", run) => Some(l.to_panel(placed, rect.from, true)),
        (Mark::Own(Some(TimelineTarget::Run(_, k))), Mark::Line { ends, .. }) if k == &run_key("l", run) => Some(l.to_panel(placed, Rect::new(ends.from.0.x, ends.from.0.y, ends.from.1.x, ends.from.1.y), true)),
        _ => None,
    }).unwrap_or_else(|| panic!("run {run} draws a bar or, shorter than a tick, a line"));
    let point_on = |(origin, text): &(Point, scene_marks::ShapedText)| {
        let at = l.to_panel(placed, Rect::new(origin.x, origin.y, origin.x, origin.y), true);
        Point::new(at.x0 + text.glyphs[0].x as f32 + 2.0, at.y0 - f32::midpoint(0.0, text.ascent))
    };
    let (early, wide) = (point_on(&texts[0]), point_on(&texts[1]));
    assert!(early.x > bar("early").x1, "the short run's label lies after it");
    assert!(wide.x > bar("wide").x0 && wide.x < bar("wide").x1, "the long run's label lies inside it");
    for (point, key) in [(early, "early"), (wide, "wide")] {
        assert!(click(&mut p, &cx, point).is_empty());
        assert_eq!(p.state().list.hover, Some(TimelineTarget::Run(RowKey::from("l"), run_key("l", key))));
    }
}

#[test]
fn a_live_run_remains_pickable_beyond_a_gap_at_its_old_end() {
    let kit = Kit::new();
    let cx = kit.cx();
    let at = |hour: i32| {
        let mut b = TimelineBuilder::new(hour, FIRST);
        b.trailing(100);
        b.gap(FIRST + 95, Some(FIRST + 99), crate::Darkness::Gap, reason("The collector was paused."));
        b.lane("l", text("Lane"));
        b.run("l", "r", FIRST + 50, None);
        b.build().unwrap().into_model()
    };
    let mut p = panel((640.0, 200.0));
    p.set_model(v(at(FIRST + 99)), Some(v(at(FIRST + 119))));
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    let y = l.lane_rect(&l.lines[0]).centre().y;
    let x = posed_at(l, FIRST + 105, 0.5);
    p.pose(&cx, &Clock::still(0.5));
    let _ = p.pointer_move(&cx, Point::new(x, y));
    assert_eq!(p.state().list.hover, Some(TimelineTarget::Run(RowKey::from("l"), run_key("l", "r"))), "the bar's grown tail at hour 105, past the gap, is the run");
}

#[test]
fn fifteen_hundred_lanes_place_only_the_visible_window() {
    let kit = Kit::new();
    let mut b = TimelineBuilder::new(FIRST + 2 * YEAR, FIRST);
    for i in 0..1500 {
        b.lane(&format!("c{i}"), text(&format!("Country {i}")));
        b.run(&format!("c{i}"), "w", FIRST + i, None).paint(Paint::Series(u8::try_from(i % 20).unwrap()));
    }
    let m = b.build().unwrap().into_model();
    let mut state = TimelineState::default();
    state.list.scroll = widget_core::Scroll::new(1.0e9);
    let d = draw_with(&kit, &kit.cx(), &m, None, &state, Rect::new(0.0, 0.0, 600.0, 400.0));
    assert!(d.layout.placed.len() < 20, "{}", d.layout.placed.len());
    assert_eq!(d.layout.placed.last().unwrap().key.as_str(), "c1499");
    let items: Vec<_> = d.scene.semantics().into_iter().filter(|n| n.role == Role::ListItem).collect();
    assert_eq!(items.len(), d.layout.placed.len());
    let last = items.iter().find(|n| n.name == "Country 1499").expect("the last lane is spoken");
    assert!(last.value.as_ref().is_some_and(|v| v.spoken.ends_with("1500 of 1500")), "a lane says its place among every lane, placed or not: {:?}", last.value);
    let runs: Vec<_> = d.scene.semantics().into_iter().filter(|n| n.role == Role::Point).collect();
    assert!(!runs.is_empty() && runs.len() <= d.layout.placed.len() && runs.iter().all(|n| n.name.ends_with("run 1 of 1")), "a run says its place among its lane's runs: {:?}", runs.first().map(|n| &n.name));
}

#[test]
fn an_empty_timeline_says_so() {
    let kit = Kit::new();
    let m = TimelineBuilder::new(FIRST + 10, FIRST).build().unwrap().into_model();
    let d = draw(&kit, &m, 400.0, 200.0);
    assert_eq!(Timeline::natural(&m, &d.layout, &TimelineState::default()), None, "a body that says nothing reports no natural size, so its sentence keeps the interface's size");
    assert_eq!(shown_as(&d.layout, "timeline", "lanes"), Some(Shown::Withheld));
    assert!(d.scene.semantics().iter().any(|n| n.role == scene_marks::Role::Status && n.name == crate::model::NOTHING_YET));
}

struct NoSprites;

impl ArtAtlas for NoSprites {
    fn sprite(&self, _: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        None
    }
}

#[test]
fn a_flag_that_is_not_shown_is_a_placeholder_and_never_a_sentence() {
    let kit = Kit::new();
    let cx = kit.cx().with_art(&NoSprites);
    let m = wars(FIRST + 400 * DAY);
    let d = draw_with(&kit, &cx, &m, None, &TimelineState::default(), Rect::new(0.0, 0.0, 640.0, 200.0));
    assert_eq!(shown_as(&d.layout, "winter", "art"), Some(Shown::Missing));
    assert!(!d.layout.placed(&RowKey::from("winter")).unwrap().spoken.2.contains("picture not available"));
    let tip = crate::tooltip(&m, &d.layout, &TimelineTarget::Lane(RowKey::from("winter"))).unwrap();
    assert!(tip.rows.iter().all(|r| r.label != "Picture"), "{:?}", tip.rows);
    assert_eq!(tip.hour, None, "a lane's card is dated by its own runs, never by the replay hour");
    assert_eq!(tip.sub, Some(widget_core::date::format_date_range(FIRST + 100 * DAY, FIRST + 200 * DAY)), "an ended war's card gives its dates");
    assert!(tip.rows.iter().any(|r| r.label == crate::facts::DURATION), "and how long it lasted: {:?}", tip.rows);

    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    b.group("cw", text("Spanish Civil War")).sub(text("3 sides")).outcome(text("Won by Nationalist Spain"));
    b.run("cw", "r", FIRST + 100 * DAY, Some(FIRST + 200 * DAY)).paint(Paint::Series(2));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 840.0, 200.0);
    let grey = kit.cx().ink(kit.styles.timeline.chevron_mark);
    let inks: Vec<Color> = d.layout.placed(&RowKey::from("cw")).unwrap().runs.iter().filter_map(|mk| match mk { crate::Mark::Rect { ink, .. } => Some(*ink), _ => None }).collect();
    assert!(!inks.is_empty() && inks.iter().all(|i| i.r() != grey.r() || i.g() != grey.g() || i.b() != grey.b()), "a group's run drawn in a paint keeps it, never the chevron grey: {inks:?}");
    assert!(d.layout.geo.outcome.is_some(), "a wide frame keeps its outcome column");
    let texts: Vec<String> = d.layout.placed(&RowKey::from("cw")).unwrap().head.iter().filter_map(|mk| match mk {
        crate::Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
        _ => None,
    }).collect();
    assert_eq!(texts.iter().filter(|t| t.contains("Won by")).count(), 1, "the row says its outcome once, in its outcome column, and its detail keeps the rest: {texts:?}");
    assert!(texts.iter().any(|t| t == "3 sides"), "{texts:?}");
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    b.group("cw", text("Spanish Civil War")).sub(text("Won by Nationalist Spain")).outcome(text("Won by Nationalist Spain"));
    b.run("cw", "r", FIRST + 100 * DAY, Some(FIRST + 200 * DAY));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 840.0, 200.0);
    let texts: Vec<String> = d.layout.placed(&RowKey::from("cw")).unwrap().head.iter().filter_map(|mk| match mk {
        crate::Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
        _ => None,
    }).collect();
    assert_eq!(texts.iter().filter(|t| t.contains("Won by")).count(), 1, "a detail that is the outcome itself is said once, in the outcome column: {texts:?}");
}

#[test]
fn a_runs_card_leaves_out_the_lane_its_row_names_and_a_title_the_lanes_detail_names() {
    let kit = Kit::new();
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    let _ = b.lane("law", text("Economy Law")).sub(text("Total Mobilization")).sub_names(text("Total Mobilization"));
    b.run("law", "old", FIRST, Some(FIRST + 100 * DAY)).label(text("Civilian Economy"));
    b.run("law", "now", FIRST + 101 * DAY, None).label(text("Total Mobilization"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 840.0, 300.0);
    assert_eq!(shown_as(&d.layout, "law", "sub"), Some(Shown::Exact), "the lane draws its detail under its name");
    let old = crate::tooltip(&m, &d.layout, &TimelineTarget::Run(RowKey::from("law"), run_key("law", "old"))).unwrap();
    assert!(old.rows.iter().any(|r| r.label == crate::facts::LANE), "a run's card names its lane: {:?}", old.rows);
    assert!(!old.lines().iter().any(|r| r.label == crate::facts::LANE), "but does not say it again when its row names the lane whole: {:?}", old.lines());
    assert!(!old.title_seen, "a run the lane's detail does not name keeps its title");
    let now = crate::tooltip(&m, &d.layout, &TimelineTarget::Run(RowKey::from("law"), run_key("law", "now"))).unwrap();
    assert!(now.title_seen, "the run the lane's detail names is not titled again");
}

#[test]
fn a_lanes_card_leaves_out_the_detail_its_row_already_draws() {
    let kit = Kit::new();
    let since = FIRST + 100 * DAY;
    let active = format!("Active since {}", widget_core::date::format_day(since));
    let gold = |days: bool| {
        let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
        let lane = b.lane("gold", text("Widen the Coastal Salt Trade")).sub(text(&active));
        if days {
            let _ = lane.sub_days(since + 5, None);
        }
        b.run("gold", "r", since, None).paint(Paint::Series(1));
        b.build().unwrap().into_model()
    };
    let m = gold(true);
    let d = draw(&kit, &m, 840.0, 300.0);
    assert_eq!(shown_as(&d.layout, "gold", "sub"), Some(Shown::Exact), "the lane draws its detail under its name");
    let tip = crate::tooltip(&m, &d.layout, &TimelineTarget::Lane(RowKey::from("gold"))).unwrap();
    let said: Vec<String> = tip.lines().iter().map(|r| r.value.printed().0).collect();
    assert!(!said.contains(&active), "the card never repeats the detail its row shows whole: {said:?}");
    assert!(!tip.rows.iter().any(|r| r.label == crate::family::ONGOING_SINCE), "nor the start day the detail names, an hour of the same day: {:?}", tip.rows);
    assert!(tip.title_seen, "and knows its row shows the name whole");
    let undated = gold(false);
    let d = draw(&kit, &undated, 840.0, 300.0);
    let tip = crate::tooltip(&undated, &d.layout, &TimelineTarget::Lane(RowKey::from("gold"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == crate::family::ONGOING_SINCE), "a detail that names no day leaves the start to the card, whatever its words say: {:?}", tip.rows);
    let run = d.layout.hit_rects().into_iter().find_map(|(t, _)| matches!(t, TimelineTarget::Run(..)).then_some(t)).expect("the run is a target");
    let card = crate::tooltip(&m, &d.layout, &run).unwrap();
    assert!(card.lines().iter().all(|r| r.value.printed().0 != "Active since 22 May 1940"), "and a run's card in the lane does not repeat it either: {:?}", card.lines());

    let (start, end) = (FIRST + 120 * DAY, FIRST + 146 * DAY);
    let dates = format!("{} \u{2013} {}", widget_core::date::format_day(start), widget_core::date::format_day(end - 1));
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    b.lane("cw", text("Congo-Stanleyville")).pair(text("Belgian Congo"), None).sub(text(&dates)).sub_days(start, Some(end - 1)).outcome(text("Ended without annexation of either side"));
    b.run("cw", "r", start, Some(end)).paint(Paint::Series(1));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 720.0, 200.0);
    let tip = crate::tooltip(&m, &d.layout, &TimelineTarget::Lane(RowKey::from("cw"))).unwrap();
    let said: Vec<String> = tip.lines().iter().map(|r| r.value.printed().0).collect();
    assert!(tip.title_seen && !said.contains(&dates) && tip.heading().1.is_none(), "a pair drawn whole beside its dates is neither titled nor dated again, though its outcome is cut: {:?} {said:?}", tip.heading());
}

#[test]
fn every_missing_state_the_reading_reports_draws_differently_and_a_partial_one_draws_plain() {
    let kit = Kit::new();
    let base = |name: TextValue, since: Since, until: Until, label: TextValue, gap: bool, sub: TextValue| {
        let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
        if gap {
            b.gap(FIRST + 50 * DAY, Some(FIRST + 60 * DAY), crate::Darkness::Gap, reason("Not read"));
        } else {
            b.gap(FIRST + 300 * DAY, Some(FIRST + 310 * DAY), crate::Darkness::Gap, reason("Not read"));
        }
        b.lane("l", name).flag(Art::new("flag:0", "ARV")).sub(sub);
        b.run("l", "r", FIRST + 10 * DAY, Some(FIRST + 100 * DAY)).label(label).since(since).until(until);
        b.build().unwrap().into_model()
    };
    let exact = || base(text("Winter War"), Since::Seen, Until::Seen, text("War"), false, text("Detail"));
    let marks = |m: &TimelineModel, cx: &Ctx<'_>| {
        let d = draw_with(&kit, cx, m, None, &TimelineState::default(), Rect::new(0.0, 0.0, 640.0, 200.0));
        let p = d.layout.placed(&RowKey::from("l")).unwrap().clone();
        let visible = |ms: &[Mark]| ms.iter().filter(|mk| !matches!(mk, Mark::Shown { .. } | Mark::Node { .. } | Mark::Own(_) | Mark::Area { .. })).cloned().collect::<Vec<_>>();
        let gaps = d.layout_gaps();
        let all = [visible(&p.head), visible(&p.runs), visible(&gaps)].concat();
        (d.layout, all)
    };
    let cx = kit.cx();
    let (_, plain) = marks(&exact(), &cx);
    let partly = || TextValue::Partial { text: Text::new("Win").unwrap(), reason: reason("cut"), bound: Bound::Partial };
    let unread = || TextValue::NotRecorded(reason("not read"));
    let cases: Vec<(&str, TimelineModel, &str, &str, Shown, bool)> = vec![
        ("held from a later session", base(text("Winter War"), Since::HeldBefore, Until::Seen, text("War"), false, text("Detail")), "l", "run r", Shown::Exact, true),
        ("started by", base(text("Winter War"), Since::By, Until::Seen, text("War"), false, text("Detail")), "l", "run r", Shown::Exact, true),
        ("unseen end", base(text("Winter War"), Since::Seen, Until::Unseen, text("War"), false, text("Detail")), "l", "run r", Shown::Exact, true),
        ("through a gap", base(text("Winter War"), Since::Seen, Until::Seen, text("War"), true, text("Detail")), "l", "run r", Shown::Exact, true),
        ("partial name", base(partly(), Since::Seen, Until::Seen, text("War"), false, text("Detail")), "l", "name", Shown::Exact, true),
        ("missing name", base(unread(), Since::Seen, Until::Seen, text("War"), false, text("Detail")), "l", "name", Shown::Missing, true),
        ("partial detail", base(text("Winter War"), Since::Seen, Until::Seen, text("War"), false, partly()), "l", "sub", Shown::Exact, true),
        ("missing detail", base(text("Winter War"), Since::Seen, Until::Seen, text("War"), false, unread()), "l", "sub", Shown::Missing, true),
        ("partial label", base(text("Winter War"), Since::Seen, Until::Seen, partly(), false, text("Detail")), "l", "label r", Shown::Exact, true),
        ("missing label", base(text("Winter War"), Since::Seen, Until::Seen, unread(), false, text("Detail")), "l", "label r", Shown::Missing, true),
    ];
    for (what, m, subject, fact, shown, differs) in cases {
        let (l, drawn) = marks(&m, &cx);
        assert_eq!(shown_as(&l, subject, fact), Some(shown), "{what}");
        if differs {
            assert_ne!(drawn, plain, "{what}: the drawing must differ from the exact one");
        } else {
            assert_eq!(drawn, plain, "{what}: drawn as the exact one");
        }
    }
    let opening = |since: Since| {
        let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
        b.lane("l", text("Winter War"));
        b.run("l", "r", FIRST, Some(FIRST + 100 * DAY)).label(text("War")).since(since);
        b.build().unwrap().into_model()
    };
    let (held, drawn) = marks(&opening(Since::HeldBefore), &cx);
    assert_eq!(shown_as(&held, "l", "run r"), Some(Shown::Exact), "held before: by the owner's decision a run held when the recording began starts at its first recorded hour");
    assert_eq!(drawn, marks(&opening(Since::Seen), &cx).1, "held before: drawn as the exact run, with nothing said about the time before the recording");
    let body = Rect::new(0.0, 0.0, 640.0, 200.0);
    let missing = draw_with(&kit, &kit.cx().with_art(&NoSprites), &exact(), None, &TimelineState::default(), body);
    assert_eq!(shown_as(&missing.layout, "l", "art"), Some(Shown::Missing));
    let present = draw_with(&kit, &kit.cx().with_art(&AllSprites), &exact(), None, &TimelineState::default(), body);
    assert_eq!(shown_as(&present.layout, "l", "art"), None);
    assert_ne!(missing.patch, present.patch, "a missing flag draws its named placeholder, not the flag");
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    b.lane("l", text("Winter War"));
    let (l, _) = marks(&{
        let mut m = b.build().unwrap().into_model();
        m.spec.0.gaps.push(crate::Gap { first: FIRST + 300 * DAY, last: Some(FIRST + 310 * DAY), kind: crate::Darkness::Gap, reason: reason("Not read") });
        m
    }, &cx);
    assert_eq!(shown_as(&l, "gaps", &format!("gap {}", FIRST + 300 * DAY)), Some(Shown::Missing));
    assert!(l.gaps.marks.iter().any(|mk| matches!(mk, Mark::Hatch { .. })), "a missing stretch draws its hatch band");
}

struct AllSprites;

impl ArtAtlas for AllSprites {
    fn sprite(&self, _: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        Some(scene_marks::ArtId(1))
    }
}

impl Drawn {
    fn layout_gaps(&self) -> Vec<Mark> {
        self.layout.gaps.marks.clone()
    }
}

fn panel(size: (f32, f32)) -> Panel<Timeline> {
    widget_frame::install();
    let mut p = Panel::new(frame(), subject(), size);
    p.set_body(Body::Picture);
    p
}

fn frame() -> FrameContent {
    FrameContent { title: "Wars".into(), ..FrameContent::default() }
}

fn subject() -> widget_core::body::Subject {
    widget_core::body::Subject { subject: "wars".into(), things: "wars".into(), loading_label: None, pinned: false }
}

#[test]
fn an_unchanged_step_patches_nothing_and_an_hour_patches_little() {
    let kit = Kit::new();
    let cx = kit.cx();
    let at = |h: i32| {
        let mut b = TimelineBuilder::new(h, FIRST);
        for i in 0..12 {
            b.lane(&format!("l{i}"), text(&format!("Lane {i}"))).blank(text("Empty"));
            b.run(&format!("l{i}"), "a", FIRST + i * DAY, Some(FIRST + (i + 30) * DAY)).label(text("Done")).paint(Paint::Series(u8::try_from(i).unwrap())).icon(Art::new(format!("icon:{i}"), "I")).fact("Tag", text("ARV"));
            if i % 3 == 0 {
                b.run(&format!("l{i}"), "b", FIRST + (i + 60) * DAY, None).paint(Paint::Series(u8::try_from(i).unwrap()));
            }
        }
        b.build().unwrap().into_model()
    };
    let h = FIRST + 2 * YEAR;
    let mut p = panel((640.0, 500.0));
    p.set_model(v(at(h)), None);
    p.rebuild(&cx, Fades::NONE);
    let _ = p.patch();
    p.set_model(v(at(h)), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.patch().bytes(), 0, "an unchanged step patches nothing");
    assert_eq!(p.scene().last_reconcile().records_built, 0);
    p.set_model(v(at(h + 1)), None);
    p.rebuild(&cx, Fades::NONE);
    let stats = p.scene().last_reconcile();
    let bytes = p.patch().bytes();
    assert!(bytes <= 2048, "an hour patched {bytes} bytes");
    assert!(stats.groups_kept + 6 >= stats.groups, "finished runs keep their groups: {stats:?}");
}

#[derive(Clone, Debug)]
struct GLane {
    key: usize,
    name: String,
    kind: u8,
    sub: bool,
    parent: bool,
    flag: bool,
    pair: bool,
    outcome: bool,
    missing: bool,
}

#[derive(Clone, Debug)]
struct GRun {
    lane: usize,
    id: usize,
    start: i32,
    len: Option<i32>,
    label: Option<String>,
    paint: Option<u8>,
    event: bool,
    since: u8,
    unseen: bool,
}

#[derive(Clone, Debug)]
struct Gen {
    hour: i32,
    lanes: Vec<GLane>,
    runs: Vec<GRun>,
    compact: bool,
    trailing: bool,
    gaps: Vec<(i32, i32)>,
    legend: bool,
    open_groups: bool,
}

fn arb_lane() -> impl Strategy<Value = GLane> {
    ("[A-Za-z][A-Za-z ]{0,17}", 0u8..6, any::<[bool; 6]>()).prop_map(|(name, kind, f)| GLane { key: 0, name, kind, sub: f[0], parent: f[1], flag: f[2], pair: f[3], outcome: f[4], missing: f[5] && kind == 5 })
}

fn arb_run() -> impl Strategy<Value = GRun> {
    (any::<usize>(), 0i32..4000, prop::option::of(0i32..2000), prop::option::of("[A-Za-z]{1,12}"), prop::option::of(0u8..20), 0u8..12, 0u8..5, any::<bool>())
        .prop_map(|(lane, start, len, label, paint, event, since, unseen)| GRun { lane, id: 0, start, len, label, paint, event: event == 0, since, unseen })
}

fn arb_gen() -> impl Strategy<Value = Gen> {
    (1000i32..6000, prop::collection::vec(arb_lane(), 0..14), prop::collection::vec(arb_run(), 0..30), any::<[bool; 4]>(), prop::collection::vec((0i32..5000, 1i32..300), 0..3)).prop_map(|(hour, lanes, runs, f, gaps)| {
        let lanes = lanes.into_iter().enumerate().map(|(i, l)| GLane { key: i, ..l }).collect();
        let runs = runs.into_iter().enumerate().map(|(i, r)| GRun { id: i, ..r }).collect();
        Gen { hour, lanes, runs, compact: f[0], trailing: f[1], gaps, legend: f[2], open_groups: f[3] }
    })
}

fn model_of(g: &Gen) -> TimelineModel {
    let hour = FIRST + g.hour;
    let mut b = TimelineBuilder::new(hour, FIRST);
    if g.compact {
        b.compact();
    }
    if g.trailing {
        b.trailing(u32::try_from(YEAR / 4).unwrap());
    }
    if g.legend {
        b.legend(text("Completed"), Some(Paint::Series(3))).legend(text("In progress"), None);
    }
    let mut after = 0;
    for &(first, len) in &g.gaps {
        let first = first.max(after);
        if first >= g.hour {
            break;
        }
        let last = (first + len).min(g.hour);
        b.gap(FIRST + first, Some(FIRST + last), crate::Darkness::Gap, reason("The recording was not read here."));
        after = last + 1;
    }
    let mut group: Option<String> = None;
    let mut usable = Vec::new();
    for l in &g.lanes {
        let key = format!("L{}", l.key);
        let name = if l.missing { TextValue::NotRecorded(reason("The name was not read.")) } else { text(&l.name) };
        let mut lane = match l.kind {
            0 => b.heading(&key, name),
            1 => b.group(&key, name).opens(g.open_groups),
            _ => b.lane(&key, name),
        };
        if l.parent && l.kind > 1 && let Some(p) = &group {
            lane = lane.within(p);
        }
        if l.sub {
            lane = lane.sub(text("Detail line"));
        }
        if l.flag {
            lane = lane.flag(Art::new(format!("flag:{}", l.key % 20), "XX"));
        }
        if l.pair {
            lane = lane.pair(text("Other side"), Some(Art::new("flag:3", "OT")));
        }
        if l.outcome {
            let _ = lane.outcome(text("Ongoing"));
        }
        if l.kind == 1 {
            group = Some(key.clone());
        }
        if l.kind != 0 {
            usable.push(key);
        }
    }
    if !usable.is_empty() {
        for r in &g.runs {
            let start = r.start.min(g.hour);
            let lane = &usable[r.lane % usable.len()];
            let id = r.id.to_string();
            let mut run = if r.event {
                b.event(lane, &id, FIRST + start)
            } else {
                let end = r.len.map(|n| (start + n).min(g.hour));
                let mut run = b.run(lane, &id, FIRST + start, end.map(|e| FIRST + e));
                if end.is_some() && r.unseen {
                    run = run.until(Until::Unseen);
                }
                run
            };
            run = match r.since {
                1 => run.since(Since::HeldBefore),
                2 => run.since(Since::By),
                _ => run,
            };
            if let Some(l) = &r.label {
                run = run.label(text(l));
            }
            if let Some(p) = r.paint {
                let _ = run.paint(Paint::Series(p));
            }
        }
    }
    b.build().unwrap().into_model()
}

#[derive(Clone, Debug)]
enum Change {
    Advance(i32),
    Back(i32),
    Close(usize),
    Append(usize, bool),
    Relabel(usize, String),
    Rename(usize, String),
    AddLane,
    DropLane(usize),
    Compact,
    Trailing,
    Legend,
    Gap,
    Groups,
    Theme,
    Resize(f32, f32),
    Nothing,
}

fn arb_changes() -> impl Strategy<Value = Vec<(Change, Vec<u8>)>> {
    let change = prop_oneof![
        6 => (1i32..300).prop_map(Change::Advance),
        1 => (1i32..800).prop_map(Change::Back),
        2 => any::<usize>().prop_map(Change::Close),
        2 => (any::<usize>(), any::<bool>()).prop_map(|(l, e)| Change::Append(l, e)),
        1 => (any::<usize>(), "[A-Za-z]{1,10}").prop_map(|(i, s)| Change::Relabel(i, s)),
        1 => (any::<usize>(), "[A-Za-z][A-Za-z ]{0,11}").prop_map(|(i, s)| Change::Rename(i, s)),
        1 => Just(Change::AddLane),
        1 => any::<usize>().prop_map(Change::DropLane),
        1 => Just(Change::Compact),
        1 => Just(Change::Trailing),
        1 => Just(Change::Legend),
        1 => Just(Change::Gap),
        1 => Just(Change::Groups),
        1 => Just(Change::Theme),
        1 => (240.0f32..900.0, 120.0f32..600.0).prop_map(|(w, h)| Change::Resize(w, h)),
        1 => Just(Change::Nothing),
    ];
    prop::collection::vec((change, prop::collection::vec(0u8..9, 0..3)), 1..9)
}

fn steps_of(g: Gen, changes: &[(Change, Vec<u8>)], with_next: bool, size: (f32, f32)) -> Vec<Step<TimelineModel>> {
    let mut plan = vec![(g, 0u64, size, true, Vec::new())];
    for (k, (change, pokes)) in changes.iter().enumerate() {
        let (mut s, mut revision, mut size, _, _) = plan.last().cloned().unwrap();
        let mut gives = true;
        let n = s.runs.len();
        match change.clone() {
            Change::Advance(h) => s.hour += h,
            Change::Back(h) => s.hour = (s.hour - h).max(1),
            Change::Close(i) if n > 0 => {
                let r = &mut s.runs[i % n];
                if r.len.is_none() {
                    r.len = Some((s.hour - r.start.min(s.hour)).max(0));
                }
            }
            Change::Append(lane, event) => s.runs.push(GRun { lane, id: 1000 + k, start: s.hour, len: None, label: Some(format!("New {k}")), paint: Some(u8::try_from(k % 20).unwrap()), event, since: 0, unseen: false }),
            Change::Relabel(i, l) if n > 0 => s.runs[i % n].label = Some(l),
            Change::Rename(i, name) if !s.lanes.is_empty() => {
                let m = s.lanes.len();
                s.lanes[i % m].name = name;
            }
            Change::AddLane => s.lanes.push(GLane { key: 500 + k, name: format!("Fresh {k}"), kind: 3, sub: k % 2 == 0, parent: false, flag: true, pair: false, outcome: false, missing: false }),
            Change::DropLane(i) if !s.lanes.is_empty() => {
                let m = s.lanes.len();
                s.lanes.remove(i % m);
            }
            Change::Compact => s.compact = !s.compact,
            Change::Trailing => s.trailing = !s.trailing,
            Change::Legend => s.legend = !s.legend,
            Change::Gap => s.gaps.push((s.hour.saturating_sub(200).max(0), 100)),
            Change::Groups => s.open_groups = !s.open_groups,
            Change::Theme => {
                revision += 1;
                gives = false;
            }
            Change::Resize(w, h) => {
                size = (w, h);
                gives = false;
            }
            _ => {}
        }
        plan.push((s, revision, size, gives, pokes.clone()));
    }
    let navs = [Nav::Down, Nav::Up, Nav::End, Nav::Home, Nav::PageDown, Nav::Escape, Nav::Activate, Nav::Left, Nav::Right];
    (0..plan.len())
        .map(|k| {
            let (s, revision, size, gives, pokes) = &plan[k];
            let next = if with_next { plan.get(k + 1).map(|p| model_of(&p.0)) } else { None };
            let axis_y = size.1 - 10.0 - 13.0;
            let pokes = pokes
                .iter()
                .map(|p| match p {
                    0..=2 => Poke::Key(navs[usize::from(*p) * 3 % navs.len()]),
                    3 => Poke::Move(Point::new(size.0 * 0.6, size.1 * 0.5)),
                    4 => Poke::Leave,
                    5 => Poke::WheelAt(Point::new(size.0 * 0.6, axis_y), Point::new(0.0, -1.0)),
                    6 => Poke::WheelAt(Point::new(size.0 * 0.6, axis_y), Point::new(40.0, 0.0)),
                    7 => Poke::Click(Point::new(size.0 * 0.7, size.1 * 0.45)),
                    _ => Poke::Key(Nav::Right),
                })
                .collect();
            Step { model: gives.then(|| (v(model_of(s)), next.map(v))), revision: *revision, size: *size, pokes }
        })
        .collect()
}

fn summary(l: &TimelineLayout) -> String {
    let lanes = l.placed.iter().map(|p| format!("{:?} {} {} {:?} {:?} {:?} {:?} {:?}", p.key, p.top, p.height, p.head, p.runs, p.live, p.edges, p.edge_at)).collect::<Vec<_>>().join("\n");
    format!("{:?} {:?} {:?} {:?} {}\n{lanes}\n{:?}\n{:?}\n{:?}", l.window, l.next_window, l.scale, l.geo, l.scroll, l.axis.marks, l.gaps.marks, l.playhead.marks)
}

fn targets(l: &TimelineLayout) -> Vec<Rect> {
    l.hit_rects().into_iter().filter(|(t, _)| matches!(t, TimelineTarget::Toggle(_) | TimelineTarget::Run(..))).map(|(_, r)| r).collect()
}

fn acted(a: &TimelineState, b: &TimelineState) -> Option<String> {
    (a.flipped != b.flipped).then(|| format!("toggled {:?} to {:?}", a.flipped, b.flipped))
}

fn timeline_kit<'a>(kit: &'a Kit, view: &'a dyn Fn(&TimelineLayout) -> String, refused: &'a [Refused<TimelineModel>], seed: u64) -> KeptKit<'a, Timeline> {
    KeptKit { cx: kit.cx(), frame: frame(), subject: subject(), fractions: &[0.0, 0.5, 1.0], layout: view, targets: &targets, acted: &acted, refused, seed }
}

#[test]
fn a_zoom_settles_the_same_however_often_the_panel_rebuilds() {
    let g = Gen { hour: 1231, lanes: Vec::new(), runs: Vec::new(), compact: false, trailing: false, gaps: Vec::new(), legend: false, open_groups: false };
    let changes = vec![
        (Change::Back(1), Vec::new()),
        (Change::Back(1), Vec::new()),
        (Change::Advance(1), Vec::new()),
        (Change::Back(1), Vec::new()),
        (Change::Advance(1), Vec::new()),
        (Change::Back(1), Vec::new()),
        (Change::Back(510), vec![5]),
    ];
    let kit = Kit::new();
    let refused = refused();
    for with_next in [false, true] {
        let check = timeline_kit(&kit, &summary, &refused, 14_565_162_555_785_960_933);
        let steps = steps_of(g.clone(), &changes, with_next, (240.0, 120.0));
        assert_eq!(kept_matches_full(&check, &steps).map(|_| ()), Ok(()), "with_next {with_next}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn kept_lanes_draw_the_same_scene_as_a_full_rebuild(g in arb_gen(), changes in arb_changes(), with_next in any::<bool>(), w in 240.0f32..900.0, h in 120.0f32..600.0, seed in any::<u64>()) {
        let kit = Kit::new();
        let refused = refused();
        let check = timeline_kit(&kit, &summary, &refused, seed);
        let steps = steps_of(g, &changes, with_next, (w, h));
        let result = kept_matches_full(&check, &steps);
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }

    #[test]
    fn any_model_at_any_size_lays_out_and_draws_the_same_bytes(g in arb_gen(), w in 1.0f32..1600.0, h in 1.0f32..1200.0, scroll in 0.0f32..2000.0) {
        let kit = Kit::new();
        let m = model_of(&g);
        let mut state = TimelineState::default();
        state.list.scroll = widget_core::Scroll::new(scroll);
        let body = Rect::new(0.0, 0.0, w, h);
        let a = draw_with(&kit, &kit.cx(), &m, None, &state, body);
        let b = draw_with(&kit, &kit.cx(), &m, None, &state, body);
        prop_assert_eq!(&a.patch, &b.patch);
    }

    #[test]
    fn nothing_after_the_displayed_hour_is_drawn_and_every_run_is_said(g in arb_gen(), w in 240.0f32..1400.0) {
        let kit = Kit::new();
        let m = model_of(&g);
        let d = draw(&kit, &m, w, 4000.0);
        let end = (m.hour + 1 - d.layout.origin) as f32;
        for p in &d.layout.placed {
            for mk in p.runs.iter().chain(&p.live) {
                if let Mark::Rect { rect, .. } = mk {
                    prop_assert!(rect.from.x1 <= end && rect.to.x1 <= end, "{:?} past the playhead {}", rect, end);
                }
            }
            let w = d.layout.window;
            let st = &kit.styles.timeline;
            let per_px = f64::from(w.hours()) / f64::from(d.layout.geo.plot.1 - d.layout.geo.plot.0);
            let slack = (f64::from(st.event_size + st.min_run) * 4.0 * per_px).ceil() as i32 + 1;
            let said: Vec<String> = reading(&d.layout, p.key.as_str()).into_iter().filter(|(f, _)| f.starts_with("run ")).map(|(f, _)| f).collect();
            for k in d.layout.index.runs(&p.key) {
                let f = crate::facts::run(&m, m.runs.row(k).unwrap()).unwrap();
                let end = f.end.map_or(m.hour + 1, |e| e + 1);
                let is_said = said.contains(&format!("run {}", f.id));
                if d.layout.scale.is_some() && f.start < w.end && end > w.start {
                    prop_assert!(is_said, "run {:?} of lane {:?} lies in the window {:?} and is not in the reading", f.id, p.key, w);
                }
                prop_assert!(!is_said || (f.start < w.end + slack && end > w.start - slack), "run {:?} of lane {:?} lies outside the window {:?} and is in the reading", f.id, p.key, w);
            }
        }
    }

    #[test]
    fn every_node_says_what_is_drawn_and_never_a_missing_reason(g in arb_gen()) {
        let kit = Kit::new();
        let m = model_of(&g);
        let d = draw(&kit, &m, 800.0, 4000.0);
        let nodes = d.scene.semantics();
        for p in &d.layout.placed {
            let lane = crate::facts::lane(&m.lanes, p.index);
            if let TextValue::Partial { reason: r, .. } | TextValue::NotRecorded(r) | TextValue::NotApplicable(r) | TextValue::Pending(r) = lane.name {
                prop_assert!(!p.spoken.2.contains(r.as_str()), "a reason is never spoken: {}", p.spoken.2);
            }
            if lane.kind != crate::Kind::Heading {
                prop_assert!(nodes.iter().any(|n| n.role == Role::ListItem && n.name == p.spoken.0));
            }
        }
        let points = nodes.iter().filter(|n| n.role == Role::Point).count();
        let drawn: usize = d.layout.placed.iter().map(|p| p.runs.iter().chain(&p.live).filter(|mk| matches!(mk, Mark::Node { .. })).count()).sum();
        prop_assert_eq!(points, drawn);
    }

    #[test]
    fn hit_testing_finds_the_lane_or_run_under_the_point(g in arb_gen()) {
        let kit = Kit::new();
        let m = model_of(&g);
        let d = draw(&kit, &m, 800.0, 600.0);
        let bottom = d.layout.geo.rows_top + d.layout.geo.viewport;
        for p in &d.layout.placed {
            let y = d.layout.geo.rows_top + p.top - d.layout.scroll + p.height * 0.5;
            if y >= bottom || y <= d.layout.geo.rows_top {
                continue;
            }
            let got = d.scene.hit(Point::new(d.layout.body.x0 + 2.0, y)).and_then(|k| d.picture.target(k));
            if p.kind == crate::Kind::Heading {
                prop_assert!(got.is_none(), "a heading is no target: {:?}", got);
            } else {
                prop_assert!(matches!(got, Some(Target::Body(ref t)) if t.lane() == &p.key), "lane {:?} gave {:?}", p.key, got);
            }
        }
    }

    #[test]
    fn no_hit_tooltip_or_node_of_a_run_covers_a_gap_hour(g in arb_gen()) {
        let kit = Kit::new();
        let m = model_of(&g);
        let d = draw(&kit, &m, 800.0, 4000.0);
        let l = &d.layout;
        for gap in crate::facts::gaps_over(&m.spec.0, m.hour, l.window.start, l.window.end) {
            let (gx0, gx1) = (l.x(gap.first.max(l.window.start)), l.x(gap.last.saturating_add(1).min(l.window.end)));
            if gx1 - gx0 < 3.0 {
                continue;
            }
            let mid = f32::midpoint(gx0, gx1);
            for p in &l.placed {
                for mk in p.runs.iter().chain(&p.live) {
                    if let Mark::Node { rect, .. } = mk {
                        let r = l.to_panel(p, *rect, true);
                        prop_assert!(!(r.x0 < mid && r.x1 > mid), "a run node covers the gap {:?}", gap);
                    }
                }
                let y = l.geo.rows_top + p.top - l.scroll + p.height * 0.5;
                if p.kind == crate::Kind::Heading || y >= l.geo.rows_top + l.geo.viewport {
                    continue;
                }
                let got = d.scene.hit(Point::new(mid, y)).and_then(|k| d.picture.target(k));
                prop_assert!(!matches!(got, Some(Target::Body(TimelineTarget::Run(..)))), "{:?} inside the gap {:?}", got, gap);
                if let Some(Target::Body(t @ TimelineTarget::Gap(..))) = got {
                    let tip = crate::tooltip(&m, l, &t).unwrap();
                    prop_assert!(tip.rows.iter().any(|r| r.label == widget_core::body::STATE_NOT_RECORDED && matches!(r.value, TipValue::Text(_))), "{:?}", tip.rows);
                }
            }
        }
    }

    #[test]
    fn any_delta_round_trips_through_bytes_and_reaches_the_next_model(a in arb_gen(), b in arb_gen()) {
        let (a, b) = (model_of(&a), model_of(&b));
        let d = a.diff(&b);
        let back = TimelineDelta::from_bytes(&d.to_bytes()).unwrap();
        prop_assert_eq!(&back, &d);
        let mut held = v(a);
        held.apply(&back).unwrap();
        prop_assert_eq!(&*held, &b);
        prop_assert_eq!(Valid::<TimelineModel>::read(&b.to_bytes()).unwrap().into_model(), b);
    }
}

#[test]
fn independent_facts_hold_on_the_kept_and_the_rebuilt_panel() {
    let kit = Kit::new();
    let refused = refused();
    let check = timeline_kit(&kit, &summary, &refused, 0);
    let size = (640.0, 240.0);
    let step = |m: TimelineModel, next: Option<TimelineModel>, pokes: Vec<Poke>| Step { model: Some((v(m), next.map(v))), revision: 0, size, pokes };
    let h = FIRST + 400 * DAY;
    let mut probe = panel(size);
    probe.set_model(v(wars(h)), None);
    probe.rebuild(&kit.cx(), Fades::NONE);
    let summer = probe.layout().unwrap().lane_rect(&probe.layout().unwrap().lines[1]).centre();
    let ends_at_hour = move |p: &Panel<Timeline>| {
        let l = p.layout().ok_or("no layout")?;
        let live = &l.placed(&RowKey::from("summer")).ok_or("no lane")?.live;
        let x1 = live.iter().find_map(|mk| if let Mark::Rect { rect, .. } = mk { Some(rect.from.x1) } else { None }).ok_or("no bar")?;
        if x1 == (h + 1 - l.origin) as f32 { Ok(()) } else { Err(format!("ends at {x1}")) }
    };
    let gap_partial = |p: &Panel<Timeline>| match p.drawn().into_iter().find(|d| &*d.subject == "slot" && d.fact == "run a").map(|d| d.shown) {
        Some(Shown::Exact) => Ok(()),
        other => Err(format!("{other:?}")),
    };
    let unchanged = |p: &Panel<Timeline>| if p.state().flipped.is_empty() { Ok(()) } else { Err("a click changed state".to_owned()) };
    let facts = [
        Expected { name: "an ongoing run ends at the displayed hour even when the next reading is far later", steps: vec![step(wars(h), Some(wars(h + YEAR)), Vec::new())], holds: &ends_at_hour },
        Expected { name: "a run through a recording gap draws plain", steps: vec![step(gapped(h, Since::Seen, Until::Seen), None, Vec::new())], holds: &gap_partial },
        Expected { name: "clicking a run keeps the lanes open", steps: vec![step(wars(h), None, Vec::new()), step(wars(h), None, vec![Poke::Click(summer)])], holds: &unchanged },
    ];
    assert_eq!(expected_facts_hold(&check, &facts), Ok(()));
}

#[test]
fn kinds_that_need_a_parent_refuse_a_parent_that_does_not_open() {
    let mut b = TimelineBuilder::new(FIRST + 10, FIRST);
    b.lane("a", text("A"));
    b.lane("b", text("B")).within("a");
    let r = b.build().unwrap_err();
    assert_eq!((r.row.as_ref().map(RowKey::as_str), r.column.as_deref()), (Some("b"), Some(col::PARENT)));
    let _ = (Color::TRANSPARENT, Arc::<str>::from("x"), kinds(FIRST + 200 * DAY));
}


#[test]
fn a_label_is_drawn_only_where_no_other_run_or_label_lies() {
    let kit = Kit::new();
    let mut b = TimelineBuilder::new(FIRST + 3 * YEAR, FIRST);
    b.lane("s", text("Galdor"));
    b.run("s", "bond", FIRST + 30 * DAY, Some(FIRST + 2 * YEAR)).label(text("Puppet"));
    b.event("s", "released", FIRST + 2 * YEAR).label(text("Released"));
    b.lane("t", text("Ilvany"));
    b.run("t", "long", FIRST, None).label(text("Dominion"));
    b.run("t", "inner", FIRST + 100 * DAY, Some(FIRST + 120 * DAY)).label(text("Inner"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 200.0);
    let labels = |lane: &str| reading(&d.layout, lane).into_iter().filter(|(f, _)| f.starts_with("label ")).map(|(f, _)| f).collect::<Vec<_>>();
    assert_eq!(labels("s"), vec!["label bond".to_owned()], "the run's name sits inside it, clear of the event at its end; an event is a mark whose name is in its hover");
    assert!(labels("t").is_empty(), "a name inside the long run would lie over the inner run, and the inner run's after it would lie on the long run: {:?}", labels("t"));
    for p in &d.layout.placed {
        let marks: Vec<&Mark> = p.runs.iter().chain(&p.live).collect();
        let spans: Vec<(usize, f32, f32)> = marks.iter().enumerate().filter_map(|(i, mk)| match mk {
            Mark::Rect { rect, .. } => Some((i, rect.from.x0, rect.from.x1)),
            Mark::Line { ends, width, .. } => Some((i, ends.from.0.x.min(ends.from.1.x) - width / 2.0, ends.from.0.x.max(ends.from.1.x) + width / 2.0)),
            _ => None,
        }).map(|(i, a, b)| { let r = d.layout.to_panel(p, Rect::new(a, 0.0, b, 0.0), true); (i, r.x0, r.x1) }).collect();
        for (i, mk) in marks.iter().enumerate() {
            let Mark::Text { origin, text, .. } = mk else { continue };
            let at = d.layout.to_panel(p, Rect::new(origin.from.x, 0.0, origin.from.x, 0.0), true).x0;
            let (x0, x1) = (at + text.glyphs.first().map_or(0, |g| g.x) as f32, at + text.glyphs.first().map_or(0, |g| g.x) as f32 + text.width);
            let owner = marks[..i].iter().rposition(|mk| matches!(mk, Mark::Own(Some(_)))).unwrap_or(0);
            for &(j, a, b) in &spans {
                assert!((owner..i).contains(&j) || b <= x0 || a >= x1, "a label in lane {} lies over another run: label {x0}..{x1}, run {a}..{b}", p.key.as_str());
            }
        }
    }
}

#[test]
fn the_open_runs_are_indexed_so_a_close_finds_its_run_without_a_scan() {
    use crate::model::{R, RUNS, TimelineBuilder, TimelineDelta, run_key, tag, UNTILS, Until};
    use widget_core::model::{LogDelta, Row};
    let mut b = TimelineBuilder::new(40, 0);
    b.lane("a", TextValue::from_option(Some("A"), Reason::new("no name").unwrap()));
    b.run("a", "1", 0, Some(5));
    b.run("a", "2", 10, None);
    b.run("a", "3", 20, None);
    let mut model = b.build().unwrap();
    let open = |m: &crate::model::TimelineModel| m.open_runs().map(|r| r.key.clone()).collect::<Vec<_>>();
    assert_eq!(open(&model), vec![run_key("a", "2"), run_key("a", "3")]);
    let mut cells = vec![Cell::Empty; RUNS.len()];
    cells[R::Lane.at()] = Cell::Key(RowKey::from("a"));
    cells[R::Start.at()] = Cell::Int(41);
    cells[R::Shape.at()] = Cell::Int(tag(crate::model::SHAPES, &crate::model::Shape::Bar));
    cells[R::Since.at()] = Cell::Int(tag(crate::model::SINCES, &crate::model::Since::Seen));
    cells[R::Until.at()] = Cell::Int(tag(UNTILS, &Until::Seen));
    let runs = LogDelta { appended: vec![Row { key: run_key("a", "4"), cells: cells.into() }], cells: vec![(run_key("a", "2"), u32::try_from(R::End.at()).unwrap(), Cell::Int(39))], ..LogDelta::default() };
    model.apply(&TimelineDelta { hour: Some(41), runs, ..TimelineDelta::default() }).unwrap();
    assert_eq!(open(&model), vec![run_key("a", "3"), run_key("a", "4")], "a closed run leaves the index and an appended open run joins it");
    let back = Valid::<crate::model::TimelineModel>::read(&model.to_bytes()).unwrap();
    assert_eq!(open(&back), open(&model), "a decoded model holds the same index");
}

#[test]
fn a_gap_step_validates_only_the_changed_gap_without_cloning_the_model() {
    let hour = FIRST + 2_000;
    let mut b = TimelineBuilder::new(hour, FIRST);
    for k in 0..100 {
        b.gap(FIRST + 10 * k, Some(FIRST + 10 * k + 2), crate::Darkness::Gap, reason("Not read"));
    }
    b.lane("winter", text("Winter War"));
    b.run("winter", "w", FIRST + 5, None).label(text("Winter War"));
    let mut m = v(b.build().unwrap().into_model());
    crate::model::CLONES.with(|c| c.set(0));
    let mut spec = m.spec.0.clone();
    spec.gaps.push(crate::Gap { first: hour + 1, last: None, kind: crate::Darkness::Blind, reason: reason("Not read") });
    m.apply(&TimelineDelta { hour: Some(hour + 1), spec: Some(spec.clone()), ..TimelineDelta::default() }).unwrap();
    spec.gaps.last_mut().unwrap().last = Some(hour + 1);
    m.apply(&TimelineDelta { hour: Some(hour + 2), spec: Some(spec), ..TimelineDelta::default() }).unwrap();
    assert_eq!(crate::model::CLONES.with(std::cell::Cell::get), 0, "opening and closing a gap clones no part of the model");
    let mut spec = m.spec.0.clone();
    spec.gaps[3].last = Some(FIRST + 4_000);
    assert!(m.apply(&TimelineDelta { spec: Some(spec), ..TimelineDelta::default() }).is_err(), "an edit to an earlier gap is still checked");
    use crate::model::{KINDS, Kind, L, LANES, R, UNTILS, Until, run_key, tag};
    use widget_core::model::{LogDelta, Row, TableDelta};
    let mut b = TimelineBuilder::new(hour, FIRST);
    for k in 0..100 {
        b.gap(FIRST + 10 * k, Some(FIRST + 10 * k + 2), crate::Darkness::Gap, reason("Not read"));
    }
    b.lane("a", text("Pairs"));
    for i in 0..1_500 {
        b.run("a", &format!("r{i}"), FIRST + 1_100, None).label(text("Pair"));
    }
    let mut m = v(b.build().unwrap().into_model());
    let mut lane = vec![Cell::Empty; LANES.len()];
    lane[L::Name.at()] = Cell::Text(text("New"));
    lane[L::Kind.at()] = Cell::Int(tag(KINDS, &Kind::Lane));
    let mut run = vec![Cell::Empty; crate::model::RUNS.len()];
    run[R::Lane.at()] = Cell::Key(RowKey::from("b"));
    run[R::Start.at()] = Cell::Int(i64::from(hour + 1));
    run[R::Shape.at()] = Cell::Int(tag(crate::model::SHAPES, &crate::model::Shape::Bar));
    run[R::Since.at()] = Cell::Int(tag(crate::model::SINCES, &crate::model::Since::Seen));
    run[R::Until.at()] = Cell::Int(tag(UNTILS, &Until::Seen));
    let end = u32::try_from(R::End.at()).unwrap();
    let until = u32::try_from(R::Until.at()).unwrap();
    let cells = (0..1_500).flat_map(|i| [(run_key("a", &format!("r{i}")), end, Cell::Int(i64::from(hour))), (run_key("a", &format!("r{i}")), until, Cell::Int(tag(UNTILS, &Until::Unseen)))]).collect();
    let gaps = crate::GapStep { tail: None, appended: vec![crate::Gap { first: hour + 1, last: None, kind: crate::Darkness::Blind, reason: reason("Not read") }] };
    let delta = TimelineDelta { hour: Some(hour + 1), gaps, lanes: TableDelta { inserted: vec![Row { key: RowKey::from("b"), cells: lane.into() }], ..TableDelta::default() }, runs: LogDelta { appended: vec![Row { key: run_key("b", "n"), cells: run.into() }], cells, ..LogDelta::default() }, ..TimelineDelta::default() };
    crate::model::CLONES.with(|c| c.set(0));
    crate::model::EDITS.with(|c| c.set(0));
    m.apply(&delta).unwrap();
    assert_eq!(crate::model::CLONES.with(std::cell::Cell::get), 0, "a gap that closes 1,500 runs while a lane is introduced clones no part of the model");
    let edits = crate::model::EDITS.with(std::cell::Cell::get);
    assert!(edits <= 3_000, "it applies each run's two edits once, not against every row: {edits}");
    assert_eq!((m.spec.0.gaps.len(), m.open_runs().count(), m.lanes.len()), (101, 1, 2));
    assert_eq!(TimelineDelta::from_bytes(&delta.to_bytes()).unwrap(), delta, "the gap step survives the codec");
}

#[test]
fn group_header_spans_plot_and_long_lane_labels_expand_or_ellipsize_with_full_accessible_name() {
    let kit = Kit::new();
    let group_name = "National Statistics and Indicators";
    let lane_name = "Ruritanian Timber & Guild Merchants";
    let very_long = "Extraordinarily Long Special Project Engineering Directorate Name";
    let mut b = TimelineBuilder::new(FIRST + 400, FIRST);
    b.group("grp", text(group_name)).opens(true);
    b.lane("child", text(lane_name)).within("grp");
    b.run("child", "r1", FIRST, Some(FIRST + 200)).label(text(lane_name));
    b.lane("long", text(very_long)).within("grp");
    b.run("long", "r2", FIRST, Some(FIRST + 200)).label(text(very_long));
    let m = b.build().unwrap().into_model();

    let d = draw(&kit, &m, 420.0, 260.0);
    let grp = d.layout.placed.iter().find(|p| p.key == RowKey::from("grp")).unwrap();
    let grp_text: String = grp
        .head
        .iter()
        .find_map(|mk| match mk {
            crate::Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
            _ => None,
        })
        .expect("group header drawn");
    assert_eq!(grp_text, group_name, "run-less group header should span past label column without clipping");
    assert!(d.layout.geo.label.1 - d.layout.geo.label.0 > 180.0, "label column should expand into available room");

    let long_row = d.layout.placed.iter().find(|p| p.key == RowKey::from("long")).unwrap();
    let drawn_long: String = long_row
        .head
        .iter()
        .find_map(|mk| match mk {
            crate::Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
            _ => None,
        })
        .expect("long lane drawn");
    assert!(drawn_long.ends_with('\u{2026}'), "overflowing lane label should end in ellipsis: {drawn_long:?}");
    assert_eq!(drawn_long.matches('\u{2026}').count(), 1);
    assert!(very_long.starts_with(drawn_long.trim_end_matches('\u{2026}')), "drawn prefix matches start: {drawn_long:?}");
    let node = d
        .scene
        .semantics()
        .into_iter()
        .find(|n| n.role == Role::ListItem && n.name == very_long)
        .expect("full lane name is the accessible name");
    assert_eq!(node.name, very_long);
    let tip = crate::tooltip(&m, &d.layout, &TimelineTarget::Lane(RowKey::from("long"))).unwrap();
    assert_eq!(tip.title, very_long);

    let mut b = TimelineBuilder::new(FIRST + 400, FIRST);
    b.lane("long", text(very_long)).flag(widget_core::Art::new(format!("{}LNG", widget_core::art::FLAG_PREFIX), "LNG"));
    b.run("long", "r2", FIRST, Some(FIRST + 200)).label(text(very_long));
    let flagged = b.build().unwrap().into_model();
    let d = draw(&kit, &flagged, 420.0, 260.0);
    let row = d.layout.placed.iter().find(|p| p.key == RowKey::from("long")).unwrap();
    let drawn: Vec<String> = row.head.iter().filter_map(|mk| match mk {
        crate::Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
        _ => None,
    }).collect();
    assert!(drawn.iter().filter(|t| t.chars().any(char::is_alphabetic)).all(|t| widget_core::testing::beside_flag(t, very_long)), "a country lane whose name does not fit whole beside its flag is cut after a word, never mid-word: {drawn:?}");
    assert!(d.scene.semantics().into_iter().any(|n| n.role == Role::ListItem && n.name == very_long), "and its whole name is still spoken");
}

#[test]
fn an_event_is_a_diamond_the_axis_starts_just_before_the_first_bar_and_a_tone_lightens_an_open_run() {
    let kit = Kit::new();
    let start = FIRST + 2 * YEAR + 40 * DAY;
    let mut b = TimelineBuilder::new(FIRST + 3 * YEAR, FIRST);
    b.group("war", text("Winter War")).opens(true).sub(text("Arvenia")).sub_icon(Art::new("idea:0", "GFX_arvenia"));
    b.lane("member", text("Belmont")).within("war");
    b.run("war", "war", start, None).label(text("Winter War")).paint(Paint::Series(0));
    b.event("war", "fall", start + 100 * DAY).label(text("Belmont capitulated"));
    b.run("member", "lead", start, None).label(text("Leader")).paint(Paint::Series(0)).tone(crate::Tone::Light);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 200.0);
    let inset = d.layout.x(start) - d.layout.geo.plot.0;
    assert!(d.layout.window.start > FIRST && (kit.styles.timeline.event_size - 1.0..=kit.styles.timeline.event_size + 1.0).contains(&inset), "the axis starts a point mark's width before the first bar, not at the recording's first hour: {inset} px in");
    let war = d.layout.placed(&RowKey::from("war")).unwrap();
    assert_eq!(war.points.len(), 1, "the capitulation is one diamond on the war's row");
    assert!(matches!(war.points[0].marks.as_slice(), [Mark::Own(Some(TimelineTarget::Run(..))), Mark::Diamond { .. }]), "the diamond is the event's own hit");
    let rule = war.live.iter().find_map(|mk| if let Mark::Rect { ink, rect, .. } = mk { Some((*ink, rect.from.height())) } else { None }).unwrap();
    assert_eq!(rule.0, Paint::Series(0).resolve(&kit.tokens), "a group's painted run keeps its colour");
    assert!(rule.1 < kit.styles.timeline.bar_height, "and draws as a rule thinner than a lane's bar");
    let member = d.layout.placed(&RowKey::from("member")).unwrap();
    let ink = member.live.iter().find_map(|mk| if let Mark::Rect { ink, .. } = mk { Some(*ink) } else { None }).unwrap();
    assert!(ink.a() < Paint::Series(0).resolve(&kit.tokens).a(), "a light tone draws an open run lighter");
    let tip = crate::tooltip(&m, &d.layout, &TimelineTarget::Run(RowKey::from("war"), run_key("war", "fall"))).unwrap();
    assert_eq!(tip.title, "Belmont capitulated");
    assert!(war.head.iter().any(|mk| matches!(mk, Mark::Art { art, .. } if &*art.handle == "idea:0")), "the second line leads with its icon");
    let step = d.layout.axis_step.map(|(_, s)| s).unwrap();
    let ticks: Vec<String> = crate::axis::ticks(d.layout.window, step, d.layout.geo.plot, (false, false), &kit.cx()).into_iter().map(|t| t.text).collect();
    assert!(ticks.iter().any(|t| t == "Apr" || t == "Jul" || t == "Oct"), "under three years the axis marks quarters: {ticks:?}");
}

#[test]
fn a_compact_five_year_timeline_keeps_a_year_label_for_each_year_it_has_room_for() {
    let kit = Kit::new();
    let mut b = TimelineBuilder::new(FIRST + 5 * YEAR, FIRST);
    b.lane("law", text("Conscription"));
    b.run("law", "volunteer", FIRST, None).label(text("Volunteer Only")).paint(Paint::Series(0));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 340.0, 220.0);
    assert!(d.layout.geo.compact, "a 340 px timeline lays out compact");
    let step = d.layout.axis_step.map(|(_, s)| s).unwrap();
    let labelled: Vec<String> = crate::axis::ticks(d.layout.window, step, d.layout.geo.plot, (true, false), &kit.cx()).into_iter().filter(|t| t.labelled).map(|t| t.text).collect();
    assert!(labelled.len() >= 3, "a five-year span keeps enough short year labels to read the span at 340 px, not one: step {step:?}, {labelled:?}");
    let chip = d.layout.chip.as_ref().expect("the playhead lies in the window");
    let year = game_base::calendar::game_date(m.hour).unwrap().year.to_string();
    assert!(chip.date.label.ends_with(&year), "a compact chip still carries its year, {year}: {:?}", chip.date.label);
}

#[test]
fn a_group_says_its_count_on_its_title_line_and_a_heading_never_ends_the_view_alone() {
    let kit = Kit::new();
    let st = &kit.styles.timeline;
    let mut b = TimelineBuilder::new(FIRST + YEAR, FIRST);
    b.group("uk", text("United Kingdom")).opens(true).sub(text("4 subjects"));
    b.lane("aus", text("Australia")).within("uk").sub(text("Since 1936"));
    b.run("aus", "r", FIRST, None);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 240.0);
    let uk = d.layout.placed(&RowKey::from("uk")).unwrap();
    assert_eq!(uk.height, st.lane_height_compact, "a group head is one line");
    let lines: Vec<(String, f32)> = uk.head.iter().filter_map(|mk| match mk {
        Mark::Text { text, origin, .. } => Some((text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect(), origin.from.x)),
        _ => None,
    }).collect();
    assert!(matches!(lines.as_slice(), [(name, a), (count, b)] if name == "United Kingdom" && count == "4 subjects" && b > a), "the count follows the name on its line: {lines:?}");
    let flag = |tag: &str| Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
    let mut b = TimelineBuilder::new(FIRST + YEAR, FIRST);
    b.group("war", text("Civil war in Nationalist Arvenia")).opens(true).flag(flag("ARV")).pair(text("Free Arvenian Republic"), Some(flag("FAR"))).sub(text("Won by Nationalist Arvenia \u{b7} 3 sides"));
    b.run("war", "r", FIRST, Some(FIRST + 100 * DAY));
    b.lane("side", text("Arvenia")).within("war");
    b.run("side", "r", FIRST, Some(FIRST + 100 * DAY));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 560.0, 240.0);
    assert_eq!(d.layout.placed(&RowKey::from("war")).unwrap().height, st.lane_height, "a group whose detail would starve the plot keeps it on a second line");
    assert!(d.layout.geo.plot.1 - d.layout.geo.plot.0 >= kit.styles.frame.time_plot_least, "{:?}", d.layout.geo.plot);

    let mut b = TimelineBuilder::new(FIRST + YEAR, FIRST);
    b.group("pacts", text("Military Access")).opens(true);
    for i in 0..12 {
        b.heading(&format!("h{i}"), text("Outgoing")).within("pacts");
        b.lane(&format!("l{i}"), text("Greater Italy")).within("pacts");
        b.run(&format!("l{i}"), "r", FIRST, None);
    }
    let m = b.build().unwrap().into_model();
    for h in (120..=420).step_by(3).map(|h| h as f32) {
        let d = draw(&kit, &m, 640.0, h);
        assert!(d.layout.placed.last().is_none_or(|p| p.kind != crate::model::Kind::Heading), "at {h} px tall a heading is never the last row drawn, apart from its first row");
    }
}

#[test]
fn a_run_label_that_repeats_its_title_is_left_out_and_one_inside_a_bar_is_whole_or_cut_after_a_word() {
    let kit = Kit::new();
    let said = |p: &crate::layout::Placed| -> Vec<String> {
        p.runs.iter().chain(&p.live).filter_map(|mk| match mk {
            Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
            _ => None,
        }).collect()
    };
    let mut b = TimelineBuilder::new(FIRST + 2 * YEAR, FIRST);
    b.group("access", text("Military Access")).opens(true);
    b.lane("ita", text("Greater Italy")).within("access");
    b.run("ita", "r", FIRST, None).label(text("Military Access"));
    b.lane("spirit", text("National Recovery"));
    b.run("spirit", "r", FIRST, None).label(text("National Recovery"));
    b.lane("law", text("Economy Law"));
    b.run("law", "r", FIRST, None).label(text("Civilian Economy"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 900.0, 300.0);
    assert!(said(d.layout.placed(&RowKey::from("ita")).unwrap()).is_empty(), "a bar under its group's own name does not repeat it");
    assert!(said(d.layout.placed(&RowKey::from("spirit")).unwrap()).is_empty(), "a bar beside its lane's own name does not repeat it");
    assert_eq!(said(d.layout.placed(&RowKey::from("law")).unwrap()), ["Civilian Economy"], "a label that adds a name stays");

    let label = "Widen the Coastal Salt Trade";
    let mut b = TimelineBuilder::new(FIRST + 6 * YEAR, FIRST);
    b.lane("x", text("Spirit"));
    b.run("x", "long", FIRST, Some(FIRST + 5 * YEAR)).label(text("Long Spirit"));
    b.run("x", "r", FIRST + 5 * YEAR + 10 * DAY, None).label(text(label));
    let m = b.build().unwrap().into_model();
    let mut cut = 0;
    for w in (380..=1400).step_by(20).map(|w| w as f32) {
        let d = draw(&kit, &m, w, 200.0);
        for text in said(d.layout.placed(&RowKey::from("x")).unwrap()).into_iter().filter(|t| t != "Long Spirit") {
            let kept = text.strip_suffix('\u{2026}');
            cut += usize::from(kept.is_some());
            assert!(text == label || kept.is_some_and(|k| label.strip_prefix(k).is_some_and(|rest| rest.starts_with(' '))), "at {w} px an inside label is whole or cut after a word, never a stub like {text:?}");
        }
    }
    assert!(cut > 0, "some width cuts the label after a word");
}

#[test]
fn a_timeline_fits_its_window_to_its_runs_with_whole_marks_at_both_ends_and_names_each_year() {
    let kit = Kit::new();
    let now = FIRST + 6 * YEAR;
    let mut b = TimelineBuilder::new(now, FIRST);
    b.lane("war", text("Short War"));
    b.event("war", "start", FIRST);
    b.run("war", "a", FIRST + 200 * DAY, Some(FIRST + 500 * DAY)).label(text("Fighting"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 560.0, 220.0);
    let l = &d.layout;
    assert!(l.window.end < now && l.window.end > FIRST + 500 * DAY, "the runs ended years before the playhead, so the window ends just after them: {:?}", l.window);
    assert!(l.chip.is_none(), "the playhead lies past the window and draws no chip");
    let war = l.placed(&RowKey::from("war")).unwrap();
    let point = war.points.first().expect("the opening event is a point");
    let x = l.to_panel(war, Rect::new(point.at, 0.0, point.at, 0.0), true).x0;
    let half = kit.styles.timeline.event_size * std::f32::consts::FRAC_1_SQRT_2;
    assert!(x - half >= l.geo.plot.0, "an event at the recording's first hour draws whole, never clipped to a chevron: centre {x}, half {half}, plot from {}", l.geo.plot.0);

    let mut b = TimelineBuilder::new(FIRST + 5 * YEAR, FIRST);
    b.lane("law", text("Conscription"));
    b.run("law", "volunteer", FIRST, None).label(text("Volunteer Only"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 560.0, 220.0);
    let step = d.layout.axis_step.map(|(_, s)| s).unwrap();
    let labelled: Vec<String> = crate::axis::ticks(d.layout.window, step, d.layout.geo.plot, (false, false), &kit.cx()).into_iter().filter(|t| t.labelled).map(|t| t.text).collect();
    for year in 1936..=1940 {
        assert!(labelled.contains(&year.to_string()), "a five-year span at the default width names its first year and each year after it: {labelled:?}");
    }
}

#[test]
fn no_two_keyed_colours_one_timeline_draws_look_alike_and_each_run_is_drawn_in_its_key() {
    let kit = Kit::new();
    let apart = |a: Color, b: Color| scene_style::series_apart(scene_style::Srgb8::new(a.r(), a.g(), a.b()), scene_style::Srgb8::new(b.r(), b.g(), b.b()));
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    for (k, name, slot) in [("a", "Puppet", 0u8), ("b", "Dominion", 2), ("c", "Colony", 8)] {
        b.lane(k, text(name));
        b.run(k, "r", FIRST + 10 * DAY, None).label(text(name)).paint(Paint::Series(slot));
        b.legend(text(name), Some(Paint::Series(slot)));
    }
    let d = draw(&kit, &b.build().unwrap().into_model(), 640.0, 240.0);
    let keyed: Vec<(String, Color)> = d.layout.legend.as_ref().expect("a key").1.iter().map(|e| (e.label.clone(), e.colour)).collect();
    assert_eq!(keyed.len(), 3, "{keyed:?}");
    for (n, (a, ca)) in keyed.iter().enumerate() {
        assert!(keyed[n + 1..].iter().all(|(_, cb)| apart(*ca, *cb)), "{a} looks like another key: {keyed:?}");
    }
    let inks: Vec<Color> = d.layout.placed.iter().flat_map(|p| p.runs.iter().chain(&p.live)).filter_map(|m| if let Mark::Rect { ink, .. } = m { Some(ink.with_alpha(1.0)) } else { None }).collect();
    assert!(keyed.iter().all(|(_, c)| inks.contains(&c.with_alpha(1.0))), "each run is drawn in its key's colour: {keyed:?} {inks:?}");
}

#[test]
fn lane_names_and_pair_names_beside_flags_show_whole_together_or_leave_their_flags_alone() {
    let kit = Kit::new();
    let flag = |tag: &str| Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    b.lane("a", text("Civil war in Arvenia")).flag(flag("ARV")).pair(text("Arvenia"), Some(flag("ARW")));
    b.lane("b", text("Civil war in the Grand Duchy of the Western Marches")).flag(flag("GDW")).pair(text("Grand Duchy of the Western Marches"), Some(flag("GDX")));
    for k in ["a", "b"] {
        b.run(k, "r", FIRST + 10 * DAY, Some(FIRST + 100 * DAY)).label(text("War"));
    }
    let m = b.build().unwrap().into_model();
    let whole = ["Civil war in Arvenia", "Civil war in the Grand Duchy of the Western Marches", "Arvenia", "Grand Duchy of the Western Marches"];
    let cx = kit.cx();
    let (mut named, mut bare) = (0, 0);
    for w in [1800.0, 1400.0, 900.0, 640.0, 480.0] {
        let d = draw_with(&kit, &cx, &m, None, &TimelineState::default(), Rect::new(0.0, 0.0, w, 200.0));
        let said = |k: &str| -> Vec<String> {
            d.layout.placed(&RowKey::from(k)).unwrap().head.iter().filter_map(|mk| match mk {
                Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()),
                _ => None,
            }).filter(|t| t.chars().any(char::is_alphabetic)).collect()
        };
        let (a, b) = (said("a"), said("b"));
        assert!(a.iter().chain(&b).all(|t| whole.iter().any(|n| widget_core::testing::beside_flag(t, n))), "at {w} px every name beside a flag is whole or cut after a word: {a:?} {b:?}");
        assert_eq!(a.is_empty(), b.is_empty(), "at {w} px the lanes are named together or show their flags alone together: {a:?} {b:?}");
        if a.is_empty() { bare += 1 } else { named += 1 }
    }
    assert!(named > 0, "a wide timeline names its flags: {named} named, {bare} alone");
    let unnamed = draw_with(&kit, &kit.cx().naming(false), &m, None, &TimelineState::default(), Rect::new(0.0, 0.0, 1800.0, 200.0));
    assert!(unnamed.layout.placed.iter().all(|p| p.head.iter().all(|mk| !matches!(mk, Mark::Text { text, .. } if text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).any(char::is_alphabetic)))), "with country names off the flags stand alone however wide the timeline");
}

#[test]
fn two_sides_the_game_paints_alike_are_told_apart_by_stripes_on_the_later_ones_runs_and_key() {
    let kit = Kit::new();
    let red = |rgb: u32| Paint::Recorded(scene_marks::Color::hex(rgb));
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    b.legend(text("Arvenia"), Some(red(0xc0_2020)));
    b.legend(text("Belmont"), Some(red(0xc4_2424)));
    b.legend(text("Cordia"), Some(red(0x20_60c0)));
    for (lane, paint) in [("a", red(0xc0_2020)), ("b", red(0xc4_2424)), ("c", red(0x20_60c0))] {
        b.lane(lane, text("Sky over Marrowfen"));
        b.run(lane, "r", FIRST + 10 * DAY, Some(FIRST + 200 * DAY)).label(text("Held")).paint(paint);
    }
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 900.0, 300.0);
    let striped = |k: &str| d.layout.placed(&RowKey::from(k)).unwrap().runs.iter().any(|mk| matches!(mk, Mark::Stripes { .. }));
    assert!(!striped("a"), "the first of two look-alike sides keeps its plain fill");
    assert!(striped("b"), "the later one is striped, so the two read apart without colour");
    assert!(!striped("c"), "a side whose colour stands apart stays plain");
    let per_px = 1.0 / crate::window::hours_px(d.layout.window, d.layout.geo.plot) as f32;
    let runs = &d.layout.placed(&RowKey::from("b")).unwrap().runs;
    let label = runs.iter().find_map(|mk| match mk {
        Mark::Text { origin, text, .. } if text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>() == "Held" => Some((origin.from.x + text.glyphs[0].x as f32 * per_px, origin.from.x + (text.glyphs[0].x as f32 + text.width) * per_px)),
        _ => None,
    }).expect("the later side's run carries its label inside");
    let stripes: Vec<Rect> = runs.iter().filter_map(|mk| if let Mark::Stripes { rect, .. } = mk { Some(rect.from) } else { None }).collect();
    assert!(stripes.iter().all(|r| r.x1 <= label.0 || r.x0 >= label.1), "the stripes stop clear of the label's box, so the label reads on the plain fill: {stripes:?} against {label:?}");
    assert!(stripes.iter().any(|r| r.x0 >= label.1), "and stripe the rest of the run");
    let keys = crate::layout::legend_entries(&m, &d.layout.series, &d.layout.alike, &kit.cx());
    let pattern = |label: &str| keys.iter().find(|e| e.label == label).map(|e| e.pattern);
    assert_eq!((pattern("Arvenia"), pattern("Belmont"), pattern("Cordia")), (Some(widget_core::paint::Pattern::Solid), Some(widget_core::paint::Pattern::Striped), Some(widget_core::paint::Pattern::Solid)), "the key shows the stripes beside the later side's name");
}

#[test]
fn war_titles_beside_their_flags_take_the_plots_spare_room_and_show_whole_at_the_default_size() {
    let kit = Kit::new();
    let flag = |tag: &str| Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
    let titles = ["Civil war in Arvenia", "Civil war in Free Belmont", "Civil war in Nationalist Cordia"];
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    for (i, t) in titles.iter().enumerate() {
        let k = i.to_string();
        b.lane(&k, text(t)).flag(flag(&format!("A{i}"))).pair(text("Rebels"), Some(flag(&format!("B{i}")))).sub(text("Won by Arvenia · 2 sides"));
        b.run(&k, "r", FIRST + 10 * DAY, Some(FIRST + 100 * DAY)).label(text("War"));
    }
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 540.0, 300.0);
    for (i, t) in titles.iter().enumerate() {
        let said: Vec<String> = d.layout.placed(&RowKey::from(i.to_string().as_str())).unwrap().head.iter().filter_map(|mk| match mk {
            Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()),
            _ => None,
        }).collect();
        assert!(said.iter().any(|s| s == t), "at the default size {t:?} shows whole: {said:?}");
    }
    assert!(d.layout.geo.plot.1 - d.layout.geo.plot.0 > 200.0, "and the plot keeps room to read: {:?}", d.layout.geo.plot);
}

#[test]
fn a_compact_timeline_names_its_flags_by_their_unique_prefix_while_the_plot_keeps_its_share() {
    let kit = Kit::new();
    let st = &kit.styles.timeline;
    let flag = |tag: &str| Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    for (i, t) in ["Civil war in Arvenia", "Civil war in Free Belmont"].iter().enumerate() {
        let k = i.to_string();
        b.lane(&k, text(t)).flag(flag(&format!("A{i}"))).pair(text("Rebels"), Some(flag(&format!("B{i}"))));
        b.run(&k, "r", FIRST + 10 * DAY, Some(FIRST + 100 * DAY)).label(text("War"));
    }
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 330.0, 220.0);
    assert!(d.layout.geo.compact, "330 points is the compact size");
    for k in ["0", "1"] {
        let said: Vec<String> = d.layout.placed(&RowKey::from(k)).unwrap().head.iter().filter_map(|mk| match mk {
            Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()),
            _ => None,
        }).filter(|t| t.chars().any(char::is_alphabetic)).collect();
        assert!(said.iter().all(|t| ["Civil war in Arvenia", "Civil war in Free Belmont", "Rebels"].iter().any(|n| widget_core::testing::beside_flag(t, n))), "at the compact size lane {k} shows whole names or prefixes cut after a word: {said:?}");
    }
    let frame = &kit.styles.frame;
    let share = frame.named_time_plot_least.min((330.0 * frame.plot_least_ratio).floor()).max(frame.time_plot_least);
    assert!(d.layout.geo.plot.1 - d.layout.geo.plot.0 >= share - st.plot_gap - 1.0, "and the plot keeps its share: {:?}", d.layout.geo.plot);
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    b.group("axis", text("Axis")).opens(true).flag(flag("GER"));
    b.run("axis", "r", FIRST + 10 * DAY, None).label(text("Axis"));
    for (k, name) in [("ger", "German Reich"), ("boh", "Protektorat B\u{f6}hmen-M\u{e4}hren")] {
        b.lane(k, text(name)).within("axis").flag(flag(&k.to_uppercase()));
        b.run(k, "r", FIRST + 10 * DAY, None).label(text("Member"));
    }
    let factions = b.build().unwrap().into_model();
    let d = draw(&kit, &factions, 330.0, 220.0);
    let said = |k: &str| -> Vec<String> { d.layout.placed(&RowKey::from(k)).unwrap().head.iter().filter_map(|mk| match mk { Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()), _ => None }).collect() };
    assert!(said("ger").iter().all(|t| widget_core::testing::beside_flag(t, "German Reich")) && said("boh").iter().all(|t| widget_core::testing::beside_flag(t, "Protektorat B\u{f6}hmen-M\u{e4}hren")), "member countries keep a prefix that tells them apart, or their flags alone: {:?} {:?}", said("ger"), said("boh"));
    assert!(said("axis").iter().any(|t| t == "Axis"), "and an alliance under its leader's flag keeps its own name, which no flag says: {:?}", said("axis"));
    let members = [("ger", "German Reich"), ("ita", "Greater Italy"), ("bal", "Balkan Legionary State"), ("can", "Dominion of Canada"), ("ind", "Dominion of India"), ("hun", "Kingdom of Hungary"), ("yug", "Kingdom of Yugoslavia")];
    let mut b = TimelineBuilder::new(FIRST + 400 * DAY, FIRST);
    b.group("axis", text("Axis")).opens(true).flag(flag("GER")).detail("faction", "axis");
    b.run("axis", "r", FIRST + 10 * DAY, None).label(text("Axis"));
    for (k, name) in members {
        b.lane(k, text(name)).within("axis").flag(flag(&k.to_uppercase())).detail("country", k);
        b.run(k, "r", FIRST + 10 * DAY, None).label(text("Member"));
    }
    let factions = b.build().unwrap().into_model();
    let d = draw(&kit, &factions, 317.0, 400.0);
    let said = |k: &str| -> Vec<String> { d.layout.placed(&RowKey::from(k)).unwrap().head.iter().filter_map(|mk| match mk { Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()), _ => None }).filter(|t| t.chars().any(char::is_alphabetic)).collect() };
    for (k, name) in members {
        assert!(said(k).iter().all(|t| widget_core::testing::beside_flag(t, name)), "{name} shows a prefix that tells it apart or its flag alone: {:?}", said(k));
    }
    assert!(["ger", "ita", "bal"].iter().all(|k| !said(k).is_empty()), "a member whose prefix fits keeps it though another member's longer prefix does not fit, so the plot's room past its share goes to the names first: {:?} {:?} {:?}", said("ger"), said("ita"), said("bal"));

    let with_members = |count| {
        let mut b = TimelineBuilder::new(FIRST, FIRST);
        b.group("first", text("First")).opens(true).flag(flag("A"));
        b.run("first", "r", FIRST, None);
        for i in 0..count {
            let k = i.to_string();
            b.lane(&k, text("A country with a long name")).within("first").flag(flag(&k));
            b.run(&k, "r", FIRST, None);
        }
        b.group("second", text("Second group")).opens(true).flag(flag("B"));
        b.run("second", "r", FIRST, None);
        let model = b.build().unwrap();
        draw(&kit, &model, 330.0, 220.0).layout.geo.plot
    };
    let sample = kit.styles.frame.label_sample_count;
    assert_eq!(with_members(sample - 2), with_members(sample - 1), "a member added before another group does not push that group's name out of the width sample");
}
