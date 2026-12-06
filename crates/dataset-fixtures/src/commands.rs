use std::sync::Arc;

use dataset::commands::{Commands, Placement, Placements};
use replay_capture_spool::commands::Index;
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

pub fn from_index(recording: &Recording, stretches: &[(u32, i32, i32)], index: &Index) -> Commands {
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
