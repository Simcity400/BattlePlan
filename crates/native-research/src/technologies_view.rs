use std::collections::{BTreeMap, BTreeSet};

use dataset::rows::label;
use dataset::stream_replay::HistoryReplay;
use views::common::COUNTRY;
use views::series::Labels;
use views::{Base, Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Program, Slice, Stepping, View};
use widget_data::date::format_day;
use widget_data::model::Valid;
use widget_data::{Bound, Direction, Fixed, Format, Text, TextValue, Value};
use widget_models::table::{Figure, TableBuilder, TableModel, TipLine, Who};

use crate::active_research_view::FOLDERS_OPTION;
use crate::history::{TECHNOLOGIES, lane_slot_index, run_tech_id, spot, Spot};
use crate::research_view::{CHOOSE, COMPLETED, IN_PROGRESS, Journal, NO_HOLDERS, NOT_HISTORY, PROGRESS_FORMAT, PROGRESS_UNREAD, clip_run_to_stints, day, first_observed, live_slots_for, replay_gains, resolve_viewer, tech_folders_map};

pub(crate) const RESEARCHING: &str = "Researching";
const COMPLETED_WORD: &str = "Completed";
const RESEARCHING_GROUP: &str = "researching";
const COMPLETED_GROUP: &str = "completed";
pub const BETWEEN_READS: &str = "The day this research began or was completed was not recorded exactly";
pub(crate) const BEFORE_RECORDING: &str = "Before recording";
const NO_OUTCOME: &str = "No outcome";
const EMPTY: &str = "No Research Yet";
const OPTIONS: &[OptionSpec] = &[COUNTRY, FOLDERS_OPTION];
const GROUP: OptionSpec = OptionSpec {
    name: "groupBy",
    label: "Group By",
    kind: OptionKind::Measure { choices: &[("category", "Category"), ("slot", "Research Slot")], default: "category" },
};

struct Researched {
    key: String,
    tech: u64,
    slot: u32,
    started: i32,
    before: bool,
    completed: Option<i32>,
    days: Value,
}

fn whole(n: i32) -> Value {
    Value::known(Fixed::integer(i128::from(n)))
}

fn said(words: String) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(label(NO_OUTCOME)), TextValue::Known)
}

pub fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    if !matches!(slice.window.base, Base::History { .. }) {
        return Err(views::not_recorded(NOT_HISTORY));
    }
    let (tag, labels, country) = resolve_viewer(options, beside)?;
    let chosen_folders = if options.rows(FOLDERS_OPTION.name).is_empty() { None } else { Some(views::choices::any(options, beside, &FOLDERS_OPTION)?) };
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS).map_err(views::not_recorded)?;
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);
    let stints: Vec<(u32, i32, i32)> = tenancy.stints(country, first, hour).into_iter().filter_map(|(slot, a, z)| Some((u32::try_from(slot).ok()?, a, z))).collect();
    let mut stint_slots: Vec<u32> = stints.iter().map(|&(slot, ..)| slot).collect();
    stint_slots.sort_unstable();
    stint_slots.dedup();
    let mut replay = HistoryReplay::default();
    let mut gaps = Vec::new();
    slice.window.gains(None, hour, |g| replay_gains(&mut replay, g, None, hour, &mut gaps, &stint_slots));
    let mut journal = Journal::default();
    let mut assignments = Vec::new();
    for run in crate::research_view::across_loads(replay.shown(first).runs) {
        journal.note(&run);
        if matches!(spot(run.key), Spot::Run { .. }) {
            assignments.push(run);
        }
    }
    let folders = tech_folders_map(beside);
    let mut researched: Vec<Researched> = Vec::new();
    let mut seen = BTreeSet::new();
    for run in assignments {
        let clipped = clip_run_to_stints(&run, &stints, hour);
        let (Some(head), Some(tail)) = (clipped.first(), clipped.last()) else { continue };
        let status = journal.status(run.id);
        let tech = run_tech_id(run.id);
        if !matches!(status, COMPLETED | IN_PROGRESS) || !seen.insert(run.id) {
            continue;
        }
        if let Some(picks) = &chosen_folders
            && !folders.get(&tech).is_some_and(|f| picks.holds(&f.key))
        {
            continue;
        }
        let started = journal.origin(run.id).map_or(head.start, |(origin, _)| first_observed(origin).max(first));
        let began = journal.origin(run.id).map_or(run.id, |(origin, _)| origin);
        let seen_starting = journal.endings.get(&began).is_some_and(|ended| ended.ending.start_exact);
        let before = !seen_starting && day(started) == day(first);
        let (completed, days) = match status {
            COMPLETED => {
                let by = journal.endings.get(&run.id).map_or(tail.end.unwrap_or(hour), |ended| ended.by);
                let span = day(by) - day(started);
                let days = match journal.took(run.id) {
                    Some(took) => whole(took),
                    None if before => Value::partial(Fixed::integer(i128::from(span)), label(BEFORE_RECORDING), Bound::AtLeast),
                    None => Value::partial(Fixed::integer(i128::from(span)), label(BETWEEN_READS), Bound::Partial),
                };
                (Some(by), days)
            }
            _ if before => (None, Value::partial(Fixed::integer(i128::from(day(hour) - day(started))), label(BEFORE_RECORDING), Bound::AtLeast)),
            _ => (None, whole(day(hour) - day(started))),
        };
        researched.push(Researched { key: format!("{}#{}", run.key, run.id), tech, slot: lane_slot_index(run.lane), started, before, completed, days });
    }
    let (_, live_progress) = live_slots_for(beside, &tag);
    let tech_labels = Labels::from(beside, &TECHNOLOGIES);
    if options.get(GROUP.name).is_some() {
        let by_slot = options.choice(GROUP.name) == "slot";
        return summary(&researched, &folders, &tech_labels, by_slot, !gaps.is_empty(), hour);
    }
    let mut b = TableBuilder::new(hour);
    let who = b.who("technology", "Technology").pinned().id();
    let slot = b.figure("slot", "Slot", Format::Integer).priority(2).id();
    let started = b.date("started", "Started").priority(1).id();
    let order = b.figure("sort:completed", "Completed", Format::Integer).hidden().keep().unsortable().id();
    let completed = b.figure("completed", "Completed", Format::Progress).bars().sort_by(order).id();
    let days = b.figure("days", "Days", Format::Integer).priority(3).id();
    b.sort(completed, Direction::Descending).media_rows();
    b.noun("Technology", "Technologies");
    let done = researched.iter().filter(|r| r.completed.is_some()).count();
    b.end_note(&format!("{done} Researched \u{b7} {} In Progress", researched.len() - done));
    if researched.is_empty() {
        b.empty(EMPTY);
    }
    let researched_group = (done > 0).then(|| b.group(COMPLETED_GROUP, said(COMPLETED_WORD.to_owned()), 0));
    let researching = (done < researched.len()).then(|| b.group(RESEARCHING_GROUP, said(RESEARCHING.to_owned()), 1));
    for r in researched {
        let (name, paint, art) = tech_labels.who(r.tech);
        let mut named = Who::new(name);
        if let Some(art) = art {
            named = named.art(art);
        }
        if let Some(paint) = paint.filter(|p| !matches!(p, widget_data::model::Paint::Role(_))) {
            named = named.paint(paint);
        }
        let shown = match r.completed {
            Some(at) => Figure::of(whole(at)).formatted(Format::Date),
            None => Figure::of(live_progress.get(&r.slot).cloned().unwrap_or_else(|| Value::NotRecorded(label(PROGRESS_UNREAD)))).formatted(PROGRESS_FORMAT),
        };
        let group = if r.completed.is_some() { researched_group } else { researching };
        let row = b.row(&r.key)
            .who(who, named)
            .value(slot, whole(i32::try_from(r.slot).unwrap_or(i32::MAX).saturating_add(1)))
            .date(started, if r.before { Value::NotApplicable(label(BEFORE_RECORDING)) } else { whole(r.started) })
            .value(order, whole(r.completed.unwrap_or(i32::MAX)));
        let mut row = row.figure(completed, shown).value(days, r.days);
        if r.before {
            row = row.tips(vec![TipLine::text("Started", said(format!("Before {}", format_day(first)))).of_column("started")]);
        }
        if let Some(group) = group {
            row.group(group);
        }
    }
    b.build().map_err(views::not_built)
}

fn summary(items: &[Researched], folders: &BTreeMap<u64, crate::research_view::Folder>, labels: &Labels, by_slot: bool, gaps: bool, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let mut groups = BTreeMap::new();
    for item in items {
        let (key, name) = if by_slot {
            let slot = u64::from(item.slot) + 1;
            (format!("slot/{slot}"), said(format!("Slot {slot}")))
        } else if let Some(folder) = folders.get(&item.tech) {
            (format!("folder/{}", folder.key), folder.name.clone().unwrap_or_else(|| said(folder.key.clone())))
        } else {
            ("unknown".to_owned(), said("Unknown Category".to_owned()))
        };
        groups.entry(key).or_insert_with(|| (name, Vec::new())).1.push(item);
    }
    let mut b = TableBuilder::new(hour);
    let name = b.who("group", if by_slot { "Slot" } else { "Category" }).pinned().id();
    let done = b.figure("completed", "Completed", Format::Integer).short("Done").bars().keep().id();
    let active = b.figure("active", "In Progress", Format::Integer).short("Active").priority(2).id();
    let last = b.who("latest", "Last Completed").id();
    let date = b.date("date", "Date").priority(3).inapplicable("").id();
    if by_slot {
        b.noun("Slot", "Slots");
    } else {
        b.noun("Category", "Categories");
    }
    b.sort(done, Direction::Descending);
    if groups.is_empty() {
        b.empty(EMPTY);
    }
    if gaps {
        b.warn("The recording has gaps. Only observed research is included.");
    }
    for (key, (group, entries)) in groups {
        let completed = entries.iter().filter(|item| item.completed.is_some()).count();
        let count = |n: usize| Value::known(Fixed::integer(n as i128));
        let row = b.row(&key).who(name, Who::new(group)).value(done, count(completed)).value(active, count(entries.len() - completed));
        if let Some((at, tech)) = entries.iter().filter_map(|item| Some((item.completed?, item.tech))).max() {
            let (name, _, art) = labels.who(tech);
            let mut latest = Who::new(name);
            if let Some(art) = art {
                latest = latest.art(art);
            }
            row.who(last, latest).date(date, whole(at));
        } else {
            row.who(last, Who::new(said("None".to_owned()))).date(date, Value::NotApplicable(label("No completed technology in this group")));
        }
    }
    b.build().map_err(views::not_built)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TableModel>, _gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    *model = project(options, slice, beside, hour)?;
    Ok(())
}

pub(crate) static TECHNOLOGIES_VIEW: View = View {
    kind: "research",
    view: "technologies",
    title: "Research History",
    label: "Technologies",
    family: Family::Table,
    reads: crate::research_view::READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::HistoryTable(Stepping { project, step, trailing: |_| None }),
};

pub static SUMMARY: View = View {
    view: "summary",
    label: "Summary",
    options: &[COUNTRY, FOLDERS_OPTION, GROUP],
    ..TECHNOLOGIES_VIEW
};
