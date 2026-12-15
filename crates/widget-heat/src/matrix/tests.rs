use std::sync::Arc;

use proptest::prelude::*;
use scene_marks::{Fades, Key, Point, Rect, Role};
use widget_core::model::{Codec, Model, Paint, RowKey, Valid};
use widget_core::testing::{Expected, KeptKit, Names, Poke, Refused, Step, expected_facts_hold, kept_matches_full};
use widget_core::tooltip::TipValue;
use widget_core::value::Reason;
use widget_core::{Art, Family, Fixed, Format, Panel, Shown, Target, Value};

use crate::matrix::layout::{CellLook, MatrixLayout, MatrixState, MatrixTarget};
use crate::scale::{Category, Scale};
use crate::kit_tests::{Kit, at_least, draw, known, partial, reason, records, unread};
use crate::{Entry, HeatMatrix, Head, MatrixBuilder, MatrixModel, Span};

fn head(name: &str, i: usize) -> Head {
    Head::named(name).art(Art::new(format!("flag:{i}"), name.chars().take(3).collect::<String>()))
}

fn small() -> Valid<MatrixModel> {
    let mut b = MatrixBuilder::new(240, Scale::diverging(Format::Integer).fixed(Fixed::integer(-100), Fixed::integer(100)));
    for (k, n) in [("ENG", "United Kingdom"), ("FRA", "France"), ("GER", "German Reich")] {
        b.column(k, Head::named(n));
    }
    b.row("ENG", Head::named("United Kingdom")).cell("FRA", Entry::value(known(50))).cell("GER", Entry::value(known(-80)));
    b.row("GER", Head::named("German Reich")).absent(Entry::word("No relation")).cell("FRA", Entry::value(Value::NotRecorded(reason("Opinions not recorded"))));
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
    let figure = |l: &MatrixLayout| l.placed(&RowKey::from("ENG")).and_then(|p| p.cells.iter().find(|c| &*c.column == "FRA")).and_then(|c| c.said.clone());
    let drawn = figure(&d.layout).expect("a cell wide enough prints its figure");
    let cell = crate::matrix::family::tooltip(&m, &d.layout, &MatrixTarget::Cell(RowKey::from("ENG"), Arc::from("FRA"))).unwrap();
    assert!(!cell.lines().iter().any(|row| row.value.printed().0 == drawn), "a cell's card never repeats the figure the cell prints: {drawn} in {:?}", cell.lines());
    let tiny = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(120.0, 80.0));
    if figure(&tiny.layout).is_none() {
        let cell = crate::matrix::family::tooltip(&m, &tiny.layout, &MatrixTarget::Cell(RowKey::from("ENG"), Arc::from("FRA"))).unwrap();
        assert!(!cell.lines().is_empty(), "a cell too small for its figure leaves it to the card");
    }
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
    b.column("A", Head::named("A"));
    b.row("r", Head::named("R")).parts("A", vec![crate::Part { key: "coal".into(), name: text("Coal"), value: known(1) }]);
    assert_eq!(b.build().unwrap_err().rule, crate::matrix::model::NO_DRILL, "parts need a drill to open them");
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
    let reversed = Span { reversed: true, ..c.span };
    assert_eq!((reversed.position(Fixed::integer(90)), reversed.position(Fixed::integer(10)), reversed.position(Fixed::integer(50))), (Some(0.0), Some(1.0), Some(f32::midpoint(0.0, 1.0))), "a reversed ramp, as temperature takes it, draws the high end where the low end was");
    let key = crate::legend::ramp_key(&reversed, &Format::Integer, None);
    assert!(key.reversed, "and its key draws the gradient the same way round");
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
        assert_ne!(other, exact, "{v:?} draws an exact 40 with its partial dot");
        let d = draw::<HeatMatrix>(&kit, &one(Entry::value(v.clone())), None, &MatrixState::default(), body(400.0, 200.0));
        let cell = &d.layout.visible[0].cells[0];
        let fill = |l: &CellLook| if let CellLook::Ramp { t } = l { Some(t.from) } else { None };
        let plain = draw::<HeatMatrix>(&kit, &one(Entry::value(known(40))), None, &MatrixState::default(), body(400.0, 200.0));
        assert_eq!((fill(&cell.look), cell.partial), (fill(&plain.layout.visible[0].cells[0].look), true), "{v:?} keeps the exact colour and marks its corner");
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
    b.column("a", Head::named("A")).column("b", Head::named("B")).column("c", Head::named("C")).column("d", Head::named("D"));
    b.row("r", Head::named("R")).cell("a", Entry::value(Value::Zero)).cell("b", Entry::value(unread())).cell("c", Entry::value(Value::NotApplicable(reason("No operatives")))).cell("d", Entry::value(known(4)));
    let m = b.build().unwrap();
    let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(400.0, 200.0));
    let cells = &d.layout.visible[0].cells;
    assert_eq!((cells[0].look, cells[2].look), (CellLook::Empty, CellLook::Nothing), "none between a pair is a quiet empty cell, never the lowest colour, and a pair the reading does not apply to draws no cell at all");
    assert_eq!(cells[1].look, CellLook::Missing);
    assert!(matches!(cells[3].look, CellLook::Ramp { .. }));
    assert!(d.layout.legend.states.iter().any(|e| e.label == widget_core::missing::NOT_RECORDED), "a hatched cell is keyed");
    let keyed = |label: &str| d.layout.legend.entries.iter().find(|e| e.label == label).map(|e| e.look);
    assert_eq!((keyed(crate::matrix::facts::NONE), keyed(crate::matrix::facts::NOT_APPLICABLE)), (Some(crate::legend::Sample::Fill(kit.cx().ink(kit.cx().styles.heat_matrix.blank_ground))), Some(crate::legend::Sample::Outline(kit.cx().ink(kit.cx().styles.heat_matrix.empty_mark)))), "none and not applicable are each keyed in their own words: the empty cell, and the outline of a cell not drawn");
    for mode in [scene_style::Mode::Light, scene_style::Mode::Dark] {
        let tokens = scene_style::Tokens::resolve(&scene_style::Theme::built_in(mode), scene_style::Scale::ONE);
        let st = scene_style::FamilyStyles::at(scene_style::Scale::ONE).heat_matrix;
        let panel = tokens.colour(scene_style::ColourRole::GlassPanel).over(tokens.colour(scene_style::ColourRole::SurfaceCanvas));
        let line = tokens.colour(st.empty_mark).over(panel);
        let ratio = scene_style::contrast_ratio(line.srgb, panel.srgb);
        assert!(ratio >= scene_style::mark_floor(), "{mode:?}: the Not Applicable key's outline clears the marks gate against the panel, {ratio:.2}:1");
    }
    assert!(!d.layout.legend.entries.iter().any(|e| e.label == crate::matrix::facts::OWN), "no Self key without a Self cell");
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
        let r = b.row("r", Head::named("R")).absent(Entry::value(known(5))).cell("B", Entry::value(known(10)));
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
    let full = with_cap(known(8));
    let (exact, exact_shown, _) = read(&full);
    assert_eq!(exact_shown, Some(Shown::Exact));
    let rows = crate::matrix::facts::row(&full, 0).tip_rows();
    assert_eq!(rows, [widget_core::tooltip::TipRow::new("Spies", TipValue::Figure("3 / 8".into())).about(widget_core::tooltip::Of::field(widget_models::heat::matrix_facts::FACT_CELL))]);
    let bound = with_cap(at_least(8));
    let (bounded, shown, spoken) = read(&bound);
    assert_eq!(spoken.1, "3 / 8");
    assert!(!spoken.2.contains("at least"), "speech says the plain figure: {}", spoken.2);
    assert_eq!(shown, Some(Shown::Exact), "a margin whose cap is a lower bound draws plain");
    assert_eq!(bounded, exact, "and draws what the exact figure draws");
    let rows = crate::matrix::facts::row(&bound, 0).tip_rows();
    assert!(rows.iter().any(|r| r.label == "Maximum" && matches!(r.value, TipValue::Partial { .. })), "the cap keeps its bound in the tooltip's typed state: {rows:?}");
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

    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    b.margin("Operatives", Format::Integer);
    for i in 0..11 {
        let key = format!("C{i}");
        let flag = Head::named("Country").art(Art::new(format!("{}{key}", widget_core::art::FLAG_PREFIX), &*key));
        b.column(&key, flag.clone());
        let row = b.row(&key, flag).absent(Entry::value(known(1)));
        if i == 0 {
            row.trailing(widget_core::TextValue::NotApplicable(Reason::label("No Agency").unwrap()));
        } else {
            row.margin(known(3)).cap(known(4));
        }
    }
    let model = b.build().unwrap();
    assert_eq!(Valid::<MatrixModel>::read(&model.to_bytes()).unwrap(), model);
    let mut p = panel_of(model, (300.0, 420.0), &cx);
    let l = p.layout().unwrap();
    assert_eq!(l.columns.len(), 11, "the default selection plus a followed country fits without scrolling");
    let margin = l.geo.margin.unwrap();
    let text = &l.visible[0].margin.as_ref().unwrap().text.as_ref().unwrap().1;
    assert_eq!(glyphs(text), "N/A");
    assert_eq!(l.margin_head.as_ref().map(|(_, t)| glyphs(t)).as_deref(), Some("Operatives"), "the count column is headed in words");
    let row = Point::new(margin.x1 - cx.styles.heat_matrix.head_gap, margin.y0 + f32::midpoint(0.0, l.geo.ch));
    let _ = p.pointer_move(&cx, row);
    assert_eq!(p.tooltip().unwrap().rows[0].value.printed().0, "No Agency");
}

#[test]
fn a_total_beside_a_matrix_of_some_countries_shows_what_the_rest_of_the_world_holds_so_each_row_adds_up() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = |spain_total: i64, gaps: bool| {
        let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
        b.total("Total", Format::Integer, "Others").axes("Dealt By", "Taken By");
        for (i, k) in ["USA", "GER", "SPA"].into_iter().enumerate() {
            b.column(k, head(k, i));
        }
        b.row("USA", head("USA", 0)).margin(known(150)).cell("GER", Entry::value(known(100))).cell("SPA", Entry::value(known(50)));
        b.row("GER", head("GER", 1)).margin(known(70)).cell("USA", Entry::value(known(60))).cell("SPA", Entry::value(if gaps { unread() } else { Value::Zero }));
        b.row("SPA", head("SPA", 2)).margin(known(spain_total)).cell("USA", Entry::value(Value::NotApplicable(reason("Not at war"))));
        b.build().unwrap()
    };
    let rest = |l: &MatrixLayout, k: &str| l.visible.iter().find(|p| p.key.as_str() == k).and_then(|p| p.margin.as_ref()?.rest.as_ref()).map(|(_, t)| glyphs(t));
    let d = draw::<HeatMatrix>(&kit, &model(30, false), None, &MatrixState::default(), body(700.0, 300.0));
    assert_eq!(d.layout.rest_head.as_ref().map(|(_, t)| glyphs(t)).as_deref(), Some("Others"));
    assert_eq!((rest(&d.layout, "USA").as_deref(), rest(&d.layout, "GER").as_deref(), rest(&d.layout, "SPA").as_deref()), (Some("0"), Some("10"), Some("30")), "each row's cells and Others add up to its total, a pair the reading does not apply to holding none");
    let gaps = draw::<HeatMatrix>(&kit, &model(30, true), None, &MatrixState::default(), body(700.0, 300.0));
    assert_eq!(rest(&gaps.layout, "GER").as_deref(), Some(widget_core::missing::DASH), "a row with an unread cell cannot say what the rest holds");
    let whole = draw::<HeatMatrix>(&kit, &model(0, false), None, &MatrixState { ..MatrixState::default() }, body(700.0, 300.0));
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    b.total("Total", Format::Integer, "Others");
    b.column("A", head("A", 0)).column("B", head("B", 1));
    b.row("A", head("A", 0)).margin(known(5)).cell("B", Entry::value(known(5)));
    b.row("B", head("B", 1)).margin(known(2)).cell("A", Entry::value(known(2)));
    let adds_up = draw::<HeatMatrix>(&kit, &b.build().unwrap(), None, &MatrixState::default(), body(700.0, 300.0));
    assert!(whole.layout.rest_head.is_some() && adds_up.layout.rest_head.is_none() && adds_up.layout.geo.rest == 0.0, "the Others column shows only while some row holds something outside the matrix");
    let narrow = draw::<HeatMatrix>(&kit, &model(30, false), None, &MatrixState::default(), body(240.0, 300.0));
    assert!(narrow.layout.rest_head.is_none() && narrow.layout.geo.margin.is_some(), "a matrix too narrow for all its columns gives up Others before the Total: {:?}", narrow.layout.geo);
    assert!(cx.styles.heat_matrix.margin_gap > 0.0);
}

#[test]
fn the_corner_names_which_way_the_matrix_reads_and_the_legend_names_the_measure() {
    let kit = Kit::new();
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer).unit("Casualties"));
    b.axes("Dealt By", "Taken By");
    for (i, k) in ["United States", "German Reich"].into_iter().enumerate() {
        b.column(k, head(k, i));
    }
    b.row("United States", head("United States", 0)).cell("German Reich", Entry::value(known(40)));
    b.row("German Reich", head("German Reich", 1)).cell("United States", Entry::value(known(10)));
    let m = b.build().unwrap();
    let words = |w: f32| draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(w, 300.0)).layout.axes.iter().map(|(_, t)| glyphs(t)).collect::<Vec<_>>();
    assert_eq!(words(700.0), ["Dealt By", "Taken By \u{2192}"], "rows above the names, columns pointing at the flags");
    let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(700.0, 300.0));
    assert_eq!(d.layout.legend.unit.as_deref(), Some("Casualties"), "the ramp says what it measures");
}

fn big(n: usize) -> Valid<MatrixModel> {
    big_following(n, None)
}

fn big_following(n: usize, followed: Option<&str>) -> Valid<MatrixModel> {
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    if let Some(key) = followed {
        b.follow(key);
    }
    for i in 0..n {
        b.column(&format!("C{i:04}"), Head::named(&format!("Country {i}")));
    }
    for i in 0..n {
        b.row(&format!("C{i:04}"), Head::named(&format!("Country {i}"))).absent(Entry::word("None")).cell(&format!("C{:04}", (i + 1) % n), Entry::value(known(1 + i as i64 % 7)));
    }
    b.build().unwrap()
}

#[test]
fn a_compact_matrix_draws_the_largest_square_top_that_fits_whole_and_says_how_many() {
    let kit = Kit::new();
    let m = big_following(11, Some("C0010"));
    let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(270.0, 190.0));
    let l = &d.layout;
    let g = &l.geo;
    let shown = l.model(&m);
    let n = shown.rows.len();
    assert!((3..11).contains(&n), "a compact matrix draws a smaller Top, at least three: {n}");
    assert!(g.extent_x <= g.grid.width() + 0.5 && g.extent_y <= g.grid.height() + 0.5, "nothing scrolls either way");
    let rows: Vec<&RowKey> = shown.rows.rows().iter().map(|r| &r.key).collect();
    let columns: Vec<&RowKey> = shown.columns.rows().iter().map(|r| &r.key).collect();
    assert_eq!(rows, columns, "the rows and columns are the same countries, a square");
    assert_eq!(rows.last(), Some(&&RowKey::from("C0010")), "the followed country keeps its row");
    assert_eq!(HeatMatrix::drawn_view(&m, l).and_then(|v| v.shown), u32::try_from(n).ok(), "the header says the drawn count");
    let wide = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(800.0, 400.0));
    assert!(wide.layout.squared.is_none() && HeatMatrix::drawn_view(&m, &wide.layout).is_none(), "a matrix with room draws its whole Top");
    assert!(n < 7, "the drawn square leaves out the set's largest value, 7: {n}");
    assert_eq!(l.census.span, wide.layout.census.span, "the colour scale and its key come from the whole set, so a cell keeps its shade at every size, never a top taken from the drawn rows");
}

#[test]
fn fifteen_hundred_countries_place_only_the_cells_the_viewport_shows() {
    let kit = Kit::new();
    let m = big(1500);
    let mut state = MatrixState::default();
    state.list.scroll = widget_core::Scroll::new(26.0 * 700.0);
    state.scroll_x = 26.0 * 700.0;
    let d = draw::<HeatMatrix>(&kit, &m, None, &state, body(640.0, 560.0));
    let placed: usize = d.layout.visible.iter().map(|r| r.cells.len()).sum();
    let g = &d.layout.geo;
    let shown = |span: f32, pitch: f32| (span / pitch).ceil() as usize + 1;
    assert!(placed <= shown(g.grid.height(), g.ch) * shown(g.grid.width(), g.cw), "{placed} cells placed for a {}x{} grid of {}x{} cells", g.grid.width(), g.grid.height(), g.cw, g.ch);
    assert!(d.layout.visible.first().is_some_and(|r| r.index >= 690), "the window is where the scroll is");
    let cells = d.scene.semantics().into_iter().filter(|n| n.role == Role::Cell).count();
    assert_eq!(cells, placed, "each placed cell is one node");

    for (followed, scroll) in [("C0005", 26.0 * 700.0), ("C1499", 0.0)] {
        let m = big_following(1500, Some(followed));
        let mut state = MatrixState::default();
        state.list.scroll = widget_core::Scroll::new(scroll);
        state.scroll_x = scroll;
        let l = draw::<HeatMatrix>(&kit, &m, None, &state, body(640.0, 560.0)).layout;
        let g = &l.geo;
        let row = l.placed(&RowKey::from(followed)).unwrap_or_else(|| panic!("the Always Show row {followed} is placed at scroll {scroll}"));
        assert!(row.y >= l.scroll_y && row.y + g.ch <= l.scroll_y + l.whole + 0.01, "{followed}: its row is wholly in sight");
        assert_eq!(l.visible.iter().filter(|r| r.key == row.key).count(), 1, "{followed}: its row is drawn once");
        let column = l.columns.iter().find(|c| &*c.key == followed).unwrap_or_else(|| panic!("the Always Show column {followed} is placed at scroll {scroll}"));
        assert!(column.x >= l.scroll_x && column.x + g.cw <= l.scroll_x + g.grid.width() + 0.01, "{followed}: its column is wholly in sight");
        assert!(l.visible.iter().all(|r| r.cells.iter().any(|c| &*c.column == followed && (c.rect.x0 - column.x).abs() < g.cw)), "{followed}: every row draws its cell under the kept column");
        let cell = l.cell_rect(&m, &l.visible[0].key, followed).unwrap();
        assert!(cell.x0 >= g.grid.x0 - 0.01 && cell.x1 <= g.grid.x1 + 0.01, "{followed}: the hover card anchors where the kept column is drawn");
        let plain = draw::<HeatMatrix>(&kit, &big(1500), None, &state, body(640.0, 560.0)).layout;
        let covered = plain.visible.iter().map(|r| r.key.clone()).find(|k| l.placed(k).is_none()).expect("the kept row covers one row");
        state.list.keyboard = true;
        state.list.focus = Some(MatrixTarget::Row(covered.clone()));
        let focused = draw::<HeatMatrix>(&kit, &m, None, &state, body(640.0, 560.0)).layout;
        assert!(focused.placed(&covered).is_some(), "{followed}: the row the kept country covers shows while it has keyboard focus");
    }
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
    side: bool,
    margin: bool,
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
    (prop::collection::vec(prop::collection::vec((0usize..10, arb_value()), 0..8), 0..12), 0usize..10, any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(|(rows, n, diverging, fixed, side, margin)| Spec {
        rows: rows.into_iter().enumerate().collect(),
        cols: (0..n).collect(),
        diverging,
        fixed,
        side,
        margin,
    })
}

fn model_of(s: &Spec) -> Valid<MatrixModel> {
    let scale = if s.diverging { Scale::diverging(Format::Integer) } else { Scale::sequential(Format::Integer) };
    let scale = if s.fixed { scale.fixed(Fixed::integer(-100), Fixed::integer(100)) } else { scale };
    let mut b = MatrixBuilder::new(5, scale);
    b.category(Category::new("broken", "Broken", Some(Paint::Series(4))));
    if s.side {
        b.legend(widget_core::legend_at::LegendAt::Side);
    }
    if s.margin {
        b.margin("Total", Format::Integer);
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
    Side,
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
        1 => Just(Change::Side),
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
            Change::Side => s.side = !s.side,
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
    let navs = [widget_core::Nav::Down, widget_core::Nav::Right, widget_core::Nav::Left, widget_core::Nav::End, widget_core::Nav::Home, widget_core::Nav::Escape];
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
    let Some(m) = l.geo.margin else { return Vec::new() };
    l.visible.iter().filter(|p| p.margin.is_some()).map(|p| Rect::new(m.x0, p.y + dy, m.x1, p.y + l.geo.ch + dy)).collect()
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
    let rows: Vec<String> = l.visible.iter().map(|p| format!("{:?} {:?}", (p.index, &p.key, p.y, &p.art, &p.name), (p.name_shown, &p.art_unshown, &p.cells, &p.margin, &p.spoken))).collect();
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
            prop_assert_eq!(&l.next_census, &n.as_deref().map(crate::matrix::facts::census));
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
        state.list.scroll = widget_core::Scroll::new(sy);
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
                let absent = !f.own && matches!(f.said, crate::matrix::facts::Said::Figure(ref x) if x.value().measured().is_none());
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
            b.row(&format!("c{i}"), Head::named(&format!("C{i}"))).cell("c0", Entry::value(known(if i == 3 { v } else { 10 }))).fact("c0", "Operatives", text("Hans")).fact_value("c1", "Strength", known(5), Format::Integer);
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
    for w in [1200.0f32, 700.0, 320.0, 200.0, 120.0] {
        let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(w, 400.0));
        let placed = &d.layout.legend_marks;
        let swatches: Vec<Sample> = placed.marks.iter().filter_map(|k| if let Mark::Swatch { look, .. } = k { Some(*look) } else { None }).collect();
        assert_eq!(swatches.first(), Some(&Sample::Missing), "at {w}: the missing state comes first: {swatches:?}");
        let rows = d.layout.geo.legend.map(|(r, _)| (r.height() / kit.styles.legend.row_height).round() as usize);
        assert!(rows.is_some_and(|r| (1..=2).contains(&r)), "at {w}: the legend takes at most two rows: {rows:?}");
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
fn cell_figures_read_on_their_fill_and_self_is_a_dot_on_the_diagonal() {
    use scene_style::Mode;
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer).unit("units"));
    b.margin("Total", Format::Integer);
    b.column("a", Head::named("Alpha")).column("b", Head::named("Beta"));
    b.row("a", Head::named("Alpha")).cell("b", Entry::value(known(82_400))).margin(known(82_400));
    b.row("b", Head::named("Beta")).cell("a", Entry::value(known(4_500))).margin(known(4_500));
    let m = b.build().unwrap();
    for mode in [Mode::Dark, Mode::Light] {
        let kit = Kit::of(mode);
        let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(820.0, 320.0));
        let (leg, at) = d.layout.geo.legend.expect("top legend");
        assert!(leg.y1 <= d.layout.geo.grid.y0 && at == widget_core::legend_at::LegendAt::Top, "the legend sits above the matrix by default in {mode:?}");
        assert!(d.layout.legend.entries.iter().any(|e| e.label == crate::matrix::facts::OWN && e.look == crate::legend::Sample::Own), "a shown Self cell is keyed with its own swatch");
        let row_a = d.layout.placed(&RowKey::from("a")).unwrap();
        let diag = row_a.cells.iter().find(|c| &*c.column == "a").unwrap();
        assert_eq!((diag.look, diag.label.is_none()), (CellLook::Own, true), "Self is the soft ground and its dot, never an empty box");
        let dots = d.scene.draw_list().iter().filter(|(r, _)| r.kind == scene_marks::record::kind::RECT && (r.a[2] - r.a[0] - kit.styles.heat_matrix.own_dot).abs() < 1e-3).count();
        assert!(dots >= 2, "each Self cell and its key draw the dot: {dots}");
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
        let total = glyphs(&row_a.margin.as_ref().and_then(|m| m.text.as_ref()).expect("the total").1);
        assert_eq!(total, "82,400", "the Total column prints whole figures in full while they fit");
    }
}

#[test]
fn opinions_at_both_ends_of_the_scale_print_their_figures() {
    let kit = Kit::new();
    let mut b = MatrixBuilder::new(1, Scale::diverging(Format::Number(widget_core::NumberFormat::new(0).signed())).around(Fixed::ZERO));
    for k in ["A", "B", "C"] {
        b.column(k, Head::named(k));
    }
    b.row("A", Head::named("A")).cell("B", Entry::value(known(100))).cell("C", Entry::value(known(-100)));
    b.row("B", Head::named("B")).cell("A", Entry::value(known(-3)));
    let m = b.build().unwrap();
    for w in [900.0, 600.0, 420.0] {
        let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(w, 300.0));
        let row = d.layout.placed(&RowKey::from("A")).unwrap();
        let printed = |c: &str| row.cells.iter().find(|x| &*x.column == c).and_then(|x| x.label.as_ref()).map(|l| glyphs(&l.1));
        assert_eq!(printed("B").as_deref(), Some("+100"), "at {w}");
        assert_eq!(printed("C").as_deref(), Some("\u{2212}100"), "at {w}");
    }
}

#[test]
fn a_dense_matrix_shortens_figures_before_losing_a_column() {
    let kit = Kit::new();
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::WholePercent).fixed(Fixed::ZERO, Fixed::integer(100)));
    for i in 0..14 {
        let key = format!("C{i}");
        let head = Head::named("A Country").art(Art::new(format!("{}{key}", widget_core::art::FLAG_PREFIX), &*key));
        b.column(&key, head.clone());
        b.row(&key, head).absent(Entry::value(known(85)));
    }
    let m = b.build().unwrap();
    for (width, expected) in [(295.0, "85"), (780.0, "85%")] {
        let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(width, 600.0));
        assert!(d.layout.legend_marks.ramp);
        assert_eq!(d.layout.columns.len(), 14, "all columns fit at {width}");
        let cell = &d.layout.visible[0].cells[1];
        assert_eq!(glyphs(&cell.label.as_ref().unwrap().1), expected);
        assert_eq!(cell.printed, "85%");
    }

    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    b.margin("Total", Format::Integer);
    for i in 0..10 {
        let key = format!("C{i}");
        let head = Head::named("A Country").art(Art::new(format!("{}{key}", widget_core::art::FLAG_PREFIX), &*key));
        b.column(&key, head.clone());
        let count = if i == 0 { 91_856 } else { 735_123 };
        b.row(&key, head).cell(&format!("C{}", (i + 1) % 10), Entry::value(known(count))).margin(known(count));
    }
    let m = b.build().unwrap();
    let mut kit = kit;
    for (width, em, expected) in [(380.0, 0.55, "91K"), (392.0, 0.67, "91K"), (700.0, 0.55, "91,856")] {
        kit.text.em = em;
        let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(width, 380.0));
        assert_eq!(d.layout.columns.len(), 10, "all columns fit beside the total at {width}");
        let cell = &d.layout.visible[0].cells[1];
        assert_eq!(glyphs(&cell.label.as_ref().unwrap().1), expected);
        assert_eq!(cell.printed, "91,856");
        assert!(d.layout.visible[1].cells[2].label.is_some(), "the wider figure fits at {width}");
    }
}

fn glyphs(shaped: &scene_marks::ShapedText) -> String {
    shaped.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()
}

#[test]
fn column_heads_are_flags_only_and_name_their_country_in_the_hover_card() {
    let kit = Kit::new();
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    let names = [("AFG", "Afghanistan"), ("PER", "Iran"), ("GER", "Germany"), ("FRA", "France")];
    for (i, (k, n)) in names.iter().enumerate() {
        b.column(k, head(n, i).short(k));
    }
    b.column("UNK", Head::named("Target not known").short("?"));
    b.row("GER", head("Germany", 2).short("GER")).cell("AFG", Entry::value(known(12)));
    let m = b.build().unwrap();
    for w in [900.0, 400.0, 260.0, 180.0] {
        let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(w, 320.0));
        for c in d.layout.columns.iter().filter(|c| &*c.key != "UNK") {
            assert!(c.art.is_some() && c.code.is_none(), "at {w}: {} is its flag alone", c.key);
        }
        let unk = d.layout.columns.iter().find(|c| &*c.key == "UNK").unwrap();
        assert_eq!(unk.code.as_ref().map(|c| glyphs(&c.1)).as_deref(), Some("?"), "a column without a flag shows its short tag");
        let nodes = d.scene.semantics();
        assert!(nodes.iter().any(|n| n.role == Role::ColumnHeader && n.name == "Afghanistan"));
        let tip = crate::matrix::family::tooltip(&m, &d.layout, &MatrixTarget::Column(Arc::from("AFG"))).expect("column header tooltip");
        assert_eq!((tip.title.as_str(), tip.art.is_some()), ("Afghanistan", true));
    }
    let d = draw::<HeatMatrix>(&kit, &big(400), None, &MatrixState::default(), body(400.0, 320.0));
    assert!(d.layout.columns.iter().all(|c| c.art.is_none() || d.layout.geo.cw - kit.styles.heat_matrix.cell_gap >= kit.styles.heat_matrix.flag_min_width), "a flag is left out of a column too narrow for it");
}

#[test]
fn matrix_row_headers_expand_gutter_first_and_keep_country_names_on_overflow() {
    let kit = Kit::new();
    let mut fits_b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    fits_b.column("A", Head::named("Alpha").short("ALP"));
    fits_b.row("ENG", Head::named("United Kingdom").short("ENG")).cell("A", Entry::value(known(10)));
    fits_b.row("PER", Head::named("Iran").short("PER")).cell("A", Entry::value(known(5)));
    let fits_m = fits_b.build().unwrap();
    let fits_d = draw::<HeatMatrix>(&kit, &fits_m, None, &MatrixState::default(), body(640.0, 260.0));
    assert_eq!(glyphs(&fits_d.layout.placed(&RowKey::from("ENG")).unwrap().name.as_ref().unwrap().1), "United Kingdom");

    let mut over_b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    over_b.column("A", Head::named("Alpha").short("ALP"));
    let long_country = "Democratic Republic of the Congo and Associated Provinces";
    over_b.row("COG", Head::named(long_country).short("COG")).cell("A", Entry::value(known(10)));
    over_b.row("PER", Head::named("Iran").short("PER")).cell("A", Entry::value(known(5)));
    let over_m = over_b.build().unwrap();
    let over_d = draw::<HeatMatrix>(&kit, &over_m, None, &MatrixState::default(), body(640.0, 260.0));
    let cog = glyphs(&over_d.layout.placed(&RowKey::from("COG")).unwrap().name.as_ref().unwrap().1);
    assert!(cog == long_country || (cog.ends_with('\u{2026}') && long_country.starts_with(cog.trim_end_matches('\u{2026}'))), "a long row name takes the gutter's free room, and is otherwise cut after whole words, never its tag: {cog:?}");
    assert_eq!(glyphs(&over_d.layout.placed(&RowKey::from("PER")).unwrap().name.as_ref().unwrap().1), "Iran", "a name that fits is drawn whole");
    let nodes = over_d.scene.semantics();
    assert!(nodes.iter().any(|n| n.role == Role::Row && n.name == long_country));

    let flag = widget_core::Art::new(format!("{}COG", widget_core::art::FLAG_PREFIX), "COG");
    let mut flagged_b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    flagged_b.column("A", Head::named("Alpha").short("ALP"));
    flagged_b.row("COG", Head::named(long_country).short("COG").art(flag)).cell("A", Entry::value(known(10)));
    let flagged_m = flagged_b.build().unwrap();
    let flagged_d = draw::<HeatMatrix>(&kit, &flagged_m, None, &MatrixState::default(), body(640.0, 260.0));
    let drawn = flagged_d.layout.placed(&RowKey::from("COG")).unwrap().name.as_ref().map(|n| glyphs(&n.1)).unwrap_or_default();
    assert!(drawn == long_country || (drawn.ends_with('\u{2026}') && long_country.starts_with(&format!("{} ", drawn.trim_end_matches('\u{2026}')))), "a long country name beside its flag is whole or cut after whole words, never dropped while a word fits: {drawn:?}");
    assert!(flagged_d.scene.semantics().iter().any(|n| n.role == Role::Row && n.name == long_country), "and still names itself");
}

#[test]
fn empty_matrix_draws_sentence_instead_of_legend_only() {
    use widget_core::model::Codec;
    let kit = Kit::new();
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    b.empty("No Active Espionage Networks");
    let m = b.build().unwrap();
    assert_eq!(MatrixModel::from_bytes(&m.to_bytes()).unwrap().spec.0.empty.as_ref().map(|e| e.label()), Some("No Active Espionage Networks"));
    let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(640.0, 240.0));
    assert_eq!(HeatMatrix::natural(&m, &d.layout, &MatrixState::default()), None, "a body that says nothing reports no natural size, so its sentence keeps the interface's size");
    let nodes = d.scene.semantics();
    assert!(nodes.iter().any(|n| n.role == scene_marks::Role::Status && n.name == "No Active Espionage Networks"), "empty matrix states why: {nodes:?}");
    assert!(!nodes.iter().any(|n| n.role == scene_marks::Role::Table), "empty matrix omits empty table: {nodes:?}");
}


fn text(s: &str) -> widget_core::TextValue {
    widget_core::TextValue::Known(widget_core::Text::new(s).unwrap())
}

#[test]
fn a_cell_carries_further_hover_facts_and_an_empty_cell_says_what_it_is() {
    let kit = Kit::new();
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    b.figure("{row} \u{2192} {column}");
    for k in ["GER", "ENG", "FRA"] {
        b.column(k, Head::named(k));
    }
    b.row("GER", Head::named("GER"))
        .cell("ENG", Entry::value(known(2)))
        .fact("ENG", "Operatives", text("Hans, Greta"))
        .fact_value("ENG", "Strength", unread(), Format::Integer);
    b.row("ENG", Head::named("ENG")).cell("FRA", Entry::value(known(1)));
    b.row("FRA", Head::named("FRA")).cell("GER", Entry::value(Value::NotApplicable(reason("Not at war with each other")))).cell("ENG", Entry::value(Value::Zero));
    let m = b.build().unwrap();
    assert_eq!(MatrixModel::from_bytes(&m.to_bytes()).unwrap(), *m, "the facts round-trip through bytes");
    let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(520.0, 260.0));
    let tip = |row: &str, column: &str| crate::matrix::family::tooltip(&m, &d.layout, &MatrixTarget::Cell(RowKey::from(row), Arc::from(column))).unwrap();
    let full = tip("GER", "ENG");
    assert_eq!(full.title, "GER \u{2192} ENG");
    assert_eq!((full.rows[0].label.as_str(), &full.rows[0].value), ("GER \u{2192} ENG", &TipValue::Figure("2".into())), "the cell's own value leads under its pair: {:?}", full.rows);
    assert!(full.rows.iter().any(|r| r.label == "Operatives" && r.value == TipValue::Text("Hans, Greta".into())), "{:?}", full.rows);
    assert!(full.rows.iter().any(|r| r.label == "Strength" && matches!(r.value, TipValue::NotRecorded(_))), "an unread fact is a dash: {:?}", full.rows);
    let empty = tip("FRA", "ENG").rows;
    assert!(matches!(&empty[..], [r] if r.label == "FRA \u{2192} ENG" && r.value == TipValue::Text(crate::matrix::facts::NONE.into())), "a pair known to hold none says None under its directed pair and nothing else: {empty:?}");
    let apart = tip("FRA", "GER").rows;
    assert!(matches!(&apart[..], [r] if r.value == TipValue::NotApplicable(reason("Not at war with each other"))), "a pair the reading does not apply to says so with its reason, never that nothing was recorded: {apart:?}");
    let spoken = |row: &str, column: &str| crate::matrix::facts::cell(&m, m.rows.position(&RowKey::from(row)).unwrap(), column).spoken();
    assert_eq!((spoken("FRA", "ENG"), spoken("FRA", "GER")), (crate::matrix::facts::NONE.to_owned(), crate::matrix::facts::NOT_APPLICABLE.to_owned()), "and speech tells the two apart, saying the key's words");
    assert!(crate::matrix::family::tooltip(&m, &d.layout, &MatrixTarget::Cell(RowKey::from("GER"), Arc::from("GER"))).is_none(), "a country's cell with itself has nothing to add, so it shows no card");
    let mut wrong = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    wrong.column("A", Head::named("A"));
    wrong.row("A", Head::named("A")).fact("Z", "Operatives", text("Hans"));
    assert_eq!(wrong.build().unwrap_err().to_string(), widget_core::model::Refusal::new(crate::matrix::model::UNKNOWN_COLUMN).row(RowKey::from("A")).column("Z").to_string(), "a fact on a column the matrix lacks is refused by name");
}

#[test]
fn a_followed_row_held_at_the_foot_stays_put_while_the_rows_scroll() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel_of(big_following(30, Some("C0029")), (700.0, 320.0), &cx);
    let frame = widget_core::Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing: false, reduced: false, reset: false };
    p.pose(&cx, &widget_core::Clock::still(0.0));
    let l = p.layout().unwrap();
    let _ = p.wheel(&cx, Point::new(l.geo.grid.x0 + 4.0, l.geo.grid.y0 + 4.0), Point::new(0.0, 0.0), widget_core::Step::Notches(3));
    let slot = Key::of(("heat-matrix", "row-slot", "C0029"));
    let mut held = 0;
    for step in 0..90 {
        p.pose(&cx, &frame);
        p.rebuild(&cx, Fades::NONE);
        p.pose(&cx, &widget_core::Clock { dt: 0.0, ..frame });
        let l = p.layout().unwrap();
        let Some(row) = l.visible.iter().find(|r| r.key.as_str() == "C0029") else { continue };
        let drawn = p.scene().transform(slot).unwrap().translate.y + row.y;
        let wanted = l.geo.grid.y0 - l.scroll_y + row.y;
        assert!((drawn - wanted).abs() < 1.0, "frame {step}: the followed row is drawn where it is held, not carried by the scroll: drawn {drawn}, held {wanted}");
        held += 1;
    }
    assert!(held > 30, "the followed row stays held through the scroll: {held}");
}

fn panel_of(m: Valid<MatrixModel>, size: (f32, f32), cx: &widget_core::Ctx<'_>) -> Panel<HeatMatrix> {
    widget_frame::install();
    let mut p = Panel::<HeatMatrix>::new(widget_core::FrameContent { title: "Trade Flows".into(), ..widget_core::FrameContent::default() }, widget_core::body::Subject { subject: "s".into(), things: "t".into(), loading_label: None, pinned: false }, size);
    p.set_body(widget_core::Body::Picture);
    p.set_model(m, None);
    p.rebuild(cx, Fades::NONE);
    p
}

fn four() -> Valid<MatrixModel> {
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer).unit("Units Per Day"));
    b.drill("Trade Flows", "Trade", "Units Per Day");
    let keys = ["GER#1", "ITA#2", "SOV#3", "ENG#4"];
    for (i, k) in keys.iter().enumerate() {
        b.column(k, head(k, i).short(&k[..3]));
    }
    for (i, k) in keys.iter().enumerate() {
        let mut r = b.row(k, head(k, i).short(&k[..3]));
        for (j, to) in keys.iter().enumerate().filter(|(j, _)| *j != i) {
            r = r.cell(to, Entry::value(known(10 * (i + j) as i64)));
        }
        if *k == "GER#1" {
            let part = |key: &str, name: &str, v: i64| crate::Part { key: key.into(), name: text(name), value: known(v) };
            let _ = r.parts("ITA#2", vec![part("part:steel", "Steel", 4), part("part:coal", "Coal", 6)]);
        }
    }
    b.build().unwrap()
}

fn diagonal_holds(l: &MatrixLayout, model: &MatrixModel) -> bool {
    let m = l.model(model);
    m.rows.rows().iter().enumerate().all(|(i, r)| m.columns.position(&r.key) == Some(i))
}

#[test]
fn dragging_a_row_or_a_column_moves_its_country_on_both_axes_and_saves_the_order() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel_of(four(), (900.0, 420.0), &cx);
    let l = p.layout().unwrap();
    let (g, model) = (l.geo, p.model().unwrap().clone());
    let head = l.head_rect(&model, &RowKey::from("GER#1")).unwrap();
    let from = Point::new(head.x0 + 4.0, f32::midpoint(head.y0, head.y1));
    let _ = p.press(&cx, from, widget_core::Button::Primary);
    let to = Point::new(from.x, from.y + g.ch * 2.0);
    let _ = p.pointer_move(&cx, Point::new(from.x, from.y + g.ch));
    let _ = p.pointer_move(&cx, to);
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    assert!(p.state().dragging() && diagonal_holds(l, &model), "while dragging, the row and its column move together");
    let intents = p.release(&cx, to, widget_core::Button::Primary);
    let saved = intents.iter().find_map(|i| match i {
        widget_core::Intent::Rows { option, keys } if &**option == crate::MATRIX_ORDER => Some(keys.iter().map(|k| k.to_string()).collect::<Vec<_>>()),
        _ => None,
    });
    assert_eq!(saved.as_deref(), Some(&["ITA#2".to_owned(), "SOV#3".to_owned(), "GER#1".to_owned(), "ENG#4".to_owned()][..]), "the drop saves the order by country key: {intents:?}");
    p.rebuild(&cx, Fades::NONE);
    assert!(diagonal_holds(p.layout().unwrap(), &model), "the held order keeps Self on the diagonal until the model catches up");

    let mut p = panel_of(four(), (900.0, 420.0), &cx);
    let l = p.layout().unwrap();
    let (col, cw) = (l.column_rect(&model, "ENG#4").unwrap(), l.geo.cw);
    let from = Point::new(f32::midpoint(col.x0, col.x1), f32::midpoint(col.y0, col.y1));
    let _ = p.press(&cx, from, widget_core::Button::Primary);
    let to = Point::new(from.x - cw * 3.0, from.y);
    let _ = p.pointer_move(&cx, to);
    let intents = p.release(&cx, to, widget_core::Button::Primary);
    p.rebuild(&cx, Fades::NONE);
    assert!(diagonal_holds(p.layout().unwrap(), &model));
    assert!(intents.iter().any(|i| matches!(i, widget_core::Intent::Rows { option, keys } if &**option == crate::MATRIX_ORDER && keys.first().map(|k| &**k) == Some("ENG#4"))), "a column dragged to the front leads both axes: {intents:?}");
}

#[test]
fn hovering_an_unlabelled_matrix_flag_names_it_and_clicking_keeps_the_country() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    let name = "Grand Duchy of the Western Marches and Isles";
    for (tag, named) in [("VES", "Grand Duchy of the Western Marches and Islands"), ("GDW", name)] {
        let flag = Head::named(named).art(Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag));
        b.column(tag, flag.clone());
        b.row(tag, flag).absent(Entry::value(known(1)));
    }
    let mut p = panel_of(b.build().unwrap(), (280.0, 300.0), &cx);
    let l = p.layout().unwrap();
    let row = l.placed(&RowKey::from("GDW")).unwrap();
    let flag = row.art.as_ref().unwrap().0;
    let at = Point::new(f32::midpoint(flag.x0, flag.x1), l.geo.grid.y0 - l.scroll_y + f32::midpoint(flag.y0, flag.y1));
    assert!(!l.geo.names.named());
    assert_eq!(p.pick(at).map(|h| h.target), Some(Target::Body(MatrixTarget::Row(row.key.clone()))));
    let _ = p.pointer_move(&cx, at);
    assert_eq!(p.tooltip().map(|t| t.title).as_deref(), Some(name));
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    let intents = p.release(&cx, at, widget_core::Button::Primary);
    assert!(intents.is_empty(), "country selection belongs in settings: {intents:?}");
}

#[test]
fn a_cell_with_parts_drills_into_its_parts_and_escape_comes_back() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = four();
    let mut p = panel_of(model.clone(), (900.0, 420.0), &cx);
    let l = p.layout().unwrap();
    let plain = l.cell_rect(&model, &RowKey::from("GER#1"), "SOV#3").unwrap();
    let at = Point::new(f32::midpoint(plain.x0, plain.x1), f32::midpoint(plain.y0, plain.y1));
    let _ = p.pointer_move(&cx, at);
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    let _ = p.release(&cx, at, widget_core::Button::Primary);
    p.rebuild(&cx, Fades::NONE);
    assert!(p.drill().is_none(), "a pair without parts does not open");
    let cell = p.layout().unwrap().cell_rect(&model, &RowKey::from("GER#1"), "ITA#2").unwrap();
    let at = Point::new(f32::midpoint(cell.x0, cell.x1), f32::midpoint(cell.y0, cell.y1));
    let _ = p.pointer_move(&cx, at);
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    let _ = p.release(&cx, at, widget_core::Button::Primary);
    p.rebuild(&cx, Fades::NONE);
    let drill = p.drill().expect("the pair drills");
    assert_eq!(drill.title("Trade Flows"), "GER#1 \u{2192} ITA#2 Trade");
    assert_eq!(drill.path("Trade Flows"), "Trade Flows \u{203a} GER#1 \u{2192} ITA#2");
    assert_eq!(p.drilled_root().map(|r| r.0), Some(vec!["r:GER#1".to_owned(), "c:ITA#2".to_owned(), "n:GER#1 \u{2192} ITA#2".to_owned()]), "the added widget's root is the pair, by ids, and names it for its title");
    let d = p.layout().unwrap().drilled.as_ref().expect("the parts");
    let names: Vec<String> = d.layout.entries.iter().map(|e| e.name.clone()).collect();
    assert!(names.first().is_some_and(|n| n.starts_with("Coal")) && names.iter().any(|n| n.starts_with("Steel")), "largest part first: {names:?}");
    let _ = p.key(&cx, widget_core::Nav::Escape, widget_core::Mods::default(), 0);
    p.rebuild(&cx, Fades::NONE);
    assert!(p.drill().is_none() && p.layout().unwrap().drilled.is_none(), "Escape goes back to the matrix");
    let mut rooted = panel_of(model, (900.0, 420.0), &cx);
    rooted.set_root(&["r:GER#1".to_owned(), "c:ITA#2".to_owned()]);
    rooted.rebuild(&cx, Fades::NONE);
    let _ = rooted.key(&cx, widget_core::Nav::Escape, widget_core::Mods::default(), 0);
    rooted.rebuild(&cx, Fades::NONE);
    assert!(rooted.layout().unwrap().drilled.is_some(), "a widget added from a drill stays on its pair");
}

#[test]
fn a_legend_entry_hides_its_colour_band_so_its_cells_draw_empty() {
    let kit = Kit::new();
    let cx = kit.cx();
    let build = |hidden: &[&str]| {
        let mut b = MatrixBuilder::new(1, Scale::sequential(Format::WholePercent).fixed(Fixed::ZERO, Fixed::integer(100)));
        b.category(Category::on_ramp("broken", "Broken", crate::Ramp::Sequential, Fixed::integer(1))).category(Category::new("paused", "Paused", None));
        b.hidden(&hidden.iter().map(|h| Arc::from(*h)).collect::<Vec<_>>());
        for k in ["A", "B", "C"] {
            b.column(k, Head::named(k));
        }
        b.row("A", Head::named("A")).cell("B", Entry::category("broken")).cell("C", Entry::category("paused")).fact("B", "Status", text("Broken"));
        b.build().unwrap()
    };
    let p = panel_of(build(&[]), (900.0, 420.0), &cx);
    let l = p.layout().unwrap();
    let look = |l: &MatrixLayout, c: &str| l.placed(&RowKey::from("A")).unwrap().cells.iter().find(|x| &*x.column == c).unwrap().look;
    let top = crate::legend::category_colour(&Category::on_ramp("broken", "Broken", crate::Ramp::Sequential, Fixed::integer(1)), &widget_core::series::Dealt::default(), &cx);
    assert_eq!(Some(look(l, "B")), top.map(CellLook::Fill), "Broken is the top of the ramp, drawn as one colour that clears the mark floor");
    let tip = crate::matrix::family::tooltip(&build(&[]), l, &MatrixTarget::Cell(RowKey::from("A"), "B".into())).unwrap();
    assert_eq!(tip.rows[0].swatch, top.map(|ink| widget_core::paint::Swatch::Legend(ink, widget_core::paint::Pattern::Solid)), "the hover uses the colour of the category's legend key");
    let (rect, id, _) = l.legend_marks.hits.iter().find(|h| &*h.1 == "broken").cloned().expect("the Broken key is a toggle");
    let at = Point::new(f32::midpoint(rect.x0, rect.x1), f32::midpoint(rect.y0, rect.y1));
    let mut p = p;
    let _ = p.pointer_move(&cx, at);
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    let intents = p.release(&cx, at, widget_core::Button::Primary);
    assert!(intents.iter().any(|i| matches!(i, widget_core::Intent::Rows { option, keys } if &**option == widget_core::legend_toggle::OPTION && keys.iter().map(|k| &**k).eq([&*id]))), "{intents:?}");
    let hidden = panel_of(build(&["broken"]), (900.0, 420.0), &cx);
    let l = hidden.layout().unwrap();
    assert_eq!(look(l, "B"), CellLook::Empty, "a hidden band's cells draw empty");
    assert!(matches!(look(l, "C"), CellLook::Track), "other bands stay");
    assert!(l.legend.entries.iter().any(|e| e.label == "Broken" && e.hidden), "the key stays, marked hidden");
}

#[test]
fn hovering_a_cell_lights_its_row_and_column_and_gives_its_card() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = four();
    let mut p = panel_of(model.clone(), (900.0, 420.0), &cx);
    let cell = p.layout().unwrap().cell_rect(&model, &RowKey::from("GER#1"), "SOV#3").unwrap();
    let at = Point::new(f32::midpoint(cell.x0, cell.x1), f32::midpoint(cell.y0, cell.y1));
    let _ = p.pointer_move(&cx, at);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.state().list.hover, Some(MatrixTarget::Cell(RowKey::from("GER#1"), Arc::from("SOV#3"))), "the pointer is over the cell");
    let tip = p.tooltip().expect("the hovered cell has a card");
    assert_eq!(tip.title, "GER#1 \u{2192} SOV#3");
    assert_eq!(tip.art.as_ref().map(|a| a.short.as_ref()), Some("GER"));
    assert_eq!(tip.pair_art.as_ref().map(|a| a.short.as_ref()), Some("SOV"));
    let grid = p.layout().unwrap().geo.grid;
    let band = |part: &'static str| p.scene().painted_bounds(scene_marks::Key::of(("heat-matrix", part))).map(|(r, _)| r);
    let column = band("lit-column");
    assert!(column.is_some_and(|r| (r.x0 - cell.x0).abs() <= 1.0 && (r.x1 - cell.x1).abs() <= 1.0 && r.height() > cell.height() * 2.0), "the lit column carries the hover band down over its filled cells, so it reads on a full matrix: {column:?} for {cell:?} in {grid:?}");
    let row = band("lit-row");
    assert!(row.is_some_and(|r| (r.y0 - cell.y0).abs() <= 1.0 && (r.y1 - cell.y1).abs() <= 1.0 && r.width() > cell.width() * 2.0), "and the lit row along its cells alike: {row:?}");
    let white = [scene_marks::Key::of(("heat-matrix", "hover-band")).child("head-lit"), scene_marks::Key::of(("heat-matrix", "outline")), scene_marks::Key::of(("heat-matrix", "lit-column", "left")), scene_marks::Key::of(("heat-matrix", "lit-row", "top"))];
    assert!(white.iter().all(|k| p.scene().painted_bounds(*k).is_none()), "the hover is the shared grey band alone, with no white rule, bar or outline");

    let followed = big_following(6, Some("C0002"));
    let p = panel_of(followed, (900.0, 420.0), &cx);
    let g = p.layout().unwrap().geo;
    let ring = p.scene().painted_bounds(scene_marks::Key::of(("heat-matrix", "C0002", "followed-ring"))).map(|(r, _)| r);
    assert!(ring.is_some_and(|r| r.x0 >= g.grid.x0 && r.width() > g.cw), "the followed row's mark runs across its cells, not only its name: {ring:?}");
}

#[test]
fn a_matrix_keeps_its_row_height_whatever_its_row_count_and_ends_on_a_whole_row() {
    let kit = Kit::new();
    let st = &kit.styles.heat_matrix;
    let tighten = kit.styles.frame.row_tighten;
    for (rows, w, h) in [(3, 700.0, 300.0), (10, 700.0, 300.0), (10, 700.0, 170.0), (11, 300.0, 380.0)] {
        let ch = draw::<HeatMatrix>(&kit, &big(rows), None, &MatrixState::default(), body(w, h)).layout.geo.ch;
        assert!(ch <= st.row_height && ch >= st.row_height - tighten, "{rows} rows in {h} px keep the matrix's row height, less at most the row tighten: {ch}");
    }
    let g = draw::<HeatMatrix>(&kit, &big(10), None, &MatrixState::default(), body(700.0, 170.0)).layout.geo;
    let whole = g.grid.height() / g.ch;
    assert!((whole - whole.round()).abs() < 1e-3 && g.extent_y > g.grid.height(), "the grid ends on a row boundary and scrolls for the rest: {g:?}");
}

fn ranked(order: &[&str], scores: &[u32]) -> Valid<MatrixModel> {
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100)));
    for (i, k) in order.iter().enumerate() {
        b.column(k, head(k, i));
    }
    for (i, k) in order.iter().enumerate() {
        let mut r = b.row(k, head(k, i)).tie(known(i64::from(scores[i])));
        for to in order.iter().filter(|t| *t != k) {
            r = r.cell(to, Entry::value(known(10)));
        }
    }
    b.build().unwrap()
}

#[test]
fn a_rank_change_slides_the_row_and_its_column_together_and_reduced_motion_snaps() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel_of(ranked(&["A", "B", "C"], &[1, 2, 3]), (900.0, 420.0), &cx);
    p.pose(&cx, &widget_core::Clock::still(0.0));
    let row_slot = |k: &str| Key::of(("heat-matrix", "row-slot", k));
    let column_slot = |k: &str| Key::of(("heat-matrix", "column-slot", k));
    let rest_row = p.scene().transform(row_slot("C")).unwrap().translate.y;
    let rest_col = p.scene().transform(column_slot("C")).unwrap().translate.x;
    p.set_model(ranked(&["C", "A", "B"], &[1, 2, 3]), None);
    p.rebuild(&cx, Fades::NONE);
    let step = widget_core::Clock { dt: 0.05, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false };
    p.pose(&cx, &step);
    let (mid_row, mid_col) = (p.scene().transform(row_slot("C")).unwrap().translate.y, p.scene().transform(column_slot("C")).unwrap().translate.x);
    let geo = p.layout().unwrap().geo;
    let (left_row, left_col) = ((mid_row - rest_row) / geo.ch, (mid_col - rest_col) / geo.cw);
    assert!(left_row > 0.05 && left_row < 2.0, "C's row is still on its way up from two rows down: {left_row} rows to go");
    assert!((left_row - left_col).abs() < 0.05, "its column has as far left to go, so the diagonal holds: {left_row} rows, {left_col} columns");
    for _ in 0..120 {
        p.pose(&cx, &step);
    }
    let settled = (p.scene().transform(row_slot("C")).unwrap().translate.y, p.scene().transform(column_slot("C")).unwrap().translate.x);
    assert!((settled.0 - rest_row).abs() < 1.0 && (settled.1 - rest_col).abs() < 1.0, "and both settle in the new place: {settled:?}");
    p.set_model(ranked(&["A", "B", "C"], &[1, 2, 3]), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &widget_core::Clock { reduced: true, ..step });
    assert_eq!(p.scene().transform(row_slot("C")).unwrap().translate.y, rest_row, "reduced motion snaps");
}

#[test]
fn a_tie_keeps_the_order_already_shown() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel_of(ranked(&["B", "A", "C"], &[1, 2, 3]), (900.0, 420.0), &cx);
    p.set_model(ranked(&["A", "B", "C"], &[1, 1, 2]), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.layout().unwrap().shown_keys(), [RowKey::from("B"), RowKey::from("A"), RowKey::from("C")], "A and B now tie, so B keeps its place above A");
    let l = p.layout().unwrap();
    let m = l.model(p.model().unwrap());
    assert_eq!(m.columns.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["B", "A", "C"], "on both axes");
    p.set_model(ranked(&["A", "B", "C"], &[1, 2, 3]), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.layout().unwrap().shown_keys(), [RowKey::from("A"), RowKey::from("B"), RowKey::from("C")], "a real change of rank moves them");

    let totalled = |rows: &[(&str, i64)]| {
        let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
        b.margin("Total", Format::Integer);
        for (i, (k, _)) in rows.iter().enumerate() {
            b.column(k, head(k, i));
        }
        for (i, (k, total)) in rows.iter().enumerate() {
            let mut r = b.row(k, head(k, i)).tie(known(*total)).margin(known(*total));
            for (to, _) in rows.iter().filter(|(t, _)| t != k) {
                r = r.cell(to, Entry::value(known(10)));
            }
        }
        b.build().unwrap()
    };
    let mut p = panel_of(totalled(&[("B", 1_400_000), ("A", 1_300_000), ("C", 900_000)]), (400.0, 420.0), &cx);
    assert!(p.layout().unwrap().geo.margin_compact, "the totals print short at this width");
    p.set_model(totalled(&[("A", 1_336_000), ("B", 1_331_500), ("C", 900_000)]), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.layout().unwrap().shown_keys(), [RowKey::from("B"), RowKey::from("A"), RowKey::from("C")], "both totals print 1.33M, a tie as shown, so B keeps its place");
    p.set_model(totalled(&[("A", 1_400_000), ("B", 1_300_000), ("C", 900_000)]), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.layout().unwrap().shown_keys(), [RowKey::from("A"), RowKey::from("B"), RowKey::from("C")], "1.40M above 1.30M moves them");
}

#[test]
fn a_drilled_cell_grows_into_the_parts_bar_and_shrinks_back_into_its_cell() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = four();
    let mut p = panel_of(model.clone(), (900.0, 420.0), &cx);
    p.pose(&cx, &widget_core::Clock::still(0.0));
    let cell = p.layout().unwrap().cell_rect(&model, &RowKey::from("GER#1"), "ITA#2").unwrap();
    let at = Point::new(f32::midpoint(cell.x0, cell.x1), f32::midpoint(cell.y0, cell.y1));
    let _ = p.pointer_move(&cx, at);
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    let _ = p.release(&cx, at, widget_core::Button::Primary);
    p.rebuild(&cx, Fades::NONE);
    let step = widget_core::Clock { dt: 0.03, fraction: 0.0, interval: 1.0, playing: false, reduced: false, reset: false };
    p.pose(&cx, &step);
    let bar = Key::of(("breakdown", "picture slot"));
    let early = p.scene().transform(bar).unwrap().scale;
    assert!(early.x < 0.9, "the bar starts near the cell's width and grows: {early:?}");
    for _ in 0..120 {
        p.pose(&cx, &step);
    }
    let grown = p.scene().transform(bar).unwrap();
    assert!((grown.scale.x - 1.0).abs() < 1e-3 && grown.translate.x.abs() < 1.0, "and settles at full size: {grown:?}");
    let _ = p.key(&cx, widget_core::Nav::Escape, widget_core::Mods::default(), 0);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &step);
    let slot = Key::of(("heat-matrix", "cell-slot", "GER#1", "ITA#2"));
    assert!(p.scene().transform(slot).unwrap().scale.x > 1.5, "going back, the cell starts as wide as the bar and shrinks into place");
    p.pose(&cx, &widget_core::Clock { reduced: true, ..step });
    assert_eq!(p.scene().transform(slot).unwrap().scale.x, 1.0, "reduced motion snaps");
}

#[test]
fn whole_figures_print_with_separators_and_a_column_turns_compact_only_together() {
    let kit = Kit::new();
    let build = |totals: [i64; 3], deep: [i64; 3]| {
        let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
        b.margin("Total", Format::Integer);
        for k in ["A", "B", "C"] {
            b.column(k, Head::named(k));
        }
        for (i, k) in ["A", "B", "C"].iter().enumerate() {
            let small = if i == 0 { 1_072 } else { 8 };
            let others: Vec<&str> = ["A", "B", "C"].into_iter().filter(|o| o != k).collect();
            let _ = b.row(k, Head::named(k)).cell(others[0], Entry::value(known(small))).cell(others[1], Entry::value(known(deep[i]))).margin(known(totals[i]));
        }
        b.build().unwrap()
    };
    let printed_at = |m: &MatrixModel, w: f32| {
        let d = draw::<HeatMatrix>(&kit, m, None, &MatrixState::default(), body(w, 140.0));
        let total = |r: &str| d.layout.placed(&RowKey::from(r)).and_then(|p| p.margin.as_ref()).and_then(|m| m.text.as_ref()).map(|t| glyphs(&t.1)).unwrap_or_default();
        let cell = |r: &str, c: &str| d.layout.placed(&RowKey::from(r)).and_then(|p| p.cells.iter().find(|x| &*x.column == c)).and_then(|x| x.label.as_ref()).map(|l| glyphs(&l.1)).unwrap_or_default();
        (["A", "B", "C"].map(total), cell("A", "B"), cell("B", "A"), cell("A", "C"), cell("B", "C"))
    };
    let printed = |m: &MatrixModel| printed_at(m, 700.0);
    let (totals, a_b, b_a, ..) = printed(&build([1_072, 768, 572], [4, 3, 2]));
    assert_eq!(totals, ["1,072", "768", "572"], "whole figures read in full with a thousands separator");
    assert_eq!((a_b.as_str(), b_a.as_str()), ("1,072", "8"), "and so do cells that fit");
    let (totals, ..) = printed(&build([6_570_000, 768, 572], [5_233_838, 239_000, 2]));
    assert_eq!(totals, ["6,570,000", "768", "572"], "a wide matrix gives its Total the room to read in full");
    let (totals, .., a_c, b_c) = printed_at(&build([6_570_000, 768, 572], [5_233_838, 239_000, 2]), 300.0);
    assert_eq!(totals, ["6.57M", "768", "572"], "a Total too wide for its column turns the whole column compact");
    assert_eq!((a_c.as_str(), b_c.as_str()), ("5.2M", "239.0K"), "a cell column too narrow for one figure is compact throughout, each cell keeping its own suffix and the cells sharing one count of decimals");
}

#[test]
fn a_leaving_country_slides_out_past_the_grid_while_the_rest_close_up() {
    let kit = Kit::new();
    let cx = kit.cx();
    let fades = Fades { enter: cx.tokens.motion.enter.seconds(), exit: cx.tokens.motion.exit.seconds() };
    let row_slot = |k: &str| Key::of(("heat-matrix", "row-slot", k));
    let column_slot = |k: &str| Key::of(("heat-matrix", "column-slot", k));
    let cell_slot = |r: &str, c: &str| Key::of(("heat-matrix", "cell-slot", r, c));
    let ty = |p: &Panel<HeatMatrix>, k: Key| p.scene().transform(k).map(|t| t.translate);
    let row_y = |p: &Panel<HeatMatrix>, k: &str| p.layout().unwrap().placed(&RowKey::from(k)).unwrap().y;
    let step = widget_core::Clock { dt: 0.03, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false };
    let leaving = |reduced: bool| {
        let mut p = panel_of(ranked(&["A", "B", "C"], &[1, 2, 3]), (900.0, 420.0), &cx);
        p.pose(&cx, &widget_core::Clock::still(0.0));
        let rest = (ty(&p, row_slot("B")).unwrap(), ty(&p, column_slot("B")).unwrap());
        let c_was = row_y(&p, "C");
        p.set_model(ranked(&["A", "C"], &[1, 2]), None);
        p.rebuild(&cx, fades);
        p.pose(&cx, &widget_core::Clock { reduced, ..step });
        (p, rest, c_was)
    };
    let (mut p, (row_rest, column_rest), c_was) = leaving(false);
    let geo = p.layout().unwrap().geo;
    let away = |p: &Panel<HeatMatrix>| (ty(p, row_slot("B")).map(|t| t.y - row_rest.y), ty(p, column_slot("B")).map(|t| t.x - column_rest.x));
    let (down, right) = away(&p);
    assert!(down.is_some_and(|d| d > 0.0 && d < geo.grid.height()), "B's row is drawn on its way down after it left the model: {down:?}");
    assert!(right.is_some_and(|r| r > 0.0 && r < geo.grid.width()), "and its column on its way right: {right:?}");
    let rising = ty(&p, row_slot("C")).unwrap().y - row_rest.y;
    assert!(rising > 0.0 && rising < geo.ch, "while C closes up from below: {rising}");
    let (gone_cell, kept_cell) = (ty(&p, cell_slot("C", "B")).unwrap(), ty(&p, cell_slot("C", "A")).unwrap());
    let c_moved = row_y(&p, "C") - c_was;
    assert!((gone_cell.y - kept_cell.y - c_moved).abs() < 1.0, "B's cell in C's row rides up with C, each slot moved from its own place, the gone cell's in C's old row: {gone_cell:?} against {kept_cell:?}, C moved {c_moved}");
    let mut last = (0.0, 0.0);
    for _ in 0..240 {
        if let (Some(d), Some(r)) = away(&p) {
            assert!(d >= last.0 && r >= last.1, "B only ever moves out");
            last = (d, r);
        }
        p.pose(&cx, &step);
    }
    assert!(last.0 >= geo.grid.height() - geo.ch && last.1 >= geo.grid.width() - geo.cw, "B was drawn until it cleared the grid: {last:?}");
    assert_eq!(away(&p), (None, None), "then it is gone");
    assert!((ty(&p, row_slot("C")).unwrap().y - row_rest.y).abs() < 1.0, "and C rests in B's old place");
    let (q, ..) = leaving(true);
    assert_eq!(away(&q), (None, None), "reduced motion takes it straight out");
}

#[test]
fn every_ramp_cell_drawn_carries_its_figure_however_narrow_the_matrix() {
    let kit = Kit::new();
    let tags = ["USA", "GER", "SOV", "ITA", "JAP", "ENG", "TUR", "SPR", "AST", "COL"];
    let mut b = MatrixBuilder::new(1, Scale::diverging(Format::Integer).fixed(Fixed::integer(-100), Fixed::integer(100)));
    for (i, t) in tags.iter().enumerate() {
        b.column(t, head(t, i));
    }
    for (r, t) in tags.iter().take(4).enumerate() {
        let mut row = b.row(t, head(t, r));
        for (c, other) in tags.iter().enumerate().filter(|(_, o)| *o != t) {
            row = row.cell(other, Entry::value(known([-100, 100, -92, 72, -35, 2][(r + c) % 6])));
        }
    }
    let m = b.build().unwrap();
    for w in [420.0, 380.0, 300.0, 240.0] {
        let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(w, 150.0));
        let cells: Vec<&crate::PlacedCell> = d.layout.visible.iter().flat_map(|p| &p.cells).filter(|c| matches!(c.look, CellLook::Ramp { .. })).collect();
        assert!(!cells.is_empty(), "at {w}: the matrix draws its cells");
        let bare: Vec<(&str, &str)> = cells.iter().filter(|c| c.label.is_none()).map(|c| (&*c.column, c.printed.as_str())).collect();
        assert!(bare.is_empty(), "at {w}: a cell shows its colour without its figure: {bare:?} cw {} ch {} rects {:?}", d.layout.geo.cw, d.layout.geo.ch, cells.iter().filter(|c| c.label.is_none()).map(|c| c.rect).collect::<Vec<_>>());
        let cut: Vec<&str> = cells.iter().filter(|c| c.rect.x1 > d.layout.geo.grid.width() + 1.0).map(|c| &*c.column).collect();
        assert!(cut.is_empty(), "at {w}: a column is cut at the grid's edge, so its figures read short: {cut:?}");
        let g = &d.layout.geo;
        let across = d.scene.painted_bounds(Key::of(("heat-matrix", "rail", "across")).child("thumb")).map(|(r, _)| r);
        let hidden = g.extent_x > g.grid.width() + 0.5;
        assert_eq!(across.is_some(), hidden, "at {w}: columns off to the side are told by the rail, and only then ({} of {} shown)", d.layout.columns.len(), tags.len());
        if let Some(thumb) = across {
            assert!(thumb.y0 >= g.grid.y1 && (thumb.width() - g.grid.width() * g.grid.width() / g.extent_x).abs() <= 1.0, "at {w}: the rail sits under the grid and its thumb is the share of columns in view: {thumb:?} grid {:?} extent {}", g.grid, g.extent_x);
        }
    }
    let short = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(420.0, 90.0));
    let down = short.scene.painted_bounds(Key::of(("heat-matrix", "rail", "down")).child("thumb")).map(|(r, _)| r);
    assert!(short.layout.rows_window.1 - short.layout.rows_window.0 < 4 && down.is_some_and(|t| t.x0 >= short.layout.geo.grid.x1), "rows cut off below are told by a rail beside the grid: {:?} {down:?}", short.layout.rows_window);
    let tall = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(900.0, 300.0));
    assert!(tall.scene.painted_bounds(Key::of(("heat-matrix", "rail", "down")).child("thumb")).is_none() && tall.scene.painted_bounds(Key::of(("heat-matrix", "rail", "across")).child("thumb")).is_none(), "a matrix that shows everything draws no rail");

    let cx = kit.cx();
    let mut p = panel_of(big(50), (620.0, 240.0), &cx);
    for axis in ["across", "down"] {
        let key = Key::of(("heat-matrix", "rail", axis));
        let (thumb, _) = p.scene().painted_bounds(key.child("thumb")).unwrap();
        let (track, _) = p.scene().painted_bounds(key.child("track")).unwrap();
        let at = thumb.centre();
        let end = Point::new(track.x1, track.y1);
        assert!(p.press(&cx, at, widget_core::Button::Primary).is_empty());
        p.pointer_move(&cx, end);
        p.rebuild(&cx, Fades::NONE);
        let (moved, _) = p.scene().painted_bounds(key.child("thumb")).unwrap();
        assert!((moved.x1 - track.x1).abs() <= 1.0 && (moved.y1 - track.y1).abs() <= 1.0, "{axis} scrollbar drags all the way to the end");
        assert!(p.release(&cx, end, widget_core::Button::Primary).is_empty(), "a thumb drag cannot reorder a country");
    }
    let l = p.layout().unwrap();
    assert_eq!(l.rows_window.1, 50);
    assert!(l.columns.iter().any(|c| &*c.key == "C0049"));
}

#[test]
fn row_heads_name_their_flags_whole_or_not_at_all_and_a_gutter_of_flags_alone_is_only_as_wide_as_its_flags() {
    let kit = Kit::new();
    let st = &kit.styles.heat_matrix;
    let long = "Grand Duchy of the Western Marches and Isles";
    let flagged = |name: &str, tag: &str| Head::named(name).art(Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag));
    let matrix = |second: &str| {
        let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
        for t in (0..10).map(|i| format!("C{i}")) {
            b.column(&t, flagged("Vessin", &t));
        }
        b.row("VES", flagged("Vessin", "VES")).cell("C0", Entry::value(known(12)));
        b.row("GDW", flagged(second, "GDW")).cell("C1", Entry::value(known(3)));
        b.build().unwrap()
    };
    let (short, with_long) = (matrix("Korrland"), matrix(long));
    let (mut named, mut bare) = (0, 0);
    for m in [&short, &with_long] {
        for w in [1400.0, 900.0, 600.0, 420.0, 330.0] {
            let d = draw::<HeatMatrix>(&kit, m, None, &MatrixState::default(), body(w, 220.0));
            let said = |k: &str| d.layout.placed(&RowKey::from(k)).and_then(|r| r.name.as_ref()).map(|(_, t, _)| glyphs(t)).unwrap_or_default();
            let (ves, gdw) = (said("VES"), said("GDW"));
            if d.layout.geo.names.named() {
                assert!(ves == "Vessin" && [long, "Korrland"].iter().any(|n| widget_core::testing::beside_flag(&gdw, n)), "at {w} px named row heads are whole or cut after a word: {ves:?} {gdw:?}");
                named += 1;
            } else {
                assert!(ves.is_empty() && gdw.is_empty(), "at {w} px the flags stand alone together");
                assert!(d.layout.geo.gutter <= st.flag_w + st.head_gap + 0.5, "at {w} px a gutter of flags alone leaves no empty room before the cells: {}", d.layout.geo.gutter);
                let row_flag = d.layout.placed(&RowKey::from("VES")).and_then(|r| r.art.as_ref()).map(|(r, _)| r.x1).unwrap();
                let column_flag = d.layout.columns.iter().find_map(|c| c.art.as_ref()).map(|(r, _)| r.y1).unwrap();
                assert!(((d.layout.geo.grid.x0 - row_flag) - (d.layout.geo.grid.y0 - column_flag)).abs() < 1.0, "at {w} px the row flags and the column flags keep the same gap to the grid: {} and {}", d.layout.geo.grid.x0 - row_flag, d.layout.geo.grid.y0 - column_flag);
                bare += 1;
            }
        }
    }
    assert!(named > 0, "names that fit are shown: {named} named, {bare} alone");
    let unnamed = HeatMatrix::layout(&short, None, &MatrixState::default(), body(1400.0, 220.0), &kit.cx().naming(false));
    assert!(!unnamed.geo.names.named() && unnamed.geo.gutter <= st.flag_w + st.head_gap + 0.5, "with country names off the gutter holds the flags alone");
}

#[test]
fn a_flag_that_stands_alone_names_its_country_when_its_picture_fails() {
    let kit = Kit::new();
    let failed = Art::missing("GER", widget_core::flag::NOT_RECORDED);
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer));
    b.column("GER", Head::named("German Reich").art(failed.clone()));
    b.column("FRA", head("France", 1));
    b.row("GER", Head::named("German Reich").art(failed)).cell("FRA", Entry::value(known(12)));
    let m = b.build().unwrap();
    let d = draw::<HeatMatrix>(&kit, &m, None, &MatrixState::default(), body(600.0, 200.0));
    let column_tag = Key::of(("heat-matrix", "col", "GER")).child("art").child("tag");
    assert!(d.scene.painted_bounds(column_tag).is_some(), "a column head is its flag alone, so a failed flag carries the country's tag");
    let row_tag = Key::of(("heat-matrix", "GER", "art")).child("tag");
    assert!(d.scene.painted_bounds(row_tag).is_none(), "a row head names its country beside the flag, so its placeholder stays a plain hatch");
    let mut unnamed = panel_of(m, (600.0, 300.0), &kit.cx());
    unnamed.set_names(false);
    unnamed.rebuild(&kit.cx(), Fades::NONE);
    assert!(unnamed.scene().painted_bounds(row_tag).is_some(), "a row whose flag stands alone needs its tag too");
}

#[test]
fn a_cells_card_flags_both_countries_of_the_reverse_direction() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = MatrixBuilder::new(1, Scale::sequential(Format::Integer).unit("Casualties"));
    let keys = ["GER#1", "SOV#3"];
    for (i, k) in keys.iter().enumerate() {
        b.column(k, head(k, i).short(&k[..3]));
    }
    for (i, k) in keys.iter().enumerate() {
        let to = keys[1 - i];
        let _ = b.row(k, head(k, i).short(&k[..3])).cell(to, Entry::value(known(10))).fact_value(to, &format!("{to} \u{2192} {k}"), known(7), Format::Integer);
    }
    let model = b.build().unwrap();
    let p = panel_of(model.clone(), (900.0, 420.0), &cx);
    let tip = crate::matrix::family::tooltip(&model, p.layout().unwrap(), &MatrixTarget::Cell(RowKey::from("GER#1"), "SOV#3".into())).unwrap();
    let back = tip.rows.iter().find(|r| r.label == "SOV#3 \u{2192} GER#1").expect("the card says the reverse direction");
    let short = |a: &Option<widget_core::Art>| a.as_ref().map(|a| a.short.to_string());
    assert_eq!((short(&back.art), short(&back.pair_art)), (Some("SOV".to_owned()), Some("GER".to_owned())), "the reverse direction names its countries with their flags, as the title does");
}
