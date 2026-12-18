use engine_allocation as allocation;
use replay_rows::codec::{Decoder, invalid_static as invalid, put_varint};
use replay_rows::display::{Rounding, Step};
use replay_rows::rows::*;
use replay_rows::value::Value;
use replay_rows::{row_codec, typed_codec, value_struct};
use std::io;

mod base;
pub use base::*;
mod naval_accidents;
pub use naval_accidents::*;
mod naval_management;
pub use naval_management::*;
mod naval_mines;
pub use naval_mines::*;
mod naval_mission_rows;
pub use naval_mission_rows::*;
mod naval_patrol;
pub use naval_patrol::*;
mod reserved_split;
pub use reserved_split::*;
mod transport_air;
pub use transport_air::*;
mod transport_air_normalization;
pub use transport_air_normalization::*;
mod transport_mission_inputs;
pub use transport_mission_inputs::*;
mod transport_risk_ships;
pub use transport_risk_ships::*;
mod transport_spotting_context;
pub use transport_spotting_context::*;

#[doc(hidden)]
pub mod ops {
    use super::*;
    replay_rows::row_ops! {
        Fleets => FleetRow,
        TaskForces => TaskForceRow,
        Ships => ShipRow,
        NavalCombats => NavalCombatRow,
        NavalCombatParticipants => NavalCombatParticipantRow,
        NavalMissionTaskForces => NavalMissionTaskForceRow,
        NavalMissionLedgers => NavalMissionLedgerRow,
        NavalMissionCountries => NavalMissionCountryRow,
        NavalMissionCommanders => NavalMissionCommanderRow,
        ReservedNearestNavies => ReservedNearestNavyRow,
        ReservedNearestBases => ReservedNearestBaseRow,
        TransportNavies => TransportNavyRow,
        TransportLedgers => TransportLedgerRow,
        TransportReceivers => TransportReceiverRow,
        TransportSearchRegions => TransportSearchRegionRow,
        TransportSpottingOwners => TransportSpottingOwnerRow,
        TransportSpottingRegions => TransportSpottingRegionRow,
        TransportAirRoots => TransportAirRootRow,
        TransportAirRegions => TransportAirRegionRow,
        TransportRiskShips => TransportRiskShipsRow,
        NavalRepairCountries => NavalRepairCountryRow,
        NavalRepairFleets => NavalRepairFleetRow,
        NavalRepairTaskForces => NavalRepairTaskForceRow,
        NavalTaskForceComposition => NavalTaskForceCompositionRow,
        NavalRepairBases => NavalRepairBaseRow,
        NavalRepairQueue => NavalRepairQueueRow,
        NavalRefitShips => NavalRefitShipRow,
        NavalRefitProgress => NavalRefitProgressRow,
        NavalRepairChildren => NavalRepairChildRow,
        NavalRegionalMines => NavalRegionalMineRow,
        NavalAccidentReports => NavalAccidentReportRow,
        NavalDominanceTaskForceRanges => NavalMissionTaskForceRow,
        NavalPatrolMissionInputs => NavalPatrolMissionInputRow,
    }
}
