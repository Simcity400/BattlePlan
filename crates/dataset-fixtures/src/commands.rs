use std::sync::Arc;

use dataset::commands::{Commands, Placement, Placements};
use replay_capture_spool::commands::Index;
use replay_data::rows::TableId;
use dataset::fold::Input;
use dataset::testing::Recording;

const GAP_REASON: &str = "No session of this branch was recorded at this hour";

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
        let inputs = [Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true }];
        let mut cursor = recording.cursor(run, &inputs);
        for hour in first..=last {
            let at = cursor.at(hour, hour == first);
            let links = at.input(0);
            for (&raw, entry) in raws.iter().zip(&mut runs) {
                let placement = if links.complete() {
                    match links.find(u128::from(raw)).and_then(|slot| links.number(col, slot)).and_then(|n| u32::try_from(n).ok()) {
                        Some(slot) => Placement::Placed(slot),
                        None => Placement::Unplaced(format!("Country {raw} has no country link at this hour")),
                    }
                } else {
                    Placement::Unplaced(links.refusal(TableId::CountryLinks))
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
    let links = recording.clone();
    let tables = engine_executable::executable_tables::current();
    let stretches = stretches.to_vec();
    recording_facts::commands::of_index(index, span, Arc::new(move |from, to, raws: &[u32]| engine_executable::executable_tables::scope(tables, || window_placements(&links, &stretches, raws, from, to))))
}

fn window_placements(recording: &Recording, stretches: &[(u32, i32, i32)], raws: &[u32], from: i32, to: i32) -> Placements {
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
