use std::sync::Arc;

use proptest::prelude::*;
use scene_marks::{Fades, Point, Rect, Role};
use widget_core::model::{Codec, Model, Paint, RowKey, Valid};
use widget_core::testing::{Expected, KeptKit, Names, Poke, Refused, Step, expected_facts_hold, kept_matches_full};
use widget_core::tooltip::TipValue;
use widget_core::value::Reason;
use widget_core::{Art, Family, Fixed, Format, Panel, Shown, Target, Value};

use crate::matrix::layout::{CellLook, MatrixLayout, MatrixState, MatrixTarget};
use crate::scale::{Category, Scale};
use crate::kit_tests::{Kit, at_least, draw, known, partial, reason, records, unread};
use crate::{Entry, HeatMatrix, Head, MatrixBuilder, MatrixModel};

fn head(name: &str, i: usize) -> Head {
    Head::named(name).art(Art::new(format!("flag:{i}"), name.chars().take(3).collect::<String>())).paint(Paint::Series((i % 20) as u8))
}

fn small() -> Valid<MatrixModel> {
    let mut b = MatrixBuilder::new(240, Scale::diverging(Format::Integer).fixed(Fixed::integer(-100), Fixed::integer(100)));
    b.corner("Opinion of ↓ · toward →");
    for (k, n, g) in [("ENG", "United Kingdom", ("f1", "Allies")), ("FRA", "France", ("f1", "Allies")), ("GER", "German Reich", ("f2", "Axis"))] {
        b.column(k, Head::named(n).group(g.0, g.1));
    }
    b.row("ENG", Head::named("United Kingdom").group("f1", "Allies")).cell("ENG", Entry::word("—")).cell("FRA", Entry::value(known(50))).cell("GER", Entry::value(known(-80)));
    b.row("GER", Head::named("German Reich").group("f2", "Axis")).absent(Entry::word("No relation")).cell("FRA", Entry::value(Value::NotRecorded(reason("Opinions not recorded")))).cell("GER", Entry::word("—"));
    b.build().unwrap()
}

fn body(w: f32, h: f32) -> Rect {
    Rect::new(0.0, 0.0, w, h)
}

fn shown(l: &MatrixLayout, row: &str, column: &str) -> Option<Shown> {
    HeatMatrix::drawn(&small(), l).into_iter().find(|d| &*d.subject == format!("{row}/{column}")).map(|d| d.shown)
}

#[test]
fn a_matrix_reads_its_cells_by_key_and_says_each_state() {
    let kit = Kit::new();
    let m = small();
    let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(520.0, 260.0));
    assert_eq!(shown(&d.layout, "ENG", "FRA"), Some(Shown::Exact));
    assert_eq!(shown(&d.layout, "GER", "FRA"), Some(Shown::Missing));
    assert_eq!(shown(&d.layout, "GER", "ENG"), Some(Shown::Exact), "a word cell is a known state");
    let tip = crate::matrix::family::tooltip(&m, &d.layout, &MatrixTarget::Cell(RowKey::from("GER"), Arc::from("FRA"))).unwrap();
    assert_eq!(tip.rows[0].value, TipValue::NotRecorded("Opinions not recorded".into()));
    assert_eq!(tip.title, "German Reich → France");
    let words = crate::matrix::family::tooltip(&m, &d.layout, &MatrixTarget::Cell(RowKey::from("GER"), Arc::from("ENG"))).unwrap();
    assert_eq!(words.rows[0].value, TipValue::Text("No relation".into()));
    let labels: Vec<String> = d.layout.bands.iter().filter_map(|b| b.label.as_ref()).map(|(_, t)| t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()).collect();
    assert_eq!(labels, ["Allies", "Axis"], "column groups are labelled over their span");
    let nodes = d.scene.semantics();
    let cell = nodes.iter().find(|n| n.role == Role::Cell && n.name == "German Reich → France").expect("the cell is a node");
    assert_eq!(cell.value.as_ref().map(|v| v.spoken.as_str()), Some("Not recorded"));
}

#[test]
fn the_builder_refuses_what_a_matrix_cannot_draw_by_name() {
    let seq = || MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    let mut b = seq();
    b.column("A", Head::named("A"));
    b.row("r", Head::named("R")).cell("B", Entry::value(known(1)));
    let e = b.build().unwrap_err();
    assert_eq!((e.rule.as_str(), e.column.as_deref()), (crate::matrix::model::UNKNOWN_COLUMN, Some("B")));
    let mut b = seq();
    b.column("A", Head::named("A"));
    b.row("r", Head::named("R")).cell("A", Entry::value(known(-1)));
    assert_eq!(b.build().unwrap_err().rule, crate::scale::NEGATIVE_SEQUENTIAL);
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(10)));
    b.column("A", Head::named("A"));
    b.row("r", Head::named("R")).cell("A", Entry::value(known(11)));
    let e = b.build().unwrap_err();
    assert_eq!((e.rule.as_str(), e.row.as_ref().map(RowKey::as_str)), (crate::scale::OUTSIDE_RANGE, Some("r")));
    let mut b = seq();
    b.column("A", Head::named("A"));
    b.row("r", Head::named("R")).cell("A", Entry::category("broken"));
    assert_eq!(b.build().unwrap_err().rule, crate::matrix::model::UNKNOWN_CATEGORY);
    let mut b = seq();
    b.row("r", Head::named("R"));
    b.row("r", Head::named("R2"));
    assert_eq!(b.build().unwrap_err().rule, crate::matrix::model::DUPLICATE_KEY);
    let mut b = seq();
    b.column("A", Head::named("A").paint(Paint::Role(scene_style::ColourRole::Accent)));
    assert_eq!(b.build().unwrap_err().rule, crate::scale::ROLE_PAINT);
    let mut b = seq();
    b.column("A", Head::named("A"));
    b.row("r", Head::named("R")).cell("A", Entry::value(known(1))).cell("A", Entry::value(known(2)));
    assert_eq!(b.build().unwrap_err().rule, crate::matrix::model::UNSORTED);
    let mut b = seq();
    b.row("r", Head::named("R")).margin(known(3));
    assert_eq!(b.build().unwrap_err().rule, crate::matrix::model::NO_MARGIN);
    assert_eq!(MatrixBuilder::new(1, Scale::diverging(Format::Integer).fixed(Fixed::integer(5), Fixed::integer(5))).build().unwrap_err().rule, crate::scale::EMPTY_RANGE);
}

#[test]
fn a_range_from_the_data_ignores_missing_cells_and_an_at_least_extreme_keeps_its_bound() {
    let build = |cells: Vec<Value>| {
        let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
        for i in 0..cells.len() {
            b.column(&format!("c{i}"), Head::named("C"));
        }
        let mut r = b.row("r", Head::named("R"));
        for (i, v) in cells.into_iter().enumerate() {
            r = r.cell(&format!("c{i}"), Entry::value(v));
        }
        b.build().unwrap()
    };
    let c = crate::matrix::facts::census(&build(vec![known(10), unread(), known(40)]));
    assert_eq!((c.span.low.clone(), c.span.high.clone()), (Value::Zero, known(40)), "an unread cell is not a zero and not an extreme");
    assert!(c.seen.missing);
    let c = crate::matrix::facts::census(&build(vec![known(10), at_least(70)]));
    assert!(matches!(c.span.high, Value::Partial { bound: widget_core::value::Bound::AtLeast, .. }), "{:?}", c.span.high);
    let c = crate::matrix::facts::census(&build(vec![unread()]));
    assert!(!c.span.known(), "no recorded figure means no range, never a range of zero");
}

#[test]
fn a_diverging_midpoint_sits_exactly_at_the_middle_of_the_ramp() {
    let m = |v: Value| {
        let mut b = MatrixBuilder::new(1, Scale::diverging(Format::Integer).around(Fixed::integer(50)));
        b.column("a", Head::named("A")).column("b", Head::named("B"));
        b.row("r", Head::named("R")).cell("a", Entry::value(v)).cell("b", Entry::value(known(90)));
        b.build().unwrap()
    };
    let c = crate::matrix::facts::census(&m(known(50)));
    assert_eq!(c.span.position(Fixed::integer(50)), Some(f32::midpoint(0.0, 1.0)));
    assert_eq!((c.span.low.clone(), c.span.high.clone()), (known(10), known(90)), "the data range is symmetric about the midpoint");
    assert_eq!(c.span.position(Fixed::integer(90)), Some(1.0));
    assert_eq!(c.span.position(Fixed::integer(10)), Some(0.0));
}

#[test]
fn every_missing_state_a_cell_can_report_draws_a_different_scene_and_a_partial_one_draws_plain() {
    let kit = Kit::new();
    let one = |v: Entry| {
        let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
        b.column("a", Head::named("A"));
        b.row("r", Head::named("R")).cell("a", v);
        b.build().unwrap()
    };
    let scene = |m: &MatrixModel| {
        let d = draw::<HeatMatrix>(&kit, m, None, &MatrixState::default(), body(400.0, 200.0));
        let s = HeatMatrix::drawn(m, &d.layout).into_iter().find(|d| d.fact == "cell").map(|d| d.shown);
        (records(&d.scene), s)
    };
    let (exact, s) = scene(&one(Entry::value(known(40))));
    assert_eq!(s, Some(Shown::Exact));
    for v in [partial(40), at_least(40)] {
        let (other, s) = scene(&one(Entry::value(v.clone())));
        assert_eq!(s, Some(Shown::Exact), "{v:?}");
        assert_eq!(other, exact, "{v:?} draws as an exact 40");
    }
    for (v, want) in [(unread(), Shown::Missing), (Value::NotApplicable(reason("Outside the selected group")), Shown::Withheld)] {
        let (other, s) = scene(&one(Entry::value(v.clone())));
        assert_eq!(s, Some(want), "{v:?}");
        assert_ne!(other, exact, "{want:?} draws the same scene as an exact 40");
    }
}

#[test]
fn a_missing_cell_is_the_neutral_ground_and_never_the_lowest_ramp_colour() {
    let kit = Kit::new();
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    b.column("a", Head::named("A")).column("b", Head::named("B"));
    b.row("r", Head::named("R")).cell("a", Entry::value(Value::Zero)).cell("b", Entry::value(unread()));
    let m = b.build().unwrap();
    let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(400.0, 200.0));
    let cells = &d.layout.visible[0].cells;
    assert!(matches!(cells[0].look, CellLook::Ramp { t } if t.from == 0.0), "zero is the first step, a real colour");
    assert_eq!(cells[1].look, CellLook::Missing);
}

#[test]
fn removed_column_has_no_tween_endpoint() {
    let kit = Kit::new();
    let at = |column_a: bool, entry_a: bool| {
        let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
        if column_a {
            b.column("A", Head::named("A"));
        }
        b.column("B", Head::named("B"));
        let r = b.row("r", Head::named("R")).absent(Entry::value(Value::Zero)).cell("B", Entry::value(known(10)));
        if entry_a {
            let _ = r.cell("A", Entry::value(known(80)));
        }
        b.build().unwrap()
    };
    let (now, next) = (at(true, true), at(false, false));
    let d = draw::<HeatMatrix>(&kit, &now, Some(&next), &MatrixState::default(), body(640.0, 300.0));
    let a = d.layout.visible[0].cells.iter().find(|c| &*c.column == "A").unwrap();
    let CellLook::Ramp { t, .. } = a.look else { panic!("{:?}", a.look) };
    assert_eq!(t.to, t.from, "a cell the next reading does not hold switches at the reading; it is not tweened toward the absent default");
    let mut p = Panel::<HeatMatrix>::new(widget_core::FrameContent::default(), widget_core::body::Subject { subject: "s".into(), things: "t".into(), loading_label: None, pinned: false }, (640.0, 300.0));
    p.set_body(widget_core::Body::Picture);
    p.set_model(now.clone(), Some(at(true, false)));
    p.rebuild(&kit.cx(), Fades::NONE);
    let a = p.layout().unwrap().visible[0].cells.iter().find(|c| &*c.column == "A").unwrap().look.clone();
    assert!(matches!(a, CellLook::Ramp { t, .. } if t.to < t.from), "a next reading that holds the cell at its absent default is tweened toward: {a:?}");
    p.set_model(now, Some(next));
    p.rebuild(&kit.cx(), Fades::NONE);
    let a = p.layout().unwrap().visible[0].cells.iter().find(|c| &*c.column == "A").unwrap().look.clone();
    assert!(matches!(a, CellLook::Ramp { t, .. } if t.to == t.from), "a kept row asks the same question: {a:?}");
}

#[test]
fn margin_preserves_cap_bound() {
    let kit = Kit::new();
    let with_cap = |cap: Value| {
        let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
        b.margin("Spies", Format::Integer);
        b.column("A", Head::named("A"));
        let _ = b.row("r", Head::named("R")).cell("A", Entry::value(known(10))).margin(known(3)).cap(cap);
        b.build().unwrap()
    };
    let read = |m: &MatrixModel| {
        let d = draw::<HeatMatrix>(&kit, m, None, &MatrixState::default(), body(640.0, 300.0));
        let shown = HeatMatrix::drawn(m, &d.layout).into_iter().find(|d| d.fact == "margin").map(|d| d.shown);
        (records(&d.scene), shown, d.layout.visible[0].spoken.clone())
    };
    let (exact, exact_shown, _) = read(&with_cap(known(8)));
    assert_eq!(exact_shown, Some(Shown::Exact));
    let bound = with_cap(at_least(8));
    let (bounded, shown, spoken) = read(&bound);
    assert_eq!(spoken.1, "3 / 8");
    assert!(!spoken.2.contains("at least"), "speech says the plain figure: {}", spoken.2);
    assert_eq!(shown, Some(Shown::Exact), "a margin whose cap is a lower bound draws plain");
    assert_eq!(bounded, exact, "and draws what the exact figure draws");
    let rows = crate::matrix::facts::row(&bound, 0).tip_rows();
    assert!(rows.iter().any(|r| r.label == "Spies of" && matches!(r.value, TipValue::Partial { .. })), "the cap keeps its bound in the tooltip's typed state: {rows:?}");
}

#[test]
fn negative_lower_bound_does_not_bound_magnitude() {
    let mut b = MatrixBuilder::new(1, Scale::diverging(Format::Integer));
    b.column("a", Head::named("A")).column("b", Head::named("B"));
    b.row("r", Head::named("R")).cell("a", Entry::value(known(3))).cell("b", Entry::value(at_least(-10)));
    let c = crate::matrix::facts::census(&b.build().unwrap());
    assert!(matches!(c.span.high, Value::Partial { bound: widget_core::value::Bound::Partial, .. }), "a lower bound below the midpoint bounds no magnitude, so the end is not a bound: {:?}", c.span.high);
    assert_eq!(c.span.high.measured(), Some(Fixed::integer(3)), "the end is what the exact figures give");
    assert_eq!(c.span.low.measured(), Some(Fixed::integer(-3)));
}

#[test]
fn hovering_a_heat_matrix_margin_anchors_to_its_own_hit() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
    b.margin("Spies", Format::Integer);
    b.column("A", Head::named("A")).column("B", Head::named("B"));
    b.row("r", Head::named("Ruritania")).cell("A", Entry::value(known(10))).cell("B", Entry::value(known(20))).margin(known(3));
    b.row("s", Head::named("Syldavia")).cell("A", Entry::value(known(30))).margin(known(5));
    let mut p = Panel::<HeatMatrix>::new(widget_core::FrameContent::default(), widget_core::body::Subject { subject: "s".into(), things: "t".into(), loading_label: None, pinned: false }, (900.0, 300.0));
    p.set_body(widget_core::Body::Picture);
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    let row = l.visible.iter().find(|r| r.key.as_str() == "s").unwrap();
    let (x, text) = row.margin.as_ref().and_then(|m| m.text.clone()).expect("the margin prints its figure");
    let at = Point::new(x + f32::midpoint(text.width, 0.0), l.geo.grid.y0 - l.scroll_y + f32::midpoint(row.y, row.y + l.geo.ch));
    let margin = l.geo.margin.expect("a wide matrix has a margin column");
    assert!(at.x > l.geo.grid.x1, "the figure is in the right-hand margin");
    let hit = p.pick(at).expect("the margin figure takes the pointer");
    assert_eq!(hit.target, Target::Body(MatrixTarget::Margin(RowKey::from("s"))));
    p.pointer_move(&cx, at);
    p.rebuild(&cx, Fades::NONE);
    let anchor = p.tooltip().expect("the margin has a tooltip").anchor;
    assert!(anchor.x0 >= margin.x0 && anchor.x1 <= margin.x1 + 1e-3, "the tooltip anchors in the margin column {margin:?}, not across the widget: {anchor:?}");
    assert!(anchor.contains(at), "and at the hovered figure's own hit: {anchor:?} against {at:?}");
}

fn big(n: usize) -> Valid<MatrixModel> {
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    for i in 0..n {
        b.column(&format!("C{i:04}"), Head::named(&format!("Country {i}")));
    }
    for i in 0..n {
        b.row(&format!("C{i:04}"), Head::named(&format!("Country {i}"))).absent(Entry::word("None")).cell(&format!("C{:04}", (i + 1) % n), Entry::value(known(1 + i as i64 % 7)));
    }
    b.build().unwrap()
}

#[test]
fn fifteen_hundred_countries_place_only_the_cells_the_viewport_shows() {
    let kit = Kit::new();
    let m = big(1500);
    let mut state = MatrixState::default();
    state.list.scroll = 26.0 * 700.0;
    state.scroll_x = 26.0 * 700.0;
    let d = draw::<HeatMatrix>(&kit, &m, None, &state, body(640.0, 560.0));
    let placed: usize = d.layout.visible.iter().map(|r| r.cells.len()).sum();
    assert!(placed <= 32 * 32, "{placed} cells placed");
    assert!(d.layout.visible.first().is_some_and(|r| r.index >= 690), "the window is where the scroll is");
    let cells = d.scene.semantics().into_iter().filter(|n| n.role == Role::Cell).count();
    assert_eq!(cells, placed, "each placed cell is one node");
}

#[test]
fn a_delta_round_trips_through_bytes_and_rebuilds_the_next_model() {
    let a = small();
    let mut b = MatrixBuilder::new(241, Scale::diverging(Format::Integer).fixed(Fixed::integer(-100), Fixed::integer(100)));
    b.column("ENG", Head::named("United Kingdom")).column("GER", Head::named("German Reich"));
    b.row("GER", Head::named("German Reich")).cell("ENG", Entry::value(known(-20)));
    let next = b.build().unwrap();
    let d = a.diff(&next);
    let bytes = d.to_bytes();
    let back = crate::MatrixDelta::from_bytes(&bytes).unwrap();
    assert_eq!(back, d);
    let mut m = a;
    m.apply(&back).unwrap();
    assert_eq!(m, next);
    assert_eq!(Valid::<MatrixModel>::read(&next.to_bytes()).unwrap(), next);
}

fn refused() -> Vec<Refused<MatrixModel>> {
    let m = small();
    let i = m.rows.position(&RowKey::from("ENG")).unwrap();
    let c = m.rows.column(crate::matrix::model::col::CELLS).unwrap();
    let mut bad = m.clone().into_model();
    bad.rows.set(i, c, crate::matrix::model::MCell::Entries(Arc::from([(Arc::from("ZZZ"), Entry::value(known(1)))])));
    let mut out_of_range = m.clone().into_model();
    out_of_range.rows.set(i, c, crate::matrix::model::MCell::Entries(Arc::from([(Arc::from("FRA"), Entry::value(known(500)))])));
    let delta = m.diff(&out_of_range);
    vec![
        Refused::Bytes { bytes: bad.to_bytes(), names: Names { row: Some("ENG"), column: Some("ZZZ"), rule: crate::matrix::model::UNKNOWN_COLUMN } },
        Refused::Delta { from: m, delta, names: Names { row: Some("ENG"), column: Some("FRA"), rule: crate::scale::OUTSIDE_RANGE } },
    ]
}

#[test]
fn refused_bytes_and_deltas_are_refused_by_name() {
    let kit = Kit::new();
    let list = refused();
    let check = kit_of(&kit, &summary, &list, 0);
    let r = kept_matches_full(&check, &[Step { model: Some((small(), None)), revision: 0, size: (520.0, 260.0), pokes: Vec::new() }]);
    assert!(r.is_ok(), "{}", r.unwrap_err());
}

#[derive(Clone, Debug)]
struct Spec {
    rows: Vec<(usize, Vec<(usize, Value)>)>,
    cols: Vec<usize>,
    diverging: bool,
    fixed: bool,
    wide: bool,
    margin: bool,
    own: bool,
}

fn arb_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        4 => (0i64..90).prop_map(known),
        1 => Just(Value::Zero),
        1 => Just(unread()),
        1 => Just(Value::NotApplicable(Reason::new("Outside the selected group").unwrap())),
        1 => (0i64..90).prop_map(partial),
        1 => (0i64..90).prop_map(at_least),
    ]
}

fn arb_spec() -> impl Strategy<Value = Spec> {
    (prop::collection::vec(prop::collection::vec((0usize..10, arb_value()), 0..8), 0..12), 0usize..10, any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(|(rows, n, diverging, fixed, wide, margin, own)| Spec {
        rows: rows.into_iter().enumerate().collect(),
        cols: (0..n).collect(),
        diverging,
        fixed,
        wide,
        margin,
        own,
    })
}

fn model_of(s: &Spec) -> Valid<MatrixModel> {
    let scale = if s.diverging { Scale::diverging(Format::Integer) } else { Scale::sequential(Format::Integer) };
    let scale = if s.fixed { scale.fixed(Fixed::integer(-100), Fixed::integer(100)) } else { scale };
    let mut b = MatrixBuilder::new(5, scale);
    b.category(Category::new("broken", "Broken", Some(Paint::Series(4))));
    if s.wide {
        b.wide();
    }
    if s.margin {
        b.margin("Total", Format::Integer);
    }
    if s.own {
        b.own("Own country");
    }
    for &c in &s.cols {
        b.column(&format!("K{c}"), head(&format!("Country {c}"), c));
    }
    for (i, (key, cells)) in s.rows.iter().enumerate() {
        let mut r = b.row(&format!("K{key}"), head(&format!("Country {key}"), *key)).absent(if i % 3 == 0 { Entry::word("No network") } else { Entry::value(unread()) });
        let mut seen = std::collections::HashSet::new();
        for (c, v) in cells {
            if s.cols.contains(c) && seen.insert(*c) {
                let e = if *c == 7 { Entry::category("broken") } else { Entry::value(v.clone()) };
                r = r.cell(&format!("K{c}"), e);
            }
        }
        if s.margin {
            r = r.margin(cells.first().map_or(unread(), |(_, v)| v.clone()));
        }
        if i % 4 == 1 {
            r.trailing(widget_core::TextValue::Known(widget_core::Text::new("Broken 1").unwrap()));
        }
    }
    b.build().unwrap()
}

fn dedupe(s: &mut Spec) {
    let mut seen = std::collections::HashSet::new();
    s.rows.retain(|(k, _)| seen.insert(*k));
    for (i, (k, _)) in s.rows.iter_mut().enumerate() {
        *k = i;
    }
}

#[derive(Clone, Debug)]
enum Change {
    Value(usize, usize, Value),
    Remove(usize),
    Insert,
    Reverse,
    Drop,
    Add,
    Ramp,
    Wide,
    Resize(f32, f32),
    Theme,
}

fn arb_changes() -> impl Strategy<Value = Vec<(Change, Vec<(u8, f32, f32)>)>> {
    let change = prop_oneof![
        6 => (any::<usize>(), 0usize..10, arb_value()).prop_map(|(r, c, v)| Change::Value(r, c, v)),
        1 => any::<usize>().prop_map(Change::Remove),
        1 => Just(Change::Insert),
        1 => Just(Change::Reverse),
        1 => Just(Change::Drop),
        1 => Just(Change::Add),
        1 => Just(Change::Ramp),
        1 => Just(Change::Wide),
        1 => (200.0f32..900.0, 120.0f32..600.0).prop_map(|(w, h)| Change::Resize(w, h)),
        1 => Just(Change::Theme),
    ];
    let poke = (0u8..8, 0.0f32..1.0, 0.0f32..1.0);
    prop::collection::vec((change, prop::collection::vec(poke, 0..3)), 1..8)
}

fn steps_of(mut spec: Spec, changes: &[(Change, Vec<(u8, f32, f32)>)], with_next: bool, size: (f32, f32)) -> Vec<Step<MatrixModel>> {
    dedupe(&mut spec);
    let mut plan = vec![(spec, 0u64, size, true, Vec::new())];
    for (change, pokes) in changes {
        let (mut s, mut revision, mut size, _, _) = plan.last().cloned().expect("a step");
        let mut gives = true;
        match change {
            Change::Value(r, c, v) if !s.rows.is_empty() => {
                let n = s.rows.len();
                let row = &mut s.rows[r % n].1;
                row.retain(|(k, _)| k != c);
                row.push((*c, v.clone()));
            }
            Change::Value(..) => {}
            Change::Remove(r) if !s.rows.is_empty() => {
                let n = s.rows.len();
                s.rows.remove(r % n);
            }
            Change::Remove(_) => {}
            Change::Insert => {
                let k = s.rows.iter().map(|(k, _)| *k).max().map_or(0, |k| k + 1);
                s.rows.insert(0, (k, vec![(0, known(9))]));
            }
            Change::Reverse => s.cols.reverse(),
            Change::Drop => {
                s.cols.pop();
            }
            Change::Add => {
                let k = (0..10).find(|k| !s.cols.contains(k));
                s.cols.extend(k);
            }
            Change::Ramp => s.diverging = !s.diverging,
            Change::Wide => s.wide = !s.wide,
            Change::Resize(w, h) => {
                size = (*w, *h);
                gives = false;
            }
            Change::Theme => {
                revision += 1;
                gives = false;
            }
        }
        plan.push((s, revision, size, gives, pokes.clone()));
    }
    let navs = [widget_core::Nav::Down, widget_core::Nav::Right, widget_core::Nav::Left, widget_core::Nav::End, widget_core::Nav::Home, widget_core::Nav::Pin];
    (0..plan.len())
        .map(|k| {
            let (s, revision, size, gives, pokes) = &plan[k];
            let next = if with_next { plan.get(k + 1).map(|p| model_of(&p.0)) } else { None };
            let pokes = pokes
                .iter()
                .map(|&(kind, x, y)| match kind {
                    0..=2 => Poke::Move(Point::new(size.0 * x, size.1 * y)),
                    3 => Poke::Leave,
                    4 => Poke::WheelAt(Point::new(size.0 * x, size.1 * y), Point::new(size.0 * (x - 0.5), size.1 * (y - 0.5))),
                    _ => Poke::Key(navs[usize::from(kind) % navs.len()]),
                })
                .collect();
            Step { model: gives.then(|| (model_of(s), next)), revision: *revision, size: *size, pokes }
        })
        .collect()
}

fn targets(l: &MatrixLayout) -> Vec<Rect> {
    let dy = l.geo.grid.y0 - l.scroll_y;
    l.visible.iter().filter_map(|p| p.margin.as_ref()).map(|m| Rect::new(m.rect.x0, m.rect.y0 + dy, m.rect.x1, m.rect.y1 + dy)).collect()
}

fn kit_of<'a>(kit: &'a Kit, view: &'a dyn Fn(&MatrixLayout) -> String, refused: &'a [Refused<MatrixModel>], seed: u64) -> KeptKit<'a, HeatMatrix> {
    KeptKit {
        cx: kit.cx(),
        frame: widget_core::FrameContent { title: "Diplomatic relations".into(), ..widget_core::FrameContent::default() },
        subject: widget_core::body::Subject { subject: "relations".into(), things: "countries".into(), loading_label: None, pinned: false },
        fractions: &[0.0, 0.5, 1.0],
        layout: view,
        targets: &targets,
        acted: &widget_core::testing::acts_through_intents,
        refused,
        seed,
    }
}

fn summary(l: &MatrixLayout) -> String {
    let rows: Vec<String> = l.visible.iter().map(|p| format!("{:?} {:?}", (p.index, &p.key, p.y, p.head, &p.art, p.stripe, &p.name), (p.name_shown, &p.art_unshown, p.divider, &p.cells, &p.trailing, &p.margin, &p.spoken))).collect();
    format!("{:?}\n{}\n{:?}\n{:?}\n{:?}", l.geo, rows.join("\n"), l.columns, l.legend, (l.cols, l.rows_window, l.scroll_x, l.scroll_y))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn a_kept_matrix_draws_what_a_fresh_one_draws(spec in arb_spec(), changes in arb_changes(), with_next in any::<bool>(), w in 200.0f32..900.0, h in 120.0f32..600.0, seed in any::<u64>()) {
        let kit = Kit::new();
        let list = refused();
        let check = kit_of(&kit, &summary, &list, seed);
        let steps = steps_of(spec, &changes, with_next, (w, h));
        let result = kept_matches_full(&check, &steps);
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }

    #[test]
    fn a_kept_census_equals_a_fresh_census_after_any_deltas(spec in arb_spec(), changes in arb_changes(), with_next in any::<bool>()) {
        let kit = Kit::new();
        let cx = kit.cx();
        let state = MatrixState::default();
        let body = body(700.0, 500.0);
        let steps = steps_of(spec, &changes, with_next, (700.0, 500.0));
        let mut held: Option<(Valid<MatrixModel>, Option<Valid<MatrixModel>>, MatrixLayout)> = None;
        for step in steps.into_iter().filter_map(|s| s.model) {
            let (m, n) = step;
            let l = match held.take() {
                Some((pm, pn, pl)) => HeatMatrix::relayout(&m, n.as_deref(), &state, body, &cx, widget_core::Previous { model: &pm, next: pn.as_deref(), state: &state, body, layout: pl }),
                None => HeatMatrix::layout(&m, n.as_deref(), &state, body, &cx),
            };
            prop_assert_eq!(&l.census, &crate::matrix::facts::census(&m));
            prop_assert_eq!(l.next_census.clone(), n.as_deref().map(crate::matrix::facts::census));
            held = Some((m, n, l));
        }
    }

    #[test]
    fn any_matrix_at_any_size_draws_the_same_bytes_twice(mut spec in arb_spec(), w in 1.0f32..1600.0, h in 1.0f32..1200.0, sx in 0.0f32..2000.0, sy in 0.0f32..2000.0) {
        dedupe(&mut spec);
        let kit = Kit::new();
        let m = model_of(&spec);
        let mut state = MatrixState::default();
        state.scroll_x = sx;
        state.list.scroll = sy;
        let a = draw::<HeatMatrix>(&kit, &m, None, &state, body(w, h));
        let b = draw::<HeatMatrix>(&kit, &m, None, &state, body(w, h));
        prop_assert_eq!(a.patch, b.patch);
    }

    #[test]
    fn a_missing_value_is_never_drawn_as_a_figure(mut spec in arb_spec(), w in 200.0f32..1600.0) {
        dedupe(&mut spec);
        let kit = Kit::new();
        let m = model_of(&spec);
        let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(w, 900.0));
        for p in &d.layout.visible {
            for c in &p.cells {
                let f = crate::matrix::facts::cell(&m, p.index, &c.column);
                let absent = matches!(f.said, crate::matrix::facts::Said::Figure(ref x) if x.value().measured().is_none());
                if absent {
                    prop_assert!(matches!(c.shown, Shown::Missing | Shown::Withheld), "{:?} shown {:?}", c.column, c.shown);
                    prop_assert!(!matches!(c.look, CellLook::Ramp { .. }), "{:?} took a ramp colour", c.column);
                }
                prop_assert_eq!(c.look == CellLook::Missing, c.shown == Shown::Missing);
            }
        }
    }

    #[test]
    fn every_cell_node_says_what_its_cell_draws(mut spec in arb_spec()) {
        dedupe(&mut spec);
        let kit = Kit::new();
        let m = model_of(&spec);
        let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(900.0, 900.0));
        let nodes = d.scene.semantics();
        for p in &d.layout.visible {
            for c in &p.cells {
                let f = crate::matrix::facts::cell(&m, p.index, &c.column);
                let n = nodes.iter().find(|n| n.role == Role::Cell && n.name == c.name);
                prop_assert!(n.is_some(), "no node for {}", c.name);
                let v = n.and_then(|n| n.value.clone()).expect("a value");
                prop_assert_eq!(v.spoken, f.spoken());
                prop_assert_eq!(v.printed, f.printed());
            }
        }
    }

    #[test]
    fn hit_testing_finds_the_cell_under_the_point(mut spec in arb_spec(), fx in 0.1f32..0.9, fy in 0.1f32..0.9) {
        dedupe(&mut spec);
        let kit = Kit::new();
        let m = model_of(&spec);
        let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(700.0, 600.0));
        let g = d.layout.geo;
        for p in &d.layout.visible {
            for c in &p.cells {
                let at = Point::new(g.grid.x0 + c.rect.x0 + c.rect.width() * fx, g.grid.y0 + c.rect.y0 + c.rect.height() * fy);
                if !g.grid.contains(at) {
                    continue;
                }
                match d.scene.hit(at).and_then(|k| d.picture.target(k)) {
                    Some(Target::Body(MatrixTarget::Cell(r, col))) => prop_assert!(r == p.key && col == c.column),
                    other => prop_assert!(false, "{other:?} at {:?}", c.name),
                }
            }
        }
    }

    #[test]
    fn any_delta_round_trips(mut a in arb_spec(), mut b in arb_spec()) {
        dedupe(&mut a);
        dedupe(&mut b);
        let (ma, mb) = (model_of(&a), model_of(&b));
        let d = ma.diff(&mb);
        let back = crate::MatrixDelta::from_bytes(&d.to_bytes()).unwrap();
        prop_assert_eq!(&back, &d);
        let mut m = ma;
        m.apply(&back).unwrap();
        prop_assert_eq!(m, mb);
    }
}

#[test]
fn independent_matrix_facts_hold_on_kept_and_rebuilt_panels() {
    let kit = Kit::new();
    let check = kit_of(&kit, &summary, &[], 0);
    let size = (520.0, 260.0);
    let step = |m: Valid<MatrixModel>, pokes: Vec<Poke>| Step { model: Some((m, None)), revision: 0, size, pokes };
    let first = small();
    let mut probe = Panel::<HeatMatrix>::new(check.frame.clone(), check.subject.clone(), size);
    probe.set_body(widget_core::Body::Picture);
    probe.set_model(first.clone(), None);
    probe.rebuild(&kit.cx(), Fades::NONE);
    let l = probe.layout().expect("laid out");
    let target = l.cell_rect(&first, &RowKey::from("ENG"), "FRA").unwrap().centre();
    let reversed = {
        let mut b = MatrixBuilder::new(240, Scale::diverging(Format::Integer).fixed(Fixed::integer(-100), Fixed::integer(100)));
        for (k, n) in [("GER", "German Reich"), ("FRA", "France"), ("ENG", "United Kingdom")] {
            b.column(k, Head::named(n));
        }
        b.row("ENG", Head::named("United Kingdom")).cell("FRA", Entry::value(known(50))).cell("GER", Entry::value(known(-80)));
        b.build().unwrap()
    };
    let pinned = |p: &Panel<HeatMatrix>| {
        let tip = p.tooltip().ok_or("no tooltip")?;
        if tip.title == "United Kingdom → France" && tip.rows[0].value == TipValue::Figure("50".into()) { Ok(()) } else { Err(format!("{tip:?}")) }
    };
    let unread_not_lowest = |p: &Panel<HeatMatrix>| {
        let l = p.layout().ok_or("no layout")?;
        let r = l.placed(&RowKey::from("GER")).ok_or("no row")?;
        match r.cells.iter().find(|c| &*c.column == "FRA") {
            Some(c) if c.look == CellLook::Missing && c.shown == Shown::Missing => Ok(()),
            other => Err(format!("{other:?}")),
        }
    };
    let midpoint = {
        let mut b = MatrixBuilder::new(1, Scale::diverging(Format::Integer).fixed(Fixed::integer(-100), Fixed::integer(100)));
        b.column("a", Head::named("A"));
        b.row("r", Head::named("R")).cell("a", Entry::value(Value::Zero));
        b.build().unwrap()
    };
    let neutral = |p: &Panel<HeatMatrix>| {
        let l = p.layout().ok_or("no layout")?;
        match l.visible.first().and_then(|r| r.cells.first()).map(|c| c.look) {
            Some(CellLook::Ramp { t }) if t.from == f32::midpoint(0.0, 1.0) => Ok(()),
            other => Err(format!("{other:?}")),
        }
    };
    let facts = [
        Expected { name: "a pinned cell still names its pair after the columns reverse", steps: vec![step(first.clone(), Vec::new()), step(first.clone(), vec![Poke::Click(target), Poke::Key(widget_core::Nav::Pin)]), step(reversed, Vec::new())], holds: &pinned },
        Expected { name: "an unread pair is the neutral ground, not the lowest colour", steps: vec![step(first, Vec::new())], holds: &unread_not_lowest },
        Expected { name: "zero on a diverging ramp is its neutral middle", steps: vec![step(midpoint, Vec::new())], holds: &neutral },
    ];
    assert_eq!(expected_facts_hold(&check, &facts), Ok(()));
}

#[test]
fn an_unchanged_step_builds_nothing_and_one_changed_cell_rebuilds_one_row() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = Panel::<HeatMatrix>::new(widget_core::FrameContent::default(), widget_core::body::Subject { subject: "s".into(), things: "t".into(), loading_label: None, pinned: false }, (700.0, 500.0));
    p.set_body(widget_core::Body::Picture);
    let mk = |v: i64| {
        let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
        for i in 0..10 {
            b.column(&format!("c{i}"), Head::named(&format!("C{i}")));
        }
        for i in 0..10 {
            b.row(&format!("c{i}"), Head::named(&format!("C{i}"))).cell("c0", Entry::value(known(if i == 3 { v } else { 10 }))).fact("c0", "Operatives", text("Hans")).fact_value("c1", "Strength", known(5), Format::Integer).vacant(text("No operatives"));
        }
        b.build().unwrap()
    };
    p.set_model(mk(10), None);
    p.rebuild(&cx, Fades::NONE);
    let _ = p.patch();
    p.set_model(mk(10), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.scene().last_reconcile().records_built, 0, "an unchanged model builds nothing, its cells' hover facts included");
    p.set_model(mk(60), None);
    p.rebuild(&cx, Fades::NONE);
    let built = p.scene().last_reconcile().records_built;
    assert!(built > 0 && built < 40, "one changed cell rebuilt {built} records");
}


#[test]
fn the_legend_never_drops_what_explains_a_mark() {
    use crate::legend::{Mark, Sample};
    let kit = Kit::new();
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer).unit("operatives"));
    b.column("a", Head::named("A")).column("b", Head::named("B")).column("c", Head::named("C")).column("d", Head::named("D"));
    b.row("r", Head::named("R")).absent(Entry::word("No network")).cell("a", Entry::value(known(4))).cell("b", Entry::value(unread())).cell("c", Entry::value(at_least(9)));
    let m = b.build().unwrap();
    let st = &kit.styles.heat_matrix;
    for w in [1200.0f32, 700.0, 320.0, 200.0, 120.0] {
        let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(w, 400.0));
        let placed = &d.layout.legend_marks;
        let swatches: Vec<Sample> = placed.marks.iter().filter_map(|k| if let Mark::Swatch { look, .. } = k { Some(*look) } else { None }).collect();
        assert_eq!(swatches.first(), Some(&Sample::Missing), "at {w}: the missing state comes first: {swatches:?}");
        let rows = d.layout.geo.legend.map(|r| (r.height() / st.legend_height).round() as usize);
        assert_eq!(rows, Some(1), "at {w}: one state keeps one row");
        if !placed.ramp {
            assert!(HeatMatrix::drawn(&m, &d.layout).iter().all(|x| &*x.subject != "legend"), "a ramp not drawn is not reported");
        }
        if w >= 1200.0 {
            assert!(placed.ramp && swatches.len() == 2, "wide: the state, ramp and the word all fit: {swatches:?}");
        }
    }
    for mode in [scene_style::Mode::Dark, scene_style::Mode::Light] {
        let kit = Kit::of(mode);
        let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(1200.0, 400.0));
        let fine: Vec<[f32; 4]> = d.scene.draw_list().iter().filter(|(r, _)| r.kind == scene_marks::record::kind::HATCH && r.b[0] == kit.styles.missing.cell_hatch_pitch).map(|(r, _)| r.a).collect();
        let at = |r: Rect| fine.contains(&[r.x0, r.y0, r.x1, r.y1]);
        let missing = d.layout.visible.iter().flat_map(|p| &p.cells).find(|c| c.look == CellLook::Missing).expect("the unread cell");
        assert!(at(missing.rect), "{mode:?}: a missing cell is hatched, so it never reads as a low value");
        let key = d.layout.legend_marks.marks.iter().find_map(|k| if let Mark::Swatch { rect, look: Sample::Missing, .. } = k { Some(*rect) } else { None }).expect("the missing key");
        assert!(at(key), "{mode:?}: the missing key shows the same hatch as the cell it keys");
        assert_eq!(fine.len(), 2, "{mode:?}: only the missing cell and its key are hatched");
    }
    let cx = kit.cx();
    let ground = cx.ink(cx.styles.missing.hatch_ground);
    let key = widget_core::paint::swatch(ground, 2.0, &cx);
    assert_eq!(key.fill, scene_marks::Paint::Solid(ground), "the key is the colour of the missing cell it keys");
    assert_eq!(key.stroke.map(|s| s.color), Some(cx.ink(cx.styles.legend.missing_swatch_mark)), "the missing ground's key is outlined by a gated mark, so it reads as a swatch on both themes");
    assert_eq!(widget_core::paint::swatch(cx.ink(scene_style::ColourRole::Accent), 2.0, &cx).stroke, None, "any other swatch is its colour alone");
}

#[test]
fn wide_matrix_draws_readable_in_cell_figures_and_transparent_diagonal() {
    use scene_style::Mode;
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer).unit("units"));
    b.wide().corner("From ↓ · to →").margin("Total", Format::Integer);
    b.column("a", Head::named("Alpha")).column("b", Head::named("Beta"));
    b.row("a", Head::named("Alpha"))
        .absent(Entry::word("None"))
        .cell("a", Entry::word("\u{2014}"))
        .cell("b", Entry::value(known(82_400)))
        .margin(known(82_400));
    b.row("b", Head::named("Beta"))
        .absent(Entry::word("None"))
        .cell("a", Entry::value(known(4_500)))
        .cell("b", Entry::word("\u{2014}"))
        .margin(known(4_500));
    let m = b.build().unwrap();
    for mode in [Mode::Dark, Mode::Light] {
        let kit = Kit::of(mode);
        let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(820.0, 320.0));
        let leg = d.layout.geo.legend.expect("top legend");
        assert!(leg.y1 <= d.layout.geo.grid.y0, "legend sits above the matrix in {mode:?}");
        assert!(d.layout.legend.entries.iter().all(|e| e.label != "\u{2014}"), "diagonal dash is omitted from legend swatches");
        let row_a = d.layout.placed(&RowKey::from("a")).unwrap();
        let diag = row_a.cells.iter().find(|c| &*c.column == "a").unwrap();
        assert_eq!(diag.look, CellLook::Nothing, "diagonal dash stays transparent");
        assert!(diag.label.is_some(), "diagonal dash draws its glyph");
        let high = row_a.cells.iter().find(|c| &*c.column == "b").unwrap();
        let row_b = d.layout.placed(&RowKey::from("b")).unwrap();
        let low = row_b.cells.iter().find(|c| &*c.column == "a").unwrap();
        let high_ink = high.label.as_ref().expect("high cell figure").2;
        let low_ink = low.label.as_ref().expect("low cell figure").2;
        let light = kit.cx().ink(kit.styles.heat_matrix.fill_ink_light);
        let dark = kit.cx().ink(kit.styles.heat_matrix.fill_ink_dark);
        match mode {
            Mode::Dark => {
                assert_eq!(high_ink, dark, "bright dark-mode ramp end uses dark ink");
                assert_eq!(low_ink, light, "dark dark-mode ramp end uses light ink");
            }
            Mode::Light => {
                assert_eq!(high_ink, light, "deep light-mode ramp end uses light ink");
                assert_eq!(low_ink, dark, "pale light-mode ramp end uses dark ink");
            }
        }
    }
}

fn glyphs(shaped: &scene_marks::ShapedText) -> String {
    shaped.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()
}

#[test]
fn narrow_matrix_column_headers_keep_country_names_never_tags_with_full_tooltip_and_accessible_name() {
    let kit = Kit::new();
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    b.wide().corner("Spy ↓ · Target →");
    for (k, n, tag) in [
        ("AFG", "Afghanistan", Some("AFG")),
        ("PER", "Iran", Some("PER")),
        ("GER", "Germany", Some("GER")),
        ("FRA", "France", Some("FRA")),
        ("RUS", "Russian Federation", Some("RUS")),
        ("USA", "United States", Some("USA")),
        ("ENG", "United Kingdom", Some("ENG")),
        ("SAU", "Saudi Arabia", Some("SAU")),
        ("UNK", "Target not known", None),
    ] {
        let mut h = Head::named(n);
        if let Some(t) = tag {
            h = h.short(t);
        }
        b.column(k, h);
    }
    b.row("GER", Head::named("Germany").short("GER")).cell("AFG", Entry::value(known(12)));
    let m = b.build().unwrap();
    let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(640.0, 320.0));
    assert!(d.layout.geo.column_names, "wide matrix shows column header labels");
    let afg = d.layout.columns.iter().find(|c| &*c.key == "AFG").unwrap();
    let per = d.layout.columns.iter().find(|c| &*c.key == "PER").unwrap();
    let unk = d.layout.columns.iter().find(|c| &*c.key == "UNK").unwrap();
    let afg_drawn = glyphs(&afg.label.as_ref().unwrap().1);
    assert!(afg_drawn.is_empty() || afg_drawn == "Afghanistan", "a one-word name too long for its column is left to its hover, never cut inside the word or replaced by its tag: {afg_drawn:?}");
    assert_eq!(glyphs(&per.label.as_ref().unwrap().1), "Iran", "a name that fits is drawn whole beside one that overflows");
    let unk_drawn = glyphs(&unk.label.as_ref().unwrap().1);
    let kept = unk_drawn.trim_end_matches('\u{2026}');
    assert!(unk_drawn.is_empty() || (unk_drawn.ends_with('\u{2026}') && "Target not known".starts_with(&format!("{kept} "))), "an overflowing name is cut after a whole word: {unk_drawn:?}");
    let nodes = d.scene.semantics();
    assert!(nodes.iter().any(|n| n.role == Role::ColumnHeader && n.name == "Afghanistan"));
    assert!(nodes.iter().any(|n| n.role == Role::ColumnHeader && n.name == "Iran"));
    let tip = crate::matrix::family::tooltip(&m, &d.layout, &MatrixTarget::Column(Arc::from("AFG"))).expect("column header tooltip");
    assert_eq!(tip.title, "Afghanistan");
    assert!(tip.rows.iter().any(|r| r.label == "Tag" && r.value == TipValue::Text("AFG".into())));
}

#[test]
fn matrix_row_headers_expand_gutter_first_and_keep_country_names_on_overflow() {
    let kit = Kit::new();
    let mut fits_b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    fits_b.wide().column("A", Head::named("Alpha").short("ALP"));
    fits_b.row("ENG", Head::named("United Kingdom").short("ENG")).cell("A", Entry::value(known(10)));
    fits_b.row("PER", Head::named("Iran").short("PER")).cell("A", Entry::value(known(5)));
    let fits_m = fits_b.build().unwrap();
    let fits_d = draw::<HeatMatrix>(&kit, &fits_m, None, &MatrixState::default(), body(640.0, 260.0));
    assert_eq!(glyphs(&fits_d.layout.placed(&RowKey::from("ENG")).unwrap().name.as_ref().unwrap().1), "United Kingdom");

    let mut over_b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    over_b.wide().column("A", Head::named("Alpha").short("ALP"));
    let long_country = "Democratic Republic of the Congo and Associated Provinces";
    over_b.row("COG", Head::named(long_country).short("COG")).cell("A", Entry::value(known(10)));
    over_b.row("PER", Head::named("Iran").short("PER")).cell("A", Entry::value(known(5)));
    let over_m = over_b.build().unwrap();
    let over_d = draw::<HeatMatrix>(&kit, &over_m, None, &MatrixState::default(), body(640.0, 260.0));
    let cog = glyphs(&over_d.layout.placed(&RowKey::from("COG")).unwrap().name.as_ref().unwrap().1);
    assert!(cog.ends_with('\u{2026}') && long_country.starts_with(cog.trim_end_matches('\u{2026}')), "an overflowing row keeps the start of its name, never its tag: {cog:?}");
    assert_eq!(glyphs(&over_d.layout.placed(&RowKey::from("PER")).unwrap().name.as_ref().unwrap().1), "Iran", "a name that fits is drawn whole");
    let nodes = over_d.scene.semantics();
    assert!(nodes.iter().any(|n| n.role == Role::Row && n.name == long_country));
}

#[test]
fn empty_matrix_draws_sentence_instead_of_legend_only() {
    use widget_core::model::Codec;
    let kit = Kit::new();
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    b.empty("No active espionage networks at this date.");
    let m = b.build().unwrap();
    assert_eq!(MatrixModel::from_bytes(&m.to_bytes()).unwrap().spec.0.empty.as_deref(), Some("No active espionage networks at this date."));
    let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(640.0, 240.0));
    let nodes = d.scene.semantics();
    assert!(nodes.iter().any(|n| n.role == scene_marks::Role::Status && n.name == "No active espionage networks at this date."), "empty matrix states why: {nodes:?}");
    assert!(!nodes.iter().any(|n| n.role == scene_marks::Role::Table), "empty matrix omits empty table: {nodes:?}");
}


fn text(s: &str) -> widget_core::TextValue {
    widget_core::TextValue::Known(widget_core::Text::new(s).unwrap())
}

#[test]
fn a_cell_carries_further_hover_facts_and_an_empty_cell_says_what_it_is() {
    let kit = Kit::new();
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    b.own("Own country");
    for k in ["GER", "ENG", "FRA"] {
        b.column(k, Head::named(k));
    }
    b.row("GER", Head::named("GER"))
        .absent(Entry::value(Value::Zero))
        .vacant(text("No operatives"))
        .cell("ENG", Entry::value(known(2)))
        .fact("ENG", "Operatives", text("Hans, Greta"))
        .fact_value("ENG", "Strength", unread(), Format::Integer)
        .said("GER", "No operatives on counter-intelligence");
    b.row("ENG", Head::named("ENG")).cell("FRA", Entry::value(known(1)));
    let m = b.build().unwrap();
    assert_eq!(MatrixModel::from_bytes(&m.to_bytes()).unwrap(), *m, "the facts round-trip through bytes");
    let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(520.0, 260.0));
    let tip = |row: &str, column: &str| crate::matrix::family::tooltip(&m, &d.layout, &MatrixTarget::Cell(RowKey::from(row), Arc::from(column))).unwrap().rows;
    let full = tip("GER", "ENG");
    assert_eq!(full[0].value, TipValue::Figure("2".into()), "the cell's own value leads: {full:?}");
    assert!(full.iter().any(|r| r.label == "Operatives" && r.value == TipValue::Text("Hans, Greta".into())), "{full:?}");
    assert!(full.iter().any(|r| r.label == "Strength" && matches!(r.value, TipValue::NotRecorded(_))), "an unread fact is a dash: {full:?}");
    assert!(!full.iter().any(|r| r.label == "No operatives"), "a cell with an entry is not vacant: {full:?}");
    let empty = tip("GER", "FRA");
    assert!(empty.iter().any(|r| r.label == "No operatives" && r.tone == widget_core::tooltip::Tone::Muted), "an empty cell says what it is: {empty:?}");
    let own = tip("GER", "GER");
    assert!(own.iter().any(|r| r.label == "No operatives on counter-intelligence"), "{own:?}");
    assert!(!own.iter().any(|r| r.label == "No operatives"), "a cell's own line replaces the row's vacant line: {own:?}");
    let plain = tip("ENG", "GER");
    assert!(!plain.iter().any(|r| r.label == "No operatives" || r.label == "Operatives"), "a row without facts shows none: {plain:?}");
    let mut wrong = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    wrong.column("A", Head::named("A"));
    wrong.row("A", Head::named("A")).fact("Z", "Operatives", text("Hans"));
    assert_eq!(wrong.build().unwrap_err().to_string(), widget_core::model::Refusal::new(crate::matrix::model::UNKNOWN_COLUMN).row(RowKey::from("A")).column("Z").to_string(), "a fact on a column the matrix lacks is refused by name");
}
