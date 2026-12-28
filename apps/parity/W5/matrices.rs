use crate::breakdowns::put_empty;
use crate::drive::{Made, drive};
use crate::fit::a_name;
use crate::given::{Given, reason};
use crate::kit::{a_figure, a_format, a_text, fixed, plain, put_category, put_scale};
use crate::lanes::{a_category, a_scale, admitted};
use crate::marks::an_art;
use crate::p::Draws;
use std::collections::HashMap;
use std::sync::Arc;
use widget_core::body::{Empty, Pick};
use widget_core::legend_at::LegendAt;
use widget_core::tooltip::Pair;
use widget_core::{Art, Format, Panel, TextValue, Value};
use widget_heat::{Category, Entry, Head, HeatMatrix, MatrixBuilder, MatrixModel, Part, Ramp, Scale, TipFact};
use widget_models::heat::matrix_model::{MCell, col};

fn put_entry(x: &Entry, g: &mut Given) {
    match x {
        Entry::Value(v) => { g.word("Figure"); g.value(v) }
        Entry::Word(w) => { g.word("Word"); g.word(w) }
        Entry::Category(k) => { g.word("Category"); g.word(k) }
    }
}
fn put_fact(x: &TipFact, g: &mut Given) {
    match x {
        TipFact::Text { label, text } => { g.word("Text"); g.word(label); g.name(text) }
        TipFact::Figure { label, value, format } => { g.word("Figure"); g.word(label); g.value(value); g.format(format) }
        TipFact::Said(label) => { g.word("Said"); g.word(label) }
    }
}
pub fn put_model(m: &MatrixModel, g: &mut Given) {
    let (s, columns, rows) = (&m.spec.0, &m.columns, &m.rows);
    g.int(m.hour);
    put_scale(&s.scale, g);
    g.maybe(s.margin.as_ref(), |g, x| { g.word(&x.header); g.format(&x.format); g.text_of(x.rest.as_deref()) });
    g.all(s.categories.iter(), |g, x| put_category(x, g));
    g.maybe(s.empty.as_ref(), |g, x| put_empty(x, g));
    g.word(&format!("{:?}", s.legend));
    g.maybe(s.drill.as_ref(), |g, x| { g.word(&x.title); g.word(&x.noun); g.word(&x.unit) });
    g.text_of(s.figure.as_deref());
    g.all(s.hidden.iter(), |g, x| g.word(x));
    g.text_of(s.followed.as_ref().map(|x| x.as_str()));
    g.maybe(s.axes.as_ref(), |g, x| { g.word(&x.rows); g.word(&x.columns) });
    g.maybe(s.chosen, |g, x| g.int(x));
    g.all(0..columns.len(), |g, i| {
        let at = |key: &str| columns.cell(i, columns.column(key).unwrap());
        g.word(columns.rows()[i].key.as_str());
        g.name(at(col::NAME).text().unwrap());
        g.maybe(at(col::ART).art(), Given::art);
        g.text_of(at(col::SHORT).text().and_then(TextValue::text).map(|x| x.as_str()));
    });
    g.all(0..rows.len(), |g, i| {
        let whole = |key: &str| rows.get(i, rows.column(key).unwrap()).unwrap();
        let at = |key: &str| whole(key).base();
        g.word(rows.rows()[i].key.as_str());
        g.name(at(col::NAME).text().unwrap());
        g.maybe(at(col::ART).art(), Given::art);
        g.text_of(at(col::SHORT).text().and_then(TextValue::text).map(|x| x.as_str()));
        g.maybe(at(col::TRAILING).text(), Given::name);
        g.maybe(at(col::MARGIN).value(), Given::value);
        g.maybe(at(col::CAP).value(), Given::value);
        put_entry(whole(col::ABSENT).entry().unwrap(), g);
        let (cells, facts, parts) = (whole(col::CELLS).entries(), whole(col::FACTS).facts(), whole(col::PARTS).parts());
        let held: Vec<usize> = (0..columns.len()).filter(|c| {
            let key = &columns.rows()[*c].key.0;
            cells.iter().any(|x| x.0 == *key) || facts.iter().any(|x| x.0 == *key) || parts.iter().any(|x| x.0 == *key)
        }).collect();
        g.all(held, |g, c| {
            let key = &columns.rows()[c].key.0;
            g.len(c);
            g.maybe(cells.iter().find(|x| x.0 == *key), |g, x| put_entry(&x.1, g));
            g.all(facts.iter().filter(|x| x.0 == *key).flat_map(|x| x.1.iter()), |g, x| put_fact(x, g));
            g.all(parts.iter().filter(|x| x.0 == *key).flat_map(|x| x.1.iter()), |g, x| { g.word(&x.key); g.name(&x.name); g.value(&x.value) });
        });
        g.maybe(at(col::TIE).value(), Given::value);
    });
}
impl Made for HeatMatrix {
    fn put(model: &MatrixModel, given: &mut Given) {
        put_model(model, given);
    }
    fn page(d: &mut Draws, given: &mut Given, panel: &mut Panel<Self>) {
        if !d.one_in(9) || panel.model().is_none_or(|m| m.spec.0.drill.is_none()) {
            return;
        }
        let mut cells: Vec<(String, String)> = Vec::new();
        if let Some(m) = panel.model() {
            for r in m.rows.rows() {
                for x in r.cells.iter().flat_map(MCell::parts) { cells.push((r.key.as_str().to_owned(), x.0.to_string())) }
                if d.one_in(20) { if let Some(c) = m.columns.rows().first() { cells.push((r.key.as_str().to_owned(), c.key.as_str().to_owned())) } }
            }
        }
        if cells.is_empty() || d.one_in(8) { cells = vec![("gone#4".to_owned(), "lost".to_owned())] }
        let own = &cells[d.below(cells.len() as u64) as usize];
        let saved = vec![format!("r:{}", own.0), format!("c:{}", own.1), "n:Saved Name".to_owned()];
        given.word("root");
        given.all(saved.iter(), |g, x| g.word(x));
        panel.set_root(&saved);
    }
}

struct Named {
    key: String,
    name: TextValue,
    art: Option<Art>,
    short: Option<String>,
}
struct Cell {
    entry: Option<Entry>,
    facts: Vec<TipFact>,
    parts: Vec<Part>,
}
struct World {
    scale: Scale,
    most: i64,
    kind: u64,
    categories: Vec<Category>,
    rows: Vec<Named>,
    columns: Vec<Named>,
    cells: HashMap<(usize, usize), Cell>,
    drills: bool,
    seed: u64,
}
fn an_entry(d: &mut Draws, kind: u64, scale: &Scale, categories: &[Category], most: i64) -> Entry {
    match if kind == 3 { d.below(3) } else { kind } {
        1 => Entry::word(["At War", "Allies", "A Longer Word In It"][d.below(3) as usize]),
        2 if !categories.is_empty() => Entry::category(&categories[d.below(categories.len() as u64) as usize].key),
        _ => { let own = a_figure(d, most, 2, scale.ramp != Ramp::Sequential); Entry::value(admitted(scale, own)) }
    }
}
fn a_named(d: &mut Draws, key: String, flags: bool) -> Named {
    let name = if d.one_in(9) { "Long Name Of A Country In It".to_owned() } else { a_name(d) };
    Named { key, name: if d.one_in(9) { a_text(d, &name) } else { plain(&name) }, art: if flags { Some(Art::new(format!("flag-chain/1/p{}", d.below(24)), "GER")) } else { d.one_in(5).then(|| an_art(d)) }, short: d.one_in(2).then(|| ["GER", "ENG", "SOV", "Ta"][d.below(4) as usize].to_owned()) }
}
fn a_world(d: &mut Draws, opens: bool) -> World {
    let most = [100, 2000, 90_000, 40_000_000][d.below(4) as usize];
    let scale = a_scale(d, most);
    let kind = [0, 0, 0, 1, 2, 3][d.below(6) as usize];
    let categories: Vec<Category> = (0..if kind == 0 && d.one_in(2) { 0 } else { 1 + d.below(7) }).map(|n| a_category(d, n)).collect();
    let count = if opens { 2 + d.below(6) } else { [0, 1, 4, 9, 14, 30][d.below(6) as usize] };
    let flags = !d.one_in(3);
    let rows: Vec<Named> = (0..count).map(|n| { let key = if d.one_in(12) { format!("k{n}#{}", d.below(9)) } else { format!("k{n}") }; a_named(d, key, flags) }).collect();
    let is_same = !opens && !d.one_in(4);
    let columns: Vec<Named> = if is_same {
        rows.iter().map(|x| Named { key: x.key.clone(), name: x.name.clone(), art: x.art.clone(), short: x.short.clone() }).collect()
    } else { (0..if opens { 6 + d.below(25) } else { [0, 1, 5, 12, 24][d.below(5) as usize] }).map(|n| { let key = if d.one_in(4) { format!("k{n}") } else { format!("m{n}") }; a_named(d, key, flags) }).collect() };
    let drills = opens || d.one_in(2);
    let sparse = if opens { 1 } else { 1 + d.below(5) };
    let mut cells = HashMap::new();
    for r in 0..rows.len() {
        for c in 0..columns.len() {
            if !d.one_in(sparse) { continue }
            let entry = (!d.one_in(9)).then(|| an_entry(d, kind, &scale, &categories, most));
            let mut facts = Vec::new();
            if d.one_in(4) {
                for _ in 0..1 + d.below(3) {
                    facts.push(match d.below(4) {
                        0 => TipFact::Said("Said Of It".into()),
                        1 => TipFact::Figure { label: "Divisions".into(), value: a_figure(d, 400, 0, false), format: Format::Integer },
                        2 => { let words = a_name(d); let text = match categories.first() { Some(own) if d.one_in(3) => plain(&own.label), _ => a_text(d, &words) }; TipFact::Text { label: "State".into(), text } }
                        _ => {
                            let of = |x: &Named| x.name.text().map(|x| x.as_str().to_owned()).unwrap_or_default();
                            let pair = Pair { from: of(&columns[c]).into(), to: of(&rows[r]).into() };
                            TipFact::Text { label: pair.words().into(), text: plain("Back") }
                        }
                    });
                }
            }
            let parts = if drills && (opens || d.one_in(3)) {
                (0..1 + d.below(6)).map(|n| { let words = a_name(d); Part { key: format!("p{n}").into(), name: a_text(d, &words), value: a_figure(d, most / 3 + 1, 2, false) } }).collect()
            } else { Vec::new() };
            cells.insert((r, c), Cell { entry, facts, parts });
        }
    }
    World { scale, most, kind, categories, rows, columns, cells, drills, seed: d.next() }
}
#[derive(Clone)]
struct Chosen {
    hidden: Vec<Arc<str>>,
    gone: Option<u64>,
    followed: Option<String>,
    top: Option<u32>,
}
fn a_choice(d: &mut Draws, w: &World) -> Chosen {
    let hidden = if d.one_in(3) { w.categories.iter().filter(|_| d.one_in(3)).map(|c| c.key.clone()).collect() } else { Vec::new() };
    let followed = if d.one_in(3) && !w.rows.is_empty() { Some(w.rows[d.below(w.rows.len() as u64) as usize].key.clone()) } else { None };
    Chosen { hidden, gone: d.one_in(4).then(|| d.below(w.rows.len().max(1) as u64)), followed, top: d.one_in(3).then(|| d.below(16) as u32) }
}
fn a_head(x: &Named) -> Head {
    let mut head = Head::new(x.name.clone());
    if let Some(art) = &x.art { head = head.art(art.clone()); }
    if let Some(short) = &x.short { head = head.short(short); }
    head
}
fn a_model(d: &mut Draws, w: &World, c: &Chosen, hour: i32) -> MatrixModel {
    let mut o = Draws::new(&w.seed.to_string());
    let mut b = MatrixBuilder::new(hour, w.scale.clone());
    for own in &w.categories { b.category(own.clone()); }
    let margin = o.below(4);
    let format = a_format(&mut o);
    if margin == 1 { b.margin("Total", format); } else if margin > 1 { b.total("Total", format, "Rest"); }
    if o.one_in(2) {
        let empty = Empty::new("No Wars Yet");
        b.empty_state(if o.one_in(3) { empty.offering(Some(Pick::new("top", "all", "Show All"))) } else { empty });
    }
    b.legend([LegendAt::Top, LegendAt::Bottom, LegendAt::Side][o.below(3) as usize]);
    if w.drills { b.drill("What It Is Made Of", "Divisions", "Men"); }
    if o.one_in(3) { b.figure("{row} Gives {column}"); }
    b.hidden(&c.hidden);
    if let Some(key) = &c.followed { b.follow(key); }
    if o.one_in(3) { b.axes("Giver", "Taker"); }
    if let Some(top) = c.top { b.chosen(top); }
    let is_gone = |x: &Named| c.gone.is_some_and(|n| w.rows[n as usize % w.rows.len()].key == x.key);
    let columns: Vec<usize> = (0..w.columns.len()).filter(|n| w.rows.is_empty() || !is_gone(&w.columns[*n])).collect();
    for n in &columns { b.column(&w.columns[*n].key, a_head(&w.columns[*n])); }
    let has_ties = o.one_in(2);
    let mut rows: Vec<(usize, u64, u64)> = (0..w.rows.len()).filter(|n| !is_gone(&w.rows[*n])).map(|n| (n, o.below(6), d.below(100))).collect();
    if has_ties { rows.sort_by_key(|x| (std::cmp::Reverse(x.1), x.2)); } else if o.one_in(3) { rows.sort_by_key(|x| x.2); }
    let has_words = o.one_in(5);
    for (n, tie, _) in rows {
        let own = &w.rows[n];
        let mut row = b.row(&own.key, a_head(own));
        let rest = match o.below(4) {
            0 => Entry::value(Value::Zero),
            1 => Entry::value(Value::NotRecorded(reason("not recorded"))),
            2 => Entry::value(Value::NotApplicable(reason("nothing"))),
            _ => an_entry(&mut o, w.kind, &w.scale, &w.categories, w.most),
        };
        let rest = match rest { Entry::Value(v) => Entry::value(admitted(&w.scale, v)), rest => rest };
        row = row.absent(rest);
        if margin > 0 && !o.one_in(9) { row = row.margin(a_figure(d, w.most, 2, false)); }
        if margin > 0 && o.one_in(4) { row = row.cap(a_figure(d, w.most, 2, false)); }
        if margin > 0 && (has_words || o.one_in(12)) { let words = a_text(&mut o, "Unknown"); row = row.trailing(words); }
        if has_ties { row = row.tie(Value::known(fixed(tie as i64, 0))); }
        for k in &columns {
            let Some(cell) = w.cells.get(&(n, *k)) else { continue };
            let key = &w.columns[*k].key;
            if let Some(entry) = &cell.entry { row = row.cell(key, if d.one_in(5) { an_entry(d, w.kind, &w.scale, &w.categories, w.most) } else { entry.clone() }); }
            for fact in &cell.facts {
                row = match fact {
                    TipFact::Text { label, text } => row.fact(key, label, text.clone()),
                    TipFact::Figure { label, value, format } => row.fact_value(key, label, value.clone(), format.clone()),
                    TipFact::Said(label) => row.said(key, label),
                };
            }
            if !cell.parts.is_empty() && !d.one_in(12) { row = row.parts(key, cell.parts.clone()); }
        }
        let _ = row;
    }
    let made = b.build().expect("a matrix that can be drawn");
    MatrixModel::clone(&made)
}
pub fn matrices(d: &mut Draws, given: &mut Given, out: &mut String) {
    all(d, given, out, 300, false);
}
pub fn cells(d: &mut Draws, given: &mut Given, out: &mut String) {
    crate::drive::WALKS.store(true, std::sync::atomic::Ordering::Relaxed);
    all(d, given, out, 200, true);
    crate::drive::WALKS.store(false, std::sync::atomic::Ordering::Relaxed);
}
fn all(d: &mut Draws, given: &mut Given, out: &mut String, count: usize, opens: bool) {
    crate::drive::survivors(count, d, given, out, |d, given, out| {
        let world = a_world(d, opens);
        let mut chosen = a_choice(d, &world);
        drive::<HeatMatrix>(d, given, out, None, |d, hour, is_first| {
            if !is_first && d.one_in(4) { chosen = a_choice(d, &world); }
            let model = a_model(d, &world, &chosen, hour);
            let next = d.one_in(2).then(|| a_model(d, &world, &chosen, hour + 1));
            (model, next)
        });
    });
}
pub fn held(d: &mut Draws, given: &mut Given, out: &mut String) {
    crate::drive::DRAGS.store(true, std::sync::atomic::Ordering::Relaxed);
    matrices(d, given, out);
    crate::drive::DRAGS.store(false, std::sync::atomic::Ordering::Relaxed);
}
