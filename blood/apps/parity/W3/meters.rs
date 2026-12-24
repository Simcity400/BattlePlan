use crate::bars::{a_figure, a_format, a_text, cell, plain, turn, turned};
use crate::drive::{Around, Made, drive};
use crate::fit::a_name;
use crate::given::Given;
use crate::marks::an_art;
use crate::p::Draws;
use widget_card::meter::Meters;
use widget_core::model::{Cell, RowKey};
use widget_core::{Art, Format, TextValue, Value};
use widget_models::meter::{Figure, Height, Media, MeterBuilder, MeterModel, Who, col};

pub fn put_model(m: &MeterModel, g: &mut Given) {
    g.int(m.hour);
    put_spec(m, g);
    g.all(0..m.rows.len(), |g, i| put_row(m, g, i));
}
pub fn put_spec(m: &MeterModel, g: &mut Given) {
    let (s, t) = (&m.spec.0, &m.rows);
    let column = |key: &str| t.column(key).map(|c| &t.columns()[c]);
    g.word(&column(col::VALUE).unwrap().label);
    g.format(&column(col::VALUE).unwrap().format);
    g.word(&column(col::MAX).unwrap().label);
    g.word(&column("note").unwrap().label);
    g.word(column("chip").map_or("Detail", |c| &c.label));
    g.flag(s.figure == Figure::OfMax);
    g.flag(s.media == Media::Picture);
    g.flag(s.height == Height::Compact);
    g.flag(s.ends);
    g.all(s.collapsed.iter(), |g, k| g.word(k.as_str()));
    g.text_of(s.empty.as_ref().map(|e| e.label()));
}
pub fn put_row(m: &MeterModel, g: &mut Given, i: usize) {
    let t = &m.rows;
    let facts: Vec<usize> = (0..).map_while(|k| t.column(&col::fact(k))).collect();
    let at = |key: &str| cell(t, i, key);
    g.word(t.rows()[i].key.as_str());
    g.name(at(col::NAME).text().unwrap());
    g.maybe(at(col::ART).art(), Given::art);
    if !matches!(at(col::SECTION), Cell::Empty) {
        g.word("heading");
        for key in [col::COUNT, col::CAPTION] { g.maybe(at(key).text(), Given::name) }
    } else if let Some(line) = at(col::LINE).key() {
        g.word("chip");
        g.word(line.as_str());
        g.name(at("chip").text().unwrap());
    } else {
        g.word("meter");
        g.value(at(col::VALUE).value().unwrap());
        g.value(at(col::MAX).value().unwrap());
        g.all((0..).map_while(|k| Some((at(&col::tick(k)).value()?.clone(), at(&col::tick_label(k)).text().cloned()))), |g, (v, label)| { g.value(&v); g.maybe(label.as_ref(), Given::name) });
    }
    g.maybe(at(col::PAIR).text(), |g, x| { g.name(x); g.maybe(at("pair.art").art(), Given::art) });
    for key in [col::SUB, "note", "note:short"] { g.maybe(at(key).text(), Given::name) }
    g.text_of(at(col::ACTION).text().and_then(TextValue::text).map(|x| x.as_str()));
    g.all(facts.iter().filter_map(|&c| Some((&t.columns()[c].label, t.cell(i, c).text()?))), |g, (label, x)| { g.word(label); g.name(x) });
}
impl Made for Meters {
    fn put(model: &MeterModel, given: &mut Given) {
        put_model(model, given);
    }
}

struct Person {
    name: String,
    art: Option<Art>,
    other: String,
    other_art: Option<Art>,
    odd: bool,
    line: u64,
}
struct World {
    format: Format,
    most: i64,
    people: Vec<Person>,
    sections: bool,
    chips: bool,
    pairs: bool,
    seed: u64,
    turns: Option<Vec<u64>>,
}
fn a_world(d: &mut Draws) -> World {
    let has_flags = d.one_in(2);
    let most = [3, 8, 30][d.below(3) as usize];
    let art = |d: &mut Draws| if has_flags { Some(Art::new(format!("flag-chain/1/p{}", d.below(24)), "GER")) } else { d.one_in(2).then(|| an_art(d)) };
    let people = (0..d.below(most + 1)).map(|n| {
        let name = if d.one_in(6) { "Long Name Of A State Far Away".to_owned() } else { a_name(d) };
        let (first, second) = (art(d), art(d));
        Person { name, art: first, other: a_name(d), other_art: second, odd: d.one_in(9), line: n / (1 + d.below(5)) }
    }).collect();
    World { format: a_format(d), most: [3, 40, 9_000, 4_000_000][d.below(4) as usize], people, sections: d.one_in(2), chips: d.one_in(4), pairs: d.one_in(3), seed: d.next(), turns: None }
}
fn a_model(d: &mut Draws, w: &World, gone: u64, hour: i32) -> MeterModel {
    let mut o = Draws::new(&w.seed.to_string());
    let scale = if w.format == Format::Integer { 0 } else { 2 };
    let mut b = MeterBuilder::new(hour, "Progress", w.format.clone());
    if o.one_in(2) { b.figure(Figure::OfMax); }
    if o.one_in(3) { b.pictures(); }
    if o.one_in(4) { b.compact(); }
    if o.one_in(3) { b.ends(); }
    if o.one_in(3) { b.empty("Nothing To See"); }
    if o.one_in(3) { b.max_label("Needed"); }
    if o.one_in(3) { b.note_label("Since"); }
    if o.one_in(3) { b.chip_label("Until"); }
    let (subs, notes, shorts, ticks, facts, folds) = (o.one_in(2), o.one_in(2), o.one_in(2), o.one_in(2), o.one_in(3), o.one_in(3));
    let one_end = o.one_in(2).then(|| if o.one_in(3) { widget_core::Value::known(crate::bars::fixed(100, 0)) } else { a_figure(&mut o, w.most, scale, false) });
    let is_brief = if w.turns.is_some() { w.seed % 2 == 0 } else { d.one_in(2) };
    for (n, own) in w.people.iter().enumerate() {
        if n as u64 == gone { continue }
        let mut own_draws = turned(&w.turns, w.seed, n);
        let d = own_draws.as_mut().unwrap_or(&mut *d);
        if w.sections && n % 4 == 0 {
            let mut section = b.section(&format!("s{n}"), a_text(d, "A Heading"));
            if d.one_in(2) { section = section.count(a_text(d, "12")); }
            if d.one_in(3) { section.caption(a_text(d, "Of all that there are")); }
        }
        let name = if own.odd { a_text(d, &own.name) } else { plain(&own.name) };
        let who = Who { name, art: own.art.clone() };
        let target = Who { name: plain(&own.other), art: own.other_art.clone() };
        let key = format!("m{n}");
        let mut row = if w.chips && n % 7 != 6 {
            let said = a_text(d, "1 May 1940");
            b.chip(&format!("line{}", own.line), &key, who, target, said)
        } else {
            let (value, max) = if d.one_in(12) { let none = || Value::NotApplicable(crate::given::reason("no track")); (none(), none()) } else { (a_figure(d, w.most, scale, false), one_end.clone().unwrap_or_else(|| a_figure(d, w.most, scale, false))) };
            let mut row = if w.pairs { b.pair(&key, who, target, value, max) } else { b.meter(&key, who, value, max) };
            if subs && !d.one_in(3) { row = row.sub(a_text(d, "What it is about")); }
            if ticks { for _ in 0..d.below(4) { let label = d.one_in(2).then(|| a_text(d, "Half")); row = row.threshold(a_figure(d, w.most, scale, false), label); } }
            row
        };
        if notes && !d.one_in(4) { let said = if is_brief { "Now" } else { ["Since the first of May", "Now"][d.below(2) as usize] }; row = row.note(a_text(d, said)); }
        if notes && shorts && !d.one_in(3) { row = row.short_note(a_text(d, "1 May")); }
        if d.one_in(4) { row = row.detail(["army", "battle"][d.below(2) as usize]); }
        if facts { for label in ["Speed", "Weather"] { if d.one_in(2) { row = row.fact(label, a_text(d, "very much")); } } }
    }
    let made = b.build().expect("meters that can be drawn");
    let mut m = MeterModel::clone(&made);
    if folds { m.spec.0.collapsed = vec![RowKey::from("s0"), RowKey::from("s4")]; }
    m
}
pub fn meters(d: &mut Draws, given: &mut Given, out: &mut String) {
    some_meters(d, given, out, false);
}
/// The same, but from hour to hour only a few rows change.
pub fn calm(d: &mut Draws, given: &mut Given, out: &mut String) {
    some_meters(d, given, out, true);
}
fn some_meters(d: &mut Draws, given: &mut Given, out: &mut String, is_calm: bool) {
    crate::drive::survivors(260, d, given, out, |d, given, out| {
        let mut world = a_world(d);
        let few = if is_calm { [0, 1, 1, 3][d.below(4) as usize] } else { 0 };
        if is_calm && !world.people.is_empty() { world.turns = Some(vec![0; world.people.len()]); }
        let mut gone = d.below(12);
        let around = Around { withheld: if d.one_in(3) { vec!["army"] } else { vec!["battle"] }, history: false, start: None };
        drive::<Meters>(d, given, out, &around, |d, hour, _| {
            if d.one_in(if is_calm { 9 } else { 3 }) { gone = d.below(12); }
            let model = a_model(d, &world, gone, hour);
            turn(d, &mut world.turns, few);
            let next = d.one_in(2).then(|| a_model(d, &world, gone, hour + 1));
            (model, next)
        });
    });
}
