use crate::drive::{Made, drive};
use crate::fit::a_name;
use crate::given::{Given, arc, reason};
use crate::kit::{a_figure, a_format, a_paint, a_text, cell, fixed, plain};
use crate::marks::an_art;
use crate::p::Draws;
use std::sync::Arc;
use widget_core::body::{Empty, Pick, Set};
use widget_core::legend_at::LegendAt;
use widget_core::model::{Paint, RowKey};
use widget_core::panel::PanelView;
use widget_core::{Art, Format, Panel, TextValue, Tone, Value};
use widget_heat::breakdown::{Breakdown, BreakdownBuilder, BreakdownModel, Detail, DetailCell, DetailColumn, DetailRow, DetailTable, Form, PATH, Pair, Who, child_key, col};

fn put_cell(c: &DetailCell, g: &mut Given) {
    match c {
        DetailCell::Text(x) => { g.word("Words"); g.name(x) }
        DetailCell::Status(x, tone) => { g.word("Status"); g.name(x); g.tone(*tone) }
        DetailCell::Amount(x) => { g.word("Amount"); g.value(x) }
        DetailCell::Figure(x) => { g.word("Figure"); g.value(x) }
        DetailCell::Of(a, b) => { g.word("Of"); g.value(a); g.value(b) }
        DetailCell::Efficiency(x) => { g.word("Efficiency"); g.value(x) }
    }
}
pub fn put_empty(x: &Empty, g: &mut Given) {
    g.word(x.label());
    g.maybe(x.pick(), |g, pick| {
        g.word(&pick.option);
        g.word(match &pick.set { Set::Choice(x) => x, _ => "every" });
        g.word(&pick.label);
    });
}
pub fn put_model(m: &BreakdownModel, g: &mut Given) {
    let (s, t) = (&m.spec.0, &m.rows);
    g.int(m.hour);
    g.word(s.form.view());
    g.word(&s.title);
    g.word(&s.label);
    g.value(&s.whole);
    g.format(&s.format);
    g.text_of(s.unit.as_deref());
    g.flag(s.labels);
    g.flag(s.legend);
    g.word(&s.hierarchy);
    g.word(&s.basis);
    g.text_of(s.count_label.as_deref());
    g.text_of(s.per_unit.as_deref());
    g.maybe(s.empty.as_ref(), |g, x| put_empty(x, g));
    g.all(s.outside.iter(), |g, x| { g.word(&x.name); g.value(&x.value); g.word(&x.unit) });
    g.all(s.details.iter(), |g, (key, x)| {
        g.word(key.as_str());
        match x {
            Detail::Pair(x) => { g.word("Pair"); g.word(&x.left); g.word(&x.right); g.value(&x.taken); g.value(&x.dealt) }
            Detail::Table(x) => {
                g.word("Table");
                g.word(&x.title);
                g.all(x.columns.iter(), |g, x| { g.word(&x.head); g.text_of(x.unit.as_deref()) });
                g.all(x.rows.iter(), |g, x| { g.word(x.key.as_str()); g.all(x.cells.iter(), |g, x| put_cell(x, g)) });
            }
        }
    });
    g.word(&format!("{:?}", s.placed));
    g.all(s.hidden.iter(), |g, x| g.word(x));
    g.all(s.holds.iter(), |g, x| { g.word(&x.option); g.word(&x.why); g.all(x.open.iter(), |g, x| g.word(x.as_str())) });
    g.all(0..t.len(), |g, i| {
        let at = |key: &str| cell(t, i, key);
        g.word(t.rows()[i].key.as_str());
        g.text_of(at(col::PARENT).key().map(RowKey::as_str));
        g.name(at(col::NAME).text().unwrap());
        g.value(at(col::VALUE).value().unwrap());
        g.maybe(at(col::PAINT).paint(), Given::paint);
        g.maybe(at(col::ART).art(), Given::art);
        g.maybe(at(col::COUNT).value(), Given::value);
        g.flag(at(col::COUNTRY).text().and_then(TextValue::text).is_some());
        g.text_of(at(col::TITLE).text().and_then(TextValue::text).map(|x| x.as_str()));
        g.flag(at(col::KIND).int() == Some(1));
        let words = at(col::QUALIFY).text().and_then(TextValue::text).map(|x| x.as_str().to_owned()).unwrap_or_default();
        g.all(words.split(PATH).filter(|x| !x.is_empty()), |g, x| g.word(x));
    });
}
impl Made for Breakdown {
    fn put(model: &BreakdownModel, given: &mut Given) {
        put_model(model, given);
    }
    fn page(d: &mut Draws, given: &mut Given, panel: &mut Panel<Self>) {
        if !d.one_in(7) {
            return;
        }
        let mut saved = panel.drilled().map(|own| own.0).unwrap_or_default();
        if saved.is_empty() || d.one_in(3) {
            let keys: Vec<String> = panel.model().map(|m| m.rows.rows().iter().map(|r| r.key.as_str().to_owned()).collect()).unwrap_or_default();
            saved = Vec::new();
            if !keys.is_empty() && !d.one_in(4) {
                saved.push(format!("r:{}", keys[d.below(keys.len() as u64) as usize]));
                if d.one_in(3) { saved.push("o:3:".to_owned()) }
                if !d.one_in(3) { saved.push("n:The Named".to_owned()) }
            }
        }
        let is_root = d.one_in(2);
        given.word(if is_root { "root" } else { "hold" });
        given.all(saved.iter(), |g, x| g.word(x));
        if is_root { panel.set_root(&saved) } else { panel.hold_drill(&saved) }
    }
}

struct Node {
    key: String,
    parent: Option<usize>,
    name: String,
    odd: bool,
    paint: Option<Paint>,
    art: Option<Art>,
    country: bool,
    title: bool,
    rest: bool,
    qualifiers: Vec<&'static str>,
    size: u64,
    alone: bool,
}
struct World {
    form: Form,
    format: Format,
    most: i64,
    scale: u8,
    signed: bool,
    nodes: Vec<Node>,
    seed: u64,
}
fn a_node(d: &mut Draws, parent: Option<usize>, key: String, flags: bool) -> Node {
    let country = if flags { !d.one_in(8) } else { d.one_in(12) };
    Node {
        key,
        parent,
        name: if d.one_in(9) { "Long Name Of A Part Of It All".to_owned() } else { a_name(d) },
        odd: d.one_in(10),
        paint: d.one_in(2).then(|| a_paint(d)),
        art: if country { Some(Art::new(format!("flag-chain/1/p{}", d.below(24)), "GER")) } else { d.one_in(3).then(|| an_art(d)) },
        country,
        title: d.one_in(4),
        rest: d.one_in(14),
        qualifiers: ["Berlin", "1936", "Army"].into_iter().filter(|_| d.one_in(3)).collect(),
        size: [1, 1, 3, 10, 40][d.below(5) as usize],
        alone: false,
    }
}
fn grow(d: &mut Draws, nodes: &mut Vec<Node>, parent: Option<usize>, depth: u64, flags: bool) {
    let most = if parent.is_none() { [1, 3, 6, 14, 40][d.below(5) as usize] } else { [1, 2, 4, 9, 20][d.below(5) as usize] };
    let least = u64::from(parent.is_some() || !d.one_in(14));
    let count = least + d.below(most);
    for n in 0..count {
        let key = match parent {
            Some(p) => child_key(&nodes[p].key, &format!("k{n}")),
            None => format!("k{n}"),
        };
        let mut node = a_node(d, parent, key, flags);
        node.alone = count == 1 && !d.one_in(4);
        nodes.push(node);
        let at = nodes.len() - 1;
        if depth < 3 && nodes.len() < 160 && d.one_in(3) { grow(d, nodes, Some(at), depth + 1, flags) }
    }
}
fn a_world(d: &mut Draws) -> World {
    let format = a_format(d);
    let mut nodes = Vec::new();
    let flags = d.one_in(3);
    grow(d, &mut nodes, None, 0, flags);
    World { form: [Form::Parts, Form::Ring, Form::Mosaic][d.below(3) as usize], scale: if format == Format::Integer { 0 } else { 2 }, format, most: [30, 400, 90_000, 40_000_000][d.below(4) as usize], signed: d.one_in(8), nodes, seed: d.next() }
}
#[derive(Clone)]
struct Chosen {
    form: Form,
    hidden: Vec<Arc<str>>,
    legend: bool,
    hierarchy: u64,
    basis: u64,
    gone: Option<u64>,
}
fn a_choice(d: &mut Draws, w: &World) -> Chosen {
    let hidden = if d.one_in(4) {
        let mut ids: Vec<Arc<str>> = w.nodes.iter().filter(|n| (n.parent.is_none() || d.one_in(3)) && d.one_in(4)).map(|n| arc(&n.key)).collect();
        if d.one_in(3) { ids.push(arc("@other")) }
        if d.one_in(4) { ids.push(arc("~rest:")) }
        ids
    } else { Vec::new() };
    Chosen { form: if d.one_in(6) { [Form::Parts, Form::Ring, Form::Mosaic][d.below(3) as usize] } else { w.form }, hidden, legend: !d.one_in(3), hierarchy: u64::from(d.one_in(6)), basis: u64::from(d.one_in(6)), gone: d.one_in(4).then(|| d.below(w.nodes.len().max(1) as u64)) }
}
fn details(d: &mut Draws, w: &World, n: u64) -> Vec<Detail> {
    let kind = d.below(5);
    let mut out = Vec::new();
    if kind < 2 { out.push(Detail::Pair(Pair { left: arc("Lost"), right: arc("Dealt"), taken: a_figure(d, w.most, w.scale, false), dealt: a_figure(d, w.most, w.scale, false) })) }
    if kind > 0 { out.push(a_table(d, w, n)) }
    out
}
fn a_table(d: &mut Draws, w: &World, n: u64) -> Detail {
    let mut columns = vec![DetailColumn { head: arc("Name"), unit: None }];
    let kinds: Vec<u64> = (0..d.below(6)).map(|_| d.below(6)).collect();
    for kind in &kinds { columns.push(DetailColumn { head: arc(["Words", "State", "Amount", "Number", "Of All", "Efficiency"][*kind as usize]), unit: d.one_in(4).then(|| arc("km")) }) }
    let most = [3, 12, 40][d.below(3) as usize];
    let rows = (0..d.below(most)).map(|r| {
        let name = a_name(d);
        let mut cells = vec![DetailCell::Text(a_text(d, &name))];
        for kind in &kinds {
            let word = a_name(d);
            cells.push(match kind {
                0 => DetailCell::Text(a_text(d, &word)),
                1 => DetailCell::Status(a_text(d, &word), [Tone::Default, Tone::Accent, Tone::Warning, Tone::Positive, Tone::Negative, Tone::Muted][d.below(6) as usize]),
                2 => DetailCell::Amount(a_figure(d, w.most, w.scale, false)),
                3 => DetailCell::Figure(a_figure(d, 5000, 0, false)),
                4 => DetailCell::Of(a_figure(d, 50, 0, false), a_figure(d, 50, 0, false)),
                _ => DetailCell::Efficiency(a_figure(d, 100, 2, false)),
            });
        }
        DetailRow { key: RowKey::new(format!("d{n}-{r}")), cells }
    }).collect();
    Detail::Table(DetailTable { title: arc(["Divisions", "Ships Lost In It"][d.below(2) as usize]), columns, rows })
}
fn a_model(d: &mut Draws, w: &World, c: &Chosen, hour: i32) -> BreakdownModel {
    let mut o = Draws::new(&w.seed.to_string());
    let mut b = BreakdownBuilder::new(hour, c.form, "Amount", w.format.clone());
    b.title(["Losses", "All Of It"][o.below(2) as usize]);
    if o.one_in(2) { b.unit(["Tonnes", "Men"][o.below(2) as usize]); }
    b.labels(!o.one_in(6)).legend(c.legend).placed([LegendAt::Top, LegendAt::Bottom, LegendAt::Side][o.below(3) as usize]);
    b.hidden(&c.hidden).hierarchy(&format!("h{}", c.hierarchy)).basis(&format!("b{}", c.basis));
    let counts = o.one_in(3);
    if counts { b.count_label("Ships"); if o.one_in(2) { b.per_unit("Each"); } }
    if o.one_in(2) {
        let empty = Empty::new("No Losses Yet");
        b.empty_state(if o.one_in(3) { empty.offering(Some(Pick::new("view", "all", "Show All"))) } else { empty });
    }
    if o.one_in(6) { for n in 0..1 + o.below(2) { b.outside(["Sunk", "In Repair"][n as usize], a_figure(d, 500, 0, false), "Ships"); } }
    if o.one_in(3) { b.hold(widget_core::hold::OptionHold::new("top", "not here", w.nodes.iter().filter(|_| o.one_in(5)).map(|n| RowKey::new(n.key.clone())).collect())); }
    let is_gone = |mut n: usize| loop {
        if c.gone == Some(n as u64) { return true }
        match w.nodes[n].parent { Some(p) => n = p, None => return false }
    };
    let kids: Vec<bool> = (0..w.nodes.len()).map(|n| w.nodes.iter().enumerate().any(|(k, own)| own.parent == Some(n) && !is_gone(k))).collect();
    let mut figures: Vec<Value> = w.nodes.iter().map(|n| {
        let signed = w.signed && d.one_in(3);
        if n.size > 1 && d.one_in(6) { Value::Zero } else { a_figure(d, (w.most / 40).max(1) * n.size as i64, w.scale, signed) }
    }).collect();
    for n in (0..w.nodes.len()).rev() {
        if kids[n] && !w.nodes.iter().enumerate().any(|(k, own)| own.parent == Some(n) && !own.alone && d.below(9 + k as u64) == 0) {
            let own: Vec<&Value> = w.nodes.iter().enumerate().filter(|(k, x)| x.parent == Some(n) && !is_gone(*k)).map(|(k, _)| &figures[k]).collect();
            figures[n] = Value::sum(own).unwrap();
        }
    }
    let tops: Vec<&Value> = w.nodes.iter().enumerate().filter(|(k, x)| x.parent.is_none() && !is_gone(*k)).map(|(k, _)| &figures[k]).collect();
    let sum = Value::sum(tops).unwrap();
    let whole = match d.below(8) {
        0 => a_figure(d, w.most, w.scale, false),
        1 | 2 => sum.measured().and_then(|x| x.checked_add(fixed(w.most / 9, w.scale)).ok()).map_or(sum, Value::known),
        _ => sum,
    };
    b.whole(whole);
    if o.one_in(3) { for detail in details(&mut o, w, 0) { b.detail(None, detail); } }
    for (n, own) in w.nodes.iter().enumerate() {
        if is_gone(n) { continue }
        let who = Who { name: if own.odd { a_text(d, &own.name) } else { plain(&own.name) }, paint: own.paint, art: own.art.clone() };
        let value = figures[n].clone();
        let mut row = match own.parent {
            Some(p) => b.child(&w.nodes[p].key, &own.key[w.nodes[p].key.len() + PATH.len_utf8()..], who, value),
            None => b.part(&own.key, who, value),
        };
        if counts && !d.one_in(6) { row = row.count(a_figure(d, 4000, 0, false)); }
        if own.country { row = row.country("GER"); }
        if own.title { row = row.title("Titled Part"); }
        if own.rest { row = row.rest(); }
        let _ = row.qualify(&own.qualifiers);
        if !kids[n] && o.one_in(6) { for detail in details(&mut o, w, 1 + n as u64) { b.detail(Some(&own.key), detail); } }
    }
    let _ = reason;
    let made = b.build().expect("a breakdown that can be drawn");
    BreakdownModel::clone(&made)
}
pub fn breakdowns(d: &mut Draws, given: &mut Given, out: &mut String) {
    crate::drive::survivors(300, d, given, out, |d, given, out| {
        let world = a_world(d);
        let mut chosen = a_choice(d, &world);
        drive::<Breakdown>(d, given, out, None, |d, hour, is_first| {
            if !is_first && d.one_in(4) { chosen = a_choice(d, &world); }
            let model = a_model(d, &world, &chosen, hour);
            let next = d.one_in(3).then(|| a_model(d, &world, &chosen, hour + 1));
            (model, next)
        });
    });
}
