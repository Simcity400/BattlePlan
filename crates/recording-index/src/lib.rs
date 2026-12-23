mod epoch;
pub mod ids;
mod read_at;
pub mod revision;
mod rows;

pub use epoch::{ALL_CHUNKS, CHUNK, ChunkRange, Codec, EpochEntry, EpochPart, EpochParts, Extent, chunks_of};
pub use ids::{ColumnId, Field, FormId, HOURS_A_DAY, HOURS_A_YEAR, Hour, Key, Ordinal, ReasonId, RunId, StringId, TableId, year_of};
pub use read_at::ReadAt;
pub use rows::RowSet;

pub const UNREADABLE: &str = "unreadable";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Carry {
    None,
    Local,
    Union,
    Add,
    Concatenate,
    Continue,
}

pub const SPAN_FROM: u16 = 0;

pub const SPAN_BEGAN: u16 = 1;

pub const SPAN_VALUES: u16 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refresh {
    Hourly,
    Daily { slot: u32 },
    Sliced,
    Static,
}

impl Refresh {
    pub fn of(cadence: replay_data::cadence::Cadence) -> Refresh {
        match cadence {
            replay_data::cadence::Cadence::Hourly => Refresh::Hourly,
            replay_data::cadence::Cadence::Daily(slot) => Refresh::Daily { slot },
            replay_data::cadence::Cadence::Sliced => Refresh::Sliced,
            replay_data::cadence::Cadence::Static => Refresh::Static,
        }
    }

    pub fn sampled(self, slot_of_key: u32, hour: Hour) -> Hour {
        let slot = match self {
            Refresh::Hourly | Refresh::Static => return hour,
            Refresh::Daily { slot } => slot,
            Refresh::Sliced => slot_of_key,
        };
        let period = replay_data::cadence::STAGGER_PERIOD;
        let slot = (slot % period as u32) as Hour;
        hour - (hour - slot).rem_euclid(period)
    }
}

pub fn scheduled(refresh: Refresh, hour: Hour) -> bool {
    match refresh {
        Refresh::Hourly | Refresh::Sliced => true,
        Refresh::Static => false,
        Refresh::Daily { slot } => {
            let period = replay_data::cadence::STAGGER_PERIOD;
            hour.rem_euclid(period) == (slot % period as u32) as Hour
        }
    }
}
