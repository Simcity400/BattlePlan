use crate::breakdowns::put_empty;
use crate::drive::{Made, drive};
use crate::fit::a_name;
use crate::given::{Given, arc, reason};
use crate::kit::{a_figure, a_format, a_paint, a_text, cell, fixed, plain, put_category, put_scale};
use crate::marks::an_art;
use crate::p::Draws;
use std::sync::Arc;
use widget_core::drill::{Drillable, Into as Opened};
use widget_core::legend_at::LegendAt;
use widget_core::{Art, Panel, TextValue, Value};
use widget_heat::{Category, Gap, HeatLanes, LaneHead, LanesBuilder, LanesModel, Ramp, Scale, Tile};
use widget_models::heat::lanes_model::col;

fn put_tile(x: &Tile, g: &mut Given) {
    match x {
        Tile::Level(v) => { g.word("Level"); g.value(v) }
        Tile::Category(k) => { g.word("Category"); g.word(k) }
        Tile::Parts(parts) => { g.word("Parts"); g.all(parts.iter(), |g, (k, v)| { g.word(k); g.value(v) }) }
    }
}
pub fn put_model(m: &LanesModel, g: &mut Given) {
    let (s, t) = (&m.spec.0, &m.lanes);
    g.int(m.hour);
    put_scale(&s.scale, g);
    g.all(s.categories.iter(), |g, x| put_category(x, g));
    g.int(s.start);
    g.int(s.end);
    g.all(s.gaps.iter(), |g, x| { g.int(x.first); g.int(x.last) });
    g.maybe(s.empty.as_ref(), |g, x| put_empty(x, g));
    g.word(&format!("{:?}", s.legend));
    g.maybe(s.ends.as_ref(), |g, x| { g.word(&x.0); g.word(&x.1) });
    g.maybe(s.drill.as_ref(), Given::drill);
    g.all(s.hidden.iter(), |g, x| g.word(x));
    g.text_of(s.scores.as_deref());
    g.maybe(s.ships.as_ref(), |g, x| { g.value(&x.0); g.value(&x.1) });
    g.all(0..t.len(), |g, i| {
        let key = &t.rows()[i].key;
        g.word(key.as_str());
        g.name(cell(t, i, col::NAME).text().unwrap());
        g.maybe(cell(t, i, col::ART).art(), Given::art);
        g.flag(cell(t, i, col::SECTION).text().is_some());
        g.all(m.runs.rows().filter_map(|r| r.cells.first()).filter(|r| r.lane == *key), |g, r| { g.int(r.start); g.maybe(r.end, |g, x| g.int(x)); put_tile(&r.tile, g) });
        g.all(m.scores.rows().filter_map(|r| r.cells.first()).filter(|r| r.lane == *key), |g, r| { g.int(r.start); g.maybe(r.end, |g, x| g.int(x)); g.value(&r.friendly); g.value(&r.enemy) });
    });
}
impl Made for HeatLanes {
    fn put(model: &LanesModel, given: &mut Given) {
        put_model(model, given);
    }
    fn page(d: &mut Draws, given: &mut Given, panel: &mut Panel<Self>) {
        if !d.one_in(9) {
            return;
        }
        let saved: Vec<String> = if d.one_in(3) { Vec::new() } else { vec![format!("l{}", d.below(4)), "n:Saved Name".to_owned()] };
        let is_root = d.one_in(2);
        given.word(if is_root { "root" } else { "hold" });
        given.all(saved.iter(), |g, x| g.word(x));
        if is_root { panel.set_root(&saved) } else { panel.hold_drill(&saved) }
    }
}

struct Stretch {
    start: i32,
    end: i32,
    tile: Tile,
    counts: (Value, Value),
}
struct Row {
    key: String,
    name: TextValue,
    art: Option<Art>,
    section: Option<String>,
    all: Vec<Stretch>,
}
struct World {
    scale: Scale,
    categories: Vec<Category>,
    rows: Vec<Row>,
    start: i32,
    long: i32,
    gaps: Vec<Gap>,
    seed: u64,
}
pub fn a_category(d: &mut Draws, n: u64) -> Category {
    let name = if d.one_in(6) { "Long Name Of A Category".to_owned() } else { match a_name(d) { name if name.trim().is_empty() => "Named".to_owned(), name => name } };
    let mut own = if d.one_in(3) { Category::on_ramp(&format!("c{n}"), &name, [Ramp::Sequential, Ramp::Diverging, Ramp::Status][d.below(3) as usize], fixed(d.below(101) as i64, 2)) } else { Category::new(&format!("c{n}"), &name, d.one_in(2).then(|| a_paint(d))) };
    if d.one_in(3) { own = own.shortened("Srt"); }
    if d.one_in(4) { own.art = Some(an_art(d)); }
    own
}
pub fn a_scale(d: &mut Draws, most: i64) -> Scale {
    let format = a_format(d);
    let mut scale = match d.below(4) {
        0 | 1 => Scale::sequential(format),
        2 => Scale::diverging(format),
        _ => Scale::status(format),
    };
    let is_diverging = scale.ramp == Ramp::Diverging;
    if d.one_in(3) { let low = if is_diverging || d.one_in(4) { -most } else { 0 }; scale = scale.fixed(fixed(low, 2), fixed(most, 2)); }
    if is_diverging && d.one_in(3) { scale = scale.around(fixed(most / 5, 2)); }
    if d.one_in(5) { scale = scale.reversed(); }
    if d.one_in(2) { scale = scale.unit(["Divisions", "Supply"][d.below(2) as usize]); }
    scale
}
pub fn admitted(scale: &Scale, value: Value) -> Value {
    if scale.admits(&value).is_ok() { value } else { Value::Zero }
}
fn a_tile(d: &mut Draws, kind: u64, scale: &Scale, categories: &[Category], most: i64) -> Tile {
    let named = |d: &mut Draws| categories[d.below(categories.len() as u64) as usize].key.clone();
    match if kind == 3 { d.below(3) } else { kind } {
        1 if !categories.is_empty() => Tile::Category(named(d)),
        2 if !categories.is_empty() => {
            let mut left = 100i64;
            let mut parts: Vec<(Arc<str>, Value)> = Vec::new();
            for own in categories {
                if d.one_in(3) { continue }
                let share = d.below(left as u64 + 1) as i64;
                left -= share;
                parts.push((own.key.clone(), match d.below(9) { 0 => Value::NotRecorded(reason("lost")), 1 => Value::Zero, _ => Value::known(fixed(share, 2)) }));
            }
            Tile::Parts(parts.into())
        }
        _ => {
            let signed = scale.ramp != Ramp::Sequential;
            let own = a_figure(d, most, 2, signed);
            Tile::Level(admitted(scale, own))
        }
    }
}
fn a_world(d: &mut Draws, hour: i32) -> World {
    let most = [100, 2000, 90_000, 40_000_000][d.below(4) as usize];
    let scale = a_scale(d, most);
    let kind = d.below(4);
    let categories: Vec<Category> = (0..if kind == 0 && d.one_in(2) { 0 } else { 1 + d.below(7) }).map(|n| a_category(d, n)).collect();
    let start = hour - [0, 30, 700, 9000, 40_000][d.below(5) as usize];
    let mut rows = Vec::new();
    let count = [0, 1, 3, 9, 30][d.below(5) as usize];
    let flags = d.one_in(2);
    for n in 0..count {
        let name = if d.one_in(7) { "Long Name Of A Lane In It".to_owned() } else { a_name(d) };
        if d.one_in(7) {
            rows.push(Row { key: format!("s{n}"), name: plain("Heading"), art: None, section: Some(if name.trim().is_empty() { "Named".to_owned() } else { name }), all: Vec::new() });
            continue;
        }
        let long = [3, 60, 900, 12_000][d.below(4) as usize];
        let mut at = start + if d.one_in(2) { 0 } else { d.below(long) as i32 };
        let mut all = Vec::new();
        let is_scored = !d.one_in(4);
        while at < hour + 45_000 && all.len() < 60 {
            let end = at + d.below(long) as i32;
            all.push(Stretch { start: at, end, tile: a_tile(d, kind, &scale, &categories, most), counts: if is_scored { (a_figure(d, 400, 0, false), a_figure(d, 400, 0, false)) } else { (Value::Zero, Value::Zero) } });
            at = end + 1 + if d.one_in(3) { d.below(long) as i32 } else { 0 };
        }
        rows.push(Row { key: format!("l{n}"), name: if d.one_in(5) { a_text(d, &name) } else { plain(&name) }, art: if flags { Some(Art::new(format!("flag-chain/1/p{}", d.below(24)), "GER")) } else { d.one_in(5).then(|| an_art(d)) }, section: None, all });
    }
    let mut gaps = Vec::new();
    let mut at = start;
    for _ in 0..d.below(4) {
        at += d.below(9000) as i32;
        let long = [4, 300, 4000][d.below(3) as usize];
        let last = at + d.below(long) as i32;
        gaps.push(Gap { first: at, last, kind: widget_core::model::Darkness::Gap, reason: reason("not recorded") });
        at = last + 2;
    }
    World { scale, categories, rows, start, long: [0, 100, 60_000][d.below(3) as usize], gaps, seed: d.next() }
}
#[derive(Clone)]
struct Chosen {
    hidden: Vec<Arc<str>>,
    gone: Option<u64>,
    turned: u64,
    drilled: Option<String>,
}
fn a_choice(d: &mut Draws, w: &World) -> Chosen {
    let hidden = if d.one_in(3) { w.categories.iter().filter(|_| d.one_in(3)).map(|c| c.key.clone()).collect() } else { Vec::new() };
    Chosen { hidden, gone: d.one_in(4).then(|| d.below(30)), turned: if d.one_in(4) { d.below(30) } else { 0 }, drilled: None }
}
fn an_into(id: &str) -> Opened {
    Opened { ids: vec![arc(id)], name: arc(&format!("name {id}")), title: arc(&format!("title {id}")), view: None }
}
fn a_model(w: &World, c: &Chosen, hour: i32) -> LanesModel {
    let mut o = Draws::new(&w.seed.to_string());
    let end = if w.long == 0 { hour } else { (w.start + w.long).max(hour) };
    let mut b = LanesBuilder::new(hour, (w.start, end), w.scale.clone());
    for own in &w.categories { b.category(own.clone()); }
    for own in &w.gaps {
        if own.first <= end { b.gap(own.first, own.last.min(end), own.kind, own.reason.clone()); }
    }
    if o.one_in(2) { b.empty("No Lanes Chosen"); }
    b.legend([LegendAt::Top, LegendAt::Bottom, LegendAt::Side][o.below(3) as usize]);
    if o.one_in(3) { b.ends("Lost", "Held"); }
    b.hidden(&c.hidden);
    let is_opened = c.drilled.is_some();
    let scored = o.one_in(2);
    if scored { b.scored("Ships Sunk"); }
    if is_opened && o.one_in(2) { b.ships(Value::known(fixed(o.below(90) as i64, 0)), Value::known(fixed(o.below(90) as i64, 0))); }
    if is_opened || o.one_in(2) {
        let parts = if is_opened { Vec::new() } else { w.rows.iter().filter(|r| r.section.is_none() && !o.one_in(4)).map(|r| (arc(&r.key), an_into(&r.key))).collect() };
        b.drill(Drillable { trail: c.drilled.iter().map(|x| an_into(x)).collect(), parts, share: None, held: Vec::new(), moved: None });
    }
    let mut rows: Vec<(usize, &Row)> = w.rows.iter().enumerate().filter(|(n, r)| c.gone != Some(*n as u64) && c.drilled.as_ref().is_none_or(|x| r.key == *x)).collect();
    if !rows.is_empty() { let turned = c.turned as usize % rows.len(); rows.rotate_left(turned); }
    let mut runs = Vec::new();
    for (_, own) in rows {
        if let Some(label) = &own.section { b.section(&own.key, label); continue }
        let mut head = LaneHead::new(own.name.clone());
        if let Some(art) = &own.art { head = head.art(art.clone()); }
        b.lane(&own.key, head);
        for run in &own.all { if run.start <= hour { runs.push((run.start, &own.key, run)); } }
    }
    runs.sort_by_key(|x| x.0);
    for (start, lane, run) in runs {
        let end = (run.end <= hour).then_some(run.end);
        b.run(lane, start, end, run.tile.clone());
        if scored && (is_opened || start % 5 != 0) { b.score(lane, start, end, run.counts.0.clone(), run.counts.1.clone()); }
    }
    let made = b.build().expect("lanes that can be drawn");
    LanesModel::clone(&made)
}
pub fn lanes(d: &mut Draws, given: &mut Given, out: &mut String) {
    crate::drive::survivors(300, d, given, out, |d, given, out| {
        let mut world: Option<(World, Chosen)> = None;
        drive::<HeatLanes>(d, given, out, None, |d, hour, is_first| {
            let (w, chosen) = world.get_or_insert_with(|| { let w = a_world(d, hour); let c = a_choice(d, &w); (w, c) });
            if !is_first && d.one_in(4) { *chosen = Chosen { drilled: chosen.drilled.clone(), ..a_choice(d, w) }; }
            if d.one_in(5) {
                let lanes: Vec<&Row> = w.rows.iter().filter(|r| r.section.is_none()).collect();
                chosen.drilled = if chosen.drilled.is_none() && !lanes.is_empty() { Some(lanes[d.below(lanes.len() as u64) as usize].key.clone()) } else { None };
                chosen.gone = None;
            }
            let model = a_model(w, chosen, hour);
            let next = d.one_in(2).then(|| a_model(w, chosen, hour + 1));
            (model, next)
        });
    });
}
pub fn held(d: &mut Draws, given: &mut Given, out: &mut String) {
    crate::drive::DRAGS.store(true, std::sync::atomic::Ordering::Relaxed);
    lanes(d, given, out);
    crate::drive::DRAGS.store(false, std::sync::atomic::Ordering::Relaxed);
}
