use std::collections::HashMap;

use dataset::log::{Child, Filter, Occurrence};
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRIES;
use views::log::LogProgram;
use views::series::{LABELS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Program, Read, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Bound, Format, Text, TextValue, Value};
use widget_models::table::{TableBuilder, TableModel, Who};

use crate::feed::{DIPLOMACY, FEED_LOG, WARS_PEACE, column};

pub const NO_EVENTS: &str = "No events match these settings.";
const NOT_A_READING: &str = "The log holds no reading here";
const NO_COUNTRY: &str = "The recording names no country here";

pub const COUNTRY_EVENTS: OptionSpec = OptionSpec { name: views::table::COUNTRY_EVENTS, label: "Country Events", kind: OptionKind::Toggle { default: true } };
pub const WORLD_NEWS: OptionSpec = OptionSpec { name: views::table::WORLD_NEWS, label: "World News", kind: OptionKind::Toggle { default: true } };
pub const WAR_AND_PEACE: OptionSpec = OptionSpec { name: views::table::WAR_AND_PEACE, label: "War And Peace", kind: OptionKind::Toggle { default: true } };
pub const DIPLOMACY_AND_FACTIONS: OptionSpec = OptionSpec { name: views::table::DIPLOMACY_AND_FACTIONS, label: "Diplomacy And Factions", kind: OptionKind::Toggle { default: true } };

const OPTIONS: &[OptionSpec] = &[COUNTRIES, COUNTRY_EVENTS, WORLD_NEWS, WAR_AND_PEACE, DIPLOMACY_AND_FACTIONS];
const READS: &[Read] = &[Read { dataset: &FEED_LOG, params: &[] }, LABELS];

const COUNTRY_EVENT: &str = "Country event";
const NEWS_EVENT: &str = "News event";
const OPTION_CHOSEN: &str = "Option chosen";
const EVENT_WINDOW: &str = "Event window";
const WAR_DECLARED: &str = "War declared";
const WAR_STARTED: &str = "War started";
const JOINED: &str = "Joined a war";

fn filter(options: &Options) -> Option<Filter> {
    views::log::countries(&FEED_LOG, "country", options, COUNTRIES.name)
}

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        Cell::Value(Value::NotApplicable(why)) => TextValue::NotApplicable(why.clone()),
        Cell::Value(Value::NotRecorded(why)) => TextValue::NotRecorded(why.clone()),
        _ => TextValue::NotRecorded(reason(NOT_A_READING)),
    }
}

fn words(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(text) => text.text().map(Text::as_str),
        _ => None,
    }
}

fn slot(cell: &Cell) -> Option<u64> {
    match cell {
        Cell::Int(slot) => u64::try_from(*slot).ok(),
        _ => None,
    }
}

fn amount(cell: &Cell) -> Option<Value> {
    match cell {
        Cell::Value(value @ (Value::Known(_) | Value::Partial { .. } | Value::NotRecorded(_))) => Some(value.clone()),
        Cell::Int(n) => Some(Value::known(widget_data::Fixed::from(*n))),
        _ => None,
    }
}

fn hour_of(cell: &Cell, born: i32) -> i32 {
    match cell {
        Cell::Int(at) => i32::try_from(*at).unwrap_or(born),
        _ => born,
    }
}

fn known(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason(NOT_A_READING)), TextValue::Known)
}

fn titled(words: &str) -> String {
    words.split(' ').map(|w| {
        let mut c = w.chars();
        c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
    }).collect::<Vec<_>>().join(" ")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Country,
    News,
    War,
    Diplomacy,
}

struct Moment<'p> {
    key: String,
    hour: i32,
    class: Class,
    kind: &'p str,
    item: TextValue,
    side: Option<u64>,
    others: Vec<u64>,
    seen: Vec<u64>,
    details: Vec<&'p Child>,
    chosen: Vec<&'p Child>,
}

fn class_of(o: &Occurrence) -> Option<(Class, &str)> {
    let kind = words(&o.cells[column::KIND])?;
    Some(match kind {
        COUNTRY_EVENT => (Class::Country, kind),
        NEWS_EVENT => (Class::News, kind),
        _ => match words(&o.cells[column::CATEGORY]) {
            Some(WARS_PEACE) => (Class::War, kind),
            Some(DIPLOMACY) => (Class::Diplomacy, kind),
            _ => return None,
        },
    })
}

fn push(list: &mut Vec<u64>, slot: Option<u64>) {
    if let Some(slot) = slot.filter(|s| !list.contains(s)) {
        list.push(slot);
    }
}

fn moments<'p>(page: &'p Page, shown: impl Fn(Class) -> bool) -> Vec<Moment<'p>> {
    let mut out: Vec<Moment<'p>> = Vec::new();
    let mut grouped: HashMap<(i32, &str, Option<u64>), usize> = HashMap::new();
    let mut news: HashMap<(i32, String), usize> = HashMap::new();
    let mut options = Vec::new();
    let mut windows: Vec<(i32, Option<u64>, TextValue)> = Vec::new();
    for o in page.rows.iter().map(|row| &row.occurrence) {
        let hour = hour_of(&o.cells[column::DATE], o.born);
        match words(&o.cells[column::KIND]) {
            Some(OPTION_CHOSEN) => {
                options.push((hour, o));
                continue;
            }
            Some(EVENT_WINDOW) => {
                windows.push((hour, slot(&o.cells[column::ACTOR]), text(&o.cells[column::EVENT])));
                continue;
            }
            _ => {}
        }
        let Some((class, kind)) = class_of(o).filter(|(class, _)| shown(*class)) else { continue };
        let (actor, target) = (slot(&o.cells[column::ACTOR]), slot(&o.cells[column::TARGET]));
        let fresh = |side: Option<u64>| Moment { key: format!("{}-{}", o.born, o.id), hour, class, kind, item: text(&o.cells[column::EVENT]), side, others: Vec::new(), seen: Vec::new(), details: o.children.iter().collect(), chosen: Vec::new() };
        match class {
            Class::Country => out.push(fresh(actor)),
            Class::News => {
                let named = words(&o.cells[column::EVENT]).unwrap_or_default().to_owned();
                match news.get(&(hour, named.clone())) {
                    Some(&at) => push(&mut out[at].seen, actor),
                    None => {
                        let mut m = fresh(None);
                        push(&mut m.seen, actor);
                        news.insert((hour, named), out.len());
                        out.push(m);
                    }
                }
            }
            Class::War | Class::Diplomacy => match grouped.get(&(hour, kind, actor)) {
                Some(&at) => push(&mut out[at].others, target),
                None => {
                    let mut m = fresh(actor);
                    push(&mut m.others, target);
                    grouped.insert((hour, kind, actor), out.len());
                    out.push(m);
                }
            },
        }
    }
    for (hour, o) in options {
        let (actor, item) = (slot(&o.cells[column::ACTOR]), words(&o.cells[column::EVENT]));
        let chose = |m: &Moment<'_>| m.hour <= hour && words_of(&m.item) == item && ((m.class == Class::Country && m.side == actor) || (m.class == Class::News && actor.is_some_and(|a| m.seen.contains(&a))));
        if let Some(m) = out.iter_mut().rev().find(|m| chose(m)) {
            m.chosen.extend(&o.children);
        }
    }
    for m in out.iter_mut().filter(|m| m.class == Class::Country && !matches!(m.item, TextValue::Known(_))) {
        let mut shown = windows.iter().filter(|(hour, actor, title)| *hour == m.hour && *actor == m.side && matches!(title, TextValue::Known(_)));
        if let (Some((_, _, title)), None) = (shown.next(), shown.next()) {
            m.item = title.clone();
        }
    }
    let starts: Vec<(i32, Option<u64>, Vec<u64>)> = out.iter().filter(|m| m.kind == WAR_DECLARED || m.kind == WAR_STARTED).map(|m| (m.hour, m.side, m.others.clone())).collect();
    let declared: Vec<(i32, Option<u64>)> = out.iter().filter(|m| m.kind == WAR_DECLARED).map(|m| (m.hour, m.side)).collect();
    out.retain(|m| match m.kind {
        WAR_STARTED => !declared.contains(&(m.hour, m.side)),
        JOINED => !starts.iter().any(|(hour, side, others)| {
            let at_war = |s: &u64| Some(*s) == *side || others.contains(s);
            *hour == m.hour && m.side.as_ref().is_some_and(at_war) && m.others.iter().all(at_war)
        }),
        _ => true,
    });
    out.sort_by_key(|m| m.hour);
    out
}

fn words_of(text: &TextValue) -> Option<&str> {
    text.text().map(Text::as_str)
}

fn name(labels: &Labels, slot: u64) -> (String, Option<widget_data::Reason>) {
    let (named, _, _) = labels.who(slot);
    let shown = widget_models::table::name_of(&named);
    (shown.drawn, shown.reason)
}

fn title(m: &Moment<'_>, labels: &Labels) -> TextValue {
    if matches!(m.class, Class::Country | Class::News) {
        return m.item.clone();
    }
    let mut missing = None;
    let mut named = |slot: Option<u64>| match slot {
        Some(slot) => {
            let (words, why) = name(labels, slot);
            missing = missing.take().or(why);
            words
        }
        None => {
            missing.get_or_insert_with(|| reason(NO_COUNTRY));
            widget_data::missing::DASH.to_owned()
        }
    };
    let a = named(m.side);
    let n = m.others.len();
    let them = match n {
        0 => String::new(),
        1 => named(m.others.first().copied()),
        _ => format!("{n} Countries"),
    };
    let words = match (m.kind, n) {
        (WAR_DECLARED, 0) => format!("{a} Declares War"),
        (WAR_DECLARED, _) => format!("{a} Declares War On {them}"),
        (WAR_STARTED, 0) => format!("War: {a}"),
        (WAR_STARTED, _) => format!("War: {a} Against {them}"),
        (JOINED, 0) => format!("{a} Joins A War"),
        (JOINED, _) => format!("{a} Joins The War Against {them}"),
        (crate::feed::PEACE, 0) => format!("Peace: {a}"),
        (crate::feed::PEACE, _) => format!("Peace: {a} And {them}"),
        (kind, _) => match words_of(&m.item) {
            Some(item) => format!("{}: {item}", titled(kind)),
            None if n == 0 => format!("{}: {a}", titled(kind)),
            None => format!("{}: {a} \u{b7} {}", titled(kind), m.others.iter().map(|&s| named(Some(s))).collect::<Vec<_>>().join(", ")),
        },
    };
    match (Text::new(words.as_str()), missing) {
        (Ok(text), None) => TextValue::Known(text),
        (Ok(text), Some(why)) => TextValue::Partial { text, reason: why, bound: Bound::Partial },
        (Err(_), _) => TextValue::NotRecorded(reason(NOT_A_READING)),
    }
}

fn kind_line(m: &Moment<'_>) -> TextValue {
    known(&match m.class {
        Class::Country => "Country Event".to_owned(),
        Class::News if m.seen.len() == 1 => "News Event \u{b7} Seen By 1 Country".to_owned(),
        Class::News => format!("News Event \u{b7} Seen By {} Countries", m.seen.len()),
        Class::War => "War And Peace".to_owned(),
        Class::Diplomacy => "Diplomacy".to_owned(),
    })
}

fn flag(labels: &Labels, slot: u64) -> Who {
    let (name, paint, art) = labels.who(slot);
    let who = Who::new(name);
    let who = match paint {
        Some(paint) => who.paint(paint),
        None => who,
    };
    match art {
        Some(art) => who.art(art),
        None => who,
    }
}

fn label(child: &Child) -> TextValue {
    known(&words(&child.cells[column::KIND]).map_or_else(|| "Detail".to_owned(), titled))
}

fn detail(child: &Child) -> TextValue {
    let event = text(&child.cells[column::EVENT]);
    match (&event, amount(&child.cells[column::AMOUNT])) {
        (TextValue::NotApplicable(_), Some(Value::NotRecorded(why))) => TextValue::NotRecorded(why),
        (TextValue::NotApplicable(_), Some(value)) => known(&widget_data::fact::printed(&value, &Format::Amount).drawn),
        _ => event,
    }
}

fn day(hour: i32) -> Who {
    let time = widget_data::date::game_date(hour).map_or_else(String::new, |date| widget_data::date::format_time(date.hour));
    Who::new(known(&widget_data::date::format_day(hour))).sub(known(&time))
}

pub fn feed_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let labels = Labels::of(beside);
    let shown = |class: Class| {
        options.toggle(match class {
            Class::Country => COUNTRY_EVENTS.name,
            Class::News => WORLD_NEWS.name,
            Class::War => WAR_AND_PEACE.name,
            Class::Diplomacy => DIPLOMACY_AND_FACTIONS.name,
        })
    };
    let moments = moments(page, shown);
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").hidden().id();
    let when = t.who("when", "Date").fixed().keep().id();
    let event = t.who("event", "Event").grow().keep().width(widget_models::table::Width::Cut).id();
    let who = t.flags("who", "Countries").led().priority(1).id();
    t.title(FEED_LOG.title).no_header().media_rows().noun("Event", "Events");
    for gap in &page.gaps {
        t.gap(gap.first, gap.last, reason(gap.dark.reason()));
    }
    for m in &moments {
        let parties = match m.class {
            Class::News => vec![Who::named("World")],
            _ => m.side.into_iter().chain(m.others.iter().copied()).map(|s| flag(&labels, s)).collect(),
        };
        let r = t.row(&m.key).hour(m.hour).at(date, m.hour).who(when, day(m.hour)).who(event, Who::new(title(m, &labels)).sub(kind_line(m))).flags(who, parties);
        if !(m.details.is_empty() && m.chosen.is_empty()) {
            r.branch();
        }
        for (n, child) in m.details.iter().chain(&m.chosen).enumerate() {
            let party = slot(&child.cells[column::ACTOR]).map(|s| flag(&labels, s)).into_iter().collect();
            t.row(&format!("{}/{n}", m.key)).parent(&m.key).hour(child.hour).at(date, child.hour).who(when, Who::new(label(child))).who(event, Who::new(detail(child))).flags(who, party).muted();
        }
    }
    let older = page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64));
    let whole = page.ask.offset == 0 && older == 0;
    let count = moments.len();
    t.end_note(&match (count, whole) {
        (1, true) => "1 Event".to_owned(),
        (n, true) => format!("{n} Events"),
        (n, false) => format!("{n} Events Around This Date"),
    });
    t.paged(page.ask.offset, older);
    if moments.is_empty() {
        t.empty(NO_EVENTS, None);
    }
    t.build().map_err(|e| e.to_string())
}

pub static DEFAULT: View = View {
    kind: "event-feed",
    view: "default",
    title: "Event Feed",
    group: "Overview",
    label: "Event Feed Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: feed_table, filter })),
};
