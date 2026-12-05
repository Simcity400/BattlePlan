use super::Replay;
use super::timelines::Piece;
pub use replay_capture_spool::commands::{
    self as spool, ClockMeasurement, CountSeries, Counts, Index, Measurement, PlayerSummary,
    Recording, Timeline, analyze, player_id, player_name,
};
use replay_data::identity::SessionStart;
use replay_recording::control::ControlRecord;
use std::io;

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

pub fn line_pieces(pieces: &[Piece]) -> Vec<spool::LinePiece> {
    pieces.iter().map(|piece| spool::LinePiece { segment: piece.segment, first_hour: piece.first_hour, last_hour: piece.last_hour, declared: piece.declared }).collect()
}

pub fn index_pieces(
    sessions: &[SessionStart],
    controls: &[ControlRecord],
    pieces: &[Piece],
    fallback_branch: u64,
    check: impl FnMut() -> io::Result<()>,
) -> io::Result<Index> {
    spool::index_line(sessions, controls, &line_pieces(pieces), fallback_branch, check)
}

pub fn index_branch(
    replay: &Replay,
    branch: u64,
    check: impl FnMut() -> io::Result<()>,
) -> io::Result<Index> {
    let pieces = replay.pieces(branch);
    index_pieces(&replay.sessions, &replay.controls, &pieces, branch, check)
}

pub fn summarize(replay: &Replay, branch: u64) -> io::Result<Vec<PlayerSummary>> {
    Ok(analyze(&replay.sessions, &replay.controls, branch)?.players)
}

#[cfg(test)]
mod tests;
