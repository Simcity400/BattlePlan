use std::collections::{BTreeMap, BTreeSet};

use dataset::rows::{holders, reason};
use dataset::stream::{Dark, Record};
use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use views::common::COUNTRY;
use views::series::{HOLDERS, Labels};
use views::{Base, Beside, Choose, Family, Gain, OptionSpec, Options, Program, Read, Side, Slice, Stepping, View};
use widget_data::date::format_day;
use widget_data::model::{Cell, Darkness, Paint, Valid};
use widget_data::value::Reason;
use widget_data::{Art, Text, TextValue, Value};
use widget_models::timeline::{Gap, Since, TimelineBuilder, TimelineDelta, TimelineModel, Until};

use crate::pieces::pieces;
use crate::projects::{
    COL_ART, COL_COMPLETED_AT, COL_LOCAL, COL_NAME, COL_OWNER, COL_PROGRESS, COL_SPECIALIZATION, COL_STATE, PROJECT_HISTORY, PROJECT_NAMES, PROJECTS,
    Reading, STATE_COMPLETED, STATE_PAUSED, STATE_RUNNING, is_reading, project_lane_local, project_lane_slot,
};

pub const CHOOSE: &str = "Choose a country to see its special projects.";
const NO_HOLDERS: &str = "This timeline reads no holder history (world.holders), so the chosen country cannot be followed through its slots.";
const NOT_HISTORY: &str = "This timeline reads a history window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const READS: &[Read] = &[
    Read { dataset: &PROJECT_HISTORY, params: &[] },
    HOLDERS,
    Read { dataset: &PROJECTS, params: &[] },
    Read { dataset: &PROJECT_NAMES, params: &[] },
];

fn safe_reason(text: &str) -> Reason {
    reason(if text.trim().is_empty() { UNREASONED } else { text })
}

fn known(words: &str) -> TextValue {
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

fn replay_gains(replay: &mut HistoryReplay, gains: &[(i32, Gain)], after: Option<i32>, through: i32, gaps: &mut Vec<Gap>) {
    for (hour, gain) in gains {
        if after.is_some_and(|after| *hour <= after) || *hour > through {
            continue;
        }
        if let Gain::History { hour, records } = gain {
            for event in replay.hour(*hour, records) {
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

fn resolve_viewer(options: &Options, beside: &Beside<'_>) -> Result<(String, Labels, usize), views::Blocked> {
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

fn with_figure(name: TextValue, figure: Option<&str>) -> TextValue {
    let Some(fig) = figure.filter(|f| !f.trim().is_empty()) else {
        return name;
    };
    match name {
        TextValue::Known(text) => match Text::new(format!("{} ({fig})", text.as_str())) {
            Ok(joined) => TextValue::Known(joined),
            Err(_) => TextValue::Known(text),
        },
        TextValue::Partial { text, reason, bound } => match Text::new(format!("{} ({fig})", text.as_str())) {
            Ok(joined) => TextValue::Partial { text: joined, reason, bound },
            Err(_) => TextValue::Partial { text, reason, bound },
        },
        other => other,
    }
}

fn whole(cell: &Cell) -> Option<i64> {
    cell.value().and_then(Value::measured).and_then(|f| i64::try_from(f.trunc()).ok())
}

struct LiveProject {
    name: TextValue,
    art: Option<Art>,
    specialization: Option<String>,
    state: String,
    progress: Option<i64>,
    completed_at: Option<i32>,
}

impl LiveProject {
    fn subtitle(&self) -> Option<TextValue> {
        let status = match self.state.as_str() {
            STATE_RUNNING => self.progress.map(|p| format!("In progress \u{00b7} {}", widget_data::format::percent_text(p))).or_else(|| Some("In progress".to_owned())),
            STATE_PAUSED => self.progress.map(|p| format!("Paused \u{00b7} {}", widget_data::format::percent_text(p))).or_else(|| Some("Paused".to_owned())),
            STATE_COMPLETED => match self.completed_at {
                Some(h) => Some(format!("Completed \u{00b7} {}", format_day(h))),
                None => Some("Completed".to_owned()),
            },
            _ => None,
        };
        match (self.specialization.as_deref(), status.as_deref()) {
            (Some(spec), Some(st)) => Some(known(&format!("{spec} \u{00b7} {st}"))),
            (Some(spec), None) => Some(known(spec)),
            (None, Some(st)) => Some(known(st)),
            (None, None) => None,
        }
    }
}

fn live_projects_for(beside: &Beside<'_>, tag: &str) -> BTreeMap<u32, LiveProject> {
    let mut map = BTreeMap::new();
    let Some(Side::Read(state)) = beside.of(&PROJECTS) else {
        return map;
    };
    if state.missing.is_some() {
        return map;
    }
    let (Some(owner_c), Some(local_c), Some(state_c), Some(name_c), Some(art_c), Some(prog_c), Some(comp_c)) = (
        state.table.column(COL_OWNER),
        state.table.column(COL_LOCAL),
        state.table.column(COL_STATE),
        state.table.column(COL_NAME),
        state.table.column(COL_ART),
        state.table.column(COL_PROGRESS),
        state.table.column(COL_COMPLETED_AT),
    ) else {
        return map;
    };
    let spec_c = state.table.column(COL_SPECIALIZATION);
    for key in holders(&state.table, tag) {
        let Some(at) = state.table.position(key) else { continue };
        let cells = &state.table.rows()[at].cells;
        if whole(&cells[owner_c]).is_none() {
            continue;
        }
        let Some(local) = whole(&cells[local_c]).and_then(|v| u32::try_from(v).ok()) else {
            continue;
        };
        let Some(st) = cells[state_c].text().and_then(TextValue::text).map(|t| t.as_str().to_owned()) else {
            continue;
        };
        let name = cells[name_c].text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("Project name was not recorded")));
        let art = match &cells[art_c] {
            Cell::Art(a) => Some(a.clone()),
            _ => None,
        };
        let specialization = spec_c.and_then(|c| cells[c].text()).and_then(TextValue::text).map(|t| t.as_str().to_owned());
        let progress = whole(&cells[prog_c]);
        let completed_at = whole(&cells[comp_c]).and_then(|v| i32::try_from(v).ok());
        map.insert(local, LiveProject { name, art, specialization, state: st, progress, completed_at });
    }
    map
}

struct ClippedRun {
    start: i32,
    end: Option<i32>,
    def_id: u64,
    key: u64,
    lane: u64,
    held_before: bool,
    unseen: bool,
}

pub const STATE: &str = "State";
pub const PROGRESS: &str = "Progress";
pub const READ: &str = "Read";
pub const IN_PROGRESS: &str = "In progress";
pub const NOT_IN_PROGRESS: &str = "Not in progress";



fn clip_run_to_stints(run: &Run, stints: &[(u32, i32, i32)], hour: i32) -> Vec<ClippedRun> {
    let holder_slot = project_lane_slot(run.lane);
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
            def_id: (run.id as u32) as u64,
            key: run.key,
            lane: run.lane,
            held_before: run.held_before || a > run.start,
            unseen: run.unseen && z == run_end,
        });
    }
    out
}

pub fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    if !matches!(slice.window.base, Base::History { .. }) {
        return Err(views::not_recorded(NOT_HISTORY));
    }
    let (tag, labels, country) = resolve_viewer(options, beside)?;
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS).map_err(views::not_recorded)?;
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);
    let stints: Vec<(u32, i32, i32)> = tenancy
        .stints(country, first, hour)
        .into_iter()
        .filter_map(|(slot, a, z)| Some((u32::try_from(slot).ok()?, a, z)))
        .collect();

    let mut replay = HistoryReplay::default();
    let mut gaps: Vec<Gap> = Vec::new();
    slice.window.gains(None, hour, |g| replay_gains(&mut replay, g, None, hour, &mut gaps));
    let (readings, runs): (Vec<Run>, Vec<Run>) = replay.shown(first).runs.into_iter().partition(|run| is_reading(run.key));
    let mut read_by_lane: BTreeMap<u64, Vec<(i32, i32, (Reading, Option<i32>))>> = BTreeMap::new();
    for run in readings {
        if let Some(reading) = Reading::unpack(run.id) {
            read_by_lane.entry(run.lane).or_default().push((run.start, run.end.unwrap_or(hour), (reading, (!run.held_before).then_some(run.start))));
        }
    }

    let live = live_projects_for(beside, &tag);
    let fallback_names = Labels::from(beside, &PROJECT_NAMES);

    let mut by_local: BTreeMap<u32, Vec<ClippedRun>> = BTreeMap::new();
    for &local in live.keys() {
        by_local.entry(local).or_default();
    }
    for run in runs {
        let local = project_lane_local(run.lane);
        let clipped = clip_run_to_stints(&run, &stints, hour);
        if !clipped.is_empty() {
            by_local.entry(local).or_default().extend(clipped);
        }
    }

    let mut b = TimelineBuilder::new(hour, first);
    b.plated_art();
    for g in gaps.into_iter().filter(|g| g.last.is_none_or(|l| l >= first)) {
        b.gap(g.first.max(first), g.last, g.kind, g.reason);
    }

    let first_seen = |local: u32, runs: &[ClippedRun]| runs.iter().map(|r| r.start).min().or_else(|| live.get(&local).and_then(|info| info.completed_at)).unwrap_or(i32::MAX);
    let mut ordered: Vec<(usize, u32, Vec<ClippedRun>)> = by_local.into_iter().enumerate().map(|(ordinal, (local, runs))| (ordinal, local, runs)).collect();
    ordered.sort_by_key(|(_, local, runs)| (first_seen(*local, runs), *local));
    for (ordinal, local, mut proj_runs) in ordered {
        proj_runs.sort_by_key(|r| (r.start, r.def_id, r.key));
        let lane_key = format!("project:{local}");
        let paint = Paint::Series((ordinal % 10) as u8);
        let named_day = live.get(&local).filter(|info| info.state == STATE_COMPLETED).and_then(|info| info.completed_at);
        let (lane_name, lane_art, lane_sub, live_pct) = match live.get(&local) {
            Some(info) => (
                info.name.clone(),
                info.art.clone(),
                info.subtitle(),
                matches!(info.state.as_str(), STATE_RUNNING | STATE_PAUSED).then_some(info.progress).flatten().map(widget_data::format::percent_text),
            ),
            None => {
                let def_id = proj_runs.last().map_or(0, |r| r.def_id);
                let (n, _, a) = fallback_names.who(def_id);
                (n, a, Some(known("Not in progress")), None)
            }
        };
        let mut lane = b.lane(&lane_key, lane_name).swatch(paint).blank(known(NOT_IN_PROGRESS));
        if let Some(art) = lane_art {
            lane = lane.icon(art);
        }
        if let Some(sub) = lane_sub {
            lane = lane.sub(sub);
            if let Some(day) = named_day {
                lane = lane.sub_days(day, None);
            }
        }
        let _ = lane;

        if proj_runs.is_empty()
            && let Some(info) = live.get(&local).filter(|info| info.state == STATE_COMPLETED)
            && let Some(done) = info.completed_at.filter(|done| (first..=hour).contains(done))
        {
            let mut entry = b.event(&lane_key, &format!("completed:{local}@{done}"), done).label(info.name.clone());
            if let Some(art) = info.art.clone() {
                entry = entry.icon(art);
            }
            entry.paint(paint);
        }

        for run in proj_runs {
            let (run_name, run_paint, run_art) = match live.get(&local) {
                Some(info) => (info.name.clone(), Some(paint), info.art.clone()),
                None => {
                    let (n, p, a) = fallback_names.who(run.def_id);
                    (n, data_paint(p).or(Some(paint)), a)
                }
            };
            let fig = run.end.is_none().then_some(live_pct.as_deref()).flatten();
            let label = with_figure(run_name, fig);
            for piece in pieces(run.start, run.end, read_by_lane.get(&run.lane).map_or(&[], Vec::as_slice), hour) {
                let id = format!("{}@{}#{}", run.key, piece.start, run.def_id);
                let mut entry = if piece.end.is_some_and(|e| e.max(piece.start) == piece.start) && run.end.is_some_and(|e| e.max(run.start) == run.start) {
                    b.event(&lane_key, &id, piece.start)
                } else {
                    b.run(&lane_key, &id, piece.start, piece.end.map(|e| e.max(piece.start)))
                };
                entry = entry
                    .label(label.clone())
                    .since(if piece.first && run.held_before { Since::HeldBefore } else { Since::Seen })
                    .until(if piece.last && run.unseen { Until::Unseen } else { Until::Seen });
                if let Some((reading, read)) = piece.reading {
                    entry = entry.fact(STATE, known(if reading.paused { STATE_PAUSED } else { IN_PROGRESS })).fact(PROGRESS, known(&widget_data::format::percent_text(reading.progress)));
                    if let Some(read) = read {
                        entry = entry.fact(READ, known(&format_day(read)));
                    }
                }
                if let Some(a) = run_art.clone() {
                    entry = entry.icon(a);
                }
                if let Some(p) = run_paint {
                    entry.paint(p);
                }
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
    let live = live_projects_for(beside, &tag);
    let stints: BTreeSet<u32> = tenancy
        .stints(country, first, target)
        .into_iter()
        .filter_map(|(slot, _, _)| u32::try_from(slot).ok())
        .collect();
    let has_open_gap = model.spec.0.gaps.last().is_some_and(|g| g.last.is_none());
    let quiet = target >= base
        && !has_open_gap
        && live.is_empty()
        && model.lanes.is_empty()
        && !tenancy.changes_in(base, target)
        && gains.iter().filter(|(h, _)| *h > base && *h <= target).all(|(_, gain)| match gain {
            Gain::History { records, .. } => records.iter().all(|record| match record {
                Record::Open { lane, .. } => !stints.contains(&project_lane_slot(*lane)),
                Record::Close { .. } | Record::Dark(_) | Record::Sight { .. } | Record::Seed { .. } => false,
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

pub static HISTORY_VIEW: View = View {
    kind: "special-projects",
    view: "history",
    title: "Special Projects",
    group: "Research",
    label: "History",
    family: Family::Timeline,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Timeline(Stepping { project, step, trailing: |_| None }),
};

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
    use crate::projects::{names_columns, project_stream_key, project_stream_lane, reading_key, table_columns};

    fn holders_state(entries: &[(u32, &str, &str, i32, Option<i32>)]) -> State {
        let mut table = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let known_cell = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
        let num = |v: i64| Cell::Value(Value::known(Fixed::integer(i128::from(v))));
        for &(slot, tag, name, first, last) in entries {
            let last_cell = last.map_or(Cell::Empty, |l| num(i64::from(l)));
            table
                .push(
                    RowKey::new(format!("{tag}#{slot}@{first}")),
                    vec![
                        known_cell(name),
                        Cell::Paint(Paint::Series((slot % 10) as u8)),
                        Cell::Art(dataset::art::flag([tag], tag)),
                        known_cell(tag),
                        num(i64::from(slot)),
                        num(i64::from(first)),
                        last_cell,
                    ],
                )
                .unwrap();
        }
        State::new(table)
    }

    #[test]
    fn special_projects_history_follows_country_across_slot_change_adds_progress_and_steps_equally() {
        assert_eq!(HISTORY_VIEW.hosted(), Ok(()));
        let mut out = HistoryOut::new();
        let mut decoder = Decoder::default();
        let gains: Vec<(i32, Gain)> = (0..=20)
            .map(|hour| {
                out.begin(hour);
                out.lit();
                if (2..=10).contains(&hour) {
                    out.present(project_stream_key(100, 1), project_stream_lane(7, 1), 50, hour == 2);
                } else {
                    out.absent(project_stream_key(100, 1));
                }
                if (4..=9).contains(&hour) {
                    out.present(project_stream_key(200, 2), project_stream_lane(3, 2), 51, hour == 4);
                } else {
                    out.absent(project_stream_key(200, 2));
                }
                if hour >= 16 {
                    out.present(project_stream_key(100, 2), project_stream_lane(3, 2), 51, hour == 16);
                    out.present(reading_key(100, 2).unwrap(), project_stream_lane(3, 2), Reading { progress: 65, paused: true }.pack(), false);
                }
                let prism = reading_key(100, 1).unwrap();
                match hour {
                    2..=5 => out.present(prism, project_stream_lane(7, 1), Reading { progress: 20, paused: false }.pack(), hour == 2),
                    6..=10 => out.present(prism, project_stream_lane(7, 1), Reading { progress: 40, paused: false }.pack(), hour == 6),
                    _ => out.absent(prism),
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
        let h_state = holders_state(&[(7, "KQA", "Qarn Union", 0, Some(14)), (3, "KQB", "Bexmark", 0, Some(14)), (3, "KQA", "Qarn Union", 15, None)]);

        let known_cell = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
        let mut proj_table = Table::new(table_columns());
        proj_table
            .push(
                RowKey::from("KQA#3/p/100/2"),
                vec![
                    Cell::Value(Value::known(Fixed::integer(100))),
                    Cell::Value(Value::known(Fixed::integer(2))),
                    Cell::Value(Value::known(Fixed::integer(51))),
                    known_cell(STATE_RUNNING),
                    known_cell("Qarn Flux Turbine"),
                    Cell::Empty,
                    Cell::Value(Value::known(Fixed::integer(65))),
                    known_cell("Dr. Maren Kolv"),
                    Cell::Empty,
                    Cell::Empty,
                    known_cell("Propulsion Works"),
                ],
            )
            .unwrap();

        proj_table
            .push(
                RowKey::from("KQA#3/p/100/3"),
                vec![
                    Cell::Value(Value::known(Fixed::integer(100))),
                    Cell::Value(Value::known(Fixed::integer(3))),
                    Cell::Value(Value::known(Fixed::integer(52))),
                    known_cell(STATE_COMPLETED),
                    known_cell("Qarn Rotor"),
                    Cell::Empty,
                    Cell::Empty,
                    Cell::Text(TextValue::NotApplicable(dataset::rows::reason("No scientist is assigned"))),
                    Cell::Empty,
                    Cell::Value(Value::known(Fixed::integer(18))),
                    known_cell("Propulsion Works"),
                ],
            )
            .unwrap();

        let mut names_table = Table::new(names_columns());
        names_table
            .push(RowKey::from("#50"), vec![known_cell("Prism Beam"), Cell::Paint(Paint::Series(0)), Cell::Art(Art::new("GFX_prism_beam", "Prism Beam")), known_cell("Optics Lab")])
            .unwrap();
        names_table
            .push(RowKey::from("#51"), vec![known_cell("Flux Turbine"), Cell::Paint(Paint::Series(1)), Cell::Empty, known_cell("Propulsion Works")])
            .unwrap();

        let sides = [
            Side::Read(Arc::new(h_state)),
            Side::Read(Arc::new(State::new(proj_table))),
            Side::Read(Arc::new(State::new(names_table))),
        ];
        let beside = Beside::new(HISTORY_VIEW.beside(), &sides);

        let none = HISTORY_VIEW.options([]).unwrap();
        assert_eq!(project(&none, &Slice { window: Arc::clone(&window), through: 20 }, &beside, 20).unwrap_err(), views::common::choose_country());

        let opts = HISTORY_VIEW.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
        let model = project(&opts, &Slice { window: Arc::clone(&window), through: 20 }, &beside, 20).unwrap();

        let lane_keys: Vec<&str> = model.lanes.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(lane_keys, ["project:1", "project:2", "project:3"]);
        let kqb = format!("{}@", project_stream_key(200, 2));
        assert!(model.runs.rows().all(|row| !row.key.as_str().contains(&kqb)), "KQB's earlier run on slot 3 must never be attributed to KQA");
        assert_eq!(model.runs.len(), 4, "a run is split where its recorded progress changes, and a project completed with no run in the window marks its completion");
        let labels: Vec<String> = (0..model.runs.len())
            .map(|i| model.runs.get(i, R::Label.at()).unwrap().text().and_then(TextValue::text).unwrap().as_str().to_owned())
            .collect();
        assert_eq!(labels, ["Prism Beam", "Prism Beam", "Qarn Flux Turbine (65%)", "Qarn Rotor"]);
        let icons: Vec<&Cell> = (0..model.runs.len()).map(|i| model.runs.get(i, R::Icon.at()).unwrap()).collect();
        let prism_art = Cell::Art(Art::new("GFX_prism_beam", "Prism Beam"));
        assert_eq!(icons, [&prism_art, &prism_art, &Cell::Empty, &Cell::Empty], "each run carries its project's art on its bar; a project with no recorded art carries none");
        let completed = model.runs.rows().position(|row| row.key.as_str().ends_with("completed:3@18")).expect("the completion is drawn");
        assert_eq!((model.runs.get(completed, R::Start.at()).and_then(Cell::int), model.runs.get(completed, R::End.at()).and_then(Cell::int)), (Some(18), Some(18)), "at its recorded completion date");
        let fact = |i: usize, label: &str| {
            model.runs.columns().iter().position(|c| &*c.label == label).and_then(|c| model.runs.get(i, c)).and_then(Cell::text).and_then(TextValue::text).map(|t| t.as_str().to_owned())
        };
        let span = |i: usize| (model.runs.get(i, R::Start.at()).and_then(Cell::int), model.runs.get(i, R::End.at()).and_then(Cell::int));
        assert_eq!((span(0), span(1)), ((Some(2), Some(5)), (Some(6), Some(10))));
        assert_eq!((fact(0, STATE).as_deref(), fact(0, PROGRESS).as_deref(), fact(0, READ)), (Some(IN_PROGRESS), Some("20%"), Some(format_day(2))));
        assert_eq!((fact(1, PROGRESS).as_deref(), fact(1, READ)), (Some("40%"), Some(format_day(6))));
        assert_eq!((span(2), fact(2, STATE).as_deref(), fact(2, PROGRESS).as_deref(), fact(2, READ)), ((Some(16), None), Some(STATE_PAUSED), Some("65%"), None), "a reading with no known start gives no read date");
        let blank = model.lanes.rows()[0].cells[widget_models::timeline::L::Blank.at()].text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
        assert_eq!(blank.as_deref(), Some(NOT_IN_PROGRESS), "where no run lies the project is not in progress");

        let mut stepped = project(&opts, &Slice { window: Arc::clone(&window), through: 12 }, &beside, 12).unwrap();
        step(&opts, &Slice { window: Arc::clone(&window), through: 20 }, &beside, &mut stepped, &gains, 20).unwrap();
        assert_eq!(*stepped, *model);
    }
}
