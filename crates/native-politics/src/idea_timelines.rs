use std::collections::{BTreeMap, BTreeSet};

use dataset::State;
use dataset::stream::{Dark, Record};
use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use views::common::COUNTRY;
use views::series::{HOLDERS, Labels};
use views::{Base, Beside, Choose, Choices, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Side, Slice, Stepping, Unset, View};
use widget_data::date::format_day;
use widget_data::model::{Cell, Darkness, Paint, RowKey, Valid};
use widget_data::value::Reason;
use widget_data::{Art, Text, TextValue};
use widget_models::timeline::{Since, TimelineBuilder, TimelineDelta, TimelineModel, Until};

pub const ALL_CATEGORIES: &str = "All Categories";

use crate::ideas::{
    CAT_NAME_AT, CAT_NOTE_AT, CAT_ORDER_AT, CAT_PARENT_AT, CAT_SEATS_AT, CAT_SLOT_AT, CAT_SLOT_NAME_AT, CATEGORIES, IDEAS, KIND_AT, NAME_AT, NAMES, NAMES_ART_AT, NAMES_CATEGORY_KEY_AT, NAMES_SLOT_KEY_AT,
    advisor_character_id, is_spirit, run_idea, run_slot,
};

pub const SPIRITS_CHOOSE: &str = "Choose a country to see its national spirits over time.";
pub const IDEAS_CHOOSE: &str = "Choose a country to see its laws, advisors and other ideas over time.";
pub const NO_SPIRITS: &str = "No National Spirits";
pub const NO_IDEAS: &str = "No Idea Slots Recorded";
pub const NOT_ACTIVE: &str = "Not Active";
pub const EMPTY: &str = "Empty";
const NOT_HISTORY: &str = "This timeline reads a history window, and its source answered another kind";
const NO_HOLDERS: &str = "This timeline reads no holder history (world.holders), so the chosen country cannot be followed through its slots.";
const UNREASONED: &str = "The recording gives no reason.";
const UNNAMED: &str = "politics.idea-names holds no row for this idea at this hour";
const NOT_READ: &str = "This timeline reads no idea names (politics.idea-names), so its ideas are not named.";

pub const ENDED: OptionSpec = OptionSpec {
    name: "ended",
    label: "Ended Spirits",
    kind: OptionKind::Choice { choices: &[("shown", "Shown"), ("hidden", "Hidden")], default: "shown" },
};

pub const ICONS: OptionSpec = OptionSpec { name: views::chart::ICONS_ON_BARS, label: "Icons On Bars", kind: OptionKind::Toggle { default: true } };

pub static CATEGORY_CHOICES: Choices = Choices {
    dataset: &CATEGORIES,
    key: "",
    label: "name",
    art: None,
    group: None,
    choose: "Choose Idea Categories",
    find: "Find A Category",
    every: Some((ALL_CATEGORIES, ALL_CATEGORIES)),
    unset: Unset::Every,
};

pub const CATEGORIES_OPTION: OptionSpec = OptionSpec {
    name: "categories",
    label: "Category",
    kind: OptionKind::Rows(&CATEGORY_CHOICES),
};

const SPIRIT_OPTIONS: &[OptionSpec] = &[COUNTRY, ENDED, ICONS, views::chart::WINDOW];
const SPIRIT_READS: &[Read] = &[Read { dataset: &IDEAS, params: &[] }, HOLDERS, Read { dataset: &NAMES, params: &[] }];

const IDEA_OPTIONS: &[OptionSpec] = &[COUNTRY, CATEGORIES_OPTION, ICONS, views::chart::WINDOW];
const IDEA_READS: &[Read] = &[Read { dataset: &IDEAS, params: &[] }, HOLDERS, Read { dataset: &NAMES, params: &[] }, Read { dataset: &CATEGORIES, params: &[] }];

fn reason(text: &str) -> Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
}

fn known_text(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(UNREASONED)), TextValue::Known)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    Spirits,
    Slotted,
}

pub(crate) struct Names<'a> {
    state: Option<&'a State>,
    why: Option<widget_data::missing::Missing>,
}

impl<'a> Names<'a> {
    pub(crate) fn of(beside: &'a Beside<'_>) -> Names<'a> {
        match beside.of(&NAMES) {
            Some(Side::Read(state)) if state.missing.is_none() => Names { state: Some(state.as_ref()), why: None },
            Some(Side::Read(state)) => Names { state: None, why: state.missing.clone() },
            Some(Side::Without(why)) => Names { state: None, why: Some(why.clone()) },
            None => Names { state: None, why: Some(NOT_READ.into()) },
        }
    }

    fn row(&self, tag: &str, idea: u32, character: Option<u32>) -> Option<usize> {
        let table = &self.state?.table;
        if let Some(cid) = character
            && let Some(pos) = table.position(&RowKey::new(format!("{tag}/{idea}@{cid}")))
        {
            return Some(pos);
        }
        if let Some(pos) = table.position(&RowKey::new(format!("{tag}/{idea}"))) {
            return Some(pos);
        }
        table.position(&RowKey::new(format!("#{idea}")))
    }

    pub(crate) fn text(&self, tag: &str, idea: u32, character: Option<u32>, at: usize) -> TextValue {
        let Some(state) = self.state else { return TextValue::NotRecorded(reason(self.why.as_ref().map_or(NOT_READ, |why| why.as_str()))) };
        match self.row(tag, idea, character).map(|row| state.table.cell(row, at)) {
            Some(Cell::Text(text)) => text.clone(),
            _ => TextValue::NotRecorded(reason(UNNAMED)),
        }
    }

    pub(crate) fn art(&self, tag: &str, idea: u32, character: Option<u32>) -> Option<Art> {
        let state = self.state?;
        let row = self.row(tag, idea, character)?;
        match state.table.cell(row, NAMES_ART_AT) {
            Cell::Art(art) => Some(art.clone()),
            _ => None,
        }
    }

    fn key_text(&self, tag: &str, idea: u32, character: Option<u32>, at: usize) -> Option<&str> {
        let state = self.state?;
        let row = self.row(tag, idea, character)?;
        match state.table.cell(row, at) {
            Cell::Text(TextValue::Known(text)) => Some(text.as_str()),
            _ => None,
        }
    }
}

fn chosen(options: &Options, beside: &Beside<'_>) -> Result<(Labels, usize), views::Blocked> {
    let Some(tag) = options.country(COUNTRY.name) else {
        return Err(views::common::choose_country());
    };
    match beside.of(&dataset::holders::HOLDERS) {
        None => return Err(views::not_recorded(NO_HOLDERS)),
        Some(Side::Without(why)) => return Err(views::not_recorded(why)),
        Some(Side::Read(holders)) => {
            if let Some(why) = &holders.missing {
                return Err(views::not_recorded(why));
            }
        }
    }
    let labels = Labels::of(beside);
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS).map_err(views::not_recorded)?;
    let country = match tenancy.countries(tag) {
        [] => return Err(views::common::country_absent()),
        [one] => *one,
        [_, _, ..] => return Err(views::common::shared_tag()),
    };
    Ok((labels, country))
}

pub(crate) struct Gap {
    pub(crate) first: i32,
    pub(crate) last: Option<i32>,
    pub(crate) kind: Darkness,
    pub(crate) reason: Reason,
}

fn darkness(dark: &Dark) -> Darkness {
    match dark {
        Dark::Gap(_) => Darkness::Gap,
        Dark::Blind(_) => Darkness::Blind,
    }
}

pub(crate) fn replay(slice: &Slice, hour: i32) -> (Vec<Run>, Vec<Gap>) {
    let mut history = HistoryReplay::default();
    let mut gaps: Vec<Gap> = Vec::new();
    slice.window.gains(None, hour, |gains| {
        for (at, gain) in gains {
            if *at > hour {
                continue;
            }
            let Gain::History { hour: at, records } = gain else { continue };
            for event in history.hour(*at, records) {
                match event {
                    HistoryEvent::GapBegins { hour, dark } if gaps.last().is_none_or(|g| g.last.is_some()) => gaps.push(Gap { first: hour, last: None, kind: darkness(&dark), reason: reason(dark.reason()) }),
                    HistoryEvent::GapEnds { last } => {
                        if let Some(g) = gaps.last_mut().filter(|g| g.last.is_none()) {
                            g.last = Some(last.max(g.first));
                        }
                    }
                    _ => {}
                }
            }
            if let (Some(g), Some(dark)) = (gaps.last_mut().filter(|g| g.last.is_none()), history.dark()) {
                g.kind = darkness(dark);
            }
        }
    });
    (history.shown(slice.window.first).runs, gaps)
}

#[derive(Clone)]
struct Held {
    idea: u32,
    character: Option<u32>,
    start: i32,
    end: Option<i32>,
    since: Since,
    until: Until,
    id: String,
}

fn clipped(runs: &[Run], stints: &[(u64, i32, i32)], first: i32, hour: i32) -> Vec<Held> {
    let mut held = Vec::new();
    for run in runs {
        let slot = u64::from(run_slot(run.key));
        for &(_, a, z) in stints.iter().filter(|(s, ..)| *s == slot) {
            let end = run.end.map(|e| e.max(run.start));
            if run.start > z || end.is_some_and(|e| e < a) {
                continue;
            }
            let start = run.start.max(a);
            let cut_end = z < hour && end.is_none_or(|e| e > z);
            let end = if cut_end { Some(z) } else { end };
            let since = match (start > run.start, run.held_before) {
                (false, true) if start > first => Since::By,
                (false, true) => Since::HeldBefore,
                _ => Since::Seen,
            };
            let until = if !cut_end && run.unseen { Until::Unseen } else { Until::Seen };
            held.push(Held {
                idea: run_idea(run.key),
                character: advisor_character_id(run.id),
                start,
                end,
                since,
                until,
                id: format!("{}@{}#{}", run.key, start, run.id),
            });
        }
    }
    held.sort_by_key(|h| (h.start, h.idea, h.character));
    held
}

fn unheld(stints: &[(u64, i32, i32)], first: i32, hour: i32, tag: &str) -> Vec<Gap> {
    let mut covered: Vec<(i32, i32)> = stints.iter().map(|&(_, a, z)| (a.max(first), z.min(hour))).filter(|(a, z)| a <= z).collect();
    covered.sort_unstable();
    let mut gaps = Vec::new();
    let mut from = first;
    for (a, z) in covered {
        if a > from {
            gaps.push(Gap { first: from, last: Some(a - 1), kind: Darkness::Gap, reason: reason(&format!("{tag} held no slot in these hours")) });
        }
        from = from.max(z.saturating_add(1));
    }
    if from <= hour {
        gaps.push(Gap { first: from, last: None, kind: Darkness::Gap, reason: reason(&format!("{tag} held no slot in these hours")) });
    }
    gaps
}

fn merged(mut gaps: Vec<Gap>, first: i32) -> Vec<Gap> {
    gaps.retain(|g| g.last.is_none_or(|l| l >= first));
    gaps.sort_by_key(|g| g.first.max(first));
    let mut out: Vec<Gap> = Vec::new();
    for mut g in gaps {
        g.first = g.first.max(first);
        match out.last_mut() {
            Some(held) if held.last.is_none_or(|l| l.saturating_add(1) >= g.first) => {
                held.last = match (held.last, g.last) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    _ => None,
                };
            }
            _ => out.push(g),
        }
    }
    out
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32, shown: Shown) -> Result<Valid<TimelineModel>, views::Blocked> {
    if !matches!(slice.window.base, Base::History { .. }) {
        return Err(views::not_recorded(NOT_HISTORY));
    }
    let (labels, country) = chosen(options, beside)?;
    let tag = options.country(COUNTRY.name).unwrap_or_default();
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS).map_err(views::not_recorded)?;
    let stints = tenancy.stints(country, first, hour);
    let (runs, gaps) = replay(slice, hour);
    let names = Names::of(beside);
    let merged_gaps = merged(gaps.into_iter().chain(unheld(&stints, first, hour, tag)).collect(), first);
    let dark_now = merged_gaps.iter().any(|g| g.first <= hour && g.last.is_none_or(|l| l >= hour));
    let mut b = TimelineBuilder::new(hour, first);
    if let Some(hours) = views::chart::trailing(options) {
        b.trailing(hours);
    }
    for g in merged_gaps {
        b.gap(g.first, g.last, g.kind, g.reason);
    }
    let held: Vec<Held> = clipped(&runs, &stints, first, hour).into_iter().filter(|h| is_spirit(&names.text(tag, h.idea, h.character, KIND_AT)) == (shown == Shown::Spirits)).collect();
    match shown {
        Shown::Spirits => {
            let show_ended = options.choice(ENDED.name) != "hidden";
            let had_any = !held.is_empty();
            let count = spirit_lanes(&mut b, &names, tag, held, show_ended, options.toggle(ICONS.name));
            if count == 0 {
                let label = Text::new(NO_SPIRITS).map_err(|e| e.to_string()).map_err(views::not_recorded)?;
                let name = views::series::Labels::of(beside).tag_name(tag);
                match (had_any, name) {
                    (true, Some(name)) => b.empty_because(label, &format!("{name} has no national spirit in force at this date")),
                    (false, Some(name)) => b.empty_because(label, &format!("This recording does not hold a national spirit of {name}")),
                    (_, None) => b.empty(label),
                };
            }
        }
        Shown::Slotted => {
            let picks = views::choices::any(options, beside, &CATEGORIES_OPTION)?;
            let mut count = 0;
            for (key, name, note) in categories(&picks) {
                count += slot_lanes(&mut b, &names, tag, (picks.state, &key, name, note), &held, dark_now, options.toggle(ICONS.name));
            }
            if count == 0 {
                b.empty(Text::new(NO_IDEAS).map_err(|e| e.to_string()).map_err(views::not_recorded)?);
            }
        }
    }
    b.build().map_err(views::not_built)
}

fn add_run(b: &mut TimelineBuilder, lane: &str, h: &Held, label: TextValue, paint: Option<Paint>, icon: Option<Art>) {
    let mut r = if h.end.is_some_and(|e| e == h.start) { b.event(lane, &h.id, h.start) } else { b.run(lane, &h.id, h.start, h.end) };
    r = r.label(label).since(h.since).until(h.until);
    if let Some(paint) = paint {
        r = r.paint(paint);
    }
    if let Some(icon) = icon {
        r = r.icon(icon);
    }
    let _ = r;
}

fn spirit_sub(kind: TextValue, runs: &[Held]) -> (TextValue, Option<i32>) {
    if !matches!(kind, TextValue::Known(_)) {
        return (kind, None);
    }
    let Some(last) = runs.last() else { return (kind, None) };
    let (text, day) = match last.end {
        None => match last.since {
            Since::Seen | Since::HeldBefore => (format!("Active since {}", format_day(last.start)), last.start),
            Since::By => (format!("First seen {}, after a gap", format_day(last.start)), last.start),
        },
        Some(end) => match last.until {
            Until::Seen => (format!("Ended {}", format_day(end.saturating_add(1))), end.saturating_add(1)),
            Until::Unseen => (format!("Last recorded {}", format_day(end)), end),
        },
    };
    (known_text(&text), Some(day))
}

fn spirit_lanes(b: &mut TimelineBuilder, names: &Names<'_>, tag: &str, held: Vec<Held>, show_ended: bool, icons: bool) -> usize {
    let mut lanes: BTreeMap<u32, Vec<Held>> = BTreeMap::new();
    let mut order: Vec<u32> = Vec::new();
    for h in held {
        if !lanes.contains_key(&h.idea) {
            order.push(h.idea);
        }
        lanes.entry(h.idea).or_default().push(h);
    }
    let ended = |idea: &u32| lanes[idea].last().is_some_and(|h| h.end.is_some());
    order.sort_by_key(ended);
    let mut shown = 0;
    for idea in order {
        let runs = &lanes[&idea];
        let active = runs.last().is_some_and(|h| h.end.is_none());
        if !show_ended && !active {
            continue;
        }
        let key = format!("idea:{idea}");
        let name = names.text(tag, idea, None, NAME_AT);
        let kind = names.text(tag, idea, None, KIND_AT);
        let art = names.art(tag, idea, None);
        let (sub, day) = spirit_sub(kind, runs);
        let mut lane = b.lane(&key, name.clone()).sub(sub).blank(known_text(NOT_ACTIVE));
        if let Some(day) = day {
            lane = lane.sub_days(day, None);
        }
        if let Some(art) = &art {
            lane = lane.icon(art.clone());
        }
        let _ = lane;
        for h in runs {
            add_run(b, &key, h, name.clone(), None, art.clone().filter(|_| icons));
        }
        shown += 1;
    }
    shown
}

struct CategorySlot {
    token: String,
    name: TextValue,
    seats: usize,
    order: i64,
}

fn order_of(cell: Option<&Cell>) -> i64 {
    match cell {
        Some(Cell::Value(v)) => v.exact().and_then(|f| i64::try_from(f.trunc()).ok()).unwrap_or(i64::MAX),
        _ => i64::MAX,
    }
}

fn categories(picks: &views::choices::Picks<'_>) -> Vec<(String, TextValue, Option<TextValue>)> {
    let table = &picks.state.table;
    let mut out: Vec<(i64, usize, String, TextValue, Option<TextValue>)> = picks
        .rows
        .iter()
        .filter_map(|&at| {
            let row = table.rows().get(at)?;
            let name = match row.cells.get(CAT_NAME_AT) {
                Some(Cell::Text(text)) => text.clone(),
                _ => return None,
            };
            let note = row.cells.get(CAT_NOTE_AT).and_then(Cell::text).cloned();
            Some((order_of(row.cells.get(CAT_ORDER_AT)), at, row.key.as_str().to_owned(), name, note))
        })
        .collect();
    out.sort_by_key(|(order, at, ..)| (*order, *at));
    out.into_iter().map(|(_, _, key, name, note)| (key, name, note)).collect()
}

fn category_slots(state: &State, category: &str) -> Vec<CategorySlot> {
    let mut raw = Vec::new();
    for row in state.table.rows() {
        let Some(Cell::Text(TextValue::Known(parent))) = row.cells.get(CAT_PARENT_AT) else { continue };
        if parent.as_str() != category {
            continue;
        }
        let Some(Cell::Text(TextValue::Known(token))) = row.cells.get(CAT_SLOT_AT) else { continue };
        let name = match row.cells.get(CAT_SLOT_NAME_AT) {
            Some(Cell::Text(t)) => t.clone(),
            _ => known_text(token.as_str()),
        };
        let seats = match row.cells.get(CAT_SEATS_AT) {
            Some(Cell::Value(v)) => v.exact().and_then(|f| usize::try_from(f.trunc()).ok()).unwrap_or(1).max(1),
            _ => 1,
        };
        let order = order_of(row.cells.get(CAT_ORDER_AT));
        raw.push(CategorySlot { token: token.as_str().to_owned(), name, seats, order });
    }
    raw.sort_by_key(|s| s.order);
    let mut slots: Vec<CategorySlot> = Vec::new();
    for slot in raw {
        if let Some(existing) = slots.iter_mut().find(|s| s.token == slot.token) {
            existing.seats = existing.seats.saturating_add(slot.seats);
        } else {
            slots.push(slot);
        }
    }
    slots
}

fn slot_lanes(b: &mut TimelineBuilder, names: &Names<'_>, tag: &str, (state, category, label, note): (&State, &str, TextValue, Option<TextValue>), held: &[Held], dark_now: bool, icons: bool) -> usize {
    let slots = category_slots(state, category);
    if slots.is_empty() {
        return 0;
    }
    let group = format!("category:{category}");
    let heading = b.group(&group, label).opens(true);
    if let Some(note) = note {
        heading.note(note);
    }
    let mut by_slot: BTreeMap<String, Vec<Held>> = BTreeMap::new();
    for h in held {
        let Some(slot_key) = names.key_text(tag, h.idea, h.character, NAMES_SLOT_KEY_AT) else { continue };
        let in_cat = slots.iter().any(|s| s.token == slot_key) || names.key_text(tag, h.idea, h.character, NAMES_CATEGORY_KEY_AT) == Some(category);
        if in_cat {
            by_slot.entry(slot_key.to_owned()).or_default().push(h.clone());
        }
    }
    let mut total_lanes = 0;
    for (slot_idx, slot) in slots.iter().enumerate() {
        let paint = Paint::Series((slot_idx % 20) as u8);
        let runs = by_slot.remove(&slot.token).unwrap_or_default();
        let mut seats: Vec<(Option<i32>, Option<u32>, Vec<Held>)> = (0..slot.seats).map(|_| (None, None, Vec::new())).collect();
        for h in runs {
            let same_char = h.character.and_then(|cid| seats.iter().position(|(last, who, list)| !list.is_empty() && *who == Some(cid) && last.is_some_and(|l| l < h.start)));
            let free = same_char.or_else(|| seats.iter().position(|(last, _, list)| list.is_empty() || last.is_some_and(|l| l < h.start)));
            let end = h.end;
            let character = h.character;
            match free {
                Some(at) => {
                    seats[at].0 = end;
                    seats[at].1 = character;
                    seats[at].2.push(h);
                }
                None => seats.push((end, character, vec![h])),
            }
        }
        for (n, (_, _, seat_runs)) in seats.into_iter().enumerate() {
            let key = format!("slot:{category}/{}#{n}", slot.token);
            let mut lane = b.lane(&key, slot.name.clone()).within(&group).blank(known_text(EMPTY));
            if let Some(current) = seat_runs.last().filter(|h| h.end.is_none()) {
                let named = names.text(tag, current.idea, current.character, NAME_AT);
                lane = lane.sub(named.clone()).sub_names(named);
                if let Some(art) = names.art(tag, current.idea, current.character) {
                    lane = lane.sub_icon(art);
                }
            } else if dark_now {
                lane = lane.sub(TextValue::NotRecorded(reason("Not recorded at this date")));
            } else {
                lane = lane.sub(known_text(EMPTY));
            }
            let _ = lane;
            for h in &seat_runs {
                add_run(b, &key, h, names.text(tag, h.idea, h.character, NAME_AT), Some(paint), names.art(tag, h.idea, h.character).filter(|_| icons));
            }
            total_lanes += 1;
        }
    }
    total_lanes
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32, shown: Shown) -> Result<(), views::Blocked> {
    let first = slice.window.first;
    let target = hour.min(slice.through).max(first);
    let base = model.hour;
    let (labels, country) = chosen(options, beside)?;
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS).map_err(views::not_recorded)?;
    let slots: BTreeSet<u32> = tenancy.stints(country, first, target).into_iter().filter_map(|(slot, ..)| u32::try_from(slot).ok()).collect();
    let open_gap = model.spec.0.gaps.last().is_some_and(|g| g.last.is_none());
    let quiet = target >= base
        && !open_gap
        && !tenancy.changes_in(base, target)
        && gains.iter().filter(|(h, _)| *h > base && *h <= target).all(|(_, gain)| match gain {
            Gain::History { records, .. } => records.iter().all(|record| match record {
                Record::Open { key, .. } | Record::Close { key } => !slots.contains(&run_slot(*key)),
                Record::Dark(_) | Record::Sight { .. } | Record::Seed { .. } => false,
                Record::Set { .. } | Record::Gone { .. } => true,
            }),
            Gain::Series(_) | Gain::Log { .. } => false,
        });
    if quiet {
        let delta = TimelineDelta { hour: (target != base).then_some(target), ..TimelineDelta::default() };
        return model.apply(&delta).map_err(views::not_built);
    }
    *model = project(options, slice, beside, target, shown)?;
    Ok(())
}

fn project_spirits(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    project(options, slice, beside, hour, Shown::Spirits)
}

fn step_spirits(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    step(options, slice, beside, model, gains, hour, Shown::Spirits)
}

fn project_ideas(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    project(options, slice, beside, hour, Shown::Slotted)
}

fn step_ideas(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    step(options, slice, beside, model, gains, hour, Shown::Slotted)
}

pub static SPIRIT_HISTORY: View = View {
    kind: "spirit-history",
    view: "default",
    title: "National Spirits History",
    group: "Politics",
    label: "Timeline",
    family: Family::Timeline,
    reads: SPIRIT_READS,
    options: SPIRIT_OPTIONS,
    choose: Some(Choose { option: "country", prompt: SPIRITS_CHOOSE }),
    program: Program::Timeline(Stepping { project: project_spirits, step: step_spirits, trailing: views::chart::trailing }),
};

pub static IDEA_TIMELINE: View = View {
    kind: "idea-timeline",
    view: "default",
    title: "Idea Timeline",
    group: "Politics",
    label: "Timeline",
    family: Family::Timeline,
    reads: IDEA_READS,
    options: IDEA_OPTIONS,
    choose: Some(Choose { option: "country", prompt: IDEAS_CHOOSE }),
    program: Program::Timeline(Stepping { project: project_ideas, step: step_ideas, trailing: views::chart::trailing }),
};
