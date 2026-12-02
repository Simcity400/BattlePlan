use std::collections::{BTreeMap, BTreeSet};

use dataset::State;
use dataset::stream::{Dark, Record};
use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use views::common::COUNTRY;
use views::series::{HOLDERS, Labels};
use views::{Base, Beside, Choose, Family, Gain, OptionSpec, Options, Program, Read, Side, Slice, Stepping, View};
use widget_core::model::{Cell, Darkness, RowKey, Valid};
use widget_core::value::Reason;
use widget_core::{Text, TextValue};
use widget_timeline::{Since, TimelineBuilder, TimelineDelta, TimelineModel, Until};

use crate::ideas::{CATEGORY_AT, IDEAS, KIND_AT, NAMES, SLOT_AT, is_spirit, run_idea, run_slot};

pub const SPIRITS_CHOOSE: &str = "Choose a country to see its national spirits over time.";
pub const IDEAS_CHOOSE: &str = "Choose a country to see its laws, advisors and other ideas over time.";
pub const NO_SPIRITS: &str = "No national spirits recorded yet.";
pub const NO_IDEAS: &str = "No laws, advisors or other slotted ideas recorded yet.";
const NOT_HISTORY: &str = "This timeline reads a history window, and its source answered another kind";
const NO_HOLDERS: &str = "This timeline reads no holder history (world.holders), so the chosen country cannot be followed through its slots.";
const UNREASONED: &str = "The recording gives no reason.";
const UNNAMED: &str = "politics.idea-names holds no row for this idea at this hour";
const NOT_READ: &str = "This timeline reads no idea names (politics.idea-names), so its ideas are not named.";

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const READS: &[Read] = &[Read { dataset: &IDEAS, params: &[] }, HOLDERS, Read { dataset: &NAMES, params: &[] }];

fn reason(text: &str) -> Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    Spirits,
    Slotted,
}

impl Shown {
    const fn choose(self) -> &'static str {
        match self {
            Shown::Spirits => SPIRITS_CHOOSE,
            Shown::Slotted => IDEAS_CHOOSE,
        }
    }
}

struct Names<'a> {
    labels: Labels,
    state: Option<&'a State>,
    why: Option<String>,
}

impl<'a> Names<'a> {
    fn of(beside: &'a Beside<'_>) -> Names<'a> {
        let labels = Labels::from(beside, &NAMES);
        match beside.of(&NAMES) {
            Some(Side::Read(state)) if state.missing.is_none() => Names { labels, state: Some(state.as_ref()), why: None },
            Some(Side::Read(state)) => Names { labels, state: None, why: state.missing.as_deref().map(str::to_owned) },
            Some(Side::Without(why)) => Names { labels, state: None, why: Some(why.to_string()) },
            None => Names { labels, state: None, why: Some(NOT_READ.to_owned()) },
        }
    }

    fn name(&self, idea: u32) -> TextValue {
        self.labels.who(u64::from(idea)).0
    }

    fn cell(&self, idea: u32, at: usize) -> TextValue {
        let Some(state) = self.state else { return TextValue::NotRecorded(reason(self.why.as_deref().unwrap_or(NOT_READ))) };
        match state.table.position(&RowKey::new(format!("#{idea}"))).map(|row| state.table.cell(row, at)) {
            Some(Cell::Text(text)) => text.clone(),
            _ => TextValue::NotRecorded(reason(UNNAMED)),
        }
    }
}

fn plain(text: &TextValue) -> String {
    match text {
        TextValue::Known(text) | TextValue::Partial { text, .. } => text.as_str().to_owned(),
        TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why) => why.as_str().to_owned(),
    }
}

fn chosen(options: &Options, beside: &Beside<'_>, shown: Shown) -> Result<(Labels, usize), String> {
    let Some(tag) = options.country(COUNTRY.name) else {
        return Err(shown.choose().to_owned());
    };
    match beside.of(&dataset::holders::HOLDERS) {
        None => return Err(NO_HOLDERS.to_owned()),
        Some(Side::Without(why)) => return Err(why.to_string()),
        Some(Side::Read(holders)) => {
            if let Some(why) = &holders.missing {
                return Err(why.to_string());
            }
        }
    }
    let labels = Labels::of(beside);
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS)?;
    let country = match tenancy.countries(tag) {
        [] => return Err(format!("world.holders holds no country for {tag} up to this hour.")),
        [one] => *one,
        [first, second, ..] => return Err(format!("More than one country holds {tag} (as {} and {}), so its ideas cannot be followed as one.", tenancy.id(*first), tenancy.id(*second))),
    };
    Ok((labels, country))
}

struct Gap {
    first: i32,
    last: Option<i32>,
    kind: Darkness,
    reason: Reason,
}

fn darkness(dark: &Dark) -> Darkness {
    match dark {
        Dark::Gap(_) => Darkness::Gap,
        Dark::Blind(_) => Darkness::Blind,
    }
}

fn replay(slice: &Slice, hour: i32) -> (Vec<Run>, Vec<Gap>) {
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

struct Held {
    idea: u32,
    start: i32,
    end: Option<i32>,
    since: Since,
    until: Until,
    id: String,
}

fn clipped(runs: &[Run], stints: &[(u64, i32, i32)], hour: i32) -> Vec<Held> {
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
            let since = if start > run.start || run.held_before { Since::HeldBefore } else { Since::Seen };
            let until = if !cut_end && run.unseen { Until::Unseen } else { Until::Seen };
            held.push(Held { idea: run_idea(run.key), start, end, since, until, id: format!("{}@{}#{}", run.key, start, run.id) });
        }
    }
    held.sort_by_key(|h| (h.start, h.idea));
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

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32, shown: Shown) -> Result<Valid<TimelineModel>, String> {
    if !matches!(slice.window.base, Base::History { .. }) {
        return Err(NOT_HISTORY.to_owned());
    }
    let (labels, country) = chosen(options, beside, shown)?;
    let tag = options.country(COUNTRY.name).unwrap_or_default();
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS)?;
    let stints = tenancy.stints(country, first, hour);
    let (runs, gaps) = replay(slice, hour);
    let names = Names::of(beside);
    let mut b = TimelineBuilder::new(hour, first);
    for g in merged(gaps.into_iter().chain(unheld(&stints, first, hour, tag)).collect(), first) {
        b.gap(g.first, g.last, g.kind, g.reason);
    }
    let held: Vec<Held> = clipped(&runs, &stints, hour).into_iter().filter(|h| is_spirit(&names.cell(h.idea, KIND_AT)) == (shown == Shown::Spirits)).collect();
    let empty = held.is_empty();
    match shown {
        Shown::Spirits => spirit_lanes(&mut b, &names, held),
        Shown::Slotted => slot_lanes(&mut b, &names, held),
    }
    if empty {
        let sentence = match shown {
            Shown::Spirits => NO_SPIRITS,
            Shown::Slotted => NO_IDEAS,
        };
        b.empty(Text::new(sentence).map_err(|e| e.to_string())?);
    }
    b.build().map_err(|e| e.to_string())
}

fn add_run(b: &mut TimelineBuilder, lane: &str, h: &Held, label: TextValue) {
    let r = if h.end.is_some_and(|e| e == h.start) { b.event(lane, &h.id, h.start) } else { b.run(lane, &h.id, h.start, h.end) };
    r.label(label).since(h.since).until(h.until);
}

fn spirit_lanes(b: &mut TimelineBuilder, names: &Names<'_>, held: Vec<Held>) {
    let mut lanes: BTreeMap<u32, Vec<Held>> = BTreeMap::new();
    let mut order: Vec<u32> = Vec::new();
    for h in held {
        if !lanes.contains_key(&h.idea) {
            order.push(h.idea);
        }
        lanes.entry(h.idea).or_default().push(h);
    }
    for idea in order {
        let key = format!("idea:{idea}");
        let name = names.name(idea);
        b.lane(&key, name.clone()).sub(names.cell(idea, KIND_AT));
        for h in &lanes[&idea] {
            add_run(b, &key, h, name.clone());
        }
    }
}

fn slot_lanes(b: &mut TimelineBuilder, names: &Names<'_>, held: Vec<Held>) {
    let mut categories: BTreeMap<String, (TextValue, BTreeMap<String, (TextValue, Vec<Held>)>)> = BTreeMap::new();
    for h in held {
        let category = names.cell(h.idea, CATEGORY_AT);
        let slot = names.cell(h.idea, SLOT_AT);
        let slots = &mut categories.entry(plain(&category)).or_insert_with(|| (category, BTreeMap::new())).1;
        slots.entry(plain(&slot)).or_insert_with(|| (slot, Vec::new())).1.push(h);
    }
    for (category_key, (category, slots)) in categories {
        let group = format!("category:{category_key}");
        b.group(&group, category).opens(true);
        for (slot_key, (slot, held)) in slots {
            let mut seats: Vec<(Option<i32>, Vec<Held>)> = Vec::new();
            for h in held {
                let free = seats.iter().position(|(last, _)| last.is_some_and(|l| l < h.start));
                let end = h.end;
                match free {
                    Some(at) => {
                        seats[at].0 = end;
                        seats[at].1.push(h);
                    }
                    None => seats.push((end, vec![h])),
                }
            }
            for (n, (_, seat)) in seats.iter().enumerate() {
                let key = format!("slot:{category_key}/{slot_key}#{n}");
                b.lane(&key, slot.clone()).within(&group);
                for h in seat {
                    add_run(b, &key, h, names.name(h.idea));
                }
            }
        }
    }
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32, shown: Shown) -> Result<(), String> {
    let first = slice.window.first;
    let target = hour.min(slice.through).max(first);
    let base = model.hour;
    let (labels, country) = chosen(options, beside, shown)?;
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS)?;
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
        return model.apply(&delta).map_err(|e| e.to_string());
    }
    *model = project(options, slice, beside, target, shown)?;
    Ok(())
}

fn project_spirits(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, String> {
    project(options, slice, beside, hour, Shown::Spirits)
}

fn step_spirits(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    step(options, slice, beside, model, gains, hour, Shown::Spirits)
}

fn project_ideas(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, String> {
    project(options, slice, beside, hour, Shown::Slotted)
}

fn step_ideas(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    step(options, slice, beside, model, gains, hour, Shown::Slotted)
}

pub static SPIRIT_HISTORY: View = View {
    kind: "spirit-history",
    view: "default",
    title: "National spirits history",
    group: "Politics",
    label: "Timeline",
    family: Family::Timeline,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: "country", prompt: SPIRITS_CHOOSE }),
    program: Program::Timeline(Stepping { project: project_spirits, step: step_spirits, trailing: |_| None }),
};

pub static IDEA_TIMELINE: View = View {
    kind: "idea-timeline",
    view: "default",
    title: "Idea timeline",
    group: "Politics",
    label: "Timeline",
    family: Family::Timeline,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: "country", prompt: IDEAS_CHOOSE }),
    program: Program::Timeline(Stepping { project: project_ideas, step: step_ideas, trailing: |_| None }),
};
