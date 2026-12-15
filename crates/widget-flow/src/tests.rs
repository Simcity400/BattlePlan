use widget_core::Resolve;
use proptest::prelude::*;
use scene_marks::{Fades, Patch, Point, Rect, Role, Scene};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use widget_core::model::{Cell, Codec, Column, Model, Paint, RowKey, Table, Valid};
use widget_core::testing::{Expected, KeptKit, MonoMeasure, Names, Poke, Refused, Step, expected_facts_hold, kept_matches_full};
use widget_core::tooltip::TipValue;
use widget_core::value::{Bound, Reason, Text};
use widget_core::{Art, ArtAtlas, Body, Clock, Ctx, Family, Fixed, Format, FrameContent, Out, Panel, Picture, Pose, Shown, Target, TextValue, Value};

use crate::facts::{Cols, FLOWS_EXCEED, Index, PARTS_EXCEED, Unaccounted, compose_edge, compose_node};
use crate::layout::{FlowLayout, FlowState, FlowTarget, Mark};
use crate::plan::End;
use crate::{BuildError, Flow, FlowBuilder, FlowModel, Of, Side, Who, col};

struct Kit {
    tokens: Tokens,
    styles: FamilyStyles,
    text: MonoMeasure,
}

fn grey() -> scene_marks::Color {
    let kit = Kit::new();
    kit.cx().ink(kit.styles.missing.hatch_ground)
}

impl Kit {
    fn new() -> Self {
        widget_frame::install();
        Kit { tokens: Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
    }

    fn shared() -> &'static Self {
        static KIT: std::sync::OnceLock<Kit> = std::sync::OnceLock::new();
        KIT.get_or_init(Self::new)
    }

    fn cx(&self) -> Ctx<'_> {
        Ctx::new(&self.tokens, &self.styles, &self.text, 0)
    }
}

fn v(m: FlowModel) -> Valid<FlowModel> {
    Valid::new(m).unwrap()
}

fn known(n: i64) -> Value {
    Value::known(Fixed::integer(i128::from(n)))
}

fn reason(r: &str) -> Reason {
    Reason::new(r).unwrap()
}

fn text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).unwrap())
}

fn partial(n: i64) -> Value {
    Value::partial(Fixed::integer(i128::from(n)), reason("2 deals unread"), Bound::Partial)
}

fn at_least(n: i64) -> Value {
    Value::partial(Fixed::integer(i128::from(n)), reason("3 days unread"), Bound::AtLeast)
}

const UNREAD: &str = "A deal's daily delivery was not recorded at this hour";

fn unread() -> Value {
    Value::NotRecorded(reason(UNREAD))
}

fn node(k: &str) -> FlowTarget {
    FlowTarget::Node(End::Node(RowKey::from(k)))
}

#[test]
fn of_two_senders_the_recording_paints_alike_the_later_s_links_are_striped_and_a_hovered_link_is_edged_end_to_end() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = trade();
    b.tint(crate::Tint::Sender);
    b.node("ARV", Side::Centre, Who::named("Arvenia"));
    let alike = [scene_marks::Color::rgba(0x33, 0x66, 0xcc, 255), scene_marks::Color::rgba(0x35, 0x69, 0xce, 255)];
    for (k, name, paint) in [("BEL", "Belmont", Paint::Recorded(alike[0])), ("COR", "Cordia", Paint::Recorded(alike[1])), ("DRA", "Dravia", Paint::Series(4))] {
        b.node(k, Side::Left, Who::named(name).paint(paint));
        b.edge(k, "ARV", known(10));
    }
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 320.0);
    let striped = |from: &str| placed(&d.layout, &ribbon(from, "ARV")).marks.iter().any(|mk| matches!(mk, Mark::Stripes { .. }));
    assert_eq!((striped("BEL"), striped("COR"), striped("DRA")), (false, true, false), "the later of two senders the recording paints alike takes stripes across its links");
    let keys: Vec<(String, widget_core::paint::Pattern)> = d.layout.fixed.legend.as_ref().expect("a sender-tinted flow keys its colours").1.iter().map(|e| (e.label.clone(), e.pattern)).collect();
    let solid = widget_core::paint::Pattern::Solid;
    assert_eq!(keys, [("Belmont".to_owned(), solid), ("Cordia".to_owned(), widget_core::paint::Pattern::Striped), ("Dravia".to_owned(), solid)], "each sender's colour has a key, the striped one striped");
    let link_ink = placed(&d.layout, &ribbon("DRA", "ARV")).marks.iter().find_map(|mk| if let Mark::Band { ink, .. } = mk { Some(ink.with_alpha(1.0)) } else { None }).unwrap();
    assert_eq!(d.layout.fixed.legend.as_ref().unwrap().1[2].colour.with_alpha(1.0), link_ink, "a key is its sender's link colour");

    let edge = cx.ink(cx.styles.flow.lit_edge_mark);
    for how in ["hovered", "focused"] {
        let mut state = FlowState::default();
        if how == "hovered" {
            state.list.hover = Some(ribbon("COR", "ARV"));
        } else {
            state.list.focus = Some(ribbon("COR", "ARV"));
            state.list.keyboard = true;
        }
        let d = draw_with(&kit, &m, None, &state, Rect::new(0.0, 0.0, 640.0, 320.0));
        let link = placed(&d.layout, &ribbon("COR", "ARV"));
        let band = link.marks.iter().find_map(|mk| if let Mark::Band { x, .. } = mk { Some(*x) } else { None }).expect("the link is drawn");
        let edges: Vec<(f32, f32)> = link.marks.iter().filter_map(|mk| match mk { Mark::Band { x, ink, .. } if *ink == edge => Some(*x), _ => None }).collect();
        assert_eq!(edges, [band, band], "a {how} link is edged along both sides from end to end, so it is followed without its colour");
        assert!(placed(&d.layout, &ribbon("BEL", "ARV")).marks.iter().all(|mk| !matches!(mk, Mark::Band { ink, .. } if *ink == edge)), "only that link is edged");
    }

    let mut b = trade();
    b.legend(widget_core::legend_at::LegendAt::Top, true);
    b.part("bel", text("Belmont Ore"), Some(Paint::Recorded(alike[0])));
    b.part("cor", text("Cordia Ore"), Some(Paint::Recorded(alike[1])));
    b.node("ARV", Side::Centre, Who::named("Arvenia"));
    b.node("DRA", Side::Left, Who::named("Dravia"));
    b.edge("DRA", "ARV", known(26)).part("bel", known(16)).part("cor", known(10));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 320.0);
    assert_eq!(placed(&d.layout, &ribbon("DRA", "ARV")).marks.iter().filter(|mk| matches!(mk, Mark::Stripes { .. })).count(), 1, "of two parts the recording paints alike, the later's band in a link is striped");
    let keyed: Vec<(String, widget_core::paint::Pattern)> = d.layout.fixed.legend.as_ref().expect("a parts legend").1.iter().map(|e| (e.label.clone(), e.pattern)).collect();
    assert_eq!(keyed, [("Belmont Ore".to_owned(), widget_core::paint::Pattern::Solid), ("Cordia Ore".to_owned(), widget_core::paint::Pattern::Striped)], "and its key shows the stripes");
    let tip = crate::tooltip(&m, &d.layout, &ribbon("DRA", "ARV")).unwrap();
    for (index, (label, pattern)) in keyed.iter().enumerate() {
        let row = tip.rows.iter().find(|row| row.label == *label).unwrap();
        assert_eq!(row.swatch, Some(widget_core::paint::Swatch::Paint(Paint::Recorded(alike[index]), *pattern)));
    }
}

fn ribbon(a: &str, b: &str) -> FlowTarget {
    FlowTarget::Ribbon(End::Node(RowKey::from(a)), End::Node(RowKey::from(b)))
}

fn trade() -> FlowBuilder {
    let mut b = FlowBuilder::centred(10, "Amount", Format::Integer);
    b.headers("Imports from", "Exports to").unit("per day").others("other partner", "other partners");
    b
}

fn centred(hol: Value, raj: Value, eng: Value) -> FlowModel {
    let mut b = trade();
    b.node("USA", Side::Centre, Who::named("United States"));
    b.node("HOL", Side::Left, Who::named("Netherlands").paint(Paint::Series(1)));
    b.node("RAJ", Side::Left, Who::named("Raj").paint(Paint::Series(2)));
    b.node("ENG", Side::Right, Who::named("England").paint(Paint::Series(3)));
    b.edge("HOL", "USA", hol);
    b.edge("RAJ", "USA", raj);
    b.edge("USA", "ENG", eng);
    b.build().unwrap().into_model()
}

fn group() -> FlowModel {
    let mut b = FlowBuilder::bipartite(10, "Licences", Format::Integer);
    b.headers("Licensors", "Licensees").joiner(" licenses to ");
    for (k, n) in [("ITA", "Italy"), ("SOV", "Soviet Union"), ("SPD", "Spain")] {
        b.node(&format!("s:{k}"), Side::Left, Who::named(n));
    }
    for (k, n) in [("SPD", "Spain"), ("SPR", "Republic"), ("ITA", "Italy")] {
        b.node(&format!("r:{k}"), Side::Right, Who::named(n));
    }
    b.edge("s:ITA", "r:SPD", known(9));
    b.edge("s:SOV", "r:SPR", known(4));
    b.edge("s:SPD", "r:ITA", known(1));
    b.build().unwrap().into_model()
}

struct Drawn {
    layout: FlowLayout,
    scene: Scene,
    picture: Picture<FlowTarget>,
    patch: Patch,
}

fn draw_with(kit: &Kit, model: &FlowModel, next: Option<&FlowModel>, state: &FlowState, body: Rect) -> Drawn {
    let cx = kit.cx();
    let layout = Flow::layout(model, next, state, body, &cx);
    let mut out = Out::new();
    Flow::marks(model, &layout, state, &cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    assert!(scene.faults().is_empty(), "the scene has faults: {}", scene.faults());
    Pose::new().apply(&picture, &Clock::still(0.0), &kit.tokens, &mut scene);
    let patch = scene.patch();
    Drawn { layout, scene, picture, patch }
}

fn draw(kit: &Kit, model: &FlowModel, w: f32, h: f32) -> Drawn {
    draw_with(kit, model, None, &FlowState::default(), Rect::new(0.0, 0.0, w, h))
}

fn shown_as(l: &FlowLayout, subject: &str, fact: &str) -> Option<Shown> {
    crate::layout::drawn(l).into_iter().find(|d| &*d.subject == subject && d.fact == fact).map(|d| d.shown)
}

fn placed<'a>(l: &'a FlowLayout, t: &FlowTarget) -> &'a crate::Placed {
    l.placed(t).unwrap_or_else(|| panic!("{t:?} is placed"))
}

fn inside(p: &crate::Placed) -> Vec<Point> {
    p.marks
        .iter()
        .filter_map(|m| match m {
            Mark::Rect { rect: r, .. } if r.from.width() > 1.0 && r.from.height() > 1.0 => Some(r.from.centre()),
            Mark::Band { x, edges, curvature, .. } if edges.from.a1 - edges.from.a0 > 1.0 => {
                let (top, bottom) = edges.from.at(0.5, *curvature);
                Some(Point::new(f32::midpoint(x.0, x.1), f32::midpoint(top, bottom)))
            }
            _ => None,
        })
        .collect()
}

fn band(p: &crate::Placed) -> ((f32, f32), scene_marks::Tween<scene_marks::BandEdges>, f32) {
    p.marks.iter().find_map(|m| if let Mark::Band { x, edges, curvature, .. } = m { Some((*x, *edges, *curvature)) } else { None }).expect("a drawn band")
}

#[test]
fn the_builder_refuses_what_it_cannot_draw_by_name() {
    let mut b = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    b.node("a", Side::Left, Who::named("A"));
    b.node("a", Side::Right, Who::named("B"));
    let r = b.build().unwrap_err();
    assert_eq!(r.row, Some(RowKey::from("a")), "{r}");
    let mut b = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    b.node("a", Side::Left, Who::named("A"));
    b.edge("a", "nowhere", known(1));
    let r = b.build().unwrap_err();
    assert_eq!((r.row.as_ref().map(RowKey::as_str), r.column.as_deref()), (Some("a>nowhere"), Some(col::TO)), "{r}");
    let mut b = FlowBuilder::centred(1, "Amount", Format::Integer);
    b.node("a", Side::Left, Who::named("A"));
    assert!(b.build().unwrap_err().rule.contains("exactly one centre node"));
    let mut b = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    b.node("a", Side::Left, Who::named("A"));
    b.node("b", Side::Right, Who::named("B"));
    b.edge("b", "a", known(1));
    let r = b.build().unwrap_err();
    assert_eq!((r.row.as_ref().map(RowKey::as_str), r.column.as_deref()), (Some("b>a"), Some(col::FROM)), "{r}");
}

fn with_table(m: &FlowModel, of: Of, edit: impl FnOnce(&mut Vec<Column>, &mut Vec<(RowKey, Vec<Cell>)>)) -> FlowModel {
    let t = match of {
        Of::Parts => &m.parts,
        Of::Nodes => &m.nodes,
        Of::Edges => &m.edges,
    };
    let mut columns = t.columns().to_vec();
    let mut rows: Vec<(RowKey, Vec<Cell>)> = t.rows().iter().map(|r| (r.key.clone(), r.cells.to_vec())).collect();
    edit(&mut columns, &mut rows);
    let mut out = Table::new(columns);
    for (k, cells) in rows {
        out.push(k, cells).unwrap();
    }
    let mut m = m.clone();
    match of {
        Of::Parts => m.parts = out,
        Of::Nodes => m.nodes = out,
        Of::Edges => m.edges = out,
    }
    m
}

fn base() -> FlowModel {
    let mut b = trade();
    b.part("oil", text("Oil"), Some(Paint::Series(0)));
    b.part("steel", text("Steel"), Some(Paint::Series(1)));
    b.node("USA", Side::Centre, Who::named("United States"));
    b.node("HOL", Side::Left, Who::named("Netherlands")).total(known(26));
    b.node("ENG", Side::Right, Who::named("England"));
    b.edge("HOL", "USA", known(26)).part("oil", known(20)).part("steel", known(6));
    b.edge("USA", "ENG", known(74)).part("oil", known(74));
    b.build().unwrap().into_model()
}

type Rule = (&'static str, FlowModel, Option<&'static str>, Option<&'static str>, &'static str);

fn refused_models() -> Vec<Rule> {
    let m = base();
    let n = |k: &str| m.nodes.column(k).unwrap();
    let e = |k: &str| m.edges.column(k).unwrap();
    let (side, name, total) = (n(col::SIDE), n(col::NAME), n(col::TOTAL));
    let (from, to, amount, oil) = (e(col::FROM), e(col::TO), e(col::AMOUNT), e(&col::part("oil")));
    vec![
        ("a node without its name", with_table(&m, Of::Nodes, |_, r| r[1].1[name] = Cell::Empty), Some("HOL"), None, "holds no name"),
        ("a node on no side", with_table(&m, Of::Nodes, |_, r| r[1].1[side] = Cell::Int(9)), Some("HOL"), None, "is on no side"),
        ("a name where a total belongs", with_table(&m, Of::Nodes, |_, r| r[1].1[total] = Cell::Text(text("x"))), Some("HOL"), Some(col::TOTAL), "wrong kind"),
        ("a negative total", with_table(&m, Of::Nodes, |_, r| r[1].1[total] = Cell::Value(known(-1))), Some("HOL"), Some(col::TOTAL), "negative"),
        ("a second centre", with_table(&m, Of::Nodes, |_, r| r[2].1[side] = Cell::Int(2)), Some("ENG"), Some(col::SIDE), "exactly one centre"),
        ("no node side column", with_table(&m, Of::Nodes, |c, r| {
            c.remove(side);
            r.iter_mut().for_each(|x| {
                x.1.remove(side);
            });
        }), None, Some(col::SIDE), "flows need the node column"),
        ("an edge without its amount", with_table(&m, Of::Edges, |_, r| r[0].1[amount] = Cell::Empty), Some("HOL>USA"), None, "holds no amount"),
        ("a negative part", with_table(&m, Of::Edges, |_, r| r[0].1[oil] = Cell::Value(known(-3))), Some("HOL>USA"), Some("part:oil"), "negative"),
        ("an edge to a node it does not hold", with_table(&m, Of::Edges, |_, r| r[0].1[to] = Cell::Key(RowKey::from("GER"))), Some("HOL>USA"), Some(col::TO), "does not hold"),
        ("an edge from the wrong side", with_table(&m, Of::Edges, |_, r| r[1].1[from] = Cell::Key(RowKey::from("ENG"))), Some("USA>ENG"), Some(col::FROM), "wrong side"),
        ("two edges joining the same nodes", with_table(&m, Of::Edges, |_, r| {
            let mut twin = r[0].clone();
            twin.0 = RowKey::from("twin");
            r.push(twin);
        }), Some("twin"), None, "same two nodes"),
        ("a part column without its part", with_table(&m, Of::Parts, |_, r| {
            r.remove(1);
        }), None, Some("part:steel"), "needs both"),
    ]
}

fn refused() -> Vec<Refused<FlowModel>> {
    let from = v(base());
    let mut all = Vec::new();
    for (_, m, row, column, rule) in refused_models() {
        all.push(Refused::Bytes { bytes: m.to_bytes(), names: Names { row, column, rule } });
        all.push(Refused::Delta { from: from.clone(), delta: from.diff(&m), names: Names { row, column, rule } });
    }
    all
}

#[test]
fn every_rule_refuses_its_bytes_and_its_delta_by_name_and_leaves_the_model_unchanged() {
    for (what, m, row, column, rule) in refused_models() {
        let r = m.check().expect_err(what);
        assert_eq!((r.row.as_ref().map(RowKey::as_str), r.column.as_deref()), (row, column), "{what}: {r}");
        assert!(r.rule.contains(rule), "{what}: {r}");
        assert!(matches!(Valid::<FlowModel>::read(&m.to_bytes()), Err(widget_core::model::CodecError::Refused(_))), "{what}");
        let start = v(base());
        let mut held = start.clone();
        match held.apply(&start.diff(&m)) {
            Err(widget_core::model::DeltaError::Refused(r)) => {
                assert_eq!((r.row.as_ref().map(RowKey::as_str), r.column.as_deref()), (row, column), "{what}: the delta is refused as {r}");
            }
            other => panic!("{what}: the delta is not refused by name: {other:?}"),
        }
        assert_eq!(held, start, "{what}: a refused delta changes nothing");
    }
    let err: BuildError = BuildError::NoAmount(RowKey::from("x"));
    assert!(err.to_string().contains("not recorded is still an amount"));
}

#[test]
fn a_node_total_and_its_flows_are_separate_facts_and_the_difference_is_unaccounted() {
    let m = |total: Value, a: Value, b: Value| {
        let mut f = FlowBuilder::bipartite(1, "Amount", Format::Integer);
        f.node("s", Side::Left, Who::named("Sender")).total(total);
        f.node("r1", Side::Right, Who::named("One"));
        f.node("r2", Side::Right, Who::named("Two"));
        f.edge("s", "r1", a);
        f.edge("s", "r2", b);
        f.build().unwrap().into_model()
    };
    let facts = |model: &FlowModel| {
        let cols = Cols::of(model);
        let ix = Index::of(model, &cols);
        let f = compose_node(model, &cols, &ix, 0);
        (f.figure().value().clone(), f.flows.value().clone(), f.unaccounted.clone())
    };
    assert_eq!(facts(&m(known(30), known(10), known(20))), (known(30), known(30), Unaccounted::None), "totals that agree leave nothing unaccounted");
    assert_eq!(facts(&m(known(30), known(10), known(12))).2, Unaccounted::Some(known(8)), "8 the edges do not account for");
    match facts(&m(known(30), known(10), unread())) {
        (figure, flows, Unaccounted::Some(u)) => {
            assert_eq!(figure, known(30), "the recorded total is kept");
            assert!(flows.measured().is_some() && flows != known(10) || matches!(flows, Value::Partial { .. }), "the flows are partial: {flows:?}");
            assert!(matches!(u, Value::Partial { .. }), "a missing edge leaves the unaccounted figure partial: {u:?}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(facts(&m(known(10), known(10), known(12))).2, Unaccounted::Withheld(reason(FLOWS_EXCEED)), "flows above the total withhold the difference");
}

#[test]
fn parts_that_exceed_their_amount_withhold_the_split_and_keep_the_counts() {
    let mut b = trade();
    b.part("oil", text("Oil"), Some(Paint::Series(0)));
    b.part("steel", text("Steel"), Some(Paint::Series(1)));
    b.node("USA", Side::Centre, Who::named("United States"));
    b.node("HOL", Side::Left, Who::named("Netherlands"));
    b.edge("HOL", "USA", known(10)).part("oil", known(8)).part("steel", known(6));
    let m = b.build().unwrap().into_model();
    let cols = Cols::of(&m);
    let f = compose_edge(&m, &cols, 0);
    assert_eq!(f.split, Some(reason(PARTS_EXCEED)));
    assert_eq!(f.amount.value(), &known(10));
    assert_eq!(f.parts.iter().map(|p| p.amount.value().clone()).collect::<Vec<_>>(), vec![known(8), known(6)]);
    let kit = Kit::new();
    let d = draw(&kit, &m, 640.0, 300.0);
    assert_eq!(shown_as(&d.layout, "HOL>USA", "split"), Some(Shown::Withheld));
    let tip = Flow::tooltip(&m, &d.layout, &ribbon("HOL", "USA"), None).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Oil" && r.value == TipValue::Figure("8".into())), "{:?}", tip.rows);
}

#[test]
fn a_missing_edge_is_drawn_as_missing_never_as_a_zero_width_ribbon() {
    let kit = Kit::new();
    let m = centred(known(26), unread(), known(74));
    let d = draw(&kit, &m, 846.0, 360.0);
    let raj = placed(&d.layout, &ribbon("RAJ", "USA"));
    assert_eq!(shown_as(&d.layout, "RAJ>USA", "amount"), Some(Shown::Missing));
    assert!(raj.marks.iter().all(|m| !matches!(m, Mark::Band { ink, .. } if *ink != grey())), "no coloured band is drawn for an amount that was not recorded");
    assert!(raj.marks.iter().any(|m| matches!(m, Mark::Band { ink, .. } if *ink == grey())), "the missing edge is a neutral band from end to end");
    let at = inside(raj)[0];
    assert_eq!(d.scene.hit(Point::new(at.x, at.y + d.layout.offset())).and_then(|k| d.picture.target(k)), Some(Target::Body(ribbon("RAJ", "USA"))), "the missing edge stays a target where it is hatched");
    assert!(!raj.sem.spoken.contains('\u{2014}') && !raj.sem.spoken.contains(UNREAD), "{}", raj.sem.spoken);
    let tip = Flow::tooltip(&m, &d.layout, &ribbon("RAJ", "USA"), None).unwrap();
    assert_eq!(tip.rows[0].value, TipValue::NotRecorded(UNREAD.into()));
    let none = centred(known(26), Value::Zero, known(74));
    let d = draw(&kit, &none, 846.0, 360.0);
    assert!(d.layout.placed(&ribbon("RAJ", "USA")).is_none(), "a witnessed zero draws nothing and takes no hit");
    assert!(d.layout.placed(&node("RAJ")).is_some(), "but its partner keeps its node");
}

#[test]
fn a_known_ribbon_keeps_its_width_at_both_ends_and_the_scale_is_shared() {
    let kit = Kit::new();
    let m = centred(known(26), known(14), known(74));
    let d = draw(&kit, &m, 846.0, 360.0);
    let at = |k: &str, to: &str| d.layout.plan.links.iter().position(|l| l.from == End::Node(RowKey::from(k)) && l.to == End::Node(RowKey::from(to))).unwrap();
    let cx = kit.cx();
    let geo = {
        let cols = Cols::of(&m);
        let ix = Index::of(&m, &cols);
        let r = crate::plan::read(&d.layout.plan, &m, &cols, &crate::plan::node_reads(&m, &cols, &ix));
        crate::plan::geometry(&d.layout.plan, &r, d.layout.viewport - cx.styles.flow.centre_label_height, &crate::plan::Sizes::of(&cx, true))
    };
    let (hol, eng) = (geo.links[at("HOL", "USA")], geo.links[at("USA", "ENG")]);
    assert!((hol.band / eng.band - 26.0 / 74.0).abs() < 1e-3, "one scale for every amount: {} vs {}", hol.band, eng.band);
    let cap = d.layout.viewport;
    assert!(geo.extent <= cap + 0.5, "the flow fits its body: {} of {}", geo.extent, cap);
}

#[test]
fn a_lone_link_reads_as_one_row_and_each_node_more_takes_more_room_up_to_the_node_cap() {
    let kit = Kit::new();
    let cx = kit.cx();
    let st = &kit.styles.flow;
    let flow = |n: usize| {
        let mut b = FlowBuilder::bipartite(10, "Divisions", Format::Integer);
        b.headers("Senders", "Hosts");
        for i in 0..n {
            b.node(&format!("s{i}"), Side::Left, Who::named(&format!("Sender {i}")));
            b.node(&format!("h{i}"), Side::Right, Who::named(&format!("Host {i}")));
            b.edge(&format!("s{i}"), &format!("h{i}"), known(2));
        }
        b.build().unwrap().into_model()
    };
    let extent = |n: usize| {
        let m = flow(n);
        let d = draw(&kit, &m, 1600.0, 800.0);
        let cols = Cols::of(&m);
        let ix = Index::of(&m, &cols);
        let r = crate::plan::read(&d.layout.plan, &m, &cols, &crate::plan::node_reads(&m, &cols, &ix));
        crate::plan::geometry(&d.layout.plan, &r, d.layout.viewport, &crate::plan::Sizes::of(&cx, false)).extent
    };
    let one = extent(1);
    assert!(one <= st.label_min + 0.5, "one link is one label row tall, not a slab: {one} for a {} row", st.label_min);
    let (two, eight) = (extent(2), extent(8));
    assert!(two > 2.0 * one && eight > 4.0 * two, "each node more takes more room: {one}, {two}, {eight}");
    assert!(eight <= 8.0 * st.node_max_height + 7.0 * st.node_gap + 0.5, "never past the node cap: {eight}");
}

#[test]
fn a_long_node_name_is_whole_in_a_wide_frame_and_cut_after_a_word_in_a_tile() {
    let kit = Kit::new();
    let long = "Federal Republic of the Antilles Trading Partners";
    let mut b = FlowBuilder::bipartite(10, "Units", Format::Integer);
    b.headers("Exporters", "Importers");
    b.node("a", Side::Left, Who::named(long)).held();
    b.node("b", Side::Left, Who::named("Turkey"));
    b.node("c", Side::Right, Who::named("Soviet Union"));
    b.edge("a", "c", known(40));
    b.edge("b", "c", known(8));
    let m = b.build().unwrap().into_model();
    let name_of = |w: f32| {
        let d = draw(&kit, &m, w, 400.0);
        let p = placed(&d.layout, &node("a"));
        p.marks.iter().filter_map(|mk| if let Mark::Text { text, .. } = mk { Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()) } else { None }).find(|t| t.starts_with("Federal")).unwrap_or_default()
    };
    assert_eq!(name_of(1600.0), long, "a wide frame has room for the whole name while the ribbons keep their reading width");
    assert!(name_of(520.0).ends_with('\u{2026}'), "a tile keeps its label cap and cuts the name");
}

#[test]
fn every_missing_state_the_reading_can_report_changes_the_scene_and_a_partial_one_draws_plain() {
    let kit = Kit::new();
    let one = |hol: Value, total: Option<Value>, name: TextValue| {
        let mut b = trade();
        b.node("USA", Side::Centre, Who::named("United States"));
        let n = b.node("HOL", Side::Left, Who::new(name).art(Art::new("flag:1", "HOL")));
        if let Some(t) = total {
            n.total(t);
        }
        b.node("ENG", Side::Right, Who::named("England"));
        b.edge("HOL", "USA", hol);
        b.edge("USA", "ENG", known(40));
        b.build().unwrap().into_model()
    };
    let exact = one(known(26), Some(known(26)), text("Netherlands"));
    let twin = draw(&kit, &exact, 640.0, 240.0);
    let drawing = |l: &FlowLayout, subject: &str| {
        let p = l.links.iter().chain(&l.nodes).find(|p| &*p.subject == subject).unwrap_or_else(|| panic!("{subject} is placed"));
        p.marks.iter().filter(|m| !matches!(m, Mark::Shown { .. })).cloned().collect::<Vec<_>>()
    };
    let partly = TextValue::Partial { text: Text::new("Nether").unwrap(), reason: reason("name cut"), bound: Bound::Partial };
    let cases: Vec<(&str, FlowModel, &str, &str, Shown, bool)> = vec![
        ("partial ribbon", one(partial(26), Some(known(30)), text("Netherlands")), "HOL>USA", "amount", Shown::Exact, false),
        ("at-least ribbon", one(at_least(26), Some(known(30)), text("Netherlands")), "HOL>USA", "amount", Shown::Exact, true),
        ("missing ribbon", one(unread(), Some(known(26)), text("Netherlands")), "HOL>USA", "amount", Shown::Missing, true),
        ("unaccounted", one(known(20), Some(known(26)), text("Netherlands")), "HOL", "unaccounted", Shown::Exact, true),
        ("partial unaccounted", one(partial(20), Some(known(26)), text("Netherlands")), "HOL", "unaccounted", Shown::Exact, true),
        ("withheld unaccounted", one(known(30), Some(known(26)), text("Netherlands")), "HOL", "unaccounted", Shown::Withheld, true),
        ("partial total", one(known(26), Some(partial(26)), text("Netherlands")), "HOL", "figure", Shown::Exact, false),
        ("at-least total", one(known(26), Some(at_least(26)), text("Netherlands")), "HOL", "bar", Shown::Exact, true),
        ("missing total", one(known(26), Some(unread()), text("Netherlands")), "HOL", "bar", Shown::Missing, true),
        ("not applicable total", one(known(26), Some(Value::NotApplicable(reason("no deals"))), text("Netherlands")), "HOL", "figure", Shown::Withheld, true),
        ("partial name", one(known(26), Some(known(26)), partly), "HOL", "name", Shown::Exact, true),
        ("missing name", one(known(26), Some(known(26)), TextValue::NotRecorded(reason("unnamed"))), "HOL", "name", Shown::Missing, true),
    ];
    let ribbon_twin = draw(&kit, &one(known(26), Some(known(30)), text("Netherlands")), 640.0, 240.0);
    for (what, m, subject, fact, shown, differs) in cases {
        let d = draw(&kit, &m, 640.0, 240.0);
        assert_eq!(shown_as(&d.layout, subject, fact), Some(shown), "{what}");
        if differs {
            assert_ne!(drawing(&d.layout, subject), drawing(&twin.layout, subject), "{what}: the reading says {shown:?}, so the row draws differently from its exact twin");
        } else {
            let plain = if what.ends_with("ribbon") { &ribbon_twin } else { &twin };
            assert_eq!(drawing(&d.layout, subject), drawing(&plain.layout, subject), "{what}: a figure read in part draws as its exact twin");
        }
    }
    let split = |steel: Value| {
        let mut b = trade();
        b.part("oil", text("Oil"), Some(Paint::Series(0)));
        b.part("steel", text("Steel"), Some(Paint::Series(1)));
        b.node("USA", Side::Centre, Who::named("United States"));
        b.node("HOL", Side::Left, Who::named("Netherlands"));
        b.edge("HOL", "USA", known(26)).part("oil", known(20)).part("steel", steel);
        b.build().unwrap().into_model()
    };
    let (fits, over, unattributed) = (draw(&kit, &split(known(6)), 640.0, 240.0), draw(&kit, &split(known(16)), 640.0, 240.0), draw(&kit, &split(unread()), 640.0, 240.0));
    assert_eq!(shown_as(&fits.layout, "HOL>USA", "split"), None);
    assert_eq!(shown_as(&over.layout, "HOL>USA", "split"), Some(Shown::Withheld));
    assert_ne!(drawing(&over.layout, "HOL>USA"), drawing(&fits.layout, "HOL>USA"), "a withheld split draws differently from a drawn one");
    assert_eq!(shown_as(&unattributed.layout, "HOL>USA", "rest"), Some(Shown::Exact));
    assert_ne!(drawing(&unattributed.layout, "HOL>USA"), drawing(&fits.layout, "HOL>USA"), "a split with an unattributed rest draws differently from a whole one");
    let (known_fold, unsure_fold) = (draw(&kit, &many(40, None), 846.0, 360.0), draw(&kit, &many(40, Some(3)), 846.0, 360.0));
    assert_eq!(shown_as(&unsure_fold.layout, &End::Others(Side::Left).id(), "membership"), None, "an unknown membership draws no notice");
    assert_eq!(known_fold.layout.fixed.legend.as_ref().and_then(|l| l.2.clone()), unsure_fold.layout.fixed.legend.as_ref().and_then(|l| l.2.clone()));
    struct Missing;
    impl ArtAtlas for Missing {
        fn sprite(&self, _: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
            None
        }
    }
    let cx = kit.cx().with_art(&Missing);
    let layout = Flow::layout(&exact, None, &FlowState::default(), Rect::new(0.0, 0.0, 640.0, 240.0), &cx);
    assert_eq!(crate::layout::drawn(&layout).into_iter().find(|d| &*d.subject == "HOL" && d.fact == "art").map(|d| d.shown), Some(Shown::Missing));
    let tip = Flow::tooltip(&exact, &layout, &node("HOL"), None).unwrap();
    assert!(tip.rows.iter().all(|r| r.label != "Picture"), "{:?}", tip.rows);
    let said = placed(&layout, &node("HOL")).said.printed();
    assert!(!said.is_empty(), "a node records the name and figure it prints whole");
    assert!(tip.lines().iter().all(|r| !said.contains(&r.value.printed().0)), "and its card repeats neither: {said:?} in {:?}", tip.lines());
    assert!(!placed(&layout, &node("HOL")).sem.spoken.contains("picture not available"));
}

#[test]
fn a_partial_ribbon_is_a_plain_band_whatever_its_width() {
    let kit = Kit::new();
    for amount in [partial(1), partial(26)] {
        let m = centred(amount.clone(), known(500), known(600));
        let d = draw(&kit, &m, 846.0, 360.0);
        let p = placed(&d.layout, &ribbon("HOL", "USA"));
        assert!(p.marks.iter().all(|m| !matches!(m, Mark::Band { ink, .. } if *ink == grey())), "{amount:?} carries no neutral band");
        assert!(p.marks.iter().any(|m| matches!(m, Mark::Band { .. })), "{amount:?} is drawn as a plain band");
    }
}

fn many(n: usize, unread_at: Option<usize>) -> FlowModel {
    let mut b = trade();
    b.node("USA", Side::Centre, Who::named("United States"));
    for i in 0..n {
        let k = format!("C{i:04}");
        b.node(&k, Side::Left, Who::named(&format!("Country {i}")).art(Art::new(format!("flag:{}", i % 7), k.as_str())));
        let amount = if Some(i) == unread_at { unread() } else { known(((n - i) * 3 + 1) as i64) };
        b.edge(&k, "USA", amount);
    }
    b.node("ENG", Side::Right, Who::named("England"));
    b.edge("USA", "ENG", known(40));
    b.build().unwrap().into_model()
}

#[test]
fn small_nodes_fold_into_others_which_says_how_many_and_stays_reachable() {
    let kit = Kit::new();
    let m = many(40, None);
    let d = draw(&kit, &m, 846.0, 360.0);
    let others = FlowTarget::Node(End::Others(Side::Left));
    let p = placed(&d.layout, &others);
    let folded = d.layout.plan.entries.iter().find(|e| e.end == End::Others(Side::Left)).unwrap().members.len();
    assert!(folded > 1, "{folded} folded");
    assert!(p.sem.name.starts_with(&format!("{folded} other partners")), "{}", p.sem.name);
    assert!(p.sem.spoken.contains("Country 39"), "the node lists its members: {}", p.sem.spoken);
    let tip = Flow::tooltip(&m, &d.layout, &others, None).unwrap();
    assert_eq!(tip.rows.len(), folded + 1, "the total, then every folded member");
    assert!(tip.rows.iter().any(|r| r.label == "Country 39"));
    let summary = tip.summary(3);
    assert_eq!(summary.len(), 3, "the hover keeps its cap of lines and ends in no count it cannot open");
    let centre = inside(p)[0];
    let at = Point::new(centre.x, centre.y + d.layout.offset());
    match d.scene.hit(at).and_then(|k| d.picture.target(k)) {
        Some(Target::Body(t)) => assert_eq!(t, others),
        other => panic!("Others is not hit: {other:?}"),
    }
    let kept = d.layout.plan.entries.iter().filter(|e| e.side == Side::Left && matches!(e.end, End::Node(_))).count();
    assert_eq!(kept + folded, 40, "every sender is either shown or folded");
    let first: Vec<_> = d.layout.plan.entries.iter().take(3).map(|e| e.end.id()).collect();
    assert_eq!(first, vec!["C0000", "C0001", "C0002"], "the largest first, by the product's rule");
    let cx = kit.cx();
    let body = Rect::new(0.0, 0.0, 846.0, 360.0);
    let mut focused = FlowState::default();
    focused.list.focus = Some(others.clone());
    focused.list.keyboard = true;
    focused.list.focused = true;
    let activate = widget_core::Input::Key { nav: widget_core::Nav::Activate, mods: widget_core::Mods::default(), time_ms: 0 };
    let (opened, intents) = Flow::reduce(&m, &d.layout, &focused, &activate, &cx);
    assert!(intents.is_empty() && opened.others == Some((Side::Left, 1)), "Others opens in place: {:?} {intents:?}", opened.others);
    assert_eq!(Flow::back(Some(&m), &opened).map(|drill| drill.path), Some(vec!["other partners".to_owned()]), "with a way back");
    let inside = draw_with(&kit, &m, None, &opened, body);
    let lefts: Vec<String> = inside.layout.plan.entries.iter().filter(|e| e.side == Side::Left).map(|e| e.end.id()).collect();
    assert_eq!(lefts.first().map(String::as_str), Some(format!("C{kept:04}").as_str()), "the largest folded partner leads, the shown ones gone: {lefts:?}");
    let again = inside.layout.plan.entries.iter().find(|e| e.end == End::Others(Side::Left)).map_or(0, |e| e.members.len());
    assert_eq!(lefts.len() - usize::from(again > 0) + again, folded, "every folded partner is shown or folded again");
    assert_eq!(Flow::leave(&opened).others, None, "Back returns to the largest");
    for w in (200..=440).step_by(20).map(|w| w as f32) {
        let d = draw(&kit, &m, w, 360.0);
        let Some(entry) = d.layout.plan.entries.iter().find(|e| e.end == End::Others(Side::Left)) else { continue };
        let n = entry.members.len();
        let said: Vec<String> = placed(&d.layout, &others).marks.iter().filter_map(|mk| if let Mark::Text { text, .. } = mk { Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()) } else { None }).collect();
        assert!(said.iter().any(|t| *t == format!("{n} other partners") || *t == format!("+{n}")), "at {w} px Others says how many whole, or its count alone: {said:?}");
        assert!(!said.iter().any(|t| t.ends_with('\u{2026}')), "at {w} px Others is never cut after its count: {said:?}");
    }
    let mut topped = many(40, None);
    topped.spec.0.top = Some(10);
    for (w, h) in [(640.0, 220.0), (640.0, 320.0), (846.0, 360.0)] {
        let d = draw(&kit, &topped, w, h);
        let shown = d.layout.plan.entries.iter().filter(|e| e.side == Side::Left && matches!(e.end, End::Node(_))).count();
        assert!(shown <= 10, "Countries Shown caps the named senders: {shown}");
        assert!(d.layout.extent <= d.layout.viewport + 0.5, "at {w}x{h} the nodes fit the height ({} of {}), Others taking the rest", d.layout.extent, d.layout.viewport);
        assert!(d.layout.plan.entries.iter().any(|e| e.end == End::Others(Side::Left)), "and the rest fold into Others");
    }
}

#[test]
fn an_unread_sender_is_never_folded_and_sits_after_others() {
    let kit = Kit::new();
    let m = many(40, Some(3));
    let d = draw(&kit, &m, 846.0, 360.0);
    let lefts: Vec<String> = d.layout.plan.entries.iter().filter(|e| e.side == Side::Left).map(|e| e.end.id()).collect();
    let others = lefts.iter().position(|k| *k == End::Others(Side::Left).id()).unwrap();
    assert_eq!(lefts.last().map(String::as_str), Some("C0003"), "{lefts:?}");
    assert!(others < lefts.len() - 1);
}

#[test]
fn a_held_sender_outside_the_top_is_shown_after_it_and_one_inside_keeps_its_rank() {
    let kit = Kit::new();
    let top_ten_holding = |held: usize| {
        let mut b = trade();
        b.top(10);
        b.node("USA", Side::Centre, Who::named("United States"));
        for i in 0..15 {
            let k = format!("C{i:04}");
            let node = b.node(&k, Side::Left, Who::named(&k));
            if i == held {
                node.held();
            }
            b.edge(&k, "USA", known(100 - i as i64));
        }
        let d = draw(&kit, &b.build().unwrap().into_model(), 846.0, 900.0);
        d.layout.plan.entries.iter().filter(|e| e.side == Side::Left).map(|e| (e.end.id(), e.members.len())).collect::<Vec<_>>()
    };
    let top: Vec<(String, usize)> = (0..10).map(|i| (format!("C{i:04}"), 1)).collect();
    let others = End::Others(Side::Left).id();
    assert_eq!(top_ten_holding(13), [top.clone(), vec![("C0013".to_owned(), 1), (others.clone(), 4)]].concat(), "the 14th is added after the top ten and leaves Others");
    assert_eq!(top_ten_holding(11), [top.clone(), vec![("C0011".to_owned(), 1), (others.clone(), 4)]].concat(), "holding another moves the added sender");
    assert_eq!(top_ten_holding(2), [top, vec![(others, 5)]].concat(), "a held sender in the top keeps its rank");
}

#[test]
fn an_unread_or_at_least_contender_leaves_the_fold_unknown_and_says_nothing_about_it() {
    let kit = Kit::new();
    let d = draw(&kit, &many(40, None), 846.0, 360.0);
    assert!(d.layout.plan.unsure.is_empty(), "a fold over exact figures is known");
    let unread_one = many(40, Some(3));
    let d = draw(&kit, &unread_one, 846.0, 360.0);
    assert_eq!(d.layout.plan.unsure, vec![(Side::Left, reason(UNREAD))]);
    let others = FlowTarget::Node(End::Others(Side::Left));
    assert!(!placed(&d.layout, &others).sem.spoken.contains("not known"), "{}", placed(&d.layout, &others).sem.spoken);
    assert!(d.layout.fixed.legend.as_ref().is_none_or(|l| l.2.is_none()), "no legend note");
    let mut b = trade();
    b.node("USA", Side::Centre, Who::named("United States"));
    for i in 0..40 {
        let k = format!("C{i:04}");
        b.node(&k, Side::Left, Who::named(&k));
        b.edge(&k, "USA", if i == 39 { at_least(1) } else { known(100 - i) });
    }
    let bounded = b.build().unwrap().into_model();
    let d = draw(&kit, &bounded, 846.0, 360.0);
    assert_eq!(d.layout.plan.unsure, vec![(Side::Left, reason("3 days unread"))], "an at-least figure below the cut could belong above it");
}

#[test]
fn ties_keep_their_order_between_hours() {
    let mut b = trade();
    b.node("USA", Side::Centre, Who::named("United States"));
    for k in ["B", "A", "C"] {
        b.node(k, Side::Left, Who::named(k));
        b.edge(k, "USA", known(5));
    }
    let m = b.build().unwrap().into_model();
    let kit = Kit::new();
    let order = |m: &FlowModel| draw(&kit, m, 846.0, 360.0).layout.plan.entries.iter().filter(|e| e.side == Side::Left).map(|e| e.end.id()).collect::<Vec<_>>();
    assert_eq!(order(&m), vec!["A", "B", "C"]);
    let mut moved = m;
    moved.nodes.sort_by(|a, b| b.key.as_str().cmp(a.key.as_str()));
    assert_eq!(order(&moved), vec!["A", "B", "C"], "the row order of the data does not reorder the nodes");
}

#[test]
fn fifteen_hundred_senders_fold_to_the_visible_slots() {
    let kit = Kit::new();
    let m = many(1500, None);
    let d = draw(&kit, &m, 846.0, 400.0);
    assert!(d.layout.plan.entries.len() < 40, "{} entries", d.layout.plan.entries.len());
    assert!(d.layout.nodes.len() + d.layout.links.len() < 80);
}

#[test]
fn a_group_is_a_bipartite_flow_with_a_country_on_both_sides() {
    let kit = Kit::new();
    let m = group();
    let d = draw(&kit, &m, 846.0, 360.0);
    let back = placed(&d.layout, &ribbon("s:SPD", "r:ITA"));
    let (x, _, _) = band(back);
    assert!(x.0 < x.1, "a link back to a sender runs left to right");
    assert!(back.sem.name.contains(" licenses to "), "{}", back.sem.name);
    assert!(d.layout.placed(&node("s:SPD")).is_some() && d.layout.placed(&node("r:SPD")).is_some());
}

#[test]
fn hover_on_a_ribbon_or_a_node_lifts_it_with_its_partners_and_the_rest_recede() {
    let kit = Kit::new();
    let m = centred(known(26), known(14), known(74));
    let drawn = |state: &FlowState| draw_with(&kit, &m, None, state, Rect::new(0.0, 0.0, 846.0, 360.0));
    let alpha = |d: &Drawn, t: &FlowTarget| placed(&d.layout, t).marks.iter().find_map(|mk| if let Mark::Band { ink, .. } = mk { Some(ink.a()) } else { None }).unwrap();
    let opacity = |d: &Drawn, t: &FlowTarget| d.scene.transform(crate::slide_key(placed(&d.layout, t).group)).unwrap().opacity;
    let dim = kit.styles.breakdown.dim_opacity;
    let all = [ribbon("HOL", "USA"), ribbon("RAJ", "USA"), ribbon("USA", "ENG"), node("HOL"), node("RAJ"), node("USA"), node("ENG")];
    let calm = drawn(&FlowState::default());
    assert!(all.iter().all(|t| opacity(&calm, t) == 1.0), "nothing recedes without a hover");
    let rest = alpha(&calm, &ribbon("HOL", "USA"));

    let mut hovered = FlowState::default();
    hovered.list.hover = Some(ribbon("HOL", "USA"));
    let d = drawn(&hovered);
    assert!(alpha(&d, &ribbon("HOL", "USA")) > rest, "the hovered ribbon lifts");
    for t in [ribbon("HOL", "USA"), node("HOL"), node("USA")] {
        assert_eq!(opacity(&d, &t), 1.0, "the pair and its two countries stay at full strength: {t:?}");
    }
    for t in [ribbon("RAJ", "USA"), ribbon("USA", "ENG"), node("RAJ"), node("ENG")] {
        assert_eq!(opacity(&d, &t), dim, "every other ribbon and country recedes, still drawn: {t:?}");
    }

    hovered.list.hover = Some(node("USA"));
    let d = drawn(&hovered);
    assert!(all.iter().all(|t| opacity(&d, t) == 1.0), "the centre country keeps every one of its flows and partners");
    hovered.list.hover = Some(node("HOL"));
    let d = drawn(&hovered);
    assert!(alpha(&d, &ribbon("HOL", "USA")) > rest, "a hovered country lifts its ribbons");
    for t in [ribbon("HOL", "USA"), node("HOL"), node("USA")] {
        assert_eq!(opacity(&d, &t), 1.0, "its ribbons and the countries at their other ends stay: {t:?}");
    }
    for t in [ribbon("RAJ", "USA"), ribbon("USA", "ENG"), node("RAJ"), node("ENG")] {
        assert_eq!(opacity(&d, &t), dim, "the rest recede: {t:?}");
    }
}

#[test]
fn ribbon_ends_glide_between_readings_and_a_vanishing_ribbon_narrows_to_nothing() {
    let kit = Kit::new();
    let now = centred(known(26), known(14), known(74));
    let next = centred(known(40), Value::Zero, known(74));
    let d = draw_with(&kit, &now, Some(&next), &FlowState::default(), Rect::new(0.0, 0.0, 846.0, 360.0));
    let moving = |t: &FlowTarget| placed(&d.layout, t).marks.iter().any(|m| matches!(m, Mark::Band { edges, .. } if edges.from != edges.to));
    assert!(moving(&ribbon("HOL", "USA")));
    let raj = placed(&d.layout, &ribbon("RAJ", "USA"));
    assert!(raj.marks.iter().all(|m| match m {
        Mark::Band { edges, .. } => (edges.to.a1 - edges.to.a0).abs() < 1e-3 && (edges.to.b1 - edges.to.b0).abs() < 1e-3,
        _ => true,
    }), "a ribbon gone at the next reading narrows to nothing");
    let bound = centred(partial(20), known(14), known(74));
    let bound_next = centred(partial(30), known(14), known(74));
    let d = draw_with(&kit, &bound, Some(&bound_next), &FlowState::default(), Rect::new(0.0, 0.0, 846.0, 360.0));
    assert!(placed(&d.layout, &ribbon("HOL", "USA")).marks.iter().any(|m| matches!(m, Mark::Band { edges, .. } if edges.from != edges.to)), "a partial ribbon is a plain ribbon, so it glides as an exact one does");
    let unread_next = centred(unread(), known(14), known(74));
    let d = draw_with(&kit, &now, Some(&unread_next), &FlowState::default(), Rect::new(0.0, 0.0, 846.0, 360.0));
    assert!(placed(&d.layout, &ribbon("HOL", "USA")).marks.iter().all(|m| !matches!(m, Mark::Band { edges, .. } if edges.from != edges.to)), "a ribbon whose next reading is unread changes at the reading");
}

#[test]
fn keyboard_walks_nodes_then_drawn_ribbons_and_leaves_the_country_alone() {
    let kit = Kit::new();
    let mut b = trade();
    b.node("USA", Side::Centre, Who::named("United States"));
    b.node("HOL", Side::Left, Who::named("Netherlands")).country(text("HOL"));
    b.edge("HOL", "USA", known(5));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 240.0);
    let stops: Vec<String> = d.layout.stops.iter().map(|s| s.target.id().to_string()).collect();
    assert_eq!(stops, vec!["HOL", "USA", "HOL>USA"]);
    let cx = kit.cx();
    let state = FlowState::default();
    let (s1, _) = Flow::reduce(&m, &d.layout, &state, &widget_core::Input::Key { nav: widget_core::Nav::Down, mods: widget_core::Mods::default(), time_ms: 0 }, &cx);
    let (_, intents) = Flow::reduce(&m, &d.layout, &s1, &widget_core::Input::Key { nav: widget_core::Nav::Activate, mods: widget_core::Mods::default(), time_ms: 0 }, &cx);
    assert!(intents.is_empty(), "{intents:?}");
}

#[test]
fn nothing_to_show_says_so() {
    let kit = Kit::new();
    let mut b = trade();
    b.none("No trade at this date.");
    let mut c = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    c.none("No trade at this date.");
    let m = c.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 240.0);
    assert_eq!(Flow::natural(&m, &d.layout, &FlowState::default()), None, "a body that says nothing reports no natural size, so its sentence keeps the interface's size");
    assert_eq!(shown_as(&d.layout, "flow", "flows"), Some(Shown::Exact));
    let nodes = d.scene.semantics();
    assert!(nodes.iter().any(|n| n.role == scene_marks::Role::Status && n.name == "No trade at this date."), "the shared empty rule says the sentence: {nodes:?}");
    assert!(d.patch.bytes() > 0);
    let _ = b;
}

#[test]
fn an_unchanged_step_patches_nothing_and_one_changed_value_patches_little() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel((846.0, 360.0));
    p.set_model(v(group()), None);
    p.rebuild(&cx, Fades::NONE);
    let _ = p.patch();
    p.set_model(v(group()), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.patch().bytes(), 0, "an unchanged step patches nothing");
    assert_eq!(p.scene().last_reconcile().records_built, 0);
    let mut changed = group();
    let at = changed.nodes.column(col::NAME).unwrap();
    changed.nodes.set(0, at, Cell::Text(text("Italia")));
    p.set_model(v(changed), None);
    p.rebuild(&cx, Fades::NONE);
    let bytes = p.patch().bytes();
    assert!(p.scene().last_reconcile().groups_kept >= 5, "the other nodes and ribbons keep their groups");
    assert!(bytes <= 2048, "one changed name patched {bytes} bytes");
}

fn panel(size: (f32, f32)) -> Panel<Flow> {
    widget_frame::install();
    let mut p = Panel::new(frame(), subject(), size);
    p.set_body(Body::Picture);
    p
}

fn frame() -> FrameContent {
    FrameContent { title: "Trade flows".into(), ..FrameContent::default() }
}

fn subject() -> widget_core::body::Subject {
    widget_core::body::Subject { subject: "trade".into(), things: "partners".into(), loading_label: None, pinned: false }
}

#[derive(Clone, Debug)]
struct Gen {
    centred: bool,
    parts: Vec<u8>,
    left: Vec<(u16, Option<Value>)>,
    right: Vec<(u16, Option<Value>)>,
    links: Vec<(usize, usize, Value)>,
    names: Vec<String>,
}

fn arb_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        6 => (0i64..500).prop_map(known),
        1 => Just(Value::Zero),
        1 => (1i64..200).prop_map(partial),
        1 => (0i64..200).prop_map(at_least),
        1 => Just(unread()),
    ]
}

fn arb_total() -> impl Strategy<Value = Option<Value>> {
    prop_oneof![3 => Just(None), 2 => arb_value().prop_map(Some)]
}

fn arb_gen() -> impl Strategy<Value = Gen> {
    (any::<bool>(), prop::collection::vec(0u8..4, 0..3), prop::collection::vec(arb_total(), 1..9), prop::collection::vec(arb_total(), 1..7), prop::collection::vec((any::<usize>(), any::<usize>(), arb_value()), 0..16)).prop_map(
        |(centred, mut parts, left, right, links)| {
            parts.sort_unstable();
            parts.dedup();
            let names = (0..32).map(|i| format!("Country {i}")).collect();
            Gen { centred, parts, left: left.into_iter().enumerate().map(|(i, t)| (i as u16, t)).collect(), right: right.into_iter().enumerate().map(|(i, t)| (i as u16 + 100, t)).collect(), links, names }
        },
    )
}

fn model_of(g: &Gen) -> FlowModel {
    let mut b = if g.centred { FlowBuilder::centred(1, "Amount", Format::Integer) } else { FlowBuilder::bipartite(1, "Amount", Format::Integer) };
    b.headers("From", "To");
    for p in &g.parts {
        b.part(&format!("p{p}"), text(&format!("Part {p}")), Some(Paint::Series(*p)));
    }
    if g.centred {
        b.node("centre", Side::Centre, Who::named("Centre"));
    }
    for (side, list) in [(Side::Left, &g.left), (Side::Right, &g.right)] {
        for (id, total) in list {
            let n = b.node(&format!("n{id}"), side, Who::named(&g.names[usize::from(*id) % g.names.len()]).paint(Paint::Series((*id % 20) as u8)));
            if let Some(t) = total {
                n.total(t.clone());
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    for (a, z, value) in &g.links {
        let (from, to) = if g.centred {
            if a % 2 == 0 { (format!("n{}", g.left[a / 2 % g.left.len()].0), "centre".to_owned()) } else { ("centre".to_owned(), format!("n{}", g.right[z % g.right.len()].0)) }
        } else {
            (format!("n{}", g.left[a % g.left.len()].0), format!("n{}", g.right[z % g.right.len()].0))
        };
        if !seen.insert((from.clone(), to.clone())) {
            continue;
        }
        let e = b.edge(&from, &to, value.clone());
        if let Some(x) = value.measured().filter(|_| g.parts.len() > 1) {
            let first = Fixed::integer(x.approx_f64().floor() as i128 / 2);
            let mut e = e.part(&format!("p{}", g.parts[0]), Value::known(first));
            for p in &g.parts[1..] {
                e = e.part(&format!("p{p}"), Value::Zero);
            }
            let _ = e;
        }
    }
    b.build().unwrap().into_model()
}

#[derive(Clone, Debug)]
enum Change {
    Amount(usize, Value),
    Total(usize, Option<Value>),
    Name(usize, String),
    Link(usize, usize, Value),
    Unlink(usize),
    AddNode,
    DropNode,
    Mirror,
    AddPart,
    DropPart,
    Form,
    Theme,
    Resize(f32, f32),
    Nothing,
}

fn arb_changes() -> impl Strategy<Value = Vec<(Change, Vec<u8>)>> {
    let change = prop_oneof![
        6 => (any::<usize>(), arb_value()).prop_map(|(i, v)| Change::Amount(i, v)),
        2 => (any::<usize>(), arb_total()).prop_map(|(i, v)| Change::Total(i, v)),
        1 => (any::<usize>(), "[A-Za-z ]{1,16}").prop_map(|(i, n)| Change::Name(i, n)),
        1 => (any::<usize>(), any::<usize>(), arb_value()).prop_map(|(a, z, v)| Change::Link(a, z, v)),
        1 => any::<usize>().prop_map(Change::Unlink),
        1 => Just(Change::AddNode),
        1 => Just(Change::DropNode),
        1 => Just(Change::Mirror),
        1 => Just(Change::AddPart),
        1 => Just(Change::DropPart),
        1 => Just(Change::Form),
        1 => Just(Change::Theme),
        1 => (300.0f32..1000.0, 160.0f32..600.0).prop_map(|(w, h)| Change::Resize(w, h)),
        1 => Just(Change::Nothing),
    ];
    prop::collection::vec((change, prop::collection::vec(0u8..7, 0..3)), 1..8)
}

fn steps_of(g: Gen, changes: &[(Change, Vec<u8>)], with_next: bool, size: (f32, f32)) -> Vec<Step<FlowModel>> {
    let mut plan = vec![(g, 0u64, size, true, Vec::new())];
    for (k, (change, pokes)) in changes.iter().enumerate() {
        let (mut g, mut revision, mut size, _, _) = plan.last().cloned().expect("a step");
        let mut gives = true;
        let n = g.links.len();
        match change.clone() {
            Change::Amount(i, v) if n > 0 => g.links[i % n].2 = v,
            Change::Total(i, t) => {
                let l = g.left.len();
                g.left[i % l].1 = t;
            }
            Change::Name(i, s) => {
                let l = g.names.len();
                g.names[i % l] = s;
            }
            Change::Link(a, z, v) => g.links.push((a, z, v)),
            Change::Unlink(i) if n > 0 => {
                g.links.remove(i % n);
            }
            Change::AddNode => g.left.push((50 + k as u16, Some(known(7)))),
            Change::DropNode if g.left.len() > 1 => {
                g.left.pop();
            }
            Change::Mirror => g.parts.reverse(),
            Change::AddPart => {
                let p = g.parts.iter().max().map_or(0, |m| m + 1);
                g.parts.push(p);
            }
            Change::DropPart => {
                g.parts.pop();
            }
            Change::Form => g.centred = !g.centred,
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
    let navs = [widget_core::Nav::Down, widget_core::Nav::Up, widget_core::Nav::End, widget_core::Nav::Home, widget_core::Nav::PageDown, widget_core::Nav::Escape];
    (0..plan.len())
        .map(|k| {
            let (g, revision, size, gives, pokes) = &plan[k];
            let next = if with_next { plan.get(k + 1).map(|p| model_of(&p.0)) } else { None };
            let pokes = pokes
                .iter()
                .map(|p| match p {
                    0..=2 => Poke::Key(navs[usize::from(*p) * 2 % navs.len()]),
                    3 => Poke::Move(Point::new(size.0 * 0.5, size.1 * 0.5)),
                    4 => Poke::Leave,
                    5 => Poke::Wheel(Point::new(0.0, 60.0)),
                    _ => Poke::Move(Point::new(size.0 * 0.2, size.1 * 0.4)),
                })
                .collect();
            Step { model: gives.then(|| (v(model_of(g)), next.map(v))), revision: *revision, size: *size, pokes }
        })
        .collect()
}

fn summary(l: &FlowLayout) -> String {
    l.links.iter().chain(&l.nodes).map(|p| format!("{} {:?} {:?} {:?} {:?}", p.subject, p.marks, p.area, p.ring, p.sem)).collect::<Vec<_>>().join("\n")
}

fn no_targets(_: &FlowLayout) -> Vec<Rect> {
    Vec::new()
}

fn flow_kit<'a>(kit: &'a Kit, view: &'a dyn Fn(&FlowLayout) -> String, refused: &'a [Refused<FlowModel>], seed: u64) -> KeptKit<'a, Flow> {
    KeptKit { cx: kit.cx(), frame: frame(), subject: subject(), fractions: &[0.0, 0.5, 1.0], layout: view, targets: &no_targets, acted: &widget_core::testing::acts_through_intents, refused, seed }
}

fn shared_refused() -> &'static [Refused<FlowModel>] {
    static REFUSED: std::sync::OnceLock<Vec<Refused<FlowModel>>> = std::sync::OnceLock::new();
    REFUSED.get_or_init(refused)
}

fn cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(default)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(cases(48)))]

    #[test]
    fn kept_flows_draw_the_same_scene_as_a_full_rebuild(g in arb_gen(), changes in arb_changes(), with_next in any::<bool>(), w in 300.0f32..1000.0, h in 160.0f32..600.0, seed in any::<u64>()) {
        let kit = Kit::shared();
        let check = flow_kit(kit, &summary, shared_refused(), seed);
        let steps = steps_of(g, &changes, with_next, (w, h));
        let result = kept_matches_full(&check, &steps);
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }

    #[test]
    fn any_flow_at_any_size_lays_out_and_draws_the_same_bytes(g in arb_gen(), w in 1.0f32..1600.0, h in 1.0f32..1200.0) {
        let kit = Kit::shared();
        let m = model_of(&g);
        let state = FlowState::default();
        let body = Rect::new(0.0, 0.0, w, h);
        let a = draw_with(kit, &m, None, &state, body);
        let b = draw_with(kit, &m, None, &state, body);
        prop_assert_eq!(&a.patch, &b.patch);
    }

    #[test]
    fn a_missing_value_is_never_drawn_as_a_figure(g in arb_gen()) {
        let kit = Kit::shared();
        let m = model_of(&g);
        let d = draw(kit, &m, 900.0, 2400.0);
        let cols = Cols::of(&m);
        let ix = Index::of(&m, &cols);
        for p in &d.layout.nodes {
            let FlowTarget::Node(End::Node(k)) = &p.target else { continue };
            let f = compose_node(&m, &cols, &ix, m.nodes.position(k).unwrap());
            if f.figure().value().measured().is_none() && f.outward.is_none() {
                prop_assert!(!p.sem.printed.chars().any(|c| c.is_ascii_digit()), "{} printed {}", p.subject, p.sem.printed);
                prop_assert!(matches!(shown_as(&d.layout, &p.subject, "figure"), Some(Shown::Missing | Shown::Withheld)));
            }
        }
        for (l, link) in d.layout.plan.links.iter().enumerate() {
            let t = FlowTarget::Ribbon(link.from.clone(), link.to.clone());
            if let Some(p) = d.layout.placed(&t) {
                let value = crate::plan::read(&d.layout.plan, &m, &cols, &crate::plan::node_reads(&m, &cols, &ix)).links[l].clone();
                if value.measured().is_none() {
                    let (coloured, neutral) = band_widths(p);
                    prop_assert!(coloured.is_empty(), "{} drew a coloured band for {:?}", p.subject, value);
                    let thickness = kit.styles.flow.missing_ribbon_height;
                    prop_assert!(neutral.iter().all(|e| (e.a1 - e.a0 - thickness).abs() < 1e-3 && (e.b1 - e.b0 - thickness).abs() < 1e-3), "{} sized its neutral band by a value: {:?}", p.subject, neutral);
                    prop_assert_eq!(shown_as(&d.layout, &p.subject, "amount"), Some(Shown::Missing));
                }
            }
        }
    }

    #[test]
    fn every_node_says_exactly_the_figure_that_is_drawn(g in arb_gen()) {
        let kit = Kit::new();
        let m = model_of(&g);
        let d = draw(&kit, &m, 900.0, 2400.0);
        let nodes = d.scene.semantics();
        for p in d.layout.links.iter().chain(&d.layout.nodes) {
            prop_assert!(nodes.iter().any(|n| n.role == Role::ListItem && n.name == p.sem.name && n.value.as_ref().is_some_and(|v| v.printed == p.sem.printed && v.spoken == p.sem.spoken)), "{} has no node", p.subject);
            let drawn_text: Vec<&str> = p.marks.iter().filter_map(|mk| if let Mark::Text { .. } = mk { Some("") } else { None }).collect();
            let _ = drawn_text;
            if let FlowTarget::Node(End::Node(k)) = &p.target {
                let cols = Cols::of(&m);
                let ix = Index::of(&m, &cols);
                let f = compose_node(&m, &cols, &ix, m.nodes.position(k).unwrap());
                if f.outward.is_none() {
                    prop_assert_eq!(&p.sem.printed, &crate::layout::figure_text(f.figure().text()));
                    if let Some(r) = f.figure().value().reason() {
                        prop_assert!(!p.sem.spoken.contains(r.as_str()), "a reason is never spoken: {}", p.sem.spoken);
                    }
                }
            }
        }
        prop_assert_eq!(nodes.iter().filter(|n| n.role == Role::ListItem).count(), d.layout.links.len() + d.layout.nodes.len());
    }

    #[test]
    fn hit_testing_finds_the_node_or_ribbon_under_the_point(g in arb_gen()) {
        let kit = Kit::new();
        let mut g = g;
        g.centred = true;
        let m = model_of(&g);
        let d = draw(&kit, &m, 900.0, 2400.0);
        for p in d.layout.links.iter().chain(&d.layout.nodes) {
            for c in inside(p) {
                let got = d.scene.hit(Point::new(c.x, c.y + d.layout.offset())).and_then(|k| d.picture.target(k));
                prop_assert_eq!(got, Some(Target::Body(p.target.clone())), "{} at {:?}", p.subject, c);
            }
        }
    }

    #[test]
    fn any_delta_round_trips_through_bytes_and_reaches_the_next_model(a in arb_gen(), b in arb_gen()) {
        let (a, b) = (model_of(&a), model_of(&b));
        let d = a.diff(&b);
        let back = crate::FlowDelta::from_bytes(&d.to_bytes()).unwrap();
        prop_assert_eq!(&back, &d);
        let mut held = v(a);
        held.apply(&back).unwrap();
        prop_assert_eq!(&*held, &b);
        prop_assert_eq!(Valid::<FlowModel>::read(&b.to_bytes()).unwrap().into_model(), b);
    }
}

#[test]
fn independent_facts_hold_on_the_kept_and_the_rebuilt_panel() {
    let kit = Kit::new();
    let refused = refused();
    let check = flow_kit(&kit, &summary, &refused, 0);
    let size = (846.0, 360.0);
    let step = |m: FlowModel, next: Option<FlowModel>, pokes: Vec<Poke>| Step { model: Some((v(m), next.map(v))), revision: 0, size, pokes };
    let shown_in = |p: &Panel<Flow>, s: &str, f: &str| p.drawn().into_iter().find(|d| &*d.subject == s && d.fact == f).map(|d| d.shown);
    let missing = move |p: &Panel<Flow>| match shown_in(p, "RAJ>USA", "amount") {
        Some(Shown::Missing) => Ok(()),
        other => Err(format!("{other:?}")),
    };
    let unaccounted = move |p: &Panel<Flow>| match shown_in(p, "HOL", "unaccounted") {
        Some(Shown::Exact) => Ok(()),
        other => Err(format!("{other:?}")),
    };
    let folded = |p: &Panel<Flow>| {
        let l = p.layout().ok_or("no layout")?;
        let o = l.placed(&FlowTarget::Node(End::Others(Side::Left))).ok_or("no Others")?;
        if o.sem.name.contains("other partners") && o.sem.spoken.contains("Country 39") { Ok(()) } else { Err(o.sem.spoken.clone()) }
    };
    let with_total = {
        let mut b = trade();
        b.node("USA", Side::Centre, Who::named("United States"));
        b.node("HOL", Side::Left, Who::named("Netherlands")).total(known(30));
        b.edge("HOL", "USA", known(26));
        b.build().unwrap().into_model()
    };
    let facts = [
        Expected { name: "an unread edge arriving as the next reading is drawn as missing", steps: vec![step(centred(known(26), known(14), known(74)), Some(centred(known(26), unread(), known(74))), Vec::new()), step(centred(known(26), unread(), known(74)), None, Vec::new())], holds: &missing },
        Expected { name: "a total above its flows is unaccounted", steps: vec![step(with_total, None, Vec::new())], holds: &unaccounted },
        Expected { name: "forty senders fold into Others, which lists them", steps: vec![step(many(40, None), None, Vec::new())], holds: &folded },
    ];
    assert_eq!(expected_facts_hold(&check, &facts), Ok(()));
}

fn band_widths(p: &crate::Placed) -> (Vec<scene_marks::BandEdges>, Vec<scene_marks::BandEdges>) {
    let solid = p.marks.iter().filter_map(|m| if let Mark::Band { edges, ink, .. } = m { (*ink != grey() && edges.from.a1 > edges.from.a0).then_some(edges.from) } else { None }).collect();
    let hatched = p.marks.iter().filter_map(|m| if let Mark::Band { edges, ink, .. } = m { (*ink == grey()).then_some(edges.from) } else { None }).collect();
    (solid, hatched)
}

#[test]
fn split_preserves_unattributed_amount() {
    let mut b = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    b.part("oil", text("Oil"), Some(Paint::Series(0)));
    b.part("steel", text("Steel"), Some(Paint::Series(1)));
    b.part("rubber", text("Rubber"), Some(Paint::Series(2)));
    b.node("A", Side::Left, Who::named("A"));
    b.node("B", Side::Right, Who::named("B"));
    b.edge("A", "B", known(100)).part("oil", known(20)).part("steel", unread()).part("rubber", Value::Zero);
    let m = b.build().unwrap().into_model();
    let kit = Kit::new();
    let d = draw(&kit, &m, 640.0, 300.0);
    let p = placed(&d.layout, &ribbon("A", "B"));
    let (solid, hatched) = band_widths(p);
    assert_eq!(solid.len(), 1, "only oil is attributed: {solid:?}");
    let oil = solid[0];
    assert!((oil.a0 - oil.b0).abs() < 1e-3, "a sole ribbon runs straight: {oil:?}");
    let width = p.sem.rect.height();
    let whole = scene_marks::BandEdges { a0: oil.a0, a1: oil.a0 + width, b0: oil.b0, b1: oil.b0 + width };
    assert!(((oil.a1 - oil.a0) - width / 5.0).abs() < 1e-3, "oil takes a fifth of the ribbon: {} of {width}", oil.a1 - oil.a0);
    assert_eq!(hatched.len(), 1, "the rest is drawn as not attributed: {hatched:?}");
    let rest = hatched[0];
    assert!((rest.a0 - oil.a1).abs() < 1e-3 && (rest.a1 - whole.a1).abs() < 1e-3, "the hatch fills the rest of the ribbon: {rest:?} after {oil:?} in {whole:?}");
    assert_eq!(shown_as(&d.layout, "A>B", "rest"), Some(Shown::Exact));
    let tip = Flow::tooltip(&m, &d.layout, &ribbon("A", "B"), None).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Oil" && r.value == TipValue::Figure("20".into())), "{:?}", tip.rows);
    assert!(tip.rows.iter().any(|r| r.label == "Steel"), "a part not recorded is still listed: {:?}", tip.rows);
    assert!(!tip.rows.iter().any(|r| r.label == "Rubber"), "a part this pair does not carry is left out of the card: {:?}", tip.rows);
    assert!(!p.sem.spoken.contains("Rubber"), "and out of its speech: {}", p.sem.spoken);
    assert!(d.layout.fixed.legend.as_ref().is_some_and(|l| l.1.iter().any(|e| &*e.label == "Not Accounted For")), "the neutral rest is keyed with a kept word");
}

#[test]
fn real_key_cannot_hide_others() {
    let mut b = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    b.top(1);
    b.node("others:left", Side::Left, Who::named("Real"));
    b.node("A", Side::Left, Who::named("Alpha"));
    b.node("B", Side::Left, Who::named("Beta"));
    b.node("R", Side::Right, Who::named("Receiver"));
    b.edge("others:left", "R", known(100));
    b.edge("A", "R", known(10));
    b.edge("B", "R", known(1));
    let m = b.build().unwrap().into_model();
    let kit = Kit::new();
    let cx = kit.cx();
    let layout = Flow::layout(&m, None, &FlowState::default(), Rect::new(0.0, 0.0, 640.0, 300.0), &cx);
    let mut out = Out::new();
    Flow::marks(&m, &layout, &FlowState::default(), &cx, &mut out);
    let (build, _) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    assert!(scene.faults().is_empty(), "a model key collides with a generated one: {}", scene.faults());
    let others = placed(&layout, &FlowTarget::Node(End::Others(Side::Left)));
    let real = placed(&layout, &node("others:left"));
    assert_ne!(others.subject, real.subject);
    let names: Vec<String> = scene.semantics().into_iter().filter(|n| n.role == Role::ListItem).map(|n| n.name).collect();
    assert!(names.contains(&others.sem.name) && names.contains(&real.sem.name), "both the real node and Others are drawn: {names:?}");
    assert!(others.sem.printed.contains("11"), "the folded aggregate is shown: {}", others.sem.printed);
    let mut b = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    b.node("A>B", Side::Left, Who::named("One"));
    b.node("A", Side::Left, Who::named("Two"));
    b.node("C", Side::Right, Who::named("Three"));
    b.node("B>C", Side::Right, Who::named("Four"));
    b.edge("A>B", "C", known(5));
    b.edge("A", "B>C", known(7));
    let m = b.build().expect("two edges between different nodes are two edges").into_model();
    let d = draw(&kit, &m, 640.0, 300.0);
    let (one, two) = (placed(&d.layout, &ribbon("A>B", "C")), placed(&d.layout, &ribbon("A", "B>C")));
    assert_ne!(one.subject, two.subject);
    assert_ne!(one.group, two.group);
}

#[test]
fn a_top_gives_no_place_to_a_node_known_to_be_nothing_and_holds_an_unread_one_apart() {
    let gaps = || Value::partial(Fixed::ZERO, reason("Hours missed"), Bound::AtLeast);
    let unread = || Value::NotRecorded(reason("Deal not read"));
    let flow = |c_second: Value| {
        let mut b = FlowBuilder::bipartite(1, "Amount", Format::Integer);
        b.top(10);
        for (key, name) in [("A", "Alpha"), ("B", "Beta"), ("C", "Gamma"), ("D", "Delta")] {
            b.node(key, Side::Left, Who::named(name));
        }
        b.node("R", Side::Right, Who::named("Receiver"));
        b.node("S", Side::Right, Who::named("Sender"));
        b.edge("A", "R", known(10));
        b.edge("B", "R", Value::Zero);
        b.edge("C", "R", Value::Zero);
        b.edge("C", "S", c_second);
        b.edge("D", "R", gaps());
        b.build().unwrap().into_model()
    };
    let kit = Kit::new();
    let left = |m: &FlowModel| {
        let d = draw(&kit, m, 640.0, 400.0);
        d.layout.plan.entries.iter().filter(|e| e.side == Side::Left).map(|e| match &e.end {
            End::Node(k) => k.as_str().to_owned(),
            End::Others(_) => format!("others{:?}", e.members.iter().map(RowKey::as_str).collect::<Vec<_>>()),
        }).collect::<Vec<_>>()
    };
    assert_eq!(left(&flow(Value::Zero)), ["A", "others[\"B\", \"C\", \"D\"]"], "a zero and a lower bound of zero hold no place in a top; they fold into Others");
    assert_eq!(left(&flow(unread())), ["A", "B", "D", "C"], "an unread deal beside nothing read is no zero: the node is held apart as unread, and an unread contender lifts the top as before");
}

#[test]
fn partial_contender_makes_membership_unknown() {
    let mut b = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    b.top(1);
    b.node("A", Side::Left, Who::named("Alpha"));
    b.node("B", Side::Left, Who::named("Beta"));
    b.node("R", Side::Right, Who::named("Receiver"));
    b.edge("A", "R", known(10));
    b.edge("B", "R", partial(9));
    let m = b.build().unwrap().into_model();
    let kit = Kit::new();
    let d = draw(&kit, &m, 640.0, 300.0);
    assert!(d.layout.plan.entries.iter().any(|e| e.end == End::Others(Side::Left) && e.members == vec![RowKey::from("B")]), "B is folded: {:?}", d.layout.plan.entries);
    assert_eq!(d.layout.plan.unsure, vec![(Side::Left, reason("2 deals unread"))], "a partial figure folded below the cut could belong above it");
    assert_eq!(shown_as(&d.layout, &End::Others(Side::Left).id(), "membership"), None);
    assert!(d.layout.fixed.legend.as_ref().is_none_or(|l| l.2.is_none()), "no legend note");
}

#[test]
fn lower_bound_cannot_prove_excess() {
    let mut b = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    b.node("A", Side::Left, Who::named("Alpha")).total(at_least(10));
    b.node("R", Side::Right, Who::named("Receiver"));
    b.edge("A", "R", known(20));
    let m = b.build().unwrap().into_model();
    let cols = Cols::of(&m);
    let ix = Index::of(&m, &cols);
    let f = compose_node(&m, &cols, &ix, 0);
    assert_ne!(f.unaccounted, Unaccounted::Withheld(reason(FLOWS_EXCEED)), "a total of at least 10 does not bound the flows from above");
    assert_eq!(f.unaccounted, Unaccounted::Withheld(reason(crate::facts::FLOWS_ABOVE_PART)), "what is unaccounted is not known");
    let kit = Kit::new();
    let d = draw(&kit, &m, 640.0, 300.0);
    let tip = Flow::tooltip(&m, &d.layout, &node("A"), None).unwrap();
    assert!(tip.rows.iter().all(|r| !format!("{:?}", r.value).contains(FLOWS_EXCEED)), "{:?}", tip.rows);
    assert!(!placed(&d.layout, &node("A")).sem.spoken.contains(FLOWS_EXCEED));
    let mut b = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    b.part("oil", text("Oil"), Some(Paint::Series(0)));
    b.part("steel", text("Steel"), Some(Paint::Series(1)));
    b.node("A", Side::Left, Who::named("Alpha"));
    b.node("R", Side::Right, Who::named("Receiver"));
    b.edge("A", "R", at_least(10)).part("oil", known(8)).part("steel", known(6));
    let m = b.build().unwrap().into_model();
    let e = compose_edge(&m, &Cols::of(&m), 0);
    assert_ne!(e.split, Some(reason(PARTS_EXCEED)), "an amount of at least 10 does not bound its parts from above");
    assert_eq!(e.split, Some(reason(crate::facts::PARTS_ABOVE_PART)), "the split cannot be drawn within the recorded part of the amount");
    let d = draw(&kit, &m, 640.0, 300.0);
    let tip = Flow::tooltip(&m, &d.layout, &ribbon("A", "R"), None).unwrap();
    assert!(tip.rows.iter().all(|r| !format!("{:?}", r.value).contains(PARTS_EXCEED)), "{:?}", tip.rows);
}

#[test]
fn unread_edge_contributes_no_solid_bar() {
    let solid = |p: &crate::Placed| p.marks.iter().filter_map(|m| if let Mark::Rect { rect, ink, .. } = m { (*ink != grey()).then_some(rect.from) } else { None }).filter(|r| r.height() > 0.0 && r.width() > 0.0).collect::<Vec<_>>();
    let hatched = |p: &crate::Placed| p.marks.iter().filter_map(|m| if let Mark::Rect { rect, ink, .. } = m { (*ink == grey()).then_some(rect.from) } else { None }).collect::<Vec<_>>();
    let kit = Kit::new();
    let mut b = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    b.node("A", Side::Left, Who::named("Alpha")).total(known(100));
    b.node("R", Side::Right, Who::named("Receiver"));
    b.edge("A", "R", unread());
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 300.0);
    let a = placed(&d.layout, &node("A"));
    assert_eq!(solid(a), Vec::<Rect>::new(), "no outgoing amount is measured, so nothing of A's bar is solid");
    assert!(!hatched(a).is_empty(), "what is not measured is hatched");
    let mut b = trade();
    b.node("USA", Side::Centre, Who::named("United States"));
    b.node("HOL", Side::Left, Who::named("Netherlands"));
    b.node("RAJ", Side::Left, Who::named("Raj"));
    b.edge("HOL", "USA", known(40));
    b.edge("RAJ", "USA", unread());
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 300.0);
    let hol = d.layout.links.iter().find(|p| p.target == ribbon("HOL", "USA")).unwrap();
    let band = {
        let (_, edges, _) = band(hol);
        edges.from.b1 - edges.from.b0
    };
    let usa = placed(&d.layout, &node("USA"));
    let tall: f32 = solid(usa).iter().map(Rect::height).sum();
    assert!((tall - band).abs() < 1e-3, "the centre's solid bar is as tall as the measured flows ({band}), not the unread stub too: {tall}");
}

fn two_links(a: Value, b: Value, split: Option<(Value, Value)>) -> Valid<FlowModel> {
    let mut x = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    if split.is_some() {
        x.part("p", text("P"), Some(Paint::Series(0)));
        x.part("q", text("Q"), Some(Paint::Series(1)));
    }
    for k in ["A", "B"] {
        x.node(k, Side::Left, Who::named(k)).country(text(k));
    }
    x.node("C", Side::Right, Who::named("C"));
    x.node("D", Side::Right, Who::named("D"));
    let e = x.edge("A", "C", a);
    if let Some((p, q)) = split {
        e.part("p", p).part("q", q);
    }
    x.edge("B", "D", b);
    x.build().unwrap()
}

fn posed_panel(kit: &Kit, now: Valid<FlowModel>, next: Valid<FlowModel>, fraction: f32) -> Panel<Flow> {
    let cx = kit.cx();
    let mut p = panel((640.0, 260.0));
    p.set_model(now, Some(next));
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(fraction));
    p
}

fn mix(a: f32, b: f32, f: f32) -> f32 {
    a + (b - a) * f
}

fn bar_of(l: &FlowLayout, t: &FlowTarget) -> scene_marks::Tween<Rect> {
    placed(l, t).marks.iter().find_map(|m| if let Mark::Rect { rect, .. } = m { Some(*rect) } else { None }).expect("a drawn bar")
}

#[test]
fn a_gliding_flow_node_targets_the_country_drawn_there() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = posed_panel(&kit, two_links(known(60), known(40), None), two_links(known(20), known(80), None), 0.75);
    let l = p.layout().unwrap();
    let off = l.offset();
    let bar = bar_of(l, &node("B"));
    assert_ne!(bar.from, bar.to, "B's bar glides");
    let top = mix(bar.from.y0, bar.to.y0, 0.75) + off;
    let a_slot = placed(l, &node("A")).sem.rect.translate(0.0, off);
    let y = f32::midpoint(top, a_slot.y1.min(top + 10.0));
    assert!(y > top && y < a_slot.y1, "the probe is on B's drawn bar and inside A's starting row: {top} {a_slot:?}");
    let at = Point::new(bar.from.centre().x, y);
    let label = placed(l, &node("A")).sem.rect.translate(0.0, off);
    assert_eq!(p.over(at), Some(Target::Body(node("B"))), "the bar drawn under the pointer is B's");
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    let intents = p.release(&cx, at, widget_core::Button::Primary);
    assert!(intents.is_empty(), "B's bar has no drill: {intents:?}");
    assert_eq!(p.over(Point::new(label.x0 + 2.0, label.centre().y)), Some(Target::Body(node("A"))), "A's label is painted where it started, and is A's");
}

#[test]
fn a_split_ribbon_that_holds_its_paint_also_holds_its_hit() {
    let kit = Kit::new();
    let now = two_links(known(60), known(40), Some((known(30), known(30))));
    let next = two_links(known(20), known(80), Some((known(10), unread())));
    let p = posed_panel(&kit, now, next, 0.75);
    let l = p.layout().unwrap();
    let off = l.offset();
    let a = placed(l, &ribbon("A", "C"));
    let bands: Vec<_> = a.marks.iter().filter_map(|m| if let Mark::Band { edges, .. } = m { Some(*edges) } else { None }).collect();
    assert_eq!(bands.len(), 2, "both parts are drawn");
    assert!(bands.iter().all(|e| e.from == e.to), "the parts hold their starting edges");
    let (x, _, curvature) = band(a);
    let mid = f32::midpoint(x.0, x.1);
    let (top, bottom) = bands[0].from.at(0.5, curvature);
    let (_, bottom) = (top, bottom.max(bands[1].from.at(0.5, curvature).1));
    let (_, b, _) = band(placed(l, &ribbon("B", "D")));
    let b_top = mix(b.from.at(0.5, curvature).0, b.to.at(0.5, curvature).0, 0.75);
    let y = b_top - 2.0;
    assert!(y > top && y < bottom, "the probe lies inside A's painted parts and above B as drawn: {top} {y} {bottom}");
    assert_eq!(p.over(Point::new(mid, y + off)), Some(Target::Body(ribbon("A", "C"))), "A's ribbon is painted there at 0.75");
}

#[test]
fn a_flow_ribbon_tooltip_follows_its_posed_band() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = posed_panel(&kit, two_links(known(60), known(40), None), two_links(known(20), known(80), None), 0.75);
    let l = p.layout().unwrap();
    let off = l.offset();
    let b = placed(l, &ribbon("B", "D"));
    let (x, edges, curvature) = band(b);
    assert_ne!(edges.from, edges.to, "B's ribbon glides");
    let mid = f32::midpoint(x.0, x.1);
    let (t0, b0) = edges.from.at(0.5, curvature);
    let (t1, b1) = edges.to.at(0.5, curvature);
    let at = Point::new(mid, f32::midpoint(mix(t0, t1, 0.75), mix(b0, b1, 0.75)) + off);
    let still = Flow::tooltip(&**p.model().unwrap(), l, &ribbon("B", "D"), None).unwrap().anchor;
    let _ = p.pointer_move(&cx, at);
    assert_eq!(p.state().list.hover, Some(ribbon("B", "D")));
    let posed = p.pick(at).unwrap().rect;
    let tip = p.tooltip().unwrap();
    assert_eq!(tip.anchor, posed, "the tooltip points at the band as it is drawn");
    assert_ne!(tip.anchor, still, "and not at the band's starting place");
}

fn posed(r: scene_marks::Tween<Rect>, f: f32) -> Rect {
    Rect::new(mix(r.from.x0, r.to.x0, f), mix(r.from.y0, r.to.y0, f), mix(r.from.x1, r.to.x1, f), mix(r.from.y1, r.to.y1, f))
}

fn hatches(p: &crate::Placed) -> Vec<scene_marks::Tween<Rect>> {
    p.marks.iter().filter_map(|m| if let Mark::Rect { rect, ink, .. } = m { (*ink == grey()).then_some(*rect) } else { None }).collect()
}

fn hatched_sources(a_total: i64, a_flow: i64, b_flow: i64) -> Valid<FlowModel> {
    let mut x = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    x.node("A", Side::Left, Who::named("A")).total(known(a_total));
    x.node("B", Side::Left, Who::named("B"));
    x.node("C", Side::Right, Who::named("C"));
    x.edge("A", "C", known(a_flow));
    x.edge("B", "C", known(b_flow));
    x.build().unwrap()
}

#[test]
fn a_gliding_flow_nodes_unaccounted_hatch_resolves_to_its_node() {
    let kit = Kit::new();
    let p = posed_panel(&kit, hatched_sources(60, 30, 40), hatched_sources(20, 10, 15), 0.75);
    let l = p.layout().unwrap();
    let off = l.offset();
    let hatch = hatches(placed(l, &node("A")));
    assert_eq!(hatch.len(), 1, "A's unaccounted share is hatched");
    let drawn = posed(hatch[0], 0.75).translate(0.0, off);
    let b = posed(bar_of(l, &node("B")), 0.75).translate(0.0, off);
    let y = f32::midpoint(drawn.y0, drawn.y1.min(b.y0));
    assert!(y > drawn.y0 && y < drawn.y1 && y < b.y0, "the probe is on A's drawn hatch and above B's drawn bar: {drawn:?} {b:?}");
    assert_eq!(p.over(Point::new(drawn.centre().x, y)), Some(Target::Body(node("A"))), "the hatch drawn under the pointer is A's");
}

#[test]
fn a_node_that_changes_rank_slides_to_its_new_place_and_a_leaving_ribbon_thins_to_nothing() {
    let kit = Kit::new();
    let sources = |a: i64, b: i64, c: Option<i64>| {
        let mut x = FlowBuilder::bipartite(1, "Amount", Format::Integer);
        x.node("A", Side::Left, Who::named("A"));
        x.node("B", Side::Left, Who::named("B"));
        x.node("D", Side::Right, Who::named("D"));
        x.edge("A", "D", known(a));
        x.edge("B", "D", known(b));
        if let Some(c) = c {
            x.node("C", Side::Left, Who::named("C"));
            x.edge("C", "D", known(c));
        }
        x.build().unwrap().into_model()
    };
    let (now, next) = (sources(60, 30, Some(20)), sources(20, 70, None));
    let d = draw_with(&kit, &now, Some(&next), &FlowState::default(), Rect::new(0.0, 0.0, 640.0, 300.0));
    let bar = |k: &str| bar_of(&d.layout, &node(k));
    assert!(bar("A").from.y0 < bar("B").from.y0, "A leads at this reading");
    assert!(bar("A").to.y0 > bar("B").to.y0, "and slides below B, which overtakes it by the next");
    let leaving = band(placed(&d.layout, &ribbon("C", "D"))).1;
    assert!(leaving.from.a1 - leaving.from.a0 > 1.0 && (leaving.to.a1 - leaving.to.a0).abs() < 1e-3, "a pair gone by the next reading thins to nothing: {leaving:?}");
}

#[test]
fn ribbons_and_bars_ease_on_the_shared_follower_and_each_label_follows_its_bar() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel((640.0, 260.0));
    p.set_model(two_links(known(60), known(40), None), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    p.set_model(two_links(known(20), known(80), None), None);
    p.rebuild(&cx, Fades::NONE);
    let tick = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0 / 360.0, playing: true, reduced: false, reset: false };
    p.pose(&cx, &tick);
    let l = p.layout().unwrap();
    let eased = &p.picture().eased;
    let count = |ps: &[crate::Placed], f: fn(&Mark) -> bool| ps.iter().flat_map(|x| x.marks.iter()).filter(|m| f(m)).count();
    let shapes = count(&l.links, |m| matches!(m, Mark::Band { .. })) + count(&l.nodes, |m| matches!(m, Mark::Rect { .. }));
    assert_eq!(eased.iter().filter(|e| !e.shift).count(), shapes, "every ribbon and node bar is an eased mark");
    assert_eq!(eased.iter().filter(|e| e.shift).count(), l.nodes.len(), "every node's label follows it");
    let b_slide = crate::slide_key(placed(l, &node("B")).group);
    let scene = p.scene();
    let content = scene.transform(b_slide).unwrap();
    let bar = bar_of(l, &node("B")).from;
    let nudge = scene.draw_list().into_iter().find(|(r, _)| r.a == bar.to_array()).expect("B's bar is drawn").1.nudge;
    let anchor = placed(l, &node("B")).marks.iter().find_map(|m| if let Mark::Follow(Some(at)) = m { Some(at.from) } else { None }).expect("B's label follows");
    let key = eased.iter().find(|e| e.shift && e.to.from[1] == anchor.y).expect("B's label is eased").key;
    let dy = scene.transform(key).unwrap().translate.y - content.translate.y;
    let centre = f32::midpoint(nudge[1], nudge[3]);
    assert!(centre.abs() > 0.5 && dy.abs() > 0.5 && dy.signum() == centre.signum(), "B moved, and its label trails with its bar instead of jumping ahead: bar {nudge:?}, label {dy}");
    p.pose(&cx, &Clock { reduced: true, ..tick });
    let dy = p.scene().transform(key).unwrap().translate.y - p.scene().transform(b_slide).unwrap().translate.y;
    assert_eq!(dy, 0.0, "reduced motion puts the label where it is recorded at once");
}

fn countries(pairs: &[(&str, &str)], drilled: Option<&str>) -> Valid<FlowModel> {
    let mut b = if drilled.is_some() { FlowBuilder::centred(1, "Amount", Format::Integer) } else { FlowBuilder::bipartite(1, "Amount", Format::Integer) };
    let into = |c: &str| widget_core::drill::Into { ids: vec![c.into()], name: c.into(), title: c.into(), view: None };
    let mut drill = widget_core::Drillable::default();
    if let Some(c) = drilled {
        b.node(&format!("c:{c}"), Side::Centre, Who::named(c)).country(text(c));
        drill.trail.push(into(c));
    }
    for (from, to) in pairs {
        let (l, r) = (format!("l:{from}"), if drilled.is_some() { format!("c:{to}") } else { format!("r:{to}") });
        b.node(&l, Side::Left, Who::named(from).paint(Paint::Series(1))).country(text(from));
        if drilled.is_none() {
            b.node(&r, Side::Right, Who::named(to).paint(Paint::Series(2))).country(text(to));
            drill.parts.push((r.as_str().into(), into(to)));
        }
        b.edge(&l, &r, known(10));
    }
    b.drill(drill);
    b.build().unwrap()
}

#[test]
fn a_pair_grows_in_and_thins_away_a_hidden_part_thins_and_a_drilled_country_slides_from_its_place() {
    let kit = Kit::new();
    let cx = kit.cx();
    let tick = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0 / 360.0, playing: true, reduced: false, reset: false };
    let fades = Fades { enter: cx.tokens.motion.enter.seconds(), exit: cx.tokens.motion.exit.seconds() };
    let mut p = panel((640.0, 260.0));
    let show = |p: &mut Panel<Flow>, m: Valid<FlowModel>, clock: &Clock| {
        p.set_model(m, None);
        p.rebuild(&cx, fades);
        p.pose(&cx, clock);
    };
    let slid = |p: &Panel<Flow>, key: scene_marks::Key| p.scene().transform(crate::slide_key(key));
    let group = |p: &Panel<Flow>, t: &FlowTarget| placed(p.layout().unwrap(), t).group;
    let rests = |t: scene_marks::Transform| t.translate.x.abs() < 0.5 && (t.scale.x - 1.0).abs() < 1e-3 && (t.scale.y - 1.0).abs() < 1e-3;
    show(&mut p, countries(&[("A", "C")], None), &Clock::still(0.0));
    let ac = group(&p, &ribbon("l:A", "r:C"));
    assert!(slid(&p, ac).is_some_and(rests), "a flow first shown is drawn where it is, with nothing growing in");
    let cued = |p: &Panel<Flow>, key: &str| p.layout().unwrap().nodes.iter().find(|n| n.target == node(key)).is_some_and(|n| n.marks.iter().any(|mk| matches!(mk, Mark::Text { text, .. } if text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>() == widget_core::paint::DRILL_CUE)));
    assert_eq!((cued(&p, "r:C"), cued(&p, "l:A")), (true, false), "a node that breaks down shows the cue at rest and one that does not shows none");
    let pairs = [("A", "Cordilleran Federation Republic"), ("B", "Nationalist Spain"), ("C", "Dominion of Canada")];
    let drilled = countries(&pairs, None);
    let mut plain = (*drilled).clone();
    plain.spec.0.drill = None;
    let read = |m: &FlowModel, w: f32| {
        let d = draw(&kit, m, w, 260.0);
        pairs.iter().map(|(_, to)| {
            let n = d.layout.nodes.iter().find(|n| n.target == node(&format!("r:{to}"))).expect("the node is drawn");
            let texts: Vec<(String, f32)> = n.marks.iter().filter_map(|mk| if let Mark::Text { origin, text, .. } = mk { Some((text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>(), origin.x + text.width)) } else { None }).collect();
            let cued = texts.iter().any(|(t, _)| t == widget_core::paint::DRILL_CUE);
            let words: Vec<String> = texts.iter().map(|(t, _)| t.clone()).filter(|t| t != widget_core::paint::DRILL_CUE).collect();
            let figure_end = texts.iter().filter(|(t, _)| t.chars().any(|c| c.is_ascii_digit())).map(|(_, x)| *x).fold(f32::MIN, f32::max);
            (cued, words, figure_end)
        }).collect::<Vec<_>>()
    };
    for w in (240..=640).step_by(20).map(|w| w as f32) {
        let nodes = read(&drilled, w);
        assert!(nodes.iter().all(|(cued, ..)| *cued), "at {w} px every node that breaks down shows the cue: {nodes:?}");
        assert!(nodes.windows(2).all(|p| (p[0].2 - p[1].2).abs() < 0.5), "at {w} px the amounts keep one right edge: {nodes:?}");
    }
    let many: Vec<(String, String)> = (0..24).map(|i| (format!("S{i}"), format!("Receiver {i}"))).collect();
    let many: Vec<(&str, &str)> = many.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let folded = countries(&many, None);
    for w in (320..=640).step_by(40).map(|w| w as f32) {
        let d = draw(&kit, &folded, w, 260.0);
        let right = |n: &&crate::layout::Placed| matches!(&n.target, FlowTarget::Node(crate::End::Node(k)) if k.as_str().starts_with("r:")) || n.target == FlowTarget::Node(crate::End::Others(Side::Right));
        let ends: Vec<(FlowTarget, f32)> = d.layout.nodes.iter().filter(right).map(|n| (n.target.clone(), n.marks.iter().filter_map(|mk| if let Mark::Text { origin, text, .. } = mk { Some((text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>(), origin.x + text.width)) } else { None }).filter(|(t, _)| t.chars().any(|c| c.is_ascii_digit())).map(|(_, x)| x).fold(f32::MIN, f32::max))).collect();
        assert!(ends.iter().any(|(t, _)| *t == FlowTarget::Node(crate::End::Others(Side::Right))), "at {w} px the receivers fold into Others");
        assert!(ends.windows(2).all(|p| (p[0].1 - p[1].1).abs() < 0.5), "at {w} px the Others total ends where the named amounts do: {ends:?}");
    }
    let (with, without) = (read(&drilled, 640.0), read(&plain, 640.0));
    assert_eq!(with.iter().map(|n| &n.1).collect::<Vec<_>>(), without.iter().map(|n| &n.1).collect::<Vec<_>>(), "with room, the cue's room comes from the label column, so names are whole as without it");

    show(&mut p, countries(&[("A", "C"), ("B", "D")], None), &tick);
    let bd = group(&p, &ribbon("l:B", "r:D"));
    let grown = slid(&p, bd).expect("the new pair is drawn");
    assert!(grown.scale.y < 0.5, "a pair that first appears grows from nothing at its place: {grown:?}");
    assert!(slid(&p, ac).is_some_and(rests), "the pair already drawn stays");
    for _ in 0..120 {
        p.pose(&cx, &tick);
    }
    let settled = slid(&p, bd);
    assert!(settled.is_some_and(rests), "and settles at its full width: {settled:?}");

    show(&mut p, countries(&[("A", "C")], None), &tick);
    let thinning = slid(&p, bd).expect("a pair that goes is held while it thins");
    assert!(thinning.scale.y < 1.0, "a pair that goes thins to nothing: {thinning:?}");
    p.pose(&cx, &Clock { reduced: true, ..tick });
    assert!(slid(&p, bd).is_none(), "reduced motion ends it at once");

    let rc = group(&p, &node("r:C"));
    show(&mut p, countries(&[("A", "C")], Some("C")), &tick);
    let cc = group(&p, &node("c:C"));
    let arriving = slid(&p, cc).expect("the drilled country is drawn");
    assert!(!rests(arriving), "the drilled country slides to the centre from where it was: {arriving:?}");
    assert!(p.picture().eased.iter().any(|e| e.phases.is_some()), "and its bar eases from its side colour to the centre's");
    assert!(slid(&p, group(&p, &ribbon("l:A", "c:C"))).is_some_and(|t| !rests(t)), "its supplier's band slides into place from the band it was");
    p.pose(&cx, &Clock { reduced: true, ..tick });
    assert!(slid(&p, cc).is_some_and(rests), "reduced motion puts it in place at once");

    show(&mut p, countries(&[("A", "C")], None), &tick);
    assert_eq!(group(&p, &node("r:C")), rc);
    assert!(slid(&p, rc).is_some_and(|t| !rests(t)), "drilling out slides it back from the centre");

    let mut parts = panel((640.0, 260.0));
    show(&mut parts, two_links(known(60), known(40), Some((known(30), known(30)))), &Clock::still(0.0));
    show(&mut parts, two_links(known(30), known(40), Some((known(30), Value::Zero))), &tick);
    let l = parts.layout().unwrap();
    let hidden = band_at(placed(l, &ribbon("A", "C")), 1).from;
    assert!(hidden.a1 - hidden.a0 < 1e-3, "a hidden part's stripe is laid out at nothing");
    let drawn = parts.scene().draw_list().into_iter().find(|(r, _)| r.a == [hidden.a0, hidden.a1, hidden.b0, hidden.b1]).expect("and still drawn").1.nudge;
    assert!(drawn[1] - drawn[0] > 0.5, "so it thins to nothing instead of vanishing: {drawn:?}");
}

fn band_at(p: &crate::Placed, n: usize) -> scene_marks::Tween<scene_marks::BandEdges> {
    p.marks.iter().filter_map(|m| if let Mark::Band { edges, .. } = m { Some(*edges) } else { None }).nth(n).expect("a drawn stripe")
}

#[test]
fn a_gliding_flow_nodes_hatch_glides_with_its_bar() {
    let kit = Kit::new();
    let p = posed_panel(&kit, hatched_sources(60, 30, 40), hatched_sources(20, 10, 80), 0.75);
    let l = p.layout().unwrap();
    let bar = bar_of(l, &node("A"));
    let hatch = hatches(placed(l, &node("A")));
    assert_eq!(hatch.len(), 1, "A's unaccounted share is hatched");
    assert!(bar.from != bar.to, "A's bar glides");
    assert!((hatch[0].from.y0 - bar.from.y1).abs() < 1e-3 && (hatch[0].to.y0 - bar.to.y1).abs() < 1e-3, "the hatch starts where the bar ends, at both readings: {hatch:?} {bar:?}");
}

#[test]
fn clicking_the_full_centre_node_name_targets_its_country() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = trade();
    b.node("USA", Side::Centre, Who::named("Central Example Federation")).country(text("USA"));
    b.node("HOL", Side::Left, Who::named("Netherlands"));
    b.node("ENG", Side::Right, Who::named("England"));
    b.edge("HOL", "USA", known(26));
    b.edge("USA", "ENG", known(40));
    let mut p = panel((846.0, 360.0));
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    let l = p.layout().unwrap();
    let off = l.offset();
    let (origin, name) = placed(l, &node("USA")).marks.iter().find_map(|m| if let Mark::Text { origin, text, .. } = m { Some((*origin, text.clone())) } else { None }).expect("the centre's name is drawn");
    assert!(name.width >= 80.0 && !name.truncated, "the name is printed in full: {}", name.width);
    let at = Point::new(origin.x + 2.0, origin.y - f32::midpoint(name.ascent, 0.0) + off);
    assert_eq!(p.over(at), Some(Target::Body(node("USA"))), "the name's first glyph is the centre node's");
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    let intents = p.release(&cx, at, widget_core::Button::Primary);
    assert!(intents.is_empty(), "the country name has no drill: {intents:?}");
}

fn sole_split(p: i64, q: i64) -> Valid<FlowModel> {
    let mut x = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    x.part("p", text("P"), Some(Paint::Series(0)));
    x.part("q", text("Q"), Some(Paint::Series(1)));
    x.node("A", Side::Left, Who::named("A"));
    x.node("B", Side::Right, Who::named("B"));
    x.edge("A", "B", known(100)).part("p", known(p)).part("q", known(q));
    x.build().unwrap()
}

#[test]
fn a_growing_unattributed_share_paints_the_rest_of_the_pickable_ribbon() {
    let kit = Kit::new();
    let p = posed_panel(&kit, sole_split(50, 50), sole_split(20, 20), 0.75);
    let l = p.layout().unwrap();
    let off = l.offset();
    let r = placed(l, &ribbon("A", "B"));
    let bands: Vec<_> = r.marks.iter().filter_map(|m| if let Mark::Band { x, edges, curvature, ink } = m { (*ink != grey()).then_some((*x, *edges, *curvature)) } else { None }).collect();
    assert_eq!(bands.len(), 2, "both parts are drawn");
    let (x, _, k) = bands[0];
    let across = |e: scene_marks::Tween<scene_marks::BandEdges>, f: f32| {
        let ((t0, b0), (t1, b1)) = (e.from.at(0.5, k), e.to.at(0.5, k));
        (mix(t0, t1, f), mix(b0, b1, f))
    };
    let (top, bottom) = (across(bands[0].1, 0.0).0, across(bands[1].1, 0.0).1);
    let parts_end = across(bands[1].1, 0.75).1;
    let y = mix(top, bottom, 0.75);
    assert!(y > parts_end && y < bottom, "the probe lies inside the ribbon below its parts as drawn: {top} {parts_end} {y} {bottom}");
    let hatched = r.marks.iter().any(|m| matches!(m, Mark::Band { edges, ink, .. } if *ink == grey() && { let (t, b) = across(*edges, 0.75); t <= y && y <= b }));
    assert!(hatched, "the newly unattributed share is painted there");
    assert_eq!(p.over(Point::new(f32::midpoint(x.0, x.1), y + off)), Some(Target::Body(ribbon("A", "B"))), "and the ribbon takes the pointer there");
}

#[test]
fn a_figure_without_room_takes_a_shorter_form_and_is_never_cut() {
    let kit = Kit::new();
    let cx = kit.cx();
    let format = Format::Number(widget_core::NumberFormat::new(5));
    let amount = |raw: i128| Fixed::new(raw, 5).unwrap();
    assert_eq!(widget_core::format::shorter_forms(amount(83_321_047), &format), ["833.2", "833"], "each shorter form drops decimals, never rounds up");
    let mut b = FlowBuilder::bipartite(1, "Trade", format);
    for (key, name, tag) in [("l:usa", "United States", "USA"), ("l:sov", "Soviet Union", "SOV"), ("l:chi", "China", "CHI")] {
        b.node(key, Side::Left, Who::named(name)).country(text(tag));
    }
    b.node("r:raj", Side::Right, Who::named("British Raj")).country(text("RAJ"));
    b.edge("l:usa", "r:raj", Value::known(amount(83_321_047)));
    b.edge("l:sov", "r:raj", Value::known(amount(28_702_431)));
    b.edge("l:chi", "r:raj", Value::known(amount(19_402_455)));
    let mut p = panel((330.0, 220.0));
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    for (key, exact) in [("l:usa", "833.21047"), ("l:sov", "287.02431"), ("l:chi", "194.02455")] {
        let drawn: Vec<String> = placed(l, &node(key))
            .marks
            .iter()
            .filter_map(|mk| match mk {
                Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
                _ => None,
            })
            .collect();
        let whole = exact.split('.').next().unwrap();
        let figure = drawn.iter().find(|s| s.starts_with(whole)).unwrap_or_else(|| panic!("{key} draws its figure: {drawn:?}"));
        assert!(!figure.contains('…') && exact.starts_with(figure.as_str()), "{key} draws a shorter exact form of {exact}, never a cut one: {drawn:?}");
        assert_eq!(placed(l, &node(key)).sem.printed, whole, "hover and speech say the figure at its display precision, whole from ten, never the recorded digits");
    }
}

#[test]
fn flow_expands_label_columns_and_a_side_of_flags_shows_its_names_whole_cut_after_a_word_or_its_flags_alone() {
    let kit = Kit::new();
    let cx = kit.cx();
    let long = "Democratic Republic of the Very Long Federation Name";

    let mut b = FlowBuilder::bipartite(1, "Trade", Format::Integer);
    b.node("l:uk", Side::Left, Who::named("United Kingdom")).country(text("ENG"));
    b.node("r:sa", Side::Right, Who::named("Saudi Arabia")).country(text("SAU"));
    b.edge("l:uk", "r:sa", known(12));
    let mut p = panel((390.0, 220.0));
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    let texts_of = |key: &str| -> Vec<String> {
        placed(l, &node(key))
            .marks
            .iter()
            .filter_map(|mk| match mk {
                Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
                _ => None,
            })
            .collect()
    };
    assert!(texts_of("l:uk").iter().any(|s| s == "United Kingdom"), "expanded left column fits full name: {:?}", texts_of("l:uk"));
    assert!(texts_of("r:sa").iter().any(|s| s == "Saudi Arabia"), "expanded right column fits full name: {:?}", texts_of("r:sa"));

    let mut b2 = FlowBuilder::bipartite(1, "Trade", Format::Integer);
    b2.node("l:ru", Side::Left, Who::named("Russia")).country(text("RUS"));
    b2.node("l:long", Side::Left, Who::named(long)).country(text("DRC"));
    b2.node("r:sa", Side::Right, Who::named("Saudi Arabia")).country(text("SAU"));
    b2.edge("l:ru", "r:sa", known(248048));
    b2.edge("l:long", "r:sa", known(50));
    let m2 = b2.build().unwrap();
    let mut p2 = panel((390.0, 220.0));
    p2.set_model(m2.clone(), None);
    p2.rebuild(&cx, Fades::NONE);
    let l2 = p2.layout().unwrap();
    let texts_of2 = |key: &str| -> Vec<String> {
        placed(l2, &node(key))
            .marks
            .iter()
            .filter_map(|mk| match mk {
                Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
                _ => None,
            })
            .collect()
    };
    assert!(texts_of2("l:ru").iter().any(|s| s == "Russia"), "a country that fits keeps its name beside one that overflows: {:?}", texts_of2("l:ru"));
    assert!(texts_of2("l:long").iter().any(|s| s.ends_with('\u{2026}') && long.starts_with(s.trim_end_matches('\u{2026}'))), "an overflowing country keeps the start of its name, never its tag: {:?}", texts_of2("l:long"));
    assert!(!texts_of2("l:long").iter().any(|s| s == "DRC"), "a tag never stands in for a name: {:?}", texts_of2("l:long"));
    assert!(texts_of2("r:sa").iter().any(|s| s == "Saudi Arabia"), "fitting right side still keeps full country name: {:?}", texts_of2("r:sa"));
    assert_eq!(placed(l2, &node("l:long")).sem.name, long, "accessible name carries the full country name");
    let tip = crate::tooltip(&m2, l2, &node("l:long")).unwrap();
    assert_eq!(tip.title, long, "tooltip carries the full country name");

    let flag = widget_core::Art::new(format!("{}DRC", widget_core::art::FLAG_PREFIX), "DRC");
    let mut b3 = FlowBuilder::bipartite(1, "Trade", Format::Integer);
    b3.node("l:ru", Side::Left, Who::named("Russia").art(widget_core::Art::new(format!("{}RUS", widget_core::art::FLAG_PREFIX), "RUS"))).country(text("RUS"));
    b3.node("l:long", Side::Left, Who::named(long).art(flag)).country(text("DRC"));
    b3.node("r:sa", Side::Right, Who::named("Saudi Arabia")).country(text("SAU"));
    b3.edge("l:ru", "r:sa", known(248048));
    b3.edge("l:long", "r:sa", known(50));
    let m3 = b3.build().unwrap();
    let mut p3 = panel((390.0, 220.0));
    p3.set_model(m3.clone(), None);
    p3.rebuild(&cx, Fades::NONE);
    let l3 = p3.layout().unwrap();
    let named: Vec<String> = placed(l3, &node("l:long")).marks.iter().filter_map(|mk| match mk {
        Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()),
        _ => None,
    }).filter(|s| s.chars().any(char::is_alphabetic)).collect();
    assert!(named.iter().all(|s| widget_core::testing::beside_flag(s, long)), "a country whose name does not fit whole beside its flag is cut after a word, never mid-word or to its tag: {named:?}");
    assert_eq!(placed(l3, &node("l:long")).sem.name, long, "and still names itself");
    let russia: Vec<String> = placed(l3, &node("l:ru")).marks.iter().filter_map(|mk| match mk {
        Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()),
        _ => None,
    }).filter(|s| s.chars().next().is_some_and(char::is_alphabetic)).collect();
    assert_eq!(russia.is_empty(), named.is_empty(), "and the names on its side show together or not at all, so no name looks missing: {russia:?} beside {named:?}");
    let mut p4 = panel((900.0, 220.0));
    p4.set_model(m3, None);
    p4.rebuild(&cx, Fades::NONE);
    let l4 = p4.layout().unwrap();
    let wide: Vec<String> = placed(l4, &node("l:long")).marks.iter().filter_map(|mk| match mk {
        Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()),
        _ => None,
    }).filter(|s| s.chars().any(char::is_alphabetic)).collect();
    assert_eq!(wide, [long], "at 900 px the label side takes the ribbon's spare room, so the long name is whole");
}

#[test]
fn no_two_parts_or_sending_nodes_one_flow_draws_look_alike_and_the_hover_swatch_is_the_drawn_colour() {
    let kit = Kit::new();
    let cx = kit.cx();
    let apart = |a: scene_marks::Color, b: scene_marks::Color| scene_style::series_apart(scene_style::Srgb8::new(a.r(), a.g(), a.b()), scene_style::Srgb8::new(b.r(), b.g(), b.b()));
    let mut b = trade();
    b.legend(widget_core::legend_at::LegendAt::Top, true);
    for (k, name, slot) in [("oil", "Oil", 0), ("steel", "Steel", 0), ("coal", "Coal", 2), ("rubber", "Rubber", 8)] {
        b.part(k, text(name), Some(Paint::Series(slot)));
    }
    b.node("USA", Side::Centre, Who::named("United States"));
    b.node("HOL", Side::Left, Who::named("Netherlands"));
    b.edge("HOL", "USA", known(40)).part("oil", known(10)).part("steel", known(10)).part("coal", known(10)).part("rubber", known(10));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 640.0, 320.0);
    let keyed: Vec<(String, scene_marks::Color)> = d.layout.fixed.legend.as_ref().expect("a parts legend").1.iter().map(|e| (e.label.clone(), e.colour)).collect();
    assert_eq!(keyed.len(), 4, "{keyed:?}");
    for (n, (a, ca)) in keyed.iter().enumerate() {
        assert!(keyed[n + 1..].iter().all(|(_, cb)| apart(*ca, *cb)), "{a} looks like another part: {keyed:?}");
    }
    let tip = crate::tooltip(&m, &d.layout, &ribbon("HOL", "USA")).unwrap();
    for (label, colour) in &keyed {
        let row = tip.rows.iter().find(|r| r.label == *label).expect("the hover names each part");
        assert_eq!(row.swatch.map(|p| p.resolve(cx.tokens)), Some(*colour), "{label}'s hover swatch is its legend colour");
    }

    let mut b = trade();
    b.tint(crate::Tint::Sender);
    b.node("USA", Side::Centre, Who::named("United States"));
    for (k, name, slot) in [("HOL", "Netherlands", 0), ("RAJ", "Raj", 0), ("ENG", "England", 2), ("CAN", "Canada", 8)] {
        b.node(k, Side::Left, Who::named(name).paint(Paint::Series(slot)));
        b.edge(k, "USA", known(10));
    }
    let d = draw(&kit, &b.build().unwrap().into_model(), 640.0, 320.0);
    let bands: Vec<scene_marks::Color> = d.layout.links.iter().filter_map(|p| p.marks.iter().find_map(|m| if let Mark::Band { ink, .. } = m { Some(ink.with_alpha(1.0)) } else { None })).collect();
    assert_eq!(bands.len(), 4);
    for (n, a) in bands.iter().enumerate() {
        assert!(bands[n + 1..].iter().all(|b| apart(*a, *b)), "two senders' ribbons are drawn alike: {bands:?}");
    }
}

#[test]
fn a_folded_legend_opens_from_its_more_key_and_keeps_it_hovered() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = trade();
    b.legend(widget_core::legend_at::LegendAt::Top, true);
    let names = ["Oil", "Aluminium", "Rubber", "Tungsten", "Steel", "Chromium", "Coal"];
    for (i, name) in names.iter().enumerate() {
        b.part(&format!("p{i}"), text(name), Some(Paint::Series(u8::try_from(i).unwrap())));
    }
    b.node("USA", Side::Centre, Who::named("United States"));
    b.node("HOL", Side::Left, Who::named("Netherlands"));
    let mut edge = b.edge("HOL", "USA", known(70));
    for i in 0..names.len() {
        edge = edge.part(&format!("p{i}"), known(10));
    }
    let mut p = panel((260.0, 240.0));
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    let is_more = |t: &FlowTarget| matches!(t, FlowTarget::Legend(id) if widget_core::legend_toggle::is_more(id));
    let (more, rect) = p.layout().unwrap().fixed.legend_stops.iter().find(|(t, _)| is_more(t)).cloned().expect("seven keys fold at this width");
    let at = rect.centre();
    assert_eq!(p.over(at), Some(Target::Body(more.clone())), "the +N More key is under the pointer");
    let _ = p.pointer_move(&cx, at);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(Flow::hover(p.state()), Some(more), "the More key keeps its hover, so its card can open");
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    let _ = p.release(&cx, at, widget_core::Button::Primary);
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    let shown = l.fixed.legend.as_ref().expect("a parts legend").1.iter().filter(|e| e.id.as_deref().is_some_and(|id| !widget_core::legend_toggle::is_more(id))).count();
    assert_eq!(shown, names.len(), "clicking +N More opens the legend to every key");
}

#[test]
fn a_flow_of_one_colour_draws_no_key_and_each_sides_figures_stand_in_a_column() {
    let kit = Kit::new();
    let mut b = FlowBuilder::bipartite(10, "Divisions", Format::Integer);
    b.headers("Senders", "Hosts").unit("Divisions").legend(widget_core::legend_at::LegendAt::Top, true);
    b.part("volunteers", text("Volunteers"), Some(Paint::Series(0)));
    b.part("expeditionaries", text("Expeditionary Forces"), Some(Paint::Series(1)));
    b.node("s:mex", Side::Left, Who::named("Mexican Junta"));
    b.node("h:boh", Side::Right, Who::named("Protektorat Bohmen-Mahren"));
    b.node("h:ita", Side::Right, Who::named("Italy"));
    b.edge("s:mex", "h:boh", known(2)).part("volunteers", known(2)).part("expeditionaries", known(0));
    b.edge("s:mex", "h:ita", known(12)).part("volunteers", known(12)).part("expeditionaries", known(0));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, 800.0, 300.0);
    assert!(d.layout.fixed.legend.is_none(), "one colour drawn needs no key");
    let figure_end = |k: &str| placed(&d.layout, &node(k)).marks.iter().rev().find_map(|mk| match mk {
        Mark::Text { origin, text, .. } if text.glyphs.iter().all(|g| char::from_u32(g.id.0).is_some_and(|c| c.is_ascii_digit())) => Some(origin.x + text.width),
        _ => None,
    });
    let (boh, ita) = (figure_end("h:boh").expect("a figure"), figure_end("h:ita").expect("a figure"));
    assert!((boh - ita).abs() <= 0.5, "the hosts' figures end in one column, apart from their names: {boh} {ita}");
    let mut b = FlowBuilder::bipartite(10, "Divisions", Format::Integer);
    b.headers("Senders", "Hosts").unit("Divisions");
    b.node("s:mex", Side::Left, Who::named("Mexican Junta"));
    b.node("h:boh", Side::Right, Who::named("Bohemia"));
    b.edge("s:mex", "h:boh", known(2));
    let lone = b.build().unwrap().into_model();
    let d = draw(&kit, &lone, 800.0, 300.0);
    let said: Vec<String> = d.layout.links.iter().flat_map(|p| &p.marks).filter_map(|mk| match mk { Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()), _ => None }).collect();
    assert!(said.iter().any(|s| s.contains("Mexican Junta") && s.ends_with("2 Divisions")), "a flow of one link says it in words under the link: {said:?}");
}

#[test]
fn a_top_cut_by_the_room_says_how_many_are_drawn() {
    let kit = Kit::new();
    let mut topped = many(40, None);
    topped.spec.0.top = Some(10);
    let shown = |w: f32, h: f32| {
        let d = draw(&kit, &topped, w, h);
        let named = d.layout.plan.entries.iter().filter(|e| e.side == Side::Left && matches!(e.end, End::Node(_))).count();
        (named, Flow::drawn_view(&topped, &d.layout).and_then(|v| v.shown))
    };
    let (named, said) = shown(640.0, 220.0);
    assert!(named < 10, "the short frame folds before the Top: {named}");
    assert_eq!(said, u32::try_from(named).ok(), "the chip says the count drawn, not the Top chosen");
    let (named, said) = shown(846.0, 600.0);
    assert_eq!((named, said), (10, None), "a frame that holds the whole Top leaves the chip as chosen");
}

#[test]
fn at_rest_the_followed_country_s_links_stand_out_and_a_hover_lifts_the_rest() {
    let kit = Kit::new();
    let mut b = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    for (k, name) in [("A", "Alpha"), ("B", "Beta")] {
        let node = b.node(k, Side::Left, Who::named(name));
        if k == "A" {
            node.held();
        }
    }
    b.node("R", Side::Right, Who::named("Receiver"));
    b.node("S", Side::Right, Who::named("Sender"));
    b.edge("A", "R", known(10));
    b.edge("B", "S", known(10));
    let m = b.build().unwrap().into_model();
    let alpha = |state: &FlowState, t: &FlowTarget| {
        let d = draw_with(&kit, &m, None, state, Rect::new(0.0, 0.0, 640.0, 300.0));
        placed(&d.layout, t).marks.iter().find_map(|mk| if let Mark::Band { ink, .. } = mk { Some(ink.a()) } else { None }).expect("a drawn link")
    };
    let rest = FlowState::default();
    assert!(alpha(&rest, &ribbon("B", "S")) < alpha(&rest, &ribbon("A", "R")), "a link the followed country neither sends nor receives fades at rest");
    let mut hovered = FlowState::default();
    hovered.list.hover = Some(ribbon("B", "S"));
    assert!(alpha(&hovered, &ribbon("B", "S")) >= alpha(&rest, &ribbon("A", "R")), "a hovered link is lit whoever it belongs to");
    let mut b = FlowBuilder::bipartite(1, "Amount", Format::Integer);
    b.node("A", Side::Left, Who::named("Alpha"));
    b.node("B", Side::Left, Who::named("Beta"));
    b.node("R", Side::Right, Who::named("Receiver"));
    b.node("S", Side::Right, Who::named("Sender"));
    b.edge("A", "R", known(10));
    b.edge("B", "S", known(10));
    let unfollowed = b.build().unwrap().into_model();
    let d = draw(&kit, &unfollowed, 640.0, 300.0);
    let ink = |t: &FlowTarget| placed(&d.layout, t).marks.iter().find_map(|mk| if let Mark::Band { ink, .. } = mk { Some(ink.a()) } else { None });
    assert_eq!(ink(&ribbon("B", "S")), ink(&ribbon("A", "R")), "with no followed country drawn, every link rests alike");
}

#[test]
fn during_playback_the_node_order_holds_and_a_pause_sorts_it_again() {
    let kit = Kit::new();
    let cx = kit.cx();
    let reading = |hour: i32, x: i64, y: i64| {
        let mut b = FlowBuilder::centred(hour, "Amount", Format::Integer);
        b.headers("Imports from", "Exports to").unit("per day").others("other partner", "other partners");
        b.node("USA", Side::Centre, Who::named("United States"));
        for (k, v) in [("X", x), ("Y", y)] {
            b.node(k, Side::Left, Who::named(k));
            b.edge(k, "USA", known(v));
        }
        b.build().unwrap()
    };
    let order = |p: &Panel<Flow>| p.layout().unwrap().plan.entries.iter().filter(|e| e.side == Side::Left).map(|e| e.end.id()).collect::<Vec<_>>();
    let tick = |playing: bool| Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing, reduced: false, reset: false };
    let play = |steps: &[(Valid<FlowModel>, Option<Valid<FlowModel>>, bool)]| {
        let mut p = panel((846.0, 360.0));
        let mut seen = Vec::new();
        for (m, n, playing) in steps {
            p.set_model(m.clone(), n.clone());
            p.pose(&cx, &tick(*playing));
            for _ in 0..3 {
                p.rebuild(&cx, Fades::NONE);
            }
            seen.push(order(&p));
        }
        seen
    };
    let (xy, yx) = (vec!["X", "Y"], vec!["Y", "X"]);
    let seen = play(&[(reading(10, 100, 90), None, true), (reading(11, 90, 95), None, true), (reading(12, 80, 95), Some(reading(13, 80, 99)), true), (reading(13, 80, 99), None, true), (reading(13, 80, 99), None, false)]);
    assert_eq!(seen, [xy.clone(), xy.clone(), xy.clone(), xy.clone(), yx.clone()], "while playing the order holds whatever the readings do and whether or not the next one is read yet, so no ribbon reroutes; a pause sorts it");
    let seen = play(&[(reading(10, 100, 90), None, false), (reading(11, 90, 95), None, false)]);
    assert_eq!(seen, [xy, yx], "paused, the order is the hour's own");
}
