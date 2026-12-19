use engine_native_parts::cair_wing_layout::{DEFAULT_STATS, MISSION_STATS, MISSION_STAT_INDEXES};
use engine_native_memory::{Memory, cpdx_array::Array, read};
use engine_sites::after_strength;

pub const NORMALIZATION_MODIFIERS: [u32; 2] = [
    engine_reference_values::modifier_keys::AIR_NIGHT_PENALTY,
    engine_reference_values::modifier_keys::AIR_WEATHER_PENALTY,
];

pub fn mission_stat_stride() -> usize {
    engine_sites::stat_count() * size_of::<i64>()
}

pub fn mission_stat_entry(header: [u8; 16], index: i8) -> Result<usize, MissionStatError> {
    let index = u32::try_from(index).map_err(|_| MissionStatError::IndexNegative)?;
    let stride = mission_stat_stride();
    Array::from_header(header, stride)
        .ok_or(MissionStatError::HeaderInvalid)?
        .element(index, stride)
        .ok_or(MissionStatError::IndexOutsideArray)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissionStatError {
    MultipleMissionBits,
    IndexUnreadable,
    AddressOverflow,
    HeaderInvalid,
    IndexNegative,
    IndexOutsideArray,
}

impl MissionStatError {
    pub const fn reason(self) -> &'static str {
        match self {
            Self::MultipleMissionBits => "air wing mission stat requires one mission bit",
            Self::IndexUnreadable => "air wing mission stat index unreadable",
            Self::AddressOverflow => "air wing mission stat address overflow",
            Self::HeaderInvalid => "air wing mission stat header invalid",
            Self::IndexNegative => "air wing mission stat index negative",
            Self::IndexOutsideArray => "air wing mission stat index outside array",
        }
    }
}

pub fn mission_stat_index(
    memory: &impl Memory,
    wing: usize,
    mission: u32,
) -> Result<i8, MissionStatError> {
    if mission == 0 {
        return Ok(-1);
    }
    if !mission.is_power_of_two() {
        return Err(MissionStatError::MultipleMissionBits);
    }
    wing.checked_add(after_strength(MISSION_STATS) + MISSION_STAT_INDEXES)
        .and_then(|at| at.checked_add(mission.trailing_zeros() as usize))
        .and_then(|at| read(memory, at))
        .ok_or(MissionStatError::IndexUnreadable)
}

pub fn mission_stat_record(
    memory: &impl Memory,
    wing: usize,
    index: i8,
) -> Result<usize, MissionStatError> {
    if index == -1 {
        return wing
            .checked_add(DEFAULT_STATS)
            .ok_or(MissionStatError::AddressOverflow);
    }
    let roster = wing
        .checked_add(after_strength(MISSION_STATS))
        .and_then(|at| Array::read(memory, at, mission_stat_stride()))
        .ok_or(MissionStatError::HeaderInvalid)?;
    let index = u32::try_from(index).map_err(|_| MissionStatError::IndexNegative)?;
    roster
        .element(index, mission_stat_stride())
        .ok_or(MissionStatError::IndexOutsideArray)
}
