
use crate::rows::TableId;
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CaptureMode {
    Full,
    Map,
}

impl CaptureMode {
    pub const ALL: [Self; 2] = [Self::Full, Self::Map];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Map => "map",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.name() == name)
    }

    pub const fn byte(self) -> u8 {
        match self {
            Self::Full => 0,
            Self::Map => 1,
        }
    }

    pub fn from_byte(byte: u8) -> io::Result<Self> {
        match byte {
            0 => Ok(Self::Full),
            1 => Ok(Self::Map),
            _ if engine_allocation::capture_active() => Err(io::ErrorKind::InvalidData.into()),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unknown capture mode")),
        }
    }
}

impl std::fmt::Display for CaptureMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.name())
    }
}

pub const NOT_IN_SESSION: &str = "is not in this session of the recording";

pub const fn records(mode: CaptureMode, table: TableId) -> bool {
    match mode {
        CaptureMode::Full => !matches!(table, TableId::DivisionModelInputs),
        CaptureMode::Map => map_records(table),
    }
}

pub const fn omits(mode: CaptureMode) -> Option<&'static str> {
    match mode {
        CaptureMode::Full => None,
        CaptureMode::Map => Some(concat!(
            "division names, organisation and strength (counters and battle windows show none), ",
            "land counters' supply, attrition, dig-in and order glyphs, ",
            "division details, fog of war, supply, fronts and plans, raids, ",
            "some hover details, most map modes and every dashboard",
        )),
    }
}

pub fn omitted(mode: CaptureMode) -> impl Iterator<Item = TableId> {
    TableId::ALL
        .into_iter()
        .filter(move |table| !records(mode, *table))
}

const fn map_records(table: TableId) -> bool {
    use TableId::*;
    matches!(
        table,
        Campaign
            | Clock
            | Players
            | LocalPlayer
            | LandUnitOrder
            | HumanControllers
            | SimulationFeatures
            | LexicalTokens
            | Countries
            | CountryLinks
            | Provinces
            | States
            | StateFlags
            | CountryAppearance
            | ReservedCountryNaming
            | BorderConflicts
            | Divisions
            | DivisionCensus
            | ProvinceUnitOrder
            | DivisionMovement
            | ArmyIconInputs
            | Subjects
            | DivisionTemplateIcons
            | DivisionTemplates
            | CountryTemplateState
            | DivisionModelInputs
            | DivisionEquipment
            | NewDivisionEquipment
            | CountryLocalSubunits
            | VariantUpgrades
            | AvailableEquipmentVariants
            | Factions
            | ArmyOrders
            | ArmyOrderPlans
            | OrdersGroupPlans
            | OrdersGroupCounterInputs
            | ActiveAbilities
            | LeaderPortraits
            | LeaderPortraitPaths
            | CharacterPortraits
            | RailwayGunCounterInputs
            | RailCooldowns
            | FactionMembers
            | FactionTheatres
            | RelationLinks
            | WarRelations
            | CountryWars
            | VolunteerHosts
            | SentVolunteers
            | CountryCivilWars
            | LandCombats
            | LandCombatSides
            | CombatEngagementRefreshes
            | NavalCombats
            | NavalResults
            | NavalResultMembers
            | NavalResultCountries
            | NavalCombatResultDetails
            | AirBases
            | AirBaseRegistrations
            | AirWings
            | WingEquipment
            | VariantDefinitions
            | StateBuildings
            | ProvinceBuildings
            | StateBuildingInputs
            | AirRegionalMissions
            | AirReferenceWitnesses
            | AirMissionInputs
            | AirRegionCombat
            | AirGroundCrews
            | AirSortieBaseCountries
            | AirSortieModifiers
            | AirSortieSpecialBases
            | AirSortieModifierMetadata
            | RaidAirScores
            | RaidCountryInputs
            | AceRangeInputs
            | CountryCommandPower
            | RaidAirSites
            | NavalRegionalMines
            | AirCountryRelations
            | NavalAccidentReports
            | Capitulation
            | CountryIntel
            | AirDailyRoster
            | NuclearStrikes
            | MapEvents
            | AirNavalPatrolCombats
            | AirNavalPatrolHistories
            | AirTransferInputs
            | TradeRoutes
            | ConvoyClients
            | RegionalConvoyEfficiency
            | StrategicRegionWeights
            | ResourceExchanges
            | ResourceOrigins
            | NavalSupremacy
            | FacilityMapFlags
            | StateCores
            | RadarCoverage
            | TaskForceMapMotion
            | TaskForces
            | Ships
            | ShipModels
            | Fleets
            | TaskForceCounterInputs
            | FleetCounterInputs
            | NavalBases
            | NavalRepairBases
            | NavalRepairQueue
            | TaskForceMissions
            | NavalMissionLedgers
            | NavalMissionTaskForces
            | NavalMissionCountries
            | NavalMissionCommanders
            | SliceReads
            | CountryGameScoreInputs
            | WeatherProvinces
            | WeatherRegions
            | NavalProvinceCombats
            | NavalCombatTransfers
            | NavalTransferUnits
            | LandCombatDetails
            | LandCombatDivisions
            | LandCombatModifiers
            | LandCombatDivisionModifiers
            | ReserveModifierTrees
            | CountryTacticUnlocks
            | OrdersGroups
            | RelationTuples
            | NavalCombatDetails
            | NavalCombatShips
            | NavalCombatParticipants
            | NavalCombatAirBaseWingHandles
            | NavalModifierTrees
            | CountryCounterInputs
            | Politics
            | PoliticalParties
            | Autonomy
            | ProvinceNames
            | UnitLeaders
            | UnitLeaderTraits
            | Characters
            | CharacterRoleTraits
            | ModifierDefinitions
    )
}
