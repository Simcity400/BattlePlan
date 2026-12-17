use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct PoliticalRuntimeScalars {
    pub sample_hour: PacketHour,
    pub river_small: Option<i64>,
    pub river_large: Option<i64>,
    pub night: Option<i64>,
    pub fort: Option<i64>,
    pub move_strength_threshold: Option<i64>,
    pub move_organisation_threshold: Option<i64>,
}
value_struct!(PoliticalRuntimeScalars { sample_hour: PacketHour, river_small: Option<i64>,
    river_large: Option<i64>, night: Option<i64>, fort: Option<i64>,
    move_strength_threshold: Option<i64>, move_organisation_threshold: Option<i64> });
opaque_value!(PoliticalRuntimeScalars);
