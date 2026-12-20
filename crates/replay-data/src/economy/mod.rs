use engine_allocation as allocation;
use crate::kit::codec::{Decoder, invalid_static as invalid, put_varint};
use crate::kit::rows::*;
use crate::typed_codec;
use crate::kit::value::Value;
use crate::{opaque_value, value_struct};
use std::io;

mod combat_log;
pub use combat_log::*;
pub mod observer_projection;
mod economy_construction;
pub use economy_construction::*;
mod equipment_destruction;
pub use equipment_destruction::*;
mod fuel_demand;
pub use fuel_demand::*;
mod industrial_organisations;
pub use industrial_organisations::*;
mod market;
pub use market::*;
pub mod market_events;
mod production_modifier_rows;
pub use production_modifier_rows::*;
#[cfg(test)]
mod ranges_tests;

pub use schema::*;
mod schema;

#[doc(hidden)]
pub mod ops {
    use super::*;
    crate::row_ops! {
        ResourceOrigins => ResourceOriginRow,
        ResourceRights => ResourceRightRow,
        CountryOilFactors => CountryOilFactorRow,
        StateTemporaryResources => StateTemporaryResourceRow,
        ConvoyClients => ConvoyClientRow,
        TradeRoutes => TradeRouteRow,
        RegionalConvoyEfficiency => RegionalConvoyEfficiencyRow,
        StrategicRegionWeights => StrategicRegionWeightRow,
        IndustrialOrganisationDetails => IndustrialOrganisationDetailsRow,
        IndustrialOrganisationPolicies => IndustrialOrganisationPoliciesRow,
        VariantBonusSnapshots => VariantBonusSnapshotRow,
        DesignObserverContext => DesignObserverContextRow,
        CountryMarket => CountryMarketRow,
        MarketContractTerms => MarketContractTermsRow,
        LendLeaseAgreements => LendLeaseAgreementRow,
        MarketEvents => MarketEventRow,
        CountryUnitBonuses => CountryUnitBonusRow,
        ProductionLines => ProductionLineRow,
        Stockpiles => StockpileRow,
        DivisionEquipment => DivisionEquipmentRow,
        VariantModules => VariantModuleRow,
        VariantStats => VariantStatsRow,
        VariantUpgrades => VariantUpgradeRow,
        ArmyUpgradeGroups => ArmyUpgradeGroupRow,
        ArmyUpgradeRequests => ArmyUpgradeRequestRow,
        ArmyUpgradeDeliveries => ArmyUpgradeDeliveryRow,
        ArmyUpgradeProduced => ArmyUpgradeProducedRow,
        ResourceDefinitions => ResourceDefinitionRow,
        CountryResources => CountryResourceRow,
        ResourceExchanges => ResourceExchangeRow,
        PurchaseContracts => PurchaseContractRow,
        StateBuildings => BuildingRow,
        ProvinceBuildings => BuildingRow,
        StateBaseResources => StateBaseResourceRow,
        BuildingConstruction => BuildingConstructionRow,
        RailwayConstruction => RailwayConstructionRow,
        ProductionLicenses => ProductionLicenseRow,
        DeploymentConveyors => DeploymentConveyorRow,
        DeploymentLines => DeploymentLineRow,
        DeploymentManpower => DeploymentManpowerRow,
        DeploymentEquipment => DeploymentEquipmentRow,
        ProductionLicenseRecords => ProductionLicenseRecordRow,
        CountryLocalSubunits => CountryLocalSubunitRow,
        SubunitDesigns => SubunitDesignRow,
        AvailableEquipmentVariants => AvailableEquipmentVariantRow,
        CountryEquipmentModules => CountryEquipmentModuleRow,
        NewDivisionEquipment => DivisionEquipmentRow,
        CountryFuelConsumers => CountryFuelConsumerRow,
        StockpileArchetypes => StockpileArchetypeRow,
        StateResourceInputs => StateResourceInputRow,
        StateBuildingInputs => StateBuildingInputRow,
        StateResources => StateResourceRow,
        CountryBuildingResources => CountryBuildingResourceRow,
        CountryFactories => CountryFactoriesRow,
        LogisticsEquipment => LogisticsEquipmentRow,
        EquipmentAvailability => EquipmentAvailabilityRow,
        IndustrialOrganisations => IndustrialOrganisationRow,
        IndustrialOrganisationHistory => IndustrialOrganisationHistoryRow,
        ProductionLineOutput => ProductionLineOutputRow,
        CombatLogEquipment => CombatLogEquipmentRow,
        CombatLogState => CombatLogStateRow,
        LendLeaseEquipment => LendLeaseEquipmentRow,
        EquipmentDestruction => EquipmentDestructionRow,
        CountryProductionModifiers => CountryProductionModifiersRow,
        ProductionLineModifiers => ProductionLineModifiersRow,
        VariantDefinitions => VariantDefinitionRow,
        CountryFuel => CountryFuelRow,
        ConstructionLineOutput => ConstructionLineOutputRow,
        DivisionEquipmentDeletions => DivisionEquipmentDeletionRow,
        RocketProductionOutput => RocketProductionOutputRow,
        ProductionLineConversions => ProductionLineConversionRow,
        FuelDemandParts => FuelDemandPartRow,
        FuelAwardRecipients => FuelAwardRecipientRow,
        VariantChanges => VariantChangeRow,
        DesignCountryModifiers => DesignCountryModifierRow,
        DesignCountryTemplates => DesignCountryTemplatesRow,
        DesignOrganisationLiveness => DesignOrganisationLivenessRow,
        CombatLogGroups => CombatLogGroupRow,
        CombatLogMonths => CombatLogMonthRow,
        CombatLogManpower => CombatLogManpowerRow,
        CombatLogTemplates => CombatLogTemplateRow,
        CombatLogReferences => CombatLogReferenceRow,
        CombatLogBattles => CombatLogBattleRow,
        CombatLogEnemyEquipment => CombatLogEnemyEquipmentRow,
        CombatLogBattleSides => CombatLogBattleSideRow,
        CombatLogBattleEquipment => CombatLogBattleEquipmentRow,
        CombatLogBattleModifiers => CombatLogBattleModifierRow,
        CombatLogBattleCountries => CombatLogBattleCountryRow,
        CombatLogObservers => CombatLogObserverRow,
        LandCombatResultObservers => CombatLogObserverRow,
    }
}
