use collector_workers::spool_phases::{HELPER, Phase, SPOOL};
use replay_data::{
    BranchId, Hour, rows::RowCodec, rows::TableId, rows::TableRows, rows::TableSchema, rows::tables,
};
use replay_frame::{frame::FrameEncoder, frame::FrameInput, frame::TableInput, frame::TableView};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

#[derive(Clone, Copy)]
pub(crate) struct Target {
    pub(crate) branch: BranchId,
    pub(crate) hour: Hour,
    pub(crate) restarting: bool,
}

pub(crate) const DENSE_RETRY_HOURS: i64 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Skipped,
    NoBaseline,
    Equal,
    Changes(usize),
    Kept,
    Dense,
    Deferred,
}

type Compare = fn(&FrameEncoder, Target, &mut TableInput, &mut Vec<usize>, &AtomicI64) -> Outcome;

macro_rules! compared_tables {
    ($($table:ident),+ $(,)?) => {
        pub(crate) const TABLES: [TableId; [$(stringify!($table)),+].len()] = [$(TableId::$table),+];
        const COMPARE: [Compare; TABLES.len()] = [$(compare::<tables::$table>),+];
    };
}

compared_tables!(
    VariantChanges,
    VariantBonusSnapshots,
    DesignCountryModifiers,
    DesignCountryTemplates,
    DesignObserverContext,
    DesignOrganisationLiveness,
    DivisionHistory,
    DivisionPanelSources,
    DivisionPanelStats,
    CombatLogGroups,
    CombatLogMonths,
    CombatLogManpower,
    CombatLogTemplates,
    CombatLogReferences,
    CombatLogBattles,
    CombatLogEnemyEquipment,
    CombatLogBattleSides,
    CombatLogBattleEquipment,
    CombatLogBattleModifiers,
    CombatLogBattleCountries,
    CombatLogObservers,
    NavalRepairCountries,
    NavalRepairFleets,
    NavalRepairTaskForces,
    NavalTaskForceComposition,
    NavalRepairBases,
    NavalRepairQueue,
    NavalRefitShips,
    NavalRefitProgress,
    NavalRepairChildren,
    CountryMarket,
    MarketContractTerms,
    LendLeaseAgreements,
    MarketEvents,
    WarParticipation,
    WarCapturedProvinces,
    WarLendLeaseHistories,
    DivisionStatus,
    DivisionModelInputs,
    CountryCounterInputs,
    ScriptVariables,
    ScriptVariableNames,
    ScriptVariableValues,
    AdvisorRoles,
    DivisionMovement,
    CharacterPortraits,
    Characters,
    WeatherProvinces,
    Provinces,
    ProvinceUnitOrder,
    ShipModels,
    NavalCombatShips,
    LandCombatDetails,
    RailCooldowns,
    UnitLeaderTraits,
    States,
    StateResistance,
    Fleets,
    ArmyOrderPlans,
    CharacterRoleTraits,
    LandCombatDivisions,
    DivisionTemplateIcons,
    CountryTemplateState,
    DivisionTemplates,
    CountryLocalSubunits,
    DivisionRetreatBans,
    OrdersGroupCounterInputs,
    CountryAppearance,
    AdvisorTokens,
    DivisionLandInputs,
    ActiveAbilities,
    ReservedCountryNaming,
    Factions,
    FactionGoalStatus,
    FactionGoalEntries,
    FactionRules,
    FactionPrograms,
    FactionManpower,
    FactionUnlocks,
    FactionAccounts,
    FactionResearch,
    FactionMinimumUpgrades,
    FactionDoctrine,
    FactionProjection,
    FactionResources,
    FactionVariables,
    FactionAdvisorModifiers,
    DoctrineFolders,
    DoctrineTracks,
    DoctrineLeaderMastery,
    DoctrineCostReductions,
    DoctrineMasteryGrants,
    DoctrineEquipmentBonuses,
    DoctrineCountries,
    WarRelations,
    LandCombatModifiers,
    LandCombatDivisionModifiers,
    ReserveModifierTrees,
    AirBaseRegistrations,
    ProvinceSupply,
    RelationLinks,
    UnitLeaders,
    NavalCombatDetails,
    WarOverviewCountries,
    CountryWargoals,
    WargoalTargets,
    WargoalJustifications,
    Divisions,
    ArmyOrders,
    TaskForceMissions,
    ActiveIdeas,
    DynamicModifiers,
    AirWingGameScoreStats,
    ProvinceBuildings,
    CountryGameScoreInputs,
    SliceReads,
    AirWings,
    CountryTacticUnlocks,
    PoliticalParties,
    CountryResources,
    Ships,
    TaskForceCounterInputs,
    WingEquipment,
    StateBuildings,
    OrdersGroupPlans,
    CountryLinks,
    GlobalSavedEventTargets,
    Fronts,
    EquipmentDestruction,
    Countries,
    AirMissionInputs,
    AirDailyRoster,
    NavalCombatResultDetails,
    OrdersGroups,
    TaskForceMapMotion,
    LandCombatProgress,
    RaidTargetStatuses,
    Raids,
    AirSortieSpecialBases,
    CountryFactories,
    CharacterOperatives,
    PoliticsCaptureCoverage,
    CountryCharacters,
    NavalMissionLedgers,
    OrdersGroupMembers,
    DivisionEquipmentDeletions,
    BuildingBombingDamage,
    CombatEngagementRefreshes,
    LandCombatEdges,
    LandDivisionDamage,
    NuclearStrikes,
    RaidPlayerAllowedTypes,
    CountryExperienceGains,
    WarOwnedRelations,
    LandCombats,
    PowerBalanceOverrides,
    NavalResults,
    StationedUnits,
    TheatreAreas,
    HiredAdvisors,
    LandCombatSides,
    AirNavalPatrolCombats,
    RaidTooltipOperands,
    Autonomy,
    RaidCountries,
    ArmyIconInputs,
    CountryWars,
    AirReferenceWitnesses,
    AirGroundCrews,
    AirTransferInputs,
    RaidAirScores,
    FleetCounterInputs,
    AirBases,
    RailEdges,
    RadarCoverage,
    NavalBases,
    RailwayGunCounterInputs,
    OwnerTransportSpeeds,
    MovementStateTerms,
    CoreSupplyAccess,
    CountryUnitSpeedEntries,
    RiverRelations,
    DivisionTransportSpeeds,
    CountryCommandPower,
    DivisionCensus,
    PowerBalanceMembers,
    IntelligenceAgencies,
    OperativeMissions,
    StrategicOperatives,
    AgencyOperationBuffers,
    PropagandaEfforts,
    IntelContributions,
    IntelSources,
    IntelNetworkAuxiliaries,
    ResourceOrigins,
    ResourceRights,
    CountryOilFactors,
    StateTemporaryResources,
    ConvoyClients,
    RegionalConvoyEfficiency,
    Operations,
    OperationAssignments,
    SimulationFeatures,
    Politics,
    StateFlags,
    NavalMissionTaskForces,
    StateVisibility,
    FactionTheatres,
    InvasionPreparations,
    PartyLeaders,
    LandCombatResults,
    LandCombatResultObservers,
    TaskForces,
    ResourceExchanges,
    CountryLeaderRoles,
    ScriptFlags,
    WeatherRegions,
    LeaderPortraits,
    AirSortieBaseCountries,
    CountryPowerChanges,
    PeaceBids,
    Campaign,
    FactionMembers,
    Players,
    HumanControllers,
    NavalCombats,
    NavalCombatParticipants,
    PowerBalances,
    PowerBalanceRanges,
    Capitulation,
    Subjects,
    Cryptology,
    LandTheatres,
    NavalResultMembers,
    NavalResultCountries,
    Nukes,
    VolunteerHosts,
    UnitIntel,
    ArmyGroupMembers,
    Scientists,
    ScientistSkills,
    LeaderPortraitPaths,
    RaidTargets,
    CountryVisibility,
    NewDivisionEquipment,
    SentVolunteers,
    RaidCooldowns,
    RaidPathDistances,
    BorderConflicts,
    RaidSpeedInputs,
    RaidEquipment,
    CountryCivilWars,
    FactionAdvisors,
    AirRegionalMissions,
    AirRegionCombat,
    NavalRegionalMines,
    NavalDominanceTaskForceRanges,
    NavalPatrolMissionInputs,
    NavalAccidentReports,
    AirSortieModifiers,
    LocalPlayer,
    LandUnitOrder,
    RaidFacilities,
    RaidIntelInputs,
    FloatingHarborDeployments,
    FacilityMapFlags,
    BattleSounds,
    CountryRetiredCharacters,
    NavalProvinceCombats,
    NavalCombatTransfers,
    NavalTransferUnits,
    NavalCombatAirBaseWingHandles,
    NavalModifierTrees,
    NavalModifierTreeSamples,
    PowerBalanceModifierBreakdowns,
    CombatLogState,
    TimedIdeas,
    GameScoreMultipliers,
    AgencyUpgradeLevels,
    OperationCompletions,
    GovernmentChanges,
    WarRelationGoals,
    WarNameRules,
    PeaceSettlements,
    DestroyedDivisions,
    LandEventCoverage,
    NavalResultSources,
    AirLossEvents,
    EventFeedHistory,
    ProvinceNames,
    StockpileArchetypes,
    RaidCountryInputs,
    AceRangeInputs,
    ResourceDefinitions,
    NavalRegionAccess,
    ThreatSources,
    ThreatCountryAggregates,
    WorldTension,
);

pub(crate) struct Counters {
    dense_at: [AtomicI64; TABLES.len()],
}

impl Default for Counters {
    fn default() -> Self {
        Self {
            dense_at: [const { AtomicI64::new(i64::MIN) }; TABLES.len()],
        }
    }
}

pub(crate) fn compare_frame(
    encoder: &FrameEncoder,
    target: Target,
    source: &mut FrameInput,
    helpers: Option<collector_workers::spool_helper::Helpers<'_>>,
    counters: &Counters,
) {
    if target.restarting {
        return;
    }
    let mut active = [0_usize; TABLES.len()];
    let mut active_len = 0;
    for (index, table) in TABLES.iter().enumerate() {
        if matches!(
            source.tables[table.index()],
            TableInput::Sampled(TableView::Complete(_))
        ) {
            active[active_len] = index;
            active_len += 1;
        }
    }
    if active_len == 0 {
        return;
    }
    let active = &active[..active_len];
    struct SharedTables(*mut [TableInput; replay_data::rows::TableId::ALL.len()]);
    impl SharedTables {
        fn ptr(&self, table_slot: usize) -> *mut TableInput {
            self.0.cast::<TableInput>().wrapping_add(table_slot)
        }
    }
    // SAFETY: each worker claims a unique index in `active` via `next.fetch_add(1)`, and
    // `TABLES` entries map to distinct `TableId::index()` slots, so workers touch disjoint slots.
    unsafe impl Sync for SharedTables {}
    let shared = SharedTables(std::ptr::from_mut(&mut source.tables));
    let next = AtomicUsize::new(0);
    let work = || {
        let mut indices = Vec::new();
        loop {
            let slot = next.fetch_add(1, Ordering::Relaxed);
            let Some(&index) = active.get(slot) else {
                break;
            };
            if collector_memory::terminal::failed() {
                break;
            }
            let table_slot = TABLES[index].index();
            // SAFETY: `slot` is uniquely claimed by this thread and every `TABLES[index]` has a
            // unique `table_slot`, so no other thread accesses `tables[table_slot]`.
            let input = unsafe { &mut *shared.ptr(table_slot) };
            let _outcome = COMPARE[index](
                encoder,
                target,
                input,
                &mut indices,
                &counters.dense_at[index],
            );
        }
    };
    let span =
    // SAFETY: This worker records phases on the counters assigned to its spool role.
    unsafe { SPOOL.span(Phase::Compare) };
    match helpers.filter(|_| active_len > 1) {
        Some(helpers) => {
            let context = collector_memory::terminal::context();
            let job = || {
                let _phase =
                    collector_memory::terminal::enter(collector_memory::terminal::Phase::Spool);
                collector_memory::terminal::set_context(context);
                let _span =
                // SAFETY: This worker records phases on the counters assigned to its spool role.
                unsafe { HELPER.span(Phase::Compare) };
                work();
            };
            // SAFETY: The spool owns this conversion round and uses no helper in a competing
            // round.
            unsafe {
                helpers.join_each(&job, || {
                    work();
                    span.switch(Phase::HelperWait)
                })
            }
            .finish();
        }
        None => {
            work();
            span.finish();
        }
    }
}

fn compare<T: TableSchema>(
    encoder: &FrameEncoder,
    target: Target,
    input: &mut TableInput,
    indices: &mut Vec<usize>,
    dense_at: &AtomicI64,
) -> Outcome {
    let TableInput::Sampled(TableView::Complete(rows)) = &*input else {
        return Outcome::Skipped;
    };
    let Some(current) = rows.rows::<T>() else {
        return Outcome::Skipped;
    };
    let Some((token, baseline)) =
        encoder.comparison_baseline::<T>(target.branch, target.hour, target.restarting)
    else {
        return Outcome::NoBaseline;
    };
    let since_dense = i64::from(target.hour).saturating_sub(dense_at.load(Ordering::Relaxed));
    if (0..DENSE_RETRY_HOURS).contains(&since_dense) {
        return Outcome::Deferred;
    }
    if current.len() != baseline.len() {
        return Outcome::Kept;
    }
    let dense = current.len() / 4 * 3 + current.len() % 4 * 3 / 4;
    indices.clear();
    for (index, (row, previous)) in current.iter().zip(baseline).enumerate() {
        if row == previous {
            continue;
        }
        if row.key() != previous.key() {
            return Outcome::Kept;
        }
        if indices.len() == dense {
            dense_at.store(i64::from(target.hour), Ordering::Relaxed);
            return Outcome::Dense;
        }
        if indices.len() == indices.capacity()
            && engine_allocation::reserve(indices, 1).is_err()
        {
            return Outcome::Kept;
        }
        indices.push(index);
    }
    if indices.is_empty() {
        *input = TableInput::ComparedEqual(token);
        return Outcome::Equal;
    }
    if !token.allows_row_updates() {
        return Outcome::Kept;
    }
    let (Ok(mut owned), Ok(mut changed)) = (
        engine_allocation::vec::<usize>(indices.len()),
        engine_allocation::vec::<T::Row>(indices.len()),
    ) else {
        return Outcome::Kept;
    };
    owned.extend_from_slice(indices);
    let TableInput::Sampled(TableView::Complete(rows)) = std::mem::replace(
        input,
        TableInput::Sampled(TableView::Unavailable {
            reason: String::new(),
        }),
    ) else {
        unreachable!("checked complete above");
    };
    let Ok(all) = T::take(rows) else {
        unreachable!("typed above");
    };
    let mut wanted = owned.iter().copied().peekable();
    for (index, row) in all.into_iter().enumerate() {
        if wanted.peek() == Some(&index) {
            wanted.next();
            changed.push(row);
        }
    }
    let count = changed.len();
    *input = TableInput::ComparedChanges {
        token,
        indices: owned,
        rows: TableRows::from_rows::<T>(changed),
    };
    Outcome::Changes(count)
}
