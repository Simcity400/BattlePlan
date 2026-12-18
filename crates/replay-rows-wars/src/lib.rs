use engine_allocation as allocation;
use replay_rows::codec::{Decoder, invalid_static as invalid, put_varint};
use replay_rows::rows::*;
use replay_rows::{opaque_value, row_codec, typed_codec, value_struct};
use std::io;

mod doctrines;
pub use doctrines::*;
mod faction_companions;
pub use faction_companions::*;
mod faction_goals;
pub use faction_goals::*;
mod game_score;
pub use game_score::*;
mod peace;
mod peace_rows;
pub use peace_rows::*;
mod war_overview;
pub use war_overview::*;
mod wargoals;
pub use wargoals::*;

#[doc(hidden)]
pub mod ops {
    use super::*;
    replay_rows::row_ops! {
        CountryGameScoreInputs => CountryGameScoreInputRow,
        AirWingGameScoreStats => AirWingGameScoreStatsRow,
        GameScoreMultipliers => GameScoreMultiplierRow,
        WarOwnedRelations => WarOwnedRelationRow,
        WarRelationGoals => WarRelationGoalRow,
        WarOverviewCountries => WarOverviewCountryRow,
        WarNameRules => WarNameRuleRow,
        PeaceSettlements => PeaceSettlementRow,
        PeaceBids => PeaceSettlementRow,
        CountryWargoals => CountryWargoalRow,
        WargoalTargets => WargoalTargetRow,
        WargoalJustifications => WargoalJustificationRow,
        DoctrineFolders => DoctrineFolderRow,
        DoctrineTracks => DoctrineTrackRow,
        DoctrineLeaderMastery => DoctrineLeaderMasteryRow,
        DoctrineCostReductions => DoctrineCostReductionRow,
        DoctrineMasteryGrants => DoctrineMasteryGrantRow,
        DoctrineEquipmentBonuses => DoctrineEquipmentBonusRow,
        DoctrineCountries => DoctrineCountryRow,
        FactionAccounts => FactionAccountRow,
        FactionResearch => FactionResearchRow,
        FactionMinimumUpgrades => FactionMinimumUpgradeRow,
        FactionDoctrine => FactionDoctrineRow,
        FactionProjection => FactionProjectionRow,
        FactionResources => FactionResourceRow,
        FactionGoalStatus => FactionGoalStatusRow,
        FactionGoalEntries => FactionGoalEntryRow,
        FactionRules => FactionRuleRow,
        FactionPrograms => FactionProgramRow,
        FactionManpower => FactionManpowerRow,
        FactionUnlocks => FactionUnlockRow,
        FactionVariables => FactionVariableRow,
        FactionAdvisorModifiers => FactionAdvisorModifierRow,
        WarParticipation => WarParticipationRow,
        WarCapturedProvinces => WarCapturedProvinceRow,
        WarLendLeaseHistories => WarLendLeaseHistoryRow,
    }
}
