use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dataset::commands::{ActorTimeline, ClockChange, ClockControl, ClockPlayer, Commands, Counts, HourCounts, Observation, Placement, Placements, PlayerName, Span, TimelineInput};
use replay_recording::command_packet::Control;
use recording::{Answers, Cell, ColumnId, Field, Generation, Line, Point, Reader, Scalar, Standing, Stood, TableId};
pub use replay_capture_spool::commands::LinePiece;
use replay_capture_spool::commands::{self as spool, CountSeries, Index};
use replay_data::identity::SessionStart;
use replay_data::rows::TableId as RecordedTable;
use replay_frame::branches::BranchStart;
use replay_recording::control::ControlRecord;

pub const GAP_REASON: &str = "This hour was not recorded";

#[derive(Clone, Debug, Default)]
pub struct Records {
    pub sessions: Vec<SessionStart>,
    pub branches: Vec<BranchStart>,
    pub controls: Arc<[ControlRecord]>,
}

#[derive(Debug, Default)]
pub struct Scanned(AtomicU64);

impl Scanned {
    pub fn packets(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

fn convert_counts(counts: spool::Counts) -> Counts {
    Counts { orders: counts.orders, paused_orders: counts.paused_orders, unresolved: counts.unresolved, unclassified: counts.unclassified, paused_unresolved: counts.paused_unresolved }
}

fn extract_counts(series: &CountSeries, lo: i32, hi: i32, out: &mut Vec<HourCounts>) {
    if lo > hi {
        return;
    }
    let (counts, incomplete) = series.range(lo, hi);
    let counts = convert_counts(counts);
    if counts.is_empty() && !incomplete {
        return;
    }
    if lo == hi {
        out.push(HourCounts { hour: lo, counts, incomplete });
        return;
    }
    let mid = i32::try_from(i64::from(lo) + (i64::from(hi) - i64::from(lo)) / 2).unwrap_or(lo);
    extract_counts(series, lo, mid, out);
    extract_counts(series, mid + 1, hi, out);
}

pub fn raws(index: &Index) -> Vec<u32> {
    let mut raws = BTreeSet::new();
    for timeline in &index.timelines {
        for history in timeline.actors.values() {
            raws.extend(history.iter().map(|observation| observation.country).filter(|&country| country != 0));
        }
    }
    raws.into_iter().collect()
}

pub fn timelines(index: &Index) -> Vec<TimelineInput> {
    index
        .timelines
        .iter()
        .map(|timeline| {
            let (lo, hi) = timeline.hours;
            let spans = timeline.spans.iter().map(|span| Span { from_qpc: span.from_qpc, to_qpc: span.to_qpc, hour: span.hour, paused: span.paused, speed: span.speed, complete: span.complete }).collect();
            let actors = timeline
                .actors
                .iter()
                .map(|(&actor, history)| {
                    let player_id = spool::player_id(timeline, actor, history);
                    let departure = timeline.departures.get(&actor).copied().unwrap_or(u64::MAX);
                    let observations = history
                        .iter()
                        .enumerate()
                        .map(|(version, observation)| {
                            let end_qpc = history.get(version + 1).map_or(departure, |next| next.at_qpc).min(departure);
                            let tag = std::str::from_utf8(&observation.tag).ok().filter(|tag| !tag.is_empty()).map(str::to_owned);
                            let mut counts = Vec::new();
                            if let Some(series) = timeline.counts.get(&(actor, version)) {
                                extract_counts(series, lo, hi, &mut counts);
                            }
                            Observation { at_qpc: observation.at_qpc, end_qpc, country: observation.country, player: observation.player, tag, name: PlayerName::of(&observation.name), counts }
                        })
                        .collect();
                    ActorTimeline { actor, player_id, observations }
                })
                .collect();
            TimelineInput {
                hours: timeline.hours,
                session: timeline.session,
                capture: timeline.capture,
                world: timeline.world,
                frequency: timeline.frequency,
                spans,
                actors,
                unknown_hours: timeline.unknown_hours.iter().copied().collect(),
                paused_unknown_hours: timeline.paused_unknown_hours.iter().copied().collect(),
                clock: timeline.clock.iter().map(|change| clock_change(timeline, change)).collect(),
            }
        })
        .collect()
}

fn clock_change(timeline: &spool::Timeline, change: &spool::ClockChange) -> ClockChange {
    let by = change.by.map(|action| {
        let observed = timeline.actors.get(&action.actor).and_then(|history| history[..history.partition_point(|actor| actor.at_qpc <= change.qpc)].last());
        ClockPlayer {
            key: action.player,
            name: observed.map(|actor| PlayerName::of(&actor.name)),
            country: observed.map(|actor| actor.country),
        }
    });
    ClockChange {
        qpc: change.qpc,
        hour: change.hour,
        control: match change.control {
            Control::Pause => ClockControl::Pause,
            Control::Speed => ClockControl::Speed,
        },
        paused: change.paused,
        speed: change.speed,
        complete: change.complete,
        by,
    }
}

pub type Placer = dyn Fn(i32, i32, &[u32]) -> Placements + Send + Sync;

pub fn of_index(index: &Index, span: Option<(i32, i32)>, placer: Arc<Placer>) -> Commands {
    let raws = raws(index);
    let recorded = index.analysis.recorded;
    let timelines = timelines(index);
    match span.filter(|_| !raws.is_empty()) {
        Some(span) => Commands::windowed(recorded, timelines, span, move |from, to| placer(from, to, &raws)),
        None if raws.is_empty() => Commands::new(recorded, timelines, Vec::new()),
        None => Commands::new(recorded, timelines, raws.iter().map(|&raw| (raw, Vec::new())).collect()),
    }
}

pub fn span_of(stretches: &[(u32, i32, i32)]) -> Option<(i32, i32)> {
    stretches.iter().filter(|&&(_, first, last)| first <= last).fold(None, |held: Option<(i32, i32)>, &(_, first, last)| Some(held.map_or((first, last), |(a, b)| (a.min(first), b.max(last)))))
}

pub fn pieces(line: &Line, runs: &[recording::Run], branches: &[BranchStart]) -> Vec<LinePiece> {
    let spool_branch = |run: recording::RunId| runs.get(run.0 as usize).and_then(|held| held.spool_branch);
    let extent = |segment: u64| {
        runs.iter().filter(|run| run.spool_branch == Some(segment) && run.first <= run.last).fold(None, |held: Option<(i32, i32)>, run| Some(held.map_or((run.first, run.last), |(first, last)| (first.min(run.first), last.max(run.last)))))
    };
    let mut segments: Vec<u64> = Vec::new();
    for stretch in line.stretches.iter() {
        if let Some(segment) = spool_branch(stretch.run)
            && segments.last() != Some(&segment)
        {
            segments.push(segment);
        }
    }
    let mut pieces: Vec<LinePiece> = Vec::with_capacity(segments.len());
    for &segment in &segments {
        let Some((first, last)) = extent(segment) else { continue };
        let start = branches.iter().find(|start| start.id == segment).map_or(first, |start| start.first_hour);
        let shares_first = pieces.last().is_some_and(|before| line.joins.iter().any(|join| join.rereads && join.hour == first && spool_branch(join.child) == Some(segment) && spool_branch(join.parent) == Some(before.segment)));
        if let Some(before) = pieces.last_mut() {
            before.last_hour = before.last_hour.min(if shares_first { first } else { first - 1 });
        }
        pieces.push(LinePiece { segment, first_hour: first, last_hour: last, declared: start.min(first), shares_first });
    }
    pieces
}

pub fn index(records: &Records, pieces: &[LinePiece], fallback: u64, scanned: &Scanned) -> Result<Index, String> {
    let index = spool::index_line(&records.sessions, &records.controls, pieces, fallback, || Ok(())).map_err(|error| format!("Command index could not be read: {error}"))?;
    scanned.0.fetch_add(index.scanned as u64, Ordering::Relaxed);
    Ok(index)
}

pub fn stretches_of(line: &Line) -> Vec<(u32, i32, i32)> {
    line.stretches.iter().map(|stretch| (stretch.run.0, stretch.first, stretch.last)).collect()
}

pub fn on_line(reader: &Reader, line: &Line, records: Arc<Records>, scanned: Arc<Scanned>) -> Commands {
    let reader = reader.clone();
    let line = line.clone();
    Commands::lazy(move || {
        let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| std::time::Instant::now());
        let runs = &reader.branches().runs;
        let pieces = pieces(&line, runs, &records.branches);
        let fallback = line.stretches.last().and_then(|stretch| runs.get(stretch.run.0 as usize)).and_then(|run| run.spool_branch).unwrap_or_default();
        match index(&records, &pieces, fallback, &scanned) {
            Ok(index) => {
                let prof_t1 = prof_t0.map(|_| std::time::Instant::now());
                let stretches = stretches_of(&line);
                let raws = raws(&index);
                let recorded = index.analysis.recorded;
                let timelines = timelines(&index);
                let placements = if raws.is_empty() || stretches.is_empty() {
                    raws.iter().map(|&raw| (raw, Vec::new())).collect()
                } else {
                    resolve(&reader, &line, &stretches, &raws)
                };
                if let (Some(t0), Some(t1)) = (prof_t0, prof_t1) {
                    let tot = t0.elapsed().as_secs_f64() * 1000.0;
                    if tot >= 5.0 {
                        eprintln!(
                            "[PROF cmds] {:.1}ms (index={:.1} resolve={:.1} raws={})",
                            tot,
                            t1.duration_since(t0).as_secs_f64() * 1000.0,
                            t1.elapsed().as_secs_f64() * 1000.0,
                            raws.len(),
                        );
                    }
                }
                Commands::new(recorded, timelines, placements)
            }
            Err(why) => Commands::unavailable(why),
        }
    })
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

fn refusal(standing: &Standing) -> Option<String> {
    match standing {
        Standing::Complete => None,
        Standing::Truncated { .. } => Some("Countries were only partly recorded at this hour".to_owned()),
        Standing::NotRecorded(_) | Standing::Withheld(_) => Some("Countries were not recorded at this hour".to_owned()),
        Standing::Unavailable(_) => Some("Countries were not available at this hour".to_owned()),
    }
}

fn slot_of(cell: &Cell<'_>) -> Option<u32> {
    match cell {
        Cell::Value(Scalar::Int(value)) => u32::try_from(*value).ok(),
        Cell::Value(Scalar::Uint(value)) => u32::try_from(*value).ok(),
        _ => None,
    }
}

fn read_stretch(reader: &Reader, line: &Line, raws: &[u32], first: i32, last: i32) -> Result<(Vec<recording::StandingRun>, Vec<Vec<Point>>), String> {
    let table = TableId::from(RecordedTable::CountryLinks);
    let column = ColumnId { table, field: Field::Value(u16::try_from(dataset::fold::column(RecordedTable::CountryLinks, "canonical_slot")).map_err(|_| "Country links name no slot column".to_owned())?) };
    let mut batch = reader.batch(&Generation::new(0));
    let standings = batch.standings(line, table, first..=last);
    let histories: Vec<_> = raws.iter().map(|&raw| batch.history(line, column, u128::from(raw), first..=last)).collect();
    let mut answers: Answers<'_> = batch.run(None);
    let told = |refusal: recording::Refusal| match refusal {
        recording::Refusal::Refused { name, detail } => format!("{name}: {detail}"),
        other => format!("{other:?}"),
    };
    let standings = answers.take(standings).map_err(told)?.runs;
    let points = histories.into_iter().map(|slot| answers.take(slot).map(|history| history.points).map_err(told)).collect::<Result<Vec<_>, String>>()?;
    Ok((standings, points))
}

fn placement_of(cell: Option<&Cell<'static>>) -> Placement {
    match cell.and_then(slot_of) {
        Some(slot) => Placement::Placed(slot),
        None => Placement::Unplaced("This country is not known at this hour".to_owned()),
    }
}

fn resolve(reader: &Reader, line: &Line, stretches: &[(u32, i32, i32)], raws: &[u32]) -> Placements {
    let mut runs: Vec<Vec<(i32, Placement)>> = vec![Vec::new(); raws.len()];
    for &(_, first, last) in stretches {
        if first > last {
            continue;
        }
        match read_stretch(reader, line, raws, first, last) {
            Err(_) => {
                let reason = "Countries could not be read from the recording".to_owned();
                for entry in &mut runs {
                    push_run(entry, first, Placement::Unplaced(reason.clone()));
                }
            }
            Ok((standings, points)) => {
                let values: Vec<Vec<(i32, &Cell<'static>)>> = points
                    .iter()
                    .map(|pts| {
                        pts.iter()
                            .filter_map(|point| match point {
                                Point::Value { hour, cell, .. } => Some((*hour, cell)),
                                _ => None,
                            })
                            .collect()
                    })
                    .collect();
                let mut cur = first;
                let mut s_idx = 0usize;
                while cur <= last {
                    while s_idx < standings.len() && standings[s_idx].last < cur {
                        s_idx += 1;
                    }
                    let (seg_last, stood) = match standings.get(s_idx) {
                        Some(run) if run.first <= cur => (run.last.min(last), Some(&run.stood)),
                        Some(run) => (run.first.saturating_sub(1).min(last), None),
                        None => (last, None),
                    };
                    let refused = match stood {
                        Some(Stood::Held { standing, .. }) => refusal(standing),
                        Some(Stood::Gap(_)) => Some(GAP_REASON.to_owned()),
                        Some(Stood::NotHeld { .. }) | None => Some("Countries were not recorded at this hour".to_owned()),
                    };
                    match refused {
                        Some(reason) => {
                            for entry in &mut runs {
                                push_run(entry, cur, Placement::Unplaced(reason.clone()));
                            }
                        }
                        None => {
                            for (entry, vals) in runs.iter_mut().zip(&values) {
                                let after = vals.partition_point(|&(at, _)| at <= cur);
                                let initial = after.checked_sub(1).map(|i| vals[i].1);
                                push_run(entry, cur, placement_of(initial));
                                let mut idx = after;
                                while idx < vals.len() && vals[idx].0 <= seg_last {
                                    let at = vals[idx].0;
                                    while idx + 1 < vals.len() && vals[idx + 1].0 == at {
                                        idx += 1;
                                    }
                                    push_run(entry, at, placement_of(Some(vals[idx].1)));
                                    idx += 1;
                                }
                            }
                        }
                    }
                    if seg_last == last {
                        break;
                    }
                    cur = seg_last.saturating_add(1);
                }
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

pub fn window(reader: &Reader, line: &Line, stretches: &[(u32, i32, i32)], raws: &[u32], from: i32, to: i32) -> Placements {
    let clipped: Vec<(u32, i32, i32)> = stretches
        .iter()
        .filter_map(|&(run, first, last)| {
            let (first, last) = (first.max(from), last.min(to));
            (first <= last).then_some((run, first, last))
        })
        .collect();
    let mut placed = resolve(reader, line, &clipped, raws);
    let covered = stretches.iter().any(|&(_, first, last)| first <= from && from <= last);
    if !covered && stretches.iter().any(|&(_, first, last)| first <= last && last < from) {
        for (_, runs) in &mut placed {
            runs.insert(0, (from, Placement::Unplaced(GAP_REASON.to_owned())));
        }
    }
    placed
}
