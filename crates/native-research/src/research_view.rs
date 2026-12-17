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
