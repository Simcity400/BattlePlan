use std::collections::{BTreeMap, BTreeSet};

use dataset::rows::{holders, reason};
use dataset::stream::{Dark, Record};
use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use views::common::{COUNTRY, banked_days};
use views::series::{HOLDERS, Labels};
use views::{Base, Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Side, Slice, Stepping, View};
use widget_data::date::format_day;
use widget_data::format::{FormatOptions, format_value};
use widget_data::model::{Darkness, Paint, Valid};
use widget_data::value::Reason;
use widget_data::{Fixed, Format, Text, TextValue, Value};
use widget_models::timeline::{Gap, Since, TimelineBuilder, TimelineDelta, TimelineModel, Tone, Until};

use crate::active_research_view::FOLDERS_OPTION;
use crate::history::{Ending, HISTORY, HOLDER_MEMBER, Outcome, SlotReading, Spot, TECHNOLOGIES, lane_holder_slot, lane_slot_index, run_tech_id, spot, spot_holder_slot};
use crate::pieces::pieces;
use crate::slots::{COL_FOLDER_KEY, COL_FOLDER_NAME, COL_PROGRESS, COL_SLOT, COL_STATUS, FOLDERS, SLOTS, STATUS_RESEARCHING};

pub const CHOOSE: &str = "Choose a country to see its research.";
pub(crate) const NO_HOLDERS: &str = "This timeline reads no holder history (world.holders), so the chosen country cannot be followed through its slots.";
pub(crate) const NOT_HISTORY: &str = "This timeline reads a history window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";

pub const BY_CATEGORY: OptionSpec = OptionSpec { name: views::chart::BY_CATEGORY, label: "Colour By Category", kind: OptionKind::Toggle { default: false } };
const OPTIONS: &[OptionSpec] = &[COUNTRY, FOLDERS_OPTION, BY_CATEGORY, views::chart::WINDOW, views::chart::legend_with(BY_CATEGORY.name), views::chart::HIDDEN];
pub(crate) const READS: &[Read] = &[
    Read { dataset: &HISTORY, params: &[] },
    HOLDERS,
    Read { dataset: &TECHNOLOGIES, params: &[] },
    Read { dataset: &SLOTS, params: &[] },
    Read { dataset: &FOLDERS, params: &[] },
];

fn safe_reason(text: &str) -> Reason {
    reason(if text.trim().is_empty() { UNREASONED } else { text })
}

pub(crate) fn known(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason("Text could not be formatted")), TextValue::Known)
}

fn data_paint(paint: Option<Paint>) -> Option<Paint> {
    match paint {
        Some(Paint::Role(_)) | None => None,
        Some(other) => Some(other),
    }
}

fn darkness(dark: &Dark) -> Darkness {
    match dark {
        Dark::Gap(_) => Darkness::Gap,
        Dark::Blind(_) => Darkness::Blind,
    }
}

pub(crate) fn replay_gains(replay: &mut HistoryReplay, gains: &[(i32, Gain)], after: Option<i32>, through: i32, gaps: &mut Vec<Gap>, slots: &[u32]) {
    for (hour, gain) in gains {
        if after.is_some_and(|after| *hour <= after) || *hour > through {
            continue;
        }
        if let Gain::History { hour, records } = gain {
            for event in replay.hour_matching(*hour, records, |key| slots.contains(&spot_holder_slot(key))) {
                match event {
                    HistoryEvent::GapBegins { hour, dark } if gaps.last().is_none_or(|g| g.last.is_some()) => {
                        gaps.push(Gap { first: hour, last: None, kind: dark.darkness(), reason: safe_reason(dark.reason()) });
                    }
                    HistoryEvent::GapEnds { last } => {
                        if let Some(g) = gaps.last_mut().filter(|g| g.last.is_none()) {
                            g.last = Some(last.max(g.first));
                        }
                    }
                    _ => {}
                }
            }
            if let (Some(g), Some(dark)) = (gaps.last_mut().filter(|g| g.last.is_none()), replay.dark()) {
                g.kind = darkness(dark);
            }
        }
    }
}

pub(crate) fn resolve_viewer(options: &Options, beside: &Beside<'_>) -> Result<(String, Labels, usize), views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    match beside.of(HOLDERS.dataset) {
        None => return Err(views::not_recorded(NO_HOLDERS)),
        Some(Side::Without(why)) => return Err(views::not_recorded(why)),
        Some(Side::Read(state)) if state.missing.is_some() => return Err(views::not_recorded(state.missing.as_deref().unwrap_or(UNREASONED).to_owned())),
        Some(Side::Read(_)) => {}
    }
    let labels = Labels::of(beside);
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS).map_err(views::not_recorded)?;
    let country = match tenancy.countries(tag) {
        [] => return Err(views::common::country_absent()),
        [one] => *one,
        [_, _, ..] => {
            return Err(views::common::shared_tag());
        }
    };
    Ok((tag.to_owned(), labels, country))
}

pub fn researching(name: &TextValue, progress: Option<&str>) -> TextValue {
    let Some(figure) = progress.filter(|f| !f.trim().is_empty()) else {
        return name.clone();
    };
    let joined = |text: &Text| Text::new(format!("{} \u{b7} {figure}", text.as_str())).unwrap_or_else(|_| text.clone());
    match name {
        TextValue::Known(text) => TextValue::Known(joined(text)),
        TextValue::Partial { text, reason, bound } => TextValue::Partial { text: joined(text), reason: reason.clone(), bound: *bound },
        other => other.clone(),
    }
}

pub(crate) fn live_slots_for(beside: &Beside<'_>, tag: &str) -> (BTreeSet<u32>, BTreeMap<u32, Value>) {
    let mut open_slots = BTreeSet::new();
    let mut progress_by_slot = BTreeMap::new();
    let Some(Side::Read(state)) = beside.of(&SLOTS) else {
        return (open_slots, progress_by_slot);
    };
    if state.missing.is_some() {
        return (open_slots, progress_by_slot);
    }
    let (Some(slot_col), Some(status_col), Some(progress_col)) = (
        state.table.column(COL_SLOT),
        state.table.column(COL_STATUS),
        state.table.column(COL_PROGRESS),
    ) else {
        return (open_slots, progress_by_slot);
    };
    for key in holders(&state.table, tag) {
        let Some(at) = state.table.position(key) else { continue };
        let cells = &state.table.rows()[at].cells;
        let Some(slot_index) = cells[slot_col].value().and_then(Value::measured).and_then(|f| u32::try_from(f.trunc()).ok()) else {
            continue;
        };
        open_slots.insert(slot_index);
        if matches!(cells[status_col].text(), Some(TextValue::Known(t)) if t.as_str() == STATUS_RESEARCHING)
            && let Some(val) = cells[progress_col].value()
            && val.measured().is_some()
        {
            progress_by_slot.insert(slot_index, val.clone());
        }
    }
    (open_slots, progress_by_slot)
}

fn live_text(progress: &Value) -> Option<String> {
    format_value(progress, &PROGRESS_FORMAT, &FormatOptions::default()).ok().map(|formatted| formatted.drawn)
}

pub(crate) const PROGRESS_FORMAT: Format = Format::RecordedPercent(crate::slots::PROGRESS_GAME_DECIMALS);

pub(crate) fn across_loads(mut runs: Vec<Run>) -> Vec<Run> {
    runs.sort_by_key(|run| (run.key, run.start));
    let mut out: Vec<Run> = Vec::with_capacity(runs.len());
    let mut kept_id: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
    for run in runs {
        if let Some(prev) = out.last_mut()
            && prev.key == run.key
            && run.held_before
            && prev.end.is_some_and(|end| end.checked_add(1) == Some(run.start))
            && match spot(run.key) {
                Spot::Run { .. } => crate::history::run_tech_id(prev.id) == crate::history::run_tech_id(run.id),
                Spot::Covered { .. } => true,
                Spot::Read { .. } => prev.lane == run.lane,
                Spot::Ended { .. } => false,
            }
        {
            if matches!(spot(run.key), Spot::Run { .. }) {
                kept_id.insert(run.id, prev.id);
            }
            prev.end = run.end;
            prev.unseen = run.unseen;
            continue;
        }
        out.push(run);
    }
    for run in out.iter_mut().filter(|run| matches!(spot(run.key), Spot::Ended { .. })) {
        if let Some(&id) = kept_id.get(&run.id) {
            run.id = id;
        }
    }
    out
}

pub(crate) struct ClippedRun {
    pub(crate) start: i32,
    pub(crate) end: Option<i32>,
    pub(crate) id: i64,
    key: u64,
    held_before: bool,
    unseen: bool,
}

pub(crate) fn clip_run_to_stints(run: &Run, stints: &[(u32, i32, i32)], hour: i32) -> Vec<ClippedRun> {
    let holder_slot = lane_holder_slot(run.lane);
    let run_end = run.end.unwrap_or(hour).max(run.start);
    let mut out = Vec::new();
    for &(stint_slot, stint_first, stint_last) in stints {
        if stint_slot != holder_slot {
            continue;
        }
        let a = run.start.max(stint_first);
        let z = run_end.min(stint_last);
        if a > z {
            continue;
        }
        let open = run.end.is_none() && z >= hour;
        out.push(ClippedRun {
            start: a,
            end: (!open).then_some(z),
            id: run.id,
            key: run.key,
            held_before: run.held_before || a > run.start,
            unseen: run.unseen && z == run_end,
        });
    }
    out
}

pub struct Folder {
    pub key: String,
    pub name: Option<TextValue>,
}

pub fn tech_folders_map(beside: &Beside<'_>) -> BTreeMap<u64, Folder> {
    let mut map = BTreeMap::new();
    let Some(Side::Read(state)) = beside.of(&TECHNOLOGIES) else {
        return map;
    };
    if state.missing.is_some() {
        return map;
    }
    let Some(col) = state.table.column(COL_FOLDER_KEY) else {
        return map;
    };
    let name_col = state.table.column(COL_FOLDER_NAME);
    for row in state.table.rows() {
        let Some(id) = row.key.as_str().strip_prefix('#').and_then(|s| s.parse::<u64>().ok()) else {
            continue;
        };
        if let Some(folder) = row.cells[col].text().and_then(TextValue::text) {
            let name = name_col.and_then(|c| row.cells[c].text()).cloned();
            map.insert(id, Folder { key: folder.as_str().to_owned(), name });
        }
    }
    map
}

pub const STATUS: &str = "Status";
pub const TOOK: &str = "Took";
pub const STARTED_IN: &str = "Started in";
pub const IN_PROGRESS: &str = "In progress";
pub const COMPLETED: &str = "Completed";
pub const SWITCHED: &str = "Switched";
pub const OUTCOME_NOT_RECORDED: &str = "Outcome not recorded";
pub const IDLE: &str = "Idle";
pub const OPENED: &str = "Opened";
pub const NOT_YET_OPENED: &str = "Not yet opened";
pub const PROGRESS: &str = "Progress";
pub const READ: &str = "Read";
pub const CATEGORY: &str = "Category";
pub const NO_RESEARCH: &str = "No Research Recorded";
pub const SAVED: &str = "Saved progress";
pub(crate) const PROGRESS_UNREAD: &str = "Research progress was not recorded";

fn progress_text(thousandths: i64) -> TextValue {
    match Fixed::from_i64(thousandths, 3).ok().and_then(|pct| format_value(&Value::known(pct), &PROGRESS_FORMAT, &FormatOptions::default()).ok()) {
        Some(formatted) => known(&formatted.drawn),
        None => TextValue::NotRecorded(reason(PROGRESS_UNREAD)),
    }
}
pub const CLOSED: &str = "Closed";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ended {
    pub(crate) by: i32,
    pub(crate) ending: Ending,
    seen: i32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Item {
    lane: u64,
    open: bool,
}

#[derive(Default)]
pub(crate) struct Journal {
    items: BTreeMap<i64, Item>,
    pub(crate) endings: BTreeMap<i64, Ended>,
}

pub(crate) const fn first_observed(id: i64) -> i32 {
    (id >> 32) as i32
}

pub(crate) const fn day(hour: i32) -> i32 {
    hour.div_euclid(24)
}

impl Journal {
    pub(crate) fn note(&mut self, run: &Run) {
        match spot(run.key) {
            Spot::Run { lane } => {
                let item = self.items.entry(run.id).or_insert(Item { lane, open: false });
                item.open |= run.end.is_none();
            }
            Spot::Ended { .. } => {
                let Some(ending) = Ending::unpack(run.lane) else { return };
                self.endings
                    .entry(run.id)
                    .and_modify(|held| {
                        held.by = held.by.min(run.start);
                        if run.start >= held.seen {
                            held.ending = ending;
                            held.seen = run.start;
                        }
                    })
                    .or_insert(Ended { by: run.start, ending, seen: run.start });
            }
            Spot::Covered { .. } | Spot::Read { .. } => {}
        }
    }

    pub(crate) fn status(&self, id: i64) -> &'static str {
        match self.endings.get(&id).map(|e| e.ending.outcome) {
            Some(Outcome::Completed) => COMPLETED,
            Some(Outcome::Switched) => SWITCHED,
            Some(Outcome::Unknown) => OUTCOME_NOT_RECORDED,
            None if self.items.get(&id).is_some_and(|item| item.open) => IN_PROGRESS,
            None => OUTCOME_NOT_RECORDED,
        }
    }

    pub(crate) fn origin(&self, id: i64) -> Option<(i64, u32)> {
        let lane = self.items.get(&id)?.lane;
        let (holder, tech) = (lane_holder_slot(lane), run_tech_id(id));
        let mut after = id;
        let mut origin = None;
        loop {
            let before = self
                .items
                .iter()
                .filter(|&(&other, item)| run_tech_id(other) == tech && lane_holder_slot(item.lane) == holder && first_observed(other) < first_observed(after))
                .max_by_key(|&(&other, _)| first_observed(other));
            let Some((&before, item)) = before else { break };
            match self.endings.get(&before) {
                Some(ended) if ended.ending.outcome == Outcome::Switched && ended.by <= first_observed(after) => {
                    after = before;
                    origin = Some((before, lane_slot_index(item.lane)));
                }
                _ => break,
            }
        }
        origin.filter(|&(_, slot)| slot != lane_slot_index(lane))
    }

    pub(crate) fn took(&self, id: i64) -> Option<i32> {
        let ended = self.endings.get(&id).filter(|e| e.ending.outcome == Outcome::Completed && e.ending.end_exact)?;
        let began = self.origin(id).map_or(id, |(origin, _)| origin);
        let exact = if began == id { ended.ending.start_exact } else { self.endings.get(&began)?.ending.start_exact };
        exact.then(|| day(ended.by) - day(first_observed(began)))
    }
}

fn days(n: i32) -> String {
    widget_data::format::counted(n, "day", "days")
}

fn without(stretch: (i32, i32), taken: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let (mut from, to) = stretch;
    let mut out = Vec::new();
    for &(a, z) in taken {
        if z < from || a > to {
            continue;
        }
        if a > from {
            out.push((from, a - 1));
        }
        from = from.max(z.saturating_add(1));
        if from > to {
            return out;
        }
    }
    out.push((from, to));
    out
}

fn covered_at(spans: &[(i32, i32)], hour: i32) -> bool {
    spans.iter().any(|&(a, z)| a <= hour && hour <= z)
}

fn blank_wording(first: i32, hour: i32, open: &[ClippedRun], taken: &[(i32, i32)], holder: &[(i32, i32)], gaps: &[(i32, i32)]) -> Option<&'static str> {
    let mut filled: Vec<(i32, i32)> = taken.iter().chain(gaps).copied().chain(open.iter().map(|r| (r.start, r.end.unwrap_or(hour)))).collect();
    filled.sort_unstable();
    let mut wording = None;
    for (a, z) in without((first, hour), &filled) {
        let opens_next = open.iter().any(|r| !r.held_before && r.start == z.saturating_add(1));
        let closed_before = covered_at(holder, a) && open.iter().any(|r| !r.unseen && r.end.is_some_and(|e| e.saturating_add(1) == a));
        let words = match (opens_next, closed_before) {
            (true, false) => NOT_YET_OPENED,
            (false, true) => CLOSED,
            _ => return None,
        };
        if wording.is_some_and(|held| held != words) {
            return None;
        }
        wording = Some(words);
    }
    wording
}

#[derive(Default)]
struct Slot {
    runs: Vec<ClippedRun>,
    every: Vec<(i32, i32)>,
    open: Vec<ClippedRun>,
    reads: Vec<(i32, i32, (SlotReading, Option<i32>))>,
    now: Option<i64>,
}

fn blank_of(first: i32, hour: i32, open: &[ClippedRun], every: &[(i32, i32)], holder: &[(i32, i32)], gaps: &[(i32, i32)]) -> Option<&'static str> {
    let idle = open.iter().any(|stretch| !without((stretch.start, stretch.end.unwrap_or(hour)), every).is_empty());
    let mut filled: Vec<(i32, i32)> = every.iter().chain(gaps).copied().chain(open.iter().map(|r| (r.start, r.end.unwrap_or(hour)))).collect();
    filled.sort_unstable();
    let outside = without((first, hour), &filled).into_iter().any(|(a, z)| a <= z);
    match (idle, outside) {
        (true, false) => Some(IDLE),
        (true, true) => None,
        (false, _) => blank_wording(first, hour, open, every, holder, gaps),
    }
}

pub fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    if !matches!(slice.window.base, Base::History { .. }) {
        return Err(views::not_recorded(NOT_HISTORY));
    }
    let (tag, labels, country) = resolve_viewer(options, beside)?;
    let chosen_folders = if options.rows(FOLDERS_OPTION.name).is_empty() {
        None
    } else {
        Some(views::choices::any(options, beside, &FOLDERS_OPTION)?)
    };
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS).map_err(views::not_recorded)?;
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);
    let stints: Vec<(u32, i32, i32)> = tenancy
        .stints(country, first, hour)
        .into_iter()
        .filter_map(|(slot, a, z)| Some((u32::try_from(slot).ok()?, a, z)))
        .collect();

    let mut stint_slots: Vec<u32> = stints.iter().map(|&(s, ..)| s).collect();
    stint_slots.sort_unstable();
    stint_slots.dedup();
    let mut replay = HistoryReplay::default();
    let mut gaps: Vec<Gap> = Vec::new();
    slice.window.gains(None, hour, |g| replay_gains(&mut replay, g, None, hour, &mut gaps, &stint_slots));
    let shown = across_loads(replay.shown(first).runs);

    let mut journal = Journal::default();
    let mut assignments = Vec::new();
    let mut holder: Vec<(i32, i32)> = Vec::new();
    let mut slots: BTreeMap<u32, Slot> = BTreeMap::new();
    for run in shown {
        match spot(run.key) {
            Spot::Run { .. } => {
                journal.note(&run);
                assignments.push(run);
            }
            Spot::Ended { .. } => journal.note(&run),
            Spot::Covered { member: HOLDER_MEMBER, .. } => holder.extend(clip_run_to_stints(&run, &stints, hour).into_iter().map(|r| (r.start, r.end.unwrap_or(hour)))),
            Spot::Covered { member, .. } => slots.entry(member).or_default().open.extend(clip_run_to_stints(&run, &stints, hour)),
            Spot::Read { lane } => {
                let Some(reading) = SlotReading::unpack(run.lane) else { continue };
                let read = (!run.held_before).then_some(run.start);
                let reads = clip_run_to_stints(&Run { lane, ..run }, &stints, hour).into_iter().map(|r| (r.start, r.end.unwrap_or(hour), (reading, read)));
                slots.entry(lane_slot_index(lane)).or_default().reads.extend(reads);
            }
        }
    }
    holder.sort_unstable();

    let (open_slots, live_progress) = live_slots_for(beside, &tag);
    let tech_folders = tech_folders_map(beside);
    let by_category = options.toggle(BY_CATEGORY.name);
    let mut used_folders: BTreeSet<String> = BTreeSet::new();
    for slot_index in open_slots {
        slots.entry(slot_index).or_default();
    }
    for run in assignments {
        let clipped = clip_run_to_stints(&run, &stints, hour);
        if clipped.is_empty() {
            continue;
        }
        let slot = slots.entry(lane_slot_index(run.lane)).or_default();
        slot.every.extend(clipped.iter().map(|r| (r.start, r.end.unwrap_or(hour))));
        if clipped.iter().any(|r| r.end.is_none()) && journal.status(run.id) == IN_PROGRESS {
            slot.now = Some(run.id);
        }
        let folder = tech_folders.get(&run_tech_id(run.id));
        if let Some(picks) = &chosen_folders
            && !folder.is_some_and(|f| picks.holds(&f.key))
        {
            continue;
        }
        if let Some(f) = folder {
            used_folders.insert(f.key.clone());
        }
        slot.runs.extend(clipped);
    }

    let tech_labels = Labels::from(beside, &TECHNOLOGIES);
    let mut b = TimelineBuilder::new(hour, first);
    b.placed(views::chart::legend_at(options)).hidden(&views::chart::hidden(options));
    if let Some(hours) = views::chart::trailing(options) {
        b.trailing(hours);
    }
    if by_category
        && !used_folders.is_empty()
        && let Some(Side::Read(folder_state)) = beside.of(&FOLDERS)
        && folder_state.missing.is_none()
        && let Some(name_col) = folder_state.table.column(dataset::NAME.key)
    {
        let paint_col = folder_state.table.column(dataset::PAINT.key);
        for row in folder_state.table.rows() {
            if !used_folders.contains(row.key.as_str()) {
                continue;
            }
            if let Some(label) = row.cells[name_col].text().cloned() {
                let paint = paint_col.and_then(|c| match &row.cells[c] {
                    widget_data::model::Cell::Paint(p) => data_paint(Some(*p)),
                    _ => None,
                });
                b.legend(label, paint);
            }
        }
    }
    let gaps: Vec<Gap> = gaps.into_iter().filter(|g| g.last.is_none_or(|l| l >= first)).collect();
    let gap_spans: Vec<(i32, i32)> = gaps.iter().map(|g| (g.first.max(first), g.last.unwrap_or(hour))).collect();
    for g in gaps {
        b.gap(g.first.max(first), g.last, g.kind, g.reason);
    }

    for (slot_index, slot) in slots {
        let Slot { runs: mut slot_runs, mut every, open, reads, now } = slot;
        let progress: Vec<(i32, i32, (SlotReading, Option<i32>))> = reads.iter().copied().filter(|(_, _, (r, _))| !matches!(r, SlotReading::Saved(_))).collect();
        every.sort_unstable();
        let lane_key = format!("slot:{slot_index}");
        slot_runs.sort_by_key(|r| (r.start, r.id, r.key));
        let now = now.map(|id| tech_labels.who(run_tech_id(id)));
        let open_now = open.iter().any(|stretch| stretch.end.is_none());
        let mut lane = b.lane(&lane_key, known(&format!("Slot {}", slot_index + 1)));
        lane = match &now {
            Some((name, _, art)) => {
                let sub = lane.sub(researching(name, live_progress.get(&slot_index).and_then(live_text).as_deref())).sub_names(name.clone());
                match art {
                    Some(art) => sub.sub_icon(art.clone()),
                    None => sub,
                }
            }
            None if open_now => {
                let banked = reads.iter().rev().find_map(|&(a, z, (reading, _))| match reading {
                    SlotReading::Saved(raw) if (a..=z).contains(&hour) => Fixed::from_i64(raw, 5).ok().map(Value::known),
                    _ => None,
                });
                let saved = banked_days(banked.as_ref());
                lane.sub(match saved.text() {
                    Some(days) => known(&format!("{IDLE} · {}", days.as_str())),
                    None => known(IDLE),
                })
            }
            None if every.is_empty() => lane.sub(known(NO_RESEARCH)),
            None => lane.sub(known(CLOSED)),
        };
        let idle: Vec<(i32, i32)> = open.iter().flat_map(|stretch| without((stretch.start, stretch.end.unwrap_or(hour)), &every).into_iter().map(move |(a, z)| (a, z, stretch.end.is_none() && z >= hour))).filter(|&(a, z, _)| a <= z).map(|(a, z, ongoing)| (a, if ongoing { i32::MAX } else { z })).collect();
        let mut filled = every.clone();
        filled.extend(idle.iter().map(|&(a, z)| (a, z.min(hour))));
        filled.sort_unstable();
        let filtered = slot_runs.len() < every.len();
        if let Some(words) = blank_of(first, hour, &open, &filled, &holder, &gap_spans).filter(|_| !filtered) {
            let _ = lane.blank(known(words));
        }
        for &(a, z) in &idle {
            let end = (z != i32::MAX).then_some(z);
            let saved = reads.iter().rev().find_map(|&(ra, rz, (reading, _))| match reading {
                SlotReading::Saved(raw) if ra <= z.min(hour) && rz >= a => Fixed::from_i64(raw, 5).ok().map(Value::known),
                _ => None,
            });
            let mut entry = b.run(&lane_key, &format!("idle@{a}"), a, end).label(known(IDLE)).tone(Tone::Outline);
            if let Some(days) = banked_days(saved.as_ref()).text() {
                entry = entry.fact(SAVED, known(days.as_str()));
            }
            let _ = entry;
        }
        for (shade, run) in slot_runs.into_iter().enumerate() {
            let (label, paint, art) = tech_labels.who(run_tech_id(run.id));
            let status = journal.status(run.id);
            let folder = tech_folders.get(&run_tech_id(run.id)).and_then(|f| f.name.clone());
            let tone = match (by_category, run.end) {
                (true, _) | (false, None) => Tone::Full,
                (false, Some(_)) if shade % 2 == 0 => Tone::Light,
                (false, Some(_)) => Tone::Lighter,
            };
            let single = run.end.is_some_and(|e| e.max(run.start) == run.start);
            let split = if status == IN_PROGRESS && !single { progress.as_slice() } else { &[] };
            for piece in pieces(run.start, run.end.map(|e| e.max(run.start)), split, hour) {
                let id = format!("{}@{}#{}", run.key, piece.start, run.id);
                let mut entry = if single { b.event(&lane_key, &id, run.start) } else { b.run(&lane_key, &id, piece.start, piece.end) };
                entry = entry
                    .label(label.clone())
                    .tone(tone)
                    .since(if piece.first && run.held_before { Since::HeldBefore } else { Since::Seen })
                    .until(if piece.last && run.unseen { Until::Unseen } else { Until::Seen })
                    .fact(STATUS, if status == OUTCOME_NOT_RECORDED { TextValue::NotRecorded(reason(status)) } else { known(status) });
                if let Some(art) = &art {
                    entry = entry.icon(art.clone());
                }
                if let Some(folder) = &folder {
                    entry = entry.fact(CATEGORY, folder.clone());
                }
                if let Some((reading, read)) = piece.reading {
                    let shown = match reading {
                        SlotReading::Progress(thousandths) => progress_text(thousandths),
                        SlotReading::Saved(_) | SlotReading::ProgressNotRecorded => TextValue::NotRecorded(reason(PROGRESS_UNREAD)),
                    };
                    entry = entry.fact(PROGRESS, shown);
                    if let Some(read) = read {
                        entry = entry.fact(READ, known(&format_day(read)));
                    }
                }
                if let Some(n) = journal.took(run.id) {
                    entry = entry.fact(TOOK, known(&days(n)));
                }
                if let Some((_, from)) = (status == COMPLETED).then(|| journal.origin(run.id)).flatten() {
                    entry = entry.fact(STARTED_IN, known(&format!("Slot {}", from + 1)));
                }
                if by_category
                    && matches!(status, COMPLETED | IN_PROGRESS)
                    && let Some(paint) = data_paint(paint)
                {
                    entry.paint(paint);
                }
            }
        }
        for stretch in &open {
            if !stretch.held_before {
                let _ = b.event(&lane_key, &format!("opened@{}", stretch.start), stretch.start).label(known(OPENED));
            }
        }
    }

    b.build().map_err(views::not_built)
}

pub fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let first = slice.window.first;
    let target = hour.min(slice.through).max(first);
    let base = model.hour;
    let (tag, labels, country) = resolve_viewer(options, beside)?;
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS).map_err(views::not_recorded)?;
    let (open_slots, live_progress) = live_slots_for(beside, &tag);
    let stints: BTreeSet<u32> = tenancy
        .stints(country, first, target)
        .into_iter()
        .filter_map(|(slot, _, _)| u32::try_from(slot).ok())
        .collect();
    let has_open_gap = model.spec.0.gaps.last().is_some_and(|g| g.last.is_none());
    let all_slots_shown = open_slots.iter().all(|s| model.lanes.position(&widget_data::model::RowKey::new(format!("slot:{s}"))).is_some());
    let quiet = target >= base
        && !has_open_gap
        && live_progress.is_empty()
        && all_slots_shown
        && !tenancy.changes_in(base, target)
        && gains.iter().filter(|(h, _)| *h > base && *h <= target).all(|(_, gain)| match gain {
            Gain::History { records, .. } => records.iter().all(|record| match record {
                Record::Open { key, .. } | Record::Close { key } => !stints.contains(&spot_holder_slot(*key)),
                Record::Dark(_) | Record::Sight { .. } | Record::Seed { .. } => false,
                Record::Set { .. } | Record::Gone { .. } => true,
            }),
            Gain::Series(_) | Gain::Log { .. } => false,
        });
    if quiet {
        let delta = TimelineDelta { hour: (target != base).then_some(target), ..TimelineDelta::default() };
        return model.apply(&delta).map_err(views::not_built);
    }
    *model = project(options, slice, beside, target)?;
    Ok(())
}

pub static DEFAULT: View = View {
    kind: "research",
    view: "default",
    title: "Research History",
    group: "Research",
    label: "Timeline",
    family: Family::Timeline,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Timeline(Stepping { project, step, trailing: views::chart::trailing }),
};

#[cfg(test)]
mod across_load_tests {
    use dataset::stream_replay::Run;

    use crate::history::{pack_run_id, research_lane};

    fn run(start: i32, end: Option<i32>, tech: u32, held_before: bool) -> Run {
        let lane = research_lane(7, 0);
        Run { key: lane, lane, start, id: pack_run_id(start, tech), held_before, end, unseen: false }
    }

    #[test]
    fn research_that_carries_on_across_a_load_that_missed_no_hour_is_one_run() {
        let joined = super::across_loads(vec![run(2, Some(9), 22, false), run(10, None, 22, true)]);
        assert_eq!(joined.iter().map(|r| (r.id, r.start, r.end, r.held_before)).collect::<Vec<_>>(), [(pack_run_id(2, 22), 2, None, false)], "the recorder observes the assignment afresh after the load, but the game's research went on: one run, started when first seen, no outcome at the load");
        assert_eq!(super::across_loads(vec![run(2, Some(9), 22, false), run(10, None, 23, true)]).len(), 2, "another technology in the slot is another run");
        assert_eq!(super::across_loads(vec![run(2, Some(9), 22, false), run(12, None, 22, true)]).len(), 2, "across hours not recorded nothing is joined");
        assert_eq!(super::across_loads(vec![run(2, Some(9), 22, false), run(10, None, 22, false)]).len(), 2, "a run the recorder saw begin is its own run");
        let ended = crate::history::ended_key(7, 0, 0).unwrap();
        let outcome = Run { key: ended, lane: 0, start: 14, id: pack_run_id(10, 22), held_before: false, end: None, unseen: false };
        let joined = super::across_loads(vec![run(2, Some(9), 22, false), run(10, Some(13), 22, true), outcome]);
        assert_eq!(joined.iter().find(|r| r.key == ended).map(|r| r.id), Some(pack_run_id(2, 22)), "the outcome the recorder wrote for the run it saw after the load ends the joined run");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::State;
    use dataset::stream::Decoder;
    use dataset::stream_out::HistoryOut;
    use views::{Base, Beside, Gain, OptionValue, Side, Slice, Window};
    use widget_data::model::{Cell, Column, RowKey, Table};
    use widget_data::{Fixed, Text, TextValue, Value};
    use widget_models::timeline::R;

    use super::*;
    use crate::history::{covered_key, ended_key, pack_run_id, read_key, research_lane, technologies_columns};
    use crate::slots::{STATUS_RESEARCHING, folders_columns, table_columns};

    fn holders_state(entries: &[(u32, &str, &str, i32, Option<i32>)]) -> State {
        let mut table = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let known_cell = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
        let num = |v: i64| Cell::Value(Value::known(Fixed::integer(i128::from(v))));
        for &(slot, tag, name, first, last) in entries {
            let last_cell = last.map_or(Cell::Empty, |l| num(i64::from(l)));
            table
                .push(
                    RowKey::new(format!("{tag}#{slot}@{first}")),
                    vec![known_cell(name), Cell::Paint(Paint::Series((slot % 10) as u8)), Cell::Art(dataset::art::flag([tag], tag)), known_cell(tag), num(i64::from(slot)), num(i64::from(first)), last_cell],
                )
                .unwrap();
        }
        State::new(table)
    }

    #[test]
    fn research_timeline_follows_country_across_slot_change_keeps_progress_out_of_names_and_steps_equally() {
        assert_eq!(DEFAULT.hosted(), Ok(()));
        let mut out = HistoryOut::new();
        let mut decoder = Decoder::default();
        let completed = |start_exact| Ending { outcome: Outcome::Completed, start_exact, end_exact: true }.pack();
        let switched = Ending { outcome: Outcome::Switched, start_exact: true, end_exact: true }.pack();
        let covered = |slot, member| covered_key(slot, member).unwrap();
        let ended = |slot, index| ended_key(slot, 0, index).unwrap();
        let spans: Vec<(u64, u64, i64, i32, i32, bool)> = vec![
            (research_lane(7, 0), research_lane(7, 0), pack_run_id(2, 22), 2, 10, true),
            (ended(7, 0), completed(true), pack_run_id(2, 22), 11, 14, false),
            (research_lane(3, 0), research_lane(3, 0), pack_run_id(4, 33), 4, 9, true),
            (research_lane(3, 1), research_lane(3, 1), pack_run_id(16, 33), 16, 20, true),
            (research_lane(3, 0), research_lane(3, 0), pack_run_id(15, 44), 15, 16, true),
            (ended(3, 0), switched, pack_run_id(15, 44), 17, 20, false),
            (research_lane(3, 2), research_lane(3, 2), pack_run_id(17, 44), 17, 18, true),
            (ended(3, 2), completed(false), pack_run_id(17, 44), 19, 20, false),
            (covered(7, HOLDER_MEMBER), research_lane(7, HOLDER_MEMBER), 0, 0, 14, false),
            (covered(3, HOLDER_MEMBER), research_lane(3, HOLDER_MEMBER), 0, 0, 14, false),
            (covered(3, HOLDER_MEMBER), research_lane(3, HOLDER_MEMBER), 15, 15, 20, false),
            (covered(7, 0), research_lane(7, 0), 0, 0, 14, false),
            (covered(7, 1), research_lane(7, 1), 6, 6, 14, true),
            (covered(3, 0), research_lane(3, 0), 15, 15, 20, false),
            (covered(3, 1), research_lane(3, 1), 15, 15, 20, false),
            (covered(3, 2), research_lane(3, 2), 15, 15, 20, false),
            (read_key(3, 1).unwrap(), SlotReading::Progress(30_000).pack(), 0, 15, 17, true),
            (read_key(3, 1).unwrap(), SlotReading::Progress(42_500).pack(), 0, 18, 20, true),
            (read_key(7, 1).unwrap(), SlotReading::Saved(250_000).pack(), 0, 5, 14, true),
        ];
        let gains: Vec<(i32, Gain)> = (0..=20)
            .map(|hour| {
                out.begin(hour);
                out.lit();
                let keys: BTreeSet<u64> = spans.iter().map(|span| span.0).collect();
                for key in keys {
                    match spans.iter().find(|span| span.0 == key && (span.3..=span.4).contains(&hour)) {
                        Some(&(_, lane, id, first, _, began)) => out.present(key, lane, id, began && hour == first),
                        None => out.absent(key),
                    }
                }
                let mut bytes = Vec::new();
                if hour == 0 {
                    out.take(&mut Vec::new());
                    out.seed(&mut bytes);
                } else {
                    out.take(&mut bytes);
                }
                (hour, Gain::History { hour, records: decoder.hour(hour, &bytes).unwrap() })
            })
            .collect();
        let window = Window::new(Base::History { from: 0 }, 0, 20, gains.clone());

        let holders_state = holders_state(&[(7, "KQA", "Qarn Union", 0, Some(14)), (3, "KQB", "Bexmark", 0, Some(14)), (3, "KQA", "Qarn Union", 15, None)]);

        let mut tech_table = Table::new(technologies_columns());
        let known_cell = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
        tech_table
            .push(
                RowKey::from("#22"),
                vec![
                    known_cell("Optic Relay"),
                    Cell::Paint(Paint::Series(0)),
                    Cell::Empty,
                    known_cell("zz_optic_relay"),
                    known_cell("zz_optics_folder"),
                    known_cell("Optics"),
                ],
            )
            .unwrap();
        tech_table
            .push(
                RowKey::from("#33"),
                vec![
                    known_cell("Coil Lattice"),
                    Cell::Paint(Paint::Series(1)),
                    Cell::Empty,
                    known_cell("zz_coil_lattice"),
                    known_cell("zz_coil_folder"),
                    known_cell("Coils"),
                ],
            )
            .unwrap();
        tech_table
            .push(
                RowKey::from("#44"),
                vec![known_cell("Wave Guide"), Cell::Paint(Paint::Series(1)), Cell::Empty, known_cell("zz_wave_guide"), known_cell("zz_coil_folder"), known_cell("Coils")],
            )
            .unwrap();

        let mut folders_table = Table::new(folders_columns());
        folders_table
            .push(RowKey::from("zz_optics_folder"), vec![known_cell("Optics"), Cell::Paint(Paint::Series(0)), Cell::Value(Value::known(Fixed::integer(0)))])
            .unwrap();
        folders_table
            .push(RowKey::from("zz_coil_folder"), vec![known_cell("Coils"), Cell::Paint(Paint::Series(1)), Cell::Value(Value::known(Fixed::integer(1)))])
            .unwrap();

        let mut slots_table = Table::new(table_columns());
        slots_table
            .push(
                RowKey::from("KQA#3/s/1"),
                vec![
                    Cell::Value(Value::known(Fixed::integer(1))),
                    known_cell(STATUS_RESEARCHING),
                    known_cell("Coil Lattice"),
                    Cell::Empty,
                    Cell::Value(Value::known(Fixed::from_i64(42_500, 3).unwrap())),
                    Cell::Value(Value::known(Fixed::integer(15))),
                    Cell::Value(Value::Zero),
                    Cell::Value(Value::known(Fixed::integer(20))),
                    known_cell("zz_coil_lattice"),
                    known_cell("zz_coil_folder"),
                    known_cell("Coils"),
                ],
            )
            .unwrap();

        let sides = [
            Side::Read(Arc::new(holders_state)),
            Side::Read(Arc::new(State::new(tech_table))),
            Side::Read(Arc::new(State::new(slots_table))),
            Side::Read(Arc::new(State::new(folders_table))),
        ];
        let beside = Beside::new(DEFAULT.beside(), &sides);

        let none = DEFAULT.options([]).unwrap();
        assert_eq!(project(&none, &Slice { window: Arc::clone(&window), through: 20 }, &beside, 20).unwrap_err(), views::common::choose_country());

        let opts = DEFAULT.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
        let model = project(&opts, &Slice { window: Arc::clone(&window), through: 20 }, &beside, 20).unwrap();

        let lane_keys: Vec<&str> = model.lanes.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(lane_keys, ["slot:0", "slot:1", "slot:2"]);
        let kqb = format!("#{}", pack_run_id(4, 33));
        assert!(model.runs.rows().all(|row| !row.key.as_str().ends_with(&kqb)), "KQB's earlier run on slot 3 must never be attributed to KQA");
        let text = |m: &TimelineModel, i: usize, column: usize| m.runs.get(i, column).and_then(Cell::text).and_then(TextValue::text).map(|t| t.as_str().to_owned());
        let fact = |m: &TimelineModel, i: usize, label: &str| m.runs.columns().iter().position(|c| &*c.label == label).and_then(|column| text(m, i, column));
        let tech_runs = |m: &TimelineModel| -> Vec<usize> { (0..m.runs.len()).filter(|&i| !matches!(text(m, i, R::Label.at()).as_deref(), Some(IDLE | OPENED))).collect() };
        let runs = tech_runs(&model);
        let labels: Vec<String> = runs.iter().map(|&i| text(&model, i, R::Label.at()).unwrap()).collect();
        assert_eq!(labels.len(), 5, "{labels:?}");
        assert_eq!(labels[0], "Optic Relay");
        assert_eq!(labels[2], "Coil Lattice", "a run is named by its technology alone; its progress is a field of its own");
        let (relay, switched_piece, coil, guide, coil_later) = (runs[0], runs[1], runs[2], runs[3], runs[4]);
        assert_eq!((labels[1].as_str(), labels[3].as_str(), labels[4].as_str()), ("Wave Guide", "Wave Guide", labels[2].as_str()));
        let span = |i: usize| (model.runs.get(i, R::Start.at()).and_then(Cell::int), model.runs.get(i, R::End.at()).and_then(Cell::int));
        assert_eq!((span(coil), span(coil_later)), ((Some(16), Some(17)), (Some(18), None)), "a run in progress is split where its recorded progress changes");
        assert!(fact(&model, coil, PROGRESS).is_some_and(|p| p.starts_with("30") && p.ends_with('%')), "{:?}", fact(&model, coil, PROGRESS));
        assert_eq!(fact(&model, coil, READ), Some(format_day(15)), "a reading shows the date it was read, before the run it describes");
        assert!(fact(&model, coil_later, PROGRESS).is_some_and(|p| p.ends_with('%')), "the latest reading is the run's progress fact");
        let sub = |m: &TimelineModel, lane: &str| m.lanes.position(&RowKey::from(lane)).and_then(|i| m.lanes.rows()[i].cells[widget_models::timeline::L::Sub.at()].text().and_then(TextValue::text).map(|t| t.as_str().to_owned()));
        let live = format_value(&Value::known(Fixed::from_i64(42_500, 3).unwrap()), &Format::RecordedPercent(crate::slots::PROGRESS_GAME_DECIMALS), &FormatOptions::default()).unwrap().drawn;
        assert_eq!(live, "42.5%", "research progress shows the game's one decimal in every research widget");
        assert_eq!(sub(&model, "slot:1"), Some(format!("Coil Lattice \u{b7} {live}")), "a researching slot's second line is the technology and the slots table's own progress");
        assert_eq!(sub(&model, "slot:0").as_deref(), Some(IDLE), "an open slot researching nothing is idle");
        assert_eq!(fact(&model, relay, PROGRESS), None, "a completed run gives no progress");
        assert_eq!(fact(&model, relay, STATUS).as_deref(), Some(COMPLETED));
        assert_eq!(fact(&model, relay, TOOK).as_deref(), Some("0 days"), "an exact start and an exact completion give the days it took");
        assert_eq!(model.runs.get(relay, R::Paint.at()), Some(&Cell::Empty), "without Colour By Category every technology takes the run colour");
        let tone = |m: &TimelineModel, i: usize| m.runs.get(i, R::Tone.at()).and_then(|c| widget_models::timeline::pick(widget_models::timeline::TONES, c));
        assert_eq!((tone(&model, relay), tone(&model, switched_piece), tone(&model, coil_later)), (Some(Tone::Light), Some(Tone::Lighter), Some(Tone::Full)), "finished technologies alternate shades by their place in the slot, the one in progress is full");
        assert!(model.spec.0.legend.is_empty(), "the category legend shows only with Colour By Category");
        let by_category = DEFAULT.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))), ("byCategory".to_owned(), OptionValue::Toggle(true))]).unwrap();
        let coloured = project(&by_category, &Slice { window: Arc::clone(&window), through: 20 }, &beside, 20).unwrap();
        assert_eq!(coloured.runs.get(relay, R::Paint.at()), Some(&Cell::Paint(Paint::Series(0))), "by category a technology takes its category's colour");
        assert_eq!(coloured.spec.0.legend.len(), 2, "with the legend of the categories drawn");
        assert_eq!(fact(&model, relay, CATEGORY).as_deref(), Some("Optics"), "the hover names the category");
        assert_eq!(fact(&model, switched_piece, STATUS).as_deref(), Some(SWITCHED));
        assert_eq!(model.runs.get(switched_piece, R::Paint.at()), Some(&Cell::Empty), "a switched assignment keeps the fallback look");
        assert_eq!(fact(&model, coil, STATUS).as_deref(), Some(IN_PROGRESS));
        assert_eq!(fact(&model, coil, TOOK), None);
        assert_eq!(fact(&model, guide, STATUS).as_deref(), Some(COMPLETED));
        assert_eq!(fact(&model, guide, STARTED_IN).as_deref(), Some("Slot 1"), "a technology switched out of slot 1 and finished in slot 3 started in slot 1");
        assert_eq!(fact(&model, guide, TOOK).as_deref(), Some("0 days"), "the days count from where it started, exact there");
        assert_eq!(fact(&model, relay, STARTED_IN), None);

        let on = |lane: &str| (0..model.runs.len()).filter(|&i| model.runs.row_at(i).and_then(widget_models::timeline::lane_of).map(RowKey::as_str) == Some(lane)).collect::<Vec<_>>();
        let spans_of = |lane: &str, label: &str| -> Vec<(Option<i64>, Option<i64>)> {
            on(lane)
                .into_iter()
                .filter(|&i| text(&model, i, R::Label.at()).as_deref() == Some(label))
                .map(|i| (model.runs.get(i, R::Start.at()).and_then(Cell::int), model.runs.get(i, R::End.at()).and_then(Cell::int)))
                .collect()
        };
        assert_eq!(spans_of("slot:1", OPENED), [(Some(6), Some(6))], "a slot that opened while recorded is marked where it opened");
        assert_eq!(spans_of("slot:0", OPENED), [], "a slot open when its coverage began has no opening mark");
        assert_eq!(spans_of("slot:0", IDLE), [(Some(0), Some(1)), (Some(11), Some(14)), (Some(17), None)], "each idle stretch of an open slot is an outlined bar of its own, the last ongoing");
        let idle_tones: Vec<Option<Tone>> = on("slot:0").into_iter().filter(|&i| text(&model, i, R::Label.at()).as_deref() == Some(IDLE)).map(|i| model.runs.get(i, R::Tone.at()).and_then(|c| widget_models::timeline::pick(widget_models::timeline::TONES, c))).collect();
        assert!(idle_tones.iter().all(|t| *t == Some(Tone::Outline)), "idle bars are outlined: {idle_tones:?}");
        let blank = |lane: &str| model.lanes.position(&RowKey::from(lane)).and_then(|i| model.lanes.rows()[i].cells[widget_models::timeline::L::Blank.at()].text().and_then(TextValue::text).map(|t| t.as_str().to_owned()));
        assert_eq!(blank("slot:0"), None, "a slot open throughout draws its idle stretches, so no empty stretch is left to name");
        assert_eq!(blank("slot:1").as_deref(), Some(NOT_YET_OPENED), "its idle stretches drawn, a slot's only empty stretch is before it opened");
        assert_eq!(blank("slot:2"), None, "a stretch before a slot whose opening was not seen is not named");

        let filtered_opts = DEFAULT
            .options([
                ("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))),
                ("folders".to_owned(), OptionValue::Rows(vec![Arc::from("zz_optics_folder")])),
            ])
            .unwrap();
        let filtered = project(&filtered_opts, &Slice { window: Arc::clone(&window), through: 20 }, &beside, 20).unwrap();
        let kept = tech_runs(&filtered);
        assert_eq!(kept.len(), 1);
        assert_eq!(text(&filtered, kept[0], R::Label.at()).as_deref(), Some("Optic Relay"));
        assert_eq!(sub(&filtered, "slot:1"), sub(&model, "slot:1"), "a folder filter hides technologies, never what a slot researches now");

        assert_eq!(crate::technologies_view::TECHNOLOGIES_VIEW.hosted(), Ok(()));
        let table = crate::technologies_view::project(&opts, &Slice { window: Arc::clone(&window), through: 20 }, &beside, 20).unwrap();
        let rows = table.rows();
        let completed = table.column("completed").unwrap();
        let shown: Vec<String> = (0..table.len())
            .map(|row| match rows.cell(row, completed) {
                widget_models::table::TableCell::Figure(f) => format_value(&f.value, f.format.as_ref().unwrap_or(&Format::Progress), &FormatOptions::default()).map(|t| t.drawn).unwrap_or_default(),
                other => format!("{other:?}"),
            })
            .collect();
        let in_progress = (0..table.len()).find_map(|row| rows.cell(row, completed).figure().filter(|f| f.format != Some(Format::Date)).cloned());
        assert!(in_progress.is_some_and(|f| f.value == Value::known(Fixed::from_i64(42_500, 3).unwrap())), "research in progress carries the slot's progress as a figure, which the table draws as a filled track");
        assert!(table.look(completed).bars && table.columns()[completed].format == Format::Progress, "the Completed column is a progress column, so research in progress fills a bar as Active Research does");
        assert!(table.spec().foot_unit.is_none(), "the table never says since when it counts: the recording's first day says nothing the dates do not");
        let who = table.column("technology").unwrap();
        assert!((0..table.len()).all(|row| matches!(rows.cell(row, who), widget_models::table::TableCell::Who(w) if w.sub.is_none())), "a technology's name stands alone, without its folder under it");
        assert_eq!(table.len(), 3, "every technology researched or in progress, once, and never a switched-away assignment: {shown:?}");
        assert!(shown.contains(&live), "research in progress reads the slots table's progress, under its Researching group: {shown:?}");
        let groups: Vec<&str> = table.spec().groups.iter().map(|g| &*g.key).collect();
        assert_eq!(groups, ["researching", "completed"], "research in progress sits in its own group above what is completed");
        assert!(shown.contains(&format_day(11)) && shown.contains(&format_day(19)), "a finished one reads the day it was completed: {shown:?}");
        assert_eq!(table.spec().end_note.as_deref(), Some("2 Researched \u{b7} 1 In Progress"));
        let days = table.column("days").unwrap();
        let guide_days = (0..table.len()).find(|&row| rows.cell(row, completed).figure().is_some_and(|f| f.value == Value::known(Fixed::integer(19)))).map(|row| rows.cell(row, days).clone());
        assert!(matches!(&guide_days, Some(widget_models::table::TableCell::Figure(f)) if f.value == Value::known(Fixed::integer(0))), "days count from where it started, exact there: {guide_days:?}");
        let started = table.column("started").unwrap();
        let started_texts: Vec<String> = (0..table.len()).filter_map(|row| match rows.cell(row, started) { widget_models::table::TableCell::Text(text, _) => text.text().map(|t| t.as_str().to_owned()), _ => None }).collect();
        assert!(started_texts.iter().any(|t| *t == format!("< {}", format_day(0))), "research already under way when the recording began reads as before its first day: {started_texts:?}");
        for row in 0..table.len() {
            match rows.cell(row, days) {
                widget_models::table::TableCell::Figure(f) => assert!(!matches!(f.value, Value::NotRecorded(_)), "every row with dates has days, partial at worst, never a refusal: {:?}", f.value),
                other => panic!("days is a figure: {other:?}"),
            }
        }

        let mut stepped = project(&opts, &Slice { window: Arc::clone(&window), through: 12 }, &beside, 12).unwrap();
        assert_eq!(sub(&stepped, "slot:1").as_deref(), Some("Idle · 2.5 Days Banked"), "an open slot can bank days before its first technology");
        step(&opts, &Slice { window: Arc::clone(&window), through: 20 }, &beside, &mut stepped, &gains, 20).unwrap();
        assert_eq!(*stepped, *model);
    }
}
