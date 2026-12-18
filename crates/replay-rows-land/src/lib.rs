use engine_allocation as allocation;
use replay_rows::codec::{Decoder, invalid_static as invalid, put_varint};
use replay_rows::display::{Rounding, Step};
use replay_rows::rows::*;
use replay_rows::value::Value;
use replay_rows::{opaque_value, row_codec, typed_codec, value_struct};
use std::io;

pub use replay_rows::rows::{
    DivisionTemplateRow, HqDeployment, HqEquipment, HqRequirement, TemplateCell, TemplateGrid,
    TemplateGrids, TemplateHqContext, TemplateLayout, TemplateSettings, TemplateSubunit,
    UnitSupplyDemand, UnitSupplyInputs, UnitSupplyOrigin,
};
mod base;
pub use base::*;
mod combat_rows;
pub use combat_rows::*;
mod land_rows;
pub use land_rows::*;
mod movement;
pub use movement::*;
pub mod naval_trees;
mod unit_history;
pub use unit_history::*;

#[doc(hidden)]
pub mod ops {
    use super::*;
    replay_rows::row_ops! {
        Divisions => DivisionRow,
        LandCombats => LandCombatRow,
        ArmyOrders => ArmyOrderRow,
        PreferredTactics => PreferredTacticRow,
        CountryTacticUnlocks => CountryTacticUnlockRow,
        ProvinceSupply => ProvinceSupplyRow,
        HubMotorization => HubMotorizationRow,
        DisruptedSupply => DisruptedSupplyRow,
        ForeignHomebases => ForeignHomebaseRow,
        RailCooldowns => RailCooldownRow,
        RailEdges => RailEdgeRow,
        LandTheatres => LandTheatreRow,
        LandTheatreGroups => LandTheatreGroupRow,
        LandTheatreMembers => LandTheatreMemberRow,
        VolunteerHosts => VolunteerHostRow,
        TheatreAreas => TheatreAreaRow,
        StationedUnits => StationedUnitRow,
        OrdersGroups => OrdersGroupRow,
        OrdersGroupMembers => OrdersGroupMemberRow,
        ArmyGroupMembers => ArmyGroupMemberRow,
        LandCombatProgress => LandCombatProgressRow,
        DivisionTemplates => DivisionTemplateRow,
        DivisionMovement => DivisionMovementRow,
        DivisionStatus => DivisionStatusRow,
        ArmyOrderPlans => ArmyOrderPlanRow,
        OrdersGroupPlans => OrdersGroupPlanRow,
        Fronts => FrontRow,
        SupplyNodes => SupplyNodeRow,
        TrainInventory => TrainInventoryRow,
        LandCombatDetails => LandCombatDetailsRow,
        LandCombatDivisions => LandCombatDivisionRow,
        LandCombatModifiers => LandCombatModifierRow,
        NavalCombatDetails => NavalCombatDetailsRow,
        NavalCombatShips => NavalCombatShipRow,
        NavalCombatResultDetails => NavalCombatResultDetailsRow,
        DivisionEtaInputs => DivisionEtaInputsRow,
        FactionTheatres => FactionTheatreRow,
        SentVolunteers => SentVolunteerRow,
        DivisionRetreatBans => DivisionRetreatBanRow,
        InvasionPreparations => InvasionPreparationRow,
        LandCombatSides => LandCombatSideRow,
        CombatEngagementRefreshes => CombatEngagementRefreshRow,
        NavalCombatAirBaseWingHandles => NavalCombatAirBaseWingHandlesRow,
        DivisionCensus => DivisionCensusRow,
        DivisionLandInputs => DivisionLandInputsRow,
        LandCombatResults => LandCombatResultsRow,
        DestroyedDivisions => DestroyedDivisionsRow,
        LandCombatEdges => LandCombatEdgesRow,
        LandDivisionDamage => LandDivisionDamageRow,
        LandEventCoverage => LandEventCoverageRow,
        LandCombatDivisionModifiers => LandCombatDivisionModifierRow,
        DivisionHistory => SharedDivisionHistoryRow,
        DivisionPanelSources => SharedDivisionPanelSourceRow,
        DivisionPanelStats => DivisionPanelStatsRow,
        CountryTemplateState => CountryTemplateStateRow,
        DivisionModelInputs => DivisionModelInputRow,
    }
}
