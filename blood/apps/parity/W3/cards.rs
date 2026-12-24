use crate::bars::{a_figure, a_format, a_text, cell, plain, turn, turned};
use crate::drive::{Around, Made, drive};
use crate::fit::a_name;
use crate::given::{Given, arc};
use crate::marks::an_art;
use crate::meters::{put_row, put_spec};
use crate::p::Draws;
use widget_card::{ArtShape, Card, CardBuilder, CardModel, HeroLook, ItemLook, StateMark, tip};
use widget_core::model::{Cell, Table};
use widget_core::{Art, Format, TextValue, Value};
use widget_data::{Icon, Tone};
use widget_models::card::profile;
use widget_models::meter::{Figure, Who};

fn put_facts(t: &Table, target: &str, g: &mut Given) {
    let own = (0..t.len()).filter(|&i| t.rows()[i].key.as_str().starts_with(&format!("{target}/")) && cell(t, i, tip::TARGET).text().and_then(TextValue::text).is_some_and(|x| x.as_str() == target));
    g.all(own.collect::<Vec<_>>(), |g, i| {
        g.name(cell(t, i, tip::LABEL).text().unwrap());
        g.name(cell(t, i, tip::VALUE).text().unwrap());
        g.word(&format!("{:?}", tip::TONES[cell(t, i, tip::TONE).int().unwrap() as usize]));
    });
}
fn put_state(mark: &Cell, words: &Cell, g: &mut Given) {
    g.maybe(mark.int().zip(words.text()), |g, (mark, words)| { g.word(&format!("{:?}", StateMark::of(mark).unwrap())); g.name(words) });
}
pub fn put_card(m: &CardModel, g: &mut Given) {
    let (s, t, head) = (&m.spec.0, &m.rows, &m.head);
    let none = Value::NotRecorded(crate::given::reason("This reading holds no value for this figure."));
    let gauge = |g: &mut Given, key: &str| {
        let i = m.meters.rows.position(&widget_core::model::RowKey::from(key)).unwrap();
        g.value(cell(&m.meters.rows, i, "value").value().unwrap());
        g.value(cell(&m.meters.rows, i, "max").value().unwrap());
    };
    g.int(m.hour);
    put_spec(&m.meters, g);
    g.word(&s.change);
    g.text_of(s.art.map(|x| format!("{x:?}")).as_deref());
    g.maybe(s.lead_placeholder.as_ref(), Given::art);
    g.flag(s.plate);
    g.text_of(s.empty.as_ref().map(|e| e.label()));
    g.maybe(head.get("flag").art(), Given::art);
    g.maybe(head.get(profile::NAME).text(), |g, name| {
        g.name(name);
        g.maybe(head.get(profile::ART).art(), Given::art);
        g.maybe(head.get(profile::SUB).text(), Given::name);
        g.maybe(head.get("profile.sub.art").art(), Given::art);
        put_state(head.get("profile.state.mark"), head.get(profile::STATE), g);
        g.maybe(head.get(profile::LINE).text(), Given::name);
        g.maybe(head.get("profile.meter").key(), |g, key| {
            let i = m.meters.rows.position(key).unwrap();
            g.word(cell(&m.meters.rows, i, "name").text().and_then(TextValue::text).unwrap().as_str());
            gauge(g, key.as_str());
        });
    });
    g.all(s.heroes.iter(), |g, h| {
        g.word(&h.key);
        g.word(&h.label);
        g.format(&h.format);
        g.value(head.get(&h.key).value().unwrap_or(&none));
        g.maybe(h.change.as_ref(), |g, format| { g.value(head.get(&format!("{}.then", h.key)).value().unwrap_or(&none)); g.format(format) });
        match h.look {
            HeroLook::Reading(icon) => { g.word("Reading"); g.word(icon.name()) }
            look => g.word(&format!("{look:?}")),
        }
        g.maybe(h.art.as_ref(), Given::art);
        put_facts(&m.tips, &tip::hero(&h.key), g);
    });
    let items: Vec<usize> = (0..).map_while(|k| t.column(&format!("item:{k}"))).collect();
    g.all(0..t.len(), |g, i| {
        let at = |key: &str| cell(t, i, key);
        let key = t.rows()[i].key.as_str();
        g.word(key);
        let kind = widget_card::RowKind::of(at("kind").int().unwrap()).unwrap();
        g.word(kind.word());
        match kind {
            widget_card::RowKind::Section => { g.name(at("title").text().unwrap()); g.maybe(at("count").text(), Given::name) }
            widget_card::RowKind::List => { g.all(items.iter().map_while(|&c| t.cell(i, c).text()), Given::name); g.name(at("none").text().unwrap()) }
            widget_card::RowKind::Meter => put_row(&m.meters, g, m.meters.rows.position(at("meter").key().unwrap()).unwrap()),
            widget_card::RowKind::Item => {
                g.name(at("title").text().unwrap());
                g.word(&format!("{:?}", at("look").int().and_then(ItemLook::of).unwrap_or_default()));
                g.maybe(at("sub").text(), Given::name);
                for key in ["sub.art", "flag", "art"] { g.maybe(at(key).art(), Given::art) }
                match at("date") {
                    Cell::Int(hour) => { g.word("hour"); g.int(*hour) }
                    Cell::Text(why) => { g.word("missing"); g.name(why) }
                    _ => g.word("-"),
                }
                g.maybe(at("place").text(), Given::name);
                g.maybe(at("meter").key(), |g, key| gauge(g, key.as_str()));
                g.maybe(at("figure").text(), |g, x| { g.word(at("figure.label").text().and_then(TextValue::text).map_or("Figure", |l| l.as_str())); g.name(x); g.flag(at("figure.led").int() == Some(1)) });
                put_state(at("state.mark"), at("state"), g);
                g.maybe(at("tip").text(), Given::name);
            }
        }
        g.maybe(at("gutter").text(), Given::name);
        g.text_of(at("detail").text().and_then(TextValue::text).map(|x| x.as_str()));
        put_facts(&m.tips, key, g);
    });
}
impl Made for Card {
    fn put(model: &CardModel, given: &mut Given) {
        put_card(model, given);
    }
}

const TONES: [Tone; 3] = [Tone::Default, Tone::Positive, Tone::Warning];
const MARKS: [StateMark; 4] = [StateMark::Running, StateMark::Waiting, StateMark::Done, StateMark::Ended];
const LONG: &str = "Everything that can be said about this, in many words, and once more so that there are several lines of it";
struct Thing {
    name: String,
    art: Art,
    flag: Art,
    own: Art,
    kind: u64,
}
struct World {
    seed: u64,
    format: Format,
    most: i64,
    things: Vec<Thing>,
    heroes: Vec<Thing>,
    turns: Option<Vec<u64>>,
}
fn a_thing(d: &mut Draws, kinds: u64) -> Thing {
    let name = match d.below(8) {
        0 => "Long Name Of A State Far Away And Its Friends".to_owned(),
        1 => "The First Expedition To The Far North Of Lapland".to_owned(),
        _ => a_name(d),
    };
    Thing { name, art: an_art(d), flag: Art::new(format!("flag-chain/1/p{}", d.below(24)), "GER"), own: an_art(d), kind: d.below(kinds) }
}
fn a_world(d: &mut Draws) -> World {
    let count = [0, 3, 8, 30][d.below(4) as usize];
    let most = [0, 1, 3, 6][d.below(4) as usize];
    World { seed: d.next(), format: a_format(d), most: [3, 40, 9_000, 4_000_000][d.below(4) as usize], things: (0..d.below(count + 1)).map(|_| a_thing(d, 12)).collect(), heroes: (0..d.below(most + 1)).map(|_| a_thing(d, 4)).collect(), turns: None }
}
fn a_model(d: &mut Draws, w: &World, gone: u64, hour: i32) -> CardModel {
    // The head is one of the rows that change now and then.
    let mut own_draws = turned(&w.turns, w.seed, 0);
    let d = own_draws.as_mut().unwrap_or(d);
    let mut o = Draws::new(&w.seed.to_string());
    let scale = if w.format == Format::Integer { 0 } else { 2 };
    let mut b = CardBuilder::new(hour, "Progress", w.format.clone());
    if o.one_in(2) { b.art_shape([ArtShape::Icon, ArtShape::Square, ArtShape::Wide, ArtShape::Portrait][o.below(4) as usize]); }
    if o.one_in(3) { b.lead_placeholder(an_art(&mut o)); }
    if o.one_in(3) { b.plated_art(); }
    if o.one_in(3) { b.empty("Nothing To See"); }
    if o.one_in(3) { b.meter_figure(Figure::OfMax); }
    if o.one_in(5) { b.flag(an_art(&mut o)); }
    if o.one_in(3) {
        let who = a_thing(&mut o, 4);
        let mut p = b.profile(a_text(d, &who.name));
        if o.one_in(2) { p = p.art(who.art); }
        if o.one_in(2) { p = p.sub(a_text(d, "Field Marshal of the north")); }
        if o.one_in(3) { p = p.sub_flag(who.flag); }
        if o.one_in(2) { p = p.state(MARKS[who.kind as usize], a_text(d, "Wounded")); }
        if o.one_in(2) { p = p.line(a_text(d, "Won 12 of 15 battles")); }
        if o.one_in(2) { let _ = p.meter("Experience", a_figure(d, w.most, scale, false), a_figure(d, w.most, scale, false)); }
    }
    let is_skills = o.one_in(3);
    for (n, own) in w.heroes.iter().enumerate() {
        let format = if o.one_in(3) { a_format(&mut o) } else { w.format.clone() };
        let mut h = b.hero(&format!("h{n}"), &own.name, format, a_figure(d, w.most, scale, false));
        let look = if is_skills { [HeroLook::Skill, HeroLook::Skill, HeroLook::Skill, HeroLook::Badge][own.kind as usize] } else { [HeroLook::Figure, HeroLook::Figure, HeroLook::Reading(Icon::ALL[o.below(100) as usize]), HeroLook::Reading(Icon::ALL[3])][own.kind as usize] };
        h = h.look(look);
        if o.one_in(3) { h = h.art(own.art.clone()); }
        if o.one_in(2) { h = h.change(a_figure(d, w.most, scale, false)); }
        if o.one_in(3) { for label in ["Speed", "Weather"] { h = h.tip_row(a_text(d, label), a_text(d, "very much"), TONES[d.below(3) as usize]); } }
    }
    let [arts, flags, owns, subs, dates, places, meters, figures, states, notes, facts, details] = std::array::from_fn(|_| o.one_in(2));
    let [sections, leads, tiles, gutters, one_day, led, missing_days, one_figure, ticks] = std::array::from_fn(|_| o.one_in(3));
    let per = 2 + o.below(6) as usize;
    let mixed = o.one_in(3);
    let day = if w.turns.is_some() { hour - 60_700_000 } else { d.below(900) as i32 };
    for (n, own) in w.things.iter().enumerate() {
        if n as u64 == gone { continue }
        let mut own_draws = turned(&w.turns, w.seed, n);
        let d = own_draws.as_mut().unwrap_or(&mut *d);
        let hour = if w.turns.is_some() && !one_day { 60_700_000 } else { hour };
        if sections && n % per == 0 {
            let section = b.section(&format!("s{n}"), a_text(d, "A Heading"));
            if d.one_in(2) { section.tally(a_text(d, "12")); }
        }
        let key = format!("r{n}");
        let gutter = if gutters && !d.one_in(4) { Some(a_text(d, ["North", "Of the south"][n % 2])) } else { None };
        if mixed && own.kind == 0 {
            let items = (0..d.below(9)).map(|_| { let x = a_name(d); a_text(d, &x) }).collect();
            b.list(&key, gutter, items, a_text(d, "Nobody"));
            continue;
        }
        if mixed && own.kind < 4 {
            let who = Who { name: plain(&own.name), art: flags.then(|| own.flag.clone()) };
            let mut row = b.meter(&key, gutter, who, a_figure(d, w.most, scale, false), a_figure(d, w.most, scale, false));
            if subs { row = row.sub(a_text(d, "What it is about")); }
            if notes { row = row.note(a_text(d, "Since the first of May")); }
            if ticks { row = row.threshold(a_figure(d, w.most, scale, false), Some(a_text(d, "Half"))); }
            if facts { let _ = row.fact("Speed", a_text(d, "very much")); }
            continue;
        }
        let name = if leads && n == 0 && d.one_in(3) { "Another Thing" } else { &own.name };
        let mut x = b.item(&key, if own.kind == 5 { a_text(d, name) } else { plain(name) });
        if leads && n == 0 { x = x.look(ItemLook::Lead) } else if tiles && own.kind > 6 { x = x.look(if own.kind > 9 { ItemLook::Mark } else { ItemLook::Tile }) }
        if arts && !d.one_in(9) { x = x.art(own.art.clone()); }
        if flags && own.kind != 7 { x = x.flag(own.flag.clone()); }
        if subs && own.kind != 8 { let said = [LONG, "In the north", "Air", "What it is about"][own.kind as usize % 4]; x = x.sub(a_text(d, said)); }
        if owns && own.kind != 9 { x = x.sub_flag(own.own.clone()); }
        if dates { x = if missing_days && own.kind % 3 == 0 { x.date_not_recorded(crate::given::reason("no day")) } else if one_day { x.date(hour - day) } else { x.date(hour - d.below(9000) as i32) }; }
        if places && !d.one_in(4) { x = x.place(a_text(d, "Paris")); }
        if meters && own.kind != 10 { x = x.meter(a_figure(d, w.most, scale, false), a_figure(d, w.most, scale, false)); }
        if figures {
            let label = if own.kind == 11 { "Other" } else { "Cost" };
            let said = if one_figure { plain("120") } else { let n = d.below(5000).to_string(); a_text(d, &n) };
            x = if led { x.figure_led(label, said) } else { x.figure(label, said) };
        }
        if states && !d.one_in(4) { let k = d.below(4) as usize; x = x.state(MARKS[k], a_text(d, ["Running", "Waits for something", "Done", "Ended"][k])); }
        if notes && own.kind % 2 == 0 { x = x.tip(a_text(d, LONG)); }
        if details { x = x.detail(["army", "battle"][n % 2]); }
        if facts { let _ = x.tip_row(a_text(d, "Weather"), a_text(d, "very much"), TONES[d.below(3) as usize]); }
    }
    let made = b.build().expect("a card that can be drawn");
    let mut m = CardModel::clone(&made);
    if o.one_in(3) { m.spec.0.change = arc("in 7 days"); }
    m
}
pub fn cards(d: &mut Draws, given: &mut Given, out: &mut String) {
    some_cards(d, given, out, false);
}
/// The same, but from hour to hour only a few rows change.
pub fn calm(d: &mut Draws, given: &mut Given, out: &mut String) {
    some_cards(d, given, out, true);
}
fn some_cards(d: &mut Draws, given: &mut Given, out: &mut String, is_calm: bool) {
    crate::drive::survivors(260, d, given, out, |d, given, out| {
        let mut world = a_world(d);
        let few = if is_calm { [0, 1, 1, 3][d.below(4) as usize] } else { 0 };
        if is_calm { world.turns = Some(vec![0; world.things.len().max(1)]); }
        let mut gone = d.below(12);
        let around = Around { withheld: if d.one_in(3) { vec!["army"] } else { vec!["battle"] }, history: false, start: None };
        drive::<Card>(d, given, out, &around, |d, hour, _| {
            if d.one_in(if is_calm { 9 } else { 3 }) { gone = d.below(12); }
            let model = a_model(d, &world, gone, hour);
            turn(d, &mut world.turns, few);
            let next = d.one_in(2).then(|| a_model(d, &world, gone, hour + 1));
            (model, next)
        });
    });
}
