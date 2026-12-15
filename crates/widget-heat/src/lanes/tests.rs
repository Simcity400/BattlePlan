use std::sync::Arc;

use game_base::calendar::first_hour_of_month;
use proptest::prelude::*;
use scene_marks::{Color, Fades, Point, Rect, Role};
use widget_core::model::{Codec, Model, Paint, RowKey, Valid};
use widget_core::testing::{Expected, KeptKit, Names, Poke, Refused, Step, expected_facts_hold, kept_matches_full};
use widget_core::tooltip::TipValue;
use widget_core::value::Reason;
use widget_core::{Art, Family, Fixed, Format, Panel, Shown, Target, Value};

use crate::kit_tests::{Kit, at_least, draw, known, partial, reason, records, unread};
use crate::lanes::layout::{LaneTarget, LanesLayout, LanesState, TileLook};
use crate::scale::{Category, Scale};
use crate::{HeatLanes, LaneHead, LanesBuilder, LanesModel, Tile};

fn jan_1936() -> i32 {
    first_hour_of_month(1936, 1).unwrap()
}

fn window() -> (i32, i32) {
    (jan_1936(), jan_1936() + 24 * 365 - 1)
}

fn body(w: f32, h: f32) -> Rect {
    Rect::new(0.0, 0.0, w, h)
}

fn level(v: Value) -> Tile {
    Tile::Level(v)
}

fn convoy(hour: i32) -> Valid<LanesModel> {
    let s = jan_1936();
    let mut b = LanesBuilder::new(s + hour, window(), Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)).unit("%"));
    b.gap(s + 48, s + 71, widget_core::model::Darkness::Gap, reason("The collector was paused."));
    b.lane("10", LaneHead::named("English Channel"));
    b.lane("11", LaneHead::named("Northern France"));
    b.run("10", s, Some(s + 47), level(known(70)));
    b.run("11", s, Some(s + 47), level(unread()));
    b.run("10", s + 72, if hour > 119 { Some(s + 119) } else { None }, level(partial(40)));
    if hour > 119 {
        b.run("10", s + 120, None, level(known(90)));
    }
    b.build().unwrap()
}

fn shown_in(m: &LanesModel, l: &LanesLayout, lane: &str, fact: &str) -> Option<Shown> {
    HeatLanes::drawn(m, l).into_iter().find(|d| &*d.subject == lane && d.fact == fact).map(|d| d.shown)
}

#[test]
fn lanes_draw_each_run_plain_hatch_recording_gaps_and_leave_hours_without_activity_an_empty_track() {
    let kit = Kit::new();
    let s = jan_1936();
    let opening = |hour| {
        let mut b = LanesBuilder::new(hour, (s, hour), Scale::sequential(Format::Integer));
        b.lane("a", LaneHead::named("A")).run("a", s, None, level(known(70)));
        let m = b.build().unwrap();
        draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(720.0, 220.0)).layout
    };
    let (first, next) = (opening(s), opening(s + 1));
    assert!(first.playhead.from < next.playhead.from && next.playhead.from < next.geo.plot.x1, "the first hour fills only its part of the day");
    let m = convoy(119);
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(720.0, 220.0));
    assert_eq!(shown_in(&m, &d.layout, "10", &format!("run {s}")), Some(Shown::Exact));
    assert_eq!(shown_in(&m, &d.layout, "10", &format!("run {}", s + 72)), Some(Shown::Exact), "a partial run draws plain");
    assert_eq!(shown_in(&m, &d.layout, "11", &format!("run {s}")), Some(Shown::Missing));
    assert_eq!(shown_in(&m, &d.layout, "10", &format!("hole {}", s + 48)), Some(Shown::Missing), "the recording gap is drawn as not recorded");
    assert_eq!(shown_in(&m, &d.layout, "11", &format!("hole {}", s + 72)), Some(Shown::Exact), "hours a lane has no run for had no activity: the producers write no row then");
    let hole = |k: &str, at: i32| d.layout.placed(&RowKey::from(k)).unwrap().done.iter().chain(&d.layout.placed(&RowKey::from(k)).unwrap().live).find(|t| t.target == LaneTarget::Hole(RowKey::from(k), at)).map(|t| t.look.clone());
    assert_eq!(hole("10", s + 48), Some(TileLook::Hatch), "a recording gap is hatched");
    assert_eq!(hole("11", s + 72), Some(TileLook::Track), "an hour a lane has no run for is an empty track, never hatched Not recorded");
    let gap = crate::lanes::family::tooltip(&m, &d.layout, &LaneTarget::Hole(RowKey::from("10"), s + 48)).unwrap();
    assert_eq!(gap.rows[0].label, widget_core::missing::RECORDING_GAP);
    assert!(matches!(&gap.rows[0].value, TipValue::Text(t) if !t.contains("paused")), "the gap names its dates, not its cause: {:?}", gap.rows);
    let ro = crate::lanes::family::tooltip(&m, &d.layout, &LaneTarget::Readout(RowKey::from("10"))).unwrap();
    assert!(matches!(&ro.rows[0].value, TipValue::Partial { figure, .. } if figure == "40 %"), "{:?}", ro.rows);
    assert_eq!(shown_in(&m, &d.layout, "10", "readout"), Some(Shown::Exact));
    let other = crate::lanes::family::tooltip(&m, &d.layout, &LaneTarget::Readout(RowKey::from("11"))).unwrap();
    assert_eq!(other.rows[0].value, TipValue::Text(crate::lanes::facts::IDLE.into()), "an hour no run covers reads as no activity");
    let idle = &d.layout.placed(&RowKey::from("11")).unwrap().spoken;
    assert_eq!((idle.1.as_str(), idle.2.as_str()), ("", crate::lanes::facts::IDLE), "its value column is left empty, never a word standing in for a value, and is still spoken");
    assert!(d.layout.legend.states.iter().any(|e| e.label == crate::legend::IDLE), "the legend keys the empty track in the word its readout speaks");
    let nodes = d.scene.semantics();
    let item = nodes.iter().find(|n| n.role == Role::ListItem && n.name == "English Channel").expect("a lane node");
    assert_eq!(item.value.as_ref().map(|v| v.printed.as_str()), Some("40"));
    let mut b = LanesBuilder::new(s + 100, (s, s + 100), Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
    b.lane("a", LaneHead::named("A")).run("a", s, Some(s), level(unread())).run("a", s + 1, Some(s + 50), level(known(40))).run("a", s + 51, None, level(unread()));
    let m = b.build().unwrap();
    for mode in [scene_style::Mode::Dark, scene_style::Mode::Light] {
        let kit = Kit::of(mode);
        let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(720.0, 160.0));
        let lane = d.layout.placed(&RowKey::from("a")).unwrap();
        let tile = |t: &LaneTarget| lane.done.iter().chain(&lane.live).find(|p| p.target == *t).map(|p| p.rect.to).unwrap();
        let (narrow, wide) = (tile(&LaneTarget::Run(RowKey::from("a"), s)), tile(&LaneTarget::Run(RowKey::from("a"), s + 51)));
        let min = kit.styles.missing.cell_hatch_min;
        assert!(narrow.width() < min && wide.width() >= min, "{mode:?}: the case needs one tile on each side of the size limit: {narrow:?} {wide:?}");
        let list = d.scene.draw_list();
        let ground = kit.cx().ink(kit.styles.missing.hatch_ground);
        let drawn = |r: Rect, kind: u8| list.iter().filter(|(x, _)| x.kind == kind && x.a == [r.x0, r.y0, r.x1, r.y1]).map(|(x, _)| x.b[0]).collect::<Vec<_>>();
        assert_eq!(drawn(wide, scene_marks::record::kind::HATCH), [kit.styles.missing.cell_hatch_pitch], "{mode:?}: a missing stretch is finely hatched, so it never reads as a low value");
        assert!(drawn(narrow, scene_marks::record::kind::HATCH).is_empty(), "{mode:?}: below the size limit a hatch is noise, so the tile is plain grey");
        assert!(list.iter().any(|(x, _)| x.kind == scene_marks::record::kind::RECT && x.color == ground.0 && x.a == [narrow.x0, narrow.y0, narrow.x1, narrow.y1]), "{mode:?}: the narrow tile keeps the missing grey");
    }
}

fn scored(hour: i32, drilled: bool) -> Valid<LanesModel> {
    let s = jan_1936();
    let mut b = LanesBuilder::new(s + hour, window(), Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)).unit("%"));
    b.scored("Air Score");
    b.lane("10", LaneHead::named("English Channel"));
    b.run("10", s, Some(s + 47), level(known(70)));
    b.score("10", s, Some(s + 47), known(3_896), known(1_200));
    b.score("10", s + 72, if hour > 119 { Some(s + 119) } else { None }, known(400), unread());
    if hour > 119 {
        b.score("10", s + 120, None, known(900), known(0));
    }
    let channel = widget_core::drill::Into { ids: vec![Arc::from("10")], name: Arc::from("English Channel"), title: Arc::from("English Channel Air Superiority"), view: None };
    match drilled {
        true => b.drill(widget_core::Drillable { trail: vec![channel], ..widget_core::Drillable::default() }).ships(known(0), known(452)),
        false => b.drill(widget_core::Drillable { parts: vec![(Arc::from("10"), channel)], ..widget_core::Drillable::default() }),
    };
    b.build().unwrap()
}

#[test]
fn the_state_at_an_hour_is_a_prefix_so_the_next_hour_only_appends_and_closes() {
    let a = convoy(119);
    let b = convoy(140);
    let d = a.diff(&b);
    assert!(d.runs.reset.is_none() && d.spec.is_none(), "advancing the hour never rewrites history");
    assert_eq!(d.runs.appended.len(), 1);
    assert_eq!(d.runs.cells.len(), 1, "the open run is closed in place");
    let mut m = a;
    m.apply(&crate::LanesDelta::from_bytes(&d.to_bytes()).unwrap()).unwrap();
    assert_eq!(m, b);
    assert_eq!(Valid::<LanesModel>::read(&b.to_bytes()).unwrap(), b);
    for drilled in [false, true] {
        let (a, b) = (scored(119, drilled), scored(140, drilled));
        let d = a.diff(&b);
        assert!(d.scores.reset.is_none() && d.spec.is_none(), "advancing the hour appends scores and closes the open one");
        assert_eq!((d.scores.appended.len(), d.scores.cells.len()), (1, 1));
        let mut m = a;
        m.apply(&crate::LanesDelta::from_bytes(&d.to_bytes()).unwrap()).unwrap();
        assert_eq!(m, b);
        assert_eq!(Valid::<LanesModel>::read(&b.to_bytes()).unwrap(), b, "scores, ships and the drill survive the codec");
        assert_eq!(b.spec.0.drilled(), drilled);
    }
}

#[test]
fn the_builder_refuses_runs_a_lane_cannot_draw_by_name() {
    let s = jan_1936();
    let base = || {
        let mut b = LanesBuilder::new(s + 100, window(), Scale::sequential(Format::Integer));
        b.lane("a", LaneHead::named("A"));
        b
    };
    let rule = |b: LanesBuilder| b.build().unwrap_err().rule;
    let mut b = base();
    b.run("zz", s, None, level(known(1)));
    assert_eq!(rule(b), crate::lanes::model::UNKNOWN_LANE);
    let mut b = base();
    b.run("a", s, Some(s + 50), level(known(1))).run("a", s + 40, None, level(known(2)));
    assert_eq!(rule(b), crate::lanes::model::OVERLAP);
    let mut b = base();
    b.run("a", s, None, level(known(1))).run("a", s + 40, None, level(known(2)));
    assert_eq!(rule(b), crate::lanes::model::OVERLAP, "an open run is the lane's last");
    let mut b = base();
    b.run("a", s + 200, None, level(known(1)));
    assert_eq!(rule(b), crate::lanes::model::RUN_SPAN, "a reading past the displayed hour cannot be held");
    let mut b = base();
    b.lane("b", LaneHead::named("B")).run("a", s + 50, None, level(known(1))).run("b", s, None, level(known(1)));
    assert_eq!(rule(b), crate::lanes::model::RUN_ORDER);
    let mut b = base();
    b.run("a", s, None, Tile::Category("rain".into()));
    assert_eq!(rule(b), crate::lanes::model::UNKNOWN_CATEGORY);
    let mut b = base();
    b.category(Category::new("x", "X", None)).category(Category::new("y", "Y", None));
    b.run("a", s, None, Tile::Parts(Arc::from([(Arc::from("x"), Value::known(Fixed::new(7, 1).unwrap())), (Arc::from("y"), Value::known(Fixed::new(6, 1).unwrap()))])));
    assert_eq!(rule(b), crate::lanes::model::PARTS_OVER);
    let mut b = base();
    b.category(Category::new("x", "X", Some(Paint::Role(scene_style::ColourRole::Accent))));
    assert_eq!(rule(b), crate::scale::ROLE_PAINT);
    assert_eq!(rule(LanesBuilder::new(s - 1, window(), Scale::sequential(Format::Integer))), crate::lanes::model::WINDOW);
    let mut b = base();
    b.score("a", s, None, known(1), known(2));
    assert_eq!(rule(b), crate::lanes::model::UNSCORED, "scores name their unit");
    let mut b = base();
    b.scored("Air Score").score("a", s, Some(s + 50), known(1), known(2)).score("a", s + 40, None, known(3), known(4));
    assert_eq!(rule(b), crate::lanes::model::OVERLAP, "one lane holds one score at an hour");
    let mut b = base();
    b.scored("Air Score").score("zz", s, None, known(1), known(2));
    assert_eq!(rule(b), crate::lanes::model::UNKNOWN_LANE);
    let mut b = base();
    b.scored(" ");
    assert_eq!(rule(b), crate::lanes::model::UNSCORED);
}

#[test]
fn every_missing_state_a_tile_can_report_draws_a_different_scene_and_a_partial_one_draws_plain() {
    let kit = Kit::new();
    let s = jan_1936();
    let one = |v: Value| {
        let mut b = LanesBuilder::new(s + 10, (s, s + 10), Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
        b.lane("a", LaneHead::named("A")).run("a", s, None, level(v));
        b.build().unwrap()
    };
    let scene = |m: &LanesModel| {
        let d = draw::<HeatLanes>(&kit, m, None, &LanesState::default(), body(500.0, 160.0));
        (records(&d.scene), shown_in(m, &d.layout, "a", &format!("run {s}")))
    };
    let (exact, sh) = scene(&one(known(40)));
    assert_eq!(sh, Some(Shown::Exact));
    for v in [partial(40), at_least(40)] {
        let (other, sh) = scene(&one(v.clone()));
        assert_eq!(sh, Some(Shown::Exact));
        assert_eq!(other, exact, "{v:?} draws as an exact 40");
    }
    for (v, want) in [(unread(), Shown::Missing), (Value::NotApplicable(reason("No convoys")), Shown::Exact)] {
        let (other, sh) = scene(&one(v));
        assert_eq!(sh, Some(want));
        assert_ne!(other, exact, "{want:?} draws the same scene as an exact 40");
    }
}

#[test]
fn a_categorical_lane_takes_its_legend_from_the_model() {
    let kit = Kit::new();
    let s = jan_1936();
    let mut b = LanesBuilder::new(s + 30, window(), Scale::sequential(Format::Integer));
    b.category(Category::new("rain", "Rain", Some(Paint::Series(1)))).category(Category::new("snow", "Snow", Some(Paint::Series(2)))).category(Category::new("clear", "Clear", None));
    b.lane("r", LaneHead::named("Ardennes")).run("r", s, Some(s + 9), Tile::Category("rain".into())).run("r", s + 10, None, Tile::Category("clear".into()));
    let m = b.build().unwrap();
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(600.0, 200.0));
    let labels: Vec<&str> = d.layout.legend.entries.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels[..3], ["Rain", "Snow", "Clear"]);
    assert!(d.layout.legend.ramp.is_none(), "a lane with no levels draws no ramp");
    let lane = &d.layout.visible[0];
    assert!(lane.done.iter().any(|t| matches!(t.look, TileLook::Fill(_))));
    assert!(lane.live.iter().any(|t| t.look == TileLook::Track), "a category with no colour of its own shows the track");

    let mut b = LanesBuilder::new(s + 30, window(), Scale::sequential(Format::Integer));
    for (k, label, slot) in [("rain", "Rain", 0), ("snow", "Snow", 0), ("mud", "Mud", 2), ("sleet", "Sleet", 8)] {
        b.category(Category::new(k, label, Some(Paint::Series(slot))));
    }
    b.lane("r", LaneHead::named("Ardennes")).run("r", s, Some(s + 9), Tile::Category("rain".into())).run("r", s + 10, None, Tile::Category("snow".into()));
    let m = b.build().unwrap();
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(600.0, 200.0));
    let keyed: Vec<(&str, Color)> = d.layout.legend.entries.iter().filter_map(|e| if let crate::legend::Sample::Fill(c) = e.look { Some((e.label.as_str(), c)) } else { None }).collect();
    assert_eq!(keyed.len(), 4, "{keyed:?}");
    let apart = |a: Color, b: Color| scene_style::series_apart(scene_style::Srgb8::new(a.r(), a.g(), a.b()), scene_style::Srgb8::new(b.r(), b.g(), b.b()));
    for (n, (a, ca)) in keyed.iter().enumerate() {
        assert!(keyed[n + 1..].iter().all(|(_, cb)| apart(*ca, *cb)), "{a} looks like another category: {keyed:?}");
    }
    let tiles: Vec<Color> = d.layout.visible[0].done.iter().chain(&d.layout.visible[0].live).filter_map(|t| if let TileLook::Fill(c) = t.look { Some(c) } else { None }).collect();
    assert_eq!(tiles, [keyed[0].1, keyed[1].1], "each tile is drawn in its category's key colour");

    for mode in [scene_style::Mode::Dark, scene_style::Mode::Light] {
        let kit = Kit::of(mode);
        let mut b = LanesBuilder::new(s + 30, window(), Scale::sequential(Format::Integer));
        b.category(Category::on_ramp("contested", "Contested Control", crate::Ramp::Diverging, Fixed::from_i64(5, 1).unwrap()));
        b.lane("r", LaneHead::named("North Sea")).run("r", s, None, Tile::Category("contested".into()));
        let m = b.build().unwrap();
        let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(600.0, 200.0));
        let tile = d.layout.visible[0].done.iter().chain(&d.layout.visible[0].live).find_map(|t| if let TileLook::Fill(c) = t.look { Some(c) } else { None });
        let colour = tile.unwrap_or_else(|| panic!("{mode:?}: a category on a ramp is one colour, not a shade of the ramp: {:?}", d.layout.visible[0].live));
        let at = kit.tokens.marks.contrast(scene_style::Srgb8::new(colour.r(), colour.g(), colour.b()));
        assert!(at >= scene_style::mark_floor(), "{mode:?}: the contested fill clears only {at:.2} against the panel");
        assert!(matches!(d.layout.legend.entries[0].look, crate::legend::Sample::Fill(c) if c == colour), "{mode:?}: its swatch is the same colour");
        for target in [LaneTarget::Lane("r".into()), LaneTarget::Run("r".into(), s)] {
            let tip = super::family::tooltip(&m, &d.layout, &target).unwrap();
            assert_eq!(tip.rows[0].swatch, Some(widget_core::paint::Swatch::Legend(colour, widget_core::paint::Pattern::Solid)));
        }
    }
    for mode in [scene_style::Mode::Dark, scene_style::Mode::Light] {
        let kit = Kit::of(mode);
        let mut b = LanesBuilder::new(s + 30, window(), Scale::sequential(Format::Integer));
        let ramp = |k: &str, label: &str, ramp: crate::Ramp, per_mille: i64| Category::on_ramp(k, label, ramp, Fixed::from_i64(per_mille, 3).unwrap());
        b.category(ramp("clear", "Clear", crate::Ramp::Diverging, 500)).category(ramp("drizzle", "Drizzle", crate::Ramp::Sequential, 350));
        for (k, slot) in [("downpour", 9), ("flurry", 14), ("floe", 16), ("dust", 3), ("whiteout", 7), ("other", 0)] {
            b.category(Category::new(k, k, Some(Paint::Series(slot))));
        }
        b.lane("r", LaneHead::named("North Sea")).run("r", s, None, Tile::Category("clear".into()));
        let d = draw::<HeatLanes>(&kit, &b.build().unwrap(), None, &LanesState::default(), body(900.0, 200.0));
        let keyed: Vec<(&str, Color)> = d.layout.legend.entries.iter().filter_map(|e| if let crate::legend::Sample::Fill(c) = e.look { Some((e.label.as_str(), c)) } else { None }).collect();
        for (n, (a, ca)) in keyed.iter().enumerate() {
            assert!(keyed[n + 1..].iter().all(|(_, cb)| apart(*ca, *cb)), "{mode:?}: {a} looks like another category, a ramp's included: {keyed:?}");
        }
    }
}

#[test]
fn a_finished_run_is_a_kept_group_and_only_the_open_run_moves() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = Panel::<HeatLanes>::new(widget_core::FrameContent::default(), widget_core::body::Subject { subject: "s".into(), things: "t".into(), loading_label: None, pinned: false }, (720.0, 260.0));
    p.set_body(widget_core::Body::Picture);
    p.set_model(convoy(100), None);
    p.rebuild(&cx, Fades::NONE);
    let before = p.layout().unwrap().visible[0].done_stamp;
    p.set_model(convoy(101), None);
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    assert_eq!(l.visible[0].done_stamp, before, "an hour later the finished runs are the same group");
    let stats = p.scene().last_reconcile();
    assert!(stats.groups_kept + 4 >= stats.groups, "{stats:?}");
    let seeded = |hour: i32| model_of(&Spec { lanes: vec![vec![(14, 23, 0, Value::Zero), (75, 20, 0, Value::Zero)], vec![]], hour, categorical: false, diverging: false, gap: true, section: false, art: false });
    let mut q = Panel::<HeatLanes>::new(widget_core::FrameContent::default(), widget_core::body::Subject { subject: "s".into(), things: "t".into(), loading_label: None, pinned: false }, (240.0, 120.0));
    q.set_body(widget_core::Body::Picture);
    q.set_model(seeded(400), None);
    q.rebuild(&cx, Fades::NONE);
    let before = q.layout().unwrap().visible[0].done_stamp;
    q.set_model(seeded(401), None);
    q.rebuild(&cx, Fades::NONE);
    assert_eq!(q.layout().unwrap().visible[0].done_stamp, before, "at sub-pixel zoom with a gap, an hour later the finished tiles clear of the playhead are the same group");
}

#[test]
fn a_region_name_is_whole_or_cut_after_a_whole_word_and_a_country_name_beside_its_flag_is_whole_or_left_out() {
    let kit = Kit::new();
    let s = jan_1936();
    let names = ["Strait of Gibraltar Approaches", "Western Mediterranean Sea", "Bay of Biscay"];
    let mut b = LanesBuilder::new(s + 30, window(), Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
    for (i, n) in names.iter().enumerate() {
        let k = i.to_string();
        b.lane(&k, LaneHead::named(n));
        b.run(&k, s, None, level(known(40)));
    }
    let m = b.build().unwrap();
    let mut cut = 0;
    for w in [520.0, 360.0, 280.0, 220.0] {
        let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(w, 220.0));
        for p in &d.layout.visible {
            let Some((_, _, t, _)) = &p.name else { continue };
            let t: String = t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect();
            match t.strip_suffix('\u{2026}') {
                Some(kept) => {
                    cut += 1;
                    assert!(names.iter().any(|n| n.starts_with(&format!("{kept} "))), "at {w} px {t:?} is cut inside a word");
                }
                None => assert!(t.is_empty() || names.contains(&t.as_str()), "at {w} px {t:?} is a name cut without saying so"),
            }
        }
    }
    assert!(cut > 0, "some width is narrow enough to shorten a name");
    let st = &kit.styles.heat_lanes;
    let flagged = |pairs: &[(&str, &str)]| {
        let mut b = LanesBuilder::new(s + 30, window(), Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
        for &(tag, name) in pairs {
            b.lane(tag, LaneHead::named(name).art(widget_core::Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag)));
            b.run(tag, s, None, level(known(40)));
        }
        b.build().unwrap()
    };
    let countries = flagged(&[("KOR", "Korrland of the Upper Valleys"), ("VES", "Vessin")]);
    let said = |l: &LanesLayout| -> Vec<String> { l.visible.iter().filter_map(|p| p.name.as_ref()).map(|(_, _, t, _)| t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()).collect() };
    let (mut named_at, mut bare_at) = (0, 0);
    for w in [1400.0, 900.0, 520.0, 360.0, 280.0, 220.0, 180.0] {
        let d = draw::<HeatLanes>(&kit, &countries, None, &LanesState::default(), body(w, 220.0));
        let named = said(&d.layout);
        assert!(named.iter().all(|t| t.is_empty() || ["Korrland of the Upper Valleys", "Vessin"].iter().any(|n| widget_core::testing::beside_flag(t, n))), "at {w} px a country name beside its flag is whole or cut after a word: {named:?}");
        assert!(named.iter().all(String::is_empty) || named.iter().all(|t| !t.is_empty()), "at {w} px the lanes are named together or show their flags alone together: {named:?}");
        let beside = d.layout.geo.name_x1 <= d.layout.geo.plot.x0;
        if named.iter().all(String::is_empty) {
            assert!(!beside || d.layout.geo.name_x1 - d.layout.geo.body.x0 <= st.flag_w + st.flag_gap + st.remove_size + st.pad + 0.5, "at {w} px flags alone keep no empty name column, so the lanes have the room");
            bare_at += 1;
        } else {
            named_at += 1;
        }
    }
    assert!(named_at > 0, "a frame with room names its flags: {named_at} named, {bare_at} alone");
    let unnamed = HeatLanes::layout(&countries, None, &LanesState::default(), body(1400.0, 220.0), &kit.cx().naming(false));
    assert!(said(&unnamed).iter().all(String::is_empty), "with country names off the flags stand alone however wide the frame");
    let tile = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(520.0, 220.0)).layout.geo.name_x1;
    let wide = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(1600.0, 600.0));
    for p in &wide.layout.visible {
        let Some((_, _, t, _)) = &p.name else { continue };
        let t: String = t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect();
        assert!(names.contains(&t.as_str()), "a wide frame has room for every lane's whole name: {t:?}");
    }
    assert!(wide.layout.geo.plot.width() >= kit.styles.frame.time_plot_least, "and its plot keeps its least");
    let tile_plot = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(520.0, 220.0)).layout.geo.plot.width();
    assert!(tile > body(520.0, 220.0).x0 && tile_plot >= kit.styles.frame.time_plot_least - 1.0, "a tile's name column grows toward its longest name while the plot keeps its least");
}

#[test]
fn every_drawn_tile_eases_its_place_and_ramp_colour_on_the_shared_follower() {
    let kit = Kit::new();
    let d = draw::<HeatLanes>(&kit, &convoy(140), None, &LanesState::default(), body(720.0, 220.0));
    let tiles: Vec<_> = d.layout.visible.iter().flat_map(|p| p.done.iter().chain(&p.live)).filter(|t| !matches!(t.look, TileLook::Track | TileLook::Nothing)).collect();
    assert!(tiles.iter().any(|t| matches!(t.look, TileLook::Ramp { .. })), "the case draws ramp tiles");
    for t in tiles {
        let slot = crate::lanes::marks::lane_slot(t.target.lane().unwrap().as_str());
        let e = d.picture.eased.iter().find(|e| !e.shift && e.within == slot && e.to == t.rect.map(Rect::to_array)).unwrap_or_else(|| panic!("{:?} eases its place", t.target));
        let shade = if let TileLook::Ramp { t } = t.look { t } else { 0.0 };
        assert_eq!(e.shade, scene_marks::Tween::from(shade), "{:?} eases its colour from its recorded shade", t.target);
    }
}

fn big(n: usize) -> Valid<LanesModel> {
    let s = jan_1936();
    let mut b = LanesBuilder::new(s + 30, window(), Scale::sequential(Format::Integer));
    for i in 0..n {
        b.lane(&format!("L{i:04}"), LaneHead::named(&format!("Region {i}")));
    }
    for i in 0..n {
        b.run(&format!("L{i:04}"), s, None, level(known(i as i64 % 50)));
    }
    b.build().unwrap()
}

#[test]
fn fifteen_hundred_lanes_place_only_the_visible_ones() {
    let kit = Kit::new();
    let m = big(1500);
    let mut state = LanesState::default();
    state.list.scroll = widget_core::Scroll::new(30.0 * 700.0);
    let d = draw::<HeatLanes>(&kit, &m, None, &state, body(700.0, 500.0));
    assert!(d.layout.visible.len() < 30, "{} lanes placed", d.layout.visible.len());
    assert!(d.layout.visible[0].index > 600);
    let items = d.scene.semantics().into_iter().filter(|n| n.role == Role::ListItem).count();
    assert_eq!(items, d.layout.visible.len());
}

#[test]
fn a_tile_shorter_than_a_pixel_still_draws_and_nothing_past_the_hour_is_hit() {
    let kit = Kit::new();
    let s = jan_1936();
    let mut b = LanesBuilder::new(s + 500, (s, s + 24 * 365 * 9), Scale::sequential(Format::Integer));
    b.lane("r", LaneHead::named("Region")).run("r", s + 500, None, level(known(71)));
    let m = b.build().unwrap();
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(400.0, 120.0));
    let live = &d.layout.visible[0].live;
    let tile = live.iter().find(|t| t.target == LaneTarget::Run(RowKey::from("r"), s + 500)).unwrap();
    assert!(tile.rect.from.width() >= kit.cx().hairline());
    let past = Point::new(d.layout.geo.plot.x1 - 2.0, d.layout.geo.rows_top + d.layout.tops[0].0 + 4.0);
    assert!(!matches!(d.scene.hit(past).and_then(|k| d.picture.target(k)), Some(Target::Body(LaneTarget::Run(..) | LaneTarget::Hole(..)))), "nothing after the displayed hour is hit");
}

#[test]
fn gap_hours_have_no_run_target() {
    let kit = Kit::new();
    let s = jan_1936();
    let paused = "The collector was paused.";
    let at = |hour: i32| {
        let mut b = LanesBuilder::new(s + hour, (s, s + 9), Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
        b.gap(s + 4, s + 5, widget_core::model::Darkness::Gap, reason(paused));
        b.lane("a", LaneHead::named("A")).run("a", s, None, level(known(70)));
        b.build().unwrap()
    };
    let m = at(9);
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(640.0, 300.0));
    let g = d.layout.geo;
    let y = g.rows_top - d.layout.scroll + d.layout.visible[0].top + d.layout.visible[0].track.centre().y;
    let x = f32::midpoint(g.x(s + 4), g.x(s + 5));
    let got = d.scene.hit(Point::new(x, y)).and_then(|k| d.picture.target(k));
    assert_eq!(got, Some(Target::Body(LaneTarget::Hole(RowKey::from("a"), s + 4))), "an hour inside a gap is the gap's, not the run's");
    let tip = crate::lanes::family::tooltip(&m, &d.layout, &LaneTarget::Hole(RowKey::from("a"), s + 4)).unwrap();
    assert_eq!(tip.rows[0].label, widget_core::missing::RECORDING_GAP);
    assert_eq!(shown_in(&m, &d.layout, "a", &format!("hole {}", s + 4)), Some(Shown::Missing));
    let inside = at(5);
    let d = draw::<HeatLanes>(&kit, &inside, None, &LanesState::default(), body(640.0, 300.0));
    let ro = crate::lanes::family::tooltip(&inside, &d.layout, &LaneTarget::Readout(RowKey::from("a"))).unwrap();
    assert_eq!(ro.rows[0].value, TipValue::NotRecorded(paused.into()), "the displayed hour inside a gap reads as the gap");
    assert_eq!(d.layout.visible[0].spoken.1, widget_core::missing::RECORDING_GAP);
    let part = "Air superiority was read in part at a load.";
    let mut b = LanesBuilder::new(s + 5, (s, s + 9), Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
    b.gap(s + 4, s + 5, widget_core::model::Darkness::Blind, reason(part));
    b.lane("a", LaneHead::named("A")).run("a", s, None, level(known(70)));
    let m = b.build().unwrap();
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(640.0, 300.0));
    let tip = crate::lanes::family::tooltip(&m, &d.layout, &LaneTarget::Hole(RowKey::from("a"), s + 4)).unwrap();
    assert!(tip.rows[0].label == widget_core::missing::PART_NOT_RECORDED && matches!(&tip.rows[0].value, TipValue::Text(t) if t.ends_with(part)), "hours read in part are no gap and say why: {:?}", tip.rows[0]);
    assert_eq!((d.layout.visible[0].spoken.1.as_str(), d.layout.visible[0].spoken.2.clone()), (widget_core::missing::PART_NOT_RECORDED, format!("{}. {part}", widget_core::missing::PART_NOT_RECORDED)));
}

#[test]
fn negative_lower_bound_does_not_bound_magnitude() {
    let kit = Kit::new();
    let s = jan_1936();
    let mut b = LanesBuilder::new(s + 9, (s, s + 9), Scale::diverging(Format::Integer));
    b.lane("a", LaneHead::named("A")).lane("b", LaneHead::named("B"));
    b.run("a", s, None, level(known(3))).run("b", s, None, level(at_least(-10)));
    let m = b.build().unwrap();
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(640.0, 300.0));
    let high = &d.layout.census.span.high;
    assert!(matches!(high, Value::Partial { bound: widget_core::value::Bound::Partial, .. }), "a lower bound below the midpoint bounds no magnitude, so the end is not a bound: {high:?}");
    assert_eq!(high.measured(), Some(Fixed::integer(3)), "the end is what the exact figures give");
}

#[test]
fn subpixel_tile_stops_at_playhead() {
    let kit = Kit::new();
    let s = jan_1936();
    let mut b = LanesBuilder::new(s, (s, s + 438_000 - 1), Scale::sequential(Format::Integer));
    b.lane("a", LaneHead::named("A")).run("a", s, None, level(known(71)));
    let m = b.build().unwrap();
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(640.0, 300.0));
    let g = d.layout.geo;
    let playhead = g.x(s + 1);
    let lane = &d.layout.visible[0];
    for t in lane.done.iter().chain(&lane.live) {
        assert!(t.rect.from.x1 <= playhead && t.rect.to.x1 <= playhead, "{:?} is drawn past the playhead at {playhead}", t.rect);
        assert!(t.rect.from.width() >= kit.cx().hairline(), "a tile still has area");
    }
    let y = g.rows_top - d.layout.scroll + lane.top + lane.track.centre().y;
    let got = d.scene.hit(Point::new(playhead + 0.5, y)).and_then(|k| d.picture.target(k));
    assert!(!matches!(got, Some(Target::Body(LaneTarget::Run(..) | LaneTarget::Hole(..)))), "half a pixel after the playhead hit {got:?}");
}

#[test]
fn parts_readout_names_the_largest_part() {
    let kit = Kit::new();
    let s = jan_1936();
    let mut b = LanesBuilder::new(s + 9, (s, s + 9), Scale::sequential(Format::Integer));
    b.category(Category::new("red", "Red", Some(Paint::Series(0)))).category(Category::new("blue", "Blue", Some(Paint::Series(1))));
    let share = |n: i128| Value::known(Fixed::new(n, 2).unwrap());
    b.lane("a", LaneHead::named("A")).run("a", s, None, Tile::Parts(Arc::from([(Arc::from("blue"), share(25)), (Arc::from("red"), share(75))])));
    b.lane("b", LaneHead::named("B")).run("b", s, None, Tile::Parts(Arc::from([(Arc::from("blue"), unread())])));
    let m = b.build().unwrap();
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(640.0, 300.0));
    let lane = &d.layout.visible[0];
    assert!(lane.spoken.1.starts_with("Red"), "the readout names the largest part: {:?}", lane.spoken.1);
    let mut layout = d.layout;
    layout.hover = Some((s, layout.geo.x(s)));
    let tip = super::family::tooltip(&m, &layout, &LaneTarget::Run("a".into(), s)).unwrap();
    assert!(matches!(&tip.rows[0].value, TipValue::Text(t) if t.contains("Red") && t.contains("75%")), "the crosshair follows the largest share: {:?}", tip.rows);
    let crate::legend::Sample::Fill(red) = layout.legend.entries[0].look else { panic!("the red category has a fill") };
    assert_eq!(tip.rows[0].swatch, Some(widget_core::paint::Swatch::Legend(red, widget_core::paint::Pattern::Solid)));
    assert!(matches!(&tip.rows[1].value, TipValue::NotRecorded(_)));
    assert_eq!(shown_in(&m, &layout, "b", "readout"), Some(Shown::Missing));

    let mut filtered = m.into_model();
    filtered.spec.0.hidden.push(Arc::from("red"));
    let d = draw::<HeatLanes>(&kit, &filtered, None, &LanesState::default(), body(640.0, 300.0));
    assert_eq!(d.layout.visible[0].spoken.1, "Blue");
    let tip = super::family::tooltip(&filtered, &d.layout, &LaneTarget::Readout("a".into())).unwrap();
    assert!(matches!(&tip.rows[0].value, TipValue::Text(t) if t.contains("Blue") && t.contains("25%")));
}

#[derive(Clone, Debug)]
struct Spec {
    lanes: Vec<Vec<(i32, i32, usize, Value)>>,
    hour: i32,
    categorical: bool,
    diverging: bool,
    gap: bool,
    section: bool,
    art: bool,
}

fn arb_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        4 => (0i64..90).prop_map(known),
        1 => Just(Value::Zero),
        1 => Just(unread()),
        1 => Just(Value::NotApplicable(Reason::new("No convoys").unwrap())),
        1 => (0i64..90).prop_map(partial),
        1 => (0i64..90).prop_map(at_least),
    ]
}

fn arb_spec() -> impl Strategy<Value = Spec> {
    let run = (1i32..90, 0i32..30, 0usize..4, arb_value());
    (prop::collection::vec(prop::collection::vec(run, 0..8), 0..7), 0i32..600, any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(|(lanes, hour, categorical, diverging, gap, section, art)| Spec { lanes, hour, categorical, diverging, gap, section, art })
}

const CATS: [&str; 4] = ["rain", "snow", "fog", "clear"];

fn model_of(s: &Spec) -> Valid<LanesModel> {
    let o = jan_1936();
    let hour = o + s.hour;
    let scale = if s.diverging { Scale::diverging(Format::Integer).fixed(Fixed::integer(-100), Fixed::integer(100)) } else { Scale::sequential(Format::Integer) };
    let mut b = LanesBuilder::new(hour, (o, o + 24 * 60), scale);
    for (i, k) in CATS.iter().enumerate() {
        b.category(Category::new(k, &k.to_uppercase(), (i < 3).then_some(Paint::Series(i as u8))));
    }
    if s.gap {
        b.gap(o + 100, o + 130, widget_core::model::Darkness::Gap, reason("The collector was paused."));
    }
    if s.section {
        b.section("head", "Your regions");
    }
    let mut all = Vec::new();
    for (i, runs) in s.lanes.iter().enumerate() {
        let head = LaneHead::named(&format!("Region {i}"));
        b.lane(&format!("L{i}"), if s.art { head.art(Art::new(format!("flag:{i}"), "RG")) } else { head });
        let mut at = o;
        let n = runs.len();
        for (k, (len, skip, cat, v)) in runs.iter().enumerate() {
            let start = at + skip;
            if start > hour {
                break;
            }
            let last = start + len - 1;
            let open = last >= hour || k + 1 == n && k % 2 == 0;
            let tile = if s.categorical && *cat > 0 { Tile::Category(CATS[*cat].into()) } else { Tile::Level(if s.diverging { v.clone() } else { match v.measured() { Some(x) if x.is_negative() => Value::Zero, _ => v.clone() } }) };
            all.push((start, format!("L{i}"), if open { None } else { Some(last) }, tile));
            if open {
                break;
            }
            at = last + 1;
        }
    }
    all.sort_by_key(|r| r.0);
    for (start, lane, end, tile) in all {
        b.run(&lane, start, end, tile);
    }
    b.build().unwrap()
}

#[derive(Clone, Debug)]
enum Change {
    Hours(i32),
    Rename(usize),
    Remove(usize),
    Insert,
    Rewrite(usize, Value),
    Ramp,
    Categorical,
    Gap,
    Resize(f32, f32),
    Theme,
}

fn arb_changes() -> impl Strategy<Value = Vec<(Change, Vec<(u8, f32, f32)>)>> {
    let change = prop_oneof![
        6 => (1i32..60).prop_map(Change::Hours),
        1 => any::<usize>().prop_map(Change::Rename),
        1 => any::<usize>().prop_map(Change::Remove),
        1 => Just(Change::Insert),
        1 => (any::<usize>(), arb_value()).prop_map(|(i, v)| Change::Rewrite(i, v)),
        1 => Just(Change::Ramp),
        1 => Just(Change::Categorical),
        1 => Just(Change::Gap),
        1 => (240.0f32..900.0, 120.0f32..500.0).prop_map(|(w, h)| Change::Resize(w, h)),
        1 => Just(Change::Theme),
    ];
    prop::collection::vec((change, prop::collection::vec((0u8..8, 0.0f32..1.0, 0.0f32..1.0), 0..3)), 1..8)
}

fn steps_of(spec: Spec, changes: &[(Change, Vec<(u8, f32, f32)>)], with_next: bool, size: (f32, f32)) -> Vec<Step<LanesModel>> {
    let mut plan = vec![(spec, 0u64, size, true, Vec::new(), Vec::<String>::new())];
    for (change, pokes) in changes {
        let (mut s, mut revision, mut size, _, _, mut names) = plan.last().cloned().expect("a step");
        let mut gives = true;
        match change {
            Change::Hours(h) => s.hour = (s.hour + h).min(24 * 60),
            Change::Rename(i) => names.push(format!("{i}")),
            Change::Remove(i) if !s.lanes.is_empty() => {
                let n = s.lanes.len();
                s.lanes.remove(i % n);
            }
            Change::Remove(_) => {}
            Change::Insert => s.lanes.insert(0, vec![(40, 0, 0, known(5))]),
            Change::Rewrite(i, v) if !s.lanes.is_empty() => {
                let n = s.lanes.len();
                if let Some(r) = s.lanes[i % n].first_mut() {
                    r.3 = v.clone();
                }
            }
            Change::Rewrite(..) => {}
            Change::Ramp => s.diverging = !s.diverging,
            Change::Categorical => s.categorical = !s.categorical,
            Change::Gap => s.gap = !s.gap,
            Change::Resize(w, h) => {
                size = (*w, *h);
                gives = false;
            }
            Change::Theme => {
                revision += 1;
                gives = false;
            }
        }
        plan.push((s, revision, size, gives, pokes.clone(), names));
    }
    let navs = [widget_core::Nav::Down, widget_core::Nav::Up, widget_core::Nav::End, widget_core::Nav::Home, widget_core::Nav::Escape, widget_core::Nav::Activate];
    let build = |s: &Spec, names: &[String]| {
        let mut m = model_of(s);
        if !names.is_empty() && !m.lanes.is_empty() {
            let i = names.len() % m.lanes.len();
            let c = m.lanes.column(crate::lanes::model::col::NAME).unwrap();
            let fresh = format!("Renamed {}", names.join(""));
            let mut b = m.clone().into_model();
            b.lanes.set(i, c, widget_core::model::Cell::Text(widget_core::TextValue::Known(widget_core::Text::new(fresh).unwrap())));
            if let Ok(v) = Valid::new(b) {
                m = v;
            }
        }
        m
    };
    (0..plan.len())
        .map(|k| {
            let (s, revision, size, gives, pokes, names) = &plan[k];
            let next = if with_next { plan.get(k + 1).map(|p| build(&p.0, &p.5)) } else { None };
            let pokes = pokes
                .iter()
                .map(|&(kind, x, y)| match kind {
                    0..=2 => Poke::Move(Point::new(size.0 * x, size.1 * y)),
                    3 => Poke::Leave,
                    4 => Poke::WheelAt(Point::new(size.0 * x, size.1 * y), Point::new(0.0, size.1 * (y - 0.5))),
                    _ => Poke::Key(navs[usize::from(kind) % navs.len()]),
                })
                .collect();
            Step { model: gives.then(|| (build(s, names), next)), revision: *revision, size: *size, pokes }
        })
        .collect()
}

fn targets(l: &LanesLayout) -> Vec<Rect> {
    let dy = l.geo.rows_top - l.scroll;
    let at = |r: Rect| Rect::new(r.x0, r.y0 + dy, r.x1, r.y1 + dy);
    let mut out = Vec::new();
    for p in l.visible.iter().filter(|p| p.section.is_none()) {
        out.push(at(Rect::new(l.geo.body.x0, p.top, l.geo.name_x1, p.top + p.height)));
        out.extend(p.done.iter().chain(&p.live).map(|t| at(t.rect.from)));
        out.extend(p.readout.as_ref().map(|r| at(r.rect)));
    }
    out
}

fn kit_of<'a>(kit: &'a Kit, view: &'a dyn Fn(&LanesLayout) -> String, refused: &'a [Refused<LanesModel>], seed: u64) -> KeptKit<'a, HeatLanes> {
    KeptKit {
        cx: kit.cx(),
        frame: widget_core::FrameContent { title: "Convoy health".into(), ..widget_core::FrameContent::default() },
        subject: widget_core::body::Subject { subject: "convoys".into(), things: "regions".into(), loading_label: None, pinned: false },
        fractions: &[0.0, 0.5, 1.0],
        layout: view,
        targets: &targets,
        acted: &widget_core::testing::acts_through_intents,
        refused,
        seed,
    }
}

fn summary(l: &LanesLayout) -> String {
    let lanes: Vec<String> = l.visible.iter().map(|p| format!("{:?} {:?} {:?}", (p.index, &p.key, p.top, p.height, &p.section, &p.art, &p.art_unshown), (&p.name, p.name_shown, p.track), (&p.done, &p.live, &p.readout, &p.spoken))).collect();
    format!("{:?}\n{}\n{:?}\n{:?}\n{:?}", l.geo, lanes.join("\n"), l.legend, l.ticks, (l.scroll, l.window, l.playhead))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn kept_lanes_draw_what_fresh_lanes_draw(spec in arb_spec(), changes in arb_changes(), with_next in any::<bool>(), w in 240.0f32..900.0, h in 120.0f32..500.0, seed in any::<u64>()) {
        let kit = Kit::new();
        let list = refused();
        let check = kit_of(&kit, &summary, &list, seed);
        let steps = steps_of(spec, &changes, with_next, (w, h));
        let result = kept_matches_full(&check, &steps);
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }

    #[test]
    fn any_lanes_at_any_size_draw_the_same_bytes_twice(spec in arb_spec(), w in 1.0f32..1600.0, h in 1.0f32..1200.0, scroll in 0.0f32..2000.0) {
        let kit = Kit::new();
        let m = model_of(&spec);
        let mut state = LanesState::default();
        state.list.scroll = widget_core::Scroll::new(scroll);
        let a = draw::<HeatLanes>(&kit, &m, None, &state, body(w, h));
        let b = draw::<HeatLanes>(&kit, &m, None, &state, body(w, h));
        prop_assert_eq!(a.patch, b.patch);
    }

    #[test]
    fn a_missing_level_is_never_drawn_as_a_colour(spec in arb_spec(), w in 300.0f32..1600.0) {
        let kit = Kit::new();
        let m = model_of(&spec);
        let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(w, 900.0));
        for p in &d.layout.visible {
            for t in p.done.iter().chain(&p.live) {
                let unmarked = matches!(t.look, TileLook::Hatch | TileLook::Missing);
                prop_assert_eq!(unmarked, t.shown == Shown::Missing, "{:?} shown {:?}", t.look, t.shown);
            }
        }
    }

    #[test]
    fn every_lane_node_says_its_readout(spec in arb_spec()) {
        let kit = Kit::new();
        let m = model_of(&spec);
        let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(800.0, 1200.0));
        let nodes = d.scene.semantics();
        for p in d.layout.visible.iter().filter(|p| p.section.is_none()) {
            let n = nodes.iter().find(|n| n.role == Role::ListItem && n.name == p.spoken.0);
            prop_assert!(n.is_some());
            let v = n.and_then(|n| n.value.clone()).unwrap();
            let runs: Vec<&crate::Run> = d.layout.index.runs(&m, &p.key).collect();
            let now = crate::lanes::facts::at_hour(&m, &runs, m.hour).map(|r| crate::lanes::facts::tile(&m, &r.tile));
            let gap = crate::lanes::facts::gap_at(&m, m.hour).is_some();
            if now.is_none() && !gap {
                prop_assert_eq!((v.printed.as_str(), v.spoken.as_str()), ("", crate::lanes::facts::IDLE), "no reading at the playhead leaves the value empty and is spoken as no activity, never Not recorded");
            } else if let Some(t) = now.as_ref().filter(|_| !gap) {
                prop_assert!(v.printed == t.printed(&m.spec.0.hidden).0 || v.printed.is_empty());
            }
        }
    }

    #[test]
    fn hit_testing_finds_the_tile_under_the_point(spec in arb_spec(), fy in 0.2f32..0.8) {
        let kit = Kit::new();
        let m = model_of(&spec);
        let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(800.0, 600.0));
        let g = d.layout.geo;
        for p in d.layout.visible.iter().filter(|p| p.section.is_none()) {
            for t in p.done.iter().chain(&p.live) {
                let r = t.rect.from;
                if r.width() < 3.0 {
                    continue;
                }
                let at = Point::new(r.centre().x, g.rows_top - d.layout.scroll + p.top + r.y0 + r.height() * fy);
                if at.y > g.rows_top + g.viewport || at.x >= g.plot.x1 {
                    continue;
                }
                let got = d.scene.hit(at).and_then(|k| d.picture.target(k));
                prop_assert!(matches!(&got, Some(Target::Body(x)) if *x == t.target), "{got:?} for {:?}", t.target);
            }
        }
    }

    #[test]
    fn no_hit_tooltip_or_node_of_a_run_covers_a_gap_hour(spec in arb_spec(), hour in 100i32..140) {
        let kit = Kit::new();
        let spec = Spec { gap: true, hour: spec.hour.min(hour), ..spec };
        let m = model_of(&spec);
        let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(800.0, 1200.0));
        let g = d.layout.geo;
        let nodes = d.scene.semantics();
        let rows = d.layout.rows(&m);
        for p in d.layout.visible.iter().filter(|p| p.section.is_none()) {
            let runs: Vec<&crate::Run> = d.layout.index.runs(&m, &p.key).collect();
            let holes = crate::lanes::facts::uncovered(&m, &runs);
            for h in m.spec.0.start - 1..=m.hour + 1 {
                let run = widget_core::Rows::position(&rows, &LaneTarget::Run(p.key.clone(), h)).is_some();
                let hole = widget_core::Rows::position(&rows, &LaneTarget::Hole(p.key.clone(), h)).is_some();
                prop_assert_eq!(run, runs.iter().any(|r| r.start == h), "a run of {:?} starting at {}", p.key, h);
                prop_assert_eq!(hole, holes.iter().any(|(a, ..)| *a == h), "a hole of {:?} starting at {}", p.key, h);
            }
        }
        for gap in m.spec.0.gaps.iter().filter(|gap| gap.first <= m.hour) {
            let (gx0, gx1) = (g.x(gap.first), g.x(gap.last.min(m.hour) + 1));
            let mid = f32::midpoint(gx0, gx1);
            let inside = gap.first <= m.hour && m.hour <= gap.last;
            for p in d.layout.visible.iter().filter(|p| p.section.is_none()) {
                for t in p.done.iter().chain(&p.live).filter(|t| matches!(t.target, LaneTarget::Run(..))) {
                    let r = t.rect.from;
                    prop_assert!(gx1 - gx0 < 3.0 || r.x1 <= mid || r.x0 >= mid, "{:?} covers the gap {:?}", t.target, gap);
                }
                let y = g.rows_top - d.layout.scroll + p.top + p.track.centre().y;
                if gx1 - gx0 >= 3.0 && y < g.rows_top + g.viewport {
                    let got = d.scene.hit(Point::new(mid, y)).and_then(|k| d.picture.target(k));
                    prop_assert!(matches!(&got, Some(Target::Body(LaneTarget::Hole(..)))), "{got:?} inside the gap {:?}", gap);
                    if let Some(Target::Body(t)) = got {
                        let tip = crate::lanes::family::tooltip(&m, &d.layout, &t).unwrap();
                        prop_assert_eq!(tip.rows[0].label.as_str(), widget_core::missing::RECORDING_GAP);
                        prop_assert!(matches!(tip.rows[0].value, TipValue::Text(_)), "{:?}", tip.rows);
                    }
                }
                if inside {
                    let n = nodes.iter().find(|n| n.role == Role::ListItem && n.name == p.spoken.0).and_then(|n| n.value.clone()).unwrap();
                    prop_assert_eq!(n.printed.as_str(), widget_core::missing::RECORDING_GAP, "the lane's node at an hour inside a gap says the gap");
                }
            }
        }
    }

    #[test]
    fn any_lanes_delta_round_trips(a in arb_spec(), b in arb_spec()) {
        let (ma, mb) = (model_of(&a), model_of(&b));
        let d = ma.diff(&mb);
        let back = crate::LanesDelta::from_bytes(&d.to_bytes()).unwrap();
        prop_assert_eq!(&back, &d);
        let mut m = ma;
        m.apply(&back).unwrap();
        prop_assert_eq!(m, mb);
    }

    #[test]
    fn advancing_the_hour_is_admitted_by_the_quick_path_as_by_the_whole_check(spec in arb_spec(), more in 1i32..200) {
        let a = model_of(&spec);
        let mut later = spec;
        later.hour = (later.hour + more).min(24 * 60);
        let b = model_of(&later);
        let d = a.diff(&b);
        prop_assert_eq!(a.admits(&d).is_ok(), { let mut x = a.into_model(); x.change(&d).is_ok() && x.check().is_ok() });
    }
}

fn refused() -> Vec<Refused<LanesModel>> {
    let m = convoy(119);
    let s = jan_1936();
    let leak = |k: String| -> &'static str { Box::leak(k.into_boxed_str()) };
    let mut overlapping = m.clone().into_model();
    overlapping.runs.append(crate::Run::key(&RowKey::from("11"), s + 20), vec![crate::Run { lane: RowKey::from("11"), start: s + 20, end: None, tile: level(known(1)) }]).unwrap();
    let mut late = m.clone().into_model();
    late.runs.append(crate::Run::key(&RowKey::from("11"), s + 200), vec![crate::Run { lane: RowKey::from("11"), start: s + 200, end: None, tile: level(known(1)) }]).unwrap();
    let mut unknown = m.clone().into_model();
    unknown.runs.append(crate::Run::key(&RowKey::from("11"), s + 100), vec![crate::Run { lane: RowKey::from("11"), start: s + 100, end: None, tile: Tile::Category("hail".into()) }]).unwrap();
    let mut late_hour = m.clone().into_model();
    late_hour.hour = window().1 + 1;
    let overrun = m.diff(&late_hour);
    let delta = m.diff(&late);
    let unknown_delta = m.diff(&unknown);
    vec![
        Refused::Bytes { bytes: overlapping.to_bytes(), names: Names { row: Some(leak(format!("11@{}", s + 20))), column: None, rule: crate::lanes::model::RUN_ORDER } },
        Refused::Delta { from: m.clone(), delta, names: Names { row: Some(leak(format!("11@{}", s + 200))), column: None, rule: crate::lanes::model::RUN_SPAN } },
        Refused::Delta { from: m.clone(), delta: unknown_delta, names: Names { row: Some(leak(format!("11@{}", s + 100))), column: None, rule: crate::lanes::model::UNKNOWN_CATEGORY } },
        Refused::Delta { from: m, delta: overrun, names: Names { row: None, column: None, rule: crate::lanes::model::WINDOW } },
    ]
}

#[test]
fn refused_lane_bytes_and_deltas_are_refused_by_name() {
    let kit = Kit::new();
    let list = refused();
    let check = kit_of(&kit, &summary, &list, 0);
    let r = kept_matches_full(&check, &[Step { model: Some((convoy(119), None)), revision: 0, size: (720.0, 260.0), pokes: Vec::new() }]);
    assert!(r.is_ok(), "{}", r.unwrap_err());
}

#[test]
fn independent_lane_facts_hold_on_kept_and_rebuilt_panels() {
    let kit = Kit::new();
    let check = kit_of(&kit, &summary, &[], 0);
    let size = (720.0, 260.0);
    let step = |m: Valid<LanesModel>, pokes: Vec<Poke>| Step { model: Some((m, None)), revision: 0, size, pokes };
    let first = convoy(119);
    let mut probe = Panel::<HeatLanes>::new(check.frame.clone(), check.subject.clone(), size);
    probe.set_body(widget_core::Body::Picture);
    probe.set_model(first.clone(), None);
    probe.rebuild(&kit.cx(), Fades::NONE);
    let l = probe.layout().unwrap();
    let ro = l.visible[0].readout.as_ref().unwrap().rect;
    let at = Point::new(ro.centre().x, l.geo.rows_top - l.scroll + ro.centre().y);
    let readout_plain = |p: &Panel<HeatLanes>| {
        let tip = p.tooltip().ok_or("no tooltip")?;
        match &tip.rows[0].value {
            TipValue::Partial { figure, .. } if figure == "40 %" => Ok(()),
            other => Err(format!("{other:?}")),
        }
    };
    let gap_hatched = |p: &Panel<HeatLanes>| {
        let s = jan_1936();
        let shown = p.drawn();
        let lanes_hatched = ["10", "11"].iter().all(|k| shown.iter().any(|d| &*d.subject == *k && d.fact == format!("hole {}", s + 48) && d.shown == Shown::Missing));
        if lanes_hatched { Ok(()) } else { Err(format!("{shown:?}")) }
    };
    let later = |p: &Panel<HeatLanes>| {
        let l = p.layout().ok_or("no layout")?;
        let lane = l.placed(&RowKey::from("10")).ok_or("no lane")?;
        let s = jan_1936();
        let done_has = lane.done.iter().any(|t| t.target == LaneTarget::Run(RowKey::from("10"), s + 72));
        let live_has = lane.live.iter().any(|t| t.target == LaneTarget::Run(RowKey::from("10"), s + 120) && t.shown == Shown::Exact);
        if done_has && live_has { Ok(()) } else { Err(format!("{:?}", (&lane.done, &lane.live))) }
    };
    let facts = [
        Expected { name: "the readout of a partial run keeps its typed reason in the tooltip", steps: vec![step(first.clone(), Vec::new()), step(first.clone(), vec![Poke::Move(at)])], holds: &readout_plain },
        Expected { name: "a recording gap is hatched in every lane", steps: vec![step(first.clone(), Vec::new())], holds: &gap_hatched },
        Expected { name: "a closed run becomes finished and its successor is the open one", steps: vec![step(first, Vec::new()), step(convoy(140), Vec::new())], holds: &later },
    ];
    assert_eq!(expected_facts_hold(&check, &facts), Ok(()));
}

#[test]
fn a_live_run_tile_is_picked_where_it_is_drawn_mid_tween() {
    let kit = Kit::new();
    let cx = kit.cx();
    let s = jan_1936();
    let at = |hour: i32| {
        let mut b = LanesBuilder::new(s + hour, (s, s + 99), Scale::sequential(Format::Integer));
        b.lane("r", LaneHead::named("Region")).run("r", s, None, level(known(40)));
        b.build().unwrap()
    };
    let mut p = Panel::<HeatLanes>::new(widget_core::FrameContent::default(), widget_core::body::Subject { subject: "s".into(), things: "t".into(), loading_label: None, pinned: false }, (720.0, 160.0));
    p.set_body(widget_core::Body::Picture);
    p.set_model(at(40), Some(at(60)));
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &widget_core::Clock::still(0.5));
    let l = p.layout().unwrap();
    let run = LaneTarget::Run(RowKey::from("r"), s);
    let tile = l.visible[0].live.iter().find(|t| t.target == run).unwrap().rect;
    assert!(tile.to.x1 > tile.from.x1 + 8.0, "the open run grows toward the next reading: {tile:?}");
    let x = f32::midpoint(tile.from.x1, f32::midpoint(tile.from.x1, tile.to.x1));
    let y = tile.from.centre().y + l.visible[0].top + l.geo.rows_top - l.scroll;
    let hit = p.pick(Point::new(x, y)).expect("something is under the grown tile");
    assert_eq!(hit.target, Target::Body(run), "halfway to the next reading the tile reaches past its start, and that part is the run");
    let posed_x1 = f32::midpoint(tile.from.x1, tile.to.x1);
    assert!((hit.rect.x1 - posed_x1).abs() < 1e-3, "the hit is the tile as drawn: {} against {posed_x1}", hit.rect.x1);
    let at = Point::new(x, y);
    let _ = p.pointer_move(&cx, at);
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    assert!(p.release(&cx, at, widget_core::Button::Primary).is_empty(), "a run without a drill leaves playback alone");
    assert_eq!(p.tooltip().and_then(|tip| tip.click), None);
}

#[test]
fn the_exact_middle_of_a_gap_where_two_holes_meet_picks_a_hole() {
    let kit = Kit::new();
    let spec = Spec { lanes: vec![vec![(83, 27, 0, Value::Zero), (1, 5, 0, Value::Zero)]], hour: 119, categorical: false, diverging: false, gap: true, section: false, art: false };
    let m = model_of(&spec);
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(800.0, 1200.0));
    let g = d.layout.geo;
    let gap = &m.spec.0.gaps[0];
    let mid = f32::midpoint(g.x(gap.first), g.x(gap.last.min(m.hour) + 1));
    let p = &d.layout.visible[0];
    let tiles = p.done.iter().chain(&p.live);
    assert_eq!(tiles.filter(|t| matches!(t.target, LaneTarget::Hole(..)) && (t.rect.from.x0 == mid || t.rect.from.x1 == mid)).count(), 2, "two holes meet exactly at the middle of the gap");
    let y = g.rows_top - d.layout.scroll + p.top + p.track.centre().y;
    let got = d.scene.hit(Point::new(mid, y)).and_then(|k| d.picture.target(k));
    assert!(matches!(got, Some(Target::Body(LaneTarget::Hole(..)))), "{got:?} where two holes meet");
}

#[test]
fn walking_across_a_lane_at_sub_pixel_steps_always_picks_a_tile_under_the_pointer() {
    let kit = Kit::new();
    let s = jan_1936();
    let mut b = LanesBuilder::new(s + 120, (s, s + 200), Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
    b.category(Category::new("dry", "Dry", Some(Paint::Series(0))))
        .category(Category::new("calm", "Calm", None))
        .category(Category::new("wind", "Wind", Some(Paint::Series(1))));
    b.gap(s + 40, s + 59, widget_core::model::Darkness::Gap, reason("The collector was paused."));
    b.lane("l", LaneHead::named("Sector Alpha"));
    let share = |n: i128| Value::known(Fixed::new(n, 2).unwrap());
    b.run("l", s, Some(s + 19), level(known(35)))
        .run("l", s + 20, Some(s + 39), Tile::Category("dry".into()))
        .run("l", s + 60, Some(s + 74), Tile::Category("calm".into()))
        .run("l", s + 75, Some(s + 89), level(Value::NotApplicable(reason("No traffic"))))
        .run("l", s + 90, Some(s + 104), Tile::Parts(Arc::from([(Arc::from("dry"), share(60)), (Arc::from("wind"), share(40))])))
        .run("l", s + 105, None, level(partial(80)));
    let m = b.build().unwrap();
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(640.0, 200.0));
    let g = d.layout.geo;
    let p = &d.layout.visible[0];
    let tiles: Vec<_> = p.done.iter().chain(&p.live).collect();
    assert!(tiles.len() >= 6, "expected a contiguous run of tiles, got {}", tiles.len());
    let x_min = tiles.iter().map(|t| t.rect.from.x0).fold(f32::INFINITY, f32::min);
    let x_max = tiles.iter().map(|t| t.rect.from.x1).fold(f32::NEG_INFINITY, f32::max);
    let y = g.rows_top - d.layout.scroll + p.top + p.track.centre().y;
    let mut xs = Vec::new();
    let steps = ((x_max - x_min) * 4.0).ceil() as usize;
    for i in 0..=steps {
        xs.push((x_min + i as f32 * 0.25).min(x_max));
    }
    for t in &tiles {
        for edge in [t.rect.from.x0, t.rect.from.x1] {
            for candidate in [edge.next_down(), edge, edge.next_up()] {
                if candidate >= x_min && candidate <= x_max {
                    xs.push(candidate);
                }
            }
        }
    }
    for x in xs {
        let got = d.scene.hit(Point::new(x, y)).and_then(|k| d.picture.target(k));
        let Some(Target::Body(target)) = got else {
            panic!("dropped pointer at x={x} inside [{x_min}, {x_max}]: got {got:?}");
        };
        let under = tiles.iter().any(|t| t.target == target && t.rect.from.x0 <= x && x <= t.rect.from.x1);
        assert!(under, "picked {target:?} at x={x}, which is not under the pointer");
    }
    let mut checked_shared = 0;
    for (i, a) in tiles.iter().enumerate() {
        if matches!(a.look, TileLook::Track | TileLook::Nothing) {
            continue;
        }
        for b_tile in &tiles[i + 1..] {
            if matches!(b_tile.look, TileLook::Track | TileLook::Nothing) {
                continue;
            }
            if a.rect.from.x1 == b_tile.rect.from.x0 {
                let seam = a.rect.from.x1;
                let got = d.scene.hit(Point::new(seam, y)).and_then(|k| d.picture.target(k));
                assert_eq!(got, Some(Target::Body(b_tile.target.clone())), "shared edge at x={seam} must take the later tile");
                checked_shared += 1;
            }
        }
    }
    assert!(checked_shared >= 2, "expected abutting painted tiles to verify shared edges, checked {checked_shared}");
}

fn holes_and_gaps(n: i32) -> Valid<LanesModel> {
    let s = jan_1936();
    let hour = s + 8 * n;
    let mut b = LanesBuilder::new(hour, (s, hour), Scale::sequential(Format::Integer));
    for i in 0..n {
        b.gap(s + 4 * i + 2, s + 4 * i + 2, widget_core::model::Darkness::Gap, reason("The collector was paused."));
        if i == n - 1 {
            b.gap(s + 4 * i + 3, s + 4 * i + 3, widget_core::model::Darkness::Gap, reason("The game was saved."));
        }
    }
    b.lane("r", LaneHead::named("Region"));
    for i in 0..n {
        b.run("r", s + 4 * i, Some(s + 4 * i + 1), level(known(i64::from(i % 50))));
    }
    b.build().unwrap()
}

#[test]
fn moving_within_a_visible_target_has_bounded_work_and_no_allocations() {
    let kit = Kit::new();
    let cx = kit.cx();
    let s = jan_1936();
    let cost = |n: i32| {
        let m = holes_and_gaps(n);
        let mut p = Panel::<HeatLanes>::new(widget_core::FrameContent::default(), widget_core::body::Subject { subject: "s".into(), things: "t".into(), loading_label: None, pinned: false }, (720.0, 160.0));
        p.set_body(widget_core::Body::Picture);
        p.set_model(m.clone(), None);
        p.rebuild(&cx, Fades::NONE);
        p.pose(&cx, &widget_core::Clock::still(0.0));
        let l = p.layout().unwrap();
        let rows = l.rows(&m);
        let runs: Vec<&crate::Run> = l.index.runs(&m, &RowKey::from("r")).collect();
        let holes = crate::lanes::facts::uncovered(&m, &runs);
        for h in s - 1..=m.hour + 1 {
            let lane = RowKey::from("r");
            let run = widget_core::Rows::position(&rows, &LaneTarget::Run(lane.clone(), h)).is_some();
            let hole = widget_core::Rows::position(&rows, &LaneTarget::Hole(lane, h)).is_some();
            assert_eq!(run, runs.iter().any(|r| r.start == h), "a run starting at {h}");
            assert_eq!(hole, holes.iter().any(|(a, ..)| *a == h), "a hole starting at {h}");
        }
        let tail = LaneTarget::Hole(RowKey::from("r"), s + 4 * n);
        let tile = l.visible[0].done.iter().chain(&l.visible[0].live).find(|t| t.target == tail).unwrap().rect.from;
        let y = tile.centre().y + l.geo.rows_top - l.scroll;
        let (a, b) = (Point::new(tile.x0 + 2.0, y), Point::new(tile.x0 + 4.0, y));
        p.pointer_move(&cx, a);
        p.rebuild(&cx, Fades::NONE);
        p.pose(&cx, &widget_core::Clock::still(0.0));
        assert_eq!(p.state().list.hover, Some(tail.clone()), "the trailing hole is hovered");
        crate::work::take(&crate::work::VISITS);
        crate::kit_tests::counting::take();
        let intents = p.pointer_move(&cx, b);
        let allocations = crate::kit_tests::counting::take();
        let visits = crate::work::take(&crate::work::VISITS);
        assert!(intents.is_empty());
        assert_eq!(p.state().list.hover, Some(tail), "the second move stays in the same hole");
        (allocations, visits)
    };
    let (small_allocations, small) = cost(10);
    let (allocations, visits) = cost(1000);
    assert_eq!((small_allocations, allocations), (0, 0), "a move within the hovered hole allocates nothing");
    let bound = |n: i32| 4 * (n.ilog2() as usize + 2);
    assert!(small <= bound(10) && visits <= bound(1000), "checking the hole searches the runs and the gaps, it does not walk them: {small} at 10, {visits} at 1,000");
}

#[test]
fn playhead_and_hover_date_chips_clear_axis_ticks_and_parts_readout_splits_share_and_side() {
    let kit = Kit::new();
    let s = game_base::calendar::first_hour_of_month(1939, 1).unwrap();
    let e = game_base::calendar::first_hour_of_month(1940, 1).unwrap();
    let gap_a = game_base::calendar::first_hour_of_month(1939, 5).unwrap();
    let gap_b = game_base::calendar::first_hour_of_month(1939, 6).unwrap();
    let mut b = LanesBuilder::new(e, (s, e), Scale::sequential(Format::Integer));
    b.category(Category::new("blue", "Side A", Some(Paint::Series(0))))
        .category(Category::new("red", "Side B", Some(Paint::Series(1))));
    b.gap(gap_a, gap_b, widget_core::model::Darkness::Gap, reason("Recording paused."));
    let share = |n: i128| Value::known(Fixed::new(n, 2).unwrap());
    let parts = || Tile::Parts(Arc::from([(Arc::from("blue"), share(78)), (Arc::from("red"), share(22))]));
    b.lane("n", LaneHead::named("Sector North")).lane("s", LaneHead::named("Sector South"));
    b.run("n", s, None, parts()).run("s", s, None, parts());
    let m = b.build().unwrap();
    let rest = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(1040.0, 280.0));
    let ph = rest.layout.playhead_chip.as_ref().expect("playhead chip");
    assert_eq!(ph.date.label, "1 Jan 1940");
    assert!(ph.rect.x1 <= rest.layout.geo.plot.x1, "playhead chip stays within the plot column");
    assert!(!rest.layout.gap_bridges.is_empty(), "shared recording gap bridges across visible lanes");
    let clear = kit.styles.date_chip.clear;
    for t in &rest.layout.ticks {
        assert!(t.x + t.text.width <= ph.rect.x0 - clear || t.x >= ph.rect.x1 + clear, "axis tick overlaps playhead chip");
    }
    let ro = rest.layout.placed(&RowKey::from("n")).unwrap().readout.as_ref().unwrap();
    assert!(ro.text.is_some(), "the parts readout names its largest part");
    let g = rest.layout.geo;
    let mut hovered = LanesState::default();
    hovered.list.hover = Some(LaneTarget::Run(RowKey::from("n"), s));
    hovered.at = Some(scene_marks::Point::new(g.plot.x0 + 1.0, g.rows_top + 4.0));
    let on_hover = draw::<HeatLanes>(&kit, &m, None, &hovered, body(1040.0, 280.0));
    let hc = on_hover.layout.hover_chip.as_ref().expect("hover chip");
    assert_eq!(hc.date.label, game_base::calendar::game_date(on_hover.layout.geo.start).map(|_| widget_core::date::format_day(on_hover.layout.hover.unwrap().0)).unwrap());
    assert!(hc.rect.x0 >= on_hover.layout.geo.plot.x0 && hc.rect.x1 <= on_hover.layout.geo.plot.x1);
    for t in &on_hover.layout.ticks {
        assert!(t.x + t.text.width <= hc.rect.x0 - clear || t.x >= hc.rect.x1 + clear, "axis tick overlaps hover chip");
    }
}

#[test]
fn empty_lanes_draws_sentence_instead_of_blank_canvas() {
    let kit = Kit::new();
    let s = jan_1936();
    let mut b = LanesBuilder::new(s + 24, (s, s + 24), Scale::sequential(Format::Integer));
    b.empty("No air regions active yet at this date.");
    let m = b.build().unwrap();
    assert_eq!(LanesModel::from_bytes(&m.to_bytes()).unwrap().spec.0.empty.as_ref().map(|e| e.label()), Some("No air regions active yet at this date."));
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(640.0, 200.0));
    assert_eq!(HeatLanes::natural(&m, &d.layout, &LanesState::default()), None, "a body that says nothing reports no natural size, so its sentence keeps the interface's size");
    let nodes = d.scene.semantics();
    assert!(nodes.iter().any(|n| n.role == scene_marks::Role::Status && n.name == "No air regions active yet at this date."), "empty lanes states why: {nodes:?}");
    assert!(!nodes.iter().any(|n| n.role == scene_marks::Role::List), "empty lanes omits empty list: {nodes:?}");
}

fn three_regions() -> Valid<LanesModel> {
    let s = jan_1936();
    let spring = first_hour_of_month(1937, 5).unwrap();
    let mut b = LanesBuilder::new(s + 24 * 700, (s, s + 24 * 700), Scale::diverging(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)).around(Fixed::integer(50)));
    b.ends("Enemy", "Friendly");
    for (k, n) in [("1", "Bay of Biscay"), ("2", "English Channel"), ("3", "North Sea")] {
        b.lane(k, LaneHead::named(n));
    }
    b.run("2", spring, None, level(known(70))).run("1", spring + 24, None, level(known(20)));
    b.build().unwrap()
}

#[test]
fn a_lane_dragged_down_saves_the_order_and_its_cross_removes_it() {
    use widget_core::{Button, Hit, Input, Intent};
    let kit = Kit::new();
    let cx = kit.cx();
    let m = three_regions();
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(640.0, 260.0));
    let l = &d.layout;
    let rect = l.lane_rect(&m, &RowKey::from("1")).unwrap();
    let grab = Point::new(rect.x0 + 4.0, rect.centre().y);
    let hit = |t: LaneTarget, r: Rect| Some(Hit { target: t, rect: r, local: Point::new(0.0, 0.0) });
    let press = Input::Press { at: grab, over: hit(LaneTarget::Lane(RowKey::from("1")), rect), button: Button::Primary };
    let (s, _) = HeatLanes::reduce(&m, l, &LanesState::default(), &press, &cx);
    let pitch = l.geo.row_h + kit.styles.heat_lanes.row_gap;
    let to = Point::new(grab.x, grab.y + pitch * 2.0);
    let (s, _) = HeatLanes::reduce(&m, l, &s, &Input::Move { at: to, over: None }, &cx);
    let lifted = draw::<HeatLanes>(&kit, &m, None, &s, body(640.0, 260.0));
    assert!(lifted.layout.placed(&RowKey::from("1")).is_some_and(|p| p.lifted), "the dragged lane rides the lifted plate");
    assert_eq!(lifted.layout.order, [1, 2, 0], "the others make room");
    let (s, intents) = HeatLanes::reduce(&m, &lifted.layout, &s, &Input::Release { at: to, over: None, button: Button::Primary }, &cx);
    let keys = |k: &[&str]| k.iter().map(|k| Arc::from(*k)).collect::<Vec<Arc<str>>>();
    assert_eq!(intents, [Intent::Rows { option: crate::ORDER.into(), keys: keys(&["2", "3", "1"]) }], "the drop saves the order by region id");
    assert_eq!(draw::<HeatLanes>(&kit, &m, None, &s, body(640.0, 260.0)).layout.order, [1, 2, 0], "and the lanes stay where they were dropped until the saved order comes back");

    let p = l.placed(&RowKey::from("2")).unwrap();
    let cross = Rect::new(p.remove.x0, rect.y0 + pitch + p.remove.y0, p.remove.x1, rect.y0 + pitch + p.remove.y1);
    let mut state = LanesState::default();
    for input in [Input::Press { at: cross.centre(), over: hit(LaneTarget::Remove(RowKey::from("2")), cross), button: Button::Primary }, Input::Release { at: cross.centre(), over: hit(LaneTarget::Remove(RowKey::from("2")), cross), button: Button::Primary }] {
        let (next, intents) = HeatLanes::reduce(&m, l, &state, &input, &cx);
        state = next;
        if matches!(input, Input::Release { .. }) {
            assert_eq!(intents, [Intent::Rows { option: crate::PICKS.into(), keys: keys(&["1", "3"]) }], "removing a lane picks the remaining regions, in their order");
        }
    }
    assert_eq!(l.geo.extent, l.geo.lanes_extent, "the lanes end at their last lane");
}

#[test]
fn the_date_card_leads_with_the_pointed_lane_then_the_active_ones_and_folds_the_rest_and_the_value_column_is_headed_now() {
    let kit = Kit::new();
    let s = jan_1936();
    let mut b = LanesBuilder::new(s + 30, (s, s + 30), Scale::sequential(Format::Integer));
    for i in 0..9 {
        b.lane(&format!("{i}"), LaneHead::named(&format!("Sea Zone {i}")));
    }
    for i in [2, 5, 7] {
        b.run(&format!("{i}"), s, None, level(known(10 * i64::from(i))));
    }
    let m = b.build().unwrap();
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(720.0, 420.0));
    let lane = d.layout.placed(&RowKey::from("8")).unwrap();
    let mut state = LanesState::default();
    state.at = Some(Point::new(d.layout.geo.x(s + 10) + 0.5, d.layout.geo.rows_top + lane.top + f32::midpoint(lane.height, 0.0)));
    let d = draw::<HeatLanes>(&kit, &m, None, &state, body(720.0, 420.0));
    let tip = crate::lanes::family::tooltip(&m, &d.layout, &LaneTarget::Lane(RowKey::from("8"))).unwrap();
    let labels: Vec<&str> = tip.rows.iter().map(|r| r.label.as_str()).collect();
    let fold = kit.styles.heat_lanes.tip_lane_count as usize;
    assert_eq!((labels[0], tip.rows[0].strong), ("Sea Zone 8", true), "the pointed lane leads, strong");
    assert_eq!(labels[1..4], ["Sea Zone 2", "Sea Zone 5", "Sea Zone 7"], "then the lanes with something to say");
    assert!(fold >= 3, "the test names three distinct readings");
    assert_eq!(labels[4..], ["5 Others"], "the lanes that share a reading fold into one line counting them");
    assert_eq!(tip.rows[4].value, TipValue::Text(crate::lanes::facts::IDLE.to_owned()), "and say the reading they share");
    assert_eq!(d.layout.now.as_ref().map(|t| t.text.glyphs.len()), Some(crate::lanes::facts::NOW.chars().count()), "the value column is headed Now");
    assert!(d.layout.now.as_ref().is_some_and(|t| t.x >= d.layout.geo.plot.x1), "over the value column, clear of the time axis");
    let band = d.layout.geo.now_band.expect("a legend on top carries the head");
    assert!(band.y1 <= d.layout.geo.rows_top && band.x0 >= d.layout.geo.plot.x1, "Now heads the value column at the top, on the legend's row");
}

#[test]
fn a_folded_legend_keys_the_categories_its_drawn_lanes_show_before_the_rest() {
    let kit = Kit::new();
    let s = jan_1936();
    let mut b = LanesBuilder::new(s + 30, window(), Scale::sequential(Format::Integer));
    let names = ["Clear", "Arctic Water", "Light Rain", "Snow", "Heavy Rain", "Sandstorm", "Blizzard"];
    for (slot, name) in names.iter().enumerate() {
        b.category(Category::new(&name.to_lowercase(), name, Some(Paint::Series(u8::try_from(slot).unwrap()))));
    }
    b.lane("a", LaneHead::named("Northwestern Iberia")).run("a", s, Some(s + 9), Tile::Category("blizzard".into())).run("a", s + 10, None, Tile::Category("clear".into()));
    let m = b.build().unwrap();
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(270.0, 200.0));
    let shown: Vec<&str> = d.layout.legend_marks.hits.iter().filter(|(_, id, _)| !widget_core::legend_toggle::is_more(id)).filter_map(|(_, id, _)| d.layout.legend.entries.iter().find(|e| e.id.as_ref() == Some(id)).map(|e| e.label.as_str())).collect();
    assert!(d.layout.legend_marks.hits.iter().any(|(_, id, _)| widget_core::legend_toggle::is_more(id)), "the narrow legend folds");
    assert_eq!(shown[..2], ["Clear", "Blizzard"], "the categories the lane shows lead, in the model's order");
}

#[test]
fn a_trailing_window_lays_its_axis_on_whole_days_so_the_ticks_hold_still_as_the_hours_pass() {
    let kit = Kit::new();
    let s = jan_1936() + 24 * 40;
    let at = |hour: i32| {
        let mut b = LanesBuilder::new(hour, (hour - 24 * 30, hour), Scale::sequential(Format::Integer));
        b.lane("a", LaneHead::named("Bay Of Biscay")).run("a", hour - 24 * 30, None, level(known(70)));
        let m = b.build().unwrap();
        draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(720.0, 220.0)).layout
    };
    let (a, b) = (at(s + 9), at(s + 10));
    assert_eq!((a.geo.start, a.geo.end), (s - 24 * 30, s + 23), "from the start of the window's first day to the end of its last");
    assert_eq!((b.geo.start, b.geo.end, &b.ticks), (a.geo.start, a.geo.end, &a.ticks), "an hour later the axis and its ticks have not moved");
    let mut state = LanesState::default();
    state.at = Some(Point::new(a.geo.x(s - 24 * 30 + 2) + 0.5, a.geo.rows_top + 4.0));
    let mut b = LanesBuilder::new(s + 9, (s + 9 - 24 * 30, s + 9), Scale::sequential(Format::Integer));
    b.lane("a", LaneHead::named("Bay Of Biscay")).run("a", s + 9 - 24 * 30, None, level(known(70)));
    let m = b.build().unwrap();
    assert!(draw::<HeatLanes>(&kit, &m, None, &state, body(720.0, 220.0)).layout.hover.is_none(), "the hours before the window read nothing");
}

#[test]
fn the_axis_starts_at_the_quarter_of_the_first_activity_and_the_legend_moves_aside_only_when_wide() {
    let kit = Kit::new();
    let m = three_regions();
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(640.0, 260.0));
    assert_eq!(d.layout.geo.start, first_hour_of_month(1937, 4).unwrap(), "never an empty 1936: the axis starts on the quarter of the first reading with activity");
    assert!(d.layout.ticks.iter().all(|t| t.x >= d.layout.geo.plot.x0), "{:?}", d.layout.ticks);
    let low_high: Vec<String> = d.layout.legend.ramp.iter().flat_map(|r| [r.low.0.clone(), r.high.0.clone()]).collect();
    assert_eq!(low_high, ["Enemy", "Friendly"], "the ramp names its ends");
    let mut side = m.clone().into_model();
    side.spec.0.legend = widget_core::legend_at::LegendAt::Side;
    let wide = draw::<HeatLanes>(&kit, &side, None, &LanesState::default(), body(640.0, 260.0));
    let (r, at) = wide.layout.geo.legend.unwrap();
    assert_eq!(at, widget_core::legend_at::LegendAt::Side);
    assert!(r.x0 > wide.layout.geo.plot.x1, "Side puts the keys right of the plot");
    let medium = draw::<HeatLanes>(&kit, &side, None, &LanesState::default(), body(380.0, 260.0));
    assert_eq!(medium.layout.geo.legend.map(|(_, at)| at), Some(widget_core::legend_at::LegendAt::Top), "and falls back to Top below wide");
    let compressed = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(260.0, 260.0));
    let lane = compressed.layout.placed(&RowKey::from("2")).unwrap();
    assert!(lane.track.y0 >= kit.styles.heat_lanes.label_height && compressed.layout.geo.plot.x0 == compressed.layout.geo.body.x0, "compressed: the name and value move above the lane and the track takes the full width");
    let tiny = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(180.0, 260.0));
    assert!(tiny.layout.placed(&RowKey::from("2")).unwrap().readout.is_none(), "tiny: the value moves to the hover card");
}

#[test]
fn a_legend_entry_hides_its_category_and_the_last_one_shown_cannot_be_hidden() {
    use widget_core::{Button, Hit, Input, Intent};
    let kit = Kit::new();
    let cx = kit.cx();
    let s = jan_1936();
    let model = |hidden: &[&str]| {
        let mut b = LanesBuilder::new(s + 9, (s, s + 9), Scale::sequential(Format::Integer));
        b.category(Category::new("snow", "Snow", Some(Paint::Series(0)))).category(Category::new("rain", "Rain", Some(Paint::Series(1))));
        b.hidden(&hidden.iter().map(|h| Arc::from(*h)).collect::<Vec<Arc<str>>>());
        b.lane("a", LaneHead::named("A")).run("a", s, None, Tile::Category("snow".into()));
        b.build().unwrap()
    };
    let click = |m: &LanesModel, id: &str| {
        let d = draw::<HeatLanes>(&kit, m, None, &LanesState::default(), body(640.0, 200.0));
        let (rect, ..) = d.layout.legend_marks.hits.iter().find(|(_, h, _)| &**h == id).cloned().expect("a legend entry is a target");
        assert!(d.scene.semantics().iter().any(|n| n.role == Role::Button && n.pressed.is_some() && n.bounds == rect), "and a toggle button");
        let hit = Some(Hit { target: LaneTarget::Legend(Arc::from(id)), rect, local: Point::new(0.0, 0.0) });
        let (st, _) = HeatLanes::reduce(m, &d.layout, &LanesState::default(), &Input::Press { at: rect.centre(), over: hit.clone(), button: Button::Primary }, &cx);
        HeatLanes::reduce(m, &d.layout, &st, &Input::Release { at: rect.centre(), over: hit, button: Button::Primary }, &cx).1
    };
    assert_eq!(click(&model(&[]), "snow"), [Intent::Rows { option: widget_core::legend_toggle::OPTION.into(), keys: vec![Arc::from("snow")] }], "hiding saves the entry's id");
    let hidden = model(&["snow"]);
    let d = draw::<HeatLanes>(&kit, &hidden, None, &LanesState::default(), body(640.0, 200.0));
    let lane = d.layout.placed(&RowKey::from("a")).unwrap();
    assert!(lane.live.iter().all(|t| t.look == TileLook::Track), "its data leaves the chart");
    assert_eq!(lane.spoken.1, widget_core::legend_toggle::HIDDEN, "a hidden series says so, never the dash of a reading not recorded");
    assert!(d.layout.legend.entries.iter().any(|e| e.label == "Snow" && e.hidden), "and the entry stays in the legend, dimmed");
    assert_eq!(click(&model(&["snow"]), "rain"), Vec::<Intent>::new(), "the last entry shown cannot be hidden");
    assert_eq!(click(&model(&["snow"]), "snow"), [Intent::Rows { option: widget_core::legend_toggle::OPTION.into(), keys: Vec::new() }], "clicking it again shows it");
}

#[test]
fn more_opens_the_legend_to_every_category_each_one_hideable_and_fewer_folds_it_back() {
    use widget_core::{Button, Hit, Input};
    use widget_core::legend_toggle::MORE_ID;
    let kit = Kit::new();
    let cx = kit.cx();
    let s = jan_1936();
    let names: Vec<String> = (0..24).map(|i| format!("Weather Kind {i}")).collect();
    let mut b = LanesBuilder::new(s + 9, (s, s + 9), Scale::sequential(Format::Integer));
    for (i, n) in names.iter().enumerate() {
        b.category(Category::new(&format!("c{i}"), n, Some(Paint::Series(u8::try_from(i % 8).unwrap()))));
    }
    b.lane("a", LaneHead::named("A")).run("a", s, None, Tile::Category("c0".into()));
    let m = b.build().unwrap();
    let at = |state: &LanesState| draw::<HeatLanes>(&kit, &m, None, state, body(420.0, 260.0));
    let press = |state: &LanesState, id: &str| {
        let d = at(state);
        let (rect, ..) = d.layout.legend_marks.hits.iter().find(|(_, h, _)| &**h == id).cloned().expect("the entry is a target");
        let hit = Some(Hit { target: LaneTarget::Legend(Arc::from(id)), rect, local: Point::new(0.0, 0.0) });
        let (st, _) = HeatLanes::reduce(&m, &d.layout, state, &Input::Press { at: rect.centre(), over: hit.clone(), button: Button::Primary }, &cx);
        HeatLanes::reduce(&m, &d.layout, &st, &Input::Release { at: rect.centre(), over: hit, button: Button::Primary }, &cx)
    };
    let shut = at(&LanesState::default());
    let ids = |d: &crate::kit_tests::Drawn<HeatLanes>| d.layout.legend_marks.hits.iter().map(|(_, h, _)| h.clone()).collect::<Vec<Arc<str>>>();
    assert!(ids(&shut).iter().any(|h| &**h == MORE_ID) && ids(&shut).len() < names.len(), "a full legend folds behind +N More");
    let tip = shut.layout.legend_marks.more_tip().expect("More lists its categories");
    assert!(tip.rows.iter().any(|row| row.label.starts_with("Weather Kind") && row.swatch.is_some()));
    let collapsed = shut.scene.semantics().into_iter().find(|n| n.role == Role::Button && n.name.starts_with(&tip.title)).unwrap();
    assert_eq!(collapsed.value.as_ref().map(|v| v.printed.as_str()), Some("Collapsed"));
    assert_eq!(collapsed.pressed, None, "More opens the list rather than toggling a series");
    let (open, intents) = press(&LanesState::default(), MORE_ID);
    assert!(open.legend_open && intents.is_empty(), "More opens the legend and changes no option");
    let opened = at(&open);
    assert!((0..names.len()).all(|i| ids(&opened).iter().any(|h| **h == *format!("c{i}"))), "every category is in the opened legend, each one a toggle");
    let expanded = opened.scene.semantics().into_iter().find(|n| n.role == Role::Button && n.name == widget_core::paint::FEWER).unwrap();
    assert_eq!(expanded.value.as_ref().map(|v| v.printed.as_str()), Some("Expanded"));
    let (shut_again, _) = press(&open, MORE_ID);
    assert!(!shut_again.legend_open, "Fewer folds it back");
}

#[test]
fn a_lane_that_becomes_active_slides_in_at_the_top_and_reduced_motion_snaps() {
    use widget_core::Clock;
    let kit = Kit::new();
    let cx = kit.cx();
    let s = jan_1936();
    let model = |lanes: &[&str]| {
        let mut b = LanesBuilder::new(s + 9, (s, s + 9), Scale::sequential(Format::Integer));
        for k in lanes {
            b.lane(k, LaneHead::named(&format!("Region {k}"))).run(k, s, None, level(known(5)));
        }
        b.build().unwrap()
    };
    let frame = widget_core::FrameContent { title: "Lanes".into(), ..widget_core::FrameContent::default() };
    let subject = widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false };
    let run = |reduced: bool| {
        let mut p = Panel::<HeatLanes>::new(frame.clone(), subject.clone(), (640.0, 260.0));
        p.set_body(widget_core::Body::Picture);
        p.set_model(model(&["2", "3"]), None);
        p.rebuild(&cx, Fades::NONE);
        p.pose(&cx, &Clock::still(0.0));
        p.set_model(model(&["1", "2", "3"]), None);
        p.rebuild(&cx, Fades::NONE);
        let tick = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing: true, reduced, reset: false };
        p.pose(&cx, &tick);
        let l = p.layout().unwrap();
        let rest = l.geo.rows_top + l.placed(&RowKey::from("1")).unwrap().top - l.scroll;
        let at = |p: &Panel<HeatLanes>| p.scene().transform(crate::lanes::marks::lane_slot("1")).unwrap().translate.y;
        let first = at(&p);
        for _ in 0..40 {
            p.pose(&cx, &tick);
        }
        (first, rest, at(&p))
    };
    let (y, rest, landed) = run(false);
    assert!(y < rest - 1.0, "the new lane starts above its place and slides down into it: {y} against {rest}");
    assert!((landed - rest).abs() < 1.0, "and lands on it: {landed} against {rest}");
    let (y, rest, _) = run(true);
    assert!((y - rest).abs() < 1.0, "reduced motion puts it in place at once");
}

#[test]
fn a_clicked_region_drills_into_its_scores_as_mirrored_columns_with_its_peak_and_ships() {
    use widget_core::{Button, Hit, Input, Intent};
    let kit = Kit::new();
    let cx = kit.cx();
    let s = jan_1936();
    let top = scored(140, false);
    let d = draw::<HeatLanes>(&kit, &top, None, &LanesState::default(), body(640.0, 260.0));
    assert!(d.layout.detail.is_none(), "the top level draws no detail");
    assert!(d.layout.visible.iter().find(|l| l.key == RowKey::from("10")).is_some_and(|l| l.cue.as_ref().is_some_and(|(_, t, _)| t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>() == widget_core::paint::DRILL_CUE)), "a lane that drills shows the cue at rest");
    let rect = d.layout.lane_rect(&top, &RowKey::from("10")).unwrap();
    let hit = Some(Hit { target: LaneTarget::Lane(RowKey::from("10")), rect, local: Point::new(0.0, 0.0) });
    let mut state = LanesState::default();
    let mut drilled = Vec::new();
    for input in [Input::Press { at: rect.centre(), over: hit.clone(), button: Button::Primary }, Input::Release { at: rect.centre(), over: hit, button: Button::Primary }] {
        let (next, intents) = HeatLanes::reduce(&top, &d.layout, &state, &input, &cx);
        state = next;
        drilled.extend(intents);
    }
    assert!(matches!(&drilled[..], [Intent::Drill(into)] if &*into.title == "English Channel Air Superiority" && into.ids == [Arc::from("10")]), "a click on a lane drills into its region: {drilled:?}");
    let hover = (s + 10, d.layout.geo.x(s + 10));
    let card = crate::lanes::family::tooltip(&top, &crate::LanesLayout { hover: Some(hover), ..d.layout }, &LaneTarget::Lane(RowKey::from("10"))).unwrap();
    assert!(matches!(&card.rows[0].value, TipValue::Text(t) if t == "70 % · 3,896 : 1,200"), "the hover card adds both scores: {:?}", card.rows);
    let control = crate::lanes::model::Score { lane: RowKey::from("10"), start: s, end: None, friendly: known(1_200), enemy: known(3_896) };
    let said = |state: &str, score: &crate::lanes::model::Score| crate::lanes::scores::state_and_share(state, score);
    assert_eq!(said("Enemy", &control).as_deref(), Some("Enemy · Share 76%"), "a controlled cell says its state once, then that side's share of the score");
    assert_eq!(said("Contested", &control).as_deref(), Some("Contested · Enemy 76%"), "a contested cell names the side whose share it gives");
    let fixed = |raw: i64| widget_core::Value::known(Fixed::from_i64(raw, 5).unwrap());
    assert_eq!(said("Friendly", &crate::lanes::model::Score { friendly: fixed(250_000), enemy: fixed(0), ..control.clone() }).as_deref(), Some("Friendly · Share 100%"), "a one-sided score of mixed decimals still gives its share");
    assert_eq!(said("Contested", &crate::lanes::model::Score { friendly: known(0), enemy: known(0), ..control }), None, "no score, no share");

    let m = scored(140, true);
    let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(640.0, 260.0));
    let detail = d.layout.detail.as_ref().expect("a drilled region draws its scores");
    assert_eq!(detail.peak.as_ref().map(|(.., said)| said.as_str()), Some("Peak 3,896"), "one scale for both sides, named by its peak");
    assert!(detail.columns.iter().all(|c| c.friendly.to.y1 == detail.mid && c.enemy.to.y0 == detail.mid), "friendly rises and enemy falls from one line");
    let tallest = detail.columns.iter().map(|c| c.friendly.to.height()).fold(0.0f32, f32::max);
    assert!((tallest - detail.plot.height() / 2.0).abs() < 0.5, "the peak fills its half");
    assert_eq!(detail.missing.len(), 1, "the unrecorded enemy score is hatched");
    assert_eq!(detail.ships.as_ref().map(|(.., said)| said.clone()), Some(format!("Ships At {}: 0 Own · 452 Enemy", widget_core::date::format_day(m.hour))));
    assert_eq!(d.layout.placed(&RowKey::from("10")).unwrap().remove, Rect::default(), "and cannot be removed");
    assert_eq!(HeatLanes::drillable(&m).map(|d| d.trail.len()), Some(1));
    assert_eq!(HeatLanes::natural(&m, &d.layout, &LanesState::default()), Some(widget_core::natural::Natural::FILLS), "its scores fill the body down to the time axis, so the foot stays under them, never on them");
}

fn regions(drilled: bool) -> Valid<LanesModel> {
    let s = jan_1936();
    let hour = s + 140;
    let mut b = LanesBuilder::new(hour, window(), Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)).unit("%"));
    b.scored("Air Score");
    let into = |k: &str, n: &str| widget_core::drill::Into { ids: vec![Arc::from(k)], name: Arc::from(n), title: Arc::from(format!("{n} Air Superiority")), view: None };
    let lanes: &[(&str, &str)] = if drilled { &[("2", "Belarus")] } else { &[("1", "Northern France"), ("2", "Belarus"), ("3", "Novgorod")] };
    for (k, n) in lanes {
        b.lane(k, LaneHead::named(n));
    }
    for (k, _) in lanes {
        b.run(k, s, None, level(known(70)));
    }
    for (k, _) in lanes {
        b.score(k, s, None, known(3_000), known(900));
    }
    match drilled {
        true => b.drill(widget_core::Drillable { trail: vec![into("2", "Belarus")], ..widget_core::Drillable::default() }),
        false => b.drill(widget_core::Drillable { parts: lanes.iter().map(|(k, n)| (Arc::from(*k), into(k, n))).collect(), ..widget_core::Drillable::default() }),
    };
    b.build().unwrap()
}

#[test]
fn a_drilled_region_rises_while_the_others_slide_out_and_the_detail_grows_from_it_then_shrinks_back_into_it_and_reduced_motion_snaps() {
    use scene_marks::Key;
    let kit = Kit::new();
    let cx = kit.cx();
    let fades = Fades { enter: cx.tokens.motion.enter.seconds(), exit: cx.tokens.motion.exit.seconds() };
    let mut p = Panel::<HeatLanes>::new(widget_core::FrameContent { title: "Air Superiority".into(), ..widget_core::FrameContent::default() }, widget_core::body::Subject { subject: "s".into(), things: "t".into(), loading_label: None, pinned: false }, (640.0, 360.0));
    p.set_body(widget_core::Body::Picture);
    p.set_model(regions(false), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &widget_core::Clock::still(0.0));
    let slot = |k: &str| Key::of(("heat-lanes", "slot", "lane", k));
    let detail = Key::of(("heat-lanes", "slot", "detail"));
    let y = |p: &Panel<HeatLanes>, k: &str| p.scene().transform(slot(k)).unwrap_or_else(|| panic!("no slot for lane {k}")).translate.y;
    let (rest_2, rest_1, rest_3) = (y(&p, "2"), y(&p, "1"), y(&p, "3"));
    assert!(rest_2 > rest_1, "Belarus sits below Northern France at the top level");

    p.set_model(regions(true), None);
    p.rebuild(&cx, fades);
    let step = widget_core::Clock { dt: 0.03, fraction: 0.0, interval: 1.0, playing: false, reduced: false, reset: false };
    p.pose(&cx, &step);
    let top = p.layout().unwrap().geo.rows_top;
    let rising = y(&p, "2");
    assert!(rising > top + 1.0 && rising < rest_2, "the drilled region is on its way up to the top: {rising} between {top} and {rest_2}");
    let leaving = y(&p, "1");
    assert!(leaving > rest_1, "the other regions slide out below: {leaving} past {rest_1}");
    assert!((y(&p, "3") - leaving - (rest_3 - rest_1)).abs() < 1.0, "together, keeping their spacing");
    let lane = p.layout().unwrap().drill.grow.expect("a drilled lane");
    let area = p.layout().unwrap().detail.as_ref().expect("a drilled detail").area;
    let grown = p.scene().transform(detail).unwrap().scale;
    assert!(grown.y < 0.9, "the detail grows down from the region's lane: {grown:?}");
    for _ in 0..120 {
        p.pose(&cx, &step);
    }
    assert!((y(&p, "2") - top).abs() < 1.0, "and settles at the top");
    assert!((p.scene().transform(detail).unwrap().scale.y - 1.0).abs() < 1e-3, "the detail at full size");
    assert!(p.scene().transform(slot("1")).is_none(), "the others have left the scene once out of sight below");

    p.set_model(regions(false), None);
    p.rebuild(&cx, fades);
    p.pose(&cx, &step);
    let returning = y(&p, "1");
    assert!(returning > rest_1 + 1.0, "going back, the others slide in from below: {returning} below {rest_1}");
    let shrinking = p.scene().transform(detail).expect("the detail is held while it leaves");
    let goal = lane.height() / area.height();
    assert!(shrinking.scale.y < 1.0 && shrinking.scale.y > goal, "while the detail shrinks back toward the lane: {} between {goal} and 1", shrinking.scale.y);
    let mut last = shrinking;
    for _ in 0..120 {
        p.pose(&cx, &step);
        if let Some(t) = p.scene().transform(detail) {
            last = t;
        }
    }
    let landed = Point::new(last.translate.x + area.x0 * last.scale.x, last.translate.y + area.y0 * last.scale.y);
    assert!((last.scale.y * area.height() - lane.height()).abs() < 1.0 && (landed.y - lane.y0).abs() < 1.0, "into the lane's rectangle: {last:?}, its top at {} for {}", landed.y, lane.y0);
    assert!(p.scene().transform(detail).is_none(), "and is gone once it is there");
    assert!((y(&p, "1") - rest_1).abs() < 1.0 && (y(&p, "2") - rest_2).abs() < 1.0, "and every region settles in its place");

    p.set_model(regions(true), None);
    p.rebuild(&cx, fades);
    p.pose(&cx, &widget_core::Clock { reduced: true, ..step });
    assert_eq!(y(&p, "2"), top.round(), "reduced motion snaps to the top, on the whole pixel every slide is drawn at");
    assert_eq!(p.scene().transform(detail).unwrap().scale.y, 1.0);
}

#[test]
fn a_lane_name_column_grows_to_its_longest_name_before_the_plot_shrinks_below_its_least() {
    let kit = Kit::new();
    let s = jan_1936();
    let names = ["Western Marrowfen Approaches", "Eastern Vessin Gulf", "Bay of Lunmark"];
    let mut b = LanesBuilder::new(s + 30, window(), Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
    for (i, n) in names.iter().enumerate() {
        let k = i.to_string();
        b.lane(&k, LaneHead::named(n));
        b.run(&k, s, None, level(known(40)));
    }
    let m = b.build().unwrap();
    for w in [560.0, 420.0, 360.0] {
        let d = draw::<HeatLanes>(&kit, &m, None, &LanesState::default(), body(w, 220.0));
        let plot = d.layout.geo.plot.width();
        let cut: Vec<String> = d.layout.visible.iter().filter_map(|p| p.name.as_ref()).map(|(_, _, t, _)| t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()).filter(|t| t.ends_with('\u{2026}')).collect();
        let least = kit.styles.frame.time_plot_least;
        assert!(cut.is_empty() || plot <= least + 1.0, "at {w} px a name is cut ({cut:?}) while the plot keeps {plot} pt, more than its least {least}");
        assert!(plot >= least - 1.0 || d.layout.geo.stacked, "at {w} px the plot keeps its least width: {plot}");
    }
}

#[test]
fn a_reading_the_shown_decimals_would_cut_to_a_bound_prints_its_exact_figure_in_the_hover() {
    let format = widget_core::Format::Number(widget_core::NumberFormat::new(1).signed());
    let tiny = widget_core::fact::printed(&Value::known(Fixed::new(-4_000, 5).unwrap()), &format);
    assert!(tiny.unabbreviated.contains('<'), "one decimal cuts it to a bound: {}", tiny.unabbreviated);
    assert_eq!(crate::lanes::facts::exact_where_cut(&tiny).unabbreviated, format!("{}0.04", widget_core::format::MINUS));
    let plain = widget_core::fact::printed(&Value::known(Fixed::new(-122_831, 5).unwrap()), &format);
    assert_eq!(crate::lanes::facts::exact_where_cut(&plain).unabbreviated, plain.unabbreviated, "a reading the shown decimals hold keeps its shown form");
}

#[test]
fn the_hover_card_leads_with_the_lane_under_the_pointer_floating_or_docked() {
    let kit = Kit::new();
    let cx = kit.cx();
    let least = kit.styles.details.pane_least_lines_count as usize;
    let s = jan_1936();
    for readings in [[70, 40, 55, 20], [70, 70, 40, 70]] {
        let mut b = LanesBuilder::new(s + 140, window(), Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)).unit("%"));
        for ((k, n), v) in [("1", "Northern France"), ("2", "Belarus"), ("3", "Novgorod"), ("4", "Karelia")].into_iter().zip(readings) {
            b.lane(k, LaneHead::named(n));
            b.run(k, s, None, level(known(v)));
        }
        let mut p = Panel::<HeatLanes>::new(widget_core::FrameContent::default(), widget_core::body::Subject { subject: "s".into(), things: "t".into(), loading_label: None, pinned: false }, (1100.0, 300.0));
        p.set_body(widget_core::Body::Picture);
        p.set_model(b.build().unwrap(), None);
        p.rebuild(&cx, Fades::NONE);
        p.pose(&cx, &widget_core::Clock::still(0.0));
        let l = p.layout().unwrap();
        let lane = l.placed(&RowKey::from("3")).unwrap();
        let tile = lane.done.first().or(lane.live.first()).unwrap().rect.to;
        let at = Point::new(tile.centre().x, tile.centre().y + lane.top + l.geo.rows_top - l.scroll);
        let _ = p.pointer_move(&cx, at);
        p.rebuild(&cx, Fades::NONE);
        p.pose(&cx, &widget_core::Clock::still(0.0));
        let floating = p.tooltip().expect("a hover card");
        let held = LaneTarget::Lane(RowKey::from("1"));
        let docked = HeatLanes::details(p.model().unwrap(), p.layout().unwrap(), p.state(), Some(&held), least).expect("a docked card");
        for (how, tip) in [("floating", floating), ("docked over a card held from the first lane", docked)] {
            assert_eq!((tip.rows[0].label.as_str(), tip.rows[0].strong), ("Novgorod", true), "{readings:?} {how}: the lane under the pointer leads the card, marked as the hovered lane: {:?}", tip.rows);
            assert_eq!(tip.rows[0].value, TipValue::Figure(format!("{} %", readings[2])), "and its figure carries the view's unit");
        }
    }
}
