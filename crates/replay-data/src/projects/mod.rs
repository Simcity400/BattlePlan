use engine_allocation as allocation;
use crate::kit::codec::{Decoder, invalid_static as invalid, put_varint};
use crate::kit::rows::*;
use crate::typed_codec;
use crate::{opaque_value, value_struct};
use std::io;

mod raids_projects;
pub use raids_projects::*;

pub use schema::*;
mod schema;

#[doc(hidden)]
pub mod ops {
    use super::*;
    crate::row_ops! {
        ProjectPrograms => ProjectProgramRow,
        Projects => ProjectRow,
        ProjectHistory => ProjectHistoryRow,
        ProjectBreakthroughs => ProjectBreakthroughRow,
        Nukes => NukeRow,
        RaidCountries => RaidCountryRow,
        Raids => RaidRow,
        RaidTargets => RaidTargetRow,
        RaidTargetStatuses => RaidTargetStatusRow,
        RaidCooldowns => RaidCooldownRow,
        RaidPathDistances => RaidPathDistanceRow,
        RaidCountryInputs => RaidCountryInputRow,
        RaidAirSites => RaidAirSiteRow,
        AceRangeInputs => AceRangeInputRow,
        RaidPlayerAllowedTypes => RaidPlayerAllowedTypeRow,
        RaidSpeedInputs => RaidSpeedInputRow,
        RaidEquipment => RaidEquipmentRow,
        RaidFacilities => RaidFacilityRow,
        RaidAirScores => RaidAirScoreRow,
        RaidIntelInputs => RaidIntelInputRow,
        RaidTooltipOperands => RaidTooltipOperandRow,

    }
}
