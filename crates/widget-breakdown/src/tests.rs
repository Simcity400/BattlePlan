use proptest::prelude::*;
use scene_marks::{Fades, Point, Rect, Role, Scene};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use widget_core::model::{Codec, Model, Paint, Refusal, RowKey, Valid};
use widget_core::testing::{Expected, KeptKit, MonoMeasure, Poke, Step};
use widget_core::tooltip::TipValue;
use widget_core::value::{Bound, Reason};
use widget_core::{Clock, Ctx, Family, Fixed, Format, Out, Panel, Picture, Pose, Shown, Target, TextValue, Value};

use crate::layout::Mark;
use crate::{Breakdown, BreakdownBuilder, BreakdownLayout, BreakdownModel, BreakdownState, BuildError, Form, Piece, Tint, Who, child_key};

struct Kit {
    tokens: Tokens,
    styles: FamilyStyles,
    text: MonoMeasure,
}

impl Kit {
    fn new() -> Self {
        Self::themed(Mode::Dark)
    }

    fn themed(mode: Mode) -> Self {
        Kit { tokens: Tokens::resolve(Theme::built_in(mode), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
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

fn partial(v: i64, why: &str) -> Value {
    Value::partial(Fixed::integer(i128::from(v)), reason(why), Bound::Partial)
}

fn at_least(v: i64, why: &str) -> Value {
    Value::partial(Fixed::integer(i128::from(v)), reason(why), Bound::AtLeast)
}

fn missing(why: &str) -> Value {
    Value::NotRecorded(reason(why))
}

fn who(name: &str, slot: u8) -> Who {
    Who::named(name, Paint::Series(slot))
}

fn kid(name: &str) -> Who {
    Who::unpainted(TextValue::Known(widget_core::Text::new(name).unwrap()))
}

struct Drawn {
    layout: BreakdownLayout,
    scene: Scene,
    picture: Picture<Piece>,
}

fn draw(kit: &Kit, model: &BreakdownModel, next: Option<&BreakdownModel>, state: &BreakdownState, body: Rect) -> Drawn {
    let cx = kit.cx();
    let layout = Breakdown::layout(model, next, state, body, &cx);
    let mut out = Out::new();
    Breakdown::marks(model, &layout, state, &cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    Pose::new().apply(&picture, &Clock::still(0.0), &kit.tokens, &mut scene);
    Drawn { layout, scene, picture }
}

fn reading(m: &BreakdownModel, l: &BreakdownLayout) -> Vec<(String, String, Shown)> {
    Breakdown::drawn(m, l).into_iter().map(|d| (d.subject.to_string(), d.fact, d.shown)).collect()
}

fn shown_of(m: &BreakdownModel, l: &BreakdownLayout, subject: &str, fact: &str) -> Option<Shown> {
    reading(m, l).into_iter().find(|(s, f, _)| s == subject && f == fact).map(|(_, _, s)| s)
}

fn spent(form: Form) -> Valid<BreakdownModel> {
    let mut b = BreakdownBuilder::new(10, form, "Spent", Format::Integer);
    b.whole(partial(5972, "Spending was not recorded for 2 hours.")).unit("PP").unrecorded("2 hours not recorded");
    b.part("Daily costs", who("Daily costs", 3), known(2071));
    b.part("Decisions", who("Decisions", 0), known(1415));
    b.child("Decisions", "Plan A", kid("Plan A"), Tint::Of(0), known(640));
    b.child("Decisions", "Plan B", kid("Plan B"), Tint::Of(1), known(352));
    b.part("Other", Who::unpainted(TextValue::Known(widget_core::Text::new("Other").unwrap())), known(63));
    b.build().unwrap()
}

fn exact_world(form: Form) -> Valid<BreakdownModel> {
    let mut b = BreakdownBuilder::new(10, form, "Controlled", Format::Integer);
    b.whole(known(8)).unit("states");
    b.part("A", who("Arvenia", 0), known(1));
    b.part("B", who("Belmar", 1), known(3));
    b.part("C", who("Cordia", 2), known(4));
    b.build().unwrap()
}

fn partly_known(form: Form) -> Valid<BreakdownModel> {
    let mut b = BreakdownBuilder::new(10, form, "Used", Format::Integer);
    b.whole(at_least(211, "New ships were not recorded.")).unit("IC");
    b.part("Repairs", who("Repairs", 2), known(211));
    b.part("New ships", who("New ships", 0), missing("New ships was not recorded."));
    b.part("Refits", who("Refits", 1), missing("Refits was not recorded."));
    b.build().unwrap()
}

fn corrected(form: Form) -> Valid<BreakdownModel> {
    let mut b = BreakdownBuilder::new(10, form, "Lost", Format::Integer);
    b.whole(known(87));
    b.part("lost", who("Lost", 1), known(100));
    b.part("level", who("Level", 2), Value::Zero);
    b.part("returned", who("Returned", 0), known(-13));
    b.build().unwrap()
}

fn unaccounted(form: Form) -> Valid<BreakdownModel> {
    let mut b = BreakdownBuilder::new(10, form, "Controlled", Format::Integer);
    b.whole(known(12)).unit("states");
    b.part("GER", who("German Reich", 0), known(5));
    b.part("ITA", who("Italy", 1), missing("Italy was not read."));
    b.build().unwrap()
}

const FORMS: [Form; 3] = [Form::Ring, Form::Mosaic, Form::Parts];
const WIDE: Rect = Rect { x0: 0.0, y0: 0.0, x1: 1100.0, y1: 340.0 };

#[test]
fn the_builder_keeps_declared_order_and_refuses_bad_structure_by_name() {
    let m = spent(Form::Parts);
    let keys: Vec<&str> = m.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["Daily costs", "Decisions", PLAN_A, PLAN_B, "Other"]);
    let mut b = BreakdownBuilder::parts(1, "Spent", Format::Integer);
    b.part("a", who("A", 0), known(1));
    b.part("a", who("A", 0), known(2));
    assert_eq!(b.build().unwrap_err(), Refusal::from(BuildError::DuplicateKey(RowKey::from("a"))));
    let mut b = BreakdownBuilder::parts(1, "Spent", Format::Integer);
    b.child("nobody", "x", kid("x"), Tint::Of(0), known(1));
    let nx = child_key("nobody", "x");
    assert_eq!(b.build().unwrap_err(), Refusal::from(BuildError::UnknownParent { row: RowKey::from(nx.as_str()), parent: RowKey::from("nobody") }));
    let mut b = BreakdownBuilder::parts(1, "Spent", Format::Integer);
    b.part("a", who("A", 0), known(3));
    let ax = child_key("a", "x");
    b.child("a", "x", kid("x"), Tint::Of(0), known(2));
    let axy = child_key(&ax, "y");
    b.child(&ax, "y", kid("y"), Tint::Of(0), known(1));
    b.child(&axy, "z", kid("z"), Tint::Of(0), known(1));
    assert_eq!(b.build().unwrap_err(), Refusal::from(BuildError::TooDeep(RowKey::from(DEEP_Z))));
    assert_eq!(BreakdownBuilder::parts(1, " ", Format::Integer).build().unwrap_err(), Refusal::from(BuildError::BlankLabel));
}

const PLAN_A: &str = "Decisions\u{1f}Plan A";
const PLAN_B: &str = "Decisions\u{1f}Plan B";
const DEEP_Y: &str = "a\u{1f}x\u{1f}y";
const DEEP_Z: &str = "a\u{1f}x\u{1f}y\u{1f}z";

fn deep() -> Valid<BreakdownModel> {
    let mut b = BreakdownBuilder::parts(1, "Spent", Format::Integer);
    b.whole(known(3));
    b.part("a", who("A", 0), known(3));
    b.child("a", "x", kid("x"), Tint::Of(0), known(2));
    b.child(&child_key("a", "x"), "y", kid("y"), Tint::Of(0), known(1));
    b.build().unwrap()
}

pub fn refused() -> Vec<widget_core::testing::Refused<BreakdownModel>> {
    use widget_core::model::{Cell, TableDelta, table};
    use widget_core::testing::{Names, Refused};
    let good = spent(Form::Ring);
    let col = |k: &str| u32::try_from(good.rows.column(k).unwrap()).unwrap();
    let cells = |row: &str, c: &str, cell: Cell| crate::BreakdownDelta { rows: TableDelta { cells: vec![(RowKey::from(row), col(c), cell)], ..TableDelta::default() }, ..crate::BreakdownDelta::default() };
    let mut swapped = good.clone().into_model();
    swapped.rows.sort_by(|a, b| b.key.cmp(&a.key));
    let mut moved = good.clone().into_model();
    moved.rows.sort_by(|a, b| (b.key.as_str() == PLAN_A).cmp(&(a.key.as_str() == PLAN_A)));
    let mut blank = good.clone().into_model();
    blank.spec.0.label = " ".into();
    let mut misnamed = good.clone().into_model();
    let name = misnamed.rows.column(crate::col::NAME).unwrap();
    misnamed.rows.set(0, name, Cell::Int(4));
    let mut short = good.clone().into_model();
    let keep: Vec<widget_core::model::Column> = short.rows.columns().iter().filter(|c| &*c.key != crate::col::NOTE).cloned().collect();
    short.rows = widget_core::model::Table::new(keep);
    let d = deep();
    let mut deeper = d.clone().into_model();
    let width = deeper.rows.columns().len();
    let mut row = vec![Cell::Empty; width];
    row[deeper.rows.column(crate::col::NAME).unwrap()] = Cell::Text(TextValue::Known(widget_core::Text::new("z").unwrap()));
    row[deeper.rows.column(crate::col::PARENT).unwrap()] = Cell::Key(RowKey::from(DEEP_Y));
    deeper.rows.push(RowKey::from(DEEP_Z), row).unwrap();
    let wrong = "of the wrong kind";
    vec![
        Refused::Bytes { bytes: swapped.to_bytes(), names: Names { row: Some(PLAN_B), column: Some("parent"), rule: "is not listed under" } },
        Refused::Bytes { bytes: misnamed.to_bytes(), names: Names { row: Some("Daily costs"), column: Some("name"), rule: wrong } },
        Refused::Bytes { bytes: blank.to_bytes(), names: Names { row: None, column: None, rule: "blank" } },
        Refused::Delta { from: good.clone(), delta: cells("Daily costs", crate::col::VALUE, Cell::Int(3)), names: Names { row: Some("Daily costs"), column: Some("value"), rule: wrong } },
        Refused::Delta { from: good.clone(), delta: cells("Other", crate::col::TINT, Cell::Int(999)), names: Names { row: Some("Other"), column: Some("tint"), rule: wrong } },
        Refused::Delta { from: good.clone(), delta: cells("Other", crate::col::PARENT, Cell::Key(RowKey::from("nobody"))), names: Names { row: Some("Other"), column: Some("parent"), rule: "does not hold" } },
        Refused::Delta { from: good.clone(), delta: good.diff(&moved), names: Names { row: Some(PLAN_A), column: Some("parent"), rule: "is not listed under" } },
        Refused::Delta { from: d.clone(), delta: d.diff(&deeper), names: Names { row: Some(DEEP_Z), column: None, rule: "nested deeper" } },
        Refused::Delta { from: good.clone(), delta: good.diff(&blank), names: Names { row: None, column: None, rule: "blank" } },
        Refused::Delta { from: good.clone(), delta: good.diff(&short), names: Names { row: None, column: Some("note"), rule: "needs the column" } },
        Refused::Delta { from: good.clone(), delta: cells("ghost", crate::col::VALUE, Cell::Value(known(1))), names: Names { row: Some("ghost"), column: None, rule: table::UNKNOWN_ROW } },
    ]
}

#[test]
fn refused_bytes_and_deltas_are_refused_by_name_and_leave_the_model_unchanged() {
    use widget_core::testing::Refused;
    let named = |r: &Refusal, n: &widget_core::testing::Names| r.row.as_ref().map(|k| k.as_str()) == n.row && r.column.as_deref() == n.column && r.rule.contains(n.rule);
    for (i, r) in refused().into_iter().enumerate() {
        match r {
            Refused::Bytes { bytes, names } => match Valid::<BreakdownModel>::read(&bytes) {
                Err(widget_core::model::CodecError::Refused(r)) => assert!(named(&r, &names), "bytes {i}: {r:?}"),
                other => panic!("bytes {i}: read gave {other:?}"),
            },
            Refused::Delta { from, delta, names } => {
                let mut m = from.clone();
                match m.apply(&delta) {
                    Err(widget_core::model::DeltaError::Refused(r)) => assert!(named(&r, &names), "delta {i}: {r:?}"),
                    other => panic!("delta {i}: apply gave {other:?}"),
                }
                assert_eq!(*m, *from, "delta {i}: a refused delta changes nothing");
            }
        }
    }
}

#[test]
fn a_delta_round_trips_through_bytes_and_rebuilds_the_next_model() {
    let (a, b) = (spent(Form::Ring), exact_world(Form::Parts));
    let d = a.diff(&b);
    let back = crate::BreakdownDelta::from_bytes(&d.to_bytes()).unwrap();
    assert_eq!(back, d);
    let mut m = a;
    m.apply(&back).unwrap();
    assert_eq!(*m, *b);
    assert_eq!(*Valid::<BreakdownModel>::read(&b.to_bytes()).unwrap(), *b);
}

#[test]
fn shares_are_of_the_recorded_whole_and_inherit_its_state() {
    let kit = Kit::new();
    let m = exact_world(Form::Parts);
    let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
    let row = d.layout.list_row(&Piece::Row(RowKey::from("A"))).unwrap();
    assert!(row.spoken.spoken.contains("12.5%"), "{}", row.spoken.spoken);
    assert_eq!(shown_of(&m, &d.layout, "A", "share"), Some(Shown::Exact));
    let p = spent(Form::Parts);
    let d = draw(&kit, &p, None, &BreakdownState::default(), WIDE);
    assert_eq!(shown_of(&p, &d.layout, "Daily costs", "share"), Some(Shown::Exact), "a share of a partial whole is a plain share");
    assert_eq!(shown_of(&p, &d.layout, "", "whole"), Some(Shown::Exact));
}

#[test]
fn a_lower_bound_whole_is_plain_and_withholds_every_share_but_keeps_each_value() {
    let kit = Kit::new();
    for form in FORMS {
        let m = partly_known(form);
        let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
        assert_eq!(shown_of(&m, &d.layout, "", "whole"), Some(Shown::Exact), "{form:?}");
        assert_eq!(shown_of(&m, &d.layout, "", "composition"), Some(Shown::Withheld), "{form:?}");
        assert!(reading(&m, &d.layout).iter().all(|(_, f, s)| f != "share" || *s == Shown::Withheld), "{form:?}: {:?}", reading(&m, &d.layout));
        let tip = Breakdown::tooltip(&m, &d.layout, &Piece::Row(RowKey::from("Repairs")), None).unwrap();
        assert_eq!(tip.rows[0].value, TipValue::Figure("211 IC".into()), "the value keeps its unit");
        assert!(tip.rows.iter().any(|r| r.label == "Share" && matches!(&r.value, TipValue::NotApplicable(w) if w == crate::AT_LEAST)));
        let tip = Breakdown::tooltip(&m, &d.layout, &Piece::Row(RowKey::from("New ships")), None).unwrap();
        assert!(matches!(&tip.rows[0].value, TipValue::NotRecorded(w) if w == "New ships was not recorded."), "{:?}", tip.rows);
    }
    let m = partly_known(Form::Ring);
    let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
    assert_eq!(shown_of(&m, &d.layout, "Repairs", "slice"), Some(Shown::Exact), "the ring is not hatched");
    assert_eq!(shown_of(&m, &d.layout, "New ships", "value"), Some(Shown::Missing));
}

#[test]
fn the_unaccounted_share_of_a_recorded_whole_is_drawn_as_unaccounted_and_parts_are_never_stretched() {
    let kit = Kit::new();
    let m = unaccounted(Form::Ring);
    let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
    let ring = d.layout.ring.as_ref().unwrap();
    let ger = ring.slices.iter().find(|s| s.piece == Piece::Row(RowKey::from("GER")) && s.radii == ring.inner).unwrap();
    assert!((ger.a1 - ger.a0 - std::f32::consts::TAU * 5.0 / 12.0).abs() < 1e-3, "five of twelve fill five twelfths of the ring");
    assert_eq!(shown_of(&m, &d.layout, "", "unaccounted"), Some(Shown::Missing));
    let mo = unaccounted(Form::Mosaic);
    let d = draw(&kit, &mo, None, &BreakdownState::default(), WIDE);
    assert_eq!(shown_of(&mo, &d.layout, "", "unaccounted"), Some(Shown::Missing));
    assert_eq!(shown_of(&mo, &d.layout, "ITA", "tile"), Some(Shown::Missing));
    let pa = unaccounted(Form::Parts);
    let d = draw(&kit, &pa, None, &BreakdownState::default(), WIDE);
    assert!(d.layout.list_row(&Piece::Rest).is_some(), "the parts list names what no part accounts for");
    let cx = kit.cx();
    let (ground, edge) = (cx.ink(cx.styles.missing.hatch_ground), cx.ink(cx.styles.legend.missing_swatch_mark));
    for form in [Form::Ring, Form::Parts] {
        let d = draw(&kit, &unaccounted(form), None, &BreakdownState::default(), WIDE);
        let marks: Vec<&Mark> = d.layout.picture.iter().chain(d.layout.list.iter().flat_map(|x| x.rows.iter().flat_map(|r| r.marks.iter()))).collect();
        let outlined: Vec<Rect> = marks.iter().filter_map(|m| if let Mark::Outline { rect, colour, .. } = m { (*colour == edge).then_some(rect.from) } else { None }).collect();
        assert!(!outlined.is_empty(), "{form:?}: the missing swatches are outlined so they read as swatches");
        for r in outlined {
            assert!(marks.iter().any(|m| matches!(m, Mark::Fill { rect, colour, .. } if rect.from == r && *colour == ground)), "{form:?}: the outlined key keeps the very ground of what it keys");
        }
    }
}

#[test]
fn a_negative_part_is_marked_alone_and_the_widget_still_draws_its_other_parts() {
    let kit = Kit::new();
    for form in FORMS {
        let m = corrected(form);
        let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
        let r = reading(&m, &d.layout);
        let area = match form {
            Form::Ring => "slice",
            Form::Mosaic => "tile",
            Form::Parts => "bar",
        };
        assert_eq!(shown_of(&m, &d.layout, "returned", area), Some(Shown::Withheld), "{form:?}: {r:?}");
        assert_eq!(shown_of(&m, &d.layout, "lost", area), Some(Shown::Exact), "{form:?}: {r:?}");
        assert_eq!(shown_of(&m, &d.layout, "", "composition"), Some(Shown::Withheld));
        let tip = Breakdown::tooltip(&m, &d.layout, &Piece::Row(RowKey::from("returned")), None).unwrap();
        assert!(matches!(&tip.rows[0].value, TipValue::Figure(e) if e.contains("13")), "{:?}", tip.rows);
        assert!(tip.rows.iter().all(|r| r.label != "Picture"), "no hover row explains the missing slice: {:?}", tip.rows);
    }
}

#[test]
fn a_declared_breakdown_with_no_parts_is_missing_not_empty() {
    let kit = Kit::new();
    for form in FORMS {
        let mut b = BreakdownBuilder::new(1, form, "Spent", Format::Integer);
        b.whole(known(40));
        let m = b.build().unwrap();
        let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
        assert_eq!(shown_of(&m, &d.layout, "", "composition"), Some(Shown::Missing), "{form:?}");
        assert_eq!(shown_of(&m, &d.layout, "", "whole"), Some(Shown::Exact));
        let tip = Breakdown::tooltip(&m, &d.layout, &Piece::Whole, None).unwrap();
        assert!(tip.rows.iter().any(|r| matches!(&r.value, TipValue::NotRecorded(w) if w == crate::UNSPLIT)));
    }
}

#[test]
fn a_partial_part_is_a_plain_slice_however_thin() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::ring(1, "Lost", Format::Integer);
    b.whole(known(100_000));
    b.part("big", who("Big", 0), known(99_999));
    b.part("thin", who("Thin", 1), partial(1, "One day was not read."));
    let m = b.build().unwrap();
    for w in [1100.0, 300.0] {
        let d = draw(&kit, &m, None, &BreakdownState::default(), Rect::new(0.0, 0.0, w, 300.0));
        assert_eq!(shown_of(&m, &d.layout, "thin", "slice"), Some(Shown::Exact), "at {w}");
        let any = d.layout.picture.iter().filter(|mk| matches!(mk, Mark::Sector { colour, .. } if *colour == kit.cx().ink(kit.styles.missing.hatch_line))).count();
        assert_eq!(any, 0, "no stripe is drawn over the thin slice at {w}");
    }
}

#[test]
fn the_three_forms_draw_the_same_parts_from_one_model() {
    let kit = Kit::new();
    let mut seen = Vec::new();
    for form in FORMS {
        let m = spent(form);
        let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
        let mut subjects: Vec<String> = reading(&m, &d.layout).into_iter().filter(|(s, f, _)| !s.is_empty() && f == "value").map(|(s, _, _)| s).collect();
        subjects.retain(|s| !s.contains(crate::PATH));
        subjects.dedup();
        seen.push((form, subjects));
    }
    assert_eq!(seen[0].1, ["Daily costs", "Decisions", "Other"], "the ring's legend lists the declared parts in order");
    assert_eq!(seen[2].1, ["Daily costs", "Decisions", "Other"]);
    let ring = draw(&kit, &spent(Form::Ring), None, &BreakdownState::default(), WIDE);
    assert_eq!(ring.layout.open, vec![RowKey::from("Decisions")], "the first part with sub-parts opens in the legend");
    let narrow = draw(&kit, &spent(Form::Ring), None, &BreakdownState::default(), Rect::new(0.0, 0.0, 320.0, 220.0));
    assert!(narrow.layout.list.is_none(), "at minimum size the ring has no legend");
    assert!(narrow.layout.entries.iter().any(|e| e.piece == Piece::Row(RowKey::from(child_key("Decisions", "Plan A").as_str()))), "every slice is still reachable");
}

#[test]
fn a_lone_sub_part_that_repeats_its_part_is_not_drawn_as_a_split_but_another_thing_keeps_its_row() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::parts(1, "Spent", Format::Integer);
    b.whole(known(20));
    b.part("Daily", who("Daily", 0), known(20));
    b.child("Daily", "Daily", kid("Daily"), Tint::Of(0), known(20));
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
    assert_eq!(d.layout.list.as_ref().unwrap().pieces, [Piece::Row(RowKey::from("Daily"))]);
    let mut b = BreakdownBuilder::parts(1, "Lost", Format::Integer);
    b.whole(known(20));
    b.part("War", who("War", 0), known(20));
    b.child("War", "enemy", kid("Only enemy"), Tint::Of(0), known(20));
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
    assert_eq!(d.layout.list.as_ref().unwrap().pieces.len(), 1 + 1, "a war with one recorded enemy keeps the enemy as its own row");
}

#[test]
fn sub_parts_with_no_proven_scale_are_not_drawn_to_a_guessed_scale() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::ring(1, "Net", Format::Integer);
    b.whole(known(1));
    b.part("Net", who("Net", 0), known(1));
    b.child("Net", "Gain", kid("Gain"), Tint::Of(0), known(100));
    b.child("Net", "Loss", kid("Loss"), Tint::Of(1), known(-99));
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
    let ring = d.layout.ring.as_ref().unwrap();
    assert!(ring.slices.iter().all(|s| !matches!(&s.piece, Piece::Row(k) if k.as_str().contains(crate::PATH))), "no child slice outgrows its part");
    assert_eq!(shown_of(&m, &d.layout, "Net", "split"), Some(Shown::Withheld));
}

#[test]
fn fifteen_hundred_parts_place_only_the_visible_rows_and_a_ring_keeps_every_slice_apart() {
    let kit = Kit::new();
    for form in [Form::Parts, Form::Ring] {
        let mut b = BreakdownBuilder::new(1, form, "Lost", Format::Integer);
        b.whole(known(1500 * 7));
        for i in 0..1500 {
            b.part(&format!("p{i:04}"), who(&format!("Country {i}"), (i % 20) as u8), known(7));
        }
        let m = b.build().unwrap();
        let d = draw(&kit, &m, None, &BreakdownState::default(), Rect::new(0.0, 0.0, 900.0, 400.0));
        let l = d.layout.list.as_ref().unwrap();
        assert!(l.rows.len() < 30, "{form:?} placed {} rows", l.rows.len());
        assert_eq!(l.pieces.len(), 1500);
        if form == Form::Ring {
            let mut inner: Vec<_> = d.layout.ring.as_ref().unwrap().slices.iter().filter(|s| s.radii == d.layout.ring.as_ref().unwrap().inner).cloned().collect();
            inner.sort_by(|a, b| a.a0.total_cmp(&b.a0));
            assert_eq!(inner.len(), 1500);
            for w in inner.windows(2) {
                assert!(w[1].a0 >= w[0].a1 - 1e-4);
            }
            assert!(inner.last().unwrap().a1 <= inner[0].a0 + std::f32::consts::TAU + 1e-3);
        }
    }
}

#[test]
fn a_name_the_recording_does_not_hold_keeps_its_reason() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::parts(1, "Spent", Format::Integer);
    b.whole(known(5));
    b.part("group_a_cat", Who::new(TextValue::NotRecorded(reason("The recorded localisation holds no name for group_a_cat.")), Paint::Series(0)), known(5));
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
    assert_eq!(shown_of(&m, &d.layout, "group_a_cat", "name"), Some(Shown::Missing));
    let tip = Breakdown::tooltip(&m, &d.layout, &Piece::Row(RowKey::from("group_a_cat")), None).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Name" && matches!(&r.value, TipValue::NotRecorded(w) if w.contains("holds no name"))), "{:?}", tip.rows);
}

#[test]
fn art_that_is_not_shown_is_a_placeholder_and_never_a_sentence() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::parts(1, "Controlled", Format::Integer);
    b.whole(known(5));
    b.part("GER", who("German Reich", 0).art(widget_core::Art::new("flag:GER", "GER")), known(5));
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
    assert_eq!(shown_of(&m, &d.layout, "GER", "art"), Some(Shown::Missing));
    let row = d.layout.list_row(&Piece::Row(RowKey::from("GER"))).unwrap();
    assert!(!row.spoken.spoken.contains("picture not available"), "{}", row.spoken.spoken);
    let tip = Breakdown::tooltip(&m, &d.layout, &Piece::Row(RowKey::from("GER")), None).unwrap();
    assert!(tip.rows.iter().all(|r| r.label != "Picture"));
}

#[test]
fn children_are_tints_of_their_part_that_stay_apart_from_it_and_each_other() {
    for mode in [Mode::Dark, Mode::Light] {
        let kit = Kit::themed(mode);
        let cx = kit.cx();
        let st = &kit.styles.breakdown;
        let srgb = |c: scene_marks::Color| scene_style::Srgb8 { r: c.r(), g: c.g(), b: c.b() };
        let panel = scene_marks::Color::from(kit.tokens.colour(scene_style::ColourRole::GlassPanelFlat));
        let mut worst_panel = f64::INFINITY;
        let mut worst_sibling = f64::INFINITY;
        for slot in 0..kit.tokens.series.len() {
            let parent = Paint::Series(slot as u8).resolve(&kit.tokens);
            let a = crate::layout::child_colour(parent, Tint::Of(0), &st.child_tint_ratios, &cx);
            let b = crate::layout::child_colour(parent, Tint::Of(1), &st.child_tint_ratios, &cx);
            worst_panel = worst_panel.min(f64::from(scene_style::contrast_ratio(srgb(a), srgb(panel))).min(f64::from(scene_style::contrast_ratio(srgb(b), srgb(panel)))));
            worst_sibling = worst_sibling.min(f64::from(scene_style::contrast_ratio(srgb(a), srgb(b))));
            assert_ne!(a, b);
            assert_ne!(a, parent);
        }
        println!("{mode:?}: child tints against the flat panel at worst {worst_panel:.2}, sibling against sibling at worst {worst_sibling:.2}");
    }
}

#[test]
fn every_state_the_reading_can_report_changes_the_scene() {
    let kit = Kit::new();
    let body = WIDE;
    for form in FORMS {
        let exact = draw(&kit, &exact_world(form), None, &BreakdownState::default(), body);
        let cases: [(&str, Valid<BreakdownModel>); 4] = [("partial whole", spent(form)), ("lower bound", partly_known(form)), ("missing part", unaccounted(form)), ("withheld", corrected(form))];
        for (what, m) in cases {
            let d = draw(&kit, &m, None, &BreakdownState::default(), body);
            assert_ne!(scene_digest(&exact.scene), scene_digest(&d.scene), "{form:?}: {what} draws the same scene as the exact one");
            let states: Vec<Shown> = reading(&m, &d.layout).into_iter().map(|(_, _, s)| s).collect();
            assert!(states.iter().any(|s| *s != Shown::Exact), "{form:?}: {what} reports nothing but exact");
        }
    }
}

fn scene_digest(s: &Scene) -> String {
    format!("{:?}", s.semantics().iter().map(|n| (&n.name, &n.value)).collect::<Vec<_>>()) + &format!("{}", s.mark_count())
}

#[derive(Clone, Debug)]
enum V {
    K(i64),
    P(i64),
    A(i64),
    M,
    Z,
    N(i64),
}

fn val(v: &V) -> Value {
    match v {
        V::K(x) => known(*x),
        V::P(x) => partial(*x, "Some hours were not read."),
        V::A(x) => at_least(*x, "Part was not read."),
        V::M => missing("Not read at this hour."),
        V::Z => Value::Zero,
        V::N(x) => known(-*x),
    }
}

fn arb_v() -> impl Strategy<Value = V> {
    prop_oneof![
        8 => (1i64..900).prop_map(V::K),
        1 => (1i64..900).prop_map(V::P),
        1 => (1i64..900).prop_map(V::A),
        1 => Just(V::M),
        1 => Just(V::Z),
        1 => (1i64..50).prop_map(V::N),
    ]
}

#[derive(Clone, Debug)]
struct Gen {
    form: usize,
    whole: Option<V>,
    extra: i64,
    parts: Vec<(usize, V, Vec<(usize, V)>)>,
}

fn arb_gen() -> impl Strategy<Value = Gen> {
    let part = (0usize..40, arb_v(), prop::collection::vec((0usize..6, arb_v()), 0..4));
    (0usize..3, prop::option::of(arb_v()), 0i64..300, prop::collection::vec(part, 0..9)).prop_map(|(form, whole, extra, mut parts)| {
        parts.sort_by_key(|p| p.0);
        parts.dedup_by_key(|p| p.0);
        for p in &mut parts {
            p.2.sort_by_key(|k| k.0);
            p.2.dedup_by_key(|k| k.0);
        }
        Gen { form, whole, extra, parts }
    })
}

fn model_of(g: &Gen) -> Valid<BreakdownModel> {
    let mut b = BreakdownBuilder::new(1, FORMS[g.form % FORMS.len()], "Spent", Format::Integer);
    let sum: i64 = g.parts.iter().map(|p| match p.1 { V::K(x) | V::P(x) | V::A(x) => x, _ => 0 }).sum();
    b.whole(g.whole.as_ref().map_or_else(|| known(sum + g.extra), val)).unit("PP");
    for (id, v, kids) in &g.parts {
        let key = format!("part{id}");
        if id % 7 == 3 {
            b.part(&key, Who::unpainted(TextValue::Known(widget_core::Text::new(format!("Other {id}")).unwrap())), val(v));
        } else {
            b.part(&key, who(&format!("Part {id}"), (*id % 20) as u8), val(v));
        }
        for (k, kv) in kids {
            b.child(&key, &format!("c{k}"), kid(&format!("Sub {k}")), if k % 5 == 4 { Tint::Neutral } else { Tint::Of(*k as u8) }, val(kv));
        }
    }
    b.build().unwrap()
}

#[derive(Clone, Debug)]
enum Change {
    Value(usize, V),
    Whole(Option<V>),
    Reverse,
    Mirror,
    DropKids(usize),
    AddPart(usize, V),
    Remove(usize),
    Form(usize),
    Theme,
    Resize(f32, f32),
}

fn arb_changes() -> impl Strategy<Value = Vec<(Change, Vec<u8>)>> {
    let change = prop_oneof![
        6 => (0usize..9, arb_v()).prop_map(|(i, v)| Change::Value(i, v)),
        1 => prop::option::of(arb_v()).prop_map(Change::Whole),
        1 => Just(Change::Reverse),
        1 => Just(Change::Mirror),
        1 => (0usize..9).prop_map(Change::DropKids),
        1 => (40usize..60, arb_v()).prop_map(|(i, v)| Change::AddPart(i, v)),
        1 => (0usize..9).prop_map(Change::Remove),
        1 => (0usize..3).prop_map(Change::Form),
        1 => Just(Change::Theme),
        1 => (200.0f32..1000.0, 150.0f32..500.0).prop_map(|(w, h)| Change::Resize(w, h)),
    ];
    prop::collection::vec((change, prop::collection::vec(0u8..12, 0..3)), 1..8)
}

fn steps_of(g: Gen, changes: &[(Change, Vec<u8>)], with_next: bool, size: (f32, f32)) -> Vec<Step<BreakdownModel>> {
    let mut plan = vec![(g, 0u64, size, true, Vec::new())];
    for (change, pokes) in changes {
        let (mut s, mut revision, mut size, _, _) = plan.last().cloned().unwrap();
        let mut gives = true;
        let n = s.parts.len();
        match change {
            Change::Value(i, v) if n > 0 => s.parts[i % n].1 = v.clone(),
            Change::Whole(w) => s.whole = w.clone(),
            Change::Reverse => s.parts.reverse(),
            Change::Mirror => s.parts.iter_mut().for_each(|p| p.2.reverse()),
            Change::DropKids(i) if n > 0 => s.parts[i % n].2.clear(),
            Change::AddPart(i, v) if !s.parts.iter().any(|p| p.0 == *i) => s.parts.push((*i, v.clone(), vec![(0, V::K(1))])),
            Change::Remove(i) if n > 0 => {
                s.parts.remove(i % n);
            }
            Change::Form(f) => s.form = *f,
            Change::Theme => {
                revision += 1;
                gives = false;
            }
            Change::Resize(w, h) => {
                size = (*w, *h);
                gives = false;
            }
            _ => {}
        }
        plan.push((s, revision, size, gives, pokes.clone()));
    }
    let navs = [widget_core::Nav::Down, widget_core::Nav::Up, widget_core::Nav::End, widget_core::Nav::Home, widget_core::Nav::Activate, widget_core::Nav::Pin];
    (0..plan.len())
        .map(|k| {
            let (s, revision, size, gives, pokes) = &plan[k];
            let next = if with_next { plan.get(k + 1).map(|p| model_of(&p.0)) } else { None };
            let pokes = pokes
                .iter()
                .map(|p| match p {
                    0..=5 => Poke::Key(navs[usize::from(*p)]),
                    6..=8 => Poke::Move(Point::new(size.0 * f32::from(*p - 5) / 4.0, size.1 * 0.5)),
                    9 => Poke::Click(Point::new(size.0 * 0.6, size.1 * 0.5)),
                    10 => Poke::Wheel(Point::new(0.0, 60.0)),
                    _ => Poke::Leave,
                })
                .collect();
            Step { model: gives.then(|| (model_of(s), next)), revision: *revision, size: *size, pokes }
        })
        .collect()
}

fn areas(marks: &[Mark]) -> impl Iterator<Item = (&Piece, Rect)> {
    marks.iter().filter_map(|m| if let Mark::Area { piece, rect } = m { Some((piece, rect.from)) } else { None })
}

fn target_rects(l: &BreakdownLayout) -> Vec<Rect> {
    let mut out: Vec<Rect> = l.entries.iter().filter_map(|e| e.node.as_ref().map(|(r, _)| *r)).collect();
    if let Some(list) = &l.list {
        for row in &list.rows {
            let dy = list.rect.y0 + row.top - list.scroll;
            out.extend(areas(&row.marks).map(|(_, r)| r.translate(0.0, dy)));
        }
    }
    out
}

fn acted(a: &BreakdownState, b: &BreakdownState) -> Option<String> {
    (a.toggled != b.toggled).then(|| format!("toggled {:?} became {:?}", a.toggled, b.toggled))
}

fn summary(l: &BreakdownLayout) -> String {
    let rows = l.list.as_ref().map(|x| (&x.pieces, x.scroll, x.rows.iter().map(|r| (&r.piece, r.row, r.top, r.height, &r.marks, &r.spoken)).collect::<Vec<_>>()));
    format!("{:?}\n{:?}\n{:?}\n{:?}", l.entries, l.picture, rows, (&l.open, &l.expandable))
}

fn kit_of<'a>(kit: &'a Kit, view: &'a dyn Fn(&BreakdownLayout) -> String, refused: &'a [widget_core::testing::Refused<BreakdownModel>], seed: u64) -> KeptKit<'a, Breakdown> {
    KeptKit {
        cx: kit.cx(),
        frame: widget_core::FrameContent { title: "Spending".into(), ..widget_core::FrameContent::default() },
        subject: widget_core::body::Subject { subject: "spending".into(), things: "parts".into(), loading_label: None, pinned: false },
        fractions: &[0.0, 0.5, 1.0],
        layout: view,
        targets: &target_rects,
        acted: &acted,
        refused,
        seed,
    }
}

fn step(model: Valid<BreakdownModel>, next: Option<Valid<BreakdownModel>>, size: (f32, f32), pokes: Vec<Poke>) -> Step<BreakdownModel> {
    Step { model: Some((model, next)), revision: 0, size, pokes }
}

fn panel_reading(p: &Panel<Breakdown>, subject: &str, fact: &str) -> Option<Shown> {
    p.drawn().into_iter().find(|d| &*d.subject == subject && d.fact == fact).map(|d| d.shown)
}

#[test]
fn independent_facts_hold_on_a_kept_and_a_rebuilt_panel() {
    let kit = Kit::new();
    let view = summary;
    let refused = refused();
    let check = kit_of(&kit, &view, &refused, 7);
    let size = (900.0, 360.0);
    let spoken_exact = |p: &Panel<Breakdown>| {
        let nodes = p.semantics();
        let a = nodes.iter().find(|n| n.name == "Arvenia").ok_or("no node for Arvenia")?;
        let v = a.value.as_ref().ok_or("no value")?;
        if v.spoken.contains("12.5%") && !v.spoken.contains("partial") { Ok(()) } else { Err(format!("Arvenia spoke {:?}", v.spoken)) }
    };
    let lower_bound = |p: &Panel<Breakdown>| match (panel_reading(p, "", "whole"), panel_reading(p, "Repairs", "share")) {
        (Some(Shown::Exact), Some(Shown::Withheld)) => Ok(()),
        other => Err(format!("a lower-bound whole showed {other:?}")),
    };
    let negative = |p: &Panel<Breakdown>| match (panel_reading(p, "returned", "slice"), panel_reading(p, "lost", "slice")) {
        (Some(Shown::Withheld), Some(Shown::Exact)) => Ok(()),
        other => Err(format!("a negative part showed {other:?}")),
    };
    let missing_never_zero = |p: &Panel<Breakdown>| {
        let nodes = p.semantics();
        let ita = nodes.iter().find(|n| n.name == "Italy").ok_or("no node for Italy")?;
        let v = ita.value.as_ref().ok_or("no value")?;
        if v.printed.contains('0') { Err(format!("Italy printed {:?}", v.printed)) } else { Ok(()) }
    };
    let pinned_follows_key = |p: &Panel<Breakdown>| match p.tooltip() {
        Some(t) if t.title == "Cordia" => Ok(()),
        other => Err(format!("the pinned part's tooltip is {:?}", other.map(|t| t.title))),
    };
    let mut reversed = exact_world(Form::Parts).into_model();
    reversed.rows.sort_by(|a, b| b.key.cmp(&a.key));
    let reversed = Valid::new(reversed).unwrap();
    let cordia_row = |l: f32| Point::new(30.0, 38.0 + l);
    let expected = [
        Expected { name: "a known 1 of 8 is spoken as an exact 12.5%", steps: vec![step(exact_world(Form::Parts), None, size, Vec::new())], holds: &spoken_exact },
        Expected { name: "a lower-bound whole withholds the shares", steps: vec![step(partly_known(Form::Ring), None, size, Vec::new())], holds: &lower_bound },
        Expected { name: "a negative part is withheld alone in the ring", steps: vec![step(corrected(Form::Ring), None, size, Vec::new())], holds: &negative },
        Expected { name: "a missing part never prints a figure", steps: vec![step(unaccounted(Form::Ring), None, size, Vec::new())], holds: &missing_never_zero },
        Expected {
            name: "a pinned part is still the same part after the parts reverse",
            steps: vec![
                step(exact_world(Form::Parts), None, size, Vec::new()),
                step(exact_world(Form::Parts), None, size, vec![Poke::Key(widget_core::Nav::Home), Poke::Key(widget_core::Nav::End), Poke::Key(widget_core::Nav::Pin)]),
                step(reversed, None, size, vec![Poke::Move(cordia_row(200.0))]),
            ],
            holds: &pinned_follows_key,
        },
    ];
    let result = widget_core::testing::expected_facts_hold(&check, &expected);
    assert!(result.is_ok(), "{}", result.unwrap_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn kept_panels_draw_the_same_scene_as_a_full_rebuild(g in arb_gen(), changes in arb_changes(), with_next in any::<bool>(), w in 200.0f32..1000.0, h in 150.0f32..500.0, seed in any::<u64>()) {
        let kit = Kit::new();
        let view = summary;
        let refused = refused();
        let check = kit_of(&kit, &view, &refused, seed);
        let steps = steps_of(g, &changes, with_next, (w, h));
        let result = widget_core::testing::kept_matches_full(&check, &steps);
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }

    #[test]
    fn any_model_at_any_size_lays_out_and_draws_the_same_bytes(g in arb_gen(), w in 1.0f32..1600.0, h in 1.0f32..900.0, scroll in 0.0f32..900.0) {
        let kit = Kit::new();
        let m = model_of(&g);
        let mut state = BreakdownState::default();
        state.list.scroll = scroll;
        let body = Rect::new(0.0, 0.0, w, h);
        let mut a = draw(&kit, &m, None, &state, body);
        let mut b = draw(&kit, &m, None, &state, body);
        prop_assert_eq!(a.scene.patch(), b.scene.patch());
    }

    #[test]
    fn a_missing_value_is_never_drawn_as_a_figure(g in arb_gen(), w in 200.0f32..1400.0) {
        let kit = Kit::new();
        let m = model_of(&g);
        let d = draw(&kit, &m, None, &BreakdownState::default(), Rect::new(0.0, 0.0, w, 700.0));
        let value = m.rows.column(crate::col::VALUE).unwrap();
        for (i, r) in m.rows.rows().iter().enumerate() {
            let missing = m.rows.cell(i, value).value().is_none_or(|v| v.measured().is_none());
            if !missing {
                continue;
            }
            for (s, f, shown) in reading(&m, &d.layout) {
                if s == r.key.as_str() && matches!(f.as_str(), "value" | "slice" | "tile" | "bar" | "share") {
                    prop_assert!(matches!(shown, Shown::Missing | Shown::Withheld), "{} {} showed {:?}", s, f, shown);
                }
            }
        }
        if model_of(&g).spec.0.whole.measured().is_none() {
            prop_assert!(matches!(shown_of(&m, &d.layout, "", "whole"), Some(Shown::Missing | Shown::Withheld)));
        }
    }

    #[test]
    fn nodes_say_exactly_what_is_drawn(g in arb_gen(), w in 200.0f32..1400.0) {
        let kit = Kit::new();
        let m = model_of(&g);
        let d = draw(&kit, &m, None, &BreakdownState::default(), Rect::new(0.0, 0.0, w, 2000.0));
        let nodes = d.scene.semantics();
        if crate::marks::says_nothing(&m) {
            let said = m.spec.0.empty.as_deref().unwrap_or(widget_core::body::NOTHING_SHOWN);
            prop_assert!(nodes.iter().any(|n| n.role == Role::Status && n.name == said), "an empty breakdown says its sentence {:?}: {:?}", said, nodes);
        }
        for row in d.layout.list.iter().flat_map(|l| l.rows.iter()) {
            prop_assert!(nodes.iter().any(|n| n.role == Role::ListItem && n.name == row.spoken.name && n.value.as_ref().is_some_and(|v| v.printed == row.spoken.printed && v.spoken == row.spoken.spoken)));
        }
        for e in &d.layout.entries {
            if let Some((_, s)) = &e.node {
                prop_assert!(nodes.iter().any(|n| n.name == s.name && n.value.as_ref().is_some_and(|v| v.spoken == s.spoken)));
            }
        }
        let fmt = Format::Integer;
        let value = m.rows.column(crate::col::VALUE).unwrap();
        for row in d.layout.list.iter().flat_map(|l| l.rows.iter()) {
            if let Some(i) = row.row {
                let f = widget_core::fact::printed(m.rows.cell(i, value).value().unwrap(), &fmt);
                prop_assert!(row.spoken.spoken.starts_with(&f.spoken), "{} does not lead with {}", row.spoken.spoken, f.spoken);
            }
        }
    }

    #[test]
    fn hit_testing_finds_what_is_under_the_point(g in arb_gen(), fx in 0.05f32..0.95) {
        let kit = Kit::new();
        let m = model_of(&g);
        let d = draw(&kit, &m, None, &BreakdownState::default(), Rect::new(0.0, 0.0, 900.0, 400.0));
        if crate::marks::says_nothing(&m) {
            prop_assert!(d.layout.ring.is_none() && d.layout.list.is_none() && d.layout.entries.is_empty(), "an empty breakdown lays out only its sentence");
            let p = Point::new(900.0 * fx, 200.0);
            prop_assert!(!matches!(d.scene.hit(p).and_then(|k| d.picture.target(k)), Some(Target::Body(_))), "nothing is drawn there to hit");
        }
        if let Some(list) = &d.layout.list {
            for row in &list.rows {
                let y = list.rect.y0 + row.top - list.scroll + row.height * 0.5;
                if y >= list.rect.y1 {
                    continue;
                }
                let x = list.rect.x0 + list.rect.width() * fx;
                let got = d.scene.hit(Point::new(x, y)).and_then(|k| d.picture.target(k));
                let segment = areas(&row.marks).skip(1).find(|(_, r)| r.contains(Point::new(x, row.height * 0.5))).map(|(p, _)| p.clone());
                match got {
                    Some(Target::Body(p)) => prop_assert_eq!(p, segment.unwrap_or_else(|| row.piece.clone())),
                    other => prop_assert!(false, "nothing hit at {:?}: {:?}", row.piece, other),
                }
            }
        }
        if let Some(ring) = &d.layout.ring {
            for s in ring.slices.iter().filter(|s| s.a1 - s.a0 > 0.05) {
                let a = f32::midpoint(s.a0, s.a1);
                let r = f32::midpoint(s.radii.0, s.radii.1);
                let p = Point::new(ring.centre.x + r * a.cos(), ring.centre.y + r * a.sin());
                prop_assert_eq!(d.scene.hit(p).and_then(|k| d.picture.target(k)), Some(Target::Body(s.piece.clone())));
            }
        }
    }
}

fn sector_angles(l: &BreakdownLayout, subject: &str) -> Vec<scene_marks::Tween<(f32, f32)>> {
    let key = format!("Row({subject:?})");
    l.picture
        .iter()
        .filter_map(|m| (0..l.picture.len()).find_map(|n| match m {
            Mark::Sector { key: k, angles, radii, .. } if *k == scene_marks::Key::of(("breakdown", "arc", n as u64, key.as_str())) && l.ring.as_ref().is_some_and(|r| *radii == r.inner) => Some(*angles),
            _ => None,
        }))
        .collect()
}

fn texts(l: &BreakdownLayout) -> Vec<String> {
    let glyphs = |t: &scene_marks::ShapedText| t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>();
    let rows = l.list.iter().flat_map(|x| x.rows.iter().flat_map(|r| r.marks.iter()));
    l.picture.iter().chain(rows).filter_map(|m| if let Mark::Text { text, .. } = m { Some(glyphs(text)) } else { None }).collect()
}

#[test]
fn slice_angles_glide_between_readings_by_key_and_printed_figures_never_do() {
    let kit = Kit::new();
    let a = exact_world(Form::Ring);
    let mut b = BreakdownBuilder::ring(11, "Controlled", Format::Integer);
    b.whole(known(8)).unit("states");
    b.part("A", who("Arvenia", 0), known(2));
    b.part("B", who("Belmar", 1), known(3));
    b.part("C", who("Cordia", 2), known(3));
    let next = b.build().unwrap();
    let d = draw(&kit, &a, Some(&next), &BreakdownState::default(), WIDE);
    let first = sector_angles(&d.layout, "A");
    assert_eq!(first.len(), 1);
    assert!((first[0].from.1 - first[0].from.0 - std::f32::consts::TAU / 8.0).abs() < 1e-3);
    assert!((first[0].to.1 - first[0].to.0 - std::f32::consts::TAU * 2.0 / 8.0).abs() < 1e-3, "the slice glides toward the next reading's share");
    let printed = texts(&d.layout);
    assert!(printed.iter().any(|t| t == "12%"), "the printed share is this reading's: {printed:?}");
    assert!(!printed.iter().any(|t| t == "25%"), "the next reading's share is never printed: {printed:?}");

    let mut b = BreakdownBuilder::ring(11, "Controlled", Format::Integer);
    b.whole(known(8)).unit("states");
    b.part("A", who("Arvenia", 0), partial(3, "One state was not read."));
    b.part("B", who("Belmar", 1), known(3));
    b.part("C", who("Cordia", 2), known(2));
    let changed = b.build().unwrap();
    let d = draw(&kit, &a, Some(&changed), &BreakdownState::default(), WIDE);
    let plain = sector_angles(&d.layout, "A");
    assert!((plain[0].to.1 - plain[0].to.0 - std::f32::consts::TAU * 3.0 / 8.0).abs() < 1e-3, "a partial slice is a plain slice, so it glides as an exact one does: {plain:?}");

    let mut b = BreakdownBuilder::ring(11, "Controlled", Format::Integer);
    b.whole(known(8)).unit("states");
    b.part("A", who("Arvenia", 0), Value::NotRecorded(Reason::new("Arvenia was not read.").unwrap()));
    b.part("B", who("Belmar", 1), known(3));
    b.part("C", who("Cordia", 2), known(3));
    let changed = b.build().unwrap();
    let d = draw(&kit, &a, Some(&changed), &BreakdownState::default(), WIDE);
    for key in ["A", "B", "C"] {
        let switched = sector_angles(&d.layout, key);
        assert!(switched.iter().all(|s| s.from == s.to), "a ring whose slices change kind switches at the reading: {key} {switched:?}");
    }
}

#[test]
fn activating_a_part_with_sub_parts_opens_it_by_key_and_the_ring_opens_one_at_a_time() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = spent(Form::Parts);
    let state = BreakdownState::default();
    let l = Breakdown::layout(&m, None, &state, Rect::new(0.0, 0.0, 900.0, 120.0), &cx);
    assert!(l.open.is_empty(), "a short list opens nothing by default");
    let decisions = Piece::Row(RowKey::from("Decisions"));
    let mut s = state;
    s.list.focus = Some(decisions.clone());
    let key = |nav| widget_core::Input::Key { nav, mods: widget_core::Mods::default(), time_ms: 0 };
    let (s, _) = Breakdown::reduce(&m, &l, &s, &key(widget_core::Nav::Activate), &cx);
    assert_eq!(s.toggled, vec![(RowKey::from("Decisions"), true)]);
    let l = Breakdown::layout(&m, None, &s, Rect::new(0.0, 0.0, 900.0, 120.0), &cx);
    assert_eq!(l.open, vec![RowKey::from("Decisions")]);
    assert!(l.list.as_ref().unwrap().pieces.contains(&Piece::Row(RowKey::from(child_key("Decisions", "Plan A").as_str()))));

    let ring = spent(Form::Ring);
    let l = Breakdown::layout(&ring, None, &BreakdownState::default(), WIDE, &cx);
    assert_eq!(l.open, vec![RowKey::from("Decisions")]);
    let mut s = BreakdownState::default();
    s.list.focus = Some(decisions);
    let (s, _) = Breakdown::reduce(&ring, &l, &s, &key(widget_core::Nav::Activate), &cx);
    let l = Breakdown::layout(&ring, None, &s, WIDE, &cx);
    assert!(l.open.is_empty(), "activating the open part closes it");
}

#[test]
fn a_press_on_one_slice_released_on_another_does_not_act() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = spent(Form::Ring);
    let narrow = Rect::new(0.0, 0.0, 320.0, 260.0);
    let d = draw(&kit, &m, None, &BreakdownState::default(), narrow);
    let l = d.layout.clone();
    let ring = l.ring.clone().unwrap();
    let over = |at: Point| {
        let h = d.scene.pick(at)?;
        match d.picture.target(h.key)? {
            Target::Body(target) => Some(widget_core::Hit { target, rect: h.rect, local: h.local }),
            _ => None,
        }
    };
    let mid = |p: &Piece| {
        let s = ring.slices.iter().find(|s| &s.piece == p && s.radii == ring.inner).unwrap();
        let a = f32::midpoint(s.a0, s.a1);
        let r = f32::midpoint(ring.inner.0, ring.inner.1);
        Point::new(ring.centre.x + r * a.cos(), ring.centre.y + r * a.sin())
    };
    let (a, b) = (Piece::Row(RowKey::from("Decisions")), Piece::Row(RowKey::from("Daily costs")));
    let press = widget_core::Input::Press { at: mid(&a), over: over(mid(&a)), button: widget_core::Button::Primary };
    let (s, _) = Breakdown::reduce(&m, &l, &BreakdownState::default(), &press, &cx);
    let release = widget_core::Input::Release { at: mid(&b), over: over(mid(&b)), button: widget_core::Button::Primary };
    let (s, _) = Breakdown::reduce(&m, &l, &s, &release, &cx);
    assert!(s.toggled.is_empty() && s.list.focus.is_none(), "{s:?}");
    let hover = widget_core::Input::Move { at: mid(&a), over: over(mid(&a)) };
    let (s, _) = Breakdown::reduce(&m, &l, &BreakdownState::default(), &hover, &cx);
    assert_eq!(s.list.hover, Some(a.clone()), "the slice under the point is the slice hit");
    let tip = Breakdown::tooltip(&m, &l, &a, None).unwrap();
    assert_eq!(tip.title, "Decisions");
    assert!(tip.rows.iter().filter(|r| r.indent).count() == 1 + 1, "the tooltip lists the sub-parts itself");
}

#[test]
fn the_whole_and_the_unaccounted_share_have_their_own_tooltips() {
    let kit = Kit::new();
    let m = unaccounted(Form::Ring);
    let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
    let whole = Breakdown::tooltip(&m, &d.layout, &Piece::Whole, None).unwrap();
    assert_eq!(whole.rows[0].value, TipValue::Figure("12 states".into()));
    let rest = Breakdown::tooltip(&m, &d.layout, &Piece::Rest, None).unwrap();
    assert!(matches!(&rest.rows[0].value, TipValue::Partial { figure, .. } if figure == "7 states"), "{:?}", rest.rows);
    let p = spent(Form::Ring);
    let d = draw(&kit, &p, None, &BreakdownState::default(), WIDE);
    let whole = Breakdown::tooltip(&p, &d.layout, &Piece::Whole, None).unwrap();
    assert!(whole.rows.iter().any(|r| r.label == "Spent" && matches!(&r.value, TipValue::Partial { reason, .. } if reason.contains("2 hours"))), "{:?}", whole.rows);
}

#[test]
fn a_note_the_hole_cannot_hold_is_not_drawn_cut_and_the_reading_still_carries_the_withheld_shares() {
    let kit = Kit::new();
    let m = partly_known(Form::Ring);
    for body in [WIDE, Rect::new(0.0, 0.0, 300.0, 240.0)] {
        let d = draw(&kit, &m, None, &BreakdownState::default(), body);
        let cut: Vec<String> = d.layout.picture.iter().filter_map(|mk| match mk {
            Mark::Text { text, .. } if text.truncated => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
            _ => None,
        }).collect();
        assert!(cut.is_empty(), "at {body:?} the picture draws cut text {cut:?}");
        assert_eq!(shown_of(&m, &d.layout, "", "composition"), Some(Shown::Withheld));
        assert_eq!(shown_of(&m, &d.layout, "", "whole"), Some(Shown::Exact));
        let tip = Breakdown::tooltip(&m, &d.layout, &Piece::Whole, None).unwrap();
        assert!(tip.rows.iter().any(|r| matches!(&r.value, TipValue::NotApplicable(w) if w == crate::AT_LEAST)), "the tooltip keeps the typed reason for the recording details");
        let whole = d.layout.entries.iter().find(|e| e.piece == Piece::Whole).and_then(|e| e.node.as_ref()).unwrap();
        assert!(!whole.1.spoken.contains(crate::AT_LEAST), "the reason is never spoken: {}", whole.1.spoken);
    }
}

fn fills(l: &BreakdownLayout) -> Vec<(scene_marks::Key, Rect)> {
    l.picture.iter().filter_map(|m| if let Mark::Fill { key, rect, .. } = m { Some((*key, rect.from)) } else { None }).collect()
}

#[test]
fn pending_part_preserves_mosaic_scale() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::mosaic(10, "Spent", Format::Integer);
    b.whole(known(100));
    b.part("A", who("Arvenia", 0), known(25));
    b.part("B", who("Belmar", 1), Value::Pending(reason("Loading hour 12")));
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BreakdownState::default(), Rect::new(0.0, 0.0, 640.0, 300.0));
    let tiles = fills(&d.layout);
    let area = |r: &Rect| r.width() * r.height();
    let a_key = scene_marks::Key::of(("breakdown", "tile", format!("{:?}", Piece::Row(RowKey::from("A"))).as_str()));
    let a = tiles.iter().find(|(k, _)| *k == a_key).map(|(_, r)| area(r)).expect("A has a tile");
    let all = tiles.iter().fold(None::<Rect>, |u, (_, r)| Some(u.map_or(*r, |u| Rect::new(u.x0.min(r.x0), u.y0.min(r.y0), u.x1.max(r.x1), u.y1.max(r.y1))))).unwrap();
    let ratio = a / area(&all);
    assert!((0.2..0.3).contains(&ratio), "A is 25 of a whole of 100 and covers {ratio} of the mosaic");
    let it = crate::facts::item(&m.rows, &crate::facts::Cols::of(&m.rows), &crate::facts::Tree::of(&m.rows, &crate::facts::Cols::of(&m.rows)), &m.spec.0, &crate::facts::whole(&m.rows, &crate::facts::Cols::of(&m.rows), &crate::facts::Tree::of(&m.rows, &crate::facts::Cols::of(&m.rows)), &m.spec.0), 0);
    assert_eq!(it.share.as_ref().map(|s| s.text().drawn.clone()), Some("25%".to_owned()));
    let unknown = reading(&m, &d.layout).into_iter().filter(|(s, _, shown)| s.is_empty() && *shown == Shown::Missing).count();
    assert!(unknown > 0, "the rest of the whole is drawn and read as not known yet: {:?}", reading(&m, &d.layout));
}

#[test]
fn sibling_edit_invalidates_spoken_share() {
    let kit = Kit::new();
    let cx = kit.cx();
    let with = |b_value: i64| {
        let mut b = BreakdownBuilder::parts(10, "Spent", Format::Integer);
        b.whole(known(200));
        b.part("P", who("Plans", 0), known(100));
        b.child("P", "A", kid("Alpha"), Tint::Of(0), known(40));
        b.child("P", "B", kid("Beta"), Tint::Of(1), known(b_value));
        b.part("Q", who("Quarters", 1), known(20));
        b.build().unwrap()
    };
    let (before, after) = (with(60), with(70));
    let body = Rect::new(0.0, 0.0, 640.0, 300.0);
    let mut state = BreakdownState::default();
    state.toggled = vec![(RowKey::from("P"), true)];
    let first = Breakdown::layout(&before, None, &state, body, &cx);
    let kept = Breakdown::relayout(&after, None, &state, body, &cx, widget_core::Previous { model: &before, next: None, state: &state, body, layout: first });
    let fresh = Breakdown::layout(&after, None, &state, body, &cx);
    let a = Piece::Row(RowKey::from(child_key("P", "A").as_str()));
    let said = |l: &BreakdownLayout| l.list_row(&a).expect("A is listed").spoken.spoken.clone();
    assert!(!said(&fresh).contains("of Plans"), "the children now exceed P, so no share within it is given: {}", said(&fresh));
    assert_eq!(said(&kept), said(&fresh), "the kept row of A says what a fresh one says");
    let tip = crate::tooltip(&after, &fresh, &a).unwrap();
    assert!(!tip.rows.iter().any(|r| r.label.contains("of Plans")), "{:?}", tip.rows);
}

#[test]
fn remainder_fits_parts_scale() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::parts(10, "Spent", Format::Integer);
    b.whole(known(100));
    b.part("p", who("Ports", 0), known(10));
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BreakdownState::default(), Rect::new(0.0, 0.0, 640.0, 300.0));
    let mark = |piece: &Piece, name: &str| {
        let (group, _) = crate::list::group_key(piece);
        d.layout.list_row(piece).expect("a listed row").marks.iter().find_map(|mk| match mk {
            Mark::Fill { key, rect, .. } if *key == group.child(name) => Some(rect.from),
            _ => None,
        })
    };
    let part = Piece::Row(RowKey::from("p"));
    let track = mark(&part, "track").expect("the part's track");
    let part_bar = mark(&part, "bar").expect("the part's bar");
    let rest_bar = mark(&Piece::Rest, "bar").expect("the rest's bar");
    assert!(rest_bar.x1 <= track.x1 + 0.5, "the rest's bar ends at {} beyond the track's end at {}", rest_bar.x1, track.x1);
    let ratio = rest_bar.width() / part_bar.width();
    assert!((ratio - 9.0).abs() < 0.2, "90 is drawn {ratio} times as long as 10");
}

#[test]
fn part_named_rest_keeps_remainder() {
    let kit = Kit::new();
    for form in FORMS {
        for key in ["Rest", "Whole", "Ring"] {
            let mut b = BreakdownBuilder::new(10, form, "Spent", Format::Integer);
            b.whole(known(100));
            b.part(key, who("Reserve", 0), known(75));
            let m = b.build().unwrap();
            let d = draw(&kit, &m, None, &BreakdownState::default(), WIDE);
            assert!(d.scene.faults().is_empty(), "{form:?} {key}: {:?}", d.scene.faults());
            let nodes = d.scene.semantics();
            assert!(nodes.iter().any(|n| n.name == crate::facts::REST), "{form:?}: a part keyed {key} hides the remainder: {:?}", nodes.iter().map(|n| &n.name).collect::<Vec<_>>());
            assert!(nodes.iter().any(|n| n.name == "Reserve"), "{form:?}: a part keyed {key} is itself drawn");
            assert_eq!(shown_of(&m, &d.layout, "", "unaccounted"), Some(Shown::Missing), "{form:?} {key}");
        }
    }
}

#[test]
fn reset_validates_following_edits() {
    let mut b = BreakdownBuilder::parts(10, "Spent", Format::Integer);
    b.whole(known(100));
    b.part("P", who("Plans", 0), known(100));
    b.child("P", "C", kid("Coast"), Tint::Of(0), known(30));
    let start = b.build().unwrap();
    let delta = crate::BreakdownDelta { rows: widget_core::model::TableDelta { reset: Some(start.rows.clone()), removed: vec![RowKey::from("P")], ..widget_core::model::TableDelta::default() }, ..crate::BreakdownDelta::default() };
    let mut after = start.clone().into_model();
    after.change(&delta).unwrap();
    assert!(after.check().is_err(), "the delta's result leaves C under an absent parent");
    let mut held = start.clone();
    match held.apply(&delta) {
        Err(widget_core::model::DeltaError::Refused(r)) => {
            assert_eq!(r.row.as_ref().map(RowKey::as_str), Some(child_key("P", "C").as_str()), "{r}");
            assert_eq!(r.column.as_deref(), Some(crate::col::PARENT), "{r}");
        }
        other => panic!("a delta whose result breaks check is admitted: {other:?}"),
    }
    assert_eq!(*held, *start, "a refused delta changes nothing");
}

#[test]
fn ring_hover_follows_visible_slice() {
    let kit = Kit::new();
    let cx = kit.cx();
    let with = |a: i64, b: i64| {
        let mut m = BreakdownBuilder::ring(10, "Spent", Format::Integer);
        m.whole(known(100)).names_in_ring(false);
        m.part("A", who("Arvenia", 0), known(a));
        m.part("B", who("Belmar", 1), known(b));
        m.build().unwrap()
    };
    let mut p = Panel::<Breakdown>::new(widget_core::FrameContent { title: "Spending".into(), ..widget_core::FrameContent::default() }, widget_core::body::Subject { subject: "spending".into(), things: "parts".into(), loading_label: None, pinned: false }, (640.0, 300.0));
    p.set_body(widget_core::Body::Picture);
    p.set_model(with(25, 75), Some(with(75, 25)));
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.5));
    let ring = p.layout().unwrap().ring.clone().expect("a ring");
    let r = f32::midpoint(ring.inner.0, ring.inner.1);
    let angle = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * 3.0 / 8.0;
    let at = Point::new(ring.centre.x + r * angle.cos(), ring.centre.y + r * angle.sin());
    let _ = p.pointer_move(&cx, at);
    let tip = p.tooltip().map(|t| t.title);
    assert_eq!(tip.as_deref(), Some("Arvenia"), "halfway from 25/75 to 75/25, three-eighths of a turn lies in A's visible slice");
}

fn ring_panel(kit: &Kit, model: Valid<BreakdownModel>) -> Panel<Breakdown> {
    let cx = kit.cx();
    let mut p = Panel::<Breakdown>::new(widget_core::FrameContent { title: "Spending".into(), ..widget_core::FrameContent::default() }, widget_core::body::Subject { subject: "spending".into(), things: "parts".into(), loading_label: None, pinned: false }, (1100.0, 340.0));
    p.set_body(widget_core::Body::Picture);
    p.set_model(model, None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    p
}

fn on_ring(ring: &crate::layout::RingGeo, turn: f32, r: f32) -> Point {
    let angle = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * turn;
    Point::new(ring.centre.x + r * angle.cos(), ring.centre.y + r * angle.sin())
}

#[test]
fn every_painted_ring_remainder_resolves_to_its_owner() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = BreakdownBuilder::ring(10, "Spent", Format::Integer);
    b.whole(known(40));
    let mut p = ring_panel(&kit, b.build().unwrap());
    let ring = p.layout().unwrap().ring.clone().expect("a ring");
    let _ = p.pointer_move(&cx, on_ring(&ring, 0.25, f32::midpoint(ring.inner.0, ring.outer.1)));
    assert_eq!(p.state().list.hover, Some(Piece::Whole), "the unsplit whole's hatched annulus is the whole's");

    let mut b = BreakdownBuilder::ring(10, "Spent", Format::Integer);
    b.whole(known(10));
    b.part("P", who("Parent", 0), known(10));
    b.child("P", "x", kid("x"), Tint::Of(0), known(4));
    b.child("P", "y", kid("y"), Tint::Of(1), known(3));
    let mut p = ring_panel(&kit, b.build().unwrap());
    let ring = p.layout().unwrap().ring.clone().expect("a ring");
    let _ = p.pointer_move(&cx, on_ring(&ring, 0.85, f32::midpoint(ring.outer.0, ring.outer.1)));
    assert_eq!(p.state().list.hover, Some(Piece::Row(RowKey::from("P"))), "a parent's hatched child remainder is the parent's");

    let mut p = ring_panel(&kit, unaccounted(Form::Ring));
    let ring = p.layout().unwrap().ring.clone().expect("a ring");
    let _ = p.pointer_move(&cx, on_ring(&ring, 0.75, ring.outer.0 - kit.styles.breakdown.ring_gap * 0.5));
    assert_eq!(p.state().list.hover, Some(Piece::Rest), "the unaccounted remainder paints across the gap between the rings, and owns it");
}

#[test]
fn a_visible_child_slice_can_be_hovered_with_its_legend_parent_collapsed() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = BreakdownBuilder::ring(10, "Spent", Format::Integer);
    b.whole(known(20)).names_in_ring(false);
    b.part("P", who("First", 0), known(10));
    b.child("P", "a", kid("Alder"), Tint::Of(0), known(6));
    b.child("P", "b", kid("Birch"), Tint::Of(1), known(4));
    b.part("Q", who("Second", 1), known(10));
    b.child("Q", "c", kid("Cedar"), Tint::Of(0), known(6));
    b.child("Q", "d", kid("Dogwood"), Tint::Of(1), known(4));
    let mut p = ring_panel(&kit, b.build().unwrap());
    let l = p.layout().unwrap();
    assert_eq!(l.open, vec![RowKey::from("P")], "the first parent's legend row is open, the second's collapsed");
    let ring = l.ring.clone().expect("a ring");
    let cedar = Piece::Row(RowKey::from(child_key("Q", "c").as_str()));
    let s = ring.slices.iter().find(|s| s.piece == cedar).expect("Cedar's slice is drawn");
    let mid = f32::midpoint(s.a0, s.a1) + std::f32::consts::FRAC_PI_2;
    let at = on_ring(&ring, mid / std::f32::consts::TAU, f32::midpoint(ring.outer.0, ring.outer.1));
    let _ = p.pointer_move(&cx, at);
    assert_eq!(p.tooltip().map(|t| t.title).as_deref(), Some("Cedar"), "the painted child shows its own tooltip with its parent's legend row collapsed");
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.state().list.hover, Some(cedar), "settling keeps the hover on the painted child");
}

#[test]
fn a_ring_name_stays_on_the_slice_its_pointer_target_names() {
    let kit = Kit::new();
    let cx = kit.cx();
    let with = |a: i64, b: i64| {
        let mut m = BreakdownBuilder::ring(10, "Spent", Format::Integer);
        m.whole(known(100)).names_in_ring(true);
        m.part("A", who("Al", 0), known(a));
        m.part("B", who("Bo", 1), known(b));
        m.build().unwrap()
    };
    let names = |l: &BreakdownLayout| -> Vec<(Piece, Point)> {
        let mut found = Vec::new();
        for piece in [Piece::Row(RowKey::from("A")), Piece::Row(RowKey::from("B"))] {
            for n in 0..8u64 {
                let key = scene_marks::Key::of(("breakdown", "arc", n, format!("{piece:?}").as_str())).child("name");
                for m in &l.picture {
                    if let Mark::Text { key: k, origin, text, .. } = m
                        && *k == key
                    {
                        found.push((piece.clone(), Point::new(origin.x + text.width * 0.5, origin.y + (text.descent - text.ascent) * 0.5)));
                    }
                }
            }
        }
        found
    };
    let rest = ring_panel(&kit, with(20, 80));
    assert_eq!(names(rest.layout().unwrap()).len(), 2, "at rest both names fit in their slices");
    let mut p = Panel::<Breakdown>::new(widget_core::FrameContent { title: "Spending".into(), ..widget_core::FrameContent::default() }, widget_core::body::Subject { subject: "spending".into(), things: "parts".into(), loading_label: None, pinned: false }, (1100.0, 340.0));
    p.set_body(widget_core::Body::Picture);
    p.set_model(with(20, 80), Some(with(95, 5)));
    p.rebuild(&cx, Fades::NONE);
    for f in [0.0, 0.25, 0.5, 0.75, 1.0] {
        p.pose(&cx, &Clock::still(f));
        for (piece, at) in names(p.layout().unwrap()) {
            let got = p.pick(at).map(|h| h.target);
            assert_eq!(got, Some(Target::Body(piece.clone())), "at fraction {f}, the name of {piece:?} is painted over the slice the pointer resolves to");
        }
    }
}

#[test]
fn a_mosaic_tile_under_the_pointer_is_the_tile_on_the_screen() {
    let kit = Kit::new();
    let cx = kit.cx();
    let with = |a: i64, b: i64| {
        let mut m = BreakdownBuilder::mosaic(10, "Spent", Format::Integer);
        m.whole(known(100));
        m.part("A", who("Arvenia", 0), known(a));
        m.part("B", who("Belmar", 1), known(b));
        m.build().unwrap()
    };
    let mut p = Panel::<Breakdown>::new(widget_core::FrameContent { title: "Spending".into(), ..widget_core::FrameContent::default() }, widget_core::body::Subject { subject: "spending".into(), things: "parts".into(), loading_label: None, pinned: false }, (640.0, 300.0));
    p.set_body(widget_core::Body::Picture);
    p.set_model(with(30, 70), Some(with(45, 55)));
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.5));
    let a = Piece::Row(RowKey::from("A"));
    let key = scene_marks::Key::of(("breakdown", "tile", format!("{a:?}").as_str()));
    let tile = p.layout().unwrap().picture.iter().find_map(|m| match m {
        Mark::Fill { key: k, rect, .. } if *k == key => Some(*rect),
        _ => None,
    });
    let tile = tile.expect("A's tile");
    let mid = Rect::new(f32::midpoint(tile.from.x0, tile.to.x0), f32::midpoint(tile.from.y0, tile.to.y0), f32::midpoint(tile.from.x1, tile.to.x1), f32::midpoint(tile.from.y1, tile.to.y1));
    let at = if mid.x1 > tile.from.x1 + 1.0 {
        Point::new(f32::midpoint(tile.from.x1, mid.x1), mid.centre().y)
    } else {
        assert!(mid.y1 > tile.from.y1 + 1.0, "A's tile grows: {tile:?}");
        Point::new(mid.centre().x, f32::midpoint(tile.from.y1, mid.y1))
    };
    let _ = p.pointer_move(&cx, at);
    assert_eq!(p.state().list.hover, Some(a), "halfway from 30/70 to 45/55, the point lies in A's tile as drawn");
    let tip = p.tooltip().expect("A's tooltip");
    assert_eq!(tip.anchor, mid, "the tooltip points at A's tile as drawn halfway");
}

fn mosaic_panel() -> Panel<Breakdown> {
    let mut p = Panel::<Breakdown>::new(widget_core::FrameContent { title: "Spending".into(), ..widget_core::FrameContent::default() }, widget_core::body::Subject { subject: "spending".into(), things: "parts".into(), loading_label: None, pinned: false }, (640.0, 300.0));
    p.set_body(widget_core::Body::Picture);
    p
}

fn tile_key(piece: &Piece) -> scene_marks::Key {
    scene_marks::Key::of(("breakdown", "tile", format!("{piece:?}").as_str()))
}

fn fill_of(l: &BreakdownLayout, key: scene_marks::Key) -> Option<scene_marks::Tween<Rect>> {
    l.picture.iter().find_map(|m| match m {
        Mark::Fill { key: k, rect, .. } if *k == key => Some(*rect),
        _ => None,
    })
}

fn mixed(t: scene_marks::Tween<Rect>, f: f32) -> Rect {
    let m = |a: f32, b: f32| a + (b - a) * f;
    Rect::new(m(t.from.x0, t.to.x0), m(t.from.y0, t.to.y0), m(t.from.x1, t.to.x1), m(t.from.y1, t.to.y1))
}

fn holds(outer: Rect, inner: Rect, slack: f32) -> bool {
    inner.x0 >= outer.x0 - slack && inner.y0 >= outer.y0 - slack && inner.x1 <= outer.x1 + slack && inner.y1 <= outer.y1 + slack
}

#[test]
fn a_group_tile_s_children_stay_inside_it_while_it_tweens() {
    let kit = Kit::new();
    let cx = kit.cx();
    let with = |a: i64, b: i64| {
        let mut m = BreakdownBuilder::mosaic(10, "Spent", Format::Integer);
        m.whole(known(100));
        m.part("A", who("Arvenia", 0), known(a));
        m.child("A", "x", kid("Plan X"), Tint::Of(0), known(a / 2));
        m.child("A", "y", kid("Plan Y"), Tint::Of(1), known(a / 3));
        m.part("B", who("Belmar", 1), known(b));
        m.build().unwrap()
    };
    let mut p = mosaic_panel();
    p.set_model(with(60, 40), Some(with(48, 52)));
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap().clone();
    let group = fill_of(&l, tile_key(&Piece::Row(RowKey::from("A")))).expect("A's tile");
    assert_ne!(group.from, group.to, "A's tile tweens");
    let kids: Vec<Piece> = ["x", "y"].iter().map(|k| Piece::Row(RowKey::from(child_key("A", k).as_str()))).collect();
    for f in [0.25, 0.5, 0.75, 1.0] {
        let parent = mixed(group, f);
        for k in &kids {
            let tile = mixed(fill_of(&l, tile_key(k)).expect("the child's tile"), f);
            assert!(holds(parent, tile, 1e-3), "at {f} the child {k:?} is drawn at {tile:?}, outside its group {parent:?}");
        }
        p.pose(&cx, &Clock::still(f));
        let at = mixed(fill_of(&l, tile_key(&kids[0])).unwrap(), f).centre();
        let _ = p.pointer_move(&cx, at);
        assert_eq!(p.state().list.hover.as_ref(), Some(&kids[0]), "at {f} the child drawn under the pointer is the child picked");
    }
}

#[test]
fn a_mosaic_tile_s_labels_and_active_outline_stay_on_the_tile_as_drawn() {
    let kit = Kit::new();
    let cx = kit.cx();
    let with = |a: i64, b: i64| {
        let mut m = BreakdownBuilder::mosaic(10, "Spent", Format::Integer);
        m.whole(known(100));
        m.part("A", who("The Most Serene and Ancient Republic of Arvenia", 0), known(a));
        m.part("B", who("Belmar", 1), known(b));
        m.build().unwrap()
    };
    let a = Piece::Row(RowKey::from("A"));
    let mut state = BreakdownState::default();
    state.list.hover = Some(a.clone());
    let l = Breakdown::layout(&with(45, 55), Some(&with(30, 70)), &state, Rect::new(0.0, 0.0, 640.0, 300.0), &cx);
    let key = tile_key(&a);
    let tile = fill_of(&l, key).expect("A's tile");
    assert_ne!(tile.from, tile.to, "A's tile tweens");
    let both = Rect::new(tile.from.x0.max(tile.to.x0), tile.from.y0.max(tile.to.y0), tile.from.x1.min(tile.to.x1), tile.from.y1.min(tile.to.y1));
    let mut texts = 0;
    for m in &l.picture {
        if let Mark::Text { key: k, origin, text, .. } = m
            && (*k == key.child("name") || *k == key.child("value"))
        {
            texts += 1;
            let drawn = Rect::new(origin.x, origin.y - text.ascent, origin.x + text.width, origin.y + text.descent);
            assert!(holds(both, drawn, 0.5), "A's label {drawn:?} leaves the part of the tile drawn at every fraction {both:?}");
        }
    }
    assert!(texts > 0, "A is labelled");
    let outline: scene_marks::Tween<Rect> = l.picture.iter().find_map(|m| match m {
        Mark::Outline { key: k, rect, .. } if *k == key.child("active") => Some((*rect).into()),
        _ => None,
    }).expect("the hovered tile's outline");
    assert_eq!(outline, tile, "the active outline moves with its tile");

    let mut m = BreakdownBuilder::mosaic(10, "Controlled", Format::Integer);
    m.whole(known(100));
    m.part("A", who("Arvenia", 0), known(92));
    m.part("H", who("Held by no country", 1), known(8));
    let l = Breakdown::layout(&m.build().unwrap(), None, &BreakdownState::default(), Rect::new(0.0, 0.0, 640.0, 300.0), &cx);
    let key = tile_key(&Piece::Row(RowKey::from("H")));
    let narrow = fill_of(&l, key).expect("H's tile").from;
    assert!(narrow.width() < 56.0, "a tile narrower than a whole label: {narrow:?}");
    let name = l.picture.iter().find_map(|m| match m {
        Mark::Text { key: k, text, .. } if *k == key.child("name") => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()),
        _ => None,
    });
    let name = name.expect("a narrow tile keeps its name, shortened as any label that does not fit");
    assert!(name.starts_with('H') && name.ends_with('\u{2026}') && name.chars().count() > 1, "shortened at its end, never a bare ellipsis: {name:?}");
}

#[test]
fn the_not_known_tile_resolves_to_the_whole() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut m = BreakdownBuilder::mosaic(10, "Spent", Format::Integer);
    m.whole(known(100));
    m.part("A", who("Arvenia", 0), known(30));
    m.part("B", who("Belmar", 1), Value::Pending(reason("Belmar's spending is still being read.")));
    let mut p = mosaic_panel();
    p.set_model(m.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    let tile = fill_of(p.layout().unwrap(), scene_marks::Key::of(("breakdown", "tile", "not known"))).expect("the not known tile");
    let _ = p.pointer_move(&cx, tile.from.centre());
    assert_eq!(p.state().list.hover, Some(Piece::Whole), "the hatched tile belongs to the whole it leaves unsplit");
    assert!(p.tooltip().is_some(), "and says so");
}

#[test]
fn the_unsplit_mosaic_hatch_resolves_to_the_whole() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut m = BreakdownBuilder::mosaic(10, "Spent", Format::Integer);
    m.whole(known(40));
    let mut p = mosaic_panel();
    p.set_model(m.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    let hatch = fill_of(p.layout().unwrap(), scene_marks::Key::of(("breakdown", "unsplit", "ground"))).expect("the unsplit whole is hatched");
    let _ = p.pointer_move(&cx, hatch.from.centre());
    assert_eq!(p.state().list.hover, Some(Piece::Whole), "the hatch over the unsplit whole is the whole's");
    let tip = p.tooltip().expect("the whole's tooltip");
    assert!(tip.rows.iter().any(|r| matches!(&r.value, TipValue::NotRecorded(why) if why == crate::UNSPLIT)), "and it says why the whole is not split: {:?}", tip.rows);
}

#[test]
fn ring_picking_and_membership_do_not_scan_the_data() {
    let kit = Kit::new();
    let cx = kit.cx();
    let cost = |n: usize| {
        let mut b = BreakdownBuilder::ring(1, "Lost", Format::Integer);
        let big = 10_000;
        b.whole(known(big + n as i64 - 1));
        for i in 0..n - 1 {
            b.part(&format!("p{i:04}"), who(&format!("Country {i}"), (i % 20) as u8), known(1));
        }
        b.part("last", who("Last", 3), known(big));
        let mut p = ring_panel(&kit, b.build().unwrap());
        let ring = p.layout().unwrap().ring.clone().expect("a ring");
        let r = f32::midpoint(ring.inner.0, ring.inner.1);
        let _ = p.pointer_move(&cx, on_ring(&ring, 0.5, r));
        p.rebuild(&cx, Fades::NONE);
        p.pose(&cx, &Clock::still(0.0));
        assert_eq!(p.state().list.hover, Some(Piece::Row(RowKey::from("last"))), "the last part's slice is hovered");
        crate::work::take(&crate::work::VISITS);
        let _ = p.pointer_move(&cx, on_ring(&ring, 0.6, r));
        assert_eq!(p.state().list.hover, Some(Piece::Row(RowKey::from("last"))), "the second move stays on the same slice");
        crate::work::take(&crate::work::VISITS)
    };
    let (small, large) = (cost(15), cost(1500));
    assert_eq!(large, small, "a move on a ring of 1,500 parts examines no more entries than on a ring of 15");
}


fn collapsed_segments() -> Valid<BreakdownModel> {
    let mut b = BreakdownBuilder::parts(1, "Spent", Format::Integer);
    b.whole(known(10));
    b.part("P", who("Parent", 0), known(10));
    b.child("P", "x", kid("x"), Tint::Of(0), known(6));
    b.child("P", "y", kid("y"), Tint::Of(1), known(4));
    b.build().unwrap()
}

const NARROW: (f32, f32) = (300.0, 260.0);

fn narrow_panel(kit: &Kit, model: Valid<BreakdownModel>) -> Panel<Breakdown> {
    let cx = kit.cx();
    let mut p = Panel::<Breakdown>::new(widget_core::FrameContent { title: "Spending".into(), ..widget_core::FrameContent::default() }, widget_core::body::Subject { subject: "spending".into(), things: "parts".into(), loading_label: None, pinned: false }, NARROW);
    p.set_body(widget_core::Body::Picture);
    p.set_model(model, None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    p
}

fn segment_at(p: &Panel<Breakdown>) -> (Point, Piece) {
    let list = p.layout().unwrap().list.clone().expect("a parts list");
    let row = list.rows.iter().find(|r| r.piece == Piece::Row(RowKey::from("P"))).expect("P's row");
    let (piece, rect) = areas(&row.marks).find(|(piece, _)| **piece != row.piece).map(|(piece, rect)| (piece.clone(), rect)).expect("a collapsed part draws a segment");
    (rect.translate(0.0, list.rect.y0 + row.top - list.scroll).centre(), piece)
}

#[test]
fn a_resting_pointer_on_a_collapsed_parts_segment_settles_once() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = narrow_panel(&kit, collapsed_segments());
    let (at, segment) = segment_at(&p);
    let _ = p.pointer_move(&cx, at);
    assert_eq!(p.state().list.hover, Some(segment.clone()), "the segment under the pointer is hovered");
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    assert_eq!(p.state().list.hover, Some(segment), "the hover survives its rebuild");
    assert!(!p.rebuild(&cx, Fades::NONE), "a resting pointer does not make the panel rebuild again");
}

#[test]
fn an_unchanged_step_after_resting_on_a_collapsed_parts_segment_keeps_every_group() {
    let kit = Kit::new();
    let (at, _) = segment_at(&narrow_panel(&kit, collapsed_segments()));
    let refused = refused();
    let check = kit_of(&kit, &summary, &refused, 0);
    let steps = vec![step(collapsed_segments(), None, NARROW, vec![Poke::Move(at)])];
    assert_eq!(widget_core::testing::kept_matches_full(&check, &steps).map(|_| ()), Ok(()));
}

#[test]
fn adding_a_partial_part_realigns_kept_list_values() {
    let kit = Kit::new();
    let refused = refused();
    let check = kit_of(&kit, &summary, &refused, 0);
    for form in [Form::Parts, Form::Ring] {
        let mut a = BreakdownBuilder::new(1, form, "Spent", Format::Integer);
        a.whole(known(1));
        a.part("p0", who("Alpha", 0), known(163));
        a.part("p1", who("Beta", 1), known(644));
        let mut b = BreakdownBuilder::new(2, form, "Spent", Format::Integer);
        b.whole(known(1));
        b.part("p0", who("Alpha", 0), known(163));
        b.part("p1", who("Beta", 1), known(644));
        b.part("p2", who("Gamma", 2), partial(1, "One hour was not read."));
        let steps = vec![step(a.build().unwrap(), None, (700.0, 300.0), Vec::new()), step(b.build().unwrap(), None, (700.0, 300.0), Vec::new())];
        assert_eq!(widget_core::testing::kept_matches_full(&check, &steps).map(|_| ()), Ok(()), "{form:?}");
    }
}

#[test]
fn parts_list_reclaims_value_slack_and_switches_country_group_to_tags_on_overflow() {
    let kit = Kit::new();
    let uk = "United Kingdom";
    let long = "Democratic Republic of the Very Long Federation Name";
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Controlled", Format::Integer);
    b.whole(known(240)).unit("states");
    b.part("ENG#1", who(uk, 0), known(86)).country("ENG");
    let fitting = b.build().unwrap();

    let d = draw(&kit, &fitting, None, &BreakdownState::default(), Rect::new(0.0, 0.0, 408.0, 260.0));
    let list = d.layout.list.as_ref().expect("parts list");
    let (name_w, _bar_w, value_w, _share_w) = list.columns;
    assert!(value_w < kit.styles.breakdown.parts_value_width, "short integer values should yield slack: {value_w}");
    assert!(name_w > 110.0, "name column should expand into reclaimed slack: {name_w}");
    assert!(!list.use_tags, "when every country fits, keep full names");
    let uk_row = list.rows.iter().find(|r| r.piece == Piece::Row(RowKey::from("ENG#1"))).unwrap();
    let uk_name: String = uk_row
        .marks
        .iter()
        .find_map(|mk| match mk {
            Mark::Text { key, text, .. } if *key == uk_row.group.child("name") => {
                Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect())
            }
            _ => None,
        })
        .expect("uk name drawn");
    assert_eq!(uk_name, uk, "United Kingdom should fit unclipped");

    let mut b2 = BreakdownBuilder::new(1, Form::Parts, "Controlled", Format::Integer);
    b2.whole(known(240)).unit("states");
    b2.part("ENG#1", who(uk, 0), known(86)).country("ENG");
    b2.part("DRC#2", who(long, 1), known(35)).country("DRC");
    b2.part("unheld", who("Extraordinarily Long Untagged Category Name", 2), known(15));
    let overflow = b2.build().unwrap();

    let mut far = BreakdownBuilder::new(1, Form::Parts, "Controlled", Format::Integer);
    far.whole(known(2400)).unit("states");
    for i in 0..40 {
        far.part(&format!("C{i:02}#{i}"), who(&format!("Land {i}"), 0), known(100 - i64::from(i))).country(&format!("C{i:02}"));
    }
    far.part("DRC#99", who(long, 1), known(1)).country("DRC");
    let far = far.build().unwrap();
    let top = draw(&kit, &far, None, &BreakdownState::default(), Rect::new(0.0, 0.0, 408.0, 260.0));
    assert!(!top.layout.list.as_ref().expect("parts list").use_tags, "a long name far below the rows in view does not switch the names in view to tags");

    let d2 = draw(&kit, &overflow, None, &BreakdownState::default(), Rect::new(0.0, 0.0, 408.0, 260.0));
    let list2 = d2.layout.list.as_ref().expect("parts list");
    assert!(list2.use_tags, "overflowing country triggers group tag fallback");
    let shown_of = |key: &str| -> Option<String> {
        let row = list2.rows.iter().find(|r| r.piece == Piece::Row(RowKey::from(key))).unwrap();
        row.marks.iter().find_map(|mk| match mk {
            Mark::Text { key: mk_key, text, .. } if *mk_key == row.group.child("name") => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
            _ => None,
        })
    };
    let drawn_of = |key: &str| shown_of(key).expect("name drawn");
    assert_eq!(drawn_of("ENG#1"), "ENG", "group switches all tagged countries to tags");
    assert_eq!(drawn_of("DRC#2"), "DRC", "overflowing country draws tag, never ellipsis");
    let unheld = "Extraordinarily Long Untagged Category Name";
    assert!(
        shown_of("unheld").is_none_or(|d| d.strip_suffix('\u{2026}').is_some_and(|cut| unheld.strip_prefix(cut).is_some_and(|rest| rest.starts_with(' ')))),
        "an untagged part is cut after a whole word, or left to its hover: {:?}",
        shown_of("unheld")
    );

    let node = d2
        .scene
        .semantics()
        .into_iter()
        .find(|n| n.role == Role::ListItem && n.name == long)
        .expect("full country name is accessible name");
    assert_eq!(node.name, long);
    let tip = crate::tooltip(&overflow, &d2.layout, &Piece::Row(RowKey::from("DRC#2"))).unwrap();
    assert_eq!(tip.title, long);
}

#[test]
fn a_breakdown_with_a_zero_whole_and_no_part_above_zero_says_its_empty_sentence() {
    let kit = Kit::new();
    for form in [Form::Ring, Form::Mosaic, Form::Parts] {
        for parts in [false, true] {
            let mut b = BreakdownBuilder::new(1, form, "Used", Format::Integer);
            b.whole(known(0)).unit("IC");
            if parts {
                b.part("a", who("Dockyards", 0), known(0));
            }
            let m = b.build().unwrap();
            let d = draw(&kit, &m, None, &BreakdownState::default(), Rect::new(0.0, 0.0, 400.0, 260.0));
            let nodes = d.scene.semantics();
            assert!(nodes.iter().any(|n| n.role == Role::Status && n.name == widget_core::body::NOTHING_SHOWN), "{form:?} parts {parts}: {nodes:?}");
            assert!(d.layout.ring.is_none() && d.layout.list.is_none(), "{form:?} parts {parts}: the sentence is all that is laid out");
            assert!(nodes.iter().all(|n| !n.name.contains("0 IC") && !n.name.contains("drawn to scale")), "{form:?} parts {parts}: {nodes:?}");
        }
    }
}
