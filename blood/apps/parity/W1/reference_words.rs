use crate::p::{Draws, p};
use crate::value::{form, recorded, said};
use std::fmt::Write as _;
use std::sync::Arc;
use scene_marks::Rect;
use widget_core::drill::{Drillable, Drilling, Into, Sibling};
use widget_core::frame::{Count, Drill, Foot, Form, Lead, Phrase, Scope, StaticTime, TimeChip, Total, counted_scope};
use widget_data::frame::TimeMark;
use widget_core::model::RowKey;
use widget_core::tooltip::{Click, Listed, Of, Pair, Pattern, SampleCount, Seen, Swatch, TipRow, TipValue, Tone, Tooltip};
use widget_core::{Art, OptionHold, Paint};

fn maybe(d: &mut Draws) -> Option<String> {
    d.maybe(|d| said(d))
}
const NOUNS: [&str; 4] = ["Countries", "Rows", "Armies", "Lines"];

fn a_count(d: &mut Draws) -> Count {
    let rows = d.below(3000) as usize;
    let top = d.maybe(|d| d.below(60) as u32);
    let noun = NOUNS[d.below(4) as usize];
    Count::new(rows, top, ("One", noun), d.one_in(3))
}
pub fn a_phrase(d: &mut Draws) -> Phrase {
    match d.below(5) {
        0 => Phrase::Count(a_count(d)),
        1 => {
            let lead = d.maybe(|d| if d.one_in(3) { Lead::Chosen } else { Lead::Top(d.below(12) as u32) });
            let by = d.maybe(|d| Arc::from(NOUNS[d.below(4) as usize]));
            Phrase::Ranked { lead, by }
        }
        2 => Phrase::ShareOf(Arc::from(NOUNS[d.below(4) as usize])),
        3 => {
            let n = d.below(20);
            Phrase::said(format!("{n} {}", NOUNS[d.below(4) as usize]))
        }
        _ => Phrase::said(said(d)),
    }
}
pub fn a_scope(d: &mut Draws) -> Option<Scope> {
    d.maybe(|d| {
        let n = d.below(4);
        Scope { phrases: (0..n).map(|_| a_phrase(d)).collect() }
    })
}
fn scope(x: Option<&Scope>) -> String {
    x.map_or("-".to_owned(), |x| format!("{}={}", x.phrases.len(), x.text()))
}
fn words(x: Vec<(String, bool)>) -> String {
    x.into_iter().map(|(word, figure)| format!("[{word}{}]", p(&figure))).collect()
}
fn mark(x: TimeMark) -> String {
    match x {
        TimeMark::None => "none".to_owned(),
        TimeMark::Dot => "dot".to_owned(),
        TimeMark::LiveClock => "live".to_owned(),
        TimeMark::Glyph(icon) => icon.name().to_owned(),
        TimeMark::Spinner => "spinner".to_owned(),
    }
}
pub fn frame(d: &mut Draws, out: &mut String) {
    for _ in 0..12000 {
        let count = a_count(d);
        writeln!(out, "count {}", count.folds().into_iter().map(|x| Phrase::Count(x).words()).collect::<Vec<_>>().join("|")).unwrap();
        let phrase = a_phrase(d);
        writeln!(out, "phrase {} {}", phrase.words(), phrase.shown_top(d.below(12) as u32, d.below(12) as u32).words()).unwrap();
        let (a, b) = (a_scope(d), a_scope(d));
        writeln!(out, "scope {} {}", scope(a.as_ref()), scope(counted_scope(a.as_ref(), b.as_ref()).as_ref())).unwrap();
        let value = recorded(d);
        let format = form(d);
        let unit = maybe(d).map(Arc::from);
        let sent = d.maybe(recorded);
        let total = Total { value, format, unit, out: sent }.of_all(d.maybe(|d| d.below(5000) as usize));
        writeln!(out, "total {} {} {} {} {}", total.shown(), total.printed(), total.said(), words(total.words(true)), words(total.words(false))).unwrap();
        writeln!(out, "foot {}", Foot { scope: a, total: d.maybe(|_| total), ..Foot::default() }.rows()).unwrap();
        let hour = d.hour();
        let end = hour + d.below(20000) as i32;
        let time = match d.below(8) {
            0 => TimeChip::Live { playing: true },
            1 => TimeChip::Campaign,
            2 => TimeChip::Pinned { hour: Some(hour) },
            3 => TimeChip::Pinned { hour: None },
            4 => TimeChip::Range { span: Some((hour, end)) },
            5 => TimeChip::Range { span: None },
            6 => TimeChip::Held { hour: if end % 5 == 0 { 7 } else { hour } },
            _ => TimeChip::Reading { hour, spinner: end % 2 == 0 },
        };
        let still = time.as_static();
        assert!(matches!(still, TimeChip::Static(StaticTime::Live { .. })) || still.is_static());
        writeln!(out, "time {}|{}|{}|{}", still.label(), time.short(), still.shortest(), time.compact_label()).unwrap();
        writeln!(out, "mark {} {} {} {}", mark(time.mark()), mark(time.mark_in(false, Form::Full)), mark(time.mark_in(false, Form::Icon)), mark(still.mark_in(true, Form::Compact))).unwrap();
        let drill = Drill { title: maybe(d), suffix: said(d), parent: maybe(d), path: (0..d.below(4)).map(|_| said(d)).collect() };
        writeln!(out, "drill {}|{}|{}", drill.title("Frame"), drill.back("Frame"), drill.path("Frame")).unwrap();
    }
}

const IDS: [&str; 7] = ["t:GER", "t:SOV", "a", "b", "f:1", "n:Name", "n:"];
fn ids(d: &mut Draws, most: u64) -> Vec<Arc<str>> {
    d.many(most, |d| Arc::from(IDS[d.below(5) as usize]))
}
fn a_step(d: &mut Draws) -> Into {
    let ids = ids(d, 3);
    let name = said(d).into();
    let title = said(d).into();
    let view = d.one_in(4).then(|| Sibling::new("view", &[("a", "b")]));
    Into { ids, name, title, view }
}
fn place(x: &Drilling) -> String {
    let steps: Vec<String> = x.steps.iter().map(|s| format!("{}:{}:{}", s.ids.join(","), s.name, s.title)).collect();
    format!("{} {} [{}] {}", x.path().join(","), x.label.as_deref().unwrap_or("-"), steps.join("|"), x.kept.is_empty())
}
pub fn drills(d: &mut Draws, out: &mut String) {
    for _ in 0..12000 {
        let saved: Vec<String> = d.many(4, |d| IDS[d.below(7) as usize].to_owned());
        let mut at = Drilling::rooted(&saved);
        writeln!(out, "rooted {}", place(&at)).unwrap();
        let more: Vec<String> = if d.one_in(2) { saved.iter().cloned().chain(["b".to_owned(), "n:Deep".to_owned()]).collect() } else { d.many(4, |d| IDS[d.below(7) as usize].to_owned()) };
        writeln!(out, "holding {}", place(&at.holding(&more))).unwrap();
        for _ in 0..d.below(4) {
            at.drill(a_step(d));
        }
        at.kept.colours.push(("a".into(), 3));
        at.kept.opened.push("b".into());
        writeln!(out, "kept {} {} {}", p(&at.kept.colour("a")), at.kept.was_open("b"), at.country().unwrap_or("-")).unwrap();
        let mut trail: Vec<Into> = Vec::new();
        if d.one_in(2) {
            trail.push(Into { ids: at.root.clone(), name: "Root".into(), title: "Root".into(), view: None });
            trail.extend(at.steps.iter().cloned());
            if d.one_in(3) {
                trail.pop();
            }
        } else {
            trail = d.many(4, a_step);
        }
        let part = a_step(d);
        let shown = Drillable { trail, parts: vec![("x".into(), part)], ..Drillable::default() };
        let shown = if d.one_in(4) { None } else { Some(shown) };
        writeln!(out, "shown {} {}", shown.as_ref().map_or(0, Drillable::reached), shown.as_ref().and_then(|x| x.part("x")).map_or("-", |x| &*x.name)).unwrap();
        writeln!(out, "saved {}", at.root_of(shown.as_ref()).join("|")).unwrap();
        writeln!(out, "frame {}", at.frame(shown.as_ref()).map_or("-".to_owned(), |x| format!("{}|{}|{}", x.title("F"), x.back("F"), x.path("F")))).unwrap();
        let (mut back, mut to, mut keep) = (at.clone(), at.clone(), at.clone());
        writeln!(out, "back {} {}", back.back(shown.as_ref()), place(&back)).unwrap();
        writeln!(out, "to {} {}", to.back_to(shown.as_ref(), d.below(4) as usize), place(&to)).unwrap();
        keep.keep(d.below(8) as usize);
        writeln!(out, "keep {}", place(&keep)).unwrap();
        let open = d.below(4);
        let hold = OptionHold::new("option", "why", vec![RowKey::from("a"), RowKey::from("b")]);
        writeln!(out, "held {}", hold.held(|key| key.as_str() == ["a", "b", "c", "d"][open as usize]).is_some()).unwrap();
    }
}

const FIGURES: [&str; 12] = ["1,000", "1000.0", "5%", "5.0%", "", " ", "Panzer III", "infantry_equipment_1", "1_2", "1.5", "12 kt", "1 Jan 1936"];
fn a_word(d: &mut Draws) -> String {
    FIGURES[d.below(12) as usize].to_owned()
}
fn an_of(d: &mut Draws) -> Of {
    match d.below(4) {
        0 => Of::name(),
        1 => Of::sub(),
        2 => Of::field("cost"),
        _ => {
            let part = said(d);
            Of { row: Some(RowKey::from("r")), ..Of::field("cost") }.part(part)
        }
    }
}
fn a_tip(d: &mut Draws) -> TipValue {
    match d.below(10) {
        0 => TipValue::NotRecorded,
        1 => TipValue::NotApplicable,
        2 => TipValue::Pending,
        3 => TipValue::Text(a_word(d)),
        4 => {
            let items: Vec<String> = d.many(6, a_word);
            TipValue::List(Listed::of(items))
        }
        5 => {
            let from = a_word(d);
            TipValue::Pair(Pair::new(from, a_word(d)))
        }
        6 => {
            let count = a_word(d);
            TipValue::WithCount { count, figure: a_word(d) }
        }
        7 => {
            let heads = [a_word(d), a_word(d)];
            TipValue::Comparison { heads, values: [a_word(d), a_word(d)], tones: [Tone::Default, Tone::Muted] }
        }
        _ => TipValue::Figure(a_word(d)),
    }
}
fn a_row(d: &mut Draws) -> TipRow {
    let label = if d.one_in(4) { String::new() } else { ["Cost", "Fuel", "Name"][d.below(3) as usize].to_owned() };
    let value = a_tip(d);
    let of = d.maybe(an_of);
    let hour = d.maybe(|d| 60_759_360 + d.below(3) as i32 * 24);
    let aside = d.one_in(4).then(|| { let of = an_of(d); (of, a_word(d)) });
    let seen = d.one_in(9);
    let indent = d.one_in(5);
    let art = d.one_in(4).then(|| Art::new("a", "b"));
    let swatch = d.one_in(4).then(|| Swatch::Paint(Paint::Series(d.below(2) as u8), Pattern::Dot));
    let date = d.maybe(|d| 60_759_360 + d.below(3) as i32 * 20);
    TipRow { of, hour, aside, seen, indent, art, swatch, date, ..TipRow::new(label, value) }
}
fn row(x: &TipRow) -> String {
    let (text, missing) = x.value.printed();
    format!("[{}={text}{} {} {} {}]", x.label, p(&missing), p(&x.hour), x.stands_for(), x.aside.as_ref().map_or("-", |a| &a.1))
}
fn card(out: &mut String, tip: &Tooltip) {
    let (title, sub, dated) = tip.heading();
    writeln!(out, "card {title}|{}|{}|{} {} {}", p(&sub), p(&dated), tip.adds(), tip.title_seen, tip.hour_seen).unwrap();
    writeln!(out, "lines {}", tip.lines().iter().map(row).collect::<String>()).unwrap();
    writeln!(out, "short {}", tip.listed(2).iter().map(|x| format!("{}{}", row(x), p(&tip.row_hour(x)))).collect::<String>()).unwrap();
}
pub fn cards(d: &mut Draws, out: &mut String) {
    let here = Rect::new(1.0, 2.0, 30.0, 40.0);
    for _ in 0..16000 {
        let mut seen = Seen::new();
        for _ in 0..d.below(5) {
            let of = an_of(d);
            seen.shows(of, a_word(d));
        }
        if d.one_in(2) {
            seen = seen.at(60_759_360);
        }
        let mut both = Seen::new().with(Of::name(), "5%");
        both.extend(&seen);
        writeln!(out, "seen {}", both.printed().join("|")).unwrap();
        let title = a_word(d);
        let hour = d.maybe(|d| 60_759_360 + d.below(3) as i32 * 24);
        let rows: Vec<TipRow> = d.many(6, a_row);
        for x in &rows {
            writeln!(out, "row {} {} {}", seen.dated(x), seen.shows_row(x), x.clone().unit(Some(["kt", "%", ""][x.label.len() % 3])).value.printed().0).unwrap();
        }
        let sub = d.maybe(a_word);
        let tip = Tooltip { sub, label: Some(here), ..Tooltip::new(title, hour, rows.clone(), here) };
        card(out, &tip);
        card(out, &tip.clone().beyond(&seen));
        card(out, &tip.clone().shown_at(60_759_360).told());
        let all = Tooltip::naming_all(rows.clone(), here).translate(2.5, -1.0);
        writeln!(out, "all {} {} {}", all.names_all, p(&all.anchor.x0), all.rows.iter().map(row).collect::<String>()).unwrap();
        if rows.len() > 1 {
            let mut first = rows[0].clone();
            let done = SampleCount { label: "Cost", singular: "Unit", plural: "Units" }.attach(&mut first, &rows[1]);
            writeln!(out, "count {done} {}", row(&first)).unwrap();
        }
        let x = recorded(d);
        writeln!(out, "tone {} {}", Tone::balance(&x) as u8, Tone::Warning.for_amount(&x) as u8).unwrap();
        writeln!(out, "listed {}", Listed::of(d.many(5, a_word)).capped(d.below(4) as usize).words()).unwrap();
    }
    let _ = Click::Hide;
}
