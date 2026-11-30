use std::sync::Arc;

use proptest::prelude::*;
use scene_marks::motion::nice_ceiling;
use scene_marks::{Corners, Fades, Point, Rect, Role, Scene};
use scene_style::{ColourRole, FamilyStyles, Mode, Scale, Theme, Tokens};
use widget_core::model::{Codec, Model, Paint, RowKey};
use widget_core::testing::MonoMeasure;
use widget_core::tooltip::TipValue;
use widget_core::value::{Bound, Direction, Reason};
use widget_core::{Art, Clock, Ctx, Family, Fixed, Format, NumberFormat, Out, Picture, Pose, Target, TextValue, Value};

use crate::layout::formatted;
use crate::{AxisChoice, BarTarget, Bars, BarsBuilder, BarsLayout, BarsModel, BarsState, BuildError, Form, Mark, PartSpec, Readout, Side, Who};

struct Kit {
    tokens: Tokens,
    styles: FamilyStyles,
    text: MonoMeasure,
}

impl Kit {
    fn new() -> Self {
        let theme = Theme::built_in(Mode::Dark);
        Kit { tokens: Tokens::resolve(theme, Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
    }

    fn cx(&self) -> Ctx<'_> {
        Ctx::new(&self.tokens, &self.styles, &self.text, 0)
    }
}

fn canvas(kit: &Kit, w: f32, h: f32) -> Rect {
    let pad = kit.styles.bars.pad_x;
    Rect::new(pad, 0.0, w - pad, h)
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

struct Drawn {
    layout: BarsLayout,
    scene: Scene,
    picture: Picture<BarTarget>,
    first_patch: scene_marks::Patch,
}

fn draw(kit: &Kit, model: &BarsModel, next: Option<&BarsModel>, state: &BarsState, body: Rect) -> Drawn {
    let cx = kit.cx();
    let layout = Bars::layout(model, next, state, body, &cx);
    let mut out = Out::new();
    Bars::marks(model, &layout, state, &cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    Pose::new().apply(&picture, &Clock::still(0.0), &kit.tokens, &mut scene);
    let first_patch = scene.patch();
    Drawn { layout, scene, picture, first_patch }
}

fn texts(l: &BarsLayout, key: &str) -> Vec<String> {
    let p = l.placed(&RowKey::from(key)).expect("row placed");
    p.marks.iter().filter_map(|m| if let Mark::Text { text, .. } = m { Some(glyph_string(text)) } else { None }).collect()
}

fn glyph_string(t: &scene_marks::ShapedText) -> String {
    t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()
}

fn race_model() -> BarsModel {
    let mut b = BarsBuilder::race(100, "Factories", Format::Integer);
    b.unit("Factories").axis(AxisChoice::On).scale_max(Fixed::integer(293));
    b.row("GER", who("German Reich", 0).art(Art::new("flag:GER", "GER")), known(293));
    b.row("USA", who("United States of America Long Name", 1), Value::partial(Fixed::integer(292), reason("1 state unread"), Bound::Partial));
    b.row("LUX", who("Luxembourg", 2), Value::Zero);
    b.row("TIB", who("Tibet", 3), Value::NotRecorded(reason("Country unread")));
    b.build().unwrap()
}

#[test]
fn race_rows_print_their_recorded_figures_and_missing_reads_as_missing() {
    let kit = Kit::new();
    let m = race_model();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 540.0, 260.0));
    assert_eq!(d.layout.visible.len(), 4);
    assert!(texts(&d.layout, "GER").contains(&"293".to_owned()));
    assert!(texts(&d.layout, "LUX").contains(&"0".to_owned()));
    assert!(texts(&d.layout, "TIB").contains(&"Not recorded".to_owned()));
    assert!(!d.layout.visible.iter().flat_map(|p| texts(&d.layout, p.key.as_str())).any(|t| t == "1"), "no rank numbers unless ranked");
    let at = Point::new(100.0, d.layout.rows_top + 10.0);
    let hit = d.scene.hit(at).and_then(|k| d.picture.target(k));
    assert_eq!(hit, Some(Target::Body(BarTarget::Row(RowKey::from("GER")))));
    let tip = crate::tooltip(&m, &d.layout, &BarTarget::Row(RowKey::from("TIB"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.value == TipValue::NotRecorded("Country unread".into())));
    assert_eq!(d.picture.wants.art, vec![Arc::<str>::from("flag:GER")], "missing art asks for itself and draws the named placeholder");
}

#[test]
fn a_need_draws_a_target_tick_and_the_shortfall_in_the_negative_ink() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(5, "Fuel", Format::Integer);
    b.scale_max(Fixed::integer(191)).axis(AxisChoice::Off);
    b.row("navy", who("Navy", 4), known(31)).target(known(42)).readout(Readout { primary: "31 / 42 a day".into(), note: None, shortfall: Some("\u{2212}11".into()) });
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 560.0, 140.0));
    let p = &d.layout.visible[0];
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Tick { .. })), "the need is a tick");
    let neg = kit.cx().ink(ColourRole::TextNegative);
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Text { text, ink, .. } if glyph_string(text) == "\u{2212}11" && *ink == neg)));
}

#[test]
fn a_butterfly_prints_both_headers_and_zero_and_rounds_only_the_outer_ends() {
    let kit = Kit::new();
    let one = Format::Decimal1;
    let mut b = BarsBuilder::butterfly(5, "Industry received", "Industry sent", one);
    b.sides_row("ETH", who("Ethiopia", 5), Value::known(Fixed::new(67815, 1).unwrap()), Value::Zero);
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 600.0, 180.0));
    let t = texts(&d.layout, "ETH");
    assert!(t.contains(&"0".to_owned()), "zero prints as 0");
    let left = d.layout.visible[0].marks.iter().find_map(|m| if let Mark::Bar { axis: 0, corners, .. } = m { Some(*corners) } else { None });
    assert_eq!(left, Some(Corners::ROUND_LEFT));
    assert!(d.layout.caption.is_some());
}

#[test]
fn both_sides_of_a_two_sided_tooltip_keep_exact_partial_values_and_reasons() {
    let kit = Kit::new();
    let mut b = BarsBuilder::butterfly(7, "Left", "Right", Format::Decimal1);
    let l = Value::partial(Fixed::new(172_468, 4).unwrap(), reason("Left coverage missing"), Bound::Partial);
    let r = Value::partial(Fixed::new(318_642, 4).unwrap(), reason("Right coverage missing"), Bound::Partial);
    b.sides_row("A01", who("A01", 0), l.clone(), r);
    let m = b.build().unwrap();
    assert_eq!(formatted(&l, &Format::Decimal1).drawn, "17.2");
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 600.0, 180.0));
    let tip = crate::tooltip(&m, &d.layout, &BarTarget::Side(RowKey::from("A01"), Side::Left)).unwrap();
    let got: Vec<TipValue> = tip.rows.iter().map(|r| r.value.clone()).collect();
    assert_eq!(
        got,
        vec![
            TipValue::Partial { exact: "17.2468".into(), reason: "Left coverage missing".into() },
            TipValue::Partial { exact: "31.8642".into(), reason: "Right coverage missing".into() },
        ]
    );
}

fn share_model(parts_b: Value) -> BarsModel {
    let parts = [PartSpec::new("axis", "Axis", Paint::Series(0)), PartSpec::new("comintern", "Comintern", Paint::Series(5))];
    let mut b = BarsBuilder::shares(9, "Air wings", Format::Integer, &parts);
    b.share_row("reg:poland", who("Ostmark Gulf", 1), known(100), [(Arc::from("axis"), known(59)), (Arc::from("comintern"), parts_b)]).readout(Readout { primary: "90 air wings".into(), ..Readout::default() });
    b.share_row("reg:atlantic", who("Kesprais Ridge", 2), Value::NotRecorded(reason("Air region unread")), []);
    b.build().unwrap()
}

#[test]
fn share_rows_label_parts_with_their_share_and_drop_the_count_column_when_small() {
    let kit = Kit::new();
    let m = share_model(known(41));
    let wide = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 680.0, 220.0));
    assert!(wide.layout.geo.show_readout);
    assert!(texts(&wide.layout, "reg:poland").contains(&"Axis 59%".to_owned()));
    assert!(texts(&wide.layout, "reg:poland").contains(&"90 air wings".to_owned()));
    assert!(texts(&wide.layout, "reg:atlantic").contains(&"Not recorded".to_owned()));
    let narrow = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 320.0, 220.0));
    assert!(!narrow.layout.geo.show_readout, "the count column drops to the tooltip at minimum size");
    assert_eq!(wide.layout.legend.as_ref().map(|(_, e)| e.len()), Some(2));
}

#[test]
fn a_known_share_beside_an_unrecorded_part_fills_its_share_and_hatches_the_rest() {
    let kit = Kit::new();
    let parts = [PartSpec::new("a", "A", Paint::Series(0)), PartSpec::new("b", "B", Paint::Series(1))];
    let mut b = BarsBuilder::shares(9, "Total", Format::Integer, &parts);
    b.share_row("r", who("Region", 1), known(100), [(Arc::from("a"), known(40)), (Arc::from("b"), Value::NotRecorded(reason("unread")))]);
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 600.0, 200.0));
    let p = &d.layout.visible[0];
    let bars: Vec<Rect> = p.marks.iter().filter_map(|m| if let Mark::Bar { rect, .. } = m { Some(rect.to) } else { None }).collect();
    assert_eq!(bars.len(), 1);
    assert!((bars[0].x0 - 0.0).abs() < 1e-6 && (bars[0].x1 - 0.4).abs() < 0.01, "{:?}", bars[0]);
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Hatch { axis: Some(0), rect } if (rect.x0 - 0.4).abs() < 0.01 && rect.x1 == 1.0)));
}

#[test]
fn net_bars_show_the_in_out_pair_when_wide_and_take_the_negative_fill_below_zero() {
    let kit = Kit::new();
    let signed = Format::Number(NumberFormat::new(0).signed());
    let mut b = BarsBuilder::net(9, "Net", signed, ("In", "Out"), Format::Integer);
    b.scale_max(Fixed::integer(13));
    b.row("oil", who("Oil", 7), known(-13)).in_out(known(11), known(24)).caption("Short a day");
    b.row("coal", who("Coal", 8), known(4)).in_out(known(20), known(16)).caption("Surplus a day");
    b.row("tungsten", who("Tungsten", 9), Value::NotApplicable(reason("Mod has no tungsten")));
    let m = b.build().unwrap();
    let wide = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 640.0, 240.0));
    assert!(wide.layout.geo.show_pair);
    let oil = texts(&wide.layout, "oil");
    for s in ["Short a day", "In", "Out", "\u{2212}13"] {
        assert!(oil.contains(&s.to_owned()), "{s} in {oil:?}");
    }
    let neg = kit.cx().ink(ColourRole::Negative);
    assert!(wide.layout.visible[0].marks.iter().any(|m| matches!(m, Mark::Bar { colour, .. } if *colour == neg)));
    let narrow = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 320.0, 220.0));
    assert!(!narrow.layout.geo.show_pair, "the in/out pair moves to the tooltip at minimum size");
}

#[test]
fn stacked_parts_carry_inline_labels() {
    let kit = Kit::new();
    let parts = [PartSpec::new("full", "Supplied", Paint::Series(1)), PartSpec::new("low", "Low", Paint::Series(9))];
    let mut b = BarsBuilder::stacked(9, "Divisions", Format::Integer, &parts);
    b.share_row("supply", who("Supply", 0), known(100), [(Arc::from("full"), known(72)), (Arc::from("low"), known(20))]);
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 480.0, 120.0));
    assert!(texts(&d.layout, "supply").iter().any(|t| t.contains("Supplied 72%")));
}

#[test]
fn an_ordered_axis_ends_on_the_next_round_tick() {
    assert_eq!(nice_ceiling(293.0, 4, true), 300.0);
    assert_eq!(nice_ceiling(300.0, 4, true), 300.0);
    assert_eq!(nice_ceiling(1061.0, 4, true), 1500.0);
    assert_eq!(nice_ceiling(0.0, 4, true), 0.0);
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Factories", Format::Integer);
    b.row("GER", who("German Reich", 0), known(293));
    let d = draw(&kit, &b.build().unwrap(), None, &BarsState::default(), canvas(&kit, 600.0, 300.0));
    assert_eq!(d.layout.axes[0].target, 300.0);
}

#[test]
fn an_all_zero_whole_race_axis_has_whole_ticks_zero_and_one() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Score", Format::Number(NumberFormat::new(0)));
    b.row("GER", who("German Reich", 0), Value::Zero);
    b.row("FRA", who("France", 1), Value::Zero);
    let d = draw(&kit, &b.build().unwrap(), None, &BarsState::default(), canvas(&kit, 600.0, 300.0));
    let labels: Vec<String> = d.layout.ticks.as_ref().unwrap().ticks.iter().map(|(_, t)| glyph_string(t)).collect();
    assert_eq!(labels, vec!["0", "1"]);
}

#[test]
fn row_names_carry_their_value_state_into_print_and_speech() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Factories", Format::Integer);
    b.row("X", Who::new(TextValue::NotRecorded(reason("Name table absent")), Paint::Series(0)), known(5));
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 500.0, 200.0));
    let p = &d.layout.visible[0];
    assert!(texts(&d.layout, "X").contains(&"Name not recorded".to_owned()));
    assert_eq!(p.spoken.name, "Name not recorded: Name table absent");
    let missing = kit.cx().ink(ColourRole::Missing);
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Bar { colour, .. } if *colour == missing)), "an unnamed row's bar is grey, not a guessed colour");
}

#[test]
fn the_builder_refuses_duplicate_keys_wrong_forms_and_undeclared_parts() {
    let mut b = BarsBuilder::race(1, "V", Format::Integer);
    b.row("A", who("A", 0), known(1));
    b.row("A", who("A again", 1), known(2));
    assert_eq!(b.build().unwrap_err(), BuildError::DuplicateKey(RowKey::from("A")));
    let mut b = BarsBuilder::race(1, "V", Format::Integer);
    b.sides_row("A", who("A", 0), known(1), known(2));
    assert!(matches!(b.build(), Err(BuildError::WrongForm { form: Form::Race, .. })));
    let mut b = BarsBuilder::shares(1, "V", Format::Integer, &[]);
    b.share_row("A", who("A", 0), known(10), [(Arc::from("ghost"), known(1))]);
    assert_eq!(b.build().unwrap_err(), BuildError::UnknownPart(Arc::from("ghost")));
}

fn big_race(n: usize) -> BarsModel {
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    for i in 0..n {
        b.row(&format!("C{i:04}"), who(&format!("Country {i}"), (i % 20) as u8), known((n - i) as i64 * 3));
    }
    b.sorted(Direction::Descending).ranked();
    b.build().unwrap()
}

#[test]
fn fifteen_hundred_countries_place_and_speak_only_the_visible_window() {
    let kit = Kit::new();
    let m = big_race(1500);
    let mut state = BarsState::default();
    state.list.scroll = 10_000.0;
    let d = draw(&kit, &m, None, &state, canvas(&kit, 600.0, 400.0));
    assert!(d.layout.visible.len() < 40);
    assert_eq!(d.layout.shown, 1500);
    let items = d.scene.semantics().into_iter().filter(|n| n.role == Role::ListItem).count();
    assert_eq!(items, d.layout.visible.len());
    let first = d.layout.visible[0].index;
    assert!(first > 0);
}

#[test]
fn at_the_deepest_scroll_the_last_row_sits_inside_the_viewport_above_the_axis() {
    let kit = Kit::new();
    let m = big_race(60);
    let mut state = BarsState::default();
    state.list.scroll = f32::MAX;
    let d = draw(&kit, &m, None, &state, canvas(&kit, 600.0, 300.0));
    let last = d.layout.visible.last().unwrap();
    assert_eq!(last.index, 59);
    assert!(last.top + last.height - d.layout.scroll <= d.layout.viewport + 1e-3);
}

#[test]
fn a_model_delta_round_trips_through_bytes_and_rebuilds_the_next_model() {
    let a = big_race(40);
    let mut b = BarsBuilder::race(2, "Divisions", Format::Integer);
    for i in 0..40usize {
        let v = if i == 7 { 999 } else { (40 - i) as i64 * 3 };
        b.row(&format!("C{i:04}"), who(&format!("Country {i}"), (i % 20) as u8), known(v));
    }
    b.sorted(Direction::Descending).ranked();
    let b = b.build().unwrap();
    let d = a.diff(&b);
    let bytes = d.to_bytes();
    let mut c = a.clone();
    c.apply(&crate::BarsDelta::from_bytes(&bytes).unwrap()).unwrap();
    assert_eq!(c, b);
    assert!(bytes.len() < 200, "a one-value change with a rank move is {} bytes", bytes.len());
    assert!(a.diff(&a).to_bytes().len() <= 8);
    assert_eq!(BarsModel::from_bytes(&a.to_bytes()).unwrap(), a);
}

fn layout_of(kit: &Kit, m: &BarsModel, next: Option<&BarsModel>, w: f32, h: f32) -> BarsLayout {
    Bars::layout(m, next, &BarsState::default(), canvas(kit, w, h), &kit.cx())
}

fn bar_rects(p: &crate::Placed) -> Vec<scene_marks::Tween<Rect>> {
    p.marks.iter().filter_map(|m| if let Mark::Bar { rect, .. } = m { Some(*rect) } else { None }).collect()
}

#[test]
fn a_model_whose_columns_do_not_fit_its_form_is_refused_and_a_missing_cell_is_not_drawn_as_zero() {
    let mut m = share_model(known(41));
    m.spec.0.form = Form::Race;
    assert!(BarsModel::from_bytes(&m.to_bytes()).is_err(), "a shares table retagged as a race is refused");
    let kit = Kit::new();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let p = l.placed(&RowKey::from("reg:poland")).expect("row placed");
    assert_ne!(p.spoken.printed, "0");
    assert_ne!(p.spoken.spoken, "0");
    assert!(!texts(&l, "reg:poland").contains(&"0".to_owned()), "{:?}", texts(&l, "reg:poland"));
}

#[test]
fn a_segmented_race_sizes_each_part_against_the_recorded_total_and_hatches_the_unaccounted_rest() {
    let kit = Kit::new();
    let parts = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Beta", Paint::Series(1))];
    let mut b = BarsBuilder::race_with_parts(1, "Total", Format::Integer, &parts);
    b.scale_max(Fixed::integer(100));
    b.row("r", who("Region", 1), known(100)).parts([(Arc::from("a"), known(40)), (Arc::from("b"), Value::NotRecorded(reason("unread")))]);
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let p = &l.visible[0];
    let bars = bar_rects(p);
    assert_eq!(bars.len(), 1);
    assert!((bars[0].to.x1 - 40.0).abs() < 0.5, "{:?}", bars[0]);
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Hatch { axis: Some(0), rect } if (rect.x0 - 40.0).abs() < 0.5 && (rect.x1 - 100.0).abs() < 0.5)), "{:?}", p.marks);
}

#[test]
fn tooltips_call_only_exact_figures_exact() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Divisions", Format::Decimal1);
    b.row("r", who("Region", 1), Value::partial(Fixed::new(29237, 2).unwrap(), reason("1 state unread"), Bound::Partial));
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("r"))).expect("tooltip");
    assert!(tip.rows.iter().all(|r| r.label != widget_core::tooltip::EXACT_VALUE), "a partial figure gets no exact row: {:?}", tip.rows);
    let parts = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Beta", Paint::Series(1))];
    let mut b = BarsBuilder::shares(1, "Total", Format::Integer, &parts);
    b.share_row("r", who("Region", 1), Value::partial(Fixed::integer(100), reason("2 days unread"), Bound::AtLeast), [(Arc::from("a"), known(40)), (Arc::from("b"), known(60))]);
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("r"))).expect("tooltip");
    let alpha = tip.rows.iter().find(|r| r.label == "Alpha").expect("part row");
    assert!(!matches!(alpha.value, TipValue::Exact(_)), "a share of a partial whole is not exact: {:?}", alpha.value);
}

#[test]
fn a_share_row_speaks_each_share_with_its_qualification_and_names_missing_parts() {
    let kit = Kit::new();
    let parts = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Beta", Paint::Series(1))];
    let mut b = BarsBuilder::shares(1, "Total", Format::Integer, &parts);
    b.share_row("r", who("Region", 1), Value::partial(Fixed::integer(100), reason("2 days unread"), Bound::AtLeast), [(Arc::from("a"), known(40)), (Arc::from("b"), Value::NotRecorded(reason("unread")))]);
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let p = &l.visible[0];
    assert!(p.spoken.spoken.contains("Beta"), "{}", p.spoken.spoken);
    assert_ne!(p.spoken.spoken, p.spoken.printed, "the share of a partial whole is spoken with its qualification");
}

#[test]
fn an_unformattable_value_is_unavailable_with_a_reason_not_a_bare_figure() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Share", Format::Share);
    b.row("r", who("Region", 1), Value::partial(Fixed::new(12, 1).unwrap(), reason("1 state unread"), Bound::Partial));
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let p = &l.visible[0];
    assert_ne!(p.spoken.printed, "1.2");
    assert!(!texts(&l, "r").contains(&"1.2".to_owned()), "{:?}", texts(&l, "r"));
    assert!(p.spoken.spoken.contains("share"), "{}", p.spoken.spoken);
}

#[test]
fn tween_ends_come_from_each_readings_own_amounts_resolved_by_key() {
    let kit = Kit::new();
    let parts = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Beta", Paint::Series(1))];
    let race = |a: i64, b: i64| {
        let mut x = BarsBuilder::race_with_parts(1, "Total", Format::Integer, &parts);
        x.scale_max(Fixed::integer(100));
        x.row("r", who("Region", 1), known(a + b)).parts([(Arc::from("a"), known(a)), (Arc::from("b"), known(b))]);
        x.build().unwrap()
    };
    let (now, next) = (race(50, 50), race(80, 20));
    let l = layout_of(&kit, &now, Some(&next), 600.0, 200.0);
    let first = bar_rects(&l.visible[0])[0];
    assert!(first.from.x1 < 55.0 && first.to.x1 > 70.0, "{first:?}");
    let reversed = [PartSpec::new("b", "Beta", Paint::Series(1)), PartSpec::new("a", "Alpha", Paint::Series(0))];
    let shares = |spec: &[PartSpec], a: i64, b: i64| {
        let mut x = BarsBuilder::shares(1, "Total", Format::Integer, spec);
        x.share_row("r", who("Region", 1), known(100), [(Arc::from("a"), known(a)), (Arc::from("b"), known(b))]);
        x.build().unwrap()
    };
    let (now, next) = (shares(&parts, 30, 70), shares(&reversed, 60, 40));
    let l = layout_of(&kit, &now, Some(&next), 600.0, 200.0);
    let first = bar_rects(&l.visible[0])[0];
    assert!(first.from.x1 < 0.35 && first.to.x1 > 0.5, "{first:?}");
}

#[test]
fn an_all_zero_butterfly_has_a_finite_axis() {
    let kit = Kit::new();
    let mut b = BarsBuilder::butterfly(1, "Left", "Right", Format::Integer);
    b.sides_row("r", who("Region", 1), Value::Zero, Value::Zero);
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    assert!(l.axes.iter().all(|a| a.scale().is_finite()), "{:?}", l.axes);
    assert!(l.visible[0].labels.iter().all(|r| r.x0.is_finite() && r.x1.is_finite()), "{:?}", l.visible[0].labels);
}

#[test]
fn a_readout_is_spoken_and_rows_without_one_keep_their_figure() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(5, "Fuel", Format::Integer);
    b.scale_max(Fixed::integer(191)).axis(AxisChoice::Off);
    b.row("navy", who("Navy", 4), known(31)).target(known(42)).readout(Readout { primary: "31 / 42 a day".into(), note: None, shortfall: Some("\u{2212}11".into()) });
    b.row("army", who("Army", 5), known(57));
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 560.0, 140.0);
    let navy = l.placed(&RowKey::from("navy")).expect("navy");
    assert!(navy.spoken.spoken.contains("31 / 42 a day") && navy.spoken.spoken.contains("\u{2212}11"), "{}", navy.spoken.spoken);
    assert!(navy.spoken.printed.contains("31 / 42 a day"), "{}", navy.spoken.printed);
    assert!(texts(&l, "army").contains(&"57".to_owned()), "{:?}", texts(&l, "army"));
}

#[test]
fn sorting_keeps_rows_under_their_section_and_ranks_only_when_asked() {
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.row("a", who("A", 1), known(10));
    b.section("s", "Group");
    b.row("b", who("B", 2), known(50));
    b.row("c", who("C", 3), known(70));
    b.sorted(Direction::Descending);
    let m = b.build().unwrap();
    let keys: Vec<&str> = m.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["a", "s", "c", "b"]);
    let rank = m.rows.column(crate::col::RANK).unwrap();
    assert!(m.rows.rows().iter().all(|r| r.cells[rank] == widget_core::model::Cell::Empty), "ranks are not filled unless asked");
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.row("a", who("A", 1), known(10));
    b.row("b", who("B", 2), known(50));
    b.sorted(Direction::Descending).ranked();
    let m = b.build().unwrap();
    assert_eq!(m.rows.cell(0, rank).int(), Some(1));
}

fn arb_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        4 => (0i64..5_000_000).prop_map(known),
        1 => Just(Value::Zero),
        1 => Just(Value::NotRecorded(Reason::new("Not recorded here").unwrap())),
        1 => Just(Value::NotApplicable(Reason::new("No navy").unwrap())),
        1 => (0i64..1000).prop_map(|v| Value::partial(Fixed::integer(i128::from(v)), Reason::new("2 days unread").unwrap(), Bound::AtLeast)),
        1 => (-5000i64..5000).prop_map(known),
    ]
}

#[derive(Clone, Debug)]
struct ModelSpec {
    form: usize,
    rows: Vec<(usize, Value, Value, String)>,
    ranked: bool,
    sorted: bool,
}

fn arb_spec() -> impl Strategy<Value = ModelSpec> {
    (0usize..5, prop::collection::vec((arb_value(), arb_value(), "[A-Za-zÀ-ÿ ]{0,24}"), 0..40), any::<bool>(), any::<bool>()).prop_map(|(form, rows, ranked, sorted)| {
        let rows = rows.into_iter().enumerate().map(|(i, (v, w, name))| (i, v, w, name)).collect();
        ModelSpec { form, rows, ranked, sorted }
    })
}

fn arb_model() -> impl Strategy<Value = BarsModel> {
    arb_spec().prop_map(|s| model_of(&s))
}

fn model_of(spec: &ModelSpec) -> BarsModel {
    let ModelSpec { form, ranked, sorted, .. } = *spec;
    {
        let rows = spec.rows.iter().cloned();
        let parts = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Beta", Paint::Series(1))];
        let mut b = match form {
            0 => BarsBuilder::race(3, "Value", Format::Integer),
            1 => BarsBuilder::shares(3, "Total", Format::Integer, &parts),
            2 => BarsBuilder::net(3, "Net", Format::Number(NumberFormat::new(0).signed()), ("In", "Out"), Format::Integer),
            3 => BarsBuilder::butterfly(3, "Left", "Right", Format::Integer),
            _ => BarsBuilder::opponents(3, "Value", Format::Integer),
        };
        for (i, v, w, name) in rows {
            let key = format!("R{i}");
            let person = Who::named(&name, Paint::Series((i % 20) as u8)).art(Art::new(format!("flag:{i}"), "XX"));
            match form {
                0 | 2 => {
                    b.row(&key, person, v);
                }
                1 => {
                    let total = match (v.measured(), w.measured()) {
                        (Some(x), Some(y)) if !x.is_negative() && !y.is_negative() => Value::known(x.checked_add(y).unwrap()),
                        _ => Value::NotRecorded(Reason::new("whole unread").unwrap()),
                    };
                    let clean = |v: Value| if v.measured().is_some_and(Fixed::is_negative) { Value::Zero } else { v };
                    b.share_row(&key, person, total, [(Arc::from("a"), clean(v)), (Arc::from("b"), clean(w))]);
                }
                3 => {
                    b.sides_row(&key, person, v, w);
                }
                _ => {
                    b.pair_row(&key, Some((person, v)), Some((&format!("O{i}"), Who::named("Other", Paint::Series(3)), w)));
                }
            }
            if i % 9 == 4 {
                b.section(&format!("S{i}"), "Group");
            }
        }
        if ranked {
            b.ranked();
        }
        if sorted {
            b.sorted(Direction::Descending);
        }
        b.build().unwrap()
    }
}

#[derive(Clone, Debug)]
enum Edit {
    Value(usize, Value),
    Other(usize, Value),
    Name(usize, String),
    Swap(usize),
    Remove(usize),
    Insert(usize, Value),
    Nothing,
}

fn arb_edits() -> impl Strategy<Value = Vec<Edit>> {
    let edit = prop_oneof![
        4 => (any::<usize>(), arb_value()).prop_map(|(i, v)| Edit::Value(i, v)),
        1 => (any::<usize>(), arb_value()).prop_map(|(i, v)| Edit::Other(i, v)),
        1 => (any::<usize>(), "[A-Za-z ]{0,30}").prop_map(|(i, n)| Edit::Name(i, n)),
        1 => any::<usize>().prop_map(Edit::Swap),
        1 => any::<usize>().prop_map(Edit::Remove),
        1 => (any::<usize>(), arb_value()).prop_map(|(i, v)| Edit::Insert(i, v)),
        2 => Just(Edit::Nothing),
    ];
    prop::collection::vec(edit, 1..10)
}

fn edited(spec: &ModelSpec, edit: &Edit, fresh: usize) -> ModelSpec {
    let mut s = spec.clone();
    let n = s.rows.len();
    match edit.clone() {
        Edit::Value(i, v) if n > 0 => s.rows[i % n].1 = v,
        Edit::Other(i, v) if n > 0 => s.rows[i % n].2 = v,
        Edit::Name(i, name) if n > 0 => s.rows[i % n].3 = name,
        Edit::Swap(i) if n > 1 => s.rows.swap(i % (n - 1), i % (n - 1) + 1),
        Edit::Remove(i) if n > 0 => {
            s.rows.remove(i % n);
        }
        Edit::Insert(i, v) => s.rows.insert(i % (n + 1), (fresh, v.clone(), v, format!("Fresh {fresh}"))),
        _ => {}
    }
    s
}

fn panel(kit: &Kit, size: (f32, f32)) -> widget_core::Panel<Bars> {
    let subject = widget_core::body::Subject { subject: "armies".into(), things: "divisions".into(), loading_label: None, pinned: false };
    let frame = widget_core::FrameContent { title: "Army size".into(), ..widget_core::FrameContent::default() };
    let mut p = widget_core::Panel::new(frame, subject, size);
    p.set_body(widget_core::Body::Picture);
    let _ = kit;
    p
}

fn words(list: Vec<(scene_marks::record::Record, scene_marks::record::SlotRecord)>, keep_slot: bool) -> Vec<u32> {
    let mut out = Vec::new();
    for (r, s) in list {
        out.extend(r.a.iter().chain(&r.f).chain(&r.b).map(|v| v.to_bits()));
        out.extend([r.color, r.color2, u32::from(r.kind), u32::from(r.flags), u32::from(if keep_slot { r.slot } else { 0 }), u32::from(r.clip), u32::from(r.widget)]);
        out.extend(s.translate.iter().chain(&s.scale).chain(&s.pad).map(|v| v.to_bits()));
        out.push(s.opacity.to_bits());
    }
    out
}

fn placed(visible: &[crate::Placed]) -> Vec<String> {
    visible.iter().map(|p| format!("{:?} {:?}", (p.index, &p.key, p.top, p.height, &p.marks, &p.labels), (&p.hits, &p.spoken, p.section, p.axes, p.head, p.name_missing, p.ids))).collect()
}

fn scene_bytes(scene: &Scene) -> Vec<u32> {
    words(scene.draw_list(), false)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(160))]

    #[test]
    fn kept_rows_and_groups_draw_the_same_scene_as_a_full_rebuild(spec in arb_spec(), edits in arb_edits(), with_next in any::<bool>(), w in 200.0f32..900.0, h in 90.0f32..700.0) {
        let kit = Kit::new();
        let cx = kit.cx();
        let size = (w, h);
        let mut specs = vec![spec];
        for (k, e) in edits.iter().enumerate() {
            let next = edited(specs.last().expect("a spec"), e, 1000 + k);
            specs.push(next);
        }
        let mut kept = panel(&kit, size);
        let mut shown = scene_marks::Presented::default();
        for k in 0..specs.len() {
            let model = model_of(&specs[k]);
            let next = if with_next { specs.get(k + 1).map(model_of) } else { None };
            kept.set_model(model.clone(), next.clone());
            kept.rebuild(&cx, Fades::NONE);
            shown.apply(&kept.patch());
            if k > 0 && !with_next && matches!(edits[k - 1], Edit::Nothing) {
                let r = kept.scene().last_reconcile();
                prop_assert_eq!(r.groups_kept, r.groups, "an unchanged step keeps every group");
                prop_assert_eq!(r.records_built, 0);
            }
            let mut full = panel(&kit, size);
            full.set_model(model, next);
            full.rebuild(&cx, Fades::NONE);
            let _ = full.patch();
            prop_assert_eq!(scene_bytes(kept.scene()), scene_bytes(full.scene()), "step {}", k);
            prop_assert_eq!(kept.semantics(), full.semantics(), "step {}", k);
            prop_assert_eq!(placed(&kept.layout().expect("kept layout").visible), placed(&full.layout().expect("full layout").visible), "step {}", k);
            prop_assert_eq!(words(shown.draw_list(), true), words(kept.scene().draw_list(), true), "step {}", k);
            for fy in 0..8 {
                for fx in 0..6 {
                    let at = Point::new(w * (fx as f32 + 0.5) / 6.0, h * (fy as f32 + 0.5) / 8.0);
                    prop_assert_eq!(kept.over(at), full.over(at), "step {} at {:?}", k, at);
                }
            }
        }
    }

    #[test]
    fn any_model_at_any_size_lays_out_and_draws_deterministically(m in arb_model(), w in 1.0f32..1600.0, h in 1.0f32..1200.0, scroll in 0.0f32..2000.0) {
        let kit = Kit::new();
        let mut state = BarsState::default();
        state.list.scroll = scroll;
        let body = Rect::new(0.0, 0.0, w, h);
        let a = draw(&kit, &m, None, &state, body);
        let b = draw(&kit, &m, None, &state, body);
        prop_assert_eq!(&a.first_patch, &b.first_patch);
    }

    #[test]
    fn value_labels_never_overlap(m in arb_model(), w in 120.0f32..1600.0, h in 60.0f32..1200.0) {
        let kit = Kit::new();
        let d = draw(&kit, &m, None, &BarsState::default(), Rect::new(0.0, 0.0, w, h));
        let labels: Vec<Rect> = d.layout.visible.iter().flat_map(|p| p.labels.iter().map(|r| r.translate(0.0, p.top))).collect();
        for (i, a) in labels.iter().enumerate() {
            for b in &labels[i + 1..] {
                prop_assert!(!a.intersects(b), "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn a_missing_value_never_draws_a_bar(m in arb_model(), w in 200.0f32..1600.0) {
        let kit = Kit::new();
        let d = draw(&kit, &m, None, &BarsState::default(), Rect::new(0.0, 0.0, w, 800.0));
        let cols = &d.layout.cols;
        for p in &d.layout.visible {
            let Some(v) = cols.value.and_then(|c| m.rows.cell(p.index, c).value()) else { continue };
            if v.measured().is_none() && matches!(m.spec.0.form, Form::Race | Form::Net) {
                prop_assert!(!p.marks.iter().any(|m| matches!(m, Mark::Bar { .. })), "row {:?} drew a bar for {:?}", p.key, v);
            }
        }
    }

    #[test]
    fn every_row_speaks_exactly_its_printed_figure(m in arb_model()) {
        let kit = Kit::new();
        let d = draw(&kit, &m, None, &BarsState::default(), Rect::new(0.0, 0.0, 700.0, 4000.0));
        let nodes = d.scene.semantics();
        for p in d.layout.visible.iter().filter(|p| !p.section) {
            let named: Vec<_> = nodes.iter().filter(|n| n.role == Role::ListItem && n.name == p.spoken.name && n.value.as_ref().is_some_and(|v| v.printed == p.spoken.printed)).collect();
            prop_assert!(!named.is_empty());
            if matches!(m.spec.0.form, Form::Race | Form::Net)
                && let Some(v) = d.layout.cols.value.and_then(|c| m.rows.cell(p.index, c).value())
            {
                let f = formatted(v, &Format::Integer);
                let f = if m.spec.0.form == Form::Net { formatted(v, &Format::Number(NumberFormat::new(0).signed())) } else { f };
                prop_assert_eq!(&p.spoken.spoken, &f.spoken);
                prop_assert_eq!(&p.spoken.printed, &f.drawn);
            }
        }
        let items = nodes.iter().filter(|n| n.role == Role::ListItem).count();
        prop_assert_eq!(items, d.layout.visible.iter().filter(|p| !p.section).count());
    }

    #[test]
    fn hit_testing_finds_the_row_under_the_point(m in arb_model(), fx in 0.05f32..0.95) {
        let kit = Kit::new();
        let w = 700.0;
        let d = draw(&kit, &m, None, &BarsState::default(), Rect::new(0.0, 0.0, w, 600.0));
        for p in d.layout.visible.iter().filter(|p| !p.section) {
            let y = d.layout.rows_top + p.top - d.layout.scroll + p.height * 0.5;
            if y >= d.layout.rows_top + d.layout.viewport {
                continue;
            }
            let got = d.scene.hit(Point::new(w * fx, y)).and_then(|k| d.picture.target(k));
            match got {
                Some(Target::Body(t)) => prop_assert_eq!(t.row(), &p.key),
                other => prop_assert!(false, "nothing hit at row {:?}: {:?}", p.key, other),
            }
        }
    }

    #[test]
    fn one_changed_value_patches_a_few_records(n in 2usize..30, at in 0usize..30, v in 1i64..600) {
        let kit = Kit::new();
        let at = at % n;
        let rows = |changed: Option<i64>| {
            let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
            for i in 0..n {
                let x = if i == at { changed.unwrap_or(500) } else { 500 + i as i64 };
                b.row(&format!("C{i:04}"), who(&format!("Country {i}"), (i % 20) as u8), known(x));
            }
            b.build().unwrap()
        };
        let (a, b) = (rows(None), rows(Some(v)));
        let cx = kit.cx();
        let state = BarsState::default();
        let body = Rect::new(0.0, 0.0, 600.0, 900.0);
        let mut scene = Scene::new();
        let mut step = |m: &BarsModel| {
            let layout = Bars::layout(m, None, &state, body, &cx);
            let mut out = Out::new();
            Bars::marks(m, &layout, &state, &cx, &mut out);
            scene.reconcile(out.finish().0, Fades::NONE);
            scene.patch().bytes()
        };
        let _ = step(&a);
        prop_assert_eq!(step(&a), 0, "an unchanged step patches nothing");
        let bytes = step(&b);
        prop_assert!(bytes <= 1024, "one changed value patched {} bytes", bytes);
    }
}

struct Sprites {
    published: std::cell::Cell<bool>,
}

impl widget_core::ArtAtlas for Sprites {
    fn sprite(&self, handle: &str) -> Option<scene_marks::ArtId> {
        (self.published.get() && handle == "flag:GER").then_some(scene_marks::ArtId(1))
    }

    fn revision(&self) -> u64 {
        u64::from(self.published.get())
    }
}

#[test]
fn a_clean_panel_rebuilds_when_its_art_or_theme_changes() {
    let kit = Kit::new();
    let sprites = Sprites { published: std::cell::Cell::new(false) };
    let cx = kit.cx().with_art(&sprites);
    let mut p = panel(&kit, (400.0, 200.0));
    p.set_model(race_model(), None);
    assert!(p.rebuild(&cx, Fades::NONE));
    assert_eq!(p.picture().wants.art, vec![Arc::<str>::from("flag:GER")]);
    sprites.published.set(true);
    assert!(p.needs_rebuild(&cx), "a published sprite makes the panel dirty");
    assert!(p.rebuild(&cx, Fades::NONE), "the same model under new art rebuilds");
    assert!(p.picture().wants.art.is_empty(), "{:?}", p.picture().wants.art);
    let themed = Ctx { revision: 7, ..cx };
    assert!(p.rebuild(&themed, Fades::NONE), "a theme change alone rebuilds");
    assert!(!p.rebuild(&themed, Fades::NONE));
}

#[test]
fn input_between_a_new_model_and_its_rebuild_reads_the_model_on_screen() {
    let kit = Kit::new();
    let cx = kit.cx();
    let two = race_model();
    let mut b = BarsBuilder::race(100, "Factories", Format::Integer);
    b.row("GER", who("German Reich", 0), known(293));
    let one = b.build().unwrap();
    let mut p = panel(&kit, (400.0, 200.0));
    p.set_model(two, None);
    p.rebuild(&cx, Fades::NONE);
    p.set_model(one, None);
    let _ = p.key(&cx, widget_core::Nav::End, widget_core::Mods::default(), 0);
    let _ = p.tooltip();
    assert!(p.rebuild(&cx, Fades::NONE));
    let _ = p.key(&cx, widget_core::Nav::End, widget_core::Mods::default(), 1);
    assert_eq!(p.state().list.focus.as_ref().map(|t| t.row().as_str()), Some("GER"));
}

#[test]
fn an_environment_change_still_hands_back_the_displaced_model() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel(&kit, (400.0, 200.0));
    p.set_model(race_model(), None);
    p.rebuild(&cx, Fades::NONE);
    p.set_model(share_model(known(41)), None);
    p.rebuild(&Ctx { revision: 3, ..cx }, Fades::NONE);
    assert_eq!(p.recycle(), Some(race_model()));
}
