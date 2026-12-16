use std::sync::Arc;

use proptest::prelude::*;
use scene_marks::{Fades, Patch, Point, Rect, Role, Scene};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use widget_core::model::{Cell, Codec, Column, Model, RowKey, Table, Valid};
use widget_core::testing::{Expected, KeptKit, MonoMeasure, Names, Poke, Refused, Step, expected_facts_hold, kept_matches_full};
use widget_core::tooltip::TipValue;
use widget_core::value::{Bound, Reason, Text};
use widget_core::{Art, ArtAtlas, Body, Clock, Ctx, Family, Fixed, Format, FrameContent, NumberFormat, Out, Panel, Picture, Pose, Shown, Target, TextValue, Value};

use crate::meter::facts::{BOUND_BELOW, FLAT_TRACK, NO_TRACK, Reached, UNSURE, compose};
use crate::meter::row::{Columns, Presence, figure_width, place};
use crate::meter::{BuildError, Cols, Figure, MeterBuilder, MeterLayout, MeterModel, MeterState, MeterTarget, Meters, Who, col};

struct Kit {
    tokens: Tokens,
    styles: FamilyStyles,
    text: MonoMeasure,
}

impl Kit {
    fn new() -> Self {
        widget_frame::install();
        Self::of(Mode::Dark)
    }

    fn shared() -> &'static Self {
        static KIT: std::sync::OnceLock<Kit> = std::sync::OnceLock::new();
        KIT.get_or_init(Self::new)
    }

    fn of(mode: Mode) -> Self {
        Kit { tokens: Tokens::resolve(Theme::built_in(mode), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
    }

    fn cx(&self) -> Ctx<'_> {
        Ctx::new(&self.tokens, &self.styles, &self.text, 0)
    }
}

fn v(m: MeterModel) -> Valid<MeterModel> {
    Valid::new(m).unwrap()
}

fn known(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn reason(r: &str) -> Reason {
    Reason::new(r).unwrap()
}

fn text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).unwrap())
}

fn partial(v: i64) -> Value {
    Value::partial(Fixed::integer(i128::from(v)), reason("2 days unread"), Bound::Partial)
}

fn at_least(v: i64) -> Value {
    Value::partial(Fixed::integer(i128::from(v)), reason("3 days unread"), Bound::AtLeast)
}

fn unread() -> Value {
    Value::NotRecorded(reason("Autonomy is not recorded at this hour"))
}

fn one(value: Value, max: Value) -> MeterModel {
    let mut b = MeterBuilder::new(10, "Progress", Format::Integer);
    b.meter("r", Who::named("Rail lines"), value, max);
    b.build().unwrap().into_model()
}

struct Drawn {
    layout: MeterLayout,
    scene: Scene,
    picture: Picture<MeterTarget>,
    patch: Patch,
}

fn draw_with(kit: &Kit, cx: &Ctx<'_>, model: &MeterModel, next: Option<&MeterModel>, state: &MeterState, body: Rect) -> Drawn {
    let layout = Meters::layout(model, next, state, body, cx);
    let mut out = Out::new();
    Meters::marks(model, &layout, state, cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    Pose::new().apply(&picture, &Clock::still(0.0), &kit.tokens, &mut scene);
    let patch = scene.patch();
    Drawn { layout, scene, picture, patch }
}

fn draw(kit: &Kit, model: &MeterModel, w: f32, h: f32) -> Drawn {
    draw_with(kit, &kit.cx(), model, None, &MeterState::default(), Rect::new(0.0, 0.0, w, h))
}

fn reading(m: &MeterModel, l: &MeterLayout, key: &str) -> Vec<(String, Shown)> {
    let mut d: Vec<(String, Shown)> = Meters::drawn(m, l).into_iter().filter(|d| &*d.subject == key).map(|d| (d.fact, d.shown)).collect();
    d.sort();
    d
}

fn shown_as(m: &MeterModel, l: &MeterLayout, key: &str, fact: &str) -> Option<Shown> {
    reading(m, l, key).into_iter().find(|(f, _)| f == fact).map(|(_, s)| s)
}

fn placed<'a>(l: &'a MeterLayout, key: &str) -> &'a crate::meter::Placed {
    l.placed(&RowKey::from(key)).expect("row placed")
}

#[test]
fn the_builder_refuses_what_it_cannot_draw_by_name() {
    let mut b = MeterBuilder::new(1, "Progress", Format::Integer);
    b.meter("a", Who::named("A"), known(1), known(2));
    b.meter("a", Who::named("B"), known(1), known(2));
    assert_eq!(b.build().unwrap_err(), BuildError::DuplicateKey(RowKey::from("a")).into());
    let mut b = MeterBuilder::new(1, "Progress", Format::Integer);
    b.section("a", text("Heading"));
    b.meter("a", Who::named("A"), known(1), known(2));
    let refused = b.build().unwrap_err();
    assert_eq!(refused.row, Some(RowKey::from("a")), "{refused}");
}

fn table_of(m: &MeterModel, edit: impl FnOnce(&mut Vec<Column>, &mut Vec<(RowKey, Vec<Cell>)>)) -> MeterModel {
    let mut columns = m.rows.columns().to_vec();
    let mut rows: Vec<(RowKey, Vec<Cell>)> = m.rows.rows().iter().map(|r| (r.key.clone(), r.cells.to_vec())).collect();
    edit(&mut columns, &mut rows);
    let mut t = Table::new(columns);
    for (k, cells) in rows {
        t.push(k, cells).unwrap();
    }
    MeterModel { hour: m.hour, spec: m.spec.clone(), rows: t }
}

fn refused_models() -> Vec<(&'static str, MeterModel, Option<&'static str>, Option<&'static str>, &'static str)> {
    let mut b = MeterBuilder::new(1, "Mastery", Format::Integer);
    b.section("land", text("Land"));
    b.meter("armour", Who::named("Armour"), known(124), known(200)).threshold(known(50), Some(text("Breakthrough")));
    let base = b.build().unwrap().into_model();
    let at = |m: &MeterModel, k: &str| m.rows.column(k).unwrap();
    let value = at(&base, col::VALUE);
    let art = at(&base, col::ART);
    let note = at(&base, col::NOTE);
    let tick = at(&base, &col::tick_label(0));
    vec![
        ("a meter row without its reading", table_of(&base, |_, rows| rows[1].1[value] = Cell::Empty), Some("armour"), None, "holds no reading"),
        ("a heading that carries a reading", table_of(&base, |_, rows| rows[0].1[value] = Cell::Value(known(3))), Some("land"), Some(col::VALUE), "a heading carries no meter"),
        ("a value where a picture belongs", table_of(&base, |_, rows| rows[1].1[art] = Cell::Value(known(3))), Some("armour"), Some(col::ART), "cell of the wrong kind"),
        ("no note column", table_of(&base, |cols, rows| {
            cols.remove(note);
            for r in rows.iter_mut() {
                r.1.remove(note);
            }
        }), None, Some(col::NOTE), "meters need the column"),
        ("a threshold label without its position", table_of(&base, |cols, rows| {
            cols.remove(tick - 1);
            for r in rows.iter_mut() {
                r.1.remove(tick - 1);
            }
        }), None, Some("tick:0:label"), "has no partner"),
    ]
}

fn base() -> Valid<MeterModel> {
    let mut b = MeterBuilder::new(1, "Mastery", Format::Integer);
    b.section("land", text("Land"));
    b.meter("armour", Who::named("Armour"), known(124), known(200)).threshold(known(50), Some(text("Breakthrough")));
    b.build().unwrap()
}

pub fn refused() -> Vec<Refused<MeterModel>> {
    let from = base();
    let mut all = Vec::new();
    for (_, m, row, column, rule) in refused_models() {
        let names = Names { row, column, rule };
        all.push(Refused::Bytes { bytes: m.to_bytes(), names: Names { row, column, rule } });
        all.push(Refused::Delta { from: from.clone(), delta: from.diff(&m), names });
    }
    all
}

#[test]
fn every_rule_refuses_its_bytes_and_its_delta_by_name_and_leaves_the_model_unchanged() {
    for (what, m, row, column, rule) in refused_models() {
        let r = m.check().expect_err(what);
        assert_eq!((r.row.as_ref().map(RowKey::as_str), r.column.as_deref()), (row, column), "{what}: {r}");
        assert!(r.rule.contains(rule), "{what}: {r}");
        assert!(matches!(Valid::<MeterModel>::read(&m.to_bytes()), Err(widget_core::model::CodecError::Refused(_))), "{what}: decoding refuses it");
        let start = base();
        let mut held = start.clone();
        let d = start.diff(&m);
        match held.apply(&d) {
            Err(widget_core::model::DeltaError::Refused(r)) => {
                assert_eq!((r.row.as_ref().map(RowKey::as_str), r.column.as_deref()), (row, column), "{what}: the delta is refused as {r}");
                assert!(r.rule.contains(rule), "{what}: {r}");
            }
            other => panic!("{what}: the delta is not refused by name: {other:?}"),
        }
        assert_eq!(held, start, "{what}: a refused delta changes nothing");
    }
}

#[test]
fn a_lower_bound_fills_its_recorded_part_and_draws_its_figure_and_a_plus() {
    let m = one(at_least(30), known(100));
    let t = &m.rows;
    let f = compose(t, &Cols::of(t), &m.spec.0, 0);
    assert!(matches!(f.fill, Value::Partial { bound: Bound::AtLeast, .. }), "{:?}", f.fill);
    assert_eq!(f.printed().drawn, "30+");
    let kit = Kit::new();
    let d = draw(&kit, &m, 480.0, 120.0);
    assert_eq!(shown_as(&m, &d.layout, "r", "fill"), Some(Shown::Exact));
    assert_eq!(shown_as(&m, &d.layout, "r", "value"), Some(Shown::Exact));
    let r = &placed(&d.layout, "r").row.spoken;
    assert_eq!(r.printed, "30+", "the node prints what the shared fact prints");
    assert!(!r.spoken.contains("3 days unread"), "and never speaks the reason: {}", r.spoken);
    let tip = crate::meter::tooltip(&m, &d.layout, &MeterTarget::Row(RowKey::from("r"))).unwrap();
    assert!(tip.rows.iter().any(|row| row.value == TipValue::Figure("30+".into())), "{:?}", tip.rows);
    let track = |d: &Drawn| placed(&d.layout, "r").row.marks.iter().find_map(|mk| if let crate::meter::row::Mark::Track { rect, .. } = mk { Some(rect.height()) } else { None });
    let open = draw_with(&kit, &kit.cx(), &m, None, &MeterState { every: true, ..MeterState::default() }, Rect::new(0.0, 0.0, 480.0, 120.0));
    assert_eq!((track(&d), track(&open)), (Some(kit.styles.meter.track_height), Some(kit.styles.meter.track_open_height)), "an expanded meter draws its track at the open thickness, so it reads as a bar on a large plate rather than a hairline");
}

#[test]
fn a_missing_reading_lays_its_track_on_the_missing_ground_and_prints_a_dash() {
    let kit = Kit::new();
    let m = one(unread(), known(100));
    let d = draw(&kit, &m, 480.0, 120.0);
    assert_eq!(shown_as(&m, &d.layout, "r", "value"), Some(Shown::Missing));
    assert_eq!(shown_as(&m, &d.layout, "r", "fill"), Some(Shown::Missing));
    let p = placed(&d.layout, "r");
    assert!(!p.row.spoken.printed.chars().any(|c| c.is_ascii_digit()), "{}", p.row.spoken.printed);
    assert!(!p.row.spoken.printed.contains('\u{2014}') && !p.row.spoken.spoken.contains('\u{2014}') && !p.row.spoken.spoken.to_lowercase().contains("not recorded"), "{}", p.row.spoken.spoken);
    let cx = kit.cx();
    assert!(p.row.marks.iter().any(|mk| matches!(mk, crate::meter::row::Mark::Track { ink, .. } if *ink == cx.ink(cx.styles.missing.hatch_ground))), "a missing value's track lies on the neutral missing ground, never an empty track that reads as zero");
    assert!(!p.row.marks.iter().any(|mk| matches!(mk, crate::meter::row::Mark::Fill { .. })), "and draws no fill");
    let pending = one(Value::Pending(reason("Loading hour 12")), known(100));
    let d = draw(&kit, &pending, 480.0, 120.0);
    assert!(placed(&d.layout, "r").row.marks.iter().any(|mk| matches!(mk, crate::meter::row::Mark::Track { ink, .. } if *ink == cx.ink(cx.styles.meter.track))), "a value still loading keeps the plain track");
    let not_applicable = one(Value::NotApplicable(reason("No subdoctrine chosen")), known(100));
    let d = draw(&kit, &not_applicable, 480.0, 120.0);
    assert_eq!(shown_as(&not_applicable, &d.layout, "r", "value"), Some(Shown::Withheld));
    assert_eq!(shown_as(&not_applicable, &d.layout, "r", "fill"), None, "a meter that does not apply draws no track");
}

#[test]
fn progress_past_its_maximum_fills_the_track_and_says_the_exact_figure() {
    let kit = Kit::new();
    let percent = Format::Number(NumberFormat::new(2).percent(widget_core::Percent::Fraction));
    let mut b = MeterBuilder::new(1, "Progress", percent);
    b.meter("r", Who::named("Basic machine tools"), Value::known(Fixed::new(10003, 4).unwrap()), Value::known(Fixed::integer(1)));
    let m = b.build().unwrap().into_model();
    let f = compose(&m.rows, &Cols::of(&m.rows), &m.spec.0, 0);
    assert_eq!(f.printed().drawn, "100.03%");
    assert_eq!(crate::meter::facts::fraction(&f.fill), Some(1.0), "only geometry clamps");
    let d = draw(&kit, &m, 480.0, 120.0);
    assert_eq!(shown_as(&m, &d.layout, "r", "fill"), Some(Shown::Exact));
    assert!(placed(&d.layout, "r").row.spoken.spoken.contains("100.03%"));
}

#[test]
fn a_track_without_its_extent_withholds_the_fill_and_keeps_the_reading() {
    let missing = one(known(40), unread());
    let f = compose(&missing.rows, &Cols::of(&missing.rows), &missing.spec.0, 0);
    assert_eq!(f.fill, Value::NotRecorded(reason(NO_TRACK)));
    assert_eq!(f.printed().drawn, "40");
    let kit = Kit::new();
    let cx = kit.cx();
    let track_ink = |m: &MeterModel| {
        let d = draw(&kit, m, 480.0, 120.0);
        let p = placed(&d.layout, "r");
        assert!(!p.row.marks.iter().any(|mk| matches!(mk, crate::meter::row::Mark::Fill { .. })), "a withheld fill draws no fill");
        p.row.marks.iter().find_map(|mk| if let crate::meter::row::Mark::Track { ink, .. } = mk { Some(*ink) } else { None }).expect("track")
    };
    assert_eq!(track_ink(&missing), cx.ink(cx.styles.missing.hatch_ground), "a fill withheld for an unknown extent lies on the neutral missing ground, never an empty track that reads as zero");
    let flat = one(known(40), Value::Zero);
    let f = compose(&flat.rows, &Cols::of(&flat.rows), &flat.spec.0, 0);
    assert_eq!(f.fill, Value::NotApplicable(reason(FLAT_TRACK)));
    assert!(!f.speech().contains(FLAT_TRACK), "the reason is never spoken: {}", f.speech());
    let d = draw(&kit, &flat, 480.0, 120.0);
    assert_eq!(shown_as(&flat, &d.layout, "r", "fill"), Some(Shown::Withheld));
    assert_eq!(shown_as(&flat, &d.layout, "r", "value"), Some(Shown::Exact));
    assert_eq!(track_ink(&flat), cx.ink(cx.styles.meter.track), "a flat track is known, so it stays the plain track");
}

#[test]
fn a_threshold_is_reached_only_when_the_reading_proves_it() {
    let cases = [
        (known(60), known(50), Reached::Yes),
        (known(40), known(50), Reached::No),
        (at_least(60), known(50), Reached::Yes),
        (at_least(40), known(50), Reached::Unknown(reason(BOUND_BELOW))),
        (partial(60), known(50), Reached::Unknown(reason(UNSURE))),
        (known(60), partial(50), Reached::Unknown(reason("2 days unread"))),
    ];
    for (value, at, want) in cases {
        let mut b = MeterBuilder::new(1, "Mastery", Format::Integer);
        b.meter("r", Who::named("Armour"), value.clone(), known(100)).threshold(at.clone(), Some(text("Blitz")));
        let m = b.build().unwrap().into_model();
        let f = compose(&m.rows, &Cols::of(&m.rows), &m.spec.0, 0);
        assert_eq!(f.ticks[0].reached, want, "{value:?} against {at:?}");
    }
}

#[test]
fn a_figure_of_its_maximum_names_both_and_marks_an_unknown_maximum() {
    let mut b = MeterBuilder::new(1, "Mastery", Format::Integer);
    b.figure(Figure::OfMax);
    b.meter("a", Who::named("Armoured spearhead"), known(124), known(200));
    b.meter("b", Who::named("Drop assault"), known(12), unread());
    let m = b.build().unwrap().into_model();
    let cols = Cols::of(&m.rows);
    let a = compose(&m.rows, &cols, &m.spec.0, 0).printed();
    assert_eq!((a.drawn.as_str(), a.shown), ("124 / 200", Shown::Exact));
    let b = compose(&m.rows, &cols, &m.spec.0, 1).printed();
    assert_eq!((b.drawn.as_str(), b.shown), ("12", Shown::Exact), "an unknown maximum is left out, never a dash");
    assert_eq!(b.spoken, "12", "a figure whose maximum is not recorded is not spoken as a fraction; the dash marks the maximum where it is drawn");
}

fn doctrine() -> MeterModel {
    let mut b = MeterBuilder::new(61_320_100, "Mastery", Format::Integer);
    b.figure(Figure::OfMax).note_label("A day");
    b.section("land", text("Land \u{b7} Mobile Warfare"));
    b.meter("land|0", Who::named("Armored Spearhead"), known(124), known(200))
        .sub(text("Step 3 of 3 \u{b7} Modern Blitzkrieg"))
        .note(text("+1.5 a day"))
        .threshold(known(50), Some(text("Breakthrough")))
        .threshold(known(100), Some(text("Blitz")))
        .threshold(known(200), Some(text("Modern Blitzkrieg")))
        .fact("Units\u{2019} daily gain", text("+1.2 a day"))
        .fact("Completed subdoctrines", text("Mobile Infantry"))
        .detail("doctrine:armored_spearhead");
    b.meter("land|1", Who::named("No subdoctrine chosen"), Value::NotApplicable(reason("No subdoctrine is chosen on this track.")), Value::NotApplicable(reason("No subdoctrine is chosen on this track."))).note(text("20 banked"))
        .fact("Completed subdoctrines", text("Mobile Infantry"));
    b.section("orbital", text("Orbital Warfare"));
    b.meter("orbital|0", Who::named("Drop Assault"), Value::NotRecorded(reason("Doctrine mastery not recorded")), known(100)).threshold(known(100), Some(text("Shock Drop")));
    b.build().unwrap().into_model()
}

#[test]
fn doctrine_mastery_ports_its_thresholds_figures_and_missing_mastery() {
    let kit = Kit::new();
    let m = doctrine();
    let d = draw(&kit, &m, 640.0, 320.0);
    let armour = placed(&d.layout, "land|0");
    assert_eq!(armour.row.spoken.printed, "124 / 200");
    let ticks: Vec<_> = reading(&m, &d.layout, "land|0").into_iter().filter(|(f, _)| f.starts_with("threshold")).collect();
    assert_eq!(ticks.len(), 2, "the two thresholds inside the track are drawn; the one at its end is the end: {ticks:?}");
    for said in ["Breakthrough at 50, reached", "Blitz at 100, reached", "Modern Blitzkrieg at 200, not reached", "+1.5 a day", "Step 3 of 3"] {
        assert!(armour.row.spoken.spoken.contains(said), "{said} in {}", armour.row.spoken.spoken);
    }
    assert_eq!(shown_as(&m, &d.layout, "land|1", "fill"), None, "no subdoctrine: no track");
    assert_eq!(shown_as(&m, &d.layout, "orbital|0", "value"), Some(Shown::Missing));
    assert_eq!(shown_as(&m, &d.layout, "land|0", "note"), Some(Shown::Exact), "the note column shows at 640 wide");
    let narrow = draw(&kit, &m, 400.0, 320.0);
    assert_eq!(shown_as(&m, &narrow.layout, "land|0", "note"), None, "and gives way when narrow");
    assert_eq!(shown_as(&m, &narrow.layout, "land|1", "note"), Some(Shown::Exact), "an idle meter has room for its banked amount in place of the unused track");
    let tip = crate::meter::tooltip(&m, &d.layout, &MeterTarget::Row(RowKey::from("land|0"))).unwrap();
    assert_eq!(tip.title, "Armored Spearhead");
    assert_eq!(tip.rows.first().map(|r| (r.label.as_str(), r.value.clone())), Some(("Mastery", TipValue::Figure("124 / 200".into()))), "the reading and its ceiling are one row, as the meter prints them: {:?}", tip.rows);
    assert!(!tip.rows.iter().any(|r| r.label == "Full track"), "the ceiling is said once: {:?}", tip.rows);
    assert!(tip.rows.iter().any(|r| r.label == "Blitz" && r.value == TipValue::Figure("100, reached".into())), "{:?}", tip.rows);
    assert!(tip.rows.iter().any(|r| r.label == "A day" && r.value == TipValue::Text("+1.5 a day".into())), "{:?}", tip.rows);
    assert!(tip.rows.iter().any(|r| r.label == "Units\u{2019} daily gain" && r.value == TipValue::Text("+1.2 a day".into())), "{:?}", tip.rows);
    assert!(tip.rows.iter().any(|r| r.label == "Completed subdoctrines" && r.value == TipValue::Text("Mobile Infantry".into())), "{:?}", tip.rows);
    assert!(armour.row.spoken.spoken.contains("+1.2 a day"), "{}", armour.row.spoken.spoken);
    let facts: Vec<_> = m.rows.columns().iter().filter(|c| c.key.starts_with(col::FACT)).map(|c| (c.key.to_string(), c.label.to_string())).collect();
    let want = [("fact:0", "Units\u{2019} daily gain"), ("fact:1", "Completed subdoctrines")].map(|(k, l)| (k.to_owned(), l.to_owned()));
    assert_eq!(facts, want, "one column per label, in first-seen order");
    let orbital = crate::meter::tooltip(&m, &d.layout, &MeterTarget::Row(RowKey::from("orbital|0"))).unwrap();
    assert!(!orbital.rows.iter().any(|r| r.label == "Completed subdoctrines"), "a meter without the fact shows no row: {:?}", orbital.rows);
    let unseen: Vec<String> = tip.lines().iter().map(|r| r.label.clone()).collect();
    assert!(!unseen.iter().any(|l| ["Mastery", "Breakthrough", "Blitz", "A day"].contains(&l.as_str())), "the figure, the note and each tick drawn on the track are already on the row: {unseen:?}");
    assert!(unseen.iter().any(|l| l == "Modern Blitzkrieg"), "a threshold at the track's end is not drawn as a tick, so the card still says it: {unseen:?}");
}

#[test]
fn hovering_a_row_whose_card_only_repeats_it_shows_no_card() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = |fact: bool| {
        let mut b = MeterBuilder::new(1, "Mastery", Format::Integer);
        b.figure(Figure::OfMax);
        let m = b.meter("armour", Who::named("Armour"), known(124), known(200)).threshold(known(100), Some(text("Blitz")));
        if fact {
            let _ = m.fact("Origin", text("Imported"));
        }
        b.build().unwrap()
    };
    for (fact, card) in [(false, false), (true, true)] {
        let mut p = panel((600.0, 200.0));
        p.set_model(model(fact), None);
        p.rebuild(&cx, Fades::NONE);
        let armour = MeterTarget::Row(RowKey::from("armour"));
        let at = (0..200).map(|y| Point::new(300.0, y as f32 + 0.5)).find(|&at| p.pick(at).is_some_and(|h| h.target == Target::Body(armour.clone()))).expect("Armour is drawn");
        let _ = p.pointer_move(&cx, at);
        assert_eq!(p.tooltip().is_some(), card, "with a fact the row does not draw: {fact}; a card that only repeats the name, figure and tick shows nothing");
    }
}

#[test]
fn headings_are_fold_stops_and_activating_a_meter_opens_its_detail() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = doctrine();
    let mut p = panel((640.0, 320.0));
    p.set_model(v(m), None);
    p.rebuild(&cx, Fades::NONE);
    let key = |p: &mut Panel<Meters>, nav, at| {
        let intents = p.key(&cx, nav, widget_core::Mods::default(), at);
        p.rebuild(&cx, Fades::NONE);
        intents
    };
    let _ = key(&mut p, widget_core::Nav::Home, 1);
    assert_eq!(p.state().list.focus, Some(MeterTarget::Row(RowKey::from("land"))), "a heading is a stop, as it folds its section");
    let _ = key(&mut p, widget_core::Nav::Down, 2);
    assert_eq!(p.state().list.focus, Some(MeterTarget::Row(RowKey::from("land|0"))));
    let intents = key(&mut p, widget_core::Nav::Activate, 3);
    assert!(intents.iter().any(|i| matches!(i, widget_core::Intent::OpenDetail(open) if &*open.endpoint.0 == "doctrine:armored_spearhead")), "{intents:?}");
    let _ = key(&mut p, widget_core::Nav::Down, 4);
    assert_eq!(p.state().list.focus, Some(MeterTarget::Row(RowKey::from("land|1"))));
    let _ = key(&mut p, widget_core::Nav::Down, 5);
    assert_eq!(p.state().list.focus, Some(MeterTarget::Row(RowKey::from("orbital"))));
    let _ = key(&mut p, widget_core::Nav::Down, 6);
    assert_eq!(p.state().list.focus, Some(MeterTarget::Row(RowKey::from("orbital|0"))));
    let _ = key(&mut p, widget_core::Nav::Up, 7);
    let intents = key(&mut p, widget_core::Nav::Activate, 8);
    assert!(intents.is_empty(), "folding is the widget's own state: {intents:?}");
    assert_eq!(p.state().folded, [RowKey::from("orbital")], "activating a heading folds its section");
}

fn autonomy(rows: &[(&str, &str, Value)]) -> MeterModel {
    let mut b = MeterBuilder::new(61_320_100, "Within Level", Format::Number(NumberFormat::new(0).percent(widget_core::Percent::Fraction)));
    b.ends().max_label("Next level");
    for (tag, name, v) in rows {
        b.meter(tag, Who::named(name).art(Art::new(format!("flag:{tag}"), *tag)), v.clone(), Value::known(Fixed::integer(1))).sub(text("Dominion"));
    }
    b.build().unwrap().into_model()
}

#[test]
fn autonomy_keeps_the_product_order_and_lists_an_unread_subject_as_missing() {
    let kit = Kit::new();
    let m = autonomy(&[("RAJ", "British Raj", Value::known(Fixed::new(97, 2).unwrap())), ("CAN", "Dominion of Canada", Value::known(Fixed::new(5, 1).unwrap())), ("SLO", "Slovakia", unread())]);
    let d = draw(&kit, &m, 600.0, 300.0);
    let names: Vec<&str> = d.layout.visible.iter().map(|p| p.row.spoken.name.as_str()).collect();
    assert_eq!(names, ["British Raj", "Dominion of Canada", "Slovakia"]);
    assert_eq!(placed(&d.layout, "RAJ").row.spoken.printed, "97%");
    assert_eq!(shown_as(&m, &d.layout, "SLO", "value"), Some(Shown::Missing), "an unread subject is listed and marked, not drawn as zero");
    let tip = crate::meter::tooltip(&m, &d.layout, &MeterTarget::Row(RowKey::from("SLO"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Within Level" && matches!(&r.value, TipValue::NotRecorded)), "{:?}", tip.rows);
    let full = crate::meter::tooltip(&m, &d.layout, &MeterTarget::Row(RowKey::from("RAJ"))).unwrap();
    assert!(full.rows.iter().any(|r| r.label == "Within Level") && !full.rows.iter().any(|r| r.label == "Next level"), "a share of a whole track says no 100% ceiling beside it: {:?}", full.rows);
    let ceiling = crate::meter::tooltip(&one(known(30), known(80)), &draw(&kit, &one(known(30), known(80)), 480.0, 120.0).layout, &MeterTarget::Row(RowKey::from("r"))).unwrap();
    assert_eq!(ceiling.rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["Progress", "Full track"], "a ceiling the figure does not print keeps its own row");
}

fn ciphers() -> MeterModel {
    let mut b = MeterBuilder::new(61_320_100, "Progress", Format::Number(NumberFormat::new(0).percent(widget_core::Percent::Fraction)));
    b.compact();
    let flag = |tag: &str, name: &str| Who::named(name).art(Art::new(format!("flag:{tag}"), tag));
    b.section("decrypting", text("Decrypting")).count(text("1"));
    b.pair("2:3", flag("GER", "German Reich"), flag("SOV", "Soviet Union"), Value::known(Fixed::new(62, 2).unwrap()), Value::known(Fixed::integer(1)));
    b.section("unknown", text("Not known if broken")).count(text("1"));
    b.pair("1:3", flag("ENG", "United Kingdom"), flag("SOV", "Soviet Union"), Value::NotRecorded(reason("Progress is not known: Target strength not recorded")), Value::known(Fixed::integer(1)));
    b.build().unwrap().into_model()
}

#[test]
fn cipher_pairs_name_both_sides_in_compact_rows() {
    let kit = Kit::new();
    let m = ciphers();
    let roomy = draw(&kit, &m, 832.0, 300.0);
    let d = draw(&kit, &m, 832.0, roomy.layout.natural.height.expect("rows report their height"));
    let p = placed(&d.layout, "2:3");
    assert_eq!(p.height, kit.styles.meter.compact_row_height, "with no spare height to spread into, a pair takes the compact row");
    assert_eq!(p.row.spoken.name, "German Reich to Soviet Union");
    assert_eq!(p.row.spoken.printed, "62%");
    assert_eq!(shown_as(&m, &d.layout, "1:3", "value"), Some(Shown::Missing));
    let tip = crate::meter::tooltip(&m, &d.layout, &MeterTarget::Row(RowKey::from("2:3"))).unwrap();
    assert_eq!(tip.title, "German Reich \u{2192} Soviet Union");
}

struct NoSprites;

impl ArtAtlas for NoSprites {
    fn sprite(&self, _: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        None
    }
}

#[test]
fn art_that_is_not_shown_is_a_placeholder_and_never_a_sentence() {
    let kit = Kit::new();
    let cx = kit.cx().with_art(&NoSprites);
    let m = autonomy(&[("RAJ", "British Raj", known(1))]);
    let d = draw_with(&kit, &cx, &m, None, &MeterState::default(), Rect::new(0.0, 0.0, 600.0, 200.0));
    assert_eq!(shown_as(&m, &d.layout, "RAJ", "art"), Some(Shown::Missing));
    assert!(!placed(&d.layout, "RAJ").row.spoken.spoken.contains("picture not available"));
    let tip = crate::meter::tooltip(&m, &d.layout, &MeterTarget::Row(RowKey::from("RAJ"))).unwrap();
    assert!(tip.rows.iter().all(|r| r.label != "Picture"), "{:?}", tip.rows);
}

#[test]
fn a_meter_note_shows_whole_then_its_short_form_and_is_never_cut() {
    let kit = Kit::new();
    let long = "13,023.75 / 16,250.00 decrypted of the cipher's whole threshold";
    let drawn_note = |note: &str, short: Option<&str>| {
        let mut b = MeterBuilder::new(1, "Progress", Format::Integer);
        let mut r = b.meter("r", Who::named("Rail lines"), known(40), known(100)).note(text(note));
        if let Some(short) = short {
            r = r.short_note(text(short));
        }
        let _ = r;
        let m = b.build().unwrap().into_model();
        let d = draw(&kit, &m, 900.0, 120.0);
        let texts: Vec<String> = placed(&d.layout, "r").row.marks.iter().filter_map(|mk| if let crate::meter::row::Mark::Text { text, .. } = mk { Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()) } else { None }).collect();
        assert!(texts.iter().all(|t| !t.contains('\u{2026}')), "a note is never cut: {texts:?}");
        texts
    };
    assert!(drawn_note("+2 a day", Some("+2")).contains(&"+2 a day".to_owned()), "a note that fits shows whole, never its short form");
    let mut b = MeterBuilder::new(1, "Progress", Format::Integer);
    let _ = b.meter("r", Who::named("Rail lines"), known(40), known(100)).note(text("+2 a day"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 900.0, 120.0);
    let row = &placed(&d.layout, "r").row;
    assert!(row.said.printed().iter().any(|s| s == "+2 a day") && row.said.printed().iter().any(|s| s == "Rail lines"), "a meter records the name, figure and note it draws whole: {:?}", row.said);
    let tip = crate::meter::tooltip(&m, &d.layout, &crate::meter::layout::MeterTarget::Row(widget_core::model::RowKey::from("r"))).expect("a card");
    let lines: Vec<String> = tip.lines().iter().map(|r| r.value.printed().0).collect();
    assert!(lines.iter().all(|v| !row.said.printed().contains(v)) && tip.title_seen, "and its card repeats none of them: {lines:?}");
    let fallback = drawn_note(long, Some("13K / 16.2K"));
    assert!(fallback.contains(&"13K / 16.2K".to_owned()) && !fallback.iter().any(|t| t.starts_with("13,023")), "a note too wide shows its short form: {fallback:?}");
    assert!(!drawn_note(long, None).iter().any(|t| t.starts_with("13,023")), "a note too wide with no short form is left to the hover");

    let mut b = MeterBuilder::new(1, "Progress", Format::Integer);
    let _ = b.meter("wide", Who::named("Greater Italy"), known(80), known(100)).note(text(long)).short_note(text("13.0K / 16.2K"));
    let _ = b.meter("fits", Who::named("Greater Italy"), known(92), known(100)).note(text("11 / 12")).short_note(text("11/12"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 900.0, 160.0);
    let notes = |key: &str| placed(&d.layout, key).row.marks.iter().filter_map(|mk| if let crate::meter::row::Mark::Text { text, .. } = mk { Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()) } else { None }).filter(|t| t.contains('/')).collect::<Vec<_>>();
    assert_eq!((notes("wide"), notes("fits")), (vec!["13.0K / 16.2K".to_owned()], vec!["11/12".to_owned()]), "when one row's note takes its short form, every row's does, so the column reads one way");
}

#[test]
fn every_missing_state_the_reading_can_report_changes_the_scene_and_a_partial_one_draws_plain() {
    let kit = Kit::new();
    let exact = |value: Value, max: Value, name: TextValue, at: Value, note: TextValue| {
        let mut b = MeterBuilder::new(1, "Progress", Format::Integer);
        b.meter("r", Who::new(name).art(Art::new("flag:0", "AAA")), value, max).threshold(at, None).note(note).sub(text("Detail"));
        b.build().unwrap().into_model()
    };
    let base = || (known(40), known(100), text("Rail lines"), known(50), text("+2 a day"));
    let patch = |m: &MeterModel| draw(&kit, m, 640.0, 120.0).patch;
    let (v, mx, n, a, no) = base();
    let plain = exact(v, mx, n, a, no);
    let plain_patch = patch(&plain);
    let partly = || TextValue::Partial { text: Text::new("Rail").unwrap(), reason: reason("name cut"), bound: Bound::Partial };
    let cases: Vec<(&str, MeterModel, &str, Shown)> = vec![
        ("partial value", { let (_, mx, n, a, no) = base(); exact(partial(40), mx, n, a, no) }, "value", Shown::Exact),
        ("at-least value", { let (_, mx, n, a, no) = base(); exact(at_least(40), mx, n, a, no) }, "fill", Shown::Exact),
        ("missing value", { let (_, mx, n, a, no) = base(); exact(unread(), mx, n, a, no) }, "value", Shown::Missing),
        ("not applicable value", { let (_, mx, n, a, no) = base(); exact(Value::NotApplicable(reason("none")), mx, n, a, no) }, "value", Shown::Withheld),
        ("missing extent", { let (v, _, n, a, no) = base(); exact(v, unread(), n, a, no) }, "fill", Shown::Missing),
        ("flat extent", { let (v, _, n, a, no) = base(); exact(v, Value::Zero, n, a, no) }, "fill", Shown::Withheld),
        ("partial threshold", { let (v, mx, n, _, no) = base(); exact(v, mx, n, partial(50), no) }, "threshold 0", Shown::Exact),
        ("partial name", { let (v, mx, _, a, no) = base(); exact(v, mx, partly(), a, no) }, "name", Shown::Exact),
        ("missing name", { let (v, mx, _, a, no) = base(); exact(v, mx, TextValue::NotRecorded(reason("unnamed")), a, no) }, "name", Shown::Missing),
        ("partial note", { let (v, mx, n, a, _) = base(); exact(v, mx, n, a, partly()) }, "note", Shown::Exact),
    ];
    for (what, m, fact, shown) in cases {
        let d = draw(&kit, &m, 640.0, 120.0);
        assert_eq!(shown_as(&m, &d.layout, "r", fact), Some(shown), "{what}");
        if shown != Shown::Exact {
            assert_ne!(d.patch, plain_patch, "{what}: the reading says {shown:?}, so the picture must differ from the exact one");
        }
    }
    let tiny = |v: Value| {
        let mut b = MeterBuilder::new(1, "Progress", Format::Integer);
        b.meter("r", Who::named("Rail lines"), v, known(1_000_000));
        b.build().unwrap().into_model()
    };
    assert_eq!(patch(&tiny(partial(1))), patch(&tiny(known(1))), "a partial fill draws as the plain one");
    let full = one(at_least(120), known(100));
    let d = draw(&kit, &full, 640.0, 120.0);
    assert_eq!(shown_as(&full, &d.layout, "r", "fill"), Some(Shown::Exact), "an at-least reading past the end fills the whole track");
    assert_eq!(shown_as(&full, &d.layout, "r", "value"), Some(Shown::Exact));
}

#[test]
fn the_fill_moves_between_readings_only_when_both_ends_support_it() {
    let kit = Kit::new();
    let fill = |m: &MeterModel, next: &MeterModel| {
        let d = draw_with(&kit, &kit.cx(), m, Some(next), &MeterState::default(), Rect::new(0.0, 0.0, 640.0, 120.0));
        placed(&d.layout, "r").row.marks.iter().find_map(|mk| if let crate::meter::row::Mark::Fill { rect, .. } = mk { Some(*rect) } else { None }).unwrap()
    };
    let moving = fill(&one(known(20), known(100)), &one(known(60), known(100)));
    assert!(moving.to.x1 > moving.from.x1, "exact to exact glides");
    let held = fill(&one(known(20), known(100)), &one(at_least(60), known(100)));
    assert!(held.to.x1 > held.from.x1, "exact to a lower bound glides: both are plain figures");
    let mut b = MeterBuilder::new(10, "Progress", Format::Integer);
    b.figure(Figure::OfMax);
    b.meter("r", Who::named("Rail lines"), known(60), known(100));
    let other_spec = b.build().unwrap().into_model();
    let respec = fill(&one(known(20), known(100)), &other_spec);
    assert!(respec.to.x1 > respec.from.x1, "the next reading is composed with its own spec");
}

#[test]
fn fifteen_hundred_meters_place_only_the_visible_window() {
    let kit = Kit::new();
    let mut b = MeterBuilder::new(1, "Progress", Format::Integer);
    for i in 0..1500 {
        b.meter(&format!("m{i}"), Who::named(&format!("Meter {i}")), known(i % 100), known(100));
    }
    let m = b.build().unwrap().into_model();
    let mut state = MeterState::default();
    state.list.scroll = widget_core::Scroll::new(1.0e9);
    let d = draw_with(&kit, &kit.cx(), &m, None, &state, Rect::new(0.0, 0.0, 480.0, 400.0));
    assert!(d.layout.visible.len() < 20, "{}", d.layout.visible.len());
    assert_eq!(d.layout.visible.last().unwrap().key.as_str(), "m1499");
    let nodes = d.scene.semantics().into_iter().filter(|n| n.role == Role::ListItem).count();
    assert_eq!(nodes, d.layout.visible.len());
}

#[test]
fn one_meter_is_placed_and_drawn_inside_the_span_it_is_given() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = doctrine();
    let cols = Cols::of(&m.rows);
    let mut f = compose(&m.rows, &cols, &m.spec.0, 1);
    let widest = figure_width(&f, &cx);
    let columns = Columns { height: kit.styles.card.meter_height, ..Columns::fit(Presence::of(&m), crate::meter::row::Widths { figure: widest, name: crate::meter::row::name_width(&f, &cx), ..Default::default() }, 360.0, &m.spec.0, &cx) };
    let row = place(&mut f, None, (40.0, 400.0), &columns, &m.spec.0, &cx);
    let mut out: Out<()> = Out::new();
    crate::meter::row::draw(&mut out, scene_marks::Key::of("card meter"), &row, None, &cx);
    let mut scene = Scene::new();
    scene.reconcile(out.finish().0, Fades::NONE);
    assert!(scene.record_count() > 0);
    for mk in &row.marks {
        let r = match mk {
            crate::meter::row::Mark::Track { rect, .. } | crate::meter::row::Mark::Art { rect, .. } => Some(*rect),
            crate::meter::row::Mark::Fill { rect, .. } => Some(rect.from),
            _ => None,
        };
        if let Some(r) = r {
            assert!(r.x0 >= 40.0 && r.x1 <= 400.0 && r.y0 >= 0.0 && r.y1 <= columns.height, "{mk:?} leaves its span");
        }
    }
    assert!(row.drawn(&Arc::from("card")).any(|d| d.fact == "value" && d.shown == Shown::Exact));
}

fn panel(size: (f32, f32)) -> Panel<Meters> {
    widget_frame::install();
    let mut p = Panel::new(frame(), subject(), size);
    p.set_body(Body::Picture);
    p
}

fn frame() -> FrameContent {
    FrameContent { title: "Doctrine mastery".into(), ..FrameContent::default() }
}

fn subject() -> widget_core::body::Subject {
    widget_core::body::Subject { subject: "doctrines".into(), things: "tracks".into(), loading_label: None, pinned: false }
}

fn arb_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        5 => (0i64..250).prop_map(known),
        1 => Just(Value::Zero),
        1 => Just(unread()),
        1 => Just(Value::NotApplicable(reason("Idle"))),
        1 => (0i64..250).prop_map(at_least),
        1 => (0i64..250).prop_map(partial),
        1 => (-50i64..0).prop_map(known),
    ]
}

fn arb_max() -> impl Strategy<Value = Value> {
    prop_oneof![8 => (1i64..300).prop_map(known), 1 => Just(unread()), 1 => Just(Value::Zero)]
}

#[derive(Clone, Debug)]
struct MeterSpecGen {
    rows: Vec<(usize, Value, Value, String, Vec<i64>)>,
    of_max: bool,
    compact: bool,
    pictures: bool,
    ends: bool,
    sections: bool,
    pairs: bool,
    notes: bool,
    reversed: bool,
}

fn arb_spec() -> impl Strategy<Value = MeterSpecGen> {
    let row = (arb_value(), arb_max(), "[A-Za-zÀ-ÿ ]{0,24}", prop::collection::vec(0i64..300, 0..4));
    (prop::collection::vec(row, 0..30), any::<[bool; 7]>()).prop_map(|(rows, f)| MeterSpecGen {
        rows: rows.into_iter().enumerate().map(|(i, (v, m, n, t))| (i, v, m, n, t)).collect(),
        of_max: f[0],
        compact: f[1],
        pictures: f[2],
        ends: f[3],
        sections: f[4],
        pairs: f[5],
        notes: f[6],
        reversed: false,
    })
}

fn model_of(s: &MeterSpecGen) -> MeterModel {
    let mut b = MeterBuilder::new(3, "Progress", Format::Integer);
    if s.of_max {
        b.figure(Figure::OfMax);
    }
    if s.compact {
        b.compact();
    }
    if s.pictures {
        b.pictures();
    }
    if s.ends {
        b.ends();
    }
    for (i, v, m, name, ticks) in &s.rows {
        if s.sections && i % 7 == 0 {
            b.section(&format!("S{i}"), text("Group")).count(text(&format!("{}", i % 5)));
        }
        let who = Who::named(name).art(Art::new(format!("flag:{}", i % 20), "XX"));
        let key = format!("R{i}");
        let mut r = if s.pairs && i % 2 == 1 { b.pair(&key, who, Who::named("Other").art(Art::new("flag:3", "OT")), v.clone(), m.clone()) } else { b.meter(&key, who, v.clone(), m.clone()) };
        let mut ticks = ticks.clone();
        if s.reversed {
            ticks.reverse();
        }
        for t in ticks {
            r = r.threshold(known(t), Some(text(&format!("At {t}"))));
        }
        if s.notes && i % 3 == 0 {
            r = r.note(text("+1 a day"));
        }
        if i % 4 == 0 {
            r = r.sub(text("Detail line"));
        }
        if i % 3 == 1 {
            let _ = r.detail("open");
        }
    }
    b.build().unwrap().into_model()
}

fn arb_model() -> impl Strategy<Value = MeterModel> {
    arb_spec().prop_map(|s| model_of(&s))
}

#[derive(Clone, Debug)]
enum Change {
    Value(usize, Value),
    Max(usize, Value),
    Name(usize, String),
    Swap(usize),
    Remove(usize),
    Insert(usize, Value),
    AddTick,
    DropTick,
    Mirror,
    Form,
    Compact,
    Sections,
    Theme,
    Resize(f32, f32),
    Nothing,
}

fn arb_changes() -> impl Strategy<Value = Vec<(Change, Vec<u8>)>> {
    let change = prop_oneof![
        6 => (any::<usize>(), arb_value()).prop_map(|(i, v)| Change::Value(i, v)),
        1 => (any::<usize>(), arb_max()).prop_map(|(i, v)| Change::Max(i, v)),
        1 => (any::<usize>(), "[A-Za-z ]{0,20}").prop_map(|(i, n)| Change::Name(i, n)),
        1 => any::<usize>().prop_map(Change::Swap),
        1 => any::<usize>().prop_map(Change::Remove),
        1 => (any::<usize>(), arb_value()).prop_map(|(i, v)| Change::Insert(i, v)),
        1 => Just(Change::AddTick),
        1 => Just(Change::DropTick),
        1 => Just(Change::Mirror),
        1 => Just(Change::Form),
        1 => Just(Change::Compact),
        1 => Just(Change::Sections),
        1 => Just(Change::Theme),
        1 => (200.0f32..900.0, 90.0f32..600.0).prop_map(|(w, h)| Change::Resize(w, h)),
        1 => Just(Change::Nothing),
    ];
    prop::collection::vec((change, prop::collection::vec(0u8..7, 0..3)), 1..9)
}

fn steps_of(spec: MeterSpecGen, changes: &[(Change, Vec<u8>)], with_next: bool, size: (f32, f32)) -> Vec<Step<MeterModel>> {
    let mut plan = vec![(spec, 0u64, size, true, Vec::new())];
    for (k, (change, pokes)) in changes.iter().enumerate() {
        let (mut s, mut revision, mut size, _, _) = plan.last().cloned().expect("a step");
        let mut gives = true;
        let n = s.rows.len();
        match change.clone() {
            Change::Value(i, v) if n > 0 => s.rows[i % n].1 = v,
            Change::Max(i, v) if n > 0 => s.rows[i % n].2 = v,
            Change::Name(i, name) if n > 0 => s.rows[i % n].3 = name,
            Change::Swap(i) if n > 1 => s.rows.swap(i % (n - 1), i % (n - 1) + 1),
            Change::Remove(i) if n > 0 => {
                s.rows.remove(i % n);
            }
            Change::Insert(i, v) => s.rows.insert(i % (n + 1), (1000 + k, v, known(100), format!("Fresh {k}"), vec![50])),
            Change::AddTick => s.rows.iter_mut().for_each(|r| r.4.push(150)),
            Change::DropTick => s.rows.iter_mut().for_each(|r| {
                r.4.pop();
            }),
            Change::Mirror => s.reversed = !s.reversed,
            Change::Form => s.of_max = !s.of_max,
            Change::Compact => s.compact = !s.compact,
            Change::Sections => s.sections = !s.sections,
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
    let navs = [widget_core::Nav::Down, widget_core::Nav::Up, widget_core::Nav::End, widget_core::Nav::Home, widget_core::Nav::PageDown, widget_core::Nav::Escape];
    (0..plan.len())
        .map(|k| {
            let (s, revision, size, gives, pokes) = &plan[k];
            let next = if with_next { plan.get(k + 1).map(|p| model_of(&p.0)) } else { None };
            let pokes = pokes
                .iter()
                .map(|p| match p {
                    0..=2 => Poke::Key(navs[usize::from(*p) * 2 % navs.len()]),
                    3 => Poke::Move(Point::new(size.0 * 0.5, size.1 * 0.4)),
                    4 => Poke::Leave,
                    5 => Poke::Wheel(Point::new(0.0, 60.0)),
                    _ => Poke::Key(widget_core::Nav::Escape),
                })
                .collect();
            Step { model: gives.then(|| (v(model_of(s)), next.map(v))), revision: *revision, size: *size, pokes }
        })
        .collect()
}

fn summary(l: &MeterLayout) -> String {
    l.visible.iter().map(|p| format!("{:?} {:?} {} {} {:?}", p.key, p.index, p.top, p.height, p.row)).collect::<Vec<_>>().join("\n")
}

fn no_targets(_: &MeterLayout) -> Vec<Rect> {
    Vec::new()
}

fn meter_kit<'a>(kit: &'a Kit, view: &'a dyn Fn(&MeterLayout) -> String, refused: &'a [Refused<MeterModel>], seed: u64) -> KeptKit<'a, Meters> {
    KeptKit { cx: kit.cx(), frame: frame(), subject: subject(), fractions: &[0.0, 0.5, 1.0], layout: view, targets: &no_targets, acted: &widget_core::testing::acts_through_intents, refused, seed }
}

fn shared_refused() -> &'static [Refused<MeterModel>] {
    static REFUSED: std::sync::OnceLock<Vec<Refused<MeterModel>>> = std::sync::OnceLock::new();
    REFUSED.get_or_init(refused)
}

fn cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(default)
}

#[test]
fn a_sole_section_cannot_fold_and_a_narrow_meter_keeps_its_short_note_beside_its_figure() {
    let kit = Kit::new();
    let mut b = MeterBuilder::new(10, "Progress", Format::Integer);
    b.section("decrypting", text("Decrypting"));
    let _ = b.meter("jap", Who::named("Imperial Japan"), known(81), known(100)).note(text("16.5K / 20.5K")).short_note(text("16.5K/20.5K"));
    let _ = b.meter("eng", Who::named("United Kingdom"), known(76), known(100)).note(text("18.8K / 24.7K")).short_note(text("18.8K/24.7K"));
    let m = b.build().unwrap().into_model();
    let folded = MeterState::default().toggled(&RowKey::from("decrypting"));
    let d = draw_with(&kit, &kit.cx(), &m, None, &folded, Rect::new(0.0, 0.0, 700.0, 300.0));
    let head = d.layout.visible.iter().find(|p| p.heading).expect("the section heads its meters");
    assert_eq!(head.folded, None, "a sole section has nothing to fold away from, so it draws no chevron");
    assert!(d.layout.visible.iter().any(|p| !p.heading), "and its meters stay drawn whatever was saved");
    let narrow = (240..=420).step_by(4).map(|w| draw(&kit, &m, w as f32, 300.0)).find(|n| n.layout.columns.note <= 0.0 && n.layout.columns.joined);
    let narrow = narrow.expect("a meter too narrow for its note column keeps the short note in the figure column");
    let row = narrow.layout.visible.iter().find(|p| !p.heading).unwrap();
    let texts: Vec<String> = row.row.marks.iter().filter_map(|mk| match mk { crate::meter::row::Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()), _ => None }).collect();
    assert!(texts.iter().any(|t| t.contains("16.5K/20.5K")), "the short note is drawn: {texts:?}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(cases(48)))]

    #[test]
    fn kept_rows_draw_the_same_scene_as_a_full_rebuild(spec in arb_spec(), changes in arb_changes(), with_next in any::<bool>(), w in 200.0f32..900.0, h in 90.0f32..600.0, seed in any::<u64>()) {
        let kit = Kit::shared();
        let check = meter_kit(kit, &summary, shared_refused(), seed);
        let steps = steps_of(spec, &changes, with_next, (w, h));
        let result = kept_matches_full(&check, &steps);
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }

    #[test]
    fn any_model_at_any_size_lays_out_and_draws_the_same_bytes(m in arb_model(), w in 1.0f32..1600.0, h in 1.0f32..1200.0, scroll in 0.0f32..2000.0) {
        let kit = Kit::shared();
        let mut state = MeterState::default();
        state.list.scroll = widget_core::Scroll::new(scroll);
        let body = Rect::new(0.0, 0.0, w, h);
        let a = draw_with(kit, &kit.cx(), &m, None, &state, body);
        let b = draw_with(kit, &kit.cx(), &m, None, &state, body);
        prop_assert_eq!(&a.patch, &b.patch);
    }

    #[test]
    fn a_missing_value_is_never_drawn_as_a_figure(m in arb_model(), w in 200.0f32..1600.0) {
        let kit = Kit::shared();
        let d = draw(kit, &m, w, 900.0);
        let cols = &d.layout.cols;
        for p in d.layout.visible.iter().filter(|p| !p.heading) {
            let v = m.rows.cell(p.index, cols.value.unwrap()).value().unwrap();
            let value = shown_as(&m, &d.layout, p.key.as_str(), "value");
            let fill = shown_as(&m, &d.layout, p.key.as_str(), "fill");
            if v.measured().is_none() {
                prop_assert!(matches!(value, Some(Shown::Missing | Shown::Withheld)), "row {:?} showed {:?} for {:?}", p.key, value, v);
                prop_assert!(!matches!(fill, Some(Shown::Exact)), "row {:?} filled {:?} for {:?}", p.key, fill, v);
                prop_assert!(!p.row.spoken.printed.chars().any(|c| c.is_ascii_digit()), "row {:?} printed {}", p.key, p.row.spoken.printed);
            }
        }
    }

    #[test]
    fn every_node_says_exactly_the_figure_that_is_drawn(m in arb_model()) {
        let kit = Kit::shared();
        let d = draw(kit, &m, 700.0, 4000.0);
        let nodes = d.scene.semantics();
        let cols = &d.layout.cols;
        for p in d.layout.visible.iter().filter(|p| !p.heading) {
            let f = compose(&m.rows, cols, &m.spec.0, p.index);
            let printed = f.printed();
            prop_assert_eq!(&p.row.spoken.printed, &printed.drawn);
            prop_assert!(p.row.spoken.spoken.contains(&printed.spoken), "{} lacks {}", p.row.spoken.spoken, printed.spoken);
            if let Some(r) = f.value.value().reason() {
                prop_assert!(!p.row.spoken.spoken.contains(r.as_str()), "a reason is never spoken: {}", p.row.spoken.spoken);
            }
            prop_assert!(nodes.iter().any(|n| n.role == Role::ListItem && n.name == p.row.spoken.name && n.value.as_ref().is_some_and(|v| v.printed == p.row.spoken.printed)));
        }
        let items = nodes.iter().filter(|n| n.role == Role::ListItem).count();
        prop_assert_eq!(items, d.layout.visible.iter().filter(|p| !p.heading).count());
    }

    #[test]
    fn hit_testing_finds_the_meter_under_the_point(m in arb_model(), fx in 0.02f32..0.98) {
        let kit = Kit::new();
        let w = 700.0;
        let d = draw(&kit, &m, w, 600.0);
        for p in d.layout.visible.iter() {
            let y = d.layout.rows_top + p.top - d.layout.scroll + p.height * 0.5;
            if y >= d.layout.rows_top + d.layout.viewport || p.heading && p.folded.is_none() {
                continue;
            }
            let got = d.scene.hit(Point::new(w * fx, y)).and_then(|k| d.picture.target(k));
            match got {
                Some(Target::Body(t)) => prop_assert_eq!(t.row(), &p.key, "a heading is its section's fold control, a meter its own target"),
                other => prop_assert!(false, "nothing hit at row {:?}: {:?}", p.key, other),
            }
        }
    }

    #[test]
    fn any_delta_round_trips_through_bytes_and_reaches_the_next_model(a in arb_model(), b in arb_model()) {
        let d = a.diff(&b);
        let back = crate::meter::MeterDelta::from_bytes(&d.to_bytes()).unwrap();
        prop_assert_eq!(&back, &d);
        let mut held = v(a);
        held.apply(&back).unwrap();
        prop_assert_eq!(&*held, &b);
        prop_assert_eq!(Valid::<MeterModel>::read(&b.to_bytes()).unwrap().into_model(), b);
    }
}

#[test]
fn an_unchanged_step_patches_nothing_and_one_changed_value_patches_little() {
    let kit = Kit::new();
    let cx = kit.cx();
    let rows = |changed: Option<i64>| {
        let mut b = MeterBuilder::new(1, "Progress", Format::Integer);
        for i in 0..12 {
            b.meter(&format!("m{i}"), Who::named(&format!("Meter {i}")), known(if i == 5 { changed.unwrap_or(40) } else { 40 + i }), known(100));
        }
        b.build().unwrap().into_model()
    };
    let mut p = panel((480.0, 500.0));
    p.set_model(v(rows(None)), None);
    p.rebuild(&cx, Fades::NONE);
    let _ = p.patch();
    p.set_model(v(rows(None)), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.patch().bytes(), 0, "an unchanged step patches nothing");
    assert_eq!(p.scene().last_reconcile().records_built, 0);
    p.set_model(v(rows(Some(41))), None);
    p.rebuild(&cx, Fades::NONE);
    let bytes = p.patch().bytes();
    assert!(bytes <= 1024, "one changed value patched {bytes} bytes");
    assert!(p.scene().last_reconcile().groups_kept >= 11, "the other rows keep their groups");
}

#[test]
fn independent_facts_hold_on_the_kept_and_the_rebuilt_panel() {
    let kit = Kit::new();
    let refused = refused();
    let check = meter_kit(&kit, &summary, &refused, 0);
    let size = (600.0, 260.0);
    let step = |m: MeterModel, next: Option<MeterModel>, pokes: Vec<Poke>| Step { model: Some((v(m), next.map(v))), revision: 0, size, pokes };
    let shown_in = |p: &Panel<Meters>, key: &str, fact: &str| p.drawn().into_iter().find(|d| &*d.subject == key && d.fact == fact).map(|d| d.shown);
    let bound = move |p: &Panel<Meters>| match (shown_in(p, "r", "fill"), shown_in(p, "r", "value")) {
        (Some(Shown::Exact), Some(Shown::Exact)) => Ok(()),
        other => Err(format!("{other:?}")),
    };
    let unread_no_digit = |p: &Panel<Meters>| {
        let printed = p.layout().and_then(|l| l.placed(&RowKey::from("r"))).map(|r| r.row.spoken.printed.clone()).ok_or("no row")?;
        if printed.chars().any(|c| c.is_ascii_digit()) || shown_in(p, "r", "fill") != Some(Shown::Missing) { Err(printed) } else { Ok(()) }
    };
    let over = move |p: &Panel<Meters>| {
        let r = p.layout().and_then(|l| l.placed(&RowKey::from("r"))).ok_or("no row")?;
        if r.row.spoken.spoken.contains("125") && shown_in(p, "r", "fill") == Some(Shown::Exact) { Ok(()) } else { Err(r.row.spoken.spoken.clone()) }
    };
    let facts = [
        Expected { name: "a lower bound shows its fill and its figure plain", steps: vec![step(one(at_least(30), known(100)), None, Vec::new())], holds: &bound },
        Expected { name: "an unread meter prints no digit and leaves its track empty", steps: vec![step(one(known(30), known(100)), Some(one(unread(), known(100))), Vec::new()), step(one(unread(), known(100)), None, Vec::new())], holds: &unread_no_digit },
        Expected { name: "125 of 100 fills the track and says 125", steps: vec![step(one(known(125), known(100)), None, Vec::new())], holds: &over },
    ];
    assert_eq!(expected_facts_hold(&check, &facts), Ok(()));
}

#[test]
fn a_research_reading_keeps_its_value_and_sign_in_the_figure() {
    let percent = Format::Number(NumberFormat::new(2).percent(widget_core::Percent::Fraction));
    for (live, figure, exact) in [("0.9999999996", "99.99%", "99.99999996%"), ("1.0003", "100.03%", "100.03%"), ("-0.01", "\u{2212}1%", "\u{2212}1%"), ("0.68", "68%", "68%"), ("0.0000000004", "<0.01%", "0.00000004%")] {
        let mut b = MeterBuilder::new(1, "Progress", percent.clone());
        b.meter("r", Who::named("Basic Machine Tools"), Value::known(Fixed::parse(live).unwrap()), Value::known(Fixed::integer(1)));
        let m = b.build().unwrap().into_model();
        let f = compose(&m.rows, &Cols::of(&m.rows), &m.spec.0, 0);
        assert_eq!(f.printed().drawn, figure, "a live reading of {live} is drawn");
        assert_eq!(f.value.text().exact, exact, "a live reading of {live} is exact in the tooltip");
    }
    let mut b = MeterBuilder::new(1, "Mastery", Format::Amount);
    b.figure(widget_models::meter::Figure::OfMax);
    b.meter("a", Who::named("Grand Battleplan"), Value::known(Fixed::parse("501.5").unwrap()), Value::known(Fixed::integer(500)));
    b.meter("b", Who::named("Mobile Warfare"), Value::known(Fixed::integer(501)), Value::known(Fixed::integer(500)));
    let m = b.build().unwrap().into_model();
    let cols = Cols::of(&m.rows);
    let drawn: Vec<String> = (0..2).map(|i| compose(&m.rows, &cols, &m.spec.0, i).printed().drawn).collect();
    assert_eq!(drawn, ["501.5 / 500.0", "501.0 / 500.0"], "the meters of one widget read at one count of decimals (501 / 500 beside 501.5 / 500)");
}

#[test]
fn a_meter_draws_a_missing_reading_as_a_dash_and_never_names_it() {
    let kit = Kit::new();
    for (model, w) in [(one(unread(), known(1)), 480.0), (one(unread(), known(1)), 160.0), (one(known(1), unread()), 480.0), (one(known(1), known(4)), 480.0)] {
        let d = draw(&kit, &model, w, 200.0);
        let dashes: Vec<String> = d.layout.visible.iter().flat_map(|p| texts(&p.row)).filter(|t| t.contains('\u{2014}')).collect();
        assert!(dashes.iter().all(|t| !t.contains("Not Recorded")), "{w}: a meter draws a missing reading as a dash and never names it: {dashes:?}");
    }
}

fn texts(row: &crate::meter::row::Row) -> Vec<String> {
    row.marks.iter().filter_map(|m| if let crate::meter::row::Mark::Text { text, .. } = m { Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()) } else { None }).collect()
}

#[test]
fn of_max_draws_both_bounds_with_a_plus() {
    let kit = Kit::new();
    let figure = |max: Value| {
        let mut b = MeterBuilder::new(10, "Progress", Format::Integer);
        b.figure(Figure::OfMax);
        b.meter("r", Who::named("Rail lines"), at_least(20), max);
        let m = b.build().unwrap().into_model();
        let d = draw(&kit, &m, 640.0, 300.0);
        let tip = crate::meter::tooltip(&m, &d.layout, &MeterTarget::Row(RowKey::from("r"))).unwrap();
        (texts(&placed(&d.layout, "r").row).concat(), tip)
    };
    let (known_max, _) = figure(known(100));
    let (bound_max, tip) = figure(at_least(100));
    assert!(tip.rows.iter().any(|r| r.value == TipValue::Figure("20+".into())) && tip.rows.iter().any(|r| r.value == TipValue::Figure("100+".into())), "the tooltip shows both bounds with a plus: {:?}", tip.rows);
    assert!(known_max.contains("20+") && !known_max.contains("100+") && bound_max.contains("100+"), "each bound draws its figure and a plus: {known_max} / {bound_max}");
    assert!(!bound_max.contains('\u{2265}'), "no bound sign is drawn: {bound_max}");
}

#[test]
fn a_tick_over_a_partial_extent_is_plain() {
    let kit = Kit::new();
    let with = |max: Value| {
        let mut b = MeterBuilder::new(10, "Progress", Format::Integer);
        b.meter("r", Who::named("Rail lines"), known(40), max).threshold(known(50), Some(text("Half")));
        b.build().unwrap().into_model()
    };
    let (exact, partly) = (with(known(100)), with(partial(100)));
    let (de, dp) = (draw(&kit, &exact, 640.0, 300.0), draw(&kit, &partly, 640.0, 300.0));
    assert_eq!(shown_as(&exact, &de.layout, "r", "threshold 0"), Some(Shown::Exact));
    assert_eq!(shown_as(&partly, &dp.layout, "r", "threshold 0"), Some(Shown::Exact), "a tick over a partial maximum is placed plain");
    assert_eq!(de.patch, dp.patch, "the partial maximum draws as the exact one");
}

#[test]
fn reached_tick_tracks_fill() {
    let kit = Kit::new();
    let with = |max: i64| {
        let mut b = MeterBuilder::new(10, "Progress", Format::Integer);
        b.meter("r", Who::named("Rail lines"), known(50), known(max)).threshold(known(50), Some(text("Half")));
        b.build().unwrap().into_model()
    };
    let (now, next) = (with(100), with(200));
    let d = draw_with(&kit, &kit.cx(), &now, Some(&next), &MeterState::default(), Rect::new(0.0, 0.0, 640.0, 300.0));
    let row = &placed(&d.layout, "r").row;
    let fill = row.marks.iter().find_map(|m| if let crate::meter::row::Mark::Fill { rect, .. } = m { Some(*rect) } else { None }).unwrap();
    let track = row.marks.iter().find_map(|m| if let crate::meter::row::Mark::Track { rect, .. } = m { Some(*rect) } else { None }).unwrap();
    let tick = row.marks.iter().find_map(|m| if let crate::meter::row::Mark::Line { ends, .. } = m { Some(*ends) } else { None }).unwrap();
    let half = |a: f32, b: f32| f32::midpoint(a, b);
    let fill_end = (half(fill.from.x1, fill.to.x1) - track.x0) / track.width();
    let tick_at = (half(tick.from.0.x, tick.to.0.x) - track.x0) / track.width();
    assert!((fill_end - 0.375).abs() < 0.01, "the fill ends at {fill_end} halfway");
    assert!(row.spoken.spoken.contains("Half at 50, reached"), "{}", row.spoken.spoken);
    assert!((tick_at - fill_end).abs() * track.width() <= 1.0, "a reached tick halfway is at {tick_at}, the fill ends at {fill_end}");
}

#[test]
fn a_lower_bound_tween_draws_a_plain_fill() {
    let kit = Kit::new();
    let (now, next) = (one(at_least(100), known(100)), one(at_least(20), known(100)));
    let d = draw_with(&kit, &kit.cx(), &now, Some(&next), &MeterState::default(), Rect::new(0.0, 0.0, 640.0, 300.0));
    let row = &placed(&d.layout, "r").row;
    let fill = row.marks.iter().find_map(|m| if let crate::meter::row::Mark::Fill { rect, .. } = m { Some(*rect) } else { None }).unwrap();
    assert!(fill.to.x1 < fill.from.x1, "the fill glides down to the next plain figure: {fill:?}");
    assert_eq!(shown_as(&now, &d.layout, "r", "fill"), Some(Shown::Exact));
}

#[test]
fn pending_extent_stays_pending() {
    let kit = Kit::new();
    let loading = Value::Pending(reason("Loading hour 12"));
    let m = one(known(25), loading.clone());
    let f = compose(&m.rows, &Cols::of(&m.rows), &m.spec.0, 0);
    assert_eq!(f.fill, Value::Pending(reason("Loading hour 12")), "a fill over a pending maximum is pending, with its reason");
    let d = draw(&kit, &m, 640.0, 300.0);
    let said = &placed(&d.layout, "r").row.spoken.spoken;
    assert!(said.contains("Loading") && !said.contains("Loading hour 12") && !said.contains("Not Recorded"), "pending, said without its reason and never as missing: {said}");
    let tip = crate::meter::tooltip(&m, &d.layout, &MeterTarget::Row(RowKey::from("r"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Fill" && r.value == TipValue::Pending), "{:?}", tip.rows);
    assert!(!tip.rows.iter().any(|r| matches!(r.value, TipValue::NotRecorded)), "{:?}", tip.rows);
    use widget_core::value::ValueKind as K;
    let cases = [
        (known(25), loading.clone(), K::Pending),
        (loading, known(100), K::Pending),
        (known(25), unread(), K::NotRecorded),
        (known(25), Value::NotApplicable(reason("No track")), K::NotApplicable),
        (known(25), partial(0), K::NotRecorded),
        (known(25), Value::Zero, K::NotApplicable),
        (at_least(25), partial(100), K::Partial),
        (at_least(25), at_least(100), K::Partial),
        (partial(25), known(100), K::Partial),
        (at_least(25), known(100), K::AtLeast),
    ];
    for (value, max, want) in cases {
        let m = one(value.clone(), max.clone());
        let f = compose(&m.rows, &Cols::of(&m.rows), &m.spec.0, 0);
        assert_eq!(f.fill.kind(), want, "{value:?} over {max:?} gave {:?}", f.fill);
    }
}

#[test]
fn zero_width_track_has_no_reading() {
    let kit = Kit::new();
    for value in [unread(), known(40), at_least(40), partial(40)] {
        for max in [known(100), unread()] {
            let m = one(value.clone(), max.clone());
            let d = draw(&kit, &m, 1.0, 120.0);
            let row = &placed(&d.layout, "r").row;
            let flat = |r: &scene_marks::Tween<Rect>| r.from.width() <= 0.0 && r.to.width() <= 0.0;
            let empty = row.marks.iter().filter(|m| matches!(m, crate::meter::row::Mark::Fill { rect, .. } if flat(rect))).count();
            assert_eq!(empty, 0, "{value:?} over {max:?}: a state mark without area is emitted: {:?}", row.marks);
            let track = row.marks.iter().any(|m| matches!(m, crate::meter::row::Mark::Track { rect, .. } if rect.width() > 0.0));
            if !track {
                assert_eq!(shown_as(&m, &d.layout, "r", "fill"), None, "{value:?} over {max:?}: a track with no width reports no fill");
            }
        }
    }
}

#[test]
fn a_gliding_row_tooltip_points_at_the_row_as_drawn() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = |first: bool| {
        let mut b = MeterBuilder::new(1, "Mastery", Format::Integer);
        if first {
            b.meter("new", Who::named("Newcomer"), known(10), known(200));
        }
        let _ = b.meter("armour", Who::named("Armour"), known(124), known(200)).fact("Origin", text("Imported"));
        b.meter("air", Who::named("Air"), known(60), known(200));
        b.build().unwrap()
    };
    let mut p = panel((600.0, 400.0));
    p.set_model(model(false), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    p.set_model(model(true), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock { dt: 0.02, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false });
    let armour = MeterTarget::Row(RowKey::from("armour"));
    let l = p.layout().unwrap();
    let settled = crate::meter::family::tooltip(p.model().unwrap(), l, &armour).unwrap().anchor;
    let x = l.body.centre().x;
    let (at, hit) = (0..400)
        .map(|y| Point::new(x, y as f32 + 0.5))
        .find_map(|at| p.pick(at).filter(|h| h.target == Target::Body(armour.clone())).map(|h| (at, h.rect)))
        .expect("Armour is drawn somewhere");
    assert_ne!(hit, settled, "mid-glide, Armour is not yet at its settled row");
    let _ = p.pointer_move(&cx, at);
    assert_eq!(p.tooltip().map(|t| t.anchor), Some(hit), "the tooltip points at Armour's row as drawn mid-glide");
}

#[test]
fn hovering_a_meter_draws_its_band_and_rebuilds_only_that_row() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = MeterBuilder::new(1, "Progress", Format::Integer);
    b.meter("a", Who::named("Alpha"), known(72), known(100));
    b.meter("b", Who::named("Beta"), known(53), known(100));
    b.meter("c", Who::named("Gamma"), known(38), known(100));
    let mut p = panel((750.0, 282.0));
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    let _ = p.patch();
    let at = p.layout().unwrap().row_rect(0).centre();
    let _ = p.pointer_move(&cx, at);
    p.rebuild(&cx, Fades::NONE);
    assert!(p.patch().bytes() > 0, "hovering a meter paints its hover band");
    assert!(p.scene().last_reconcile().groups_kept >= 2, "unhovered rows stay cached");
}

#[test]
fn a_missing_reading_draws_a_dash_in_its_figure_slot() {
    let kit = Kit::new();
    let m = one(unread(), known(100));
    let d = draw(&kit, &m, 750.0, 120.0);
    let shown = texts(&placed(&d.layout, "r").row);
    assert!(!shown.iter().any(|t| t.contains('\u{2014}')), "the missing figure is blank: {shown:?}");
    assert!(!shown.iter().any(|t| t.contains("Not recorded")), "{shown:?}");
}

fn broken_chips(lines: &[(&str, &str, &[(&str, &str, Option<&str>)])]) -> MeterModel {
    let flag = |tag: &str, name: &str| Who::named(name).art(Art::new(format!("flag:{tag}"), tag));
    let mut b = MeterBuilder::new(1, "Decryption", Format::WholePercent);
    b.compact().chip_label("Broken");
    b.section("decrypting", text("Decrypting"));
    b.pair("GER>POL", flag("GER", "German Reich"), flag("POL", "Poland"), known(40), known(100));
    b.section("broken", text("Cipher broken"));
    for (tag, name, chips) in lines {
        for (target, target_name, day) in *chips {
            let said = day.map_or_else(|| TextValue::NotRecorded(reason("The break was not seen")), text);
            b.chip(tag, &format!("{tag}>{target}"), flag(tag, name), flag(target, target_name), said).fact("Started", text("1 Jan 1936"));
        }
    }
    b.build().unwrap().into_model()
}

#[test]
fn chips_sit_in_a_row_under_their_owner_wrap_at_the_edge_and_each_answers_for_itself() {
    let kit = Kit::new();
    let m = broken_chips(&[
        ("GER", "German Reich", &[("SOV", "Soviet Union", Some("12 Mar 1941")), ("ENG", "United Kingdom", None)]),
        ("ITA", "Italy", &[("FRA", "France", Some("2 Jun 1940"))]),
    ]);
    let plain = one(known(1), known(2));
    assert!(plain.rows.column(col::CHIP).is_none() && plain.rows.column(col::LINE).is_none(), "a meter without chips keeps its columns and its bytes");
    assert_eq!(MeterModel::from_bytes(&m.to_bytes()).unwrap(), m, "chips round-trip through bytes");

    let d = draw(&kit, &m, 1200.0, 400.0);
    let (sov, eng, fra) = (placed(&d.layout, "GER>SOV"), placed(&d.layout, "GER>ENG"), placed(&d.layout, "ITA>FRA"));
    let (s, e, f) = (sov.chip.unwrap(), eng.chip.unwrap(), fra.chip.unwrap());
    assert!(s.first && !s.last && !e.first && e.last && f.first && f.last, "{s:?} {e:?} {f:?}");
    assert_eq!(sov.top, eng.top, "a wide widget keeps the owner's chips in one row");
    assert!(e.x0 > s.x1, "the second chip follows the first");
    assert_eq!(s.x0, f.x0, "every line's chips start after the owner's column");
    assert!(fra.top > sov.top, "the next owner starts a line of its own");
    assert!(s.x0 > d.layout.owner.1, "the chips sit right of the owner");
    assert_eq!(shown_as(&m, &d.layout, "GER>SOV", "name"), Some(Shown::Exact), "the first chip draws its owner");
    assert_eq!(shown_as(&m, &d.layout, "GER>ENG", "name"), None, "the others do not repeat it");
    assert_eq!(shown_as(&m, &d.layout, "GER>SOV", "pair"), Some(Shown::Exact), "a wide widget names the target");
    assert_eq!(shown_as(&m, &d.layout, "GER>SOV", "chip"), Some(Shown::Exact));
    assert_eq!(shown_as(&m, &d.layout, "GER>ENG", "chip"), Some(Shown::Missing), "a break date not recorded is a dash");
    assert_eq!(eng.row.spoken.printed, "");
    assert_eq!(sov.row.spoken.name, "German Reich to Soviet Union");
    assert!(sov.row.spoken.spoken.contains("12 Mar 1941") && sov.row.spoken.spoken.contains("1 Jan 1936"), "{}", sov.row.spoken.spoken);
    assert!(sov.row.marks.iter().all(|mk| !matches!(mk, crate::meter::row::Mark::Track { .. } | crate::meter::row::Mark::Fill { .. })), "a chip draws no track");

    let at = |p: &crate::meter::Placed, c: crate::meter::ChipSpot| Point::new(f32::midpoint(c.x0, c.x1), d.layout.rows_top + p.top - d.layout.scroll + p.height * 0.5);
    let hit = |pt: Point| match d.scene.hit(pt).and_then(|k| d.picture.target(k)) {
        Some(Target::Body(t)) => Some(t),
        _ => None,
    };
    assert_eq!(hit(at(sov, s)), Some(MeterTarget::Row(RowKey::from("GER>SOV"))), "each chip is its own hover target");
    assert_eq!(hit(at(eng, e)), Some(MeterTarget::Row(RowKey::from("GER>ENG"))));
    let tip = crate::meter::tooltip(&m, &d.layout, &MeterTarget::Row(RowKey::from("GER>SOV"))).unwrap();
    assert_eq!(tip.title, "German Reich \u{2192} Soviet Union");
    let rows: Vec<(String, TipValue)> = tip.rows.iter().map(|r| (r.label.clone(), r.value.clone())).collect();
    assert_eq!(rows, [("Broken".to_owned(), TipValue::Text("12 Mar 1941".into())), ("Started".to_owned(), TipValue::Text("1 Jan 1936".into()))]);
    assert!(tip.anchor.x1 - tip.anchor.x0 < d.layout.body.width() * 0.5, "the hover anchors on the chip: {:?}", tip.anchor);

    let mid = draw(&kit, &m, 600.0, 400.0);
    assert_eq!(shown_as(&m, &mid.layout, "GER>SOV", "pair"), None, "below the names width a chip is its flag and its date");
    assert_eq!(shown_as(&m, &mid.layout, "GER>SOV", "chip"), Some(Shown::Exact));
    assert_eq!(placed(&mid.layout, "GER>SOV").row.spoken.name, "German Reich to Soviet Union", "and still says whose cipher it is");

    let many: Vec<(String, String)> = (0..12).map(|k| (format!("T{k:02}"), format!("Target {k}"))).collect();
    let many: Vec<(&str, &str, Option<&str>)> = many.iter().map(|(t, n)| (t.as_str(), n.as_str(), Some("1 Jan 1940"))).collect();
    let crowded = broken_chips(&[("GER", "German Reich", &many)]);
    let narrow = draw(&kit, &crowded, 300.0, 600.0);
    assert_eq!(shown_as(&crowded, &narrow.layout, "GER>T00", "name"), None, "a narrow widget gives the owner its flag only");
    assert_eq!(shown_as(&crowded, &narrow.layout, "GER>T00", "chip"), None, "and its chips their flags only");
    let tops: Vec<f32> = (0..12).map(|k| placed(&narrow.layout, &format!("GER>T{k:02}")).top).collect();
    assert!(tops.windows(2).all(|w| w[1] >= w[0]) && tops[11] > tops[0], "chips that do not fit wrap to the owner's next row: {tops:?}");
    let wrapped = (1..12).find(|&k| tops[k] > tops[0]).unwrap();
    assert_eq!(tops[wrapped], tops[0] + placed(&narrow.layout, "GER>T00").height);
    assert_eq!(placed(&narrow.layout, &format!("GER>T{wrapped:02}")).chip.unwrap().x0, placed(&narrow.layout, "GER>T00").chip.unwrap().x0);

    let flag = |tag: &str| Who::named(tag).art(Art::new(format!("flag:{tag}"), tag));
    let mut b = MeterBuilder::new(1, "Decryption", Format::WholePercent);
    let _ = b.chip("GER", "GER>SOV", flag("GER"), flag("SOV"), text("1 Jan 1940")).threshold(known(1), None);
    let refused = b.build().unwrap_err();
    assert_eq!((refused.row.as_ref().map(RowKey::as_str), refused.column.as_deref()), (Some("GER>SOV"), Some("tick:0")), "a chip given a threshold is refused by name: {refused}");
    let mut b = MeterBuilder::new(1, "Decryption", Format::WholePercent);
    let _ = b.chip("GER", "GER>SOV", flag("GER"), flag("SOV"), text("1 Jan 1940")).sub(text("Broken"));
    assert_eq!(b.build().unwrap_err().column.as_deref(), Some(col::SUB), "and a chip given a sub line it would never draw");
}

#[test]
fn fifteen_hundred_chips_place_only_the_visible_window_and_an_unchanged_step_builds_nothing() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = |changed: Option<&str>| {
        let mut b = MeterBuilder::new(1, "Decryption", Format::WholePercent);
        b.chip_label("Broken");
        for i in 0..1500 {
            let owner = format!("O{:02}", i / 50);
            let day = if i == 10 { changed.unwrap_or("1 Jan 1940") } else { "1 Jan 1940" };
            b.chip(&owner, &format!("c{i}"), Who::named(&owner), Who::named(&format!("Country {i}")), text(day));
        }
        b.build().unwrap().into_model()
    };
    let m = model(None);
    let mut state = MeterState::default();
    state.list.scroll = widget_core::Scroll::new(1.0e9);
    let d = draw_with(&kit, &cx, &m, None, &state, Rect::new(0.0, 0.0, 480.0, 400.0));
    assert!(d.layout.visible.len() < 120, "{}", d.layout.visible.len());
    assert_eq!(d.layout.visible.last().unwrap().key.as_str(), "c1499");
    assert_eq!(d.scene.semantics().into_iter().filter(|n| n.role == Role::ListItem).count(), d.layout.visible.len());

    let mut p = panel((480.0, 2000.0));
    p.set_model(v(model(None)), None);
    p.rebuild(&cx, Fades::NONE);
    let _ = p.patch();
    p.set_model(v(model(None)), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.patch().bytes(), 0, "an unchanged step patches nothing");
    assert_eq!(p.scene().last_reconcile().records_built, 0);
    p.set_model(v(model(Some("2 Feb 1941"))), None);
    p.rebuild(&cx, Fades::NONE);
    let bytes = p.patch().bytes();
    assert!(bytes > 0 && bytes <= 2048, "one changed chip patched {bytes} bytes");
    assert!(p.scene().last_reconcile().groups_kept >= 40, "the other chips keep their groups: {:?}", p.scene().last_reconcile());
}

#[test]
fn a_meter_section_folds_its_rows_from_a_key_and_the_fold_is_saved_and_restored() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = MeterBuilder::new(1, "Mastery", Format::Integer);
    b.section("land", text("Land"));
    b.meter("armour", Who::named("Armour"), known(124), known(200));
    b.meter("infantry", Who::named("Infantry"), known(80), known(200));
    b.section("naval", text("Naval"));
    b.meter("subs", Who::named("Submarines"), known(40), known(200));
    let air = "Air Doctrine and Airborne Operations";
    b.section("air", text(air)).caption(text("Not Chosen"));
    let m = b.build().unwrap().into_model();
    let body = Rect::new(0.0, 0.0, 480.0, 400.0);
    let open = draw_with(&kit, &cx, &m, None, &MeterState::default(), body);
    assert!(open.layout.visible.iter().any(|p| p.key == RowKey::from("armour")));
    let mut focused = MeterState::default();
    focused.list.focus = Some(MeterTarget::Row(RowKey::from("land")));
    focused.list.keyboard = true;
    let (state, _) = Meters::reduce(&m, &open.layout, &focused, &widget_core::Input::Key { nav: widget_core::Nav::Activate, mods: widget_core::Mods::default(), time_ms: 0 }, &cx);
    assert_eq!(state.folded, [RowKey::from("land")], "activating a section head folds it");
    let folded = draw_with(&kit, &cx, &m, None, &state, body);
    let shown: Vec<&str> = folded.layout.visible.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(shown, ["land", "naval", "subs", "air"], "its meters are not drawn, the next section's are");
    assert!(folded.layout.extent < open.layout.extent, "and the widget closes up");
    assert_eq!(MeterState::default().with_saved(&state.saved()).folded, state.folded, "the saved fold restores the same sections");
    let air_target = MeterTarget::Row(RowKey::from("air"));
    assert!(crate::meter::tooltip(&m, &open.layout, &air_target).is_none());
    let narrow = draw(&kit, &m, 240.0, 400.0);
    let tip = crate::meter::tooltip(&m, &narrow.layout, &air_target).expect("a shortened section gives its full name on hover");
    assert_eq!(tip.title, air);
    assert_eq!(tip.sub.as_deref(), Some("Not Chosen"));
    focused.list.focus = Some(air_target);
    let (state, _) = Meters::reduce(&m, &open.layout, &focused, &widget_core::Input::Key { nav: widget_core::Nav::Activate, mods: widget_core::Mods::default(), time_ms: 0 }, &cx);
    assert!(state.folded.is_empty(), "a folder with nothing to show cannot hide a future choice");
}

#[test]
fn a_pair_flag_with_no_name_beside_it_carries_its_tag_when_its_picture_fails() {
    let kit = Kit::new();
    let cx = kit.cx();
    let failed = |tag: &str, name: &str| Who::named(name).art(Art::missing(tag, widget_core::flag::NOT_RECORDED));
    let mut b = MeterBuilder::new(1, "Within Level", Format::Integer);
    b.pair("GER>SLO", failed("GER", "German Reich"), failed("SLO", "Slovakia"), known(40), known(100));
    let m = b.build().unwrap().into_model();
    let cols = Cols::of(&m.rows);
    let mut f = compose(&m.rows, &cols, &m.spec.0, 0);
    let columns = Columns::fit(Presence::of(&m), crate::meter::row::Widths { figure: figure_width(&f, &cx), name: crate::meter::row::name_width(&f, &cx), ..Default::default() }, 400.0, &m.spec.0, &cx);
    let row = place(&mut f, None, (0.0, 400.0), &columns, &m.spec.0, &cx);
    let mut out: Out<()> = Out::new();
    let key = scene_marks::Key::of("pair meter");
    crate::meter::row::draw(&mut out, key, &row, None, &cx);
    let mut scene = Scene::new();
    scene.reconcile(out.finish().0, Fades::NONE);
    let tagged: Vec<bool> = row.marks.iter().enumerate().filter(|(_, mk)| matches!(mk, crate::meter::row::Mark::Art { .. })).map(|(n, _)| scene.painted_bounds(key.child(n).child("tag")).is_some()).collect();
    assert_eq!(tagged, [true, false], "the overlord's flag stands without its name and carries its tag; the subject's sits beside its name and stays a plain hatch");
}

#[test]
fn meter_rows_show_names_beside_flags_whole_cut_after_a_word_or_not_at_all_and_flags_alone_give_the_track_their_room() {
    let kit = Kit::new();
    let flag = |tag: &str, name: &str| Who::named(name).art(Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag));
    let long = "Grand Duchy of the Western Marches and Isles";
    let mut b = MeterBuilder::new(10, "Progress", Format::Integer);
    b.meter("VES", flag("VES", "Vessin"), Value::known(Fixed::integer(4)), Value::known(Fixed::integer(10)));
    b.meter("GDW", flag("GDW", long), Value::known(Fixed::integer(6)), Value::known(Fixed::integer(10)));
    let m = b.build().unwrap().into_model();
    let said = |d: &Drawn, k: &str| -> String {
        placed(&d.layout, k).row.marks.iter().filter_map(|mk| match mk {
            crate::meter::row::Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()),
            _ => None,
        }).filter(|t| t.chars().any(char::is_alphabetic)).collect()
    };
    let (mut named, mut bare) = (0, 0);
    for w in [1200.0, 900.0, 600.0, 420.0, 330.0, 240.0, 180.0] {
        let d = draw(&kit, &m, w, 300.0);
        let (ves, gdw) = (said(&d, "VES"), said(&d, "GDW"));
        if d.layout.columns.names.named() {
            assert!(ves == "Vessin" && widget_core::testing::beside_flag(&gdw, long), "at {w} px names beside flags are whole or cut after a word: {ves:?} {gdw:?}");
            named += 1;
        } else {
            assert!(ves.is_empty() && gdw.is_empty(), "at {w} px the flags stand alone together: {ves:?} {gdw:?}");
            assert_eq!(d.layout.columns.name, 0.0, "at {w} px flags alone keep no empty name column, so the track has the room");
            bare += 1;
        }
        assert_eq!(placed(&d.layout, "GDW").row.spoken.name, long, "at {w} px the whole name is spoken");
    }
    assert!(named > 0 && bare > 0, "a wide meter names its flags and a narrow one shows them alone: {named} {bare}");
    let unnamed = draw_with(&kit, &kit.cx().naming(false), &m, None, &MeterState::default(), Rect::new(0.0, 0.0, 1200.0, 300.0));
    assert!(said(&unnamed, "VES").is_empty() && said(&unnamed, "GDW").is_empty(), "with country names off the flags stand alone however wide the meter");
}

#[test]
fn the_note_column_keeps_one_form_across_readings_and_rows_out_of_sight() {
    let kit = Kit::new();
    let cx = kit.cx();
    let long = "13,023.75 / 16,250.00 decrypted of the cipher's whole threshold";
    let reading = |hour: i32, wide: bool| {
        let mut b = MeterBuilder::new(hour, "Progress", Format::Integer);
        for k in 0..12 {
            let note = if wide && k == 11 { long } else { "11 / 12" };
            let short = if wide && k == 11 { "13.0K / 16.2K" } else { "11/12" };
            let _ = b.meter(&format!("r{k}"), Who::named("Greater Italy"), known(40), known(100)).note(text(note)).short_note(text(short));
        }
        b.build().unwrap().into_model()
    };
    let body = Rect::new(0.0, 0.0, 900.0, 120.0);
    let state = MeterState::default();
    let wide = reading(1, true);
    let first = Meters::layout(&wide, None, &state, body, &cx);
    assert!(first.columns.short, "a note too wide in a row out of sight still sets the column's form");
    let narrow = reading(2, false);
    let previous = widget_core::Previous { model: &wide, next: None, state: &state, body, layout: first };
    let kept = Meters::relayout(&narrow, None, &state, body, &cx, previous);
    assert!(kept.columns.short, "the next reading keeps the short form rather than flipping back");
    let fresh = Meters::layout(&narrow, Some(&wide), &state, body, &cx);
    assert!(fresh.columns.short, "a form the next reading needs is taken now, so playback switches once");
    assert!(!Meters::layout(&narrow, None, &state, body, &cx).columns.short, "a set whose notes all fit shows them whole");
}
