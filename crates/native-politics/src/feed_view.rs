use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dataset::log::{Filter, Occurrence};
use dataset::log_read::Page;
use dataset::rows::reason;
use views::common::COUNTRIES;
use views::log::LogProgram;
use views::series::{Holding, LABELS, Labels};
use views::table::kinds;
use views::{Beside, Family, OptionKind, OptionSpec, Options, Program, Read, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Art, Bound, Text, TextValue, Value};
use widget_models::table::{Feed, TableBuilder, TableModel, Who, feed as key};

use crate::feed::{AIR_ACE_EVENT, BECAME_SUBJECT, CAPITULATED, FACTION_JOINED, FACTION_LEFT, FEED_LOG, NUCLEAR_STRIKE, PEACE, WAR_STARTED, column};

pub const NO_EVENTS: &str = "No Matching Events";
pub const NO_EVENTS_UNFILTERED: &str = "No Events";
const NOT_A_READING: &str = "The log holds no reading here";
const NO_COUNTRY: &str = "The recording names no country here";
const NO_ACTOR: &str = "World news names no single country";
const NO_CHOICE: &str = "No option chosen was recorded for this event";
const SELECT_RECIPIENT: &str = "Select a recipient to see their response";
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
    views::log::SEARCH,
    COUNTRIES,
    OptionSpec { label: "World News As", ..views::common::FOLLOW },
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

#[derive(Clone)]
pub struct FeedEntry {
    source: usize,
    kind: &'static str,
    hour: i32,
    actor: Option<u64>,
    target: Option<u64>,
    dispatch: Option<Arc<str>>,
}

pub fn kind_of(kind: &str) -> Option<&'static str> {
    if kind == EVENT_WINDOW {
        Some(EVENT_WINDOW)
    } else {
        KINDS.iter().find(|(_, k)| *k == kind).map(|(_, k)| *k)
    }
}

pub const NEWS_KIND: &str = NEWS_EVENT;

impl FeedEntry {
    pub fn source(&self) -> usize {
        self.source
    }

    pub fn from_parts(source: usize, kind: &'static str, hour: i32, actor: Option<u64>, target: Option<u64>, dispatch: Option<Arc<str>>) -> Self {
        Self { source, kind, hour, actor, target, dispatch }
    }

    pub fn of(source: usize, o: &Occurrence) -> Option<Self> {
        let kind = kind_of(words(&o.cells[column::KIND])?)?;
        Some(Self {
            source,
            kind,
            hour: hour_of(&o.cells[column::DATE], o.born),
            actor: slot(&o.cells[column::ACTOR]),
            target: slot(&o.cells[column::TARGET]),
            dispatch: if kind == NEWS_EVENT {
                o.children.iter().find_map(crate::feed::description_token).or_else(|| words(&o.cells[column::EVENT])).map(Arc::from)
            } else {
                None
            },
        })
    }
}

struct IndexGroup {
    kind: &'static str,
    hour: i32,
    rows: std::ops::Range<u32>,
    windows: std::ops::Range<u32>,
}

struct FeedGroup {
    kind: &'static str,
    rows: Vec<usize>,
    windows: Vec<usize>,
    hour: i32,
    actor: Option<u64>,
    targets: Vec<u64>,
    viewers: Vec<u64>,
}

impl FeedGroup {
    fn new(entry: &FeedEntry) -> Self {
        Self { kind: entry.kind, rows: Vec::new(), windows: Vec::new(), hour: entry.hour, actor: entry.actor, targets: Vec::new(), viewers: Vec::new() }
    }
}

fn groups(entries: &[FeedEntry]) -> Vec<FeedGroup> {
    let mut out = Vec::new();
    let mut news = HashMap::new();
    let mut wars = HashMap::new();
    let mut windows = HashMap::<_, Vec<usize>>::new();
    let mut seen = HashSet::new();
    let mut targets = HashSet::new();
    for e in entries {
        let mut new = || {
            out.push(FeedGroup::new(e));
            out.len() - 1
        };
        let at = match e.kind {
            EVENT_WINDOW => {
                windows.entry((e.hour, e.actor)).or_default().push(e.source);
                continue;
            }
            NEWS_EVENT => match e.dispatch.as_deref() {
                Some(name) => *news.entry((e.hour, name)).or_insert_with(new),
                None => new(),
            },
            COUNTRY_EVENT | AIR_ACE_EVENT => new(),
            _ => *wars.entry((e.hour, e.kind, e.actor)).or_insert_with(new),
        };
        let group = &mut out[at];
        group.rows.push(e.source);
        match class_of(e.kind) {
            Class::News => {
                if let Some(actor) = e.actor
                    && seen.insert((at, actor))
                {
                    group.viewers.push(actor);
                }
            }
            Class::War => {
                if let Some(target) = e.target
                    && targets.insert((at, target))
                {
                    group.targets.push(target);
                }
            }
            Class::Country => {}
        }
    }
    let mut starts = HashMap::<i32, Vec<HashSet<u64>>>::new();
    for group in &out {
        if matches!(group.kind, WAR_DECLARED | WAR_STARTED) {
            starts.entry(group.hour).or_default().push(group.actor.into_iter().chain(group.targets.iter().copied()).collect());
        }
    }
    out.retain(|group| match group.kind {
        WAR_STARTED => !wars.contains_key(&(group.hour, WAR_DECLARED, group.actor)),
        JOINED => !starts.get(&group.hour).is_some_and(|sets| sets.iter().any(|set| {
            group.actor.is_some_and(|side| set.contains(&side)) && group.targets.iter().all(|target| set.contains(target))
        })),
        _ => true,
    });
    if !windows.is_empty() {
        for group in &mut out {
            let mut attach = |actor| {
                if let Some(rows) = windows.get(&(group.hour, actor)) {
                    group.windows.extend(rows);
                }
            };
            match class_of(group.kind) {
                Class::Country => attach(group.actor),
                Class::News => group.viewers.iter().copied().for_each(|actor| attach(Some(actor))),
                Class::War => {}
            }
        }
    }
    out.sort_by_key(|group| group.hour);
    out
}

struct HourGroup<'a> {
    kind: &'static str,
    actor: Option<u64>,
    dispatch: Option<&'a str>,
    rows: Vec<usize>,
    targets: Vec<u64>,
    viewers: Vec<u64>,
}

fn kind_enabled_mask(enabled: &[&str]) -> u32 {
    let mut mask = 0u32;
    for (bit, (spec, _)) in KINDS.iter().enumerate() {
        if enabled.contains(&spec.name) {
            mask |= 1u32 << bit;
        }
    }
    mask
}

fn kind_bit(kind: &'static str) -> Option<u32> {
    KINDS.iter().position(|(_, k)| std::ptr::eq(*k, kind) || *k == kind).map(|b| 1u32 << b)
}

fn build_groups(entries: &[FeedEntry], enabled: &[&str]) -> (Vec<IndexGroup>, Vec<usize>, Vec<usize>) {
    let mask = kind_enabled_mask(enabled);
    if entries.is_empty() || mask == 0 {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let need_windows = (mask & (kind_bit(COUNTRY_EVENT).unwrap_or(0) | kind_bit(NEWS_EVENT).unwrap_or(0))) != 0;
    let joined_enabled = (mask & kind_bit(JOINED).unwrap_or(0)) != 0;
    let war_started_enabled = (mask & kind_bit(WAR_STARTED).unwrap_or(0)) != 0;

    // Sort only relevant entries by (hour, original_index).
    // All grouping, window attachment, and war-start suppression rules are strictly local to one hour.
    let mut order: Vec<(i32, u32)> = Vec::with_capacity(entries.len());
    let mut sorted = true;
    let mut prev_hour = i32::MIN;
    for (idx, e) in entries.iter().enumerate() {
        let keep = match e.kind {
            EVENT_WINDOW => need_windows,
            WAR_DECLARED => (mask & kind_bit(WAR_DECLARED).unwrap_or(0)) != 0 || war_started_enabled || joined_enabled,
            WAR_STARTED => war_started_enabled || joined_enabled,
            other => kind_bit(other).is_some_and(|b| (mask & b) != 0),
        };
        if !keep {
            continue;
        }
        if e.hour < prev_hour {
            sorted = false;
        }
        prev_hour = e.hour;
        order.push((e.hour, idx as u32));
    }
    if !sorted {
        order.sort_unstable();
    }

    let mut visible: Vec<IndexGroup> = Vec::with_capacity(order.len() / 2 + 16);
    let mut rows_arena: Vec<usize> = Vec::with_capacity(order.len());
    let mut windows_arena: Vec<usize> = Vec::new();

    let mut hour_groups: Vec<HourGroup<'_>> = Vec::with_capacity(16);
    let mut hour_windows: Vec<(Option<u64>, usize)> = Vec::with_capacity(8);
    let mut hour_starts: Vec<Vec<u64>> = Vec::with_capacity(4);

    let mut pos = 0usize;
    while pos < order.len() {
        let hour = order[pos].0;
        let mut end = pos + 1;
        while end < order.len() && order[end].0 == hour {
            end += 1;
        }
        hour_groups.clear();
        hour_windows.clear();

        for &(_, idx) in &order[pos..end] {
            let e = &entries[idx as usize];
            if e.kind == EVENT_WINDOW {
                hour_windows.push((e.actor, e.source));
                continue;
            }
            let at = match e.kind {
                NEWS_EVENT => match e.dispatch.as_deref() {
                    Some(name) => {
                        if let Some(found) = hour_groups.iter().position(|g| g.kind == NEWS_EVENT && g.dispatch == Some(name)) {
                            found
                        } else {
                            hour_groups.push(HourGroup { kind: e.kind, actor: e.actor, dispatch: Some(name), rows: Vec::new(), targets: Vec::new(), viewers: Vec::new() });
                            hour_groups.len() - 1
                        }
                    }
                    None => {
                        hour_groups.push(HourGroup { kind: e.kind, actor: e.actor, dispatch: None, rows: Vec::new(), targets: Vec::new(), viewers: Vec::new() });
                        hour_groups.len() - 1
                    }
                },
                COUNTRY_EVENT | AIR_ACE_EVENT => {
                    hour_groups.push(HourGroup { kind: e.kind, actor: e.actor, dispatch: None, rows: Vec::new(), targets: Vec::new(), viewers: Vec::new() });
                    hour_groups.len() - 1
                }
                _ => {
                    if let Some(found) = hour_groups.iter().position(|g| g.kind == e.kind && g.actor == e.actor) {
                        found
                    } else {
                        hour_groups.push(HourGroup { kind: e.kind, actor: e.actor, dispatch: None, rows: Vec::new(), targets: Vec::new(), viewers: Vec::new() });
                        hour_groups.len() - 1
                    }
                }
            };
            let group = &mut hour_groups[at];
            group.rows.push(e.source);
            match class_of(e.kind) {
                Class::News => {
                    if let Some(actor) = e.actor
                        && !group.viewers.contains(&actor)
                    {
                        group.viewers.push(actor);
                    }
                }
                Class::War => {
                    if let Some(target) = e.target
                        && !group.targets.contains(&target)
                    {
                        group.targets.push(target);
                    }
                }
                Class::Country => {}
            }
        }

        let has_war_started = hour_groups.iter().any(|g| g.kind == WAR_STARTED);
        let has_joined = hour_groups.iter().any(|g| g.kind == JOINED);
        hour_starts.clear();
        if has_joined {
            for group in &hour_groups {
                if matches!(group.kind, WAR_DECLARED | WAR_STARTED) {
                    let mut sides = Vec::with_capacity(group.targets.len() + 1);
                    if let Some(actor) = group.actor {
                        sides.push(actor);
                    }
                    sides.extend(group.targets.iter().copied());
                    hour_starts.push(sides);
                }
            }
        }

        for group in &hour_groups {
            if !kind_bit(group.kind).is_some_and(|b| (mask & b) != 0) {
                continue;
            }
            if group.kind == WAR_STARTED && has_war_started && hour_groups.iter().any(|g| g.kind == WAR_DECLARED && g.actor == group.actor) {
                continue;
            }
            if group.kind == JOINED
                && hour_starts.iter().any(|sides| {
                    group.actor.is_some_and(|side| sides.contains(&side))
                        && group.targets.iter().all(|target| sides.contains(target))
                })
            {
                continue;
            }
            let r_start = rows_arena.len() as u32;
            rows_arena.extend_from_slice(&group.rows);
            let r_end = rows_arena.len() as u32;

            let w_start = windows_arena.len() as u32;
            if !hour_windows.is_empty() {
                match class_of(group.kind) {
                    Class::Country => {
                        for &(w_actor, w_src) in &hour_windows {
                            if w_actor == group.actor {
                                windows_arena.push(w_src);
                            }
                        }
                    }
                    Class::News => {
                        for &actor in &group.viewers {
                            for &(w_actor, w_src) in &hour_windows {
                                if w_actor == Some(actor) {
                                    windows_arena.push(w_src);
                                }
                            }
                        }
                    }
                    Class::War => {}
                }
            }
            let w_end = windows_arena.len() as u32;

            visible.push(IndexGroup { kind: group.kind, hour, rows: r_start..r_end, windows: w_start..w_end });
        }

        pos = end;
    }

    (visible, rows_arena, windows_arena)
}

pub struct FeedIndex {
    entries: Arc<Vec<FeedEntry>>,
    entry_len: usize,
    visible: Vec<IndexGroup>,
    rows_arena: Vec<usize>,
    windows_arena: Vec<usize>,
}

impl FeedIndex {
    pub fn new(entries: Vec<FeedEntry>, enabled: &[&str]) -> Self {
        let len = entries.len();
        Self::from_prefix(Arc::new(entries), len, enabled)
    }

    pub fn from_prefix(entries: Arc<Vec<FeedEntry>>, entry_len: usize, enabled: &[&str]) -> Self {
        let len = entry_len.min(entries.len());
        let (visible, rows_arena, windows_arena) = build_groups(&entries[..len], enabled);
        Self { entries, entry_len: len, visible, rows_arena, windows_arena }
    }

    pub fn entries_slice(&self) -> &[FeedEntry] {
        &self.entries[..self.entry_len]
    }

    pub fn entries_arc(&self) -> Option<Arc<Vec<FeedEntry>>> {
        (self.entry_len == self.entries.len()).then(|| Arc::clone(&self.entries))
    }

    pub fn total(&self) -> u64 {
        self.visible.len() as u64
    }

    pub fn page(&self, offset: u64, limit: u32) -> Vec<(u64, usize)> {
        let end = self.total().saturating_sub(offset) as usize;
        let start = end.saturating_sub(limit as usize);
        let mut rows = Vec::new();
        let mut windows = HashSet::new();
        for (position, group) in self.visible[start..end].iter().enumerate() {
            let at = (start + position) as u64;
            let g_rows = &self.rows_arena[group.rows.start as usize..group.rows.end as usize];
            let g_wins = &self.windows_arena[group.windows.start as usize..group.windows.end as usize];
            rows.extend(g_rows.iter().map(|&row| (at, row)));
            rows.extend(g_wins.iter().filter(|&&row| windows.insert(row)).map(|&row| (at, row)));
        }
        rows
    }

    /// Returns `(position, source, full_detail)` for the page slice.
    /// For `News event` groups (which can have 100+ country viewers), only the displayed
    /// recipient (or first viewer) and its matching event window need full scripted naming
    /// and children; all other viewer rows stay shallow for viewer-flag attribution.
    pub fn page_plan(&self, offset: u64, limit: u32, is_recipient: impl Fn(i32, u64) -> bool) -> Vec<(u64, usize, bool)> {
        let end = self.total().saturating_sub(offset) as usize;
        let start = end.saturating_sub(limit as usize);
        let slice = self.entries_slice();
        let sorted = slice.is_sorted_by_key(|e| e.source);
        let by_source: Option<HashMap<usize, Option<u64>>> = (!sorted).then(|| slice.iter().map(|e| (e.source, e.actor)).collect());
        let actor_of = |source: usize| -> Option<u64> {
            if let Some(map) = &by_source {
                map.get(&source).copied().flatten()
            } else {
                slice.binary_search_by_key(&source, |e| e.source).ok().and_then(|i| slice[i].actor)
            }
        };
        let mut rows = Vec::new();
        let mut windows: HashMap<usize, usize> = HashMap::new();
        for (position, group) in self.visible[start..end].iter().enumerate() {
            let at = (start + position) as u64;
            let g_rows = &self.rows_arena[group.rows.start as usize..group.rows.end as usize];
            let g_wins = &self.windows_arena[group.windows.start as usize..group.windows.end as usize];
            if group.kind == NEWS_EVENT {
                let first_source = g_rows.first().copied();
                let mut content_actors: Vec<Option<u64>> = Vec::with_capacity(2);
                let mut recipient_found = false;
                for &row in g_rows {
                    let actor = actor_of(row);
                    let is_first = Some(row) == first_source;
                    let is_chosen = !recipient_found && actor.is_some_and(|slot| is_recipient(group.hour, slot));
                    if is_chosen {
                        recipient_found = true;
                    }
                    let full = is_first || is_chosen;
                    if full && !content_actors.contains(&actor) {
                        content_actors.push(actor);
                    }
                    rows.push((at, row, full));
                }
                for &win in g_wins {
                    let actor = actor_of(win);
                    if !content_actors.contains(&actor) {
                        continue;
                    }
                    if let Some(&idx) = windows.get(&win) {
                        rows[idx].2 = true;
                    } else {
                        windows.insert(win, rows.len());
                        rows.push((at, win, true));
                    }
                }
            } else {
                for &row in g_rows {
                    rows.push((at, row, true));
                }
                for &win in g_wins {
                    if let Some(&idx) = windows.get(&win) {
                        rows[idx].2 = true;
                    } else {
                        windows.insert(win, rows.len());
                        rows.push((at, win, true));
                    }
                }
            }
        }
        rows
    }
}

struct Moment {
    key: String,
    hour: i32,
    class: Class,
    kind: &'static str,
    item: TextValue,
    art: Option<Art>,
    side: Option<u64>,
    others: Vec<u64>,
    seen: Vec<u64>,
    description: Option<TextValue>,
    chosen: Option<TextValue>,
    offered: Vec<TextValue>,
}

fn class_of(kind: &str) -> Class {
    match kind {
        COUNTRY_EVENT | AIR_ACE_EVENT => Class::Country,
        NEWS_EVENT => Class::News,
        _ => Class::War,
    }
}

fn said<'a>(o: &'a Occurrence, what: &'a str) -> impl Iterator<Item = TextValue> + 'a {
    o.children.iter().filter(move |c| words(&c.cells[column::KIND]) == Some(what)).map(|c| text(&c.cells[column::EVENT]))
}

fn perspective<'a>(labels: &'a Labels, tag: Option<&'a str>) -> impl Fn(&FeedGroup) -> Option<u64> + 'a {
    let slots = tag.map(|tag| labels.slots(tag));
    move |group| {
        if group.kind != NEWS_EVENT {
            return group.actor;
        }
        let Some(tag) = tag else {
            return match group.viewers.as_slice() {
                [only] => Some(*only),
                _ => None,
            };
        };
        if let Some(tenancy) = labels.tenancy() {
            let [country] = tenancy.countries(tag) else { return None };
            group.viewers.iter().copied().find(|&s| tenancy.at(s, group.hour) == Holding::One(*country))
        } else {
            let [slot] = slots.as_deref()? else { return None };
            group.viewers.contains(slot).then_some(*slot)
        }
    }
}

fn moments(page: &Page, select: impl Fn(&FeedGroup) -> Option<u64>) -> Vec<Moment> {
    let at = |i: usize| &page.rows[i].occurrence;
    let entries: Vec<_> = (0..page.rows.len()).filter_map(|i| FeedEntry::of(i, at(i))).collect();
    let grouped = groups(&entries);
    let mut fired = HashMap::new();
    for entry in &entries {
        if matches!(entry.kind, NEWS_EVENT | COUNTRY_EVENT | AIR_ACE_EVENT) {
            *fired.entry((entry.hour, entry.actor)).or_insert(0) += 1;
        }
    }
    grouped.into_iter().map(|group| {
        let first = at(group.rows[0]);
        let class = class_of(group.kind);
        let side = select(&group);
        let recipient = match class {
            Class::News => side.and_then(|id| group.rows.iter().copied().map(at).find(|o| slot(&o.cells[column::ACTOR]) == Some(id))),
            _ => Some(first),
        };
        let content = recipient.unwrap_or(first);
        let actor = slot(&content.cells[column::ACTOR]);
        let mut item = text(&content.cells[column::EVENT]);
        let mut art = picture(&content.cells[column::ART]);
        let mut description = said(content, DESCRIPTION).next();
        let chosen = recipient.and_then(|o| said(o, CHOSEN_OPTION).next());
        let mut offered = Vec::new();
        let windows = group.windows.iter().copied().map(at).filter(|w| slot(&w.cells[column::ACTOR]) == actor);
        let mut matching = windows.filter(|w| match &item {
            TextValue::Known(title) => words(&w.cells[column::EVENT]) == Some(title.as_str()),
            _ => fired.get(&(group.hour, actor)) == Some(&1),
        });
        if let (Some(w), None) = (matching.next(), matching.next()) {
            if matches!(w.cells[column::EVENT], Cell::Text(TextValue::Known(_))) {
                item = text(&w.cells[column::EVENT]);
            }
            art = picture(&w.cells[column::ART]).or(art);
            if let Some(value @ TextValue::Known(_)) = said(w, DESCRIPTION).next() {
                description = Some(value);
            }
            if recipient.is_some() {
                offered = said(w, OPTION_OFFERED).collect();
            }
        }
        Moment {
            key: format!("{}-{}", first.born, first.id),
            hour: group.hour,
            class,
            kind: group.kind,
            item,
            art,
            side,
            others: group.targets,
            seen: group.viewers,
            description,
            chosen,
            offered,
        }
    }).collect()
}

fn words_of(text: &TextValue) -> Option<&str> {
    text.text().map(Text::as_str)
}

fn name(labels: &Labels, slot: u64, hour: i32) -> (String, Option<widget_data::Reason>) {
    let (named, _, _) = if labels.tenancy().is_some() { labels.who_at(slot, hour) } else { labels.who(slot) };
    let why = match &named {
        TextValue::Known(_) => None,
        TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason) => Some(reason.clone()),
    };
    (widget_models::table::name_of(&named).drawn, why)
}

fn title(m: &Moment, labels: &Labels) -> TextValue {
    if m.class != Class::War {
        return m.item.clone();
    }
    let mut missing = None;
    let mut named = |slot: Option<u64>| match slot {
        Some(slot) => {
            let (words, why) = name(labels, slot, m.hour);
            missing = missing.take().or(why);
            words
        }
        None => {
            missing.get_or_insert_with(|| reason(NO_COUNTRY));
            widget_data::missing::BLANK_VALUE.to_owned()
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

fn flag(labels: &Labels, slot: u64, hour: i32) -> Who {
    let (name, paint, art) = if labels.tenancy().is_some() { labels.who_at(slot, hour) } else { labels.who(slot) };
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

fn offered_options(m: &Moment) -> Vec<(TextValue, bool)> {
    if m.class == Class::News {
        return match (&m.chosen, m.offered.as_slice()) {
            (Some(answer), _) => vec![(answer.clone(), true)],
            (None, [only]) => vec![(only.clone(), false)],
            _ => Vec::new(),
        };
    }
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
    pub options_note: Option<String>,
    pub seen: Vec<String>,
}

pub(crate) fn shown_text(text: &TextValue) -> Result<String, String> {
    match text {
        TextValue::Known(_) | TextValue::Partial { .. } => Ok(widget_models::table::name_of(text).drawn),
        TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why) => Err(why.as_str().to_owned()),
    }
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
        if let Some(note) = &self.options_note {
            out.push(FIELD);
            out.extend(note.chars().filter(|&c| c != FIELD));
        }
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
        let options_note = fields.next().map(str::to_owned);
        fields.next().is_none().then_some(EventShown { news, offered, title, description, picture, options, options_note, seen })
    }
}

pub fn is_shown_kind(cell: &Cell) -> bool {
    words(cell).is_some_and(|kind| switch_of(kind).is_some())
}

pub fn count_occurrences<'a>(rows: impl IntoIterator<Item = &'a Occurrence>) -> Arc<[(Arc<str>, u64)]> {
    let entries: Vec<_> = rows.into_iter().enumerate().filter_map(|(i, o)| FeedEntry::of(i, o)).collect();
    let mut tally = HashMap::new();
    for group in groups(&entries) {
        *tally.entry(group.kind).or_default() += 1;
    }
    KINDS.iter().map(|(spec, kind)| (Arc::from(spec.name), tally.get(kind).copied().unwrap_or(0))).collect()
}

fn table(look: Feed, options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let labels = Labels::of(beside);
    let country = views::series::single_country_tag(options).or_else(|| options.country(views::common::FOLLOW.name));
    let mut moments = moments(page, perspective(&labels, country));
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
    views::log::gaps(&mut t, page);
    for m in &moments {
        let named = title(m, &labels);
        let shown = match &m.art {
            Some(art) => Who::new(named.clone()).art(art.clone()),
            None => Who::new(named.clone()),
        };
        let mut r = t.row(&m.key).hour(m.hour).at(date, m.hour).name(named).who(title_col, shown);
        if let Some(side) = m.side {
            r = r.who(actor, flag(&labels, side, m.hour));
        }
        let options_note = (m.class == Class::News && m.side.is_none() && !m.seen.is_empty()).then_some(SELECT_RECIPIENT);
        if let Some(note) = options_note {
            r = r.text(chosen, TextValue::NotApplicable(reason(note)));
        } else if let Some(first) = &m.chosen {
            r = r.text(chosen, first.clone());
        }
        match m.class {
            Class::News => r = r.flags(seen, m.seen.iter().map(|&s| flag(&labels, s, m.hour)).collect()),
            Class::War => r = r.flags(targets, m.others.iter().map(|&s| flag(&labels, s, m.hour)).collect()).text(kind_col, known(&titled(m.kind))),
            Class::Country => {}
        }
        if m.class != Class::War {
            let shown = EventShown {
                news: m.class == Class::News,
                offered: !m.offered.is_empty(),
                title: shown_text(&m.item),
                description: m.description.as_ref().map_or_else(|| Err(NO_DESCRIPTION.to_owned()), shown_text),
                picture: picture_of(m.art.as_ref()),
                options: offered_options(m).iter().map(|(option, picked)| (shown_text(option), *picked)).collect(),
                options_note: options_note.map(str::to_owned),
                seen: m.seen.iter().map(|&s| name(&labels, s, m.hour).0).collect(),
            };
            let _ = r.detail(DETAIL, "Event", &shown.subject());
        }
    }
    let older = page.rows.iter().map(|row| row.position).min().unwrap_or(0);
    t.paged(page.ask.offset, older);
    if moments.is_empty() {
        t.empty_matching(NO_EVENTS, NO_EVENTS_UNFILTERED);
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
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: feed_table, filter, sift: views::log::searched })),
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
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: feed_cards, filter, sift: views::log::searched })),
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
        let page = Page { hour: 25, ask: Ask { offset: 0, limit: 100, filter: None, sift: Default::default() }, total: rows.len() as u64, bounded: false, rows, gaps: Vec::new(), light: None, cost: Cost::default() };
        let tallied = count_occurrences(page.rows.iter().map(|row| &row.occurrence));
        let grouped = moments(&page, |group| group.actor);
        let index: Vec<_> = page.rows.iter().enumerate().filter_map(|(i, row)| FeedEntry::of(i, &row.occurrence)).collect();
        let projected = FeedIndex::new(index, &[kinds::WORLD_NEWS, kinds::WAR_STARTED, kinds::JOINED_WAR]);
        assert_eq!(projected.total(), 3, "two headlines and a later joining, after suppressing redundant war starts");
        assert_eq!(projected.page(0, 2), [(1, 4), (2, 11)]);
        assert_eq!(projected.page(2, 2), [(0, 2), (0, 3)], "a page boundary never splits the recipients of a dispatch");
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
        let token = NameKey::Recorded(Arc::from("world_report"));
        let keyed = NameKey::List(vec![NameKey::List(vec![NameKey::Hour(12)]), NameKey::List(vec![NameKey::Code(2), token, NameKey::Code(0)])]);
        let shallow = crate::feed::named_shallow(&facts, news_cells, Some(&keyed)).unwrap();
        assert_eq!(words(&shallow[1]), Some("world_report"), "one dispatch groups independently of each recipient's localised title");
    }
}
