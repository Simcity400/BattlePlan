use std::sync::Arc;

use dataset::commands::{Commands, Placement, Placements};
use replay::campaign::Replay;
use replay::campaign::commands::{self, Index};
use replay_columnar::manifest::Status;
use replay_data::rows::TableId;
use replay_recording::cells::TableReader;
use replay_recording::columnar_frames::Recording;

const GAP_REASON: &str = "No session of this branch was recorded at this hour";

fn refusal(reader: &TableReader) -> String {
    let title = {
        let words = TableId::CountryLinks.words();
        let mut chars = words.chars();
        chars.next().map(|first| first.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
    };
    match reader.status() {
        Status::Complete => String::new(),
        Status::Truncated { missing } => format!("{title} read only in part at this hour ({missing} rows not read)"),
        Status::NotRecorded => format!("{title} not recorded at this hour"),
        Status::Unavailable { .. } => match reader.reason().filter(|r| !r.is_empty()) {
            Some(reason) => format!("{title} not available at this hour: {reason}"),
            None => format!("{title} not available at this hour"),
        },
    }
}

fn push_run(runs: &mut Vec<(i32, Placement)>, hour: i32, placement: Placement) {
    if runs.last().is_some_and(|(at, _)| *at == hour) {
        runs.pop();
    }
    if runs.last().is_some_and(|(_, prev)| *prev == placement) {
        return;
    }
    runs.push((hour, placement));
}

fn resolve_placements(recording: &Recording, stretches: &[(u32, i32, i32)], raws: &[u32]) -> Vec<(u32, Vec<(i32, Placement)>)> {
    if raws.is_empty() {
        return Vec::new();
    }
    let col = dataset::fold::column(TableId::CountryLinks, "canonical_slot");
    let mut runs: Vec<Vec<(i32, Placement)>> = vec![Vec::new(); raws.len()];
    for &(run, first, last) in stretches {
        if first > last {
            continue;
        }
        let run_first = recording.run(run).map_or(first, |r| r.first_hour);
        let Ok(ordinal) = u32::try_from(i64::from(first) - i64::from(run_first)) else {
            let reason = format!("Country links stretch start {first} precedes run start {run_first}");
            for entry in &mut runs {
                push_run(entry, first, Placement::Unplaced(reason.clone()));
            }
            if last < i32::MAX {
                for entry in &mut runs {
                    push_run(entry, last + 1, Placement::Unplaced(GAP_REASON.to_owned()));
                }
            }
            continue;
        };
        let mut reader = match TableReader::new(recording, run, TableId::CountryLinks, Some(&[col])) {
            Ok(mut reader) => {
                reader.index_keys();
                match reader.seek(recording, ordinal) {
                    Ok(()) => reader,
                    Err(error) => {
                        let reason = format!("Country links could not be read: {error}");
                        for entry in &mut runs {
                            push_run(entry, first, Placement::Unplaced(reason.clone()));
                        }
                        if last < i32::MAX {
                            for entry in &mut runs {
                                push_run(entry, last + 1, Placement::Unplaced(GAP_REASON.to_owned()));
                            }
                        }
                        continue;
                    }
                }
            }
            Err(error) => {
                let reason = format!("Country links could not be read: {error}");
                for entry in &mut runs {
                    push_run(entry, first, Placement::Unplaced(reason.clone()));
                }
                if last < i32::MAX {
                    for entry in &mut runs {
                        push_run(entry, last + 1, Placement::Unplaced(GAP_REASON.to_owned()));
                    }
                }
                continue;
            }
        };
        let mut prev_status: Option<Status> = None;
        for hour in first..=last {
            if hour > first {
                match reader.step(recording) {
                    Ok(true) => {}
                    Ok(false) => {
                        let reason = format!("Country links ended before hour {hour}");
                        for entry in &mut runs {
                            push_run(entry, hour, Placement::Unplaced(reason.clone()));
                        }
                        break;
                    }
                    Err(error) => {
                        let reason = format!("Country links could not be read: {error}");
                        for entry in &mut runs {
                            push_run(entry, hour, Placement::Unplaced(reason.clone()));
                        }
                        break;
                    }
                }
            }
            let status = reader.status();
            let changes = reader.changes();
            let quiet = hour > first
                && !changes.anew
                && prev_status == Some(status)
                && status == Status::Complete
                && changes.inserted.is_empty()
                && changes.deleted.is_empty()
                && changes.written.iter().all(Vec::is_empty);
            prev_status = Some(status);
            if quiet {
                continue;
            }
            if status != Status::Complete {
                let reason = refusal(&reader);
                for entry in &mut runs {
                    push_run(entry, hour, Placement::Unplaced(reason.clone()));
                }
                continue;
            }
            for (&raw, entry) in raws.iter().zip(&mut runs) {
                let placement = match reader
                    .slot(u128::from(raw))
                    .and_then(|slot| reader.view().number(col, slot))
                    .and_then(|slot| u32::try_from(slot).ok())
                {
                    Some(slot) => Placement::Placed(slot),
                    None => Placement::Unplaced(format!("Country {raw} has no country link at this hour")),
                };
                push_run(entry, hour, placement);
            }
        }
        if last < i32::MAX {
            for entry in &mut runs {
                push_run(entry, last + 1, Placement::Unplaced(GAP_REASON.to_owned()));
            }
        }
    }
    raws.iter().copied().zip(runs).collect()
}

pub(crate) fn from_index(recording: &Recording, stretches: &[(u32, i32, i32)], index: &Index) -> Commands {
    let span = recording_facts::commands::span_of(stretches);
    if span.is_none() || recording_facts::commands::raws(index).is_empty() {
        return recording_facts::commands::of_index(index, span, Arc::new(|_, _, _| Vec::new()));
    }
    let links = recording.selecting(&[TableId::CountryLinks]).map(Arc::new).map_err(|error| error.to_string());
    let tables = engine_executable::executable_tables::current();
    let stretches = stretches.to_vec();
    recording_facts::commands::of_index(index, span, Arc::new(move |from, to, raws: &[u32]| engine_executable::executable_tables::scope(tables, || window_placements(&links, &stretches, raws, from, to))))
}

fn window_placements(links: &Result<Arc<Recording>, String>, stretches: &[(u32, i32, i32)], raws: &[u32], from: i32, to: i32) -> Placements {
    let recording = match links {
        Ok(recording) => recording,
        Err(why) => return raws.iter().map(|&raw| (raw, vec![(from, Placement::Unplaced(format!("Country links could not be read: {why}")))])).collect(),
    };
    let clipped: Vec<(u32, i32, i32)> = stretches.iter().filter_map(|&(run, first, last)| {
        let (first, last) = (first.max(from), last.min(to));
        (first <= last).then_some((run, first, last))
    }).collect();
    let mut placed = resolve_placements(recording, &clipped, raws);
    let covered = stretches.iter().any(|&(_, first, last)| first <= from && from <= last);
    if !covered && stretches.iter().any(|&(_, first, last)| first <= last && last < from) {
        for (_, runs) in &mut placed {
            runs.insert(0, (from, Placement::Unplaced(GAP_REASON.to_owned())));
        }
    }
    placed
}

pub fn load(replay: &Replay, branch: u64, stretches: &[(u32, i32, i32)]) -> Commands {
    match commands::index_branch(replay, branch, || Ok(())) {
        Ok(index) => from_index(replay.recording(), stretches, &index),
        Err(error) => Commands::unavailable(format!("Command index could not be read: {error}")),
    }
}

#[cfg(test)]
mod window_tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::CHUNK_HOURS;
    use dataset::commands::Placement;
    use dataset::testing::{recording, snapshot};
    use replay_data::rows::{CountryLinkRow, TableId};

    fn answer(placements: &[(u32, Vec<(i32, Placement)>)], raw: u32, hour: i32) -> Option<Placement> {
        let runs = &placements.iter().find(|(id, _)| *id == raw)?.1;
        let at = runs.partition_point(|(first, _)| *first <= hour);
        at.checked_sub(1).map(|i| runs[i].1.clone())
    }

    #[test]
    fn placements_read_per_window_answer_what_the_whole_branch_answers_at_every_hour() {
        let held = recording(14, |synthetic, hour| {
            if (5000..5003).contains(&hour) {
                return;
            }
            let slot = if hour < 4400 { 5 } else if hour < 9000 { 6 } else { 7 };
            let mut rows = vec![CountryLinkRow { id: 300, canonical_slot: slot }];
            if hour % 3000 < 1500 {
                rows.push(CountryLinkRow { id: 301, canonical_slot: 9 });
            }
            snapshot(synthetic, TableId::CountryLinks, &rows);
        });
        let stretches = [(0, 10, 4000), (0, 4500, 8700), (0, 8701, 10_000)];
        let raws = [300, 301, 302];
        let whole = super::resolve_placements(&held, &stretches, &raws);
        let links: Result<Arc<_>, String> = Ok(Arc::new(held.selecting(&[TableId::CountryLinks]).unwrap()));
        let mut windows = BTreeMap::new();
        for hour in 0..=10_100_i32 {
            let from = hour.div_euclid(CHUNK_HOURS) * CHUNK_HOURS;
            let placed = windows.entry(from).or_insert_with(|| super::window_placements(&links, &stretches, &raws, from, from + CHUNK_HOURS - 1));
            for raw in raws {
                assert_eq!(answer(placed, raw, hour), answer(&whole, raw, hour), "country {raw} at hour {hour}");
            }
        }
        assert_eq!(windows.len(), 3, "three windows were read, each once");
    }
}
