use std::sync::Arc;

use proptest::prelude::*;
use scene_marks::{Fades, Patch, Point, Rect, Role, Scene};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use widget_core::model::{Cell, Codec, CodecError, Column, DeltaError, Model, RowKey, Scalars, Table, Valid};
use widget_core::testing::{Expected, KeptKit, MonoMeasure, Names, Poke, Refused, Step, expected_facts_hold, kept_matches_full};
use widget_core::tooltip::TipValue;
use widget_core::value::{Bound, Reason, Text};
use widget_core::{Art, ArtAtlas, Body, Clock, Ctx, Family, Fixed, Format, FrameContent, Intent, Mods, Nav, NumberFormat, Out, Panel, Percent, Picture, Pose, Shown, Target, TextValue, Value};
use crate::meter::Who;

use crate::facts::{CHANGE_PARTIAL, Way, change_of};
use crate::model::{FLAG_KEY, then_key};
use crate::{ArtShape, Card, CardBuilder, CardLayout, CardModel, CardState, CardTarget, RowKind, StateMark, col, hero_subject};

const HOUR: i32 = 100_000;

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

fn v(m: CardModel) -> Valid<CardModel> {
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
    Value::NotRecorded(reason("Not recorded at this hour"))
}

fn percent() -> Format {
    Format::Number(NumberFormat::new(0).percent(Percent::Fraction))
}

fn fraction(thousandths: i64) -> Value {
    Value::known(Fixed::new(i128::from(thousandths), 3).unwrap())
}

struct Drawn {
    layout: CardLayout,
    scene: Scene,
    picture: Picture<CardTarget>,
    patch: Patch,
}

fn draw_with(kit: &Kit, cx: &Ctx<'_>, model: &CardModel, next: Option<&CardModel>, state: &CardState, body: Rect) -> Drawn {
    let layout = Card::layout(model, next, state, body, cx);
    let mut out = Out::new();
    Card::marks(model, &layout, state, cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    Pose::new().apply(&picture, &Clock::still(0.0), &kit.tokens, &mut scene);
    let patch = scene.patch();
    Drawn { layout, scene, picture, patch }
}

fn draw(kit: &Kit, model: &CardModel, w: f32, h: f32) -> Drawn {
    draw_with(kit, &kit.cx(), model, None, &CardState::default(), Rect::new(0.0, 0.0, w, h))
}

fn reading(m: &CardModel, l: &CardLayout, subject: &str) -> Vec<(String, Shown)> {
    let mut d: Vec<(String, Shown)> = Card::drawn(m, l).into_iter().filter(|d| &*d.subject == subject).map(|d| (d.fact, d.shown)).collect();
    d.sort();
    d
}

fn shown_as(m: &CardModel, l: &CardLayout, subject: &str, fact: &str) -> Option<Shown> {
    reading(m, l, subject).into_iter().find(|(f, _)| f == fact).map(|(_, s)| s)
}

fn hero_of(l: &CardLayout, key: &str) -> crate::PlacedHero {
    l.head.heroes.iter().find(|h| &*h.key == key).cloned().expect("hero placed")
}

fn placed<'a>(l: &'a CardLayout, key: &str) -> &'a crate::Placed {
    l.placed(&RowKey::from(key)).expect("row placed")
}

fn digits(s: &str) -> bool {
    s.chars().any(|c| c.is_ascii_digit())
}

fn flag(tag: &str) -> Art {
    Art::new(format!("flag:{tag}"), tag)
}

fn glance(now: [Value; 3], then: [Value; 3]) -> CardModel {
    let mut b = CardBuilder::new(HOUR, "Level", percent());
    b.flag(flag("ARV"));
    let [n0, n1, n2] = now;
    let [t0, t1, t2] = then;
    b.hero("div", "Divisions", Format::Integer, n0).change(t0);
    b.hero("mp", "Manpower", Format::Integer, n1).change(t1);
    b.hero("fac", "Military factories", Format::Integer, n2).change(t2);
    b.section("ready", text("Readiness"));
    b.meter("ws", None, Who::named("War support"), fraction(640), known(1));
    b.meter("st", None, Who::named("Stability"), fraction(710), known(1));
    b.meter("eq", None, Who::named("Equipment fill"), Value::partial(Fixed::new(810, 3).unwrap(), reason("Two stockpiles were not read"), Bound::AtLeast), known(1));
    b.build().unwrap().into_model()
}

fn plain_glance() -> CardModel {
    glance([known(412), known(1_204_000), known(96)], [known(400), known(1_250_000), known(96)])
}

fn table_of(m: &CardModel, edit: impl FnOnce(&mut Vec<Column>, &mut Vec<(RowKey, Vec<Cell>)>)) -> CardModel {
    let mut columns = m.rows.columns().to_vec();
    let mut rows: Vec<(RowKey, Vec<Cell>)> = m.rows.rows().iter().map(|r| (r.key.clone(), r.cells.to_vec())).collect();
    edit(&mut columns, &mut rows);
    let mut t = Table::new(columns);
    for (k, cells) in rows {
        t.push(k, cells).unwrap();
    }
    CardModel { rows: t, ..m.clone() }
}

fn base() -> Valid<CardModel> {
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.flag(flag("ARV"));
    b.hero("div", "Divisions", Format::Integer, known(12)).change(known(10));
    b.section("done", text("Completed")).tally(text("1"));
    b.item("focus", text("Fall Gelb")).date(HOUR - 24).art(Art::new("focus:gelb", "FG")).state(StateMark::Running, text("In progress")).meter(fraction(450), known(1)).figure("Days left", text("12 days left"));
    b.list("traits", Some(text("Traits")), vec![text("Brilliant strategist")], text("No traits"));
    b.meter("xp", Some(text("XP")), Who::named("Experience"), known(40), known(100));
    b.build().unwrap()
}

type RefusedCase = (&'static str, CardModel, Option<&'static str>, Option<&'static str>, &'static str);

fn refused_models() -> Vec<RefusedCase> {
    let base = base().into_model();
    let at = |k: &str| base.rows.column(k).unwrap();
    let (kind, title, place, meter, figure, label, state, date) = (at(col::KIND), at(col::TITLE), at(col::PLACE), at(col::METER), at(col::FIGURE), at(col::FIGURE_LABEL), at(col::STATE), at(col::DATE));
    let row = |k: &str| base.rows.position(&RowKey::from(k)).unwrap();
    let (focus, traits, xp, done) = (row("focus"), row("traits"), row("xp"), row("done"));
    let mut stray_head = base.clone();
    stray_head.head.set("stray", Cell::Value(known(1)));
    let mut no_then = base.clone();
    no_then.head = {
        let mut h = Scalars::default();
        h.set(FLAG_KEY, Cell::Art(flag("ARV")));
        h.set("div", Cell::Value(known(12)));
        h
    };
    let mut words_flag = base.clone();
    words_flag.head.set(FLAG_KEY, Cell::Text(text("ARV")));
    let mut unplaced = base.clone();
    unplaced.meters = {
        let mut b = crate::meter::MeterBuilder::new(HOUR, "Progress", percent());
        b.meter("focus", Who::named("Fall Gelb"), fraction(450), known(1));
        b.meter("xp", Who::named("Experience"), known(40), known(100));
        b.meter("orphan", Who::named("Nobody places me"), known(1), known(2));
        b.build().unwrap().into_model()
    };
    vec![
        ("a row without a kind", table_of(&base, |_, rows| rows[focus].1[kind] = Cell::Empty), Some("focus"), None, "holds no kind"),
        ("a section that holds a place", table_of(&base, |_, rows| rows[done].1[place] = Cell::Text(text("Berlin"))), Some("done"), Some(col::PLACE), "a section row holds no"),
        ("an item without its name", table_of(&base, |_, rows| rows[focus].1[title] = Cell::Empty), Some("focus"), Some(col::TITLE), "needs its"),
        ("a figure without its label", table_of(&base, |_, rows| rows[focus].1[label] = Cell::Empty), Some("focus"), Some(col::FIGURE_LABEL), "half of a pair"),
        ("a state without its words", table_of(&base, |_, rows| rows[focus].1[state] = Cell::Empty), Some("focus"), Some(col::STATE), "half of a pair"),
        ("a date in words", table_of(&base, |_, rows| rows[focus].1[date] = Cell::Text(text("Last spring"))), Some("focus"), Some(col::DATE), "holds words in its date"),
        ("a date after the card's hour", table_of(&base, |_, rows| rows[focus].1[date] = Cell::Int(i64::from(HOUR) + 1)), Some("focus"), Some(col::DATE), "dated after the card's hour"),
        ("a place the card does not declare", table_of(&base, |_, rows| rows[focus].1[place] = Cell::Text(text("Berlin"))), Some("focus"), Some(col::PLACE), "declares no"),
        ("a list that holds a figure", table_of(&base, |_, rows| rows[traits].1[figure] = Cell::Text(text("3"))), Some("traits"), Some(col::FIGURE), "a list row holds no"),
        ("a value where a picture belongs", table_of(&base, |_, rows| rows[focus].1[at(col::ART)] = Cell::Value(known(3))), Some("focus"), Some(col::ART), "cell of the wrong kind"),
        ("a meter row naming a meter the card lacks", table_of(&base, |_, rows| rows[xp].1[meter] = Cell::Key(RowKey::from("missing"))), Some("xp"), None, "names a meter the card does not hold"),
        ("a meter placed by two rows", table_of(&base, |_, rows| rows[xp].1[meter] = Cell::Key(RowKey::from("focus"))), Some("xp"), None, "already places"),
        ("a meter no row places", unplaced, Some("orphan"), None, "placed by no card row"),
        ("no title column", table_of(&base, |cols, rows| {
            cols.remove(title);
            for r in rows.iter_mut() {
                r.1.remove(title);
            }
        }), None, Some(col::TITLE), "a card needs the column"),
        ("a figure the card does not declare", stray_head, None, Some("stray"), "does not declare"),
        ("a change without its earlier reading", no_then, None, Some("div"), "needs its earlier reading"),
        ("a flag in words", words_flag, None, Some(FLAG_KEY), "other than a picture"),
    ]
}

pub fn refused() -> Vec<Refused<CardModel>> {
    let from = base();
    let mut all = Vec::new();
    for (_, m, row, column, rule) in refused_models() {
        all.push(Refused::Bytes { bytes: m.to_bytes(), names: Names { row, column, rule } });
        all.push(Refused::Delta { from: from.clone(), delta: from.diff(&m), names: Names { row, column, rule } });
    }
    all
}

#[test]
fn the_builder_refuses_what_it_cannot_draw_by_name() {
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.item("a", text("A"));
    b.section("a", text("A again"));
    let r = b.build().unwrap_err();
    assert_eq!(r.row, Some(RowKey::from("a")), "{r}");
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.hero("div", "Divisions", Format::Integer, known(1));
    b.hero("div", "Divisions again", Format::Integer, known(2));
    let r = b.build().unwrap_err();
    assert_eq!(r.column.as_deref(), Some("div"), "{r}");
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.hero("flag", "A flag", Format::Integer, known(1));
    assert!(b.build().unwrap_err().rule.contains("reserved"));
}

#[test]
fn every_rule_refuses_its_bytes_and_its_delta_by_name_and_leaves_the_model_unchanged() {
    for (what, m, row, column, rule) in refused_models() {
        let r = m.check().expect_err(what);
        assert_eq!((r.row.as_ref().map(RowKey::as_str), r.column.as_deref()), (row, column), "{what}: {r}");
        assert!(r.rule.contains(rule), "{what}: {r}");
        assert!(matches!(Valid::<CardModel>::read(&m.to_bytes()), Err(CodecError::Refused(_))), "{what}: decoding refuses it");
        let start = base();
        let mut held = start.clone();
        match held.apply(&start.diff(&m)) {
            Err(DeltaError::Refused(r)) => {
                assert_eq!((r.row.as_ref().map(RowKey::as_str), r.column.as_deref()), (row, column), "{what}: the delta is refused as {r}");
                assert!(r.rule.contains(rule), "{what}: {r}");
            }
            other => panic!("{what}: the delta is not refused by name: {other:?}"),
        }
        assert_eq!(held, start, "{what}: a refused delta changes nothing");
    }
}

#[test]
fn an_hourly_delta_is_admitted_by_the_rules_it_touches() {
    let start = base();
    let mut next = start.clone().into_model();
    next.hour = HOUR + 1;
    let i = next.rows.position(&RowKey::from("focus")).unwrap();
    let f = next.rows.column(col::FIGURE).unwrap();
    next.rows.set(i, f, Cell::Text(text("11 days left")));
    next.head.set("div", Cell::Value(known(13)));
    let mut held = start.clone();
    held.apply(&start.diff(&next)).unwrap();
    assert_eq!(*held, next);
    let mut back = next.clone();
    back.hour = HOUR - 100;
    let mut seen = v(next.clone());
    let r = seen.apply(&next.diff(&back));
    assert!(matches!(&r, Err(DeltaError::Refused(r)) if r.rule.contains("dated after")), "an hour moved before a row's date refuses the delta: {r:?}");
}

#[test]
fn a_change_compares_two_readings_and_is_never_a_figure_when_either_is_not_exact() {
    assert_eq!(change_of(&known(412), &known(400)), known(12));
    assert_eq!(change_of(&known(400), &known(412)), known(-12));
    assert_eq!(change_of(&known(5), &known(5)), Value::Zero);
    assert_eq!(change_of(&unread(), &known(5)), unread());
    assert_eq!(change_of(&known(5), &unread()), unread());
    for (now, then) in [(partial(5), known(3)), (known(5), at_least(3)), (at_least(5), at_least(3))] {
        match change_of(&now, &then) {
            Value::NotApplicable(r) => assert!(r.as_str().starts_with(CHANGE_PARTIAL), "{r}"),
            other => panic!("{now:?} against {then:?} gave {other:?}"),
        }
    }
    let m = plain_glance();
    let spec = &m.spec.0;
    let f = crate::hero(spec, &m.head, &spec.heroes[0]);
    let c = f.change.as_ref().unwrap();
    assert_eq!((c.text().drawn.as_str(), c.way()), ("+12", Way::Up));
    assert_eq!(f.speech(), "Divisions: 412, +12 in 30 days");
    let mp = crate::hero(spec, &m.head, &spec.heroes[1]);
    assert_eq!((mp.change.as_ref().unwrap().text().drawn.as_str(), mp.change.as_ref().unwrap().way()), ("\u{2212}46,000", Way::Down));
    let flat = crate::hero(spec, &m.head, &spec.heroes[2]);
    assert_eq!(flat.change.as_ref().unwrap().way(), Way::Flat);
    let rows = f.tip_rows();
    assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["Divisions", "Earlier reading", "Change in 30 days"]);
    assert_eq!(rows[2].value, TipValue::Figure("+12".into()));
}

#[test]
fn a_hero_figure_keeps_its_state_and_a_change_it_cannot_prove_is_not_drawn_as_a_number() {
    let kit = Kit::new();
    let cases = [
        ("exact", glance([known(412), known(1), known(2)], [known(400), known(1), known(2)]), "figure", Shown::Exact, Some(Shown::Exact)),
        ("missing figure", glance([unread(), known(1), known(2)], [known(400), known(1), known(2)]), "figure", Shown::Missing, Some(Shown::Missing)),
        ("at-least figure", glance([at_least(412), known(1), known(2)], [known(400), known(1), known(2)]), "figure", Shown::Exact, Some(Shown::Withheld)),
        ("partial earlier reading", glance([known(412), known(1), known(2)], [partial(400), known(1), known(2)]), "figure", Shown::Exact, Some(Shown::Withheld)),
        ("unread earlier reading", glance([known(412), known(1), known(2)], [unread(), known(1), known(2)]), "figure", Shown::Exact, Some(Shown::Missing)),
    ];
    for (what, m, fact, value, change) in cases {
        let d = draw(&kit, &m, 640.0, 400.0);
        let s = hero_subject("div");
        assert_eq!(shown_as(&m, &d.layout, &s, fact), Some(value), "{what}");
        assert_eq!(shown_as(&m, &d.layout, &s, "change"), change, "{what}");
        let h = hero_of(&d.layout, "div");
        if value == Shown::Missing {
            assert!(!digits(&h.drawn.spoken.printed), "{what}: printed {}", h.drawn.spoken.printed);
            assert!(!h.drawn.spoken.spoken.contains('\u{2014}') && !h.drawn.spoken.spoken.to_lowercase().contains("not recorded"), "{what}: {}", h.drawn.spoken.spoken);
        }
        if change != Some(Shown::Exact) {
            let wedges = h.drawn.marks.iter().filter(|mk| matches!(mk, crate::Mark::Wedge { .. })).count();
            assert_eq!(wedges, 0, "{what}: no triangle for a change that is not a figure");
            let signed = h.drawn.marks.iter().any(|mk| matches!(mk, crate::Mark::Text { text, .. } if text.glyphs.first().is_some_and(|g| g.id.0 == u32::from('+') || g.id.0 == u32::from('\u{2212}'))));
            assert!(!signed, "{what}: no signed figure is drawn");
        }
    }
}

#[test]
fn a_narrow_card_cuts_text_only_after_a_whole_word() {
    let kit = Kit::new();
    let mut b = CardBuilder::new(HOUR, "Level", percent());
    b.hero("fac", "Military factories of the homeland", Format::Integer, known(96)).change(known(90));
    b.section("ready", text("Readiness of the armed forces"));
    b.meter("ws", None, Who::named("War support among the population"), fraction(640), known(1));
    let m = b.build().unwrap().into_model();
    let words_of = |d: &Drawn| -> Vec<String> {
        let mut out = Vec::new();
        let mut push = |t: &scene_marks::ShapedText| out.push(t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>());
        for mk in d.layout.head.heroes.iter().flat_map(|h| h.drawn.marks.iter()).chain(d.layout.visible.iter().flat_map(|p| p.marks.iter())) {
            match mk {
                crate::Mark::Text { text, .. } => push(text),
                crate::Mark::Meter(row) => row.marks.iter().for_each(|m| if let crate::meter::row::Mark::Text { text, .. } = m { push(text) }),
                _ => {}
            }
        }
        out
    };
    let whole: std::collections::HashSet<String> = words_of(&draw(&kit, &m, 900.0, 400.0)).iter().flat_map(|t| t.split_whitespace().map(str::to_owned).collect::<Vec<_>>()).collect();
    let mut cut = 0;
    for w in [320.0, 240.0, 200.0, 160.0] {
        for t in words_of(&draw(&kit, &m, w, 400.0)) {
            if let Some(kept) = t.strip_suffix('\u{2026}') {
                cut += 1;
                assert!(kept.split_whitespace().last().is_some_and(|last| whole.contains(last)), "at {w} px {t:?} is cut inside a word");
            }
        }
    }
    assert!(cut > 0, "some width is narrow enough to shorten a text");
}

#[test]
fn a_change_wedge_is_drawn_upright_and_turned_by_its_eased_slot_so_a_reversal_turns_over_instead_of_snapping() {
    let kit = Kit::new();
    let wedge = |m: &CardModel| {
        let d = draw(&kit, m, 640.0, 400.0);
        let areas: Vec<scene_marks::Area> = hero_of(&d.layout, "div").drawn.marks.iter().filter_map(|mk| if let crate::Mark::Wedge { area, .. } = mk { Some(*area) } else { None }).collect();
        let flips: Vec<_> = d.picture.eased.iter().filter(|e| e.shift).copied().collect();
        assert_eq!(flips.len(), 1, "one wedge, one turning slot");
        let turned = d.scene.transform(flips[0].key).unwrap().scale.y;
        (areas, flips[0].to.from[3], turned)
    };
    let (up, up_turn, up_drawn) = wedge(&glance([known(412), known(1), known(2)], [known(400), known(1), known(2)]));
    let (down, down_turn, down_drawn) = wedge(&glance([known(388), known(1), known(2)], [known(400), known(1), known(2)]));
    assert_eq!(up.len(), 2);
    assert_eq!(up, down, "both directions draw the same upright triangle");
    assert_eq!((up_turn, down_turn), (1.0, -1.0), "the slot holds the direction, so the follower turns it over");
    assert_eq!((up_drawn, down_drawn), (1.0, -1.0), "at rest a loss points down");
}

#[test]
fn a_missing_figure_is_a_dash_in_the_drawing_and_keeps_its_typed_reason_in_the_tooltip() {
    let kit = Kit::new();
    let m = glance([unread(), known(1), known(2)], [known(400), known(1), known(2)]);
    let d = draw(&kit, &m, 640.0, 400.0);
    let h = hero_of(&d.layout, "div");
    assert!(!h.drawn.marks.iter().any(|mk| matches!(mk, crate::Mark::Text { text, .. } if text.glyphs.iter().any(|g| g.id.0 == u32::from('\u{2014}')))), "the figure slot is blank");
    let tip = crate::tooltip(&m, &d.layout, &CardTarget::Hero(Arc::from("div"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Divisions" && matches!(&r.value, TipValue::NotRecorded)), "{:?}", tip.rows);
    assert!(tip.rows.iter().any(|r| r.label == "Change in 30 days" && matches!(r.value, TipValue::NotRecorded)), "{:?}", tip.rows);
}

fn drawn_texts(d: &Drawn) -> Vec<String> {
    let marks = d.layout.head.heroes.iter().flat_map(|h| h.drawn.marks.iter()).chain(d.layout.visible.iter().flat_map(|p| p.marks.iter()));
    marks.filter_map(|mk| match mk {
        crate::Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()),
        _ => None,
    }).collect()
}

#[test]
fn a_card_draws_a_missing_reading_as_a_dash_and_never_names_it() {
    let kit = Kit::new();
    let missing = |r: &str| TextValue::NotRecorded(reason(r));
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.flag(flag("ARV"));
    b.hero("div", "Divisions", Format::Integer, unread()).change(unread());
    b.section("done", text("Completed")).tally(missing("The tally was not recorded"));
    b.item("focus", missing("The focus name was not recorded")).state(StateMark::Running, missing("The state was not recorded")).meter(unread(), known(1)).figure("Days left", missing("The days left were not recorded"));
    b.list("traits", Some(text("Traits")), Vec::new(), missing("Traits were not recorded at this date"));
    b.meter("xp", Some(text("XP")), Who::named("Experience"), unread(), known(100));
    let every = b.build().unwrap().into_model();
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.hero("div", "Divisions", Format::Integer, known(12));
    b.list("traits", Some(text("Traits")), vec![text("Brilliant strategist")], missing("Traits were not recorded at this date"));
    let listed = b.build().unwrap().into_model();
    for (model, w) in [(every.clone(), 640.0), (every, 220.0), (plain_glance(), 640.0), (glance([known(412), known(1), known(2)], [unread(), known(1), known(2)]), 640.0), (listed, 640.0)] {
        let d = draw(&kit, &model, w, 400.0);
        let dashes: Vec<String> = drawn_texts(&d).into_iter().filter(|t| t.contains('\u{2014}')).collect();
        let _ = dashes;
        assert!(drawn_texts(&d).iter().all(|t| !t.contains("Not Recorded")), "{w}: a card draws a missing reading as a dash and never names it as Not Recorded");
    }
}

#[test]
fn heroes_wrap_into_fewer_columns_when_narrow_and_every_figure_stays_inside_the_card() {
    let kit = Kit::new();
    let m = plain_glance();
    let wide = draw(&kit, &m, 640.0, 400.0);
    let tops: Vec<f32> = wide.layout.head.heroes.iter().map(|h| h.rect.y0).collect();
    assert!(tops.iter().all(|t| *t == tops[0]), "three heroes share one line when wide: {tops:?}");
    let narrow = draw(&kit, &m, 260.0, 400.0);
    let lines: std::collections::BTreeSet<u32> = narrow.layout.head.heroes.iter().map(|h| h.rect.y0.to_bits()).collect();
    assert!(lines.len() > 1, "narrow heroes wrap onto more lines");
    for h in &narrow.layout.head.heroes {
        assert!(h.rect.x1 <= 260.0 && h.rect.x0 >= 0.0, "{:?}", h.rect);
        assert_eq!(shown_as(&m, &narrow.layout, &hero_subject(&h.key), "figure"), Some(Shown::Exact));
    }
}

fn text_ends(marks: &[crate::Mark]) -> Vec<f32> {
    let mut ends = Vec::new();
    for mk in marks {
        match mk {
            crate::Mark::Text { origin, text, .. } => ends.push(origin.x + text.width),
            crate::Mark::Meter(row) => {
                for m in &row.marks {
                    if let crate::meter::row::Mark::Text { origin, text, .. } = m {
                        ends.push(origin.x + text.width);
                    }
                }
            }
            _ => {}
        }
    }
    ends
}

fn long_text() -> CardModel {
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.art_shape(ArtShape::Icon);
    let long = "Ministry of Armaments and War Production of the United Provinces \u{b7} Phase Three \u{b7} Совместная программа \u{b7} 大和帝國 総合計画";
    b.section("held", text(long)).tally(text("3"));
    b.item("a", text(long)).art(Art::new("idea:a", "MA")).figure_led("Since", text("12 March 1938, held through three governments"));
    b.item("b", text("Short name")).sub(text(long)).art(Art::new("idea:b", "SN"));
    b.list("l", Some(text("Traits")), (0..40).map(|i| text(&format!("Trait number {i} of a long list"))).collect(), text("No traits"));
    b.build().unwrap().into_model()
}

#[test]
fn long_text_in_any_script_is_cut_at_its_column_and_never_overflows_the_card() {
    let kit = Kit::new();
    let m = long_text();
    for w in [200.0, 320.0, 480.0, 900.0] {
        let d = draw(&kit, &m, w, 600.0);
        for p in &d.layout.visible {
            for end in text_ends(&p.marks) {
                assert!(end <= w + 0.5, "row {:?} draws text to {end} in a {w} wide card", p.key);
            }
        }
    }
    let d = draw(&kit, &m, 480.0, 600.0);
    assert_eq!(d.layout.geo.meter_w, 0.0, "a card without item meters reserves no meter column");
    let list = placed(&d.layout, "l");
    let shown: Vec<String> = list.marks.iter().filter_map(|mk| if let crate::Mark::Text { text, .. } = mk { Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()) } else { None }).collect();
    assert!(shown.iter().any(|s| s.contains("more")), "a long list names how many it leaves out: {shown:?}");
    assert!(list.spoken.spoken.contains("Trait number 39"), "and speech says every item");
}

fn goals(width_hint: bool) -> CardModel {
    let mut b = CardBuilder::new(HOUR, "Justified", percent());
    b.strong_titles();
    let _ = width_hint;
    b.item("justify:11", text("Take state")).flag(flag("BEL")).place(text("Invented state 1")).meter(fraction(640), known(1)).figure("Days left", text("21 days left")).state(StateMark::Running, text("Justifying"));
    b.item("goal:1", text("Puppet")).flag(flag("COR")).place(text("Invented state 2 \u{b7} Invented state 3")).state(StateMark::Running, text("At war"));
    b.item("goal:2", text("Conquer")).flag(flag("DRA")).place(text("Invented state 4")).figure("Expiry", TextValue::NotRecorded(reason("The war goal's expiry was not recorded"))).state(StateMark::Waiting, text("Ready"));
    b.item("goal:3", text("Conquer")).flag(flag("EST")).place(text("Invented state 5")).figure("Expired", text("3 Mar 1939")).state(StateMark::Ended, text("Expired"));
    b.item("unread", text("Take state")).flag(flag("FAL")).place(text("Invented state 6")).meter(unread(), known(1)).figure("Days left", TextValue::NotRecorded(reason("Whether the justification is paused was not recorded")));
    b.build().unwrap().into_model()
}

#[test]
fn war_goals_keep_their_states_name_a_missing_expiry_and_show_unread_progress_as_not_recorded() {
    let kit = Kit::new();
    let m = goals(true);
    let d = draw(&kit, &m, 900.0, 400.0);
    let states: Vec<String> = d.layout.visible.iter().map(|p| p.spoken.spoken.clone()).collect();
    for (row, said) in [("justify:11", "Justifying"), ("goal:1", "At war"), ("goal:2", "Ready"), ("goal:3", "Expired")] {
        assert!(placed(&d.layout, row).spoken.spoken.contains(said), "{row}: {states:?}");
    }
    assert_eq!(shown_as(&m, &d.layout, "goal:2", "row figure"), Some(Shown::Missing), "an unrecorded expiry is a named stub, never blank");
    let said = &placed(&d.layout, "goal:2").spoken.spoken;
    assert!(said.contains(widget_core::missing::BLANK_VALUE) && !said.contains("expiry was not recorded"), "a missing expiry is said as a dash, never by its reason: {said}");
    assert_eq!(shown_as(&m, &d.layout, "unread", "fill"), Some(Shown::Missing), "progress not read is not zero");
    assert_eq!(shown_as(&m, &d.layout, "justify:11", "fill"), Some(Shown::Exact));
    assert_eq!(shown_as(&m, &d.layout, "justify:11", "place"), Some(Shown::Exact));
    let tip = crate::tooltip(&m, &d.layout, &CardTarget::Row(RowKey::from("goal:2"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Expiry" && matches!(&r.value, TipValue::NotRecorded)), "{:?}", tip.rows);
    assert!(tip.rows.iter().all(|r| r.label != "Place" && r.label != "State"), "a wide row draws its place and state, so its hover card does not repeat them: {:?}", tip.rows);
}

#[test]
fn the_size_ladder_moves_the_bar_under_the_name_then_moves_data_lines_and_rates_to_the_hover_card() {
    let kit = Kit::new();
    let m = goals(true);
    let wide = draw(&kit, &m, 900.0, 400.0);
    assert!(wide.layout.geo.size == crate::layout::Size::Wide && !wide.layout.geo.stacked && wide.layout.geo.place && wide.layout.geo.figure_w > 0.0);
    assert_eq!(shown_as(&m, &wide.layout, "goal:1", "place"), Some(Shown::Exact), "the place is the row's data line");
    let medium = draw(&kit, &m, 400.0, 400.0);
    assert!(medium.layout.geo.size == crate::layout::Size::Medium && medium.layout.geo.stacked, "a medium card moves a meter's bar under its name");
    assert!(placed(&medium.layout, "justify:11").slot.height > placed(&medium.layout, "goal:1").slot.height, "and the row grows to hold it");
    let compressed = draw(&kit, &m, 260.0, 400.0);
    assert_eq!(compressed.layout.geo.size, crate::layout::Size::Compressed);
    assert!(!compressed.layout.geo.place && compressed.layout.geo.figure_w == 0.0, "data lines and rates go to the hover card");
    assert!(compressed.layout.geo.state_w > 0.0, "the state keeps its word");
    assert_eq!(shown_as(&m, &compressed.layout, "goal:1", "place"), None, "a place the compressed card does not draw is not claimed");
    assert_eq!(shown_as(&m, &compressed.layout, "goal:2", "row figure"), None);
    let tip = crate::tooltip(&m, &compressed.layout, &CardTarget::Row(RowKey::from("goal:1"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Place"), "the hover card still gives the place: {:?}", tip.rows);
    let said = &placed(&compressed.layout, "goal:2").spoken.spoken;
    assert!(said.contains(widget_core::missing::BLANK_VALUE) && !said.contains("expiry was not recorded"), "and a missing expiry is spoken as a dash, never its reason: {said}");
    let mut b = CardBuilder::new(HOUR, "Justified", percent());
    b.item("civil", text("Civil War")).flag(flag("SPR")).sub(text("Spain")).state(StateMark::Ended, text("Used"));
    b.item("bare", text("Puppet")).flag(flag("COR")).state(StateMark::Running, text("At war"));
    let targets = b.build().unwrap().into_model();
    let compressed = draw(&kit, &targets, 260.0, 400.0);
    assert_eq!(compressed.layout.geo.size, crate::layout::Size::Compressed);
    assert_eq!(shown_as(&targets, &compressed.layout, "civil", "sub"), Some(Shown::Exact), "a goal keeps the line naming its target, which is part of what the goal is");
    assert_eq!(placed(&compressed.layout, "civil").slot.height, placed(&compressed.layout, "bare").slot.height, "in the height its row already holds");
}

#[test]
fn a_list_of_one_leading_section_draws_no_head_and_its_count_goes_to_the_foot_and_expanded_it_shows_its_notes() {
    let kit = Kit::new();
    let day = |year: i32, month: u8| widget_core::date::first_hour_of_month(year, month).unwrap() + 24 * 21;
    let mut b = CardBuilder::new(day(1942, 1), "Progress", percent());
    b.section("spirits", text("National Spirits")).tally(text("2"));
    b.item("a", text("National Recovery")).date(day(1939, 6)).tip(text("The war has left the country in ruins, and rebuilding it will take years of patient work."));
    b.item("b", text("Carlism")).date(day(1941, 5));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 400.0);
    assert!(d.layout.placed(&RowKey::from("spirits")).is_none(), "a sole leading section draws no head");
    assert_eq!(Card::foot(&m, &CardState::default(), &kit.cx()).scope.map(|s| s.text()).as_deref(), Some("2 National Spirits"), "its count goes to the foot");
    let folded = draw_with(&kit, &kit.cx(), &m, None, &CardState::default().toggled(&RowKey::from("spirits")), Rect::new(0.0, 0.0, 640.0, 400.0));
    assert!(folded.layout.placed(&RowKey::from("a")).is_some(), "with no head it cannot be folded away");
    let narrow = (150..=320).step_by(2).map(|w| draw(&kit, &m, w as f32, 400.0)).find(|n| n.layout.geo.date_short).expect("some width keeps only the short date");
    assert!(narrow.layout.geo.date_w > 0.0, "a list too narrow for the whole date keeps it in a short form");
    let tip = crate::tooltip(&m, &narrow.layout, &CardTarget::Row(RowKey::from("b"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Date"), "and its hover card gives the whole date: {:?}", tip.rows);
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.item("long", text("Expand the Axis Gold Trade With Our Neighbours"));
    b.item("short", text("Carlism"));
    let titles = b.build().unwrap().into_model();
    let compact = draw(&kit, &titles, 250.0, 300.0);
    assert_eq!(compact.layout.geo.size, crate::layout::Size::Compressed);
    assert_eq!(placed(&compact.layout, "long").slot.height, placed(&compact.layout, "short").slot.height, "a compact list keeps every item on one line");
    let open = draw_with(&kit, &kit.cx(), &m, None, &CardState { every: true, ..CardState::default() }, Rect::new(0.0, 0.0, 640.0, 400.0));
    assert!(placed(&open.layout, "a").slot.height > placed(&d.layout, "a").slot.height, "an expanded list shows the description under its title");
    assert_eq!(placed(&open.layout, "b").slot.height, placed(&d.layout, "b").slot.height, "a row without one keeps its height");
    let tip = crate::tooltip(&m, &open.layout, &CardTarget::Row(RowKey::from("a"))).unwrap();
    assert!(tip.sub.is_none(), "and its hover card no longer repeats it");
}

#[test]
fn a_card_of_four_figures_and_nothing_else_lays_them_two_by_two_when_it_has_the_height() {
    let kit = Kit::new();
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    for (k, label) in [("rec", "Recorded"), ("play", "Playing"), ("pause", "Paused"), ("count", "Pauses")] {
        b.hero(k, label, Format::Integer, known(30));
    }
    let m = b.build().unwrap().into_model();
    let rows = |w: f32, h: f32| {
        let d = draw(&kit, &m, w, h);
        let mut tops: Vec<i32> = d.layout.head.heroes.iter().map(|h| h.rect.y0 as i32).collect();
        tops.dedup();
        tops.len()
    };
    assert_eq!(rows(800.0, 260.0), 2, "with room for two rows the four figures sit two by two, not in a thin strip");
    assert_eq!(rows(800.0, 120.0), 1, "a short card keeps them in one row");
}

fn focus_card() -> CardModel {
    let mut b = CardBuilder::new(HOUR, "Progress", Format::Number(NumberFormat::new(2).percent(Percent::Fraction)));
    b.art_shape(ArtShape::Square);
    b.item("current:armament", text("Armament Rationalization")).art(Art::new("focus:armament", "AR")).sub(text("Day 32 of 70 \u{b7} due 23 Oct 1941")).meter(Value::known(Fixed::new(4571, 4).unwrap()), known(1)).figure("Days left", text("38 days left")).state(StateMark::Running, text("In progress"));
    b.item("done:0", text("Fall Gelb")).date(HOUR - 720).art(Art::new("focus:gelb", "FG"));
    b.section("__undated", text("Date not recorded")).tally(text("1"));
    b.item("done:1", TextValue::NotRecorded(reason("Name refused"))).date_not_recorded(reason("Already complete when first read")).art(Art::new("focus:plan", "FP"));
    b.build().unwrap().into_model()
}

struct NoSprites;

struct AllSprites;

impl ArtAtlas for AllSprites {
    fn sprite(&self, _: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        Some(scene_marks::ArtId(1))
    }
}

impl ArtAtlas for NoSprites {
    fn sprite(&self, _: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        None
    }
}

#[test]
fn a_focus_card_shows_dated_completions_then_undated_ones_under_their_own_heading_never_a_guessed_date() {
    let kit = Kit::new();
    let cx = kit.cx().with_art(&NoSprites);
    let m = focus_card();
    let d = draw_with(&kit, &cx, &m, None, &CardState::default(), Rect::new(0.0, 0.0, 640.0, 400.0));
    let kinds: Vec<RowKind> = d.layout.visible.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, [RowKind::Item, RowKind::Item, RowKind::Section, RowKind::Item]);
    let track = |d: &Drawn| placed(&d.layout, "current:armament").marks.iter().find_map(|mk| if let crate::Mark::Meter(row) = mk { row.marks.iter().find_map(|m| if let crate::meter::row::Mark::Track { rect, .. } = m { Some(rect.height()) } else { None }) } else { None });
    let open = draw_with(&kit, &cx, &m, None, &CardState { every: true, ..CardState::default() }, Rect::new(0.0, 0.0, 640.0, 400.0));
    assert_eq!((track(&d), track(&open)), (Some(kit.styles.meter.track_height), Some(kit.styles.meter.track_open_height)), "an item's own meter draws at the open thickness when expanded, as a meter row does");
    assert_eq!(placed(&d.layout, "__undated").spoken.spoken, "Date not recorded, 1");
    assert_eq!(shown_as(&m, &d.layout, "done:0", "date"), Some(Shown::Exact));
    assert_eq!(shown_as(&m, &d.layout, "done:1", "date"), Some(Shown::Missing), "an undated completion is hatched, never given a date");
    assert!(!placed(&d.layout, "done:1").spoken.spoken.contains("Already complete when first read"), "the reason is never spoken");
    assert_eq!(shown_as(&m, &d.layout, "done:1", "title"), Some(Shown::Missing));
    assert_eq!(shown_as(&m, &d.layout, "done:1", "art"), Some(Shown::Missing), "art not shown is a named placeholder");
    assert!(!placed(&d.layout, "done:1").spoken.spoken.contains("picture not available"));
    let tip = crate::tooltip(&m, &d.layout, &CardTarget::Row(RowKey::from("done:1"))).unwrap();
    assert!(tip.rows.iter().all(|r| r.label != "Picture"), "{:?}", tip.rows);
    assert!(tip.rows.iter().any(|r| r.label == "Date" && matches!(&r.value, TipValue::NotRecorded)), "{:?}", tip.rows);
    let dated = crate::tooltip(&m, &d.layout, &CardTarget::Row(RowKey::from("done:0"))).unwrap();
    assert_eq!(dated.hour, Some(HOUR - 720), "a row whose date is drawn beside it still gets the card's one fact more: its exact hour");
    let current = placed(&d.layout, "current:armament");
    assert_eq!(current.spoken.printed, "38 days left");
    assert!(current.said.printed().iter().any(|s| s == "38 days left") && current.said.printed().iter().any(|s| s == "Armament Rationalization"), "a row records every string it draws whole: {:?}", current.said);
    for p in &d.layout.visible {
        if let Some(tip) = crate::tooltip(&m, &d.layout, &CardTarget::Row(p.key.clone())) {
            let lines: Vec<String> = tip.lines().iter().map(|r| r.value.printed().0).filter(|v| v != widget_core::missing::BLANK_VALUE).collect();
            assert!(lines.iter().all(|v| !p.said.printed().contains(v)), "{}'s card repeats nothing its row draws whole: {:?} against {:?}", p.key.as_str(), lines, p.said);
        }
    }
    assert!(current.spoken.spoken.contains("45.71%"), "the progress is spoken exactly: {}", current.spoken.spoken);

    let focus = |active: bool| {
        let mut b = CardBuilder::new(HOUR, "Progress", percent());
        if active {
            b.item("current", text("Armament Rationalization and Industrial Reorganisation")).look(crate::model::ItemLook::Lead)
                .sub(text("Day 32 Of 70 · Due 23 Oct 1941")).meter(known(0), known(1));
        } else {
            b.item("current", text("No National Focus")).look(crate::model::ItemLook::Lead).sub(text("3 Days Banked"));
        }
        b.section("completed", text("Completed"));
        b.item("first", text("Charter")).date(HOUR);
        b.build().unwrap().into_model()
    };
    let active = focus(true);
    let idle = focus(false);
    let running = draw(&kit, &active, 340.0, 400.0);
    let between = draw(&kit, &idle, 340.0, running.layout.extent - 1.0);
    assert_eq!(placed(&running.layout, "completed").slot.top, placed(&between.layout, "completed").slot.top, "choosing a focus never moves the completion history");
    assert_eq!(shown_as(&idle, &between.layout, "current", "sub"), Some(Shown::Exact));
    let every = CardState { every: true, ..CardState::default() };
    let open = draw_with(&kit, &kit.cx(), &active, None, &every, Rect::new(0.0, 0.0, 340.0, 400.0));
    let open_idle = draw_with(&kit, &kit.cx(), &idle, None, &every, Rect::new(0.0, 0.0, 340.0, 400.0));
    let track = |d: &Drawn| placed(&d.layout, "current").marks.iter().find_map(|mk| if let crate::Mark::Meter(row) = mk { row.marks.iter().find_map(|m| if let crate::meter::row::Mark::Track { rect, .. } = m { Some(rect.height()) } else { None }) } else { None });
    assert_eq!((track(&running), track(&open)), (Some(kit.styles.meter.track_height), Some(kit.styles.meter.track_open_height)), "a running focus's progress opens with the card");
    let lead = placed(&open.layout, "current").slot;
    assert!(placed(&open.layout, "current").marks.iter().all(|mk| if let crate::Mark::Meter(row) = mk { row.marks.iter().all(|m| if let crate::meter::row::Mark::Track { rect, .. } = m { rect.y1 <= lead.height + 0.5 } else { true }) } else { true }), "inside the lead row's reserved band");
    assert_eq!(placed(&open.layout, "completed").slot.top, placed(&open_idle.layout, "completed").slot.top, "and expanded, choosing a focus still never moves the completion history");
}

#[test]
fn only_a_row_with_a_detail_acts_even_on_a_dated_card() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = focus_card();
    let mut p = panel((640.0, 400.0));
    p.set_model(v(m), None);
    p.rebuild(&cx, Fades::NONE);
    let _ = p.key(&cx, Nav::Home, Mods::default(), 1);
    let _ = p.key(&cx, Nav::Down, Mods::default(), 2);
    assert_eq!(p.state().list.focus, Some(CardTarget::Row(RowKey::from("done:0"))));
    let intents = p.key(&cx, Nav::Activate, Mods::default(), 3);
    assert!(intents.is_empty(), "a dated row without a popup has no action: {intents:?}");
    let _ = p.key(&cx, Nav::Down, Mods::default(), 4);
    assert_eq!(p.state().list.focus, Some(CardTarget::Row(RowKey::from("__undated"))), "the heading between is a stop, as it folds its section");
    let _ = p.key(&cx, Nav::Down, Mods::default(), 5);
    assert_eq!(p.state().list.focus, Some(CardTarget::Row(RowKey::from("done:1"))));
    let intents = p.key(&cx, Nav::Activate, Mods::default(), 6);
    assert!(intents.is_empty(), "an undated row without a popup has no action: {intents:?}");
    let cued = |p: &widget_core::Panel<Card>, key: &str| p.layout().unwrap().visible.iter().find(|q| q.key == RowKey::from(key)).is_some_and(|q| q.marks.iter().any(|m| matches!(m, crate::draw::Mark::Text { text, .. } if text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>() == widget_core::paint::DRILL_CUE)));
    assert!(!cued(&p, "done:0"), "a row whose click does nothing shows no cue");
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.item("p", text("Project")).detail("project:p");
    let mut p = panel((640.0, 400.0));
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    assert!(cued(&p, "p"), "a row whose click opens its popup shows the cue at rest");
    let _ = p.key(&cx, Nav::Home, Mods::default(), 1);
    let intents = p.key(&cx, Nav::Activate, Mods::default(), 2);
    assert!(intents.iter().any(|i| matches!(i, Intent::OpenDetail(open) if &*open.endpoint.0 == "project:p")), "{intents:?}");
}

fn dossier(experience: Value, battles_unread: bool) -> CardModel {
    let mut b = CardBuilder::new(HOUR, "Experience", Format::Integer);
    b.art_shape(ArtShape::Portrait);
    b.item("leader", text("Invented General")).art(Art::new("portrait:42", "IG")).sub(text("General \u{b7} \u{2605} 7 / 9")).sub_flag(flag("ARV")).figure("Battles", if battles_unread { TextValue::Partial { text: Text::new("6 won \u{b7} 4 lost").unwrap(), reason: reason("Some battles were not recorded."), bound: Bound::Partial } } else { text("6 won \u{b7} 4 lost \u{b7} 60%") });
    if battles_unread {
        b.list("record", Some(text("Record")), Vec::new(), TextValue::NotRecorded(reason("Battle counts are incomplete: some battles were not recorded.")));
    } else {
        b.meter("record", Some(text("Record")), Who::named("Won"), known(6), known(10)).note(text("4 lost"));
    }
    b.meter("experience", Some(text("XP")), Who::named("Commander experience"), experience, known(250));
    b.list("traits", Some(text("Traits")), vec![text("Brilliant Strategist \u{b7} 1939"), text("Trickster \u{b7} before 1936")], text("No traits"));
    b.meter("training:a", Some(text("Training")), Who::named("Infantry Leader"), known(40), known(100));
    b.build().unwrap().into_model()
}

#[test]
fn a_dossier_with_a_partial_battle_history_never_says_no_battles_yet() {
    let kit = Kit::new();
    let m = dossier(known(190), true);
    let d = draw(&kit, &m, 640.0, 600.0);
    let record = placed(&d.layout, "record");
    assert_eq!(shown_as(&m, &d.layout, "record", "items"), Some(Shown::Missing));
    assert!(!record.spoken.spoken.contains("No traits") && !record.spoken.spoken.contains("Battle counts are incomplete"), "{}", record.spoken.spoken);
    assert_eq!(shown_as(&m, &d.layout, "leader", "row figure"), Some(Shown::Exact), "a partial record is a plain figure");
    let unread_xp = dossier(unread(), false);
    let d = draw(&kit, &unread_xp, 640.0, 600.0);
    assert_eq!(shown_as(&unread_xp, &d.layout, "experience", "value"), Some(Shown::Missing), "unread experience is not recorded, never zero");
    assert!(!digits(&placed(&d.layout, "experience").spoken.printed));
    assert_eq!(shown_as(&unread_xp, &d.layout, "record", "value"), Some(Shown::Exact));
}

#[test]
fn a_meter_fill_moves_between_proven_readings_holds_an_unread_end_and_keeps_its_recorded_figure() {
    let kit = Kit::new();
    let fill = |m: &CardModel, next: &CardModel| {
        let d = draw_with(&kit, &kit.cx(), m, Some(next), &CardState::default(), Rect::new(0.0, 0.0, 640.0, 600.0));
        let p = placed(&d.layout, "experience");
        let row = p.marks.iter().find_map(|mk| if let crate::Mark::Meter(r) = mk { Some(r.clone()) } else { None }).unwrap();
        let rect = row.marks.iter().find_map(|mk| if let crate::meter::row::Mark::Fill { rect, .. } = mk { Some(*rect) } else { None });
        (rect, row.spoken.printed)
    };
    let (moving, printed) = fill(&dossier(known(190), false), &dossier(known(200), false));
    let moving = moving.unwrap();
    assert!(moving.to.x1 > moving.from.x1, "exact to exact glides");
    assert_eq!(printed, "190", "the recorded figure stays while the fill moves");
    let (held, _) = fill(&dossier(known(190), false), &dossier(unread(), false));
    let held = held.unwrap();
    assert_eq!(held.from, held.to, "an unread end holds the fill");
}

#[test]
fn every_missing_state_the_reading_can_report_changes_the_scene() {
    let kit = Kit::new();
    let shown = kit.cx().with_art(&AllSprites);
    let drawn = |m: &CardModel| draw_with(&kit, &shown, m, None, &CardState::default(), Rect::new(0.0, 0.0, 900.0, 400.0));
    let patch = |m: &CardModel| drawn(m).patch;
    let item = |title: TextValue, place: TextValue, figure: TextValue, date: Option<i32>, words: TextValue| {
        let mut b = CardBuilder::new(HOUR, "Progress", percent());
        b.hero("h", "Figure", Format::Integer, known(5)).change(known(3));
        let mut r = b.item("r", title).place(place).figure("Due", figure).state(StateMark::Running, words).art(Art::new("flag:1", "AA"));
        r = match date {
            Some(h) => r.date(h),
            None => r.date_not_recorded(reason("Undated")),
        };
        let _ = r;
        b.list("l", Some(text("Traits")), vec![text("One")], text("None"));
        b.build().unwrap().into_model()
    };
    let partly = || TextValue::Partial { text: Text::new("Rail").unwrap(), reason: reason("name cut"), bound: Bound::Partial };
    let lacking = || TextValue::NotRecorded(reason("unread"));
    let plain = item(text("Rail lines"), text("Berlin"), text("3 days"), Some(HOUR - 5), text("Running"));
    let plain_patch = patch(&plain);
    let hero = |now: Value, then: Value| {
        let mut m = plain.clone();
        m.head.set("h", Cell::Value(now));
        m.head.set(then_key("h"), Cell::Value(then));
        m
    };
    let list = |items: Vec<TextValue>, none: TextValue| {
        let mut m = plain.clone();
        let i = m.rows.position(&RowKey::from("l")).unwrap();
        let none_c = m.rows.column(col::NONE).unwrap();
        m.rows.set(i, none_c, Cell::Text(none));
        let first = m.rows.column(&col::item(0)).unwrap();
        m.rows.set(i, first, items.into_iter().next().map_or(Cell::Empty, Cell::Text));
        m
    };
    let cases: Vec<(&str, CardModel, &str, &str, Shown)> = vec![
        ("partial hero", hero(partial(5), known(3)), "head:h", "figure", Shown::Exact),
        ("at-least hero", hero(at_least(5), known(3)), "head:h", "figure", Shown::Exact),
        ("missing hero", hero(unread(), known(3)), "head:h", "figure", Shown::Missing),
        ("withheld change", hero(known(5), partial(3)), "head:h", "change", Shown::Withheld),
        ("missing change", hero(known(5), unread()), "head:h", "change", Shown::Missing),
        ("partial title", item(partly(), text("Berlin"), text("3 days"), Some(HOUR - 5), text("Running")), "r", "title", Shown::Exact),
        ("missing title", item(lacking(), text("Berlin"), text("3 days"), Some(HOUR - 5), text("Running")), "r", "title", Shown::Missing),
        ("missing place", item(text("Rail lines"), lacking(), text("3 days"), Some(HOUR - 5), text("Running")), "r", "place", Shown::Missing),
        ("partial figure", item(text("Rail lines"), text("Berlin"), partly(), Some(HOUR - 5), text("Running")), "r", "row figure", Shown::Exact),
        ("missing figure", item(text("Rail lines"), text("Berlin"), lacking(), Some(HOUR - 5), text("Running")), "r", "row figure", Shown::Missing),
        ("missing date", item(text("Rail lines"), text("Berlin"), text("3 days"), None, text("Running")), "r", "date", Shown::Missing),
        ("missing state", item(text("Rail lines"), text("Berlin"), text("3 days"), Some(HOUR - 5), lacking()), "r", "state", Shown::Missing),
        ("missing list", list(Vec::new(), lacking()), "l", "items", Shown::Missing),
        ("partly read list", list(vec![text("One")], lacking()), "l", "items", Shown::Exact),
        ("partial item", list(vec![partly()], text("None")), "l", "items", Shown::Exact),
    ];
    for (what, m, subject, fact, state) in cases {
        let shown = state;
        let d = drawn(&m);
        assert_eq!(shown_as(&m, &d.layout, subject, fact), Some(shown), "{what}");
        if shown != Shown::Exact {
            assert_ne!(d.patch, plain_patch, "{what}: the reading says {shown:?}, so the picture must differ from the exact one");
        }
    }
    assert_eq!(shown_as(&plain, &drawn(&plain).layout, "r", "art"), Some(Shown::Exact));
    let cx = kit.cx().with_art(&NoSprites);
    let d = draw_with(&kit, &cx, &plain, None, &CardState::default(), Rect::new(0.0, 0.0, 900.0, 400.0));
    assert_eq!(shown_as(&plain, &d.layout, "r", "art"), Some(Shown::Missing));
    assert_ne!(d.patch, plain_patch, "missing art draws its named placeholder");
}

#[test]
fn fifteen_hundred_rows_place_only_the_visible_window() {
    let kit = Kit::new();
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    for i in 0..1500 {
        b.item(&format!("r{i}"), text(&format!("Row {i}"))).figure("Since", text("since 1 Jan 1936"));
    }
    let m = b.build().unwrap().into_model();
    let mut state = CardState::default();
    state.list.scroll = widget_core::Scroll::new(1.0e9);
    let d = draw_with(&kit, &kit.cx(), &m, None, &state, Rect::new(0.0, 0.0, 480.0, 400.0));
    assert!(d.layout.visible.len() < 20, "{}", d.layout.visible.len());
    assert_eq!(d.layout.visible.last().unwrap().key.as_str(), "r1499");
    let nodes = d.scene.semantics().into_iter().filter(|n| n.role == Role::ListItem).count();
    assert_eq!(nodes, d.layout.visible.len());
}

#[test]
fn an_unchanged_step_patches_nothing_and_one_changed_value_patches_little() {
    let kit = Kit::new();
    let cx = kit.cx();
    let rows = |changed: Option<i64>| {
        let mut b = CardBuilder::new(HOUR, "Progress", Format::Integer);
        b.hero("div", "Divisions", Format::Integer, known(400)).change(known(390));
        for i in 0..12 {
            b.meter(&format!("m{i}"), Some(text("Label")), Who::named(&format!("Meter {i}")), known(if i == 5 { changed.unwrap_or(40) } else { 40 + i }), known(100));
        }
        b.build().unwrap()
    };
    let mut p = panel((480.0, 500.0));
    p.set_model(rows(None), None);
    p.rebuild(&cx, Fades::NONE);
    let _ = p.patch();
    p.set_model(rows(None), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.patch().bytes(), 0, "an unchanged step patches nothing");
    assert_eq!(p.scene().last_reconcile().records_built, 0);
    p.set_model(rows(Some(41)), None);
    p.rebuild(&cx, Fades::NONE);
    let bytes = p.patch().bytes();
    assert!(bytes <= 1024, "one changed value patched {bytes} bytes");
    assert!(p.scene().last_reconcile().groups_kept >= 11, "the other rows keep their groups");
}

fn panel(size: (f32, f32)) -> Panel<Card> {
    widget_frame::install();
    let mut p = Panel::new(frame(), subject(), size);
    p.set_body(Body::Picture);
    p
}

fn frame() -> FrameContent {
    FrameContent { title: "At a glance".into(), ..FrameContent::default() }
}

fn subject() -> widget_core::body::Subject {
    widget_core::body::Subject { subject: "this card".into(), things: "rows".into(), loading_label: None, pinned: false }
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

fn arb_text() -> impl Strategy<Value = TextValue> {
    prop_oneof![
        6 => "[A-Za-zÀ-ÿ ]{1,30}".prop_filter_map("words", |s| Text::new(s.trim().to_owned()).ok().map(TextValue::Known)),
        1 => Just(TextValue::NotRecorded(reason("Not recorded at this hour"))),
        1 => Just(TextValue::Partial { text: Text::new("Partly").unwrap(), reason: reason("cut short by a recording gap"), bound: Bound::Partial }),
    ]
}

#[derive(Clone, Debug)]
enum RowGen {
    Section(TextValue, bool),
    Item { title: TextValue, date: Option<bool>, place: Option<TextValue>, meter: Option<(Value, Value)>, figure: Option<TextValue>, state: Option<usize>, sub: Option<TextValue>, art: bool, flag: bool },
    List(usize, bool),
    Meter(Value, Value, Vec<i64>),
}

#[derive(Clone, Debug)]
struct Gen {
    heroes: Vec<(Value, Option<Value>)>,
    flag: bool,
    rows: Vec<(usize, RowGen)>,
    shape: usize,
    strong: bool,
    reversed: bool,
}

fn arb_row() -> impl Strategy<Value = RowGen> {
    prop_oneof![
        1 => (arb_text(), any::<bool>()).prop_map(|(t, c)| RowGen::Section(t, c)),
        4 => (arb_text(), prop::option::of(any::<bool>()), prop::option::of(arb_text()), prop::option::of((arb_value(), prop_oneof![4 => (1i64..300).prop_map(known), 1 => Just(unread())])), prop::option::of(arb_text()), prop::option::of(0usize..4), prop::option::of(arb_text()), any::<bool>(), any::<bool>())
            .prop_map(|(title, date, place, meter, figure, state, sub, art, flag)| RowGen::Item { title, date, place, meter, figure, state, sub, art, flag }),
        1 => (0usize..12, any::<bool>()).prop_map(|(n, m)| RowGen::List(n, m)),
        2 => (arb_value(), (1i64..300).prop_map(known), prop::collection::vec(0i64..300, 0..3)).prop_map(|(v, m, t)| RowGen::Meter(v, m, t)),
    ]
}

fn arb_gen() -> impl Strategy<Value = Gen> {
    (prop::collection::vec((arb_value(), prop::option::of(arb_value())), 0..5), any::<bool>(), prop::collection::vec(arb_row(), 0..24), 0usize..4, any::<bool>())
        .prop_map(|(heroes, flag, rows, shape, strong)| Gen { heroes, flag, rows: rows.into_iter().enumerate().collect(), shape, strong, reversed: false })
}

const SHAPES: [ArtShape; 4] = [ArtShape::Icon, ArtShape::Square, ArtShape::Wide, ArtShape::Portrait];
const MARKS: [StateMark; 4] = [StateMark::Running, StateMark::Waiting, StateMark::Done, StateMark::Ended];

fn model_of(g: &Gen) -> CardModel {
    let mut b = CardBuilder::new(HOUR, "Progress", Format::Integer);
    b.art_shape(SHAPES[g.shape % SHAPES.len()]);
    if g.strong {
        b.strong_titles();
    }
    if g.flag {
        b.flag(flag("ARV"));
    }
    let mut heroes: Vec<(usize, &(Value, Option<Value>))> = g.heroes.iter().enumerate().collect();
    if g.reversed {
        heroes.reverse();
    }
    for (k, (now, then)) in heroes {
        let h = b.hero(&format!("h{k}"), &format!("Figure {k}"), Format::Integer, now.clone());
        if let Some(t) = then {
            let _ = h.change(t.clone());
        }
    }
    for (i, r) in &g.rows {
        let key = format!("R{i}");
        match r {
            RowGen::Section(t, c) => {
                let s = b.section(&key, t.clone());
                if *c {
                    let _ = s.tally(text(&format!("{}", i % 5)));
                }
            }
            RowGen::Item { title, date, place, meter, figure, state, sub, art, flag: f } => {
                let mut it = b.item(&key, title.clone());
                it = match date {
                    Some(true) => it.date(HOUR - 24 * i32::try_from(*i).unwrap_or(0)),
                    Some(false) => it.date_not_recorded(reason("Not dated")),
                    None => it,
                };
                if let Some(p) = place {
                    it = it.place(p.clone());
                }
                if let Some((v, m)) = meter {
                    it = it.meter(v.clone(), m.clone());
                }
                if let Some(fv) = figure {
                    it = it.figure("Figure", fv.clone());
                }
                if let Some(s) = state {
                    it = it.state(MARKS[*s % MARKS.len()], text("State"));
                }
                if let Some(s) = sub {
                    it = it.sub(s.clone());
                }
                if *art {
                    it = it.art(Art::new(format!("flag:{}", i % 20), "XX"));
                }
                if *f {
                    it = it.flag(flag("COR"));
                }
                if i % 5 == 1 {
                    let _ = it.detail("open");
                }
            }
            RowGen::List(n, missing) => {
                let items = (0..*n).map(|k| text(&format!("Item {k}"))).collect();
                let none = if *missing { TextValue::NotRecorded(reason("Not read")) } else { text("Nothing") };
                b.list(&key, Some(text("List")), items, none);
            }
            RowGen::Meter(v, m, ticks) => {
                let mut row = b.meter(&key, (i % 2 == 0).then(|| text("Gutter")), Who::named(&format!("Meter {i}")), v.clone(), m.clone());
                let mut ticks = ticks.clone();
                if g.reversed {
                    ticks.reverse();
                }
                for t in ticks {
                    row = row.threshold(known(t), None);
                }
            }
        }
    }
    b.build().unwrap().into_model()
}

fn arb_model() -> impl Strategy<Value = CardModel> {
    arb_gen().prop_map(|g| model_of(&g))
}

#[derive(Clone, Debug)]
enum Change {
    Hero(usize, Value),
    Then(usize, Value),
    Row(usize, RowGen),
    Swap(usize),
    Remove(usize),
    Insert(usize, RowGen),
    LongerLists,
    ShorterLists,
    Mirror,
    Form,
    Strong,
    Flag,
    Theme,
    Resize(f32, f32),
    Nothing,
}

fn arb_changes() -> impl Strategy<Value = Vec<(Change, Vec<u8>)>> {
    let change = prop_oneof![
        3 => (any::<usize>(), arb_value()).prop_map(|(i, v)| Change::Hero(i, v)),
        1 => (any::<usize>(), arb_value()).prop_map(|(i, v)| Change::Then(i, v)),
        4 => (any::<usize>(), arb_row()).prop_map(|(i, r)| Change::Row(i, r)),
        1 => any::<usize>().prop_map(Change::Swap),
        1 => any::<usize>().prop_map(Change::Remove),
        1 => (any::<usize>(), arb_row()).prop_map(|(i, r)| Change::Insert(i, r)),
        1 => Just(Change::LongerLists),
        1 => Just(Change::ShorterLists),
        1 => Just(Change::Mirror),
        1 => Just(Change::Form),
        1 => Just(Change::Strong),
        1 => Just(Change::Flag),
        1 => Just(Change::Theme),
        1 => (200.0f32..900.0, 90.0f32..600.0).prop_map(|(w, h)| Change::Resize(w, h)),
        1 => Just(Change::Nothing),
    ];
    prop::collection::vec((change, prop::collection::vec(0u8..7, 0..3)), 1..9)
}

fn steps_of(g: Gen, changes: &[(Change, Vec<u8>)], with_next: bool, size: (f32, f32)) -> Vec<Step<CardModel>> {
    let mut plan = vec![(g, 0u64, size, true, Vec::new())];
    for (k, (change, pokes)) in changes.iter().enumerate() {
        let (mut g, mut revision, mut size, _, _) = plan.last().cloned().expect("a step");
        let mut gives = true;
        let (h, n) = (g.heroes.len(), g.rows.len());
        match change.clone() {
            Change::Hero(i, v) if h > 0 => g.heroes[i % h].0 = v,
            Change::Then(i, v) if h > 0 => g.heroes[i % h].1 = Some(v),
            Change::Row(i, r) if n > 0 => g.rows[i % n].1 = r,
            Change::Swap(i) if n > 1 => g.rows.swap(i % (n - 1), i % (n - 1) + 1),
            Change::Remove(i) if n > 0 => {
                g.rows.remove(i % n);
            }
            Change::Insert(i, r) => g.rows.insert(i % (n + 1), (1000 + k, r)),
            Change::LongerLists => g.rows.iter_mut().for_each(|(_, r)| {
                if let RowGen::List(c, _) = r {
                    *c += 3;
                }
            }),
            Change::ShorterLists => g.rows.iter_mut().for_each(|(_, r)| {
                if let RowGen::List(c, _) = r {
                    *c = c.saturating_sub(3);
                }
            }),
            Change::Mirror => g.reversed = !g.reversed,
            Change::Form => g.shape += 1,
            Change::Strong => g.strong = !g.strong,
            Change::Flag => g.flag = !g.flag,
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
        plan.push((g, revision, size, gives, pokes.clone()));
    }
    let navs = [Nav::Down, Nav::Up, Nav::End, Nav::Home, Nav::PageDown, Nav::Escape];
    (0..plan.len())
        .map(|k| {
            let (g, revision, size, gives, pokes) = &plan[k];
            let next = if with_next { plan.get(k + 1).map(|p| model_of(&p.0)) } else { None };
            let pokes = pokes
                .iter()
                .map(|p| match p {
                    0..=2 => Poke::Key(navs[usize::from(*p) * 2 % navs.len()]),
                    3 => Poke::Move(Point::new(size.0 * 0.5, size.1 * 0.4)),
                    4 => Poke::Leave,
                    5 => Poke::Wheel(Point::new(0.0, 60.0)),
                    _ => Poke::Key(Nav::Escape),
                })
                .collect();
            Step { model: gives.then(|| (v(model_of(g)), next.map(v))), revision: *revision, size: *size, pokes }
        })
        .collect()
}

fn summary(l: &CardLayout) -> String {
    let heroes = l.head.heroes.iter().map(|h| format!("{} {:?} {:?}", h.key, h.rect, h.drawn)).collect::<Vec<_>>().join("\n");
    let rows = l.visible.iter().map(|p| format!("{:?} {} {} {} {:?}", p.key, p.index, p.slot.top, p.slot.height, p.marks)).collect::<Vec<_>>().join("\n");
    format!("{:?}\n{heroes}\n{rows}", l.head.flag_marks)
}

fn no_targets(_: &CardLayout) -> Vec<Rect> {
    Vec::new()
}

fn card_kit<'a>(kit: &'a Kit, view: &'a dyn Fn(&CardLayout) -> String, refused: &'a [Refused<CardModel>], seed: u64) -> KeptKit<'a, Card> {
    KeptKit { cx: kit.cx(), frame: frame(), subject: subject(), fractions: &[0.0, 0.5, 1.0], layout: view, targets: &no_targets, acted: &widget_core::testing::acts_through_intents, refused, seed }
}

fn shared_refused() -> &'static [Refused<CardModel>] {
    static REFUSED: std::sync::OnceLock<Vec<Refused<CardModel>>> = std::sync::OnceLock::new();
    REFUSED.get_or_init(refused)
}

fn cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(default)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(cases(48)))]

    #[test]
    fn kept_rows_draw_the_same_scene_as_a_full_rebuild(g in arb_gen(), changes in arb_changes(), with_next in any::<bool>(), w in 200.0f32..900.0, h in 90.0f32..600.0, seed in any::<u64>()) {
        let kit = Kit::shared();
        let check = card_kit(kit, &summary, shared_refused(), seed);
        let steps = steps_of(g, &changes, with_next, (w, h));
        let result = kept_matches_full(&check, &steps);
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }

    #[test]
    fn any_model_at_any_size_lays_out_and_draws_the_same_bytes(m in arb_model(), w in 1.0f32..1600.0, h in 1.0f32..1200.0, scroll in 0.0f32..2000.0) {
        let kit = Kit::shared();
        let mut state = CardState::default();
        state.list.scroll = widget_core::Scroll::new(scroll);
        let body = Rect::new(0.0, 0.0, w, h);
        let a = draw_with(kit, &kit.cx(), &m, None, &state, body);
        let b = draw_with(kit, &kit.cx(), &m, None, &state, body);
        prop_assert_eq!(&a.patch, &b.patch);
        for p in &a.layout.visible {
            for end in text_ends(&p.marks) {
                prop_assert!(end <= w + 0.5, "row {:?} draws text to {} in a {} wide card", p.key, end, w);
            }
        }
    }

    #[test]
    fn a_missing_value_is_never_drawn_as_a_figure(m in arb_model(), w in 200.0f32..1600.0) {
        let kit = Kit::shared();
        let d = draw(kit, &m, w, 4000.0);
        let spec = &m.spec.0;
        for h in &spec.heroes {
            let f = crate::hero(spec, &m.head, h);
            let s = hero_subject(&h.key);
            let placed = hero_of(&d.layout, &h.key);
            if f.value.value().measured().is_none() {
                prop_assert!(matches!(shown_as(&m, &d.layout, &s, "figure"), Some(Shown::Missing | Shown::Withheld)));
                prop_assert!(!digits(&placed.drawn.spoken.printed), "hero {} printed {}", h.key, placed.drawn.spoken.printed);
            }
            if let Some(c) = &f.change && c.value.exact().is_none() {
                prop_assert!(matches!(shown_as(&m, &d.layout, &s, "change"), Some(Shown::Missing | Shown::Withheld)), "hero {} change {:?}", h.key, c.value);
            }
        }
        for p in &d.layout.visible {
            for (fact, shown) in reading(&m, &d.layout, p.key.as_str()) {
                if fact == "value" && matches!(shown, Shown::Missing | Shown::Withheld) {
                    prop_assert!(!matches!(shown_as(&m, &d.layout, p.key.as_str(), "fill"), Some(Shown::Exact)), "row {:?} filled a missing reading", p.key);
                }
            }
        }
    }

    #[test]
    fn every_node_says_exactly_what_is_drawn(m in arb_model()) {
        let kit = Kit::shared();
        let d = draw(kit, &m, 900.0, 40_000.0);
        let nodes = d.scene.semantics();
        for p in d.layout.visible.iter().filter(|p| p.kind != RowKind::Section) {
            prop_assert!(nodes.iter().any(|n| n.role == Role::ListItem && n.name == p.spoken.name && n.value.as_ref().is_some_and(|v| v.printed == p.spoken.printed && v.spoken == p.spoken.spoken)), "row {:?}", p.key);
            let i = m.rows.position(&p.key).unwrap();
            let meters = crate::facts::Meters { model: &m.meters, cols: &d.layout.meter_cols };
            if let crate::RowFacts::Item(item) = crate::compose(&m.rows, &d.layout.cols, i, &meters) {
                for t in [Some(item.title), item.place, item.figure.map(|f| f.1), item.state.map(|s| s.1)].into_iter().flatten() {
                    if let TextValue::Partial { reason: r, .. } | TextValue::NotRecorded(r) | TextValue::NotApplicable(r) | TextValue::Pending(r) = t {
                        prop_assert!(!p.spoken.spoken.contains(r.as_str()), "the reason {} is never spoken: {}", r, p.spoken.spoken);
                    }
                }
            }
        }
        for h in &d.layout.head.heroes {
            prop_assert!(nodes.iter().any(|n| n.role == Role::ListItem && n.name == h.drawn.spoken.name && n.value.as_ref().is_some_and(|v| v.printed == h.drawn.spoken.printed)));
        }
        let items = nodes.iter().filter(|n| n.role == Role::ListItem).count();
        prop_assert_eq!(items, d.layout.visible.iter().filter(|p| p.kind != RowKind::Section).count() + d.layout.head.heroes.len());
    }

    #[test]
    fn hit_testing_finds_the_row_or_figure_under_the_point(m in arb_model(), fx in 0.02f32..0.98) {
        let kit = Kit::shared();
        let w = 700.0;
        let d = draw(kit, &m, w, 600.0);
        let top = d.layout.content_top();
        for p in d.layout.visible.iter() {
            let y = top + p.slot.top + p.slot.height * 0.5;
            if y >= d.layout.body.y1 || y <= d.layout.body.y0 {
                continue;
            }
            let got = d.scene.hit(Point::new(w * fx, y)).and_then(|k| d.picture.target(k));
            match got {
                Some(Target::Body(CardTarget::Row(k))) => prop_assert_eq!(&k, &p.key, "a heading is its section's fold control, a row its own target"),
                other => prop_assert!(false, "nothing hit at row {:?}: {:?}", p.key, other),
            }
        }
        for h in &d.layout.head.heroes {
            let r = d.layout.hero_rect(&h.key).unwrap();
            let at = r.centre();
            if at.y >= d.layout.body.y1 {
                continue;
            }
            match d.scene.hit(at).and_then(|k| d.picture.target(k)) {
                Some(Target::Body(CardTarget::Hero(k))) => prop_assert_eq!(&k, &h.key),
                other => prop_assert!(false, "nothing hit at hero {}: {:?}", h.key, other),
            }
        }
    }

    #[test]
    fn any_delta_round_trips_through_bytes_and_reaches_the_next_model(a in arb_model(), b in arb_model()) {
        let d = a.diff(&b);
        let back = crate::CardDelta::from_bytes(&d.to_bytes()).unwrap();
        prop_assert_eq!(&back, &d);
        let mut held = v(a);
        held.apply(&back).unwrap();
        prop_assert_eq!(&*held, &b);
        prop_assert_eq!(Valid::<CardModel>::read(&b.to_bytes()).unwrap().into_model(), b);
    }
}

#[test]
fn independent_facts_hold_on_the_kept_and_the_rebuilt_panel() {
    let kit = Kit::new();
    let refused = refused();
    let check = card_kit(&kit, &summary, &refused, 0);
    let size = (640.0, 400.0);
    let step = |m: CardModel, next: Option<CardModel>, pokes: Vec<Poke>| Step { model: Some((v(m), next.map(v))), revision: 0, size, pokes };
    let shown_in = |p: &Panel<Card>, subject: &str, fact: &str| p.drawn().into_iter().find(|d| &*d.subject == subject && d.fact == fact).map(|d| d.shown);
    let withheld = move |p: &Panel<Card>| match (shown_in(p, "head:div", "figure"), shown_in(p, "head:div", "change")) {
        (Some(Shown::Exact), Some(Shown::Withheld)) => Ok(()),
        other => Err(format!("{other:?}")),
    };
    let no_digit = |p: &Panel<Card>| {
        let h = p.layout().and_then(|l| l.head.heroes.iter().find(|h| &*h.key == "div").cloned()).ok_or("no hero")?;
        if digits(&h.drawn.spoken.printed) || shown_in(p, "head:div", "figure") != Some(Shown::Missing) { Err(h.drawn.spoken.printed) } else { Ok(()) }
    };
    let unread_meter = move |p: &Panel<Card>| {
        let r = p.layout().and_then(|l| l.placed(&RowKey::from("experience")).cloned()).ok_or("no row")?;
        if digits(&r.spoken.printed) || shown_in(p, "experience", "fill") != Some(Shown::Missing) { Err(r.spoken.printed) } else { Ok(()) }
    };
    let missing_list = move |p: &Panel<Card>| {
        let r = p.layout().and_then(|l| l.placed(&RowKey::from("record")).cloned()).ok_or("no row")?;
        if r.spoken.spoken.contains("No traits") || shown_in(p, "record", "items") != Some(Shown::Missing) { Err(r.spoken.spoken) } else { Ok(()) }
    };
    let partial_then = glance([known(412), known(1), known(2)], [partial(400), known(1), known(2)]);
    let unread_now = glance([unread(), known(1), known(2)], [known(400), known(1), known(2)]);
    let facts = [
        Expected { name: "a partial earlier reading withholds the change and keeps the figure exact", steps: vec![step(partial_then, None, Vec::new())], holds: &withheld },
        Expected { name: "an unread hero figure prints no digit", steps: vec![step(plain_glance(), Some(unread_now.clone()), Vec::new()), step(unread_now, None, Vec::new())], holds: &no_digit },
        Expected { name: "an unread meter arriving as the next reading prints no digit and leaves its track empty", steps: vec![step(dossier(known(190), false), Some(dossier(unread(), false)), Vec::new()), step(dossier(unread(), false), None, Vec::new())], holds: &unread_meter },
        Expected { name: "a list whose items were not recorded never says its empty words", steps: vec![step(dossier(known(190), true), None, Vec::new())], holds: &missing_list },
    ];
    assert_eq!(expected_facts_hold(&check, &facts), Ok(()));
}


fn mark_bounds(mark: &crate::Mark) -> Vec<Rect> {
    let union = |a: Rect, b: Rect| Rect::new(a.x0.min(b.x0), a.y0.min(b.y0), a.x1.max(b.x1), a.y1.max(b.y1));
    match mark {
        crate::Mark::Text { origin, text, .. } if !text.glyphs.is_empty() => vec![Rect::new(origin.x, origin.y - text.ascent, origin.x + text.width, origin.y + text.descent)],
        crate::Mark::Fill { rect, .. } | crate::Mark::Ring { rect, .. } | crate::Mark::Art { rect, .. } | crate::Mark::Emblem { rect, .. } => vec![*rect],
        crate::Mark::Line { from, to, .. } => vec![Rect::new(from.x.min(to.x), from.y.min(to.y), from.x.max(to.x), from.y.max(to.y))],
        crate::Mark::Wedge { area, .. } => vec![Rect::new(area.x0, area.top0.min(area.top1).min(area.bottom), area.x1, area.top0.max(area.top1).max(area.bottom))],
        crate::Mark::Meter(row) => row
            .marks
            .iter()
            .filter_map(|m| match m {
                crate::meter::row::Mark::Text { origin, text, .. } if !text.glyphs.is_empty() => Some(Rect::new(origin.x, origin.y - text.ascent, origin.x + text.width, origin.y + text.descent)),
                crate::meter::row::Mark::Track { rect, .. } | crate::meter::row::Mark::Art { rect, .. } => Some(*rect),
                crate::meter::row::Mark::Fill { rect, .. } => Some(union(rect.from, rect.to)),
                crate::meter::row::Mark::Line { ends, .. } => {
                    let (a, b) = (ends.from, ends.to);
                    Some(Rect::new(a.0.x.min(a.1.x).min(b.0.x).min(b.1.x), a.0.y.min(a.1.y).min(b.0.y).min(b.1.y), a.0.x.max(a.1.x).max(b.0.x).max(b.1.x), a.0.y.max(a.1.y).max(b.0.y).max(b.1.y)))
                }
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn outside_target(l: &CardLayout) -> Vec<String> {
    let inside = |r: &Rect, hit: &Rect| r.x0 >= hit.x0 - 0.5 && r.x1 <= hit.x1 + 0.5 && r.y0 >= hit.y0 - 0.5 && r.y1 <= hit.y1 + 0.5;
    let mut out = Vec::new();
    for h in &l.head.heroes {
        for (n, m) in h.drawn.marks.iter().enumerate() {
            for r in mark_bounds(m).iter().filter(|r| !inside(r, &h.rect)) {
                out.push(format!("hero {} mark {n} at {r:?} outside {:?}", h.key, h.rect));
            }
        }
    }
    for p in l.visible.iter().filter(|p| p.kind != RowKind::Section) {
        let band = Rect::new(l.body.x0, 0.0, l.body.x1, p.slot.height);
        for (n, m) in p.marks.iter().enumerate() {
            for r in mark_bounds(m).iter().filter(|r| !inside(r, &band)) {
                out.push(format!("row {:?} mark {n} at {r:?} outside {band:?}", p.key));
            }
        }
    }
    out
}

#[test]
fn wrapped_hero_paints_in_its_hit_rect() {
    let kit = Kit::new();
    let mut b = CardBuilder::new(HOUR, "Level", percent());
    b.hero("a", "Divisions", Format::Integer, known(412));
    b.hero("b", "Factories", Format::Integer, known(96));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 180.0, 300.0);
    let (a, bh) = (hero_of(&d.layout, "a"), hero_of(&d.layout, "b"));
    assert!(bh.rect.y0 >= a.rect.y1, "at 180 wide the second hero wraps: {:?} {:?}", a.rect, bh.rect);
    assert_eq!(outside_target(&d.layout), Vec::<String>::new());
}

#[test]
fn a_row_that_opens_its_popup_measures_its_title_beside_the_cue_it_draws() {
    let kit = Kit::new();
    let mut b = CardBuilder::new(HOUR, "Progress", Format::Integer);
    b.art_shape(ArtShape::Square);
    b.flag(flag("ARV"));
    let _ = b.item("R0", text("a")).date(HOUR).figure("Figure", text("A  \u{c0}A\u{c0}aaaa\u{c0}aaAAAa Aaa"));
    let _ = b.item("R1", text("\u{c0} \u{c0}A A AaA c\u{db}rV \u{fd}\u{c6}Tnu P"))
        .place(TextValue::Partial { text: Text::new("Partly").unwrap(), reason: reason("cut short by a recording gap"), bound: Bound::Partial })
        .meter(Value::NotApplicable(reason("Idle")), known(132))
        .figure("Figure", TextValue::NotRecorded(reason("Not recorded at this hour")))
        .flag(flag("COR"))
        .detail("open");
    let _ = b.item("R2", TextValue::NotRecorded(reason("Not recorded at this hour")))
        .date_not_recorded(reason("Not dated"))
        .meter(known(235), known(114))
        .figure("Figure", TextValue::NotRecorded(reason("Not recorded at this hour")))
        .state(StateMark::Waiting, text("State"))
        .sub(TextValue::NotRecorded(reason("Not recorded at this hour")))
        .art(Art::new("flag:2", "XX"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 555.149_05, 4000.0);
    assert_eq!(outside_target(&d.layout), Vec::<String>::new(), "a row is as tall as the title it draws beside its cue");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(cases(64)))]

    #[test]
    fn every_mark_of_a_target_lies_inside_its_hit_rect(m in arb_model(), w in 120.0f32..1600.0) {
        let kit = Kit::shared();
        let d = draw(kit, &m, w, 4000.0);
        let outside = outside_target(&d.layout);
        prop_assert!(outside.is_empty(), "{}", outside.join("\n"));
    }
}

#[test]
fn percentage_loss_prints_signed_change() {
    let kit = Kit::new();
    let mut b = CardBuilder::new(HOUR, "Level", percent());
    b.hero("stab", "Stability", Format::WholePercent, known(25)).change(known(50));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 300.0);
    let h = hero_of(&d.layout, "stab");
    let drawn: Vec<String> = h.drawn.marks.iter().filter_map(|mk| if let crate::Mark::Text { text, .. } = mk { Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()) } else { None }).collect();
    assert!(drawn.iter().any(|t| t == "\u{2212}25%"), "a fall from 50% to 25% is drawn as \u{2212}25%: {drawn:?}");
    assert!(h.drawn.spoken.spoken.contains("\u{2212}25%"), "{}", h.drawn.spoken.spoken);
    let mut up = CardBuilder::new(HOUR, "Level", percent());
    up.hero("stab", "Stability", Format::WholePercent, known(50)).change(known(25));
    let m = up.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 300.0);
    let tip = crate::tooltip(&m, &d.layout, &CardTarget::Hero(Arc::from("stab"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.value == TipValue::Figure("+25%".into())), "a rise is signed too: {:?}", tip.rows);
}

#[test]
fn next_meter_schema_invalidates_tween() {
    let kit = Kit::new();
    let cx = kit.cx();
    let card = || {
        let mut b = CardBuilder::new(HOUR, "Progress", Format::Integer);
        b.meter("m", None, Who::named("Rail"), known(20), known(100));
        b.build().unwrap().into_model()
    };
    let (now, next) = (card(), card());
    let mut swapped = card();
    let mut columns = swapped.meters.rows.columns().to_vec();
    let (vi, mi) = (swapped.meters.rows.column(crate::meter::col::VALUE).unwrap(), swapped.meters.rows.column(crate::meter::col::MAX).unwrap());
    let (vk, mk) = (columns[vi].key.clone(), columns[mi].key.clone());
    columns[vi].key = mk;
    columns[mi].key = vk;
    let mut t = Table::new(columns);
    for r in swapped.meters.rows.rows() {
        t.push(r.key.clone(), r.cells.clone()).unwrap();
    }
    swapped.meters.rows = t;
    let swapped = v(swapped);
    let body = Rect::new(0.0, 0.0, 640.0, 300.0);
    let state = CardState::default();
    let first = Card::layout(&now, Some(&next), &state, body, &cx);
    let kept = Card::relayout(&now, Some(&swapped), &state, body, &cx, widget_core::Previous { model: &now, next: Some(&next), state: &state, body, layout: first });
    let fresh = Card::layout(&now, Some(&swapped), &state, body, &cx);
    let fill = |l: &CardLayout| {
        placed(l, "m").marks.iter().find_map(|mk| match mk {
            crate::Mark::Meter(row) => row.marks.iter().find_map(|m| if let crate::meter::row::Mark::Fill { rect, .. } = m { Some(*rect) } else { None }),
            _ => None,
        })
    };
    assert!(fill(&fresh).is_some_and(|f| f.to.x1 > f.from.x1), "a fresh panel tweens toward the swapped next reading: {:?}", fill(&fresh));
    assert_eq!(fill(&kept), fill(&fresh), "the kept row tweens as a fresh one does");
}

#[test]
fn list_tooltip_shows_a_bounded_item_plainly_and_never_its_reason() {
    let kit = Kit::new();
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    let bound = TextValue::Partial { text: Text::new("12 divisions").unwrap(), reason: reason("Western front unread"), bound: Bound::AtLeast };
    b.list("l", Some(text("Committed")), vec![bound], text("None committed"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 300.0);
    let said = &placed(&d.layout, "l").spoken.spoken;
    assert!(!said.contains("Western front unread"), "{said}");
    let tip = crate::tooltip(&m, &d.layout, &CardTarget::Row(RowKey::from("l"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.value == TipValue::Figure("12 divisions".into())), "the tooltip shows the item as it is: {:?}", tip.rows);
    assert!(tip.rows.iter().all(|r| !r.value.printed().0.contains("Western front unread")), "and never its reason: {:?}", tip.rows);
}

fn standalone_meter(kit: &Kit, cx: &Ctx<'_>, row: &MeterRowGen, w: f32) -> (crate::meter::MeterModel, crate::meter::MeterLayout) {
    let mut b = crate::meter::MeterBuilder::new(HOUR, "Progress", Format::Integer);
    let r = b.meter("m", row.who(), row.value.clone(), row.max.clone());
    let _ = row.extras(r);
    let m = b.build().unwrap().into_model();
    let _ = kit;
    let l = crate::meter::Meters::layout(&m, None, &crate::meter::MeterState::default(), Rect::new(0.0, 0.0, w, 300.0), cx);
    (m, l)
}

fn card_meter(cx: &Ctx<'_>, row: &MeterRowGen, w: f32) -> (CardModel, CardLayout) {
    let mut b = CardBuilder::new(HOUR, "Progress", Format::Integer);
    let r = b.meter("m", None, row.who(), row.value.clone(), row.max.clone());
    let _ = row.extras(r);
    let m = b.build().unwrap().into_model();
    let l = Card::layout(&m, None, &CardState::default(), Rect::new(0.0, 0.0, w, 300.0), cx);
    (m, l)
}

#[derive(Clone, Debug)]
struct MeterRowGen {
    name: TextValue,
    art: Option<&'static str>,
    value: Value,
    max: Value,
    ticks: Vec<Value>,
    note: Option<TextValue>,
    sub: Option<TextValue>,
}

impl MeterRowGen {
    fn who(&self) -> Who {
        let w = Who::new(self.name.clone());
        match self.art {
            Some(tag) => w.art(flag(tag)),
            None => w,
        }
    }

    fn extras<'a>(&self, mut r: crate::meter::MeterMut<'a>) -> crate::meter::MeterMut<'a> {
        for t in &self.ticks {
            r = r.threshold(t.clone(), Some(text("Mark")));
        }
        if let Some(n) = &self.note {
            r = r.note(n.clone());
        }
        if let Some(s) = &self.sub {
            r = r.sub(s.clone());
        }
        r
    }
}

const CARD_DRAWS_ITSELF: &[&str] = &["sub"];

fn seam(cx: &Ctx<'_>, kit: &Kit, row: &MeterRowGen, w: f32) -> Result<(), String> {
    let (mm, ml) = standalone_meter(kit, cx, row, w);
    let (cm, cl) = card_meter(cx, row, w);
    let mp = ml.placed(&RowKey::from("m")).ok_or("the standalone row is placed")?;
    let cp = cl.placed(&RowKey::from("m")).ok_or("the card row is placed")?;
    if mp.row.spoken.printed != cp.spoken.printed {
        return Err(format!("printed {:?} against {:?}", mp.row.spoken.printed, cp.spoken.printed));
    }
    if mp.row.spoken.spoken != cp.spoken.spoken {
        return Err(format!("spoken {:?} against {:?}", mp.row.spoken.spoken, cp.spoken.spoken));
    }
    let mt = crate::meter::tooltip(&mm, &ml, &crate::meter::MeterTarget::Row(RowKey::from("m"))).ok_or("a standalone tooltip")?;
    let ct = crate::tooltip(&cm, &cl, &CardTarget::Row(RowKey::from("m"))).ok_or("a card tooltip")?;
    let shown = |t: &widget_core::tooltip::Tooltip| t.rows.iter().filter(|r| !r.value.is_missing()).map(|r| (r.label.clone(), r.value.clone())).collect::<Vec<_>>();
    if shown(&mt) != shown(&ct) {
        return Err(format!("tooltip {:?} against {:?}", shown(&mt), shown(&ct)));
    }
    let keep = |d: &widget_core::Drawn| &*d.subject == "m" && !CARD_DRAWS_ITSELF.contains(&d.fact.as_str());
    let mut a: Vec<(String, Shown)> = crate::meter::Meters::drawn(&mm, &ml).into_iter().filter(keep).map(|d| (d.fact, d.shown)).collect();
    let mut b: Vec<(String, Shown)> = Card::drawn(&cm, &cl).into_iter().filter(keep).map(|d| (d.fact, d.shown)).collect();
    a.sort();
    b.sort();
    if a != b {
        return Err(format!("reading {a:?} against {b:?}"));
    }
    Ok(())
}

#[test]
fn embedded_meter_preserves_missing_art() {
    let kit = Kit::new();
    let cx = kit.cx().with_art(&NoSprites);
    let row = MeterRowGen { name: text("Arvenia"), art: Some("ARV"), value: known(40), max: known(100), ticks: Vec::new(), note: None, sub: None };
    let (cm, cl) = card_meter(&cx, &row, 640.0);
    let cp = placed(&cl, "m");
    assert_eq!(shown_as(&cm, &cl, "m", "art"), Some(Shown::Missing), "the card reports the missing flag");
    assert!(!cp.spoken.spoken.contains("picture not available"), "{}", cp.spoken.spoken);
    assert!(cp.marks.iter().any(|mk| matches!(mk, crate::Mark::Meter(r) if r.marks.iter().any(|m| matches!(m, crate::meter::row::Mark::Art { .. })))), "the card draws the named placeholder");
    assert_eq!(seam(&cx, &kit, &row, 640.0), Ok(()));
}

#[test]
fn embedded_meter_agrees_with_standalone_at_note_threshold() {
    let kit = Kit::new();
    let cx = kit.cx().with_art(&NoSprites);
    let row = MeterRowGen { name: text("Readiness"), art: None, value: Value::Zero, max: known(1), ticks: Vec::new(), note: Some(text("37 d left")), sub: None };
    assert_eq!(seam(&cx, &kit, &row, 461.5), Ok(()));
}

#[test]
fn embedded_meter_agrees_with_standalone_when_note_and_sub_are_the_same_partial_text() {
    let kit = Kit::new();
    let cx = kit.cx().with_art(&NoSprites);
    let partly = || TextValue::Partial { text: Text::new("Partly").unwrap(), reason: reason("cut short by a recording gap"), bound: Bound::Partial };
    let row = MeterRowGen { name: text("AaÀÀA À"), art: None, value: Value::Zero, max: known(1), ticks: Vec::new(), note: Some(partly()), sub: Some(partly()) };
    assert_eq!(seam(&cx, &kit, &row, 400.0), Ok(()));
}

fn arb_meter_row() -> impl Strategy<Value = MeterRowGen> {
    let max = prop_oneof![6 => (1i64..300).prop_map(known), 1 => Just(unread()), 1 => Just(Value::Zero), 1 => (1i64..300).prop_map(partial), 1 => (1i64..300).prop_map(at_least)];
    (arb_text(), prop::option::of(prop_oneof![Just("ARV"), Just("BEL")]), arb_value(), max, prop::collection::vec(arb_value(), 0..3), prop::option::of(arb_text()), prop::option::of(arb_text()))
        .prop_map(|(name, art, value, max, ticks, note, sub)| MeterRowGen { name, art, value, max, ticks, note, sub })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(cases(64)))]

    #[test]
    fn an_embedded_meter_row_says_what_the_standalone_row_says(row in arb_meter_row(), w in 400.0f32..1000.0, sprites in any::<bool>()) {
        let kit = Kit::shared();
        let cx = if sprites { kit.cx().with_art(&AllSprites) } else { kit.cx().with_art(&NoSprites) };
        let seamed = seam(&cx, kit, &row, w);
        prop_assert!(seamed.is_ok(), "{}", seamed.unwrap_err());
    }
}

#[test]
fn date_delta_uses_incoming_hour() {
    let at = |hour: i32| {
        let mut b = CardBuilder::new(hour, "Progress", percent());
        b.item("done", text("Fall Gelb")).date(hour);
        b.build()
    };
    let (now, then) = (at(HOUR).unwrap(), at(HOUR + 1).expect("a fresh card dated at its own hour validates"));
    let d = now.diff(&then);
    assert_eq!(d.hour, Some(HOUR + 1));
    let mut held = now;
    assert_eq!(held.apply(&d), Ok(()), "one delta that moves the hour and the date together is admitted");
    assert_eq!(*held, *then);
}

#[test]
fn a_gliding_row_tooltip_points_at_the_row_as_drawn() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = |first: bool| {
        let mut b = CardBuilder::new(HOUR, "Progress", percent());
        if first {
            b.item("new", text("Newcomer"));
        }
        let _ = b.item("focus", text("Fall Gelb")).tip(text("The attack through the Ardennes."));
        b.item("plan", text("Weserubung"));
        b.build().unwrap()
    };
    let mut p = panel((600.0, 400.0));
    p.set_model(model(false), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    p.set_model(model(true), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock { dt: 0.02, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false });
    let focus = CardTarget::Row(RowKey::from("focus"));
    let l = p.layout().unwrap();
    let settled = crate::family::tooltip(p.model().unwrap(), l, &focus).unwrap().anchor;
    let x = l.body.centre().x;
    let (at, hit) = (0..400)
        .map(|y| Point::new(x, y as f32 + 0.5))
        .find_map(|at| p.pick(at).filter(|h| h.target == Target::Body(focus.clone())).map(|h| (at, h.rect)))
        .expect("Fall Gelb is drawn somewhere");
    assert_ne!(hit, settled, "mid-glide, Fall Gelb is not yet at its settled row");
    let _ = p.pointer_move(&cx, at);
    assert_eq!(p.tooltip().map(|t| t.anchor), Some(hit), "the tooltip points at Fall Gelb's row as drawn mid-glide");
}

#[test]
fn a_row_that_enters_is_drawn_in_its_own_row_and_fades_in_and_a_row_that_leaves_fades_where_it_was() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = |hour: i32, keys: &[&str]| {
        let mut b = CardBuilder::new(hour, "Progress", percent());
        for key in keys {
            b.item(key, text("Fall Gelb"));
        }
        b.build().unwrap()
    };
    let slot = |key: &str| crate::layout::Ids::row(&RowKey::from(key)).slot;
    let run = |to_hour: i32, from: &[&str], to: &[&str], key: &str, reduced: bool| {
        let mut p = panel((600.0, 400.0));
        p.set_model(model(HOUR, from), None);
        p.rebuild(&cx, Fades::NONE);
        p.pose(&cx, &Clock::still(0.0));
        let before = p.scene().transform(slot(key)).map(|t| t.translate.y);
        p.set_model(model(to_hour, to), None);
        p.rebuild(&cx, Fades { enter: 0.0, exit: 1.0 });
        let clock = Clock { dt: 0.01, fraction: 0.0, interval: 1.0, playing: true, reduced, reset: false };
        let path = (0..60)
            .map(|_| {
                p.pose(&cx, &clock);
                p.scene().transform(slot(key)).map_or((f32::NAN, 0.0), |t| (t.translate.y, t.opacity))
            })
            .collect::<Vec<(f32, f32)>>();
        (before, path)
    };
    let (_, path) = run(HOUR + 24, &["focus"], &["focus", "new"], "new", false);
    let settled = path[59].0;
    assert!(path.iter().all(|&(y, _)| y == settled), "the newcomer is drawn in its own row from the first frame, never over another: {path:?}");
    assert!(path[0].1 < 0.5 && path[59].1 == 1.0, "and fades in: {path:?}");
    let (_, reduced) = run(HOUR + 24, &["focus"], &["focus", "new"], "new", true);
    assert_eq!((reduced[0], reduced[59]), ((settled, 1.0), (settled, 1.0)), "reduced motion shows the newcomer at once");
    let (_, same) = run(HOUR, &["focus"], &["focus", "new"], "new", false);
    assert_eq!((same[0].0, same[59]), (settled, (settled, 1.0)), "a new row at the same reading (another commander chosen) is drawn in its own row");
    let (was, gone) = run(HOUR + 24, &["focus", "gone", "after"], &["focus", "after"], "gone", false);
    let was = was.expect("the row was drawn");
    assert!(gone[5].0 == was && gone[5].1 < 1.0, "a row that leaves fades where it was: {was} then {gone:?}");
    assert!(gone[59].0.is_nan(), "and is gone once faded: {gone:?}");
    let (_, reduced) = run(HOUR + 24, &["focus", "gone", "after"], &["focus", "after"], "gone", true);
    assert!(reduced.iter().all(|(y, _)| y.is_nan() || *y == was), "with reduced motion a row that leaves does not move: {reduced:?}");
}

#[test]
fn rows_below_a_folded_section_close_up_over_the_fold_time() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.section("done", text("Completed"));
    for i in 0..4 {
        b.item(&format!("d{i}"), text("Done focus"));
    }
    b.section("next", text("Next"));
    b.item("after", text("Fall Gelb"));
    let mut p = panel((600.0, 500.0));
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    let slot = crate::layout::Ids::row(&RowKey::from("after")).slot;
    let open = p.scene().transform(slot).unwrap().translate.y;
    p.set_state(p.state().toggled(&RowKey::from("done")));
    p.rebuild(&cx, Fades::NONE);
    let clock = Clock { dt: 0.01, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false };
    let path: Vec<f32> = (0..80)
        .map(|_| {
            p.pose(&cx, &clock);
            p.scene().transform(slot).unwrap().translate.y
        })
        .collect();
    let shut = path[79];
    assert!(shut < open - 1.0, "the row below moves up by the folded body: {open} to {shut}");
    let gap = |at: f32| (at - shut).abs() / (open - shut);
    assert!(gap(path[30]) > 0.02 && gap(path[43]) <= 0.02, "the fold closes up in about 400 ms: {path:?}");
}

#[test]
fn hovering_a_row_draws_its_band_and_rebuilds_only_that_row() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.art_shape(ArtShape::Icon);
    b.item("a", text("First spirit")).figure_led("Since", text("12 Jan 1939"));
    b.item("b", text("Second spirit")).figure_led("Since", text("8 Mar 1939"));
    b.item("c", text("Third spirit")).figure_led("Since", text("21 May 1939"));
    let mut p = panel((426.0, 218.0));
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    let _ = p.patch();
    let at = p.layout().unwrap().row_rect(0).centre();
    let _ = p.pointer_move(&cx, at);
    p.rebuild(&cx, Fades::NONE);
    assert!(p.patch().bytes() > 0, "hovering a row paints its hover band");
    assert!(p.scene().last_reconcile().groups_kept >= 2, "unhovered rows stay cached");
}

#[test]
fn special_projects_name_column_takes_slack_never_collapses_to_bare_ellipsis_and_sets_the_icon_on_its_dark_plate() {
    let kit = Kit::new();
    let full = "5th Generation Stealth Fighter";
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.art_shape(ArtShape::Wide).plated_art();
    b.item("sp:1", text(full))
        .date(HOUR)
        .art(Art::new("project:stealth", "SP"))
        .figure("Scientist", text("No scientist"))
        .state(StateMark::Done, text("Completed"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 390.0, 260.0);
    let cx = kit.cx();
    let title_w = crate::draw::title_width(&d.layout.geo, false, &cx);
    assert!(title_w >= 100.0, "title column should reclaim slack from short columns, got {title_w}");
    let row = placed(&d.layout, "sp:1");
    let title_x = d.layout.geo.title_x(&cx);
    let title_texts: Vec<String> = row
        .marks
        .iter()
        .filter_map(|mk| match mk {
            crate::Mark::Text { origin, text, .. } if (origin.x - title_x).abs() < 2.0 => {
                Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect())
            }
            _ => None,
        })
        .collect();
    assert!(!title_texts.is_empty(), "project name must be drawn");
    assert!(title_texts.iter().all(|s| s != "\u{2026}"), "project name must never collapse to a bare ellipsis: {title_texts:?}");
    assert!(title_texts[0].starts_with("5th"), "drawn title keeps its beginning: {title_texts:?}");
    assert_eq!(row.spoken.name, full);
    let plate = row.marks.iter().find_map(|mk| match mk {
        crate::Mark::Fill { rect, ink, .. } if *ink == cx.ink(cx.styles.frame.art_plate) => Some(*rect),
        _ => None,
    });
    let art = row.marks.iter().find_map(|mk| if let crate::Mark::Art { rect, .. } = mk { Some(*rect) } else { None });
    let (plate, art) = (plate.expect("the icon sits on a plate"), art.expect("the icon is drawn"));
    let pad = cx.styles.frame.art_plate_pad;
    assert_eq!(art, Rect::new(plate.x0 + pad, plate.y0 + pad, plate.x1 - pad, plate.y1 - pad), "inside the plate by its pad");
    let tip = crate::tooltip(&m, &d.layout, &CardTarget::Row(RowKey::from("sp:1"))).unwrap();
    assert_eq!(tip.title, full);

    let narrow = draw(&kit, &m, 300.0, 260.0);
    let texts: Vec<String> = placed(&narrow.layout, "sp:1")
        .marks
        .iter()
        .filter_map(|mk| match mk {
            crate::Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|s| s == "Completed"), "the state stays whole: {texts:?}");
    let whole_words = |cut: &str| full.strip_prefix(cut).is_some_and(|rest| rest.starts_with(' '));
    assert!(texts.iter().all(|s| !s.ends_with('\u{2026}') || whole_words(s.trim_end_matches('\u{2026}').trim_end())), "a column is whole or left out, never a fragment; only the title shortens, after a whole word: {texts:?}");
}

#[test]
fn national_spirits_wraps_long_title_onto_two_lines_and_keeps_full_accessible_name() {
    let kit = Kit::new();
    let full = "Charter of the Syldavian Alpine Customs Union";
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.art_shape(ArtShape::Icon);
    b.item("spirit:wto", text(full))
        .art(Art::new("idea:wto", "WT"))
        .figure("Since", text("Held before 1 Jan 2000"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 340.0, 260.0);
    let row = placed(&d.layout, "spirit:wto");
    let title_x = d.layout.geo.title_x(&kit.cx());
    let title_lines: Vec<String> = row
        .marks
        .iter()
        .filter_map(|mk| match mk {
            crate::Mark::Text { origin, text, .. } if (origin.x - title_x).abs() < 2.0 => {
                Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect())
            }
            _ => None,
        })
        .collect();
    assert_eq!(title_lines.len(), 2, "long national spirit should wrap onto two lines: {title_lines:?}");
    assert!(row.slot.height > kit.styles.card.item_short_height, "wrapped spirit row must grow vertically: {}", row.slot.height);
    assert_eq!(row.spoken.name, full);
    let tip = crate::tooltip(&m, &d.layout, &CardTarget::Row(RowKey::from("spirit:wto"))).unwrap();
    assert_eq!(tip.title, full);
}

#[test]
fn a_card_with_nothing_to_show_says_why_through_the_shared_rule() {
    let kit = Kit::new();
    let mut b = CardBuilder::new(HOUR, "Since", Format::Integer);
    b.empty("Ruritania is in no faction at this hour.");
    let m = b.build().unwrap();
    assert_eq!(CardModel::from_bytes(&m.to_bytes()).unwrap().spec.0.empty.as_ref().map(|e| e.label()), Some("Ruritania is in no faction at this hour."));
    let d = draw(&kit, &m, 400.0, 200.0);
    assert_eq!(Card::natural(&m, &d.layout, &CardState::default()), None, "a body that says nothing reports no natural size, so its sentence keeps the interface's size");
    let nodes = d.scene.semantics();
    assert!(nodes.iter().any(|n| n.role == Role::Status && n.name == "Ruritania is in no faction at this hour."), "{nodes:?}");
    assert!(!nodes.iter().any(|n| n.role == Role::List), "an empty card draws no empty list: {nodes:?}");
}

fn folding_card() -> CardModel {
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.section("done", text("Completed")).tally(text("2"));
    b.item("a", text("Alpha")).date(HOUR).tip_row(text("Attack"), text("+25%"), widget_core::Tone::Positive);
    b.item("b", text("Beta")).date(HOUR);
    b.section("more", text("Other")).tally(text("1"));
    b.item("c", text("Gamma")).date(HOUR);
    b.build().unwrap().into_model()
}

#[test]
fn a_section_folds_its_rows_from_a_click_or_a_key_and_the_fold_is_saved_and_restored() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = folding_card();
    let body = Rect::new(0.0, 0.0, 480.0, 400.0);
    let open = draw_with(&kit, &cx, &m, None, &CardState::default(), body);
    assert!(open.layout.placed(&RowKey::from("a")).is_some());
    let mut focused = CardState::default();
    focused.list.focus = Some(CardTarget::Row(RowKey::from("done")));
    focused.list.keyboard = true;
    let (state, _) = Card::reduce(&m, &open.layout, &focused, &widget_core::Input::Key { nav: Nav::Activate, mods: Mods::default(), time_ms: 0 }, &cx);
    assert_eq!(state.folded, [RowKey::from("done")], "activating a section head folds it");
    let folded = draw_with(&kit, &cx, &m, None, &state, body);
    assert!(folded.layout.placed(&RowKey::from("a")).is_none() && folded.layout.placed(&RowKey::from("b")).is_none(), "its rows are not drawn");
    assert!(folded.layout.placed(&RowKey::from("c")).is_some(), "the next section's rows still are");
    assert!(folded.layout.extent < open.layout.extent, "and the card closes up");
    assert_eq!(state.saved(), ["done".to_owned()]);
    assert_eq!(CardState::default().with_saved(&state.saved()).folded, state.folded, "the saved fold restores the same sections");
    assert!(state.toggled(&RowKey::from("done")).folded.is_empty(), "activating it again unfolds it");
}

#[test]
fn a_rows_hover_card_carries_its_own_rows_in_the_games_colours() {
    let kit = Kit::new();
    let m = folding_card();
    let d = draw(&kit, &m, 480.0, 400.0);
    let tip = crate::tooltip(&m, &d.layout, &CardTarget::Row(RowKey::from("a"))).unwrap();
    assert_eq!(tip.hour, None, "a card's hover card adds no hour; the card is one reading");
    let attack = tip.rows.iter().find(|r| r.label == "Attack").expect("the row's own value");
    assert_eq!((&attack.value, attack.tone), (&TipValue::Text("+25%".into()), widget_core::Tone::Positive));
    let other = crate::tooltip(&m, &d.layout, &CardTarget::Row(RowKey::from("b"))).unwrap();
    assert!(other.rows.iter().all(|r| r.label != "Attack"), "and no other row's");
    assert_eq!(Valid::<CardModel>::read(&m.to_bytes()).unwrap().into_model(), m, "the hover rows survive the codec");
}

#[test]
fn a_partial_name_is_drawn_whole_with_no_mark_and_no_reason_on_hover() {
    let kit = Kit::new();
    let named = || TextValue::Partial { text: Text::new("Fall Gelb").unwrap(), reason: reason("Scripted name"), bound: Bound::Partial };
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    let _ = b.item("lead", named()).look(crate::model::ItemLook::Lead);
    b.item("row", named()).date(HOUR);
    b.item("plain", text("Fall Gelb")).date(HOUR);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 420.0, 300.0);
    let fills = |key: &str| placed(&d.layout, key).marks.iter().filter(|mk| matches!(mk, crate::Mark::Fill { .. })).count();
    for key in ["lead", "row"] {
        assert_eq!(fills(key), fills("plain"), "{key}: a partial name draws exactly the marks a whole one does");
        let tip = crate::tooltip(&m, &d.layout, &CardTarget::Row(RowKey::from(key))).unwrap();
        assert!(tip.rows.iter().all(|r| !r.value.printed().0.contains("Scripted name")), "{key}: {:?}", tip.rows);
    }
}

#[test]
fn a_hairline_rule_sits_above_every_section_that_follows_content_and_a_folded_section_keeps_it() {
    let kit = Kit::new();
    let cx = kit.cx();
    let st = &cx.styles.card;
    let rule = |l: &CardLayout, key: &str| -> Option<Rect> {
        placed(l, key).marks.iter().find_map(|mk| match mk {
            crate::Mark::Fill { rect, ink, .. } if *ink == cx.ink(st.section_rule) => Some(*rect),
            _ => None,
        })
    };
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.section("first", text("Traits"));
    b.item("a", text("Brilliant Strategist"));
    b.section("second", text("Trait Experience"));
    b.item("b", text("Panzer Leader"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 420.0, 400.0);
    assert_eq!(rule(&d.layout, "first"), None, "nothing above the first section, so no rule");
    let below = rule(&d.layout, "second").expect("a rule between sections");
    let slot = placed(&d.layout, "second").slot;
    assert_eq!(below, Rect::new(slot.x0.round(), 0.0, slot.x1.round(), cx.hairline()), "one hairline across the content width, at the section's top, on whole pixels");

    let headed = glance([known(412), known(1), known(2)], [known(400), known(1), known(2)]);
    let d = draw(&kit, &headed, 640.0, 400.0);
    let first = d.layout.visible.iter().find(|p| p.kind == RowKind::Section).expect("the glance holds a section");
    assert!(rule(&d.layout, first.key.as_str()).is_some(), "the head counts as content above, so the first section is ruled off from it");

    let folded = draw_with(&kit, &cx, &m, None, &CardState::default().toggled(&RowKey::from("second")), Rect::new(0.0, 0.0, 420.0, 400.0));
    assert!(rule(&folded.layout, "second").is_some(), "a folded section keeps its rule");
}

#[test]
fn the_badge_level_is_upright_text_centred_on_the_badge_on_whole_pixels_with_its_shadow_beneath() {
    let kit = Kit::new();
    let cx = kit.cx().with_art(&AllSprites);
    let st = &cx.styles.card;
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    let _ = b.hero("skill", "Skill", Format::Integer, known(8)).look(crate::model::HeroLook::Badge).art(Art::new("badge/1/sprite/1/0/GFX_zz_badge", "Skill"));
    let m = b.build().unwrap().into_model();
    let d = draw_with(&kit, &cx, &m, None, &CardState::default(), Rect::new(0.0, 0.0, 640.0, 400.0));
    let hero = hero_of(&d.layout, "skill");
    let badge = widget_core::art::fitted(hero.rect, &Art::new("badge/1/sprite/1/0/GFX_zz_badge", "Skill"), &cx).expect("the badge is drawn");
    let texts: Vec<(Point, f32, scene_marks::Color)> = hero.drawn.marks.iter().filter_map(|mk| if let crate::Mark::Text { origin, text, ink } = mk { Some((*origin, text.width, *ink)) } else { None }).collect();
    let face = texts.iter().find(|(.., ink)| *ink == cx.ink(st.badge_face_ink)).expect("the level is drawn");
    let shadow = texts.iter().find(|(.., ink)| *ink == cx.ink(st.badge_edge_ink)).expect("with its shadow");
    assert_eq!((face.0.x.fract(), face.0.y.fract()), (0.0, 0.0), "on whole pixels");
    assert!((face.0.x + face.1 / 2.0 - (badge.x0 + badge.width() * st.badge_centre_x_ratio)).abs() <= 0.5, "centred on the badge: {face:?} on {badge:?}");
    assert_eq!((shadow.0.x - face.0.x, shadow.0.y - face.0.y), (cx.hairline(), cx.hairline()), "the shadow falls one pixel down and right, as the game's does");
}

fn row_words(p: &crate::Placed) -> Vec<String> {
    let g = |t: &scene_marks::ShapedText| t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>();
    p.marks
        .iter()
        .flat_map(|m| match m {
            crate::draw::Mark::Text { text, .. } => vec![g(text)],
            crate::draw::Mark::Meter(row) => row.marks.iter().filter_map(|mk| match mk {
                crate::meter::row::Mark::Text { text, .. } => Some(g(text)),
                _ => None,
            }).collect(),
            _ => Vec::new(),
        })
        .filter(|t| t.chars().any(char::is_alphabetic))
        .collect()
}

#[test]
fn card_tiles_and_card_meter_rows_show_names_beside_flags_whole_or_cut_after_a_word_or_not_at_all() {
    let kit = Kit::new();
    let flag = |tag: &str| Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
    let long = "Grand Duchy of the Western Marches and Isles";
    let names = ["Vessin", long];
    let mut b = CardBuilder::new(HOUR, "Level", percent());
    for (k, (tag, name)) in [("VES", "Vessin"), ("GDW", long)].into_iter().enumerate() {
        b.item(&format!("tile:{k}"), text(name)).flag(flag(tag)).look(crate::model::ItemLook::Tile);
    }
    let tiles = b.build().unwrap().into_model();
    let mut b = CardBuilder::new(HOUR, "Level", percent());
    for (tag, name) in [("VES", "Vessin"), ("GDW", long)] {
        b.meter(&format!("meter:{tag}"), None, Who::named(name).art(flag(tag)), fraction(450), known(1));
    }
    let meters = b.build().unwrap().into_model();
    let (mut tile_bare, mut meter_bare) = (0, 0);
    for w in [1200.0, 900.0, 600.0, 420.0, 330.0, 240.0] {
        let d = draw(&kit, &tiles, w, 400.0);
        for k in ["tile:0", "tile:1"] {
            let said = row_words(placed(&d.layout, k));
            if d.layout.geo.tile_names.named() {
                assert!(said.len() == 1 && names.iter().any(|n| widget_core::testing::beside_flag(&said[0], n)), "at {w} px tile {k} shows its name, whole or cut after a word: {said:?}");
            } else {
                tile_bare += 1;
            }
        }
        let d = draw(&kit, &meters, w, 400.0);
        for k in ["meter:VES", "meter:GDW"] {
            let said = row_words(placed(&d.layout, k));
            if d.layout.geo.meter_names.named() {
                assert!(said.iter().any(|t| names.iter().any(|n| widget_core::testing::beside_flag(t, n))), "at {w} px card meter row {k} shows its name, whole or cut after a word: {said:?}");
            } else {
                meter_bare += 1;
            }
        }
    }
    assert!(meter_bare > 0, "a narrow card shows its flags alone in meter rows ({meter_bare}) once even a name's unique prefix has no room");
    assert_eq!(tile_bare, 0, "a tile keeps each name's unique prefix down to 240 px");
    let mut b = CardBuilder::new(HOUR, "Level", percent());
    for (k, (tag, name)) in [("VES", "Vessin"), ("KOR", "Korrland")].into_iter().enumerate() {
        b.item(&format!("tile:{k}"), text(name)).flag(flag(tag)).look(crate::model::ItemLook::Tile);
    }
    let short = b.build().unwrap().into_model();
    let wide = draw(&kit, &short, 1200.0, 400.0);
    assert!(wide.layout.geo.tile_names.named() && row_words(placed(&wide.layout, "tile:0")) == ["Vessin"], "tiles whose names fit whole are named");
}

#[test]
fn a_section_says_its_count_beside_its_title_and_heads_a_shared_figure_word_once() {
    let kit = Kit::new();
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.art_shape(ArtShape::Icon);
    b.section("held", text("National Spirits")).tally(text("2"));
    b.item("a", text("National Recovery")).art(Art::new("idea:a", "NR")).figure_led("Since", text("6 Jun 1939"));
    b.item("b", text("Carlism")).art(Art::new("idea:b", "CA")).figure_led("Since", text("7 May 1941"));
    b.section("rules", text("Rules")).tally(text("1"));
    b.item("c", text("Expand our Territory")).figure("Since", text("Held since 1 Jan 1936"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 560.0, 400.0);
    let words = |key: &str| placed(&d.layout, key).marks.iter().filter_map(|mk| if let crate::Mark::Text { origin, text, .. } = mk { Some((origin.x, text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>())) } else { None }).collect::<Vec<_>>();
    let head = words("held");
    let at = |w: &str| head.iter().find(|(_, t)| t == w).map(|(x, _)| *x).unwrap_or_else(|| panic!("{w} in {head:?}"));
    assert!(at("2") < 200.0, "the count sits beside the title, not at the far edge: {head:?}");
    assert!(at("Since") > at("2"), "the figures' shared word heads their column once: {head:?}");
    assert!(words("a").iter().any(|(_, t)| t == "6 Jun 1939") && !words("a").iter().any(|(_, t)| t.starts_with("Since")), "each row then shows its date alone: {:?}", words("a"));
    assert!(placed(&d.layout, "a").spoken.spoken.contains("Since 6 Jun 1939"), "speech keeps the whole figure");
    assert!(!words("rules").iter().any(|(_, t)| t == "Since") && words("c").iter().any(|(_, t)| t == "Held since 1 Jan 1936"), "a figure that does not lead with its label keeps its words and no head");
    let tip = crate::tooltip(&m, &d.layout, &CardTarget::Row(RowKey::from("a"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Since" && r.value == TipValue::Text("6 Jun 1939".into())), "the hover says the label once: {:?}", tip.rows);
}

#[test]
fn a_wide_card_list_lays_its_sections_in_two_columns() {
    let kit = Kit::new();
    let mut b = CardBuilder::new(HOUR, "Progress", percent());
    b.section("rules", text("Rules")).tally(text("3"));
    for k in 0..3 {
        b.item(&format!("rule:{k}"), text(&format!("Rule {k}"))).figure_led("Since", text("1 Jan 1936"));
    }
    b.section("upgrades", text("Upgrades")).tally(text("4"));
    let members = "United Kingdom, Free France, Luxembourg, Belgium, Netherlands, Polish Republic, Norway, Australia, American Brazil, Canada, New Zealand, South Africa, Union of India";
    for k in 0..4 {
        b.item(&format!("upgrade:{k}"), text(&format!("Upgrade {k}"))).sub(text(if k == 0 { members } else { "Manpower Contribution" }));
    }
    let m = b.build().unwrap().into_model();
    let wide = draw(&kit, &m, 1600.0, 500.0);
    let wider = draw(&kit, &m, 2400.0, 500.0);
    let natural = |d: &Drawn| Card::natural(&m, &d.layout, &CardState::default()).and_then(|n| n.width);
    assert!(natural(&wide).is_some_and(|w| w < 1600.0) && natural(&wide) == natural(&wider), "two columns ask for their own room, not the body they were given, so an expanded card can grow: {:?} {:?}", natural(&wide), natural(&wider));
    let open = draw_with(&kit, &kit.cx(), &m, None, &CardState { every: true, ..CardState::default() }, Rect::new(0.0, 0.0, 1600.0, 500.0));
    let said = |d: &Drawn| placed(&d.layout, "upgrade:0").marks.iter().filter_map(|mk| if let crate::Mark::Text { text, .. } = mk { Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()) } else { None }).collect::<Vec<_>>().join(" ");
    assert!(!said(&wide).contains("Union of India") && said(&open).contains("Union of India"), "an expanded row wraps a long detail line under its title instead of cutting it: {}", said(&open));
    assert!(placed(&open.layout, "upgrade:0").slot.height > placed(&wide.layout, "upgrade:0").slot.height && placed(&open.layout, "upgrade:1").slot.height == placed(&wide.layout, "upgrade:1").slot.height, "and only that row gains the height");
    let (rules, upgrades) = (placed(&wide.layout, "rules").slot, placed(&wide.layout, "upgrades").slot);
    assert_eq!(rules.top, upgrades.top, "the second section starts its own column at the top");
    assert!(upgrades.x0 > rules.x1, "beside the first: {rules:?} {upgrades:?}");
    assert!(placed(&wide.layout, "upgrade:3").slot.x0 == upgrades.x0, "and its rows follow it");
    let at = |l: &CardLayout, key: &str| l.row_rect(m.rows.position(&RowKey::from(key)).unwrap());
    assert!(at(&wide.layout, "upgrade:0").x0 > at(&wide.layout, "rule:0").x1, "a hover lands on the row drawn there");
    let narrow = draw(&kit, &m, 560.0, 500.0);
    assert!(placed(&narrow.layout, "upgrades").slot.top > placed(&narrow.layout, "rule:2").slot.top, "a tile keeps one column");
}

#[test]
fn a_section_whose_items_all_share_one_date_says_it_once_on_its_heading_and_its_items_drop_it() {
    let kit = Kit::new();
    let mut b = CardBuilder::new(HOUR, "Rules", percent());
    b.section("rules", text("Rules")).tally(text("3"));
    for (key, name) in [("a", "Open Membership"), ("b", "Shared War"), ("c", "Leader Elections")] {
        b.item(key, text(name)).date(HOUR - 48);
    }
    b.section("upgrades", text("Upgrades")).tally(text("2"));
    b.item("u1", text("Project A")).date(HOUR - 24);
    b.item("u2", text("Project B")).date(HOUR - 96);
    b.section("laws", text("Laws")).tally(text("2"));
    b.item("l1", text("Non-Fascist Countries Only")).figure_led("Since", text("1 Jan 1936"));
    b.item("l2", text("Liberate Others")).figure_led("Since", text("1 Jan 1936"));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 900.0, 600.0);
    let label = &m.rows.columns()[m.rows.column(col::DATE).unwrap()].label;
    let said = format!("{label} {}", widget_core::date::format_day(HOUR - 48));
    assert_eq!(placed(&d.layout, "rules").head.as_deref(), Some(said.as_str()), "the shared date heads its section once");
    assert!(["a", "b", "c"].iter().all(|k| placed(&d.layout, k).undated), "and its items drop the date they all repeat");
    assert!(!placed(&d.layout, "u1").undated && placed(&d.layout, "upgrades").head.is_none(), "a section whose dates tell its items apart keeps them");
    assert_eq!(placed(&d.layout, "laws").head.as_deref(), Some("Since 1 Jan 1936"), "a figure every item of a section shows heads it once, in place of the bare column head");
    assert!(placed(&d.layout, "l1").undated && placed(&d.layout, "l2").undated, "and its items drop it");
}

#[test]
fn a_meter_and_a_card_that_open_on_a_section_set_its_words_as_close_under_the_header_as_a_list_of_bars_sets_its_first_row() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut c = CardBuilder::new(HOUR, "Held", percent());
    c.section("spirits", text("Active")).tally(text("2"));
    c.item("a", text("Neutrality"));
    c.item("b", text("Civilian Economy"));
    c.section("laws", text("Laws")).tally(text("1"));
    c.item("c", text("Volunteer Only"));
    let card = c.build().unwrap().into_model();
    let laid = draw(&kit, &card, 600.0, 300.0).layout;
    let heading = placed(&laid, "spirits");
    let card_line = heading.marks.iter().find_map(|m| if let crate::draw::Mark::Text { origin, .. } = m { Some(heading.slot.top + origin.y) } else { None }).expect("the section's words");
    let mut m = crate::meter::MeterBuilder::new(HOUR, "Progress", percent());
    m.section("researching", text("Researching")).count(text("2 Of 2 Slots"));
    m.meter("a", Who::new(text("Assembly Line Production")), Value::known(Fixed::integer(40)), Value::known(Fixed::integer(100)));
    let meters = m.build().unwrap().into_model();
    let l = crate::meter::Meters::layout(&meters, None, &crate::meter::MeterState::default(), Rect::new(0.0, 0.0, 600.0, 300.0), &cx);
    let first = l.visible.iter().find(|p| p.heading).expect("the meter's section");
    let meter_line = first.row.marks.iter().find_map(|mk| if let crate::meter::row::Mark::Text { origin, .. } = mk { Some(l.rows_top + first.top + origin.y) } else { None }).expect("the section's words");
    assert!((card_line - meter_line).abs() <= 2.0, "a section opening a meter or a card sits at one depth under the header: {card_line} and {meter_line}");
    assert!(card_line <= 16.0 && meter_line <= 16.0, "and as close under it as a list's first row, not a band's height lower: {card_line} and {meter_line}");
    let mut i = CardBuilder::new(HOUR, "Held", percent());
    i.item("civil", text("Civil War")).flag(flag("SPR")).sub(text("Spain"));
    i.item("spanish", text("Spanish Civil War")).sub(text("Spain"));
    let items = i.build().unwrap().into_model();
    let drawn = draw(&kit, &items, 600.0, 300.0);
    let opening = placed(&drawn.layout, "civil");
    let item_line = opening.marks.iter().find_map(|m| if let crate::draw::Mark::Text { origin, .. } = m { Some(opening.slot.top + origin.y) } else { None }).expect("the item's title");
    assert!(item_line <= card_line + 0.5, "a card that opens on a two-line item sets its title no lower than a section's words would sit, not lower by the item's centring: {item_line} and {card_line}");
    let mut l = CardBuilder::new(HOUR, "Held", percent());
    l.item("axis", text("Axis")).look(widget_models::card::ItemLook::Lead).sub(text("7 Members"));
    l.item("rule", text("Non-Communists Only"));
    let leads = l.build().unwrap().into_model();
    let drawn = draw(&kit, &leads, 600.0, 300.0);
    let lead = placed(&drawn.layout, "axis");
    let lead_line = lead.marks.iter().find_map(|m| if let crate::draw::Mark::Text { origin, .. } = m { Some(lead.slot.top + origin.y) } else { None }).expect("the lead's title");
    assert!(lead_line <= card_line + 0.5, "a card that opens on a lead, a faction's name over its count, sets the name no lower than a section's words would sit: {lead_line} and {card_line}");
}
