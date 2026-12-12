
use super::engaged;
#[cfg(test)]
use super::engaged::Removal;
use viewer_foundation::tables::rows;
use replay_data::{rows::TableId, rows::tables};
use replay_frame::frame::DecodedFrame;
use std::io;

pub struct NavalSides;

impl engaged::Sides for NavalSides {
    fn tables(&self) -> &'static [TableId] {
        &[
            TableId::NavalCombats,
            TableId::NavalCombatDetails,
            TableId::NavalCombatParticipants,
            TableId::TaskForces,
        ]
    }

    fn combats(&self, frame: &DecodedFrame) -> io::Result<Vec<u64>> {
        let mut combats: Vec<u64> = rows::<tables::NavalCombats>(frame)?
            .rows()
            .iter()
            .map(|combat| combat.id)
            .collect();
        combats.sort_unstable();
        combats.dedup();
        Ok(combats)
    }

    fn sides(&self, frame: &DecodedFrame) -> io::Result<engaged::HourSides> {
        naval_sides(frame)
    }
}

pub use engagement_fold::sides::naval_sides;

#[cfg(test)]
#[path = "naval_sides/tests.rs"]
mod tests;
