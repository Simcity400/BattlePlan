use engine_allocation as allocation;
use replay_rows::codec::{Decoder, invalid_static as invalid, put_varint};
use replay_rows::rows::*;
use replay_rows::{row_codec, typed_codec, value_struct};
use std::io;

mod air;
pub use air::*;
mod air_ledger;
pub use air_ledger::*;
mod base;
pub use base::*;
mod carrier_air;
pub use carrier_air::*;

#[doc(hidden)]
pub mod ops {
    use super::*;
    replay_rows::row_ops! {
        AirWings => AirWingRow,
        WingEquipment => WingEquipmentRow,
        AirBases => AirBaseRow,
        WingCumulative => WingCumulativeRow,
        AirRegionHistory => AirRegionHistoryRow,
        AirRegionDamage => AirRegionDamageRow,
        AirAces => AirAceRow,
        AirStatistics => AirStatisticsRow,
        AirTheatres => AirTheatreRow,
        AirTheatreGroups => AirTheatreGroupRow,
        AirTheatreMembers => AirTheatreMemberRow,
        AirBaseRegistrations => AirBaseRegistrationRow,
        AirRegionalMissions => AirRegionalMissionRow,
        AirCountryRelations => AirCountryRelationRow,
        AirReferenceWitnesses => AirReferenceWitnessRow,
        AirMissionInputs => AirMissionInputRow,
        AirSortieBaseCountries => AirSortieBaseCountryRow,
        AirSortieModifiers => AirSortieModifierRow,
        AirSortieSpecialBases => AirSortieSpecialBaseRow,
        AirSortieModifierMetadata => AirSortieModifierMetadataRow,
        AirNavalPatrolCombats => AirNavalPatrolCombatRow,
        AirNavalPatrolHistories => AirNavalPatrolHistoryRow,
        AirLossEvents => AirLossEventRow,
        BuildingBombingDamage => BuildingBombingDamageRow,
        AirDailyRoster => AirDailyRosterRow,
        AirRegionCombat => AirRegionCombatRow,
        AirGroundCrews => AirGroundCrewRow,
        AirTransferInputs => AirTransferInputRow,
    }
}
