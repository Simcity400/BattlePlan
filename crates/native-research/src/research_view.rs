use std::collections::{BTreeMap, BTreeSet};

use dataset::rows::{holders, reason};
use dataset::stream::{Dark, Record};
use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use views::common::COUNTRY;
use views::series::{HOLDERS, Labels};
use views::{Base, Beside, Choose, Family, Gain, OptionSpec, Options, Program, Read, Side, Slice, Stepping, View};
use widget_core::format::{FormatOptions, format_value};
use widget_core::model::{Darkness, Paint, Valid};
use widget_core::value::Reason;
use widget_core::{Format, Text, TextValue, Value};
use widget_timeline::{Gap, Since, TimelineBuilder, TimelineDelta, TimelineModel, Until};

use crate::active_research_view::FOLDERS_OPTION;
use crate::history::{HISTORY, TECHNOLOGIES, lane_holder_slot, lane_slot_index, run_tech_id};
use crate::slots::{COL_FOLDER_KEY, COL_PROGRESS, COL_SLOT, COL_STATUS, FOLDERS, SLOTS, STATUS_RESEARCHING};

pub const CHOOSE: &str = "Choose a country to see its research.";
const NO_HOLDERS: &str = "This timeline reads no holder history (world.holders), so the chosen country cannot be followed through its slots.";
const NOT_HISTORY: &str = "This timeline reads a history window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";

const OPTIONS: &[OptionSpec] = &[COUNTRY, FOLDERS_OPTION];
const READS: &[Read] = &[
    Read { dataset: &HISTORY, params: &[] },
    HOLDERS,
    Read { dataset: &TECHNOLOGIES, params: &[] },
    Read { dataset: &SLOTS, params: &[] },
    Read { dataset: &FOLDERS, params: &[] },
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
                        gaps.push(Gap { first: hour, last: None, kind: Darkness::Gap, reason: safe_reason(dark.reason()) });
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

fn resolve_viewer(options: &Options, beside: &Beside<'_>) -> Result<(String, Labels, usize), String> {
    let tag = options.country(COUNTRY.name).ok_or_else(|| CHOOSE.to_owned())?;
    match beside.of(HOLDERS.dataset) {
        None => return Err(NO_HOLDERS.to_owned()),
        Some(Side::Without(why)) => return Err(why.to_string()),
        Some(Side::Read(state)) if state.missing.is_some() => return Err(state.missing.as_deref().unwrap_or(UNREASONED).to_owned()),
        Some(Side::Read(_)) => {}
    }
    let labels = Labels::of(beside);
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS)?;
    let country = match tenancy.countries(tag) {
        [] => return Err(format!("world.holders holds no country for {tag} up to this hour.")),
        [one] => *one,
        [first, second, ..] => {
            return Err(format!("More than one country holds {tag} (as {} and {}), so its research cannot be followed as one.", tenancy.id(*first), tenancy.id(*second)));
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

fn live_slots_for(beside: &Beside<'_>, tag: &str) -> (BTreeSet<u32>, BTreeMap<u32, String>) {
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
            && let Ok(formatted) = format_value(val, &Format::Progress, &FormatOptions::default())
        {
            progress_by_slot.insert(slot_index, formatted.drawn);
        }
    }
    (open_slots, progress_by_slot)
}

struct ClippedRun {
    start: i32,
    end: Option<i32>,
    id: i64,
    key: u64,
    held_before: bool,
    unseen: bool,
}

fn clip_run_to_stints(run: &Run, stints: &[(u32, i32, i32)], hour: i32) -> Vec<ClippedRun> {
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

fn tech_folders_map(beside: &Beside<'_>) -> BTreeMap<u64, String> {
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
    for row in state.table.rows() {
        let Some(id) = row.key.as_str().strip_prefix('#').and_then(|s| s.parse::<u64>().ok()) else {
            continue;
        };
        if let Some(folder) = row.cells[col].text().and_then(TextValue::text) {
            map.insert(id, folder.as_str().to_owned());
        }
    }
    map
}

pub fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, String> {
    if !matches!(slice.window.base, Base::History { .. }) {
        return Err(NOT_HISTORY.to_owned());
    }
    let (tag, labels, country) = resolve_viewer(options, beside)?;
    let chosen_folders = if options.rows(FOLDERS_OPTION.name).is_empty() {
        None
    } else {
        Some(views::choices::any(options, beside, &FOLDERS_OPTION)?)
    };
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS)?;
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
    let runs = replay.shown(first).runs;

    let (open_slots, live_progress) = live_slots_for(beside, &tag);
    let tech_folders = tech_folders_map(beside);
    let mut used_folders: BTreeSet<String> = BTreeSet::new();
    let mut by_slot: BTreeMap<u32, Vec<ClippedRun>> = BTreeMap::new();
    for slot_index in open_slots {
        by_slot.entry(slot_index).or_default();
    }
    for run in runs {
        let tech = run_tech_id(run.id);
        let folder = tech_folders.get(&tech);
        if let Some(picks) = &chosen_folders
            && !folder.is_some_and(|f| picks.holds(f))
        {
            continue;
        }
        let slot_index = lane_slot_index(run.lane);
        let clipped = clip_run_to_stints(&run, &stints, hour);
        if !clipped.is_empty() {
            if let Some(f) = folder {
                used_folders.insert(f.clone());
            }
            by_slot.entry(slot_index).or_default().extend(clipped);
        }
    }

    let tech_labels = Labels::from(beside, &TECHNOLOGIES);
    let mut b = TimelineBuilder::new(hour, first);
    if !used_folders.is_empty()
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
                    widget_core::model::Cell::Paint(p) => data_paint(Some(*p)),
                    _ => None,
                });
                b.legend(label, paint);
            }
        }
    }
    for g in gaps.into_iter().filter(|g| g.last.is_none_or(|l| l >= first)) {
        b.gap(g.first.max(first), g.last, g.kind, g.reason);
    }

    for (slot_index, mut slot_runs) in by_slot {
        let lane_key = format!("slot:{slot_index}");
        let _ = b.lane(&lane_key, known(&format!("Slot {}", slot_index + 1)));
        slot_runs.sort_by_key(|r| (r.start, r.id, r.key));
        for run in slot_runs {
            let tech = run_tech_id(run.id);
            let (name, paint, _) = tech_labels.who(tech);
            let figure = run.end.is_none().then(|| live_progress.get(&slot_index).map(String::as_str)).flatten();
            let label = with_figure(name, figure);
            let id = format!("{}@{}#{}", run.key, run.start, run.id);
            let mut entry = if run.end.is_some_and(|e| e.max(run.start) == run.start) {
                b.event(&lane_key, &id, run.start)
            } else {
                b.run(&lane_key, &id, run.start, run.end.map(|e| e.max(run.start)))
            };
            entry = entry
                .label(label)
                .since(if run.held_before { Since::HeldBefore } else { Since::Seen })
                .until(if run.unseen { Until::Unseen } else { Until::Seen });
            if let Some(paint) = data_paint(paint) {
                entry.paint(paint);
            }
        }
    }

    b.build().map_err(|e| e.to_string())
}

pub fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let first = slice.window.first;
    let target = hour.min(slice.through).max(first);
    let base = model.hour;
    let (tag, labels, country) = resolve_viewer(options, beside)?;
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS)?;
    let (open_slots, live_progress) = live_slots_for(beside, &tag);
    let stints: BTreeSet<u32> = tenancy
        .stints(country, first, target)
        .into_iter()
        .filter_map(|(slot, _, _)| u32::try_from(slot).ok())
        .collect();
    let has_open_gap = model.spec.0.gaps.last().is_some_and(|g| g.last.is_none());
    let all_slots_shown = open_slots.iter().all(|s| model.lanes.position(&widget_core::model::RowKey::new(format!("slot:{s}"))).is_some());
    let quiet = target >= base
        && !has_open_gap
        && live_progress.is_empty()
        && all_slots_shown
        && !tenancy.changes_in(base, target)
        && gains.iter().filter(|(h, _)| *h > base && *h <= target).all(|(_, gain)| match gain {
            Gain::History { records, .. } => records.iter().all(|record| match record {
                Record::Open { lane, .. } => !stints.contains(&lane_holder_slot(*lane)),
                Record::Close { key } => !stints.contains(&lane_holder_slot(*key)),
                Record::Dark(_) | Record::Sight { .. } | Record::Seed { .. } => false,
                Record::Set { .. } | Record::Gone { .. } => true,
            }),
            Gain::Series(_) | Gain::Log { .. } => false,
        });
    if quiet {
        let delta = TimelineDelta { hour: (target != base).then_some(target), ..TimelineDelta::default() };
        return model.apply(&delta).map_err(|e| e.to_string());
    }
    *model = project(options, slice, beside, target)?;
    Ok(())
}

pub static DEFAULT: View = View {
    kind: "research",
    view: "default",
    title: "Research history",
    group: "Research",
    label: "Timeline",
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
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Fixed, Text, TextValue, Value};
    use widget_timeline::R;

    use super::*;
    use crate::history::{pack_run_id, research_lane, technologies_columns};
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
    fn research_timeline_follows_country_across_slot_change_adds_progress_figure_and_steps_equally() {
        assert_eq!(DEFAULT.hosted(), Ok(()));
        let mut out = HistoryOut::new();
        let mut decoder = Decoder::default();
        let gains: Vec<(i32, Gain)> = (0..=20)
            .map(|hour| {
                out.begin(hour);
                out.lit();
                if (2..=10).contains(&hour) {
                    let lane = research_lane(7, 0);
                    out.present(lane, lane, pack_run_id(2, 22), hour == 2);
                } else {
                    out.absent(research_lane(7, 0));
                }
                if (4..=9).contains(&hour) {
                    let lane = research_lane(3, 0);
                    out.present(lane, lane, pack_run_id(4, 33), hour == 4);
                } else {
                    out.absent(research_lane(3, 0));
                }
                if hour >= 16 {
                    let lane = research_lane(3, 1);
                    out.present(lane, lane, pack_run_id(16, 33), hour == 16);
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
        assert_eq!(project(&none, &Slice { window: Arc::clone(&window), through: 20 }, &beside, 20).unwrap_err(), CHOOSE);

        let opts = DEFAULT.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
        let model = project(&opts, &Slice { window: Arc::clone(&window), through: 20 }, &beside, 20).unwrap();

        let lane_keys: Vec<&str> = model.lanes.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(lane_keys, ["slot:0", "slot:1"]);
        assert_eq!(model.runs.len(), 2, "KQB's earlier run on slot 3 must never be attributed to KQA");
        let labels: Vec<String> = (0..model.runs.len())
            .map(|i| model.runs.get(i, R::Label.at()).unwrap().text().and_then(TextValue::text).unwrap().as_str().to_owned())
            .collect();
        assert_eq!(labels[0], "Optic Relay");
        assert!(labels[1].starts_with("Coil Lattice (") && labels[1].ends_with("%)"), "active run carries live progress figure: {}", labels[1]);

        let filtered_opts = DEFAULT
            .options([
                ("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))),
                ("folders".to_owned(), OptionValue::Rows(vec![Arc::from("zz_optics_folder")])),
            ])
            .unwrap();
        let filtered = project(&filtered_opts, &Slice { window: Arc::clone(&window), through: 20 }, &beside, 20).unwrap();
        assert_eq!(filtered.runs.len(), 1);
        assert_eq!(
            filtered.runs.get(0, R::Label.at()).unwrap().text().and_then(TextValue::text).map(|t| t.as_str()),
            Some("Optic Relay")
        );

        let mut stepped = project(&opts, &Slice { window: Arc::clone(&window), through: 12 }, &beside, 12).unwrap();
        step(&opts, &Slice { window: Arc::clone(&window), through: 20 }, &beside, &mut stepped, &gains, 20).unwrap();
        assert_eq!(*stepped, *model);
    }
}
