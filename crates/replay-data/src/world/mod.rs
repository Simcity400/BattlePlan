use engine_allocation as allocation;
use crate::kit::codec::{Decoder, invalid_static as invalid, put_varint};
use crate::kit::rows::*;
use crate::{row_codec, typed_codec, value_struct};
use std::io;

pub use crate::kit::day_night;
pub use crate::kit::rows::{
    AttackStats, AttackTerrain, CommanderAttackInputs, CommanderAttackStats, CommanderMovementStats,
    ControllerAreaNode, CountryAttackInputs, CountryAttackModifiers, CountryMovementModifiers,
    DivisionAttackInputs, DivisionAttackStats, DivisionMovementStats, NavalModifierKeyTree,
    NavalModifierTreeRow, NavalModifierTreeSampleRow, OrderedEnemyInputs, OrdersGroupAttackInputs,
    PoliticalRuntimeScalars, ProvinceAttackInputs, RailwayBuildingHealth, RailwayBuildingState,
    RailwaySelectionInputs, RegionCombatWeather, UnitCombatReference, UnitCombatReferences,
    WeatherRegionAttackInputs, attack_terrain, check_unit_combat_references,
};
mod base;
pub use base::*;
mod fresh_eta;
pub use fresh_eta::*;
mod modifier_breakdown_rows;
pub use modifier_breakdown_rows::*;

#[doc(hidden)]
pub mod ops {
    use super::*;
    crate::row_ops! {
        Clock => ClockRow,
        Campaign => CampaignRow,
        Countries => CountryRow,
        CountryLinks => CountryLinkRow,
        Provinces => ProvinceRow,
        States => StateRow,
        WarRelations => WarRelationRow,
        Factions => FactionRow,
        FactionMembers => FactionMemberRow,
        Players => PlayerRow,
        HumanControllers => HumanControllerRow,
        ReserveModifierBreakdowns => ReserveModifierBreakdownRow,
        PowerBalanceModifierBreakdowns => PowerBalanceModifierBreakdownRow,
        NavalModifierBreakdowns => NavalModifierBreakdownRow,
        AttritionModifierBreakdowns => AttritionModifierBreakdownRow,
        NavalModifierTrees => NavalModifierTreeRow,
        NavalModifierTreeSamples => NavalModifierTreeSampleRow,
        OwnerTransportSpeeds => OwnerTransportSpeedRow,
        ReserveModifierTrees => ReserveModifierTreeRow,
        MovementStateTerms => MovementStateTermRow,
        CoreSupplyAccess => CoreSupplyAccessRow,
        CountryUnitSpeedEntries => CountryUnitSpeedEntryRow,
        RiverRelations => RiverRelationRow,
        DivisionTransportSpeeds => OwnerTransportSpeedRow,
    }
}
