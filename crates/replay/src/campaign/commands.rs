use super::Replay;
use super::timelines::{Piece, command_hours};
pub use replay_capture_spool::commands::{
    self as spool, ClockMeasurement, CountSeries, Counts, Index, Measurement, PlayerSummary,
    Recording, Timeline, analyze,
};
use replay_data::identity::SessionStart;
use replay_recording::{command_packet::Actor, control::ControlRecord};
use std::{fmt::Write, io};

#[cfg(any(test, feature = "recording"))]
pub fn open_path(path: &std::path::Path) -> io::Result<Recording> {
    if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("battleplan")) {
        let recorded = super::recorded::Recorded::open_path(path)?;
        return Ok(Recording {
            sessions: recorded.sessions,
            branches: recorded.branches,
            controls: recorded.controls,
        });
    }
    let capture = replay_recording::columnar_frames::Recording::open_path(path)?
        .capture()?
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "the file holds no capture"))?;
    Recording::from_columnar(capture)
}

pub fn index_pieces(
    sessions: &[SessionStart],
    controls: &[ControlRecord],
    pieces: &[Piece],
    fallback_branch: u64,
    mut check: impl FnMut() -> io::Result<()>,
) -> io::Result<Index> {
    let mut index: Option<Index> = None;
    let hours = command_hours(pieces);
    for (piece, (first, last)) in pieces.iter().zip(hours) {
        let mut held = spool::index_with(sessions, controls, piece.segment, &mut check)?;
        for timeline in &mut held.timelines {
            timeline.hours = (first, last);
            let kept = timeline.bounds(first, last);
            timeline.actors.retain(|_, history| {
                history.retain(|observation| kept.is_some_and(|(_, to)| observation.at_qpc <= to));
                !history.is_empty()
            });
        }
        match &mut index {
            None => index = Some(held),
            Some(index) => {
                index.analysis.recorded |= held.analysis.recorded;
                index.analysis.lost_observations += held.analysis.lost_observations;
                index.analysis.unattributed_commands += held.analysis.unattributed_commands;
                index.analysis.players.extend(held.analysis.players);
                index.timelines.extend(held.timelines);
            }
        }
    }
    match index {
        Some(index) => Ok(index),
        None => spool::index_with(sessions, controls, fallback_branch, check),
    }
}

pub fn index_branch(
    replay: &Replay,
    branch: u64,
    check: impl FnMut() -> io::Result<()>,
) -> io::Result<Index> {
    let pieces = replay.pieces(branch);
    index_pieces(&replay.sessions, &replay.controls, &pieces, branch, check)
}

pub fn player_id(timeline: &Timeline, actor: u64, history: &[Actor]) -> String {
    let user = &history[0].user;
    if user.is_empty() || history.iter().any(|observation| observation.user != *user) {
        return format!(
            "lifetime:{}:{}:{}:{actor}",
            timeline.session, timeline.capture, timeline.world
        );
    }
    let mut id = String::with_capacity(5 + 2 * user.len());
    id.push_str("user:");
    for byte in user {
        write!(id, "{byte:02x}").unwrap();
    }
    id
}

pub fn player_name(observation: &Actor) -> Result<String, String> {
    match std::str::from_utf8(&observation.name) {
        Ok(name) if !name.trim().is_empty() => Ok(name.to_owned()),
        Ok(_) => Err("Player name was not recorded.".into()),
        Err(_) => Err("Player name is not valid UTF-8.".into()),
    }
}

pub fn summarize(replay: &Replay, branch: u64) -> io::Result<Vec<PlayerSummary>> {
    Ok(analyze(&replay.sessions, &replay.controls, branch)?.players)
}

#[cfg(test)]
mod tests;
