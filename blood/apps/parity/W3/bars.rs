use crate::drive::{Around, Made, drive};
use crate::fit::a_name;
use crate::given::{Given, arc, reason};
use crate::marks::an_art;
use crate::p::Draws;
use std::fmt::Write as _;
use std::sync::Arc;
use widget_bars::{AxisChoice, Bars, BarsBuilder, BarsModel, Bind, BindError, BuildError, Form, Head, Measure, PartSpec, Parts, Population, RatioTone, Readout, Who, col, project_population};
use widget_core::drill::{Drillable, Into as Opened};
use widget_core::frame::{Lead, Phrase, Total};
use widget_core::legend_at::LegendAt;
use widget_core::model::{Cell, Column, Paint, Refusal, RowKey, Table};
use widget_core::value::{Direction, Reason, Text};
use widget_core::{Art, Fixed, Format, TextValue, Value};

pub fn fixed(units: i64, scale: u8) -> Fixed {
    Fixed::new(i128::from(units), scale).unwrap()
}
pub fn a_text(d: &mut Draws, words: &str) -> TextValue {
    match d.below(12) {
        0 => TextValue::NotRecorded(reason("no name")),
        1 => TextValue::NotApplicable(reason("none")),
        2 => TextValue::Pending(reason("soon")),
        _ => plain(words),
    }
}
pub fn plain(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason("blank")), TextValue::Known)
}
pub fn a_figure(d: &mut Draws, most: i64, scale: u8, signed: bool) -> Value {
    let least = if signed { -most } else { 0 };
    let units = least + d.below((most - least + 1) as u64) as i64;
    let x = fixed(units, scale);
    match d.below(16) {
        0 => Value::NotRecorded(reason("lost")),
        1 => Value::NotApplicable(reason("nothing")),
        2 => Value::Pending(reason("later")),
        3 => Value::Partial { value: x, reason: reason("some"), bound: widget_core::Bound::AtLeast },
        4 => Value::Partial { value: x, reason: reason("half"), bound: widget_core::Bound::Partial },
        5 | 6 => Value::Zero,
        _ => Value::known(x),
    }
}
pub fn a_paint(d: &mut Draws) -> Paint {
    if d.one_in(2) { Paint::Series(d.below(9) as u8) } else { Paint::rgb([d.below(256) as u8, d.below(256) as u8, d.below(256) as u8]) }
}
pub fn a_format(d: &mut Draws) -> Format {
    match d.below(7) {
        0..=2 => Format::Integer,
        3 => Format::Decimal1,
        4 => Format::Amount,
        5 => Format::WholePercent,
        _ => Format::Number(widget_core::format::NumberFormat { decimals: d.below(3) as u8, fixed: d.one_in(2), signed: d.one_in(4), percent: widget_core::format::Percent::No, unit: d.one_in(3).then(|| arc("km")) }),
    }
}
pub fn an_into(id: &str) -> Opened {
    let view = id.ends_with('1').then(|| widget_core::drill::Sibling { hour: id.starts_with('p').then_some(60_000_000), ..widget_core::drill::Sibling::new("over-time", &[("who", id)]) });
    Opened { ids: vec![arc(id)], name: arc(&format!("name {id}")), title: arc(&format!("title {id}")), view }
}

pub fn put_phrase(g: &mut Given, p: &Phrase) {
    match p {
        Phrase::Words(w) => { g.word("Words"); g.word(w) }
        Phrase::Ranked { lead, by } => {
            g.word("Ranked");
            g.word(&match lead { None => "-".to_owned(), Some(Lead::Chosen) => "chosen".to_owned(), Some(Lead::Top(n)) => n.to_string() });
            g.text_of(by.as_deref());
        }
        Phrase::ShareOf(w) => { g.word("ShareOf"); g.word(w) }
        Phrase::Count(_) => panic!("no count is drawn"),
    }
}
pub fn put_drill(g: &mut Given, x: &Drillable) {
    g.all(x.trail.iter(), Given::into_drill);
    g.all(x.parts.iter(), |g, (k, i)| { g.word(k); g.into_drill(i) });
}
pub fn put_total(g: &mut Given, x: &Total) {
    g.value(&x.value);
    g.format(&x.format);
    g.text_of(x.unit.as_deref());
}
pub fn cell<'a>(t: &'a Table, i: usize, key: &str) -> &'a Cell {
    static EMPTY: Cell = Cell::Empty;
    t.column(key).map_or(&EMPTY, |c| t.cell(i, c))
}
pub fn label(t: &Table, key: &str) -> String {
    t.column(key).map_or(String::new(), |c| t.columns()[c].label.to_string())
}
pub fn format_at(t: &Table, key: &str) -> Format {
    t.column(key).map_or(Format::Integer, |c| t.columns()[c].format.clone())
}
pub fn put_model(m: &BarsModel, g: &mut Given) {
    let (s, t) = (&m.spec.0, &m.rows);
    g.int(m.hour);
    g.word(&format!("{:?}", s.form));
    let is_shares = matches!(s.form, Form::Shares | Form::Stacked);
    let main = match s.form { Form::Shares | Form::Stacked => col::WHOLE, Form::Paired | Form::StackedPair => col::LEFT, _ => col::VALUE };
    g.word(&if main == col::LEFT { String::new() } else { label(t, main) });
    g.format(&format_at(t, main));
    let (a, b) = if s.form == Form::Net { (col::IN, col::OUT) } else { (col::LEFT, col::RIGHT) };
    g.word(&label(t, a));
    g.word(&label(t, b));
    g.format(&if s.form == Form::Net { format_at(t, a) } else { Format::Integer });
    let parts: Vec<usize> = t.columns().iter().enumerate().filter(|(_, c)| c.key.starts_with(col::PART)).map(|(i, _)| i).collect();
    g.all(parts.iter(), |g, &c| {
        let column = &t.columns()[c];
        g.word(&column.key);
        g.word(&column.label);
        g.maybe(column.paint, Given::paint);
        g.flag(s.hatched.contains(&column.key));
    });
    g.word(&format!("{:?}", s.axis));
    g.maybe(s.scale_max, Given::fixed);
    g.text_of(s.unit.as_deref());
    g.maybe(s.caption.as_ref(), Given::name);
    g.text_of(s.caption_right.as_deref());
    g.maybe(s.caption_flag.as_ref(), Given::art);
    g.text_of(s.readout_header.as_deref());
    g.flag(is_shares && t.column(col::READOUT_NOTE).is_some());
    g.word(&label(t, col::STATUS));
    g.flag(s.ranks);
    g.flag(s.require_names);
    g.maybe(s.top, |g, n| g.int(n));
    g.text_of(s.followed.as_ref().map(RowKey::as_str));
    g.flag(s.emphasis);
    g.flag(s.cues);
    g.text_of(s.unranked.as_deref());
    g.text_of(s.unsplit.as_deref());
    g.text_of(s.empty.as_ref().map(|e| e.label()));
    g.all(s.warnings.iter(), |g, w| g.word(w));
    g.flag(s.counts);
    g.flag(s.segment_labels);
    g.text_of(s.name_header.as_deref());
    g.maybe(s.bar_header.as_ref(), |g, h| { g.word(&h.0); g.word(&h.1) });
    g.maybe(s.ratio, |g, r| g.int(r.1));
    g.maybe(s.order, |g, h| g.word(&format!("{h:?}")));
    g.all(s.foot.iter(), put_phrase);
    g.flag(s.balance);
    g.maybe(s.sample, |g, x| { g.word(x.label); g.word(x.singular); g.word(x.plural) });
    g.flag(s.tracks);
    g.maybe(s.drill.as_ref(), put_drill);
    g.maybe(s.total.as_ref(), put_total);
    g.word(&format!("{:?}", s.legend));
    g.all(s.pair_legend.iter().flatten(), |g, x| { g.word(x.0); g.word(x.1) });
    g.all(s.hidden.iter(), |g, x| g.word(x));
    g.all(s.named_parts.iter(), |g, x| g.word(x));
    g.flag(s.own_parts);
    g.all(s.part_art.iter(), |g, x| { g.word(&x.0); g.art(&x.1) });
    g.maybe(s.counted, |g, x| { g.int(x.0); g.int(x.1) });
    g.all(0..t.len(), |g, i| {
        let at = |key: &str| cell(t, i, key);
        g.word(t.rows()[i].key.as_str());
        g.flag(!matches!(at(col::SECTION), Cell::Empty));
        g.name(at(col::NAME).text().unwrap());
        g.maybe(at(col::PAINT).paint(), Given::paint);
        g.maybe(at(col::ART).art(), Given::art);
        g.maybe(at(col::OPP_ART).art().filter(|_| s.form == Form::Race), Given::art);
        for key in [col::ACTION, col::COUNTRY, col::SHORT] { g.text_of(at(key).text().and_then(TextValue::text).map(|x| x.as_str())) }
        g.maybe(at(col::RANK).int(), |g, n| g.int(n));
        for key in [col::STATUS, col::READOUT, col::READOUT_NOTE, col::SHORTFALL, col::CAPTION] { g.maybe(at(key).text(), Given::name) }
        for key in [if is_shares { col::WHOLE } else { col::VALUE }, col::TARGET, col::LEFT, col::RIGHT, col::IN, col::OUT] { g.maybe(at(key).value(), Given::value) }
        g.maybe(at(col::OPP_VALUE).value(), |g, v| {
            g.word(at(col::OPP).key().unwrap().as_str());
            g.name(at(col::OPP_NAME).text().unwrap());
            g.maybe(at(col::OPP_PAINT).paint(), Given::paint);
            g.maybe(at(col::OPP_ART).art(), Given::art);
            g.value(v);
        });
        g.all(parts.iter(), |g, &c| g.maybe(t.cell(i, c).value(), Given::value));
        let facts: Vec<usize> = t.columns().iter().enumerate().filter(|&(c, column)| column.key.starts_with(col::FACT) && !matches!(t.cell(i, c), Cell::Empty)).map(|(c, _)| c).collect();
        g.all(facts, |g, c| {
            g.word(&t.columns()[c].label);
            match t.cell(i, c) {
                Cell::Text(x) => { g.word("text"); g.name(x) }
                Cell::Value(v) => { g.word("figure"); g.value(v); g.format(&t.columns()[c].format) }
                _ => panic!("no other fact"),
            }
        });
    });
}
impl Made for Bars {
    fn put(model: &BarsModel, given: &mut Given) {
        put_model(model, given);
    }
}

struct Name {
    key: String,
    name: String,
    art: Option<Art>,
    paint: Option<Paint>,
    odd: bool,
    tag: Option<&'static str>,
    short: bool,
    detail: Option<&'static str>,
    pair: Art,
}
struct World {
    form: Form,
    format: Format,
    most: i64,
    names: Vec<Name>,
    parts: Vec<PartSpec>,
    seed: u64,
    /// Where hours are like each other: a number for each row that is another one when the row changes.
    turns: Option<Vec<u64>>,
}
fn a_world(d: &mut Draws) -> World {
    let form = [Form::Race, Form::Race, Form::Race, Form::Shares, Form::Shares, Form::Stacked, Form::Paired, Form::Paired, Form::StackedPair, Form::Split, Form::Net][d.below(11) as usize];
    let has_flags = d.one_in(2);
    let most = [6, 14, 40][d.below(3) as usize];
    let count = 1 + d.below(most);
    let names = (0..count).map(|n| {
        let name = if d.one_in(6) { "Long Name Of A State \u{2192} Another One".to_owned() } else { a_name(d) };
        let art = if has_flags { Some(Art::new(format!("flag-chain/1/p{}", d.below(24)), "GER")) } else { d.one_in(3).then(|| an_art(d)) };
        Name { key: format!("k{n}"), name, art, paint: (!d.one_in(8)).then(|| a_paint(d)), odd: d.one_in(9), tag: d.one_in(3).then(|| ["GER", "SOV", ""][d.below(3) as usize]), short: d.one_in(5), detail: d.one_in(6).then(|| ["army", "battle"][d.below(2) as usize]), pair: an_art(d) }
    }).collect();
    let slashed = d.one_in(3);
    let parts = (0..d.below(12)).map(|n| {
        let key = if slashed && n % 3 > 0 { format!("q{}/{n}", n / 3) } else if slashed { format!("q{}", n / 3) } else { format!("q{n}") };
        let part = PartSpec::new(key.as_str(), a_name(d).as_str(), a_paint(d));
        if d.one_in(6) { part.hatched() } else { part }
    }).collect();
    World { form, format: a_format(d), most: [3, 40, 9_000, 4_000_000][d.below(4) as usize], names, parts, seed: d.next(), turns: None }
}
/// Where hours are like each other: what is drawn for a row, the same until its number in `turns` changes.
pub fn turned(turns: &Option<Vec<u64>>, seed: u64, n: usize) -> Option<Draws> {
    turns.as_ref().map(|turns| Draws::new(&format!("{seed} {n} {}", turns[n])))
}
/// Changes a few rows.
pub fn turn(d: &mut Draws, turns: &mut Option<Vec<u64>>, few: u64) {
    let Some(turns) = turns else { return };
    for _ in 0..few { let at = d.below(turns.len() as u64) as usize; turns[at] += 1; }
}
fn a_readout(d: &mut Draws, notes: bool) -> Readout {
    let words = ["12 of 40", "Rifles / Tanks / Aircraft", "1,234"][d.below(3) as usize];
    Readout { primary: a_text(d, words), note: (notes && d.one_in(2)).then(|| a_text(d, "(3.5)")), shortfall: (notes && d.one_in(3)).then(|| a_text(d, "-7")) }
}
fn who(d: &mut Draws, own: &Name) -> Who {
    let name = if own.odd { a_text(d, &own.name) } else { plain(&own.name) };
    let who = match own.paint { Some(paint) => Who::new(name, paint), None => Who::unpainted(name) };
    match &own.art { Some(art) => who.art(art.clone()), None => who }
}
static SAMPLE: widget_core::tooltip::SampleCount = widget_core::tooltip::SampleCount { label: "Battles", singular: "Battle", plural: "Battles" };
enum Told {
    Text(TextValue),
    Figure(Value, Format),
}
/// What a view says of a row, in the order in which it says it.
type Facts = Vec<(&'static str, Told)>;
#[derive(Clone)]
struct Chosen {
    sort: Option<Direction>,
    ranks: bool,
    readouts: bool,
    notes: bool,
    targets: bool,
    pairs: bool,
    sections: bool,
    status: bool,
    facts: bool,
    gone: u64,
    hidden: Vec<Arc<str>>,
    top: Option<u32>,
    follows: Option<u64>,
    drilled: Option<String>,
    split: bool,
    mixed: bool,
}
fn a_choice(d: &mut Draws, w: &World) -> Chosen {
    let hidden = if d.one_in(4) { w.parts.iter().map(|p| arc(&format!("part:{}", p.key))).chain([arc("@other")]).filter(|_| d.one_in(4)).collect() } else { Vec::new() };
    let sort = d.one_in(2).then(|| if d.one_in(4) { Direction::Ascending } else { Direction::Descending });
    let follows = d.one_in(3).then(|| d.below(w.names.len() as u64 + 1));
    let top = d.one_in(4).then(|| 1 + d.below(12) as u32);
    Chosen { sort, ranks: d.one_in(2), readouts: d.one_in(2), notes: d.one_in(2), targets: d.one_in(3), pairs: d.one_in(5), sections: d.one_in(6), status: d.one_in(6), facts: d.one_in(3), gone: d.below(12), hidden, top, follows, drilled: None, split: d.one_in(2), mixed: false }
}
fn parts_of(w: &World, c: &Chosen) -> Vec<PartSpec> {
    match &c.drilled {
        Some(of) => w.parts.iter().filter(|p| p.key.starts_with(&format!("{of}/"))).cloned().collect(),
        None => w.parts.iter().filter(|p| !p.key.contains('/')).cloned().collect(),
    }
}
fn a_builder(d: &mut Draws, w: &World, c: &Chosen, hour: i32) -> (BarsBuilder, Vec<Facts>) {
    let format = w.format.clone();
    let scale = if format == Format::Integer { 0 } else { 2 };
    let parts = parts_of(w, c);
    let mut told: Vec<Facts> = Vec::new();
    let is_shares = matches!(w.form, Form::Shares | Form::Stacked);
    let mut b = match w.form {
        Form::Race if c.split => BarsBuilder::race_with_parts(hour, "Losses", format.clone(), &parts),
        Form::Race => BarsBuilder::race(hour, "Losses", format.clone()),
        Form::Shares => BarsBuilder::shares(hour, "All", format.clone(), &parts),
        Form::Stacked => BarsBuilder::stacked(hour, "All", format.clone(), &parts),
        Form::Paired => BarsBuilder::butterfly(hour, "Own Losses", "Enemy Losses", format.clone()),
        Form::StackedPair => BarsBuilder::stacked_pair(hour, "Now", "Before", format.clone()),
        Form::Split => BarsBuilder::opponents(hour, "Strength", format.clone()),
        Form::Net => BarsBuilder::net(hour, "Net", format.clone(), ("In", "Out"), Format::Integer),
    };
    if c.status { b.status("Status"); }
    if c.notes && is_shares { b.noted(); }
    let of_parts = |d: &mut Draws| -> Vec<(Arc<str>, Value)> { parts.iter().map(|p| (p.key.clone(), a_figure(d, w.most / 4 + 1, scale, false))).collect() };
    for (n, name) in w.names.iter().enumerate() {
        if c.gone == n as u64 { continue }
        let mut own = turned(&w.turns, w.seed, n);
        let d = own.as_mut().unwrap_or(&mut *d);
        if c.sections && n % 5 == 0 {
            let art = d.one_in(2).then(|| an_art(d));
            b.section_with_art(&format!("s{n}"), "Section Of Rows", art);
            told.push(Vec::new());
        }
        let own = who(d, name);
        let mut row = match w.form {
            Form::Race | Form::Net => {
                let v = a_figure(d, w.most, scale, w.form == Form::Net);
                b.row(&name.key, own, v)
            }
            Form::Shares | Form::Stacked => {
                let values = of_parts(d);
                let whole = if d.one_in(6) { let signed = d.one_in(4); a_figure(d, w.most, scale, signed) } else { Value::sum(values.iter().map(|x| &x.1)).unwrap() };
                let below = whole.measured().is_some_and(|x| x.is_negative());
                b.share_row(&name.key, own, whole, if below { Vec::new() } else { values })
            }
            Form::Paired | Form::StackedPair => {
                let (l, r) = (a_figure(d, w.most, scale, false), a_figure(d, w.most, scale, false));
                b.sides_row(&name.key, own, l, r)
            }
            Form::Split => {
                let other = Name { key: String::new(), name: a_name(d), art: name.art.clone(), paint: d.one_in(2).then(|| a_paint(d)), odd: false, tag: None, short: false, detail: None, pair: an_art(d) };
                let left = (!d.one_in(6)).then(|| (own, a_figure(d, w.most, scale, false)));
                let right = (left.is_none() || !d.one_in(6)).then(|| (who(d, &other), a_figure(d, w.most, scale, false)));
                let facing = format!("{}x{}", name.key, d.below(2));
                b.pair_row(&name.key, left, right.map(|(w, v)| (facing.as_str(), w, v)))
            }
        };
        if w.form == Form::Race {
            if c.split { row = row.parts(of_parts(d)); }
            if c.targets && !d.one_in(4) { row = row.target(a_figure(d, w.most, scale, false)); }
            if c.pairs { row = row.pair_art(name.pair.clone()); }
        }
        if w.form == Form::Net {
            if !d.one_in(5) { let (i, o) = (a_figure(d, w.most, 0, false), a_figure(d, w.most, 0, false)); row = row.in_out(i, o); }
            if d.one_in(5) { row = row.caption(a_text(d, "A caption")); }
        } else if c.readouts && w.form != Form::Split && !d.one_in(5) {
            let mut said = a_readout(d, c.notes && w.form == Form::Race);
            if c.notes && is_shares { said.note = Some(a_text(d, "note")); }
            row = row.readout(said);
        }
        if let Some(tag) = name.tag { row = row.country(tag); }
        if name.short { row = row.short("Shrt"); }
        if let Some(detail) = name.detail { row = row.detail(detail); }
        if c.status && d.one_in(2) { row = row.status(a_text(d, "At War")); }
        if c.facts {
            row = row.fact_value("Battles", a_figure(d, 30, 0, false), Format::Integer);
            if d.one_in(2) { row.fact("Since", a_text(d, "1 May")); }
        } else if c.mixed {
            let mut own = Facts::new();
            for _ in 0..d.below(5) {
                let label = ["Battles", "Won", "Lost", "Open"][d.below(4) as usize];
                if d.one_in(4) {
                    let text = a_text(d, "1 May");
                    row = row.fact(label, text.clone());
                    own.push((label, Told::Text(text)));
                } else {
                    let (figure, format) = (a_figure(d, 30, 0, false), if d.one_in(2) { Format::Integer } else { Format::Decimal1 });
                    row = row.fact_value(label, figure.clone(), format.clone());
                    own.push((label, Told::Figure(figure, format)));
                }
            }
            told.push(own);
        }
    }
    if c.ranks { b.ranked(); }
    if let Some(sort) = c.sort { b.sorted(sort); }
    if let Some(top) = c.top { b.top(top); }
    if let Some(n) = c.follows { b.follow(&format!("k{n}")); }
    b.hidden(&c.hidden);
    (b, told)
}
fn a_model(d: &mut Draws, w: &World, c: &Chosen, hour: i32) -> BarsModel {
    let scale = if w.format == Format::Integer { 0 } else { 2 };
    let is_shares = matches!(w.form, Form::Shares | Form::Stacked);
    let parts = parts_of(w, c);
    let mut m = a_builder(d, w, c, hour).0.finish().expect("bars that can be drawn");
    let mut o = Draws::new(&w.seed.to_string());
    let s = &mut m.spec.0;
    s.axis = [AxisChoice::Auto, AxisChoice::Auto, AxisChoice::On, AxisChoice::Off][o.below(4) as usize];
    s.scale_max = o.one_in(8).then(|| fixed(w.most / 2 + 1, scale));
    s.unit = o.one_in(2).then(|| arc("Tonnes"));
    if o.one_in(3) {
        s.caption = Some(a_text(&mut o, ["Losses Of Both Sides In All Battles", "Short"][hour as usize % 2]));
        s.caption_right = o.one_in(2).then(|| arc("Since The Start"));
        s.caption_flag = o.one_in(3).then(|| an_art(&mut o));
    }
    s.readout_header = o.one_in(2).then(|| arc("Per Day"));
    s.require_names = o.one_in(5);
    s.emphasis = !o.one_in(4);
    s.cues = !o.one_in(4);
    s.counts = o.one_in(3);
    s.segment_labels = !o.one_in(4);
    s.name_header = o.one_in(2).then(|| arc("Country"));
    s.bar_header = o.one_in(2).then(|| (arc("Change Since Then"), arc("Change")));
    s.ratio = o.one_in(2).then(|| (RatioTone::Neutral, 1 + o.below(2) as u8));
    s.order = o.one_in(2).then_some(Head::Left);
    s.balance = o.one_in(3);
    s.tracks = o.one_in(3);
    s.sample = o.one_in(2).then_some(&SAMPLE);
    if o.one_in(3) { s.foot = vec![Phrase::ranked(Some(Lead::Top(5)), "Losses"), Phrase::Words(arc("All Fronts"))]; }
    if o.one_in(6) { s.warnings = Arc::from([arc("Something is missing.")]); }
    if o.one_in(5) { s.total = Some(Total { value: Value::known(fixed(12_345, 0)), format: Format::Integer, unit: o.one_in(2).then(|| arc("Tonnes")), out: None }); }
    s.legend = [LegendAt::Top, LegendAt::Bottom, LegendAt::Side][o.below(3) as usize];
    if o.one_in(5) && !is_shares { s.pair_legend = Some([("first", "First"), ("second", "Second")]); }
    s.own_parts = o.one_in(8);
    if o.one_in(3) { s.part_art = w.parts.iter().filter(|_| o.one_in(2)).map(|p| (arc(&format!("part:{}", p.key)), Art::new("p5", "x"))).collect(); }
    if o.one_in(6) { s.counted = Some((3, 40)); }
    let trail = c.drilled.iter().map(|of| an_into(of)).collect();
    let open: Vec<(Arc<str>, Opened)> = parts.iter().map(|p| (p.key.clone(), an_into(&p.key))).chain([(arc("k1"), an_into("k1"))]).collect();
    s.drill = (!parts.is_empty() || o.one_in(4)).then(|| Drillable { trail, parts: open, share: None, held: Vec::new(), moved: None });
    if widget_core::Valid::new(m.clone()).is_err() {
        return a_model(d, w, &Chosen { hidden: Vec::new(), ..c.clone() }, hour);
    }
    m
}
pub fn bars(d: &mut Draws, given: &mut Given, out: &mut String) {
    crate::drive::survivors(260, d, given, out, |d, given, out| {
        let world = a_world(d);
        let mut chosen = a_choice(d, &world);
        let around = Around { withheld: if d.one_in(3) { vec!["army"] } else { vec!["battle"] }, history: d.one_in(3), start: None };
        drive::<Bars>(d, given, out, &around, |d, hour, is_first| {
            if !is_first && d.one_in(3) { chosen = a_choice(d, &world); }
            if d.one_in(4) {
                let tops: Vec<String> = world.parts.iter().filter(|p| !p.key.contains('/') && world.parts.iter().any(|q| q.key.starts_with(&format!("{}/", p.key)))).map(|p| p.key.to_string()).collect();
                chosen.drilled = if chosen.drilled.is_none() && !tops.is_empty() { Some(tops[d.below(tops.len() as u64) as usize].clone()) } else { None };
            }
            let model = a_model(d, &world, &chosen, hour);
            let next = d.one_in(2).then(|| a_model(d, &world, &chosen, hour + 1));
            (model, next)
        });
    });
}

/// The same, but from hour to hour only a few rows change, and mostly nothing else does: what an app that is dragged through a campaign mostly sees.
pub fn calm(d: &mut Draws, given: &mut Given, out: &mut String) {
    crate::drive::survivors(260, d, given, out, |d, given, out| {
        let mut world = a_world(d);
        world.turns = Some(vec![0; world.names.len()]);
        let mut chosen = a_choice(d, &world);
        let around = Around { withheld: if d.one_in(3) { vec!["army"] } else { vec!["battle"] }, history: d.one_in(3), start: None };
        let has_next = d.one_in(2);
        let few = [0, 1, 1, 3][d.below(4) as usize];
        drive::<Bars>(d, given, out, &around, |d, hour, is_first| {
            if !is_first && d.one_in(6) { chosen = Chosen { sections: chosen.sections, ..a_choice(d, &world) }; }
            let model = a_model(d, &world, &chosen, hour);
            turn(d, &mut world.turns, few);
            (model, has_next.then(|| a_model(d, &world, &chosen, hour + 1)))
        });
    });
}

fn a_table(d: &mut Draws, w: &World, signed: bool) -> Table {
    let mut columns: Vec<Column> = ["name", "paint", "art", "tag", "short"].into_iter().map(|k| Column::new(k, k)).collect();
    for k in ["v", "l", "r"] { columns.push(Column::new(k, format!("Label {k}")).format(w.format.clone())) }
    for k in ["said", "note"] { columns.push(Column::new(k, k)) }
    for p in &w.parts {
        let c = Column::new(format!("of:{}", p.key), p.label.clone()).format(w.format.clone());
        columns.push(if d.one_in(3) { c } else { c.paint(p.paint) });
    }
    for k in ["opp.value", "opp.name", "opp.paint", "opp.art"] { columns.push(Column::new(k, k)) }
    for k in 0..3 { columns.push(Column::new(format!("fact {k}"), format!("Fact {k}")).format(if k == 1 { Format::Decimal1 } else { Format::Integer })) }
    let mut t = Table::new(columns);
    let tag = |d: &mut Draws| Cell::Text(plain(["GER#2", "SOV", "#"][d.below(3) as usize]));
    for (n, name) in w.names.iter().enumerate() {
        let own = who(d, name);
        let figure = |d: &mut Draws| if d.one_in(12) { Cell::Empty } else { let below = signed && d.one_in(3); Cell::Value(a_figure(d, w.most, 1, below)) };
        let mut cells = vec![Cell::Text(own.name), own.paint.map_or(Cell::Empty, Cell::Paint), own.art.map_or(Cell::Empty, Cell::Art)];
        cells.push(if d.one_in(3) { Cell::Empty } else { tag(d) });
        cells.push(if d.one_in(2) { Cell::Empty } else { Cell::Text(plain("Shrt")) });
        for _ in 0..3 { cells.push(figure(d)) }
        for _ in 0..2 { cells.push(if d.one_in(3) { Cell::Empty } else { Cell::Text(a_text(d, "said")) }) }
        for _ in &w.parts { cells.push(figure(d)) }
        let below = signed && d.one_in(3);
        cells.push(Cell::Value(a_figure(d, w.most, 1, below)));
        cells.push(Cell::Text(a_text(d, "Other Side")));
        cells.push(if d.one_in(3) { Cell::Empty } else { Cell::Paint(a_paint(d)) });
        cells.push(if d.one_in(3) { Cell::Empty } else { Cell::Art(an_art(d)) });
        for _ in 0..3 { cells.push(match d.below(4) { 0 | 1 => Cell::Empty, 2 => Cell::Text(a_text(d, "told")), _ => Cell::Value(a_figure(d, 30, 0, false)) }) }
        let key = match n % 7 { 3 => format!("TAG#{n}"), 5 => format!("ONE{n}#1"), _ => name.key.clone() };
        t.push(RowKey::from(key.as_str()), cells).unwrap();
    }
    t
}
pub fn asked(d: &mut Draws, given: &mut Given, out: &mut String) {
    for number in 0..900 {
        writeln!(out, "asked {number}").unwrap();
        let w = a_world(d);
        let what = d.below(9);
        let parts_of = || Parts::Prefix(arc("of:"));
        let measure = match what {
            0 => Measure::Race { value: arc("v") },
            1 => Measure::RaceParts { value: arc("v"), parts: parts_of() },
            2 => Measure::Need { value: arc("v"), need: arc("l") },
            3 => Measure::Shares { whole: arc("v"), parts: parts_of() },
            4 => Measure::Stacked { whole: arc("v"), parts: parts_of() },
            5 => Measure::Paired { left: arc("l"), right: arc("r"), stacked: false },
            6 => Measure::Paired { left: arc("l"), right: arc("r"), stacked: true },
            7 => Measure::Net { value: arc("v"), inflow: arc("l"), outflow: arc("r") },
            _ => Measure::Opponents { value: arc("v"), against: arc("opp.") },
        };
        let signed = matches!(what, 3 | 4 | 7) || d.one_in(8);
        let t = a_table(d, &w, signed);
        let has_parts = matches!(what, 1 | 3 | 4);
        let mut b = Bind::new(measure);
        let some_key = |d: &mut Draws| RowKey::from(match d.below(5) { 0 => "TAG".to_owned(), 1 => "ONE5".to_owned(), 2 => "nobody".to_owned(), _ => format!("k{}", d.below(20)) }.as_str());
        b.direction = if d.one_in(4) { Direction::Ascending } else { Direction::Descending };
        b.top = d.one_in(2).then(|| d.below(9) as u32);
        b.only = d.one_in(4).then(|| (0..d.below(5)).map(|_| some_key(d)).collect());
        b.followed = d.one_in(3).then(|| some_key(d));
        b.followed_who = d.one_in(2).then(|| Who::named("Followed", Paint::Series(3)));
        b.ranks = d.one_in(2);
        b.detail = d.one_in(4).then(|| arc("army"));
        b.absent = d.one_in(4).then_some("Nobody has it.");
        b.summed = d.one_in(3);
        b.unit = d.one_in(3).then(|| arc("Tonnes"));
        b.label = d.one_in(3).then(|| arc("Own Label"));
        if what <= 2 && d.one_in(2) { b.readout = Some(arc("said")); b.readout_note = Some(arc("note")); b.readout_header = Some(arc("Said")); }
        if has_parts {
            b.hidden = if d.one_in(2) { w.parts.iter().map(|p| arc(&format!("part:of:{}", p.key))).chain([arc("@other")]).filter(|_| d.one_in(3)).collect() } else { Vec::new() };
            b.hatched = w.parts.iter().filter(|_| d.one_in(5)).map(|p| arc(&format!("of:{}", p.key))).collect();
            b.own_parts = d.one_in(5).then(Vec::new);
        }
        if d.one_in(3) { b.facts = (0..3).map(|k| arc(&format!("fact {k}"))).filter(|_| !d.one_in(4)).collect(); if d.one_in(2) { b.facts.reverse() } }
        b.country_colours = d.one_in(4).then(|| Arc::new((0..12).map(|n| (if n < 9 { format!("k{n}") } else { format!("TAG#{n}") }, [n as u8 * 20, 90, d.below(256) as u8])).collect()));
        b.nothing = d.one_in(20).then(|| widget_core::body::Empty::new("Nothing Chosen"));
        let population = Population { refused: d.one_in(12).then(|| reason("Refused.")), unplaced: if d.one_in(8) { 3 } else { 0 }, breakdown: d.one_in(8).then(|| reason("No breakdown.")) };
        given.int(what as u32);
        given.word(if matches!(what, 5 | 6) { "" } else { b.label.as_deref().unwrap_or("Label v") });
        given.format(&w.format);
        let parts: Vec<usize> = t.columns().iter().enumerate().filter(|(_, c)| c.key.starts_with("of:")).map(|(i, _)| i).collect();
        given.all(if has_parts { parts.clone() } else { Vec::new() }, |g, c| {
            let column = &t.columns()[c];
            g.word(&format!("part:{}", column.key));
            g.word(&column.label);
            g.maybe(column.paint, Given::paint);
            g.flag(b.hatched.contains(&column.key));
        });
        given.flag(b.direction == Direction::Ascending);
        given.maybe(b.top, |g, n| g.int(n));
        given.maybe(b.only.as_ref(), |g, x| g.all(x.iter(), |g, k| g.word(k.as_str())));
        given.text_of(b.followed.as_ref().map(RowKey::as_str));
        given.flag(b.followed_who.is_some());
        given.flag(b.ranks);
        given.text_of(b.detail.as_deref());
        given.text_of(b.absent);
        given.flag(b.summed);
        given.text_of(b.unit.as_deref());
        given.flag(b.readout.is_some());
        given.all(b.hidden.iter(), |g, x| g.word(x));
        given.flag(b.own_parts.is_some());
        given.flag(b.nothing.is_some());
        given.maybe(b.country_colours.as_ref(), |g, x| g.all(x.iter(), |g, (key, c)| { g.word(key); for n in c { g.int(*n) } }));
        given.text_of(population.refused.as_ref().map(Reason::as_str));
        given.int(population.unplaced);
        given.text_of(population.breakdown.as_ref().map(Reason::as_str));
        given.all(0..t.len(), |g, i| {
            let at = |key: &str| cell(&t, i, key);
            g.word(t.rows()[i].key.as_str());
            g.name(at("name").text().unwrap());
            g.maybe(at("paint").paint(), Given::paint);
            g.maybe(at("art").art(), Given::art);
            for key in ["tag", "short"] { g.text_of(at(key).text().and_then(TextValue::text).map(|x| x.as_str())) }
            for key in ["v", "l", "r"] { g.maybe(at(key).value(), Given::value) }
            for key in ["said", "note"] { g.maybe(at(key).text(), Given::name) }
            g.all(parts.iter().filter(|_| has_parts), |g, &c| g.maybe(t.cell(i, c).value(), Given::value));
            if what == 8 {
                g.value(at("opp.value").value().unwrap());
                g.name(at("opp.name").text().unwrap());
                g.maybe(at("opp.paint").paint(), Given::paint);
                g.maybe(at("opp.art").art(), Given::art);
            }
            let told: Facts = b.facts.iter().filter_map(|key| {
                let label = ["Fact 0", "Fact 1", "Fact 2"][key.as_bytes()[5] as usize - 48];
                match at(key) { Cell::Text(x) => Some((label, Told::Text(x.clone()))), Cell::Value(x) => Some((label, Told::Figure(x.clone(), format_at(&t, key)))), _ => None }
            }).collect();
            put_facts(&told, g);
        });
        let mut said = Given::default();
        match project_population(&b, &t, &population, 60_800_000) {
            Ok(m) => put_model(&m, &mut said),
            Err(BindError::Build(e)) => put_refusal(e, &mut said),
            Err(e) => panic!("{e}"),
        }
        out.push_str(&said.text);
    }
}

fn put_facts(told: &Facts, g: &mut Given) {
    g.all(told.iter(), |g, (label, own)| {
        g.word(label);
        match own { Told::Text(x) => { g.word("text"); g.name(x) } Told::Figure(x, format) => { g.word("figure"); g.value(x); g.format(format) } }
    });
}
/// Why, which row and which column, however far the building had come.
fn put_refusal(e: BuildError, g: &mut Given) {
    let own = Refusal::from(e);
    g.word(&format!("refused {}", own.rule));
    g.text_of(own.row.as_ref().map(RowKey::as_str));
    g.text_of(own.column.as_deref());
}
/// The same rows twice: as a view hands them in, and what the builder makes of them: ranked, cut, numbered, with parts hidden and a row followed.
pub fn made(d: &mut Draws, given: &mut Given, out: &mut String) {
    for number in 0..4000 {
        let mut w = a_world(d);
        // Small figures are often equal, and without its hidden parts a whole may be less than nothing.
        if d.one_in(3) { w.most = [3, 12][d.below(2) as usize]; }
        let mut c = a_choice(d, &w);
        c.mixed = d.one_in(3);
        c.facts &= !c.mixed;
        c.sort = (!d.one_in(4)).then(|| if d.one_in(3) { Direction::Ascending } else { Direction::Descending });
        c.top = d.one_in(2).then(|| d.below(9) as u32);
        c.sections = d.one_in(3);
        if d.one_in(2) { c.hidden = w.parts.iter().map(|p| arc(&format!("part:{}", p.key))).chain([arc("@other")]).filter(|_| d.one_in(3)).collect(); }
        let empty = d.one_in(4).then_some("Nothing Of Its Own");
        let unranked = d.one_in(8).then_some("Said by the view.");
        let seed = d.next().to_string();
        let plain = Chosen { sort: None, ranks: false, top: None, follows: None, hidden: Vec::new(), ..c.clone() };
        let (plain, told) = a_builder(&mut Draws::new(&seed), &w, &plain, 60_800_000);
        let (mut full, _) = a_builder(&mut Draws::new(&seed), &w, &c, 60_800_000);
        if let Some(own) = empty { full.empty(own); }
        if let Some(own) = unranked { full.unranked(own); }
        writeln!(out, "made {number}").unwrap();
        // What cannot be drawn as it is has nothing to be ranked either: only the refusal is compared.
        let plain = plain.finish();
        given.flag(plain.is_ok());
        let Ok(plain) = plain else { out.push_str("not made\n"); continue };
        put_model(&plain, given);
        given.flag(c.mixed);
        if c.mixed { given.all(told.iter(), |g, own| put_facts(own, g)); }
        given.flag(w.form == Form::Race && c.split);
        given.flag(c.ranks);
        given.maybe(c.sort, |g, x| g.flag(x == Direction::Ascending));
        given.maybe(c.top, |g, n| g.int(n));
        given.text_of(c.follows.map(|n| format!("k{n}")).as_deref());
        given.all(c.hidden.iter(), |g, x| g.word(x));
        given.text_of(empty);
        given.text_of(unranked);
        let mut said = Given::default();
        match full.build() {
            Ok(m) => put_model(&m, &mut said),
            Err(e) => put_refusal(e, &mut said),
        }
        out.push_str(&said.text);
    }
}
