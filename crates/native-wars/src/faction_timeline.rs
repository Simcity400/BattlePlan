use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::stream::Dark;
use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use dataset::{NAME, State};
use views::common::COUNTRIES;
use views::series::{HOLDERS, Holding, Labels};
use views::{Base, Beside, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Side, Slice, Stepping, View};
use widget_data::model::{Column, Darkness, Paint, Table, Valid};
use widget_data::value::{Direction, Reason};
use widget_data::{Text, TextValue};
use widget_models::timeline::{Gap, Since, TimelineBuilder, TimelineDelta, TimelineModel, Tone, Until};

use crate::faction_history::FACTION_HISTORY;
use crate::factions::{FACTION_NAMES, name_runs};

pub const DETAIL: &str = "wars:faction";

pub const ENDED: OptionSpec = OptionSpec { name: "ended", label: "Dissolved Factions And Former Members", kind: OptionKind::Toggle { default: true } };
pub const ORDER: OptionSpec = OptionSpec {
    name: views::chart::ORDER,
    label: "Sort Factions",
    kind: OptionKind::Choice { choices: &[("founded", "Date Founded"), ("members", "Most Members"), ("name", "Name")], default: "founded" },
};
pub const MEMBERS: OptionSpec =
    OptionSpec { name: views::chart::MEMBERS, label: "Sort Members", kind: OptionKind::Choice { choices: &[("joined", "Date Joined"), ("name", "Name")], default: "joined" } };

const OPTIONS: &[OptionSpec] = &[COUNTRIES, ORDER, MEMBERS, ENDED, views::chart::WINDOW];
const READS: &[Read] = &[Read { dataset: &FACTION_HISTORY, params: &[] }, HOLDERS, Read { dataset: &FACTION_NAMES, params: &[] }];
const NOT_HISTORY: &str = "This timeline reads a history window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
const NO_HOLDERS: &str = "This timeline reads no holder history (world.holders), so it cannot filter by country.";
const NO_FACTIONS: &str = "This timeline reads faction names (wars.faction-names), and it was not read";
const UNNAMED_FACTION: &str = "wars.faction-names holds no name for this faction up to this hour";
pub const NOT_MEMBER: &str = "Not a member";
pub const MEMBERS_FACT: &str = "Members";

fn reason(text: &str) -> Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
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

fn replay_gains(replay: &mut HistoryReplay, gains: &[(i32, Gain)], through: i32, gaps: &mut Vec<Gap>) {
    for (hour, gain) in gains {
        if *hour > through {
            continue;
        }
        if let Gain::History { hour, records } = gain {
            for event in replay.hour(*hour, records) {
                match event {
                    HistoryEvent::GapBegins { hour, dark } if gaps.last().is_none_or(|g| g.last.is_some()) => {
                        gaps.push(Gap { first: hour, last: None, kind: darkness(&dark), reason: reason(dark.reason()) });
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

fn faction_labels(beside: &Beside<'_>) -> (Labels, BTreeMap<u64, Vec<(i32, TextValue)>>, Option<Arc<str>>) {
    match beside.of(&FACTION_NAMES) {
        Some(Side::Read(names)) => (Labels::read(names), name_runs(names), names.missing.as_ref().map(Arc::from)),
        Some(Side::Without(why)) => (
            Labels::read(&Arc::new(State::with_missing(Table::new(vec![Column::new(NAME.key, NAME.label)]), Arc::clone(why)))),
            BTreeMap::new(),
            Some(Arc::clone(why)),
        ),
        None => (
            Labels::read(&Arc::new(State::with_missing(Table::new(vec![Column::new(NAME.key, NAME.label)]), Arc::from(NO_FACTIONS)))),
            BTreeMap::new(),
            Some(Arc::from(NO_FACTIONS)),
        ),
    }
}

fn clipped_name_runs(runs: &[(i32, TextValue)], first: i32, last: i32) -> Vec<(i32, i32, TextValue)> {
    if runs.is_empty() || first > last {
        return Vec::new();
    }
    let mut out: Vec<(i32, i32, TextValue)> = Vec::new();
    for (idx, (since, name)) in runs.iter().enumerate() {
        let next_start = runs.get(idx + 1).map(|(next, _)| *next);
        let seg_start = (*since).max(first);
        let seg_end = match next_start {
            Some(next) => (next - 1).min(last),
            None => last,
        };
        if seg_start > seg_end {
            continue;
        }
        if let Some((_, prev_end, prev_name)) = out.last_mut()
            && prev_name == name
        {
            *prev_end = seg_end;
        } else {
            out.push((seg_start, seg_end, name.clone()));
        }
    }
    if let Some((start, _, _)) = out.first_mut()
        && *start > first
    {
        *start = first;
    }
    out
}

struct MemberLane {
    key: String,
    slot: u64,
    first: i32,
    ongoing: bool,
    name: TextValue,
    paint: Option<Paint>,
    art: Option<widget_data::Art>,
    runs: Vec<Run>,
}

fn member_changes<'a>(lanes: impl Iterator<Item = &'a MemberLane>, through: i32) -> BTreeMap<i32, i64> {
    let mut changes: BTreeMap<i32, i64> = BTreeMap::new();
    for lane in lanes {
        let mut spans: Vec<(i32, i32)> = lane.runs.iter().map(|run| (run.start, run.end.unwrap_or(through).max(run.start))).collect();
        spans.sort_unstable();
        let mut merged: Vec<(i32, i32)> = Vec::with_capacity(spans.len());
        for (start, end) in spans {
            match merged.last_mut() {
                Some((_, held)) if start <= held.saturating_add(1) => *held = (*held).max(end),
                _ => merged.push((start, end)),
            }
        }
        for (start, end) in merged {
            *changes.entry(start).or_default() += 1;
            *changes.entry(end.saturating_add(1)).or_default() -= 1;
        }
    }
    changes
}

fn pieces(names: &[(i32, i32, TextValue)], fallback: &TextValue, changes: &BTreeMap<i32, i64>, first: i32, last: i32) -> Vec<(i32, i32, TextValue, i64)> {
    let name_at = |hour: i32| names.iter().find(|(start, end, _)| *start <= hour && hour <= *end).map_or_else(|| fallback.clone(), |(_, _, name)| name.clone());
    let count_at = |hour: i32| changes.range(..=hour).map(|(_, change)| change).sum::<i64>();
    let mut cuts: BTreeSet<i32> = names.iter().map(|(start, _, _)| *start).chain(changes.keys().copied()).filter(|&hour| hour > first && hour <= last).collect();
    cuts.insert(first);
    let cuts: Vec<i32> = cuts.into_iter().collect();
    let mut out: Vec<(i32, i32, TextValue, i64)> = Vec::with_capacity(cuts.len());
    for (at, &start) in cuts.iter().enumerate() {
        let end = cuts.get(at + 1).map_or(last, |next| next - 1);
        let (name, count) = (name_at(start), count_at(start));
        match out.last_mut() {
            Some((_, held, held_name, held_count)) if *held_name == name && *held_count == count => *held = end,
            _ => out.push((start, end, name, count)),
        }
    }
    out
}

struct FactionEntry {
    id: u64,
    name: TextValue,
    active: usize,
    changes: BTreeMap<i32, i64>,
    first: i32,
    last: i32,
    ongoing: bool,
    held_before: bool,
    unseen: bool,
    leader: Option<(TextValue, Option<widget_data::Art>)>,
    members: Vec<MemberLane>,
}

fn leader_of(members: &[MemberLane]) -> Option<(TextValue, Option<widget_data::Art>)> {
    let leads = |lane: &&MemberLane| lane.runs.iter().filter(|run| run.id == 1).map(|run| run.end.map_or(i32::MAX, |end| end.max(run.start))).max();
    members.iter().filter_map(|lane| Some((leads(&lane)?, lane))).max_by_key(|(last, _)| *last).map(|(_, lane)| (lane.name.clone(), lane.art.clone()))
}

fn member_spans(members: &[MemberLane], through: i32) -> BTreeMap<String, (TextValue, i32, Option<i32>)> {
    let named = |lane: &MemberLane| lane.name.text().map(|text| text.as_str().to_owned());
    let shared = |lane: &MemberLane| {
        members.iter().any(|other| other.key != lane.key && (other.slot == lane.slot || (named(other).is_some() && named(other) == named(lane))))
    };
    members
        .iter()
        .filter(|lane| shared(lane))
        .map(|lane| {
            let (span, last) = if lane.ongoing {
                (format!("Since {}", widget_data::date::format_day(lane.first)), None)
            } else {
                let last = lane.runs.iter().map(|run| run.end.unwrap_or(through).max(run.start)).max().unwrap_or(lane.first);
                (widget_data::date::format_date_range(lane.first, last), Some(last))
            };
            (lane.key.clone(), (TextValue::Known(Text::new(span).expect("a date span")), lane.first, last))
        })
        .collect()
}

fn told_apart(factions: &[FactionEntry]) -> BTreeMap<u64, (TextValue, Option<i32>)> {
    let named = |entry: &FactionEntry| entry.name.text().map(|text| text.as_str().to_owned());
    let mut by_name: BTreeMap<String, Vec<&FactionEntry>> = BTreeMap::new();
    for entry in factions {
        if let Some(name) = named(entry) {
            by_name.entry(name).or_default().push(entry);
        }
    }
    let mut out = BTreeMap::new();
    for same in by_name.into_values().filter(|same| same.len() > 1) {
        let leader = |entry: &FactionEntry| entry.leader.as_ref().and_then(|(name, _)| name.text()).map(|text| text.as_str().to_owned());
        let leaders: BTreeSet<Option<String>> = same.iter().map(|entry| leader(entry)).collect();
        let distinct = leaders.len() == same.len();
        for entry in same {
            let (said, day) = match leader(entry).filter(|_| distinct) {
                Some(leader) => (format!("Led by {leader}"), None),
                None => (format!("Founded {}", widget_data::date::format_day(entry.first)), Some(entry.first)),
            };
            out.insert(entry.id, (TextValue::Known(Text::new(said).expect("a short line")), day));
        }
    }
    out
}

fn split_by_holder(countries: &Labels, run: &Run, through: i32) -> Vec<(String, Option<usize>, TextValue, Option<Paint>, Option<widget_data::Art>, Run)> {
    let end = run.end.unwrap_or(through).max(run.start);
    let Some(tenancy) = countries.tenancy() else {
        let (name, paint, art) = countries.who_at(run.key, run.start);
        return vec![(format!("s:{}", run.key), None, name, data_paint(paint), art, *run)];
    };
    let pieces = tenancy.timeline(run.key, run.start, end);
    let last_idx = pieces.len().saturating_sub(1);
    pieces
        .into_iter()
        .enumerate()
        .map(|(i, (a, z, holding))| {
            let (mkey, idx, name, paint, art) = match holding {
                Holding::One(country) => {
                    let (name, paint, art) = countries.country_who(country);
                    (format!("c:{}", tenancy.id(country)), Some(country), name, data_paint(paint), art)
                }
                Holding::Nobody | Holding::Many => {
                    let (name, paint, art) = countries.who_at(run.key, a);
                    (format!("s:{}", run.key), None, name, data_paint(paint), art)
                }
            };
            let seg = Run {
                key: run.key,
                lane: run.lane,
                id: run.id,
                start: a,
                end: if i == last_idx { run.end } else { Some(z) },
                held_before: i == 0 && run.held_before,
                unseen: i == last_idx && run.unseen,
            };
            (mkey, idx, name, paint, art, seg)
        })
        .collect()
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    if !matches!(slice.window.base, Base::History { .. }) {
        return Err(views::not_recorded(NOT_HISTORY));
    }
    let countries = Labels::of(beside);
    let selected = options.countries(COUNTRIES.name);
    let filter_countries: Option<BTreeSet<usize>> = if selected.is_empty() {
        None
    } else {
        match beside.of(HOLDERS.dataset) {
            None => return Err(views::not_recorded(NO_HOLDERS)),
            Some(Side::Without(why)) => return Err(views::not_recorded(why)),
            Some(Side::Read(state)) if state.missing.is_some() => return Err(views::not_recorded(state.missing.as_deref().unwrap_or(UNREASONED).to_owned())),
            Some(Side::Read(_)) => {}
        }
        let tenancy = countries.tenancy().ok_or(NO_HOLDERS).map_err(views::not_recorded)?;
        Some(selected.iter().flat_map(|tag| tenancy.countries(tag).iter().copied()).collect())
    };

    let include_ended = options.toggle(ENDED.name);
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);

    let mut replay = HistoryReplay::default();
    let mut gaps: Vec<Gap> = Vec::new();
    slice.window.gains(None, hour, |g| replay_gains(&mut replay, g, hour, &mut gaps));
    let runs = replay.shown(first).runs;

    let mut by_faction: BTreeMap<u64, Vec<Run>> = BTreeMap::new();
    for run in runs {
        by_faction.entry(run.lane).or_default().push(run);
    }

    let (fac_names, fac_runs, fac_missing) = faction_labels(beside);
    let mut matched_total = 0usize;
    let mut factions: Vec<FactionEntry> = Vec::new();
    for (faction_id, mut group_runs) in by_faction {
        group_runs.sort_by_key(|r| (r.start, r.key, r.id));
        let mut by_member: BTreeMap<String, (Option<usize>, MemberLane)> = BTreeMap::new();
        for run in &group_runs {
            for (mkey, country_idx, name, paint, art, seg) in split_by_holder(&countries, run, hour) {
                let entry = by_member.entry(mkey.clone()).or_insert_with(|| {
                    (
                        country_idx,
                        MemberLane { key: mkey, slot: seg.key, first: seg.start, ongoing: false, name, paint, art, runs: Vec::new() },
                    )
                });
                entry.1.first = entry.1.first.min(seg.start);
                if seg.end.is_none() {
                    entry.1.ongoing = true;
                }
                entry.1.runs.push(seg);
            }
        }

        if let Some(allowed) = &filter_countries
            && !by_member.values().any(|(c, _)| c.is_some_and(|idx| allowed.contains(&idx)))
        {
            continue;
        }

        let ongoing = group_runs.iter().any(|r| r.end.is_none());
        matched_total += 1;
        if !include_ended && !ongoing {
            continue;
        }

        let fac_first = group_runs.iter().map(|r| r.start).min().unwrap_or(first);
        let fac_last = group_runs.iter().map(|r| r.end.unwrap_or(hour).max(r.start)).max().unwrap_or(fac_first);
        let held_before = group_runs.iter().filter(|r| r.start == fac_first).all(|r| r.held_before);
        let unseen = !ongoing && group_runs.iter().filter(|r| r.end.unwrap_or(hour).max(r.start) == fac_last).all(|r| r.unseen);

        let active = by_member.values().filter(|(_, lane)| lane.ongoing).count();
        let changes = member_changes(by_member.values().map(|(_, lane)| lane), hour);
        let mut members: Vec<MemberLane> = by_member
            .into_values()
            .map(|(_, lane)| lane)
            .filter(|lane| include_ended || lane.ongoing)
            .collect();
        if options.choice(MEMBERS.name) == "name" {
            members.sort_by(|a, b| a.name.compare(&b.name, Direction::Ascending).then_with(|| a.key.cmp(&b.key)));
        } else {
            let leads = |lane: &MemberLane| !lane.runs.iter().any(|r| r.id == 1 && r.end.is_none());
            members.sort_by(|a, b| {
                a.first.cmp(&b.first).then_with(|| leads(a).cmp(&leads(b))).then_with(|| a.name.compare(&b.name, Direction::Ascending)).then_with(|| a.key.cmp(&b.key))
            });
        }

        let name = match fac_names.who(faction_id).0 {
            TextValue::NotRecorded(_) if fac_missing.is_none() => TextValue::NotRecorded(reason(UNNAMED_FACTION)),
            other => other,
        };
        let leader = leader_of(&members);
        factions.push(FactionEntry { id: faction_id, name, active, changes, first: fac_first, last: fac_last, ongoing, held_before, unseen, leader, members });
    }

    match options.choice(ORDER.name) {
        "name" => factions.sort_by(|a, b| a.name.compare(&b.name, Direction::Ascending).then_with(|| a.id.cmp(&b.id))),
        "members" => factions.sort_by(|a, b| b.active.cmp(&a.active).then_with(|| (a.first, a.id).cmp(&(b.first, b.id)))),
        _ => factions.sort_by_key(|f| (f.first, f.id)),
    }
    let mut b = TimelineBuilder::new(hour, first);
    if let Some(hours) = views::chart::trailing(options) {
        b.trailing(hours);
    }
    if factions.is_empty() {
        let empty = if filter_countries.is_some() && matched_total == 0 {
            "None of the chosen countries has been in a faction yet."
        } else if matched_total > 0 {
            "No active factions."
        } else {
            "No factions yet."
        };
        b.empty(Text::new(empty).expect("a fixed sentence"));
    }
    for g in gaps.into_iter().filter(|g| g.last.is_none_or(|l| l >= first)) {
        b.gap(g.first.max(first), g.last, g.kind, g.reason);
    }
    let apart = told_apart(&factions);

    for entry in factions {
        let fac_key = format!("fac:{}", entry.id);
        let fac_subject = crate::factions::key(entry.id);
        let fac_paint = widget_data::series::faction_paint(entry.id);
        let fac_name = entry.name;
        let active_count = entry.active;
        let former = entry.members.iter().filter(|member| !member.ongoing).count();
        let status = match (entry.ongoing, former) {
            (false, _) => "Dissolved".to_owned(),
            (true, 0) => widget_data::format::counted(active_count, "Member", "Members"),
            (true, _) => format!("{active_count} Current \u{b7} {former} Former"),
        };
        let (sub, founded) = match apart.get(&entry.id).and_then(|(said, day)| Some((said.text()?, *day))) {
            Some((apart, day)) => (format!("{} \u{00b7} {status}", apart.as_str()), day),
            None => (status, None),
        };
        let mut group = b.group(&fac_key, fac_name.clone()).sub(TextValue::Known(Text::new(sub).expect("a short line"))).opens(entry.ongoing).detail(DETAIL, &fac_subject);
        if let Some(day) = founded {
            group = group.sub_days(day, None);
        }
        if let Some(art) = entry.leader.as_ref().and_then(|(_, art)| art.clone()) {
            group.flag(art);
        }

        let span_last = if entry.ongoing { hour.max(entry.first) } else { entry.last.max(entry.first) };
        let history = fac_runs
            .get(&entry.id)
            .map(|runs| clipped_name_runs(runs, entry.first, span_last))
            .unwrap_or_default();
        let shown = pieces(&history, &fac_name, &entry.changes, entry.first, span_last);
        let last_idx = shown.len().saturating_sub(1);
        let single = shown.len() == 1;
        for (idx, (seg_start, seg_end, seg_name, count)) in shown.into_iter().enumerate() {
            let is_first = idx == 0;
            let is_last = idx == last_idx;
            let run_end = if is_last && entry.ongoing { None } else { Some(seg_end.max(seg_start)) };
            let rid = format!("span@{seg_start}");
            let mut fac_run = if single && run_end == Some(seg_start) {
                b.event(&fac_key, &rid, seg_start)
            } else {
                b.run(&fac_key, &rid, seg_start, run_end)
            };
            fac_run = fac_run
                .label(seg_name)
                .paint(fac_paint)
                .since(if is_first && entry.held_before { Since::HeldBefore } else { Since::Seen })
                .until(if is_last && entry.unseen { Until::Unseen } else { Until::Seen });
            if count > 0 {
                fac_run = fac_run.fact(MEMBERS_FACT, TextValue::Known(Text::new(count.to_string()).expect("a count")));
            }
            let _ = fac_run;
        }

        let spans = member_spans(&entry.members, hour);
        for member in entry.members {
            let lane_key = format!("{fac_key}:{}", member.key);
            let mut lane = b.lane(&lane_key, member.name).within(&fac_key).blank(TextValue::Known(Text::new(NOT_MEMBER).expect("a fixed state"))).detail(DETAIL, &fac_subject);
            if let Some((span, first, last)) = spans.get(&member.key) {
                lane = lane.sub(span.clone()).sub_days(*first, *last);
            }
            if let Some(paint) = member.paint {
                lane = lane.swatch(paint);
            }
            if let Some(art) = member.art {
                lane.flag(art);
            }
            for run in member.runs {
                let run_end = run.end.map(|e| e.max(run.start));
                let rid = format!("{}@{}", run.start, run.id);
                let mut r = if run_end == Some(run.start) {
                    b.event(&lane_key, &rid, run.start)
                } else {
                    b.run(&lane_key, &rid, run.start, run_end)
                };
                let (role_label, tone) = if run.id == 1 { ("Leader", Tone::Full) } else { ("Member", Tone::Light) };
                r = r
                    .label(TextValue::Known(Text::new(role_label).expect("fixed role")))
                    .tone(tone)
                    .paint(fac_paint)
                    .since(if run.held_before { Since::HeldBefore } else { Since::Seen })
                    .until(if run.unseen { Until::Unseen } else { Until::Seen });
                let _ = r;
            }
        }
    }

    b.build().map_err(views::not_built)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let first = slice.window.first;
    let target = hour.min(slice.through).max(first);
    let base = model.hour;
    let has_open_gap = model.spec.0.gaps.last().is_some_and(|g| g.last.is_none());
    let holder_moved = Labels::of(beside).tenancy().is_some_and(|t| t.changes_in(base, target));
    let renamed = matches!(beside.of(&FACTION_NAMES), Some(Side::Read(names)) if name_runs(names).values().any(|runs| runs.iter().any(|(since, _)| *since > base && *since <= target)));
    let quiet = target >= base
        && !has_open_gap
        && !holder_moved
        && !renamed
        && gains.iter().filter(|(h, _)| *h > base && *h <= target).all(|(_, gain)| match gain {
            Gain::History { records, .. } => records.is_empty(),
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
    kind: "factions",
    view: "default",
    title: "Factions",
    group: "Diplomacy",
    label: "Timeline",
    family: Family::Timeline,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Timeline(Stepping { project, step, trailing: views::chart::trailing }),
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::fold::Facts;
    use dataset::stream::Decoder;
    use dataset::stream_out::HistoryOut;
    use dataset::stream_replay::HistoryReplay;
    use dataset::testing::{Campaign, holder, recording, snapshot};
    use dataset::Registration;
    use replay_data::rows::{CountryLinkRow, FactionMemberRow, FactionRow, TableId, TagNameRow};
    use timeline::Span;
    use views::{Beside, Gain, OptionValue, Side, Slice, Window};
    use widget_data::model::RowKey;
    use widget_data::TextValue;
    use widget_models::timeline::{Kind, L, R, kind_of, run_key};

    use super::*;
    use crate::faction_history::DATASET;

    const COBALT: u64 = 9_000_000_001;
    const AMBER: u64 = 55;
    const HOURS: u32 = 80;

    fn tag(n: u32) -> String {
        format!("V{n:02}")
    }

    fn tag_of(slot: u32, h: u32) -> u32 {
        if slot == 1 && h >= 55 { 5 } else { slot }
    }

    fn id(base: u32, slot: u32, h: u32) -> u32 {
        base + if slot == 1 && h >= 55 { 100 } else { slot }
    }

    fn campaign(base: u32) -> Campaign {
        campaign_named(base, b"Amber Ring")
    }

    fn campaign_named(base: u32, amber: &'static [u8]) -> Campaign {
        let recording = recording(1, |s, h| {
            let holders: Vec<_> = (0..5).map(|slot| holder(&tag(tag_of(slot, h)), tag_of(slot, h), slot, id(base, slot, h))).collect();
            snapshot(s, TableId::TagHolders, &holders);
            let tags: Vec<TagNameRow> = (0..=5).map(|n| TagNameRow { number: n, tag: tag(n).into_bytes() }).collect();
            snapshot(s, TableId::TagNames, &tags);
            let links: Vec<CountryLinkRow> = (0..5).map(|slot| CountryLinkRow { id: id(base, slot, h), canonical_slot: slot }).collect();
            snapshot(s, TableId::CountryLinks, &links);
            let cobalt_name = if h >= 38 { b"Cobalt Union".as_slice() } else { b"Cobalt Accord".as_slice() };
            let mut faction_rows = vec![FactionRow { id: COBALT, name: cobalt_name.to_vec(), ..Default::default() }];
            if h < 45 {
                faction_rows.push(FactionRow { id: AMBER, name: amber.to_vec(), ..Default::default() });
            }
            snapshot(s, TableId::Factions, &faction_rows);
            if !(60..63).contains(&h) {
                let mut members = vec![FactionMemberRow { country: id(base, 0, h), faction: COBALT, ordinal: 0 }];
                if h >= 10 && h < 50 {
                    members.push(FactionMemberRow { country: id(base, 1, h), faction: COBALT, ordinal: 1 });
                }
                if h >= 55 {
                    members.push(FactionMemberRow { country: id(base, 1, h), faction: COBALT, ordinal: 1 });
                }
                if h < 45 {
                    members.push(FactionMemberRow { country: id(base, 2, h), faction: AMBER, ordinal: 0 });
                }
                snapshot(s, TableId::FactionMembers, &members);
            }
        });
        let last = i32::try_from(HOURS).unwrap() - 1;
        let stretches = vec![(0, 0, 29), (0, 35, last)];
        let facts = Facts { tenures: Arc::new(dataset::tenures::Tenures::read(&recording, &stretches)), ..Facts::default() };
        Campaign { facts, recording, stretches, span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
    }

    fn history_gains() -> Vec<(i32, Gain)> {
        let mut out = HistoryOut::new();
        let mut decoder = Decoder::default();
        (0..=70)
            .map(|h| {
                out.begin(h);
                if (30..35).contains(&h) {
                    out.dark(Dark::Gap(Arc::from("Recording paused")));
                } else {
                    let was_dark = out.lit();
                    out.present(0, COBALT, 1, !was_dark && h == 0);
                    if (10..50).contains(&h) {
                        out.present(1, COBALT, 0, !was_dark && h == 10);
                    } else if h >= 55 {
                        out.present(1, COBALT, 0, !was_dark && h == 55);
                    } else {
                        out.absent(1);
                    }
                    if h < 45 {
                        out.present(2, AMBER, 1, !was_dark && h == 0);
                    } else {
                        out.absent(2);
                    }
                }
                let mut bytes = Vec::new();
                if h == 0 {
                    out.take(&mut Vec::new());
                    out.seed(&mut bytes);
                } else {
                    out.take(&mut bytes);
                }
                (h, Gain::History { hour: h, records: decoder.hour(h, &bytes).unwrap() })
            })
            .collect()
    }

    #[test]
    fn faction_history_records_membership_leader_spans_gaps_and_is_pinned() {
        let registration = Registration::Stream(&DATASET);
        let instance = FACTION_HISTORY.instance(FACTION_HISTORY.defaults());
        let ordinary = campaign(3000);
        assert_eq!(
            dataset_fixtures::folded(&campaign(7000), registration, &instance),
            dataset_fixtures::folded(&ordinary, registration, &instance),
            "members are keyed by canonical slot so other ids store identical bytes"
        );
    }

    #[test]
    fn factions_with_the_same_name_are_told_apart_by_their_leader_and_each_carries_its_leaders_flag() {
        let mut camp = campaign_named(3000, b"Cobalt Union");
        let mut identities = dataset::Identities::default();
        identities.known(0, i32::try_from(HOURS).unwrap());
        for (n, name) in [(0u32, "Vardan Crown"), (1, "Velis March"), (2, "Varo League"), (5, "Vost Freehold")] {
            let tag = tag(n);
            identities.push(&tag, 0, dataset::Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(u8::try_from(n).unwrap()), art: Some(dataset::art::flag([tag.as_str()], tag.as_str())) });
        }
        camp.facts.identities = Arc::new(identities);
        let names_inst = FACTION_NAMES.instance(FACTION_NAMES.defaults());
        let holders = dataset_fixtures::states(&camp, Registration::Chain(&dataset::holders::DATASET), &dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults()));
        let fac_names = dataset_fixtures::states(&camp, Registration::Chain(&crate::factions::NAMES_DATASET), &names_inst);
        let window = Window::new(Base::History { from: 0 }, 0, 70, history_gains());
        let sides = [Side::Read(Arc::new(holders[&40].clone())), Side::Read(Arc::new(fac_names[&40].clone()))];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let model = project(&DEFAULT.options(Vec::new()).unwrap(), &Slice { window, through: 40 }, &beside, 40).unwrap();
        let lane = |id: u64| model.lanes.position(&RowKey::from(format!("fac:{id}").as_str())).unwrap();
        let text = |id: u64, at: L| model.lanes.cell(lane(id), at.at()).text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
        assert_eq!((text(COBALT, L::Name), text(AMBER, L::Name)), (Some("Cobalt Union".to_owned()), Some("Cobalt Union".to_owned())), "both factions carry the same recorded name");
        assert_eq!(text(COBALT, L::Sub).as_deref(), Some("Led by Vardan Crown \u{00b7} 2 Members"), "a faction sharing its name says who leads it");
        assert_eq!(text(AMBER, L::Sub).as_deref(), Some("Led by Varo League \u{00b7} 1 Member"));
        for id in [COBALT, AMBER] {
            assert!(model.lanes.cell(lane(id), L::Flag.at()).art().is_some(), "faction {id} shows its leader's flag");
        }
        let at70 = project(&DEFAULT.options(Vec::new()).unwrap(), &Slice { window: Window::new(Base::History { from: 0 }, 0, 70, history_gains()), through: 70 }, &Beside::new(DEFAULT.beside(), &[Side::Read(Arc::new(holders[&70].clone())), Side::Read(Arc::new(fac_names[&70].clone()))]), 70).unwrap();
        let sub = |member: &str| {
            let at = at70.lanes.position(&RowKey::from(format!("fac:{COBALT}:{member}").as_str())).unwrap();
            at70.lanes.cell(at, L::Sub.at()).text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
        };
        let (velis, vost) = (sub("c:V01"), sub("c:V05"));
        assert!(velis.is_some() && vost.is_some() && velis != vost, "two members who held the same seat each say when they were members: {velis:?} {vost:?}");
        assert_eq!(sub("c:V00"), None, "a member no other lane can be mistaken for keeps a single line");
    }

    #[test]
    fn factions_timeline_nests_members_respects_holder_changes_filters_and_steps() {
        assert_eq!(DEFAULT.hosted(), Ok(()));
        assert_eq!((DEFAULT.kind, DEFAULT.view, DEFAULT.title, DEFAULT.group, DEFAULT.label), ("factions", "default", "Factions", "Diplomacy", "Timeline"));

        let camp = campaign(3000);
        let names_reg = Registration::Chain(&crate::factions::NAMES_DATASET);
        let names_inst = FACTION_NAMES.instance(FACTION_NAMES.defaults());
        dataset_fixtures::shapes::property(&camp, names_reg, &names_inst, 16).unwrap();
        let holders = dataset_fixtures::states(&camp, Registration::Chain(&dataset::holders::DATASET), &dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults()));
        let fac_names = dataset_fixtures::states(&camp, names_reg, &names_inst);

        let gains = history_gains();
        let mut replay = HistoryReplay::default();
        for (h, g) in &gains {
            if let Gain::History { records, .. } = g {
                replay.hour(*h, records);
            }
        }
        assert!(!replay.shown(0).runs.is_empty());

        let window = Window::new(Base::History { from: 0 }, 0, 70, gains.clone());
        let sides = [Side::Read(Arc::new(holders[&70].clone())), Side::Read(Arc::new(fac_names[&70].clone()))];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let opts = DEFAULT.options(Vec::new()).unwrap();
        let model = project(&opts, &Slice { window: Arc::clone(&window), through: 70 }, &beside, 70).unwrap();

        let cobalt_key = format!("fac:{COBALT}");
        let amber_key = format!("fac:{AMBER}");
        let cobalt_pos = model.lanes.position(&RowKey::from(cobalt_key.as_str())).unwrap();
        let amber_pos = model.lanes.position(&RowKey::from(amber_key.as_str())).unwrap();
        assert!(amber_pos < cobalt_pos, "by date founded, then id, the older id comes first");
        let by_members = DEFAULT.options(vec![("order".into(), OptionValue::Choice("members".into()))]).unwrap();
        let ranked = project(&by_members, &Slice { window: Arc::clone(&window), through: 70 }, &beside, 70).unwrap();
        let at = |m: &TimelineModel, key: &str| m.lanes.position(&RowKey::from(key)).unwrap();
        assert!(at(&ranked, &cobalt_key) < at(&ranked, &amber_key), "two members now rank above a dissolved faction's none");
        let joined: Vec<usize> = ["c:V00", "c:V01", "c:V05"].iter().map(|m| at(&model, &format!("{cobalt_key}:{m}"))).collect();
        assert!(joined.is_sorted(), "members in the order they joined");
        assert_eq!(kind_of(&model.lanes.rows()[cobalt_pos]), Some(Kind::Group));
        assert_eq!(kind_of(&model.lanes.rows()[amber_pos]), Some(Kind::Group));
        let cobalt_subject = crate::factions::key(COBALT);
        assert_eq!(widget_models::timeline::detail_of(&model.lanes.rows()[cobalt_pos]), Some((DETAIL, cobalt_subject.as_str())), "a faction's lane opens its faction window");
        let member = model.lanes.position(&RowKey::from(format!("{cobalt_key}:c:V01").as_str())).unwrap();
        assert_eq!(widget_models::timeline::detail_of(&model.lanes.rows()[member]), Some((DETAIL, cobalt_subject.as_str())), "and so does each member's lane");
        assert_eq!(model.lanes.cell(cobalt_pos, L::Name.at()).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Cobalt Union"));
        assert_eq!(
            model.lanes.cell(amber_pos, L::Name.at()).text().and_then(TextValue::text).map(|t| t.as_str()),
            Some("Amber Ring"),
            "a dissolved faction keeps its recorded name after its last member leaves"
        );
        let first_name_run = model.runs.row(&run_key(&cobalt_key, "span@0")).expect("first historical faction name run");
        let second_name_run = model.runs.row(&run_key(&cobalt_key, "span@38")).expect("renamed historical faction name run");
        assert_eq!(first_name_run.cells[R::Label.at()].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Cobalt Accord"));
        assert_eq!(second_name_run.cells[R::Label.at()].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Cobalt Union"));
        assert_eq!(model.runs.columns().get(widget_models::timeline::RUNS.len()).map(|c| &*c.label), Some(MEMBERS_FACT), "the members at the hour are a hover fact of the faction's run");
        let spans: Vec<(String, Option<String>)> = model
            .runs
            .rows()
            .filter(|r| r.key.as_str().starts_with(run_key(&cobalt_key, "span@").as_str()))
            .map(|r| (r.key.as_str().rsplit('@').next().unwrap_or_default().to_owned(), r.cells[widget_models::timeline::RUNS.len()].text().and_then(TextValue::text).map(|t| t.as_str().to_owned())))
            .collect();
        let counted = |start: &str, members: Option<&str>| (start.to_owned(), members.map(str::to_owned));
        assert_eq!(
            spans,
            [counted("0", Some("1")), counted("10", Some("2")), counted("30", None), counted("35", Some("2")), counted("38", Some("2")), counted("50", Some("1")), counted("55", Some("2"))],
            "the faction's run splits where its member count or its name changes, each piece with the members it held; a recording gap holds no count"
        );

        assert!(model.lanes.position(&RowKey::from(format!("{cobalt_key}:c:V01").as_str())).is_some(), "slot 1 before hour 55 belongs to V01");
        assert!(model.lanes.position(&RowKey::from(format!("{cobalt_key}:c:V05").as_str())).is_some(), "slot 1 after hour 55 belongs to V05, not merged into V01");
        let leader_run = model.runs.row(&run_key(&format!("{cobalt_key}:c:V00"), "0@1")).unwrap();
        assert_eq!(leader_run.cells[R::Label.at()].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Leader"));
        let tone = |lane: &str, id: &str| model.runs.row(&run_key(&format!("{cobalt_key}:{lane}"), id)).and_then(|r| widget_models::timeline::pick(widget_models::timeline::TONES, &r.cells[R::Tone.at()]));
        assert_eq!((tone("c:V00", "0@1"), tone("c:V05", "55@0")), (Some(Tone::Full), Some(Tone::Light)), "the leader is drawn solid and a member lighter, even while both hold");
        assert_eq!(leader_run.cells[R::Paint.at()].paint(), Some(widget_data::series::faction_paint(COBALT)), "a faction draws in its one colour, the one the race and air superiority give it");
        assert_eq!(model.lanes.cell(cobalt_pos, L::Sub.at()).text().and_then(TextValue::text).map(|t| t.as_str()), Some("2 Current \u{b7} 1 Former"), "a faction's second line counts its current members apart from the former ones it lists");
        assert!(model.lanes.cell(cobalt_pos, L::Swatch.at()).paint().is_none(), "a faction's row is its name, with no swatch");
        let member = model.lanes.position(&RowKey::from(format!("{cobalt_key}:c:V01").as_str())).unwrap();
        assert_eq!(model.lanes.cell(member, L::Blank.at()).text().and_then(TextValue::text).map(|t| t.as_str()), Some(NOT_MEMBER), "a member lane's hours outside its membership answer Not a member");

        let active_only = DEFAULT.options(vec![("ended".into(), OptionValue::Toggle(false))]).unwrap();
        let active = project(&active_only, &Slice { window: Arc::clone(&window), through: 70 }, &beside, 70).unwrap();
        assert!(active.lanes.position(&RowKey::from(amber_key.as_str())).is_none(), "dissolved faction hidden when ended=false");
        assert!(active.lanes.position(&RowKey::from(format!("{cobalt_key}:c:V01").as_str())).is_none(), "former member hidden when ended=false");
        assert!(active.lanes.position(&RowKey::from(format!("{cobalt_key}:c:V05").as_str())).is_some());

        let by_v02 = DEFAULT.options(vec![("countries".into(), OptionValue::Countries(vec![Arc::from("V02")]))]).unwrap();
        let filtered = project(&by_v02, &Slice { window: Arc::clone(&window), through: 70 }, &beside, 70).unwrap();
        assert!(filtered.lanes.position(&RowKey::from(amber_key.as_str())).is_some());
        assert!(filtered.lanes.position(&RowKey::from(cobalt_key.as_str())).is_none());

        let mut stepped = project(&opts, &Slice { window: Arc::clone(&window), through: 65 }, &beside, 65).unwrap();
        step(&opts, &Slice { window: Arc::clone(&window), through: 70 }, &beside, &mut stepped, &gains, 70).unwrap();
        assert_eq!(*stepped, *model, "stepping across quiet hours matches projection");
    }
}
