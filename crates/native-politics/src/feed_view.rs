use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use dataset::log::{Child, Filter};
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRIES;
use views::log::LogProgram;
use views::series::{LABELS, Labels};
use views::table::kinds;
use views::{Base, Beside, Family, OptionKind, OptionSpec, Options, Program, Read, View, WindowSide};
use widget_data::model::{Cell, Valid};
use widget_data::{Art, Bound, Text, TextValue, Value};
use widget_models::table::{Feed, TableBuilder, TableModel, Who, feed as key};

use crate::feed::{AIR_ACE_EVENT, BECAME_SUBJECT, CAPITULATED, FACTION_JOINED, FACTION_LEFT, FEED_LOG, NUCLEAR_STRIKE, PEACE, WAR_STARTED, column};

pub const NO_EVENTS: &str = "No Matching Events";
const NOT_A_READING: &str = "The log holds no reading here";
const NO_COUNTRY: &str = "The recording names no country here";
const NO_ACTOR: &str = "World news names no single country";
const NO_CHOICE: &str = "No option chosen was recorded for this event";
const NO_TARGETS: &str = "This moment names no other country";
const NO_VIEWERS: &str = "Only world news is seen by countries";
const NO_KIND: &str = "Country events, air ace events and world news are named by their title";

const fn switch(name: &'static str, label: &'static str, default: bool) -> OptionSpec {
    OptionSpec { name, label, kind: OptionKind::Toggle { default } }
}

pub const KINDS: [(OptionSpec, &str); 19] = [
    (switch(kinds::COUNTRY_EVENTS, "Country Events", true), COUNTRY_EVENT),
    (switch(kinds::WORLD_NEWS, "World News", true), NEWS_EVENT),
    (switch(kinds::AIR_ACE_EVENTS, "Air Ace Events", false), AIR_ACE_EVENT),
    (switch(kinds::WAR_DECLARED, "War Declared", true), WAR_DECLARED),
    (switch(kinds::WAR_STARTED, "War Started", true), WAR_STARTED),
    (switch(kinds::JOINED_WAR, "Joined A War", true), JOINED),
    (switch(kinds::CAPITULATED, "Capitulated", true), CAPITULATED),
    (switch(kinds::ANNEXED, "Annexed", true), "Annexed"),
    (switch(kinds::CEASED_TO_EXIST, "Ceased To Exist", true), "Ceased to exist"),
    (switch(kinds::PEACE, "Peace", true), PEACE),
    (switch(kinds::PEACE_CONFERENCE, "Peace Conference", false), "Peace conference"),
    (switch(kinds::STATE_TRANSFERRED, "State Transferred", true), "State transferred"),
    (switch(kinds::RELEASED, "Released", true), "Released"),
    (switch(kinds::CIVIL_WAR, "Civil War Transferred", true), "Civil war transferred"),
    (switch(kinds::NUCLEAR_STRIKE, "Nuclear Strike", true), NUCLEAR_STRIKE),
    (switch(kinds::JOINED_FACTION, "Joined Faction", true), FACTION_JOINED),
    (switch(kinds::LEFT_FACTION, "Left Faction", true), FACTION_LEFT),
    (switch(kinds::BECAME_SUBJECT, "Became Subject", true), BECAME_SUBJECT),
    (switch(kinds::GUARANTEED, "Guaranteed", true), "Guaranteed"),
];

const OPTIONS: &[OptionSpec] = &[
    COUNTRIES,
    KINDS[0].0,
    KINDS[1].0,
    KINDS[2].0,
    KINDS[3].0,
    KINDS[4].0,
    KINDS[5].0,
    KINDS[6].0,
    KINDS[7].0,
    KINDS[8].0,
    KINDS[9].0,
    KINDS[10].0,
    KINDS[11].0,
    KINDS[12].0,
    KINDS[13].0,
    KINDS[14].0,
    KINDS[15].0,
    KINDS[16].0,
    KINDS[17].0,
    KINDS[18].0,
];
const READS: &[Read] = &[Read { dataset: &FEED_LOG, params: &[] }, LABELS];

pub(crate) const COUNTRY_EVENT: &str = "Country event";
pub(crate) const NEWS_EVENT: &str = "News event";
#[cfg(test)]
const OPTION_CHOSEN: &str = "Option chosen";
const EVENT_WINDOW: &str = "Event window";
const WAR_DECLARED: &str = "War declared";
const JOINED: &str = "Joined a war";
const DESCRIPTION: &str = "Description";
const CHOSEN_OPTION: &str = "Chosen option";
const OPTION_OFFERED: &str = "Option offered";

fn filter(options: &Options) -> Option<Filter> {
    views::log::countries(&FEED_LOG, "country", options, COUNTRIES.name)
}

pub fn switch_of(kind: &str) -> Option<&'static OptionSpec> {
    KINDS.iter().find(|(_, k)| *k == kind).map(|(spec, _)| spec)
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

fn picture(cell: &Cell) -> Option<Art> {
    match cell {
        Cell::Art(art) => Some(art.clone()),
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
}

struct Window<'p> {
    hour: i32,
    actor: Option<u64>,
    title: TextValue,
    art: Option<Art>,
    children: &'p [Child],
}

impl Window<'_> {
    fn said(&self, what: &str) -> Vec<TextValue> {
        self.children.iter().filter(|c| words(&c.cells[column::KIND]) == Some(what)).map(|c| text(&c.cells[column::EVENT])).collect()
    }
}

struct Moment<'p> {
    key: String,
    hour: i32,
    class: Class,
    kind: &'p str,
    item: TextValue,
    art: Option<Art>,
    side: Option<u64>,
    others: Vec<u64>,
    seen: Vec<u64>,
    description: Option<TextValue>,
    chosen: Vec<TextValue>,
    offered: Vec<TextValue>,
}

fn class_of(kind: &str) -> Class {
    match kind {
        COUNTRY_EVENT | AIR_ACE_EVENT => Class::Country,
        NEWS_EVENT => Class::News,
        _ => Class::War,
    }
}

fn push(list: &mut Vec<u64>, slot: Option<u64>) {
    if let Some(slot) = slot.filter(|s| !list.contains(s)) {
        list.push(slot);
    }
}

fn moments(page: &Page) -> Vec<Moment<'_>> {
    let mut out: Vec<Moment<'_>> = Vec::new();
    let mut grouped: HashMap<(i32, &str, Option<u64>), usize> = HashMap::new();
    let mut news: HashMap<(i32, String), usize> = HashMap::new();
    let mut windows: Vec<Window<'_>> = Vec::new();
    for o in page.rows.iter().map(|row| &row.occurrence) {
        let hour = hour_of(&o.cells[column::DATE], o.born);
        let Some(kind) = words(&o.cells[column::KIND]) else { continue };
        if kind == EVENT_WINDOW {
            windows.push(Window { hour, actor: slot(&o.cells[column::ACTOR]), title: text(&o.cells[column::EVENT]), art: picture(&o.cells[column::ART]), children: &o.children });
            continue;
        }
        let Some(kind) = KINDS.iter().map(|(_, k)| *k).find(|k| *k == kind) else { continue };
        let class = class_of(kind);
        let (actor, target) = (slot(&o.cells[column::ACTOR]), slot(&o.cells[column::TARGET]));
        let choices = || o.children.iter().filter(|c| words(&c.cells[column::KIND]) == Some(CHOSEN_OPTION)).map(|c| text(&c.cells[column::EVENT]));
        let fresh = |side: Option<u64>| {
            let description = o.children.iter().find(|c| words(&c.cells[column::KIND]) == Some(DESCRIPTION)).map(|c| text(&c.cells[column::EVENT]));
            Moment { key: format!("{}-{}", o.born, o.id), hour, class, kind, item: text(&o.cells[column::EVENT]), art: picture(&o.cells[column::ART]), side, others: Vec::new(), seen: Vec::new(), description, chosen: choices().collect(), offered: Vec::new() }
        };
        match class {
            Class::Country => out.push(fresh(actor)),
            Class::News => {
                let named = words(&o.cells[column::EVENT]).unwrap_or_default().to_owned();
                match news.get(&(hour, named.clone())) {
                    Some(&at) => {
                        push(&mut out[at].seen, actor);
                        out[at].chosen.extend(choices());
                    }
                    None => {
                        let mut m = fresh(None);
                        push(&mut m.seen, actor);
                        news.insert((hour, named), out.len());
                        out.push(m);
                    }
                }
            }
            Class::War => match grouped.get(&(hour, kind, actor)) {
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
    for m in out.iter_mut().filter(|m| m.class != Class::War) {
        let mut seen = windows.iter().filter(|w| w.hour == m.hour && sees(m, w.actor) && matches!(w.title, TextValue::Known(_)));
        let window = match &m.item {
            TextValue::Known(item) => seen.find(|w| words_of(&w.title) == Some(item.as_str())),
            _ => match (seen.next(), seen.next()) {
                (Some(w), None) => {
                    if m.class == Class::Country {
                        m.item = w.title.clone();
                    }
                    Some(w)
                }
                _ => None,
            },
        };
        if let Some(w) = window {
            m.offered = w.said(OPTION_OFFERED);
            m.art = m.art.take().or_else(|| w.art.clone());
            if m.description.as_ref().is_none_or(|d| d.text().is_none()) {
                m.description = w.said(DESCRIPTION).into_iter().next().or(m.description.take());
            }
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

fn sees(m: &Moment<'_>, actor: Option<u64>) -> bool {
    match m.class {
        Class::Country => m.side == actor,
        Class::News => actor.is_some_and(|a| m.seen.contains(&a)),
        Class::War => false,
    }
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
    if m.class != Class::War {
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
        (PEACE, 0) => format!("Peace: {a}"),
        (PEACE, _) => format!("Peace: {a} And {them}"),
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

fn offered_options(m: &Moment<'_>) -> Vec<(TextValue, bool)> {
    let chosen = |o: &TextValue| m.chosen.iter().any(|c| words_of(c).is_some() && words_of(c) == words_of(o));
    let listed = &m.offered;
    let mut out: Vec<(TextValue, bool)> = listed.iter().map(|o| (o.clone(), chosen(o))).collect();
    out.extend(m.chosen.iter().filter(|c| !listed.iter().any(|o| words_of(o) == words_of(c))).map(|c| (c.clone(), true)));
    out
}

pub const DETAIL: &str = "game:event";
const NO_DESCRIPTION: &str = "The recording holds no description for this event";
const NO_PICTURE: &str = "This event names no picture";
const SUBJECT: &str = "event:";
const FIELD: char = '\u{1f}';
const ITEM: char = '\u{1e}';

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EventShown {
    pub news: bool,
    pub offered: bool,
    pub title: Result<String, String>,
    pub description: Result<String, String>,
    pub picture: Result<String, String>,
    pub options: Vec<(Result<String, String>, bool)>,
    pub seen: Vec<String>,
}

pub(crate) fn shown_text(text: &TextValue) -> Result<String, String> {
    let printed = widget_models::table::name_of(text);
    match text.text() {
        Some(_) => Ok(printed.drawn),
        None => Err(printed.reason.map_or(printed.drawn, |why| why.as_str().to_owned())),
    }
}

pub(crate) fn described_text(text: &TextValue) -> Result<String, String> {
    match text {
        TextValue::NotApplicable(why) => Ok(why.as_str().to_owned()),
        other => shown_text(other),
    }
}

fn named_title(m: &Moment<'_>) -> TextValue {
    m.item.clone()
}

pub(crate) fn picture_of(art: Option<&Art>) -> Result<String, String> {
    let Some(art) = art else { return Err(NO_PICTURE.to_owned()) };
    if let Some(why) = art.why_missing() {
        return Err(why.to_owned());
    }
    match dataset::art::parse(&art.handle) {
        Ok(dataset::art::Handle::Sprite { name, .. }) => Ok(name.to_owned()),
        Ok(_) => Err(format!("The event's picture {} is no sprite", art.short)),
        Err(why) => Err(why),
    }
}

fn put(out: &mut String, value: &Result<String, String>) {
    let (mark, words) = match value {
        Ok(words) => ('+', words),
        Err(why) => ('-', why),
    };
    out.push(mark);
    out.extend(words.chars().filter(|&c| c != FIELD && c != ITEM));
}

fn got(field: &str) -> Option<Result<String, String>> {
    let mut chars = field.chars();
    match chars.next()? {
        '+' => Some(Ok(chars.collect())),
        '-' => Some(Err(chars.collect())),
        _ => None,
    }
}

impl EventShown {
    pub fn subject(&self) -> String {
        let mut out = String::from(SUBJECT);
        out.push(if self.news { 'n' } else { 'c' });
        if self.offered {
            out.push('o');
        }
        for value in [&self.title, &self.description, &self.picture] {
            out.push(FIELD);
            put(&mut out, value);
        }
        out.push(FIELD);
        for (n, (option, picked)) in self.options.iter().enumerate() {
            if n > 0 {
                out.push(ITEM);
            }
            out.push(if *picked { '*' } else { ' ' });
            put(&mut out, option);
        }
        out.push(FIELD);
        out.push_str(&self.seen.iter().map(|s| s.replace([FIELD, ITEM], "")).collect::<Vec<_>>().join(&ITEM.to_string()));
        out
    }

    pub fn of(subject: &str) -> Option<Self> {
        let mut fields = subject.strip_prefix(SUBJECT)?.split(FIELD);
        let (news, offered) = match fields.next()? {
            "n" => (true, false),
            "c" => (false, false),
            "no" => (true, true),
            "co" => (false, true),
            _ => return None,
        };
        let (title, description, picture) = (got(fields.next()?)?, got(fields.next()?)?, got(fields.next()?)?);
        let options = fields.next()?.split(ITEM).filter(|o| !o.is_empty()).map(|o| {
            let picked = o.starts_with('*');
            Some((got(o.get(1..)?)?, picked))
        }).collect::<Option<Vec<_>>>()?;
        let seen = fields.next()?.split(ITEM).filter(|s| !s.is_empty()).map(str::to_owned).collect();
        fields.next().is_none().then_some(EventShown { news, offered, title, description, picture, options, seen })
    }
}

type Counts = Arc<[(Arc<str>, u64)]>;

static COUNTED: Mutex<Option<((usize, i32, u64), Counts)>> = Mutex::new(None);

pub fn is_shown_kind(cell: &Cell) -> bool {
    words(cell).is_some_and(|kind| KINDS.iter().any(|(_, k)| *k == kind))
}

pub fn count_occurrences<'a>(rows: impl IntoIterator<Item = &'a dataset::log::Occurrence>) -> Arc<[(Arc<str>, u64)]> {
    let mut tally: HashMap<&str, u64> = HashMap::new();
    let mut news: std::collections::HashSet<(i32, &str)> = std::collections::HashSet::new();
    let mut wars: Vec<(i32, &str, Option<u64>, Vec<u64>)> = Vec::new();
    let mut war_idx: HashMap<(i32, &str, Option<u64>), usize> = HashMap::new();
    for o in rows {
        let Some(kind) = words(&o.cells[column::KIND]) else { continue };
        let Some(kind) = KINDS.iter().map(|(_, k)| *k).find(|k| *k == kind) else { continue };
        let hour = hour_of(&o.cells[column::DATE], o.born);
        match class_of(kind) {
            Class::Country => *tally.entry(kind).or_default() += 1,
            Class::News => {
                if news.insert((hour, words(&o.cells[column::EVENT]).unwrap_or_default())) {
                    *tally.entry(kind).or_default() += 1;
                }
            }
            Class::War => {
                let (actor, target) = (slot(&o.cells[column::ACTOR]), slot(&o.cells[column::TARGET]));
                match war_idx.get(&(hour, kind, actor)) {
                    Some(&at) => push(&mut wars[at].3, target),
                    None => {
                        let mut others = Vec::new();
                        push(&mut others, target);
                        war_idx.insert((hour, kind, actor), wars.len());
                        wars.push((hour, kind, actor, others));
                    }
                }
            }
        }
    }
    let starts: Vec<(i32, Option<u64>, &[u64])> = wars.iter().filter(|(_, kind, ..)| *kind == WAR_DECLARED || *kind == WAR_STARTED).map(|(hour, _, side, others)| (*hour, *side, others.as_slice())).collect();
    let declared: std::collections::HashSet<(i32, Option<u64>)> = wars.iter().filter(|(_, kind, ..)| *kind == WAR_DECLARED).map(|(hour, _, side, _)| (*hour, *side)).collect();
    for (hour, kind, side, others) in &wars {
        let keep = match *kind {
            WAR_STARTED => !declared.contains(&(*hour, *side)),
            JOINED => !starts.iter().any(|(start_hour, start_side, start_others)| {
                let at_war = |s: &u64| Some(*s) == *start_side || start_others.contains(s);
                *start_hour == *hour && side.as_ref().is_some_and(at_war) && others.iter().all(at_war)
            }),
            _ => true,
        };
        if keep {
            *tally.entry(kind).or_default() += 1;
        }
    }
    KINDS.iter().map(|(spec, kind)| (Arc::from(spec.name), tally.get(kind).copied().unwrap_or(0))).collect()
}

fn counts(beside: &Beside<'_>) -> Option<Counts> {
    let Some(WindowSide::Read(slice)) = beside.window(&FEED_LOG) else { return None };
    let Base::Log(base) = &slice.window.base else { return None };
    let id = (Arc::as_ptr(&slice.window) as usize, slice.through, base.total);
    if let Some((at, counted)) = COUNTED.lock().ok()?.as_ref()
        && *at == id
    {
        return Some(Arc::clone(counted));
    }
    let page = views::log::page(slice, slice.through).ok()?;
    let counted = count_occurrences(page.rows.iter().map(|row| &row.occurrence));
    if let Ok(mut held) = COUNTED.lock() {
        *held = Some((id, Arc::clone(&counted)));
    }
    Some(counted)
}

fn table(look: Feed, options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let labels = Labels::of(beside);
    let mut moments = moments(page);
    moments.retain(|m| switch_of(m.kind).is_some_and(|spec| options.toggle(spec.name)));
    let mut t = TableBuilder::log(hour, None);
    t.feed(look);
    let none = |why: &str| Value::NotApplicable(reason(why));
    let date = t.date("date", "Date").hidden().id();
    let title_col = t.who(key::TITLE, "Event").id();
    let actor = t.who(key::ACTOR, "Country").absent_as(none(NO_ACTOR)).id();
    let chosen = t.text(key::CHOSEN, "Chosen").absent_as(none(NO_CHOICE)).id();
    let targets = t.flags(key::TARGETS, "Countries").absent_as(none(NO_TARGETS)).id();
    let seen = t.flags(key::SEEN, "Seen By").absent_as(none(NO_VIEWERS)).id();
    let kind_col = t.text(key::KIND, "Kind").absent_as(none(NO_KIND)).id();
    t.title(FEED_LOG.title).no_header().noun("Event", "Events");
    if let Some(counted) = counts(beside) {
        t.counts(counted.iter().cloned());
    }
    views::log::gaps(&mut t, page);
    for m in &moments {
        let named = title(m, &labels);
        let shown = match &m.art {
            Some(art) => Who::new(named.clone()).art(art.clone()),
            None => Who::new(named.clone()),
        };
        let mut r = t.row(&m.key).hour(m.hour).at(date, m.hour).name(named).who(title_col, shown);
        if let Some(side) = m.side {
            r = r.who(actor, flag(&labels, side));
        }
        if let Some(first) = m.chosen.first() {
            r = r.text(chosen, first.clone());
        }
        match m.class {
            Class::News => r = r.flags(seen, m.seen.iter().map(|&s| flag(&labels, s)).collect()),
            Class::War => r = r.flags(targets, m.others.iter().map(|&s| flag(&labels, s)).collect()).text(kind_col, known(&titled(m.kind))),
            Class::Country => {}
        }
        if m.class != Class::War {
            let shown = EventShown {
                news: m.class == Class::News,
                offered: !m.offered.is_empty(),
                title: shown_text(&named_title(m)),
                description: m.description.as_ref().map_or_else(|| Err(NO_DESCRIPTION.to_owned()), described_text),
                picture: picture_of(m.art.as_ref()),
                options: offered_options(m).iter().map(|(option, picked)| (shown_text(option), *picked)).collect(),
                seen: m.seen.iter().map(|&s| name(&labels, s).0).collect(),
            };
            let _ = r.detail(DETAIL, &shown.subject());
        }
    }
    let older = page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64));
    t.paged(page.ask.offset, older);
    if moments.is_empty() {
        let why = views::log::none_among(options, COUNTRIES.name, beside, page, |names| format!("No event has fired for {names}"), "No event has fired");
        t.empty(NO_EVENTS, why.as_deref());
    }
    t.build().map_err(views::not_built)
}

pub fn feed_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(Feed::Day, options, page, beside, hour)
}

pub fn feed_cards(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(Feed::Cards, options, page, beside, hour)
}

pub static DEFAULT: View = View {
    kind: "event-feed",
    view: "default",
    title: "Event Feed",
    group: "Overview",
    label: "Day",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: feed_table, filter })),
};

pub static CARDS: View = View {
    kind: "event-feed",
    view: "cards",
    title: "Event Feed",
    group: "Overview",
    label: "Cards",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: feed_cards, filter })),
};

#[cfg(test)]
mod tests {
    use super::*;
    use dataset::keyed::NameKey;
    use dataset::log::Occurrence;
    use dataset::log_read::{Ask, Cost, Row};

    fn row(id: u64, born: i32, kind: &str, event: &str, actor: Option<i64>, target: Option<i64>) -> Row {
        let mut cells = vec![Cell::Empty; 9];
        cells[column::DATE] = Cell::Int(i64::from(born));
        cells[column::KIND] = Cell::Text(known(kind));
        cells[column::EVENT] = if event.is_empty() { Cell::Empty } else { Cell::Text(known(event)) };
        if let Some(actor) = actor {
            cells[column::ACTOR] = Cell::Int(actor);
        }
        if let Some(target) = target {
            cells[column::TARGET] = Cell::Int(target);
        }
        Row { position: id, occurrence: Occurrence { born, id, index: Vec::new(), cells, children: Vec::new(), amended: None } }
    }

    #[test]
    fn counted_kinds_match_moments_and_shallow_naming_skips_non_news() {
        let rows = vec![
            row(1, 10, COUNTRY_EVENT, "Event A", Some(1), None),
            row(2, 10, COUNTRY_EVENT, "Event B", Some(2), None),
            row(3, 12, NEWS_EVENT, "World News", Some(1), None),
            row(4, 12, NEWS_EVENT, "World News", Some(2), None),
            row(5, 12, NEWS_EVENT, "Other News", Some(1), None),
            row(6, 15, OPTION_CHOSEN, "Event A", Some(1), None),
            row(7, 15, EVENT_WINDOW, "Event A", Some(1), None),
            row(8, 15, "Decision selected", "Build Roads", Some(1), None),
            row(9, 20, WAR_DECLARED, "", Some(1), Some(2)),
            row(10, 20, WAR_STARTED, "", Some(1), Some(2)),
            row(11, 20, JOINED, "", Some(1), Some(2)),
            row(12, 22, JOINED, "", Some(3), Some(2)),
            row(13, 24, AIR_ACE_EVENT, "Ace Promoted", Some(1), None),
        ];
        let page = Page { hour: 25, ask: Ask { offset: 0, limit: 100, filter: None }, total: rows.len() as u64, bounded: false, rows, gaps: Vec::new(), light: None, cost: Cost::default() };
        let tallied = count_occurrences(page.rows.iter().map(|row| &row.occurrence));
        let grouped = moments(&page);
        let mut by_kind: HashMap<&str, u64> = HashMap::new();
        for moment in &grouped {
            *by_kind.entry(moment.kind).or_default() += 1;
        }
        let expected: Vec<(Arc<str>, u64)> = KINDS.iter().map(|(spec, kind)| (Arc::from(spec.name), by_kind.get(kind).copied().unwrap_or(0))).collect();
        assert_eq!(&*tallied, expected.as_slice(), "shallow kind tally matches full moment grouping across events, news and wars");
        assert_eq!(tallied.iter().map(|(_, n)| n).sum::<u64>(), grouped.len() as u64, "every grouped moment is of a counted kind");
        assert_eq!(tallied.iter().find(|(name, _)| &**name == kinds::AIR_ACE_EVENTS).map(|(_, n)| *n), Some(1), "an air ace event is counted under its own switch, not as a country event");
        assert!(!is_shown_kind(&Cell::Text(known(OPTION_CHOSEN))) && !is_shown_kind(&Cell::Text(known(EVENT_WINDOW))), "option-chosen and event-window rows are not counted as events");

        let facts = dataset::Facts::default();
        let key = NameKey::List(vec![NameKey::List(vec![NameKey::Hour(12)]), NameKey::Code(0)]);
        let country_cells = &page.rows[0].occurrence.cells;
        assert_eq!(crate::feed::named_shallow(&facts, country_cells, Some(&key)), Some(vec![Cell::Int(12), Cell::Empty, Cell::Empty]));
        let news_cells = &page.rows[2].occurrence.cells;
        assert!(crate::feed::named_shallow(&facts, news_cells, Some(&key)).is_none(), "news events fall through to full naming for title deduplication");
    }
}
