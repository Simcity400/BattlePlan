
use crate::rows::TableId;

pub const COMMANDER_PROGRESS_SLOT: u32 = 12;
pub const COMBAT_LOG_NUMERIC_SLOT: u32 = 6;
pub const DIVISION_STATUS_DAILY_SLOT: u32 = 18;

pub const STAGGER_PERIOD: i32 = 24;
pub const SKIPPED_REASON: &str = "staggered off-hours; carry forward";
pub const STAGGER_LIMITATION: &str =
    "refreshed on its scheduled slot; off-slot hours hold the last refresh";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cadence {
    Hourly,
    Daily(u32),
    Sliced,
    Static,
}

pub const fn slice_of(owner: u32) -> u32 {
    owner % STAGGER_PERIOD as u32
}

pub fn slice_active(owner: u32, hour: crate::Hour, force_full: bool) -> bool {
    force_full || slice_of(owner) == hour.rem_euclid(STAGGER_PERIOD) as u32
}

pub const fn cadence(table: TableId) -> Cadence {
    use Cadence::{Daily, Hourly, Sliced, Static};
    match table {
        TableId::FactionGoalStatus | TableId::FactionGoalEntries
        | TableId::FactionRules | TableId::FactionPrograms
        | TableId::FactionManpower | TableId::FactionUnlocks | TableId::FactionVariables | TableId::FactionAccounts | TableId::FactionResearch | TableId::FactionMinimumUpgrades | TableId::FactionDoctrine | TableId::FactionProjection | TableId::FactionResources | TableId::FactionAdvisorModifiers => Hourly,
        TableId::AirGroundCrews => Hourly,
        TableId::AirTransferInputs => Hourly,
        TableId::NavalAccidentReports => Hourly,
        TableId::NavalRegionalMines => Hourly,
        TableId::NavalDominanceTaskForceRanges => Hourly,
        TableId::NavalPatrolMissionInputs => Hourly,
        TableId::NavalResultSources => Hourly,
        TableId::CountryTemplateState => Hourly,
        TableId::CountryPowerDaily | TableId::CountryPowerDailyCosts => Daily(0),
        TableId::CountryPowerChanges | TableId::GovernmentChanges
        | TableId::PoliticsCaptureCoverage => Hourly,
        TableId::AgencyOperationBuffers | TableId::AgencyUpgradeLevels | TableId::OperationCompletions => Hourly,
        TableId::CountryFactories => Cadence::Hourly,
        TableId::CountryGameScoreInputs
        | TableId::AirWingGameScoreStats
        | TableId::GameScoreMultipliers => Hourly,
        TableId::AvailableAdvisors => Sliced,
        TableId::SupplyNodes | TableId::TrainInventory => Sliced,
        TableId::CountryExperienceGains => Hourly,
        TableId::EventFeedHistory => Hourly,
        TableId::PeaceSettlements | TableId::PeaceBids => Cadence::Hourly,
        TableId::DivisionCensus => Cadence::Hourly,
        TableId::NavalMissionLedgers | TableId::NavalMissionTaskForces => Hourly,
        TableId::ResearchInputs | TableId::ResearchAppliedBonuses | TableId::ResearchModifiers => {
            Sliced
        }
        TableId::RaidAirSites => Sliced,
        TableId::TradeRoutes => Sliced,
        TableId::StateCores => Sliced,
        TableId::StateBuildingInputs => Daily(14),
        TableId::StateResourceInputs
        | TableId::StateResources
        | TableId::StateDynamicModifiers
        | TableId::CountryBuildingResources => Sliced,
        TableId::ResearchTechnologies | TableId::TechnologyDefinitions => Sliced,
        TableId::AirCountryRelations | TableId::AirNavalPatrolHistories => Sliced,
        TableId::CountryStabilityInputs | TableId::CountryStabilityLines => Sliced,
        TableId::NavalMissionCountries | TableId::NavalMissionCommanders => Sliced,
        TableId::LexicalTokens | TableId::AirSortieModifierMetadata => Static,
        TableId::WarParticipation | TableId::WarCapturedProvinces | TableId::WarLendLeaseHistories | TableId::WarOwnedRelations | TableId::WarRelationGoals | TableId::WarOverviewCountries | TableId::WarNameRules
        | TableId::CountryWargoals | TableId::WargoalTargets | TableId::WargoalJustifications => Cadence::Hourly,
        TableId::ModifierDefinitions => Static,
        TableId::StrategicRegionWeights => Static,
        TableId::RelationOpinions | TableId::RelationTuples => Sliced,
        TableId::CombatLogEquipment => Sliced,
        TableId::UnitLeaderTraitExperience => Daily(COMMANDER_PROGRESS_SLOT),
        TableId::CountryIntel => Daily(0),
        TableId::LogisticsEquipment | TableId::EquipmentAvailability => Daily(0),
        TableId::NavalSupremacy => Daily(0),
        TableId::Projects | TableId::ProjectHistory => Sliced,
        TableId::ProjectPrograms | TableId::ProjectBreakthroughs | TableId::ScientistDaily => Daily(4),
        TableId::DivisionEquipment
        | TableId::ArmyUpgradeGroups
        | TableId::ArmyUpgradeRequests
        | TableId::ArmyUpgradeDeliveries
        | TableId::ArmyUpgradeProduced => Daily(2),
        TableId::StateBaseResources
        | TableId::BuildingConstruction
        | TableId::RailwayConstruction
        | TableId::ConstructionLineOutput
        | TableId::OccupationSettings
        | TableId::StateOccupationLaws
        | TableId::StateGarrisons
        | TableId::StateAssignedManpower
        | TableId::CountryOccupationReserveManpower
        | TableId::CountryCollaboration => Daily(3),
        TableId::AirStatistics => Daily(5),
        TableId::DecisionCounts | TableId::Decisions | TableId::DecisionRandomItems => Daily(6),
        TableId::ProductionLines
        | TableId::CountryProductionModifiers
        | TableId::ProductionLineModifiers
        | TableId::IndustrialOrganisations
        | TableId::IndustrialOrganisationHistory
        | TableId::IndustrialOrganisationDetails
        | TableId::IndustrialOrganisationPolicies
        | TableId::ProductionLineOutput
        | TableId::ProductionLineConversions
        | TableId::RocketProductionOutput
        | TableId::Stockpiles
        | TableId::ProductionLicenses
        | TableId::DeploymentConveyors
        | TableId::DeploymentLines
        | TableId::DeploymentManpower
        | TableId::DeploymentEquipment
        | TableId::ProductionLicenseRecords => Daily(8),
        TableId::ResourceDefinitions => Hourly,
        TableId::ResearchSlots => Daily(11),
        TableId::LandTheatreGroups
        | TableId::LandTheatreMembers
        | TableId::AirTheatres
        | TableId::AirTheatreGroups
        | TableId::AirTheatreMembers => Daily(13),
        TableId::IntelNetworks | TableId::IntelNetworkSummaries => Daily(0),
        TableId::OperativeMemberships
        | TableId::CapturedOperativeReferences
        | TableId::WingCumulative => Daily(16),
        TableId::PowerBalances
        | TableId::PowerBalanceMembers
        | TableId::PowerBalanceRanges
        | TableId::PowerBalanceOverrides => Cadence::Hourly,
        TableId::CountryFuel
        | TableId::CountryFuelConsumers
        | TableId::FuelDemandParts
        | TableId::FuelAwardRecipients
        | TableId::CountryExperience
        | TableId::HubMotorization
        | TableId::DisruptedSupply
        | TableId::ForeignHomebases
        | TableId::PurchaseContracts => Daily(17),
        TableId::PreferredTactics => Daily(18),
        TableId::ProvinceNames
        | TableId::NavalRegionAccess
        | TableId::WorldTension
        | TableId::ThreatSources
        | TableId::ThreatCountryAggregates
        | TableId::DynamicModifiers => Hourly,
        TableId::SunkShips => Daily(19),
        TableId::Focus | TableId::CompletedFocuses => Sliced,
        TableId::OperationTokens => Daily(20),
        TableId::IntelligenceAgencies => Cadence::Hourly,
        TableId::AirAces | TableId::PeaceConferences => Daily(21),
        TableId::IncomingDiplomaticActions
        | TableId::TechSharingGroups
        | TableId::TechSharingMembers
        | TableId::VariantDefinitions
        | TableId::VariantModules
        | TableId::VariantStats
        | TableId::VariantUpgrades
        | TableId::AvailableEquipmentVariants
        | TableId::CountryUnitBonuses
        | TableId::SubunitDesigns => Daily(22),
        TableId::SunkConvoys | TableId::LendLeaseEquipment => Daily(23),
        TableId::Operations | TableId::OperationAssignments => Hourly,
        TableId::SimulationFeatures => Cadence::Hourly,
        TableId::VariantChanges
        | TableId::VariantBonusSnapshots
        | TableId::DesignCountryModifiers
        | TableId::DesignCountryTemplates => Cadence::Hourly,
        TableId::DesignObserverContext | TableId::DesignOrganisationLiveness => Cadence::Hourly,
        TableId::LocalPlayer => Cadence::Hourly,
        TableId::Cryptology => Cadence::Hourly,
        TableId::GlobalSavedEventTargets => Cadence::Hourly,
        TableId::EquipmentDestruction => Cadence::Hourly,
        TableId::AirLossEvents | TableId::BuildingBombingDamage | TableId::AirDailyRoster => Cadence::Hourly,
        TableId::NuclearStrikes => Cadence::Hourly,
        TableId::MapEvents => Cadence::Hourly,
        TableId::PowerBalanceModifierBreakdowns => Cadence::Hourly,
        TableId::ScriptFlags
        | TableId::ScriptVariables
        | TableId::ScriptVariableNames
        | TableId::ScriptVariableValues
        | TableId::ActiveIdeas
        | TableId::TimedIdeas => {
            Cadence::Hourly
        }
        _ => Cadence::Hourly,
    }
}

pub const fn refresh_slot(table: TableId) -> Option<u32> {
    match cadence(table) {
        Cadence::Daily(slot) => Some(slot),
        Cadence::Hourly | Cadence::Sliced | Cadence::Static => None,
    }
}

pub const fn is_sliced(table: TableId) -> bool {
    matches!(cadence(table), Cadence::Sliced)
}

pub const fn is_staggered(table: TableId) -> bool {
    matches!(cadence(table), Cadence::Daily(_) | Cadence::Static)
}

pub fn is_refresh(table: TableId, hour: crate::Hour) -> bool {
    cadence(table).is_refresh(hour)
}

impl Cadence {
    pub fn is_refresh(self, hour: crate::Hour) -> bool {
        match self {
            Cadence::Hourly | Cadence::Sliced => true,
            Cadence::Daily(slot) => hour.rem_euclid(STAGGER_PERIOD) == slot as i32,
            Cadence::Static => false,
        }
    }
}

pub fn should_walk(table: TableId, hour: crate::Hour, force_full: bool) -> bool {
    !table.retired()
        && (force_full || is_refresh(table, hour))
}

pub fn retry_unavailable(table: TableId, reason: &str) -> bool {
    reason != SKIPPED_REASON && cadence(table) == Cadence::Static
}

#[derive(Clone, Default)]
pub struct Retries(Vec<TableId>);

impl Retries {
    pub fn after(unavailable: &[(TableId, &str)]) -> Self {
        let tables = unavailable
            .iter()
            .filter_map(|&(table, reason)| retry_unavailable(table, reason).then_some(table))
            .collect();
        Self(tables)
    }

    pub fn should_walk(&self, table: TableId, hour: crate::Hour, force_full: bool) -> bool {
        should_walk(table, hour, force_full || self.0.contains(&table))
    }
}

pub fn refresh_text(table: TableId) -> &'static str {
    cadence(table).refresh_text()
}

impl Cadence {
    pub fn refresh_text(self) -> &'static str {
        const DAILY: [&str; 24] = [
            "H%24==0", "H%24==1", "H%24==2", "H%24==3", "H%24==4", "H%24==5", "H%24==6", "H%24==7",
            "H%24==8", "H%24==9", "H%24==10", "H%24==11", "H%24==12", "H%24==13", "H%24==14",
            "H%24==15", "H%24==16", "H%24==17", "H%24==18", "H%24==19", "H%24==20", "H%24==21",
            "H%24==22", "H%24==23",
        ];
        match self {
            Cadence::Hourly => "hourly",
            Cadence::Sliced => "one owner slice per hour, merged into the held table",
            Cadence::Daily(slot) => DAILY[slot as usize],
            Cadence::Static => "static",
        }
    }
}

#[test]
fn a_failed_static_read_is_retried_without_refreshing_other_tables() {
    let failed = TableId::ModifierDefinitions;
    let held = TableId::StrategicRegionWeights;
    assert!(should_walk(failed, 1, true));
    let retry = Retries::after(&[
        (failed, "unreadable registry"),
        (held, SKIPPED_REASON),
        (TableId::CountryIntel, "unreadable country"),
    ]);
    assert!(retry.should_walk(failed, 2, false));
    assert!(!retry.should_walk(held, 2, false));
    assert!(!retry.should_walk(TableId::CountryIntel, 2, false));
    assert!(!Retries::after(&[]).should_walk(failed, 3, false));
}
