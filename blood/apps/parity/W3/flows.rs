use crate::bars::{a_figure, a_format, a_paint, a_text, an_into, cell, fixed, plain, put_drill, put_total, turn, turned};
use crate::drive::{Around, Made, drive};
use crate::fit::a_name;
use crate::given::{Given, arc};
use crate::marks::an_art;
use crate::p::Draws;
use std::sync::Arc;
use widget_core::drill::{Drillable, Into as Opened};
use widget_core::legend_at::LegendAt;
use widget_core::model::Paint;
use widget_core::{Art, Format, TextValue, Value};
use widget_flow::Flow;
use widget_models::flow::{Form, FlowBuilder, FlowModel, Side, Tint, Who, col};

pub fn put_model(m: &FlowModel, g: &mut Given) {
    let (s, parts, nodes, edges) = (&m.spec.0, &m.parts, &m.nodes, &m.edges);
    let amount = &edges.columns()[edges.column(col::AMOUNT).unwrap()];
    g.int(m.hour);
    g.word(&format!("{:?}", s.form));
    g.word(&amount.label);
    g.format(&amount.format);
    g.text_of(s.unit.as_deref());
    for x in [&s.left, &s.right, &s.verbs.0, &s.verbs.1, &s.other, &s.others, &nodes.columns()[nodes.column(col::TOTAL).unwrap()].label, &s.joiner, &s.none] { g.word(x) }
    g.maybe(s.top, |g, n| g.int(n));
    g.word(&format!("{:?}", s.tint));
    g.all(s.hidden.iter(), |g, x| g.word(x));
    g.text_of(s.legend.map(|at| format!("{at:?}")).as_deref());
    g.maybe(s.drill.as_ref(), put_drill);
    g.maybe(s.foot.as_ref(), |g, x| { put_total(g, x); g.maybe(x.out.as_ref(), Given::value) });
    g.all(0..parts.len(), |g, i| {
        g.word(parts.rows()[i].key.as_str());
        g.name(cell(parts, i, col::PART_NAME).text().unwrap());
        g.maybe(cell(parts, i, col::PART_PAINT).paint(), Given::paint);
        g.maybe(cell(parts, i, col::PART_ART).art(), Given::art);
    });
    g.all(0..nodes.len(), |g, i| {
        let at = |key: &str| cell(nodes, i, key);
        g.word(nodes.rows()[i].key.as_str());
        g.word(&format!("{:?}", Side::of(at(col::SIDE)).unwrap()));
        g.name(at(col::NAME).text().unwrap());
        g.maybe(at(col::ART).art(), Given::art);
        g.maybe(at(col::PAINT).paint(), Given::paint);
        g.maybe(at(col::TOTAL).value(), Given::value);
        g.flag(at(col::HELD).int().is_some_and(|x| x != 0));
        for key in [col::COUNTRY, col::WHY] { g.text_of(at(key).text().and_then(TextValue::text).map(|x| x.as_str())) }
    });
    g.all(0..edges.len(), |g, i| {
        for key in [col::FROM, col::TO] { g.word(cell(edges, i, key).key().unwrap().as_str()) }
        g.value(cell(edges, i, col::AMOUNT).value().unwrap());
        g.all(0..parts.len(), |g, k| g.maybe(cell(edges, i, &col::part(parts.rows()[k].key.as_str())).value(), Given::value));
    });
}
impl Made for Flow {
    fn put(model: &FlowModel, given: &mut Given) {
        put_model(model, given);
    }
}

struct Person {
    name: String,
    art: Option<Art>,
    paint: Option<Paint>,
    odd: bool,
    tag: Option<String>,
    partners: u64,
}
struct World {
    form: Form,
    format: Format,
    most: i64,
    left: Vec<Person>,
    right: Vec<Person>,
    parts: Vec<(String, TextValue, Option<Paint>, Option<Art>)>,
    seed: u64,
    turns: Option<Vec<u64>>,
}
fn a_world(d: &mut Draws) -> World {
    let form = if d.one_in(4) { Form::Centred } else { Form::Bipartite };
    let has_flags = d.one_in(2);
    let mut people = |d: &mut Draws, side: char| -> Vec<Person> {
        let most = [2, 5, 12, 30][d.below(4) as usize];
        let least = u64::from(!d.one_in(12));
        let pairs = 1 + u64::from(d.one_in(3));
        (0..least + d.below(most)).map(|n| {
            let name = if d.one_in(6) { "Long Name Of A State Far Away".to_owned() } else { a_name(d) };
            let art = if has_flags { Some(Art::new(format!("flag-chain/1/p{}", d.below(24)), "GER")) } else { d.one_in(3).then(|| an_art(d)) };
            Person { name, art, paint: (!d.one_in(6)).then(|| a_paint(d)), odd: d.one_in(10), tag: (!d.one_in(4)).then(|| format!("T{side}{}", n / pairs)), partners: d.below(5) }
        }).collect()
    };
    let (left, right) = (people(d, 'l'), people(d, 'r'));
    let parts = (0..if d.one_in(2) { d.below(7) } else { 0 }).map(|n| {
        let name = a_name(d);
        let name = if d.one_in(9) { a_text(d, &name) } else { plain(&name) };
        (format!("q{n}"), name, (!d.one_in(7)).then(|| a_paint(d)), d.one_in(4).then(|| an_art(d)))
    }).collect();
    World { form, format: a_format(d), most: [3, 40, 9_000, 4_000_000][d.below(4) as usize], left, right, parts, seed: d.next(), turns: None }
}
#[derive(Clone)]
struct Chosen {
    top: Option<u32>,
    hidden: Vec<Arc<str>>,
    follows: u64,
    totals: bool,
    gone: u64,
    drilled: Option<String>,
    repainted: bool,
}
fn a_choice(d: &mut Draws, w: &World) -> Chosen {
    let hidden = if d.one_in(4) { w.parts.iter().filter(|_| d.one_in(3)).map(|p| arc(&p.0)).collect() } else { Vec::new() };
    Chosen { top: d.one_in(3).then(|| 1 + d.below(8) as u32), hidden, follows: d.below(12), totals: d.one_in(2), gone: d.below(14), drilled: None, repainted: false }
}
fn a_model(d: &mut Draws, w: &World, c: &Chosen, hour: i32) -> FlowModel {
    let scale = if w.format == Format::Integer { 0 } else { 2 };
    let mut o = Draws::new(&w.seed.to_string());
    let mut b = if w.form == Form::Centred { FlowBuilder::centred(hour, "Amount", w.format.clone()) } else { FlowBuilder::bipartite(hour, "Amount", w.format.clone()) };
    if !o.one_in(5) { b.headers("Senders", "Receivers"); }
    if o.one_in(2) { b.unit(["Tonnes", "Per Day"][o.below(2) as usize]); }
    if o.one_in(3) { b.others("Other Country", "Other Countries"); }
    if o.one_in(3) { b.joiner(" \u{d7} "); }
    if o.one_in(2) { b.none("No Trade At This Date"); }
    if o.one_in(3) { b.verbs("Exported", "Imported"); }
    if o.one_in(3) { b.tint(Tint::Sender); }
    if o.one_in(3) { b.total_label("Everything"); }
    let at = [LegendAt::Top, LegendAt::Bottom, LegendAt::Side][o.below(3) as usize];
    b.legend(at, !o.one_in(6));
    if o.one_in(5) { b.foot(Value::known(fixed(12_345, 0)), Value::known(fixed(23, 0)), Format::Integer); }
    if let Some(top) = c.top { b.top(top); }
    b.hidden(c.hidden.clone());
    for (key, name, paint, art) in &w.parts {
        b.part(key, name.clone(), if c.repainted { Some(Paint::Series(7)) } else { *paint });
        if let Some(art) = art { b.part_art(key, art.clone()); }
    }
    let mark = if c.drilled.is_some() { "in " } else { "" };
    let trail: Vec<Opened> = c.drilled.iter().map(|of| an_into(of)).collect();
    let open: Vec<(Arc<str>, Opened)> = (0..3).map(|n| arc(&format!("{mark}l{n}"))).chain([arc(&format!("{mark}r1"))]).map(|key| (key.clone(), an_into(&key))).collect();
    if o.one_in(2) { b.drill(Drillable { trail, parts: open, share: None, held: Vec::new(), moved: None }); }
    let mut nodes = 0;
    let mut person = |d: &mut Draws, b: &mut FlowBuilder, key: &str, side: Side, own: &Person| {
        nodes += 1;
        let mut own_draws = turned(&w.turns, w.seed, nodes as usize % TURNS);
        let d = own_draws.as_mut().unwrap_or(d);
        let name = if own.odd { a_text(d, &own.name) } else { plain(&own.name) };
        let mut who = Who::new(name);
        if let Some(paint) = own.paint { who = who.paint(paint); }
        if let Some(art) = &own.art { who = who.art(art.clone()); }
        let mut node = b.node(key, side, who);
        if c.totals && side != Side::Centre && !d.one_in(4) { node = node.total(a_figure(d, w.most * 2, scale, false)); }
        if nodes == c.follows { node = node.held(); }
        if let Some(tag) = &own.tag { node = node.country(plain(tag)); }
        if d.one_in(5) { node.unaccounted("Sent By Nobody"); }
    };
    let keys = |side: char, all: &[Person]| -> Vec<String> { (0..all.len()).map(|n| format!("{mark}{side}{n}")).collect() };
    let (left, right) = (keys('l', &w.left), keys('r', &w.right));
    let is_gone = |n: usize| n as u64 == c.gone;
    for (n, own) in w.left.iter().enumerate().filter(|x| !is_gone(x.0)) { person(d, &mut b, &left[n], Side::Left, own); }
    let hub = Person { name: "The Hub".to_owned(), art: None, paint: Some(Paint::Series(2)), odd: false, tag: Some("HUB".to_owned()), partners: 0 };
    if w.form == Form::Centred { person(d, &mut b, "hub", Side::Centre, &hub); }
    for (n, own) in w.right.iter().enumerate().filter(|x| !is_gone(x.0 + 3)) { person(d, &mut b, &right[n], Side::Right, own); }
    let mut own_draws = w.turns.as_ref().map(|_| Draws::new(&w.seed.to_string()));
    let d = own_draws.as_mut().unwrap_or(d);
    let mut pairs: Vec<(String, String)> = Vec::new();
    if w.form == Form::Centred {
        for n in 0..left.len() { if !is_gone(n) && !d.one_in(8) { pairs.push((left[n].clone(), "hub".to_owned())) } }
        for n in 0..right.len() { if !is_gone(n + 3) && !d.one_in(8) { pairs.push(("hub".to_owned(), right[n].clone())) } }
    } else {
        for (n, own) in w.left.iter().enumerate().filter(|x| !is_gone(x.0)) {
            for k in 0..right.len().min(1 + own.partners as usize) {
                let to = (n * 3 + k * 5) % right.len();
                let pair = (left[n].clone(), right[to].clone());
                if !is_gone(to + 3) && !d.one_in(6) && !pairs.contains(&pair) { pairs.push(pair) }
            }
        }
    }
    for (n, (from, to)) in pairs.iter().enumerate() {
        let mut own_draws = turned(&w.turns, w.seed, n % TURNS);
        let d = own_draws.as_mut().unwrap_or(&mut *d);
        let mut parts: Vec<(String, Value)> = Vec::new();
        for p in w.parts.iter().filter(|p| !c.hidden.iter().any(|h| **h == *p.0)) {
            if !d.one_in(6) { parts.push((p.0.clone(), a_figure(d, w.most / 3 + 1, scale, false))) }
        }
        let amount = if parts.is_empty() || d.one_in(4) { a_figure(d, w.most, scale, false) } else { Value::sum(parts.iter().map(|x| &x.1)).unwrap() };
        let mut edge = b.edge(from, to, amount);
        for (key, amount) in parts { edge = edge.part(&key, amount); }
    }
    let made = b.build().expect("flows that can be drawn");
    FlowModel::clone(&made)
}
/// So many numbers stand for all nodes and flows that change by themselves.
const TURNS: usize = 40;
pub fn flows(d: &mut Draws, given: &mut Given, out: &mut String) {
    some_flows(d, given, out, false);
}
/// The same, but from hour to hour only a few flows change.
pub fn calm(d: &mut Draws, given: &mut Given, out: &mut String) {
    some_flows(d, given, out, true);
}
fn some_flows(d: &mut Draws, given: &mut Given, out: &mut String, is_calm: bool) {
    crate::drive::survivors(260, d, given, out, |d, given, out| {
        let mut world = a_world(d);
        let few = if is_calm { [0, 1, 1, 3][d.below(4) as usize] } else { 0 };
        if is_calm { world.turns = Some(vec![0; TURNS]); }
        let mut chosen = a_choice(d, &world);
        let around = Around { withheld: Vec::new(), history: false, start: None };
        drive::<Flow>(d, given, out, &around, |d, hour, is_first| {
            if !is_first && d.one_in(if is_calm { 9 } else { 3 }) { chosen = Chosen { drilled: chosen.drilled.clone(), ..a_choice(d, &world) }; }
            if d.one_in(if is_calm { 12 } else { 4 }) { chosen.drilled = if chosen.drilled.is_none() { Some(format!("l{}", d.below(3))) } else { None }; }
            let model = a_model(d, &world, &chosen, hour);
            turn(d, &mut world.turns, few);
            chosen.repainted = d.one_in(6);
            let next = d.one_in(2).then(|| a_model(d, &world, &chosen, hour + 1));
            chosen.repainted = false;
            (model, next)
        });
    });
}
