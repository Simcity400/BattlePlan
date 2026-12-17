use super::*;
pub(super) fn expected_tables(family: Family) -> &'static [TableId] {
    use TableId::*;
    match family {
        Family::Portrait
        | Family::CombatLogPrune
        | Family::Opinion
        | Family::Advisor
        | Family::Relation
        | Family::History
        | Family::Flags
        | Family::Buildings
        | Family::AdvisorPools
        | Family::PartyLeaders
        | Family::Variables
        | Family::Parties
        | Family::Wings
        | Family::Roster
        | Family::PoliticalStatus
        | Family::Rails
        | Family::Territory
        | Family::ArmyStats
        | Family::CountryInputs
        | Family::Missions
        | Family::Raid
        | Family::NavalTrees
        | Family::UnitLeaders
        | Family::Census
        | Family::OrdersGroups
        | Family::OrderMembership
        | Family::AirRecords
        | Family::LocalSubunits
        | Family::ShipModels
        | Family::ProvinceUnits
        | Family::ProvinceCombats
        | Family::AirBaseCarry
        | Family::Fuel
        | Family::PlayerCommands
        | Family::Propaganda => &[],
        Family::EquipmentDestruction => &[EquipmentDestruction, DivisionEquipmentDeletions],
        Family::Land => &[
            LandCombatResults,
            DestroyedDivisions,
            LandCombatEdges,
            LandCombatResultObservers,
            LandDivisionDamage,
        ],
        Family::Construction => &[ConstructionLineOutput],
        Family::LineOutput => &[ProductionLineOutput, RocketProductionOutput, ProductionLineConversions],
        Family::WorldInputs => &[
            DoctrineFolders,
            DoctrineTracks,
            DoctrineLeaderMastery,
            DoctrineCostReductions,
            DoctrineMasteryGrants,
            DoctrineEquipmentBonuses,
            DoctrineCountries,
        ],
        Family::Templates => &[
            DivisionTemplates,
            DivisionTemplateIcons,
            CountryTemplateState,
            OrdersGroupCounterInputs,
        ],
        Family::Experience => &[CountryExperienceGains],
        Family::OperationOutcomes => &[OperationCompletions],
        Family::Politics => &[
            CountryPowerDaily,
            CountryPowerChanges,
            CountryPowerDailyCosts,
            GovernmentChanges,
        ],
        Family::Logistics => &[LogisticsEquipment],
        Family::Peace => &[PeaceSettlements],
        Family::NavalResultSources => &[NavalResultSources],
        Family::AirLosses => &[AirLossEvents],
        Family::BuildingBombing => &[BuildingBombingDamage],
        Family::CombatEngagementRefreshes => &[CombatEngagementRefreshes],
        Family::NuclearStrikes => &[NuclearStrikes],
        Family::MapEvents => &[MapEvents],
        Family::EventFeed => &[EventFeedHistory],
        Family::IntelSources => &[IntelContributions, IntelSources],
        Family::NetworkAuxiliary => &[IntelNetworkAuxiliaries],
        Family::NavalManagement => &[
            NavalRepairCountries,
            NavalRepairFleets,
            NavalRepairTaskForces,
            NavalTaskForceComposition,
            NavalRepairBases,
            NavalRepairQueue,
            NavalRefitShips,
            NavalRefitProgress,
            NavalRepairChildren,
        ],
        Family::WarParticipation => &[
            WarParticipation,
            WarCapturedProvinces,
            WarLendLeaseHistories,
        ],
        Family::Designs => &[
            VariantChanges,
            DesignCountryModifiers,
            DesignCountryTemplates,
            DesignOrganisationLiveness,
        ],
        Family::FactionGoals => &[FactionGoalStatus, FactionGoalEntries],
        Family::FactionCompanions => &[
            FactionRules,
            FactionPrograms,
            FactionManpower,
            FactionUnlocks,
            FactionAccounts,
            FactionProjection,
            FactionResources,
            FactionAdvisorModifiers,
            FactionMinimumUpgrades,
            FactionDoctrine,
        ],
        Family::Market => &[MarketEvents],
        Family::Hourly | Family::CommandBatch | Family::WorldLifetime => &[],
    }
}


pub(crate) fn isolated(test: &str) -> bool {
    const CHILD: &str = "BATTLEPLAN_CONTAINMENT_REVIEW_TEST";
    if std::env::var_os(CHILD).is_some() {
        return true;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    false
}
pub(crate) fn reset_session() {
    collector_primitives::build_gate::record(true, None);
    reset_failures_for_test();
}

#[test]
fn template_rollback_failure_stays_fatal_with_fresh_read_fallback() {
    use replay_frame::frame::Metrics;
    if !isolated(
        "hook_failures::contract_tests::template_rollback_failure_stays_fatal_with_fresh_read_fallback",
    ) {
        return;
    }
    reset_session();
    let result =
        FamilyHooks::<collector_division_templates::template_changes::Hooks>::construct(0, || {
            collector_hooks::hook::installation::refused(
                collector_hooks::hook::installation::Kind::Rollback,
                None,
                "synthetic unsafe template rollback",
            );
            Err("synthetic template construction failure")
        });
    assert!(result.is_err());
    assert!(fatal_installation_error().is_some());
    assert!(
        !collector_division_templates::template_changes::Changes::fresh_only(
            &collector_division_templates::template_changes::Observer
        )
    );
    let mut input = FrameInput {
        branch: 1,
        hour: 1,
        metrics: Metrics::default(),
        tables: std::array::from_fn(|index| {
            TableView::Complete(replay_data::rows::TableRows::empty(TableId::ALL[index])).into()
        }),
    };
    assert!(apply(&mut input).is_err());
}

#[test]
fn peace_finalizer_refusal_keeps_independently_polled_bids() {
    if !isolated(
        "hook_failures::contract_tests::peace_finalizer_refusal_keeps_independently_polled_bids",
    ) {
        return;
    }
    reset_session();
    assert_eq!(Family::Peace.tables(), &collector_peace::tables::TABLES);
    assert_eq!(collector_peace::peace_bids::TABLES, [TableId::PeaceBids]);
    let mut source = replay_frame::frame::FrameInput {
        branch: 1,
        hour: 10,
        metrics: Default::default(),
        tables: std::array::from_fn(|index| {
            TableView::Complete(replay_data::rows::TableRows::empty(TableId::ALL[index])).into()
        }),
    };
    let bids = TableView::Complete(replay_data::rows::TableRows::PeaceBids(vec![
        replay_data::rows::PeaceSettlementRow {
            sequence: 7,
            conference: Some(9),
            hour: Some(10),
            winners: vec![23],
            ..Default::default()
        },
    ]));
    source.tables[TableId::PeaceBids.index()] = bids.clone().into();
    refuse(
        crate::hook_inventory::patches,
        Family::Peace,
        "publication",
        "finalizer refused",
    )
    .unwrap();
    apply(&mut source).unwrap();
    let replay_frame::frame::TableInput::Sampled(actual_bids) =
        &source.tables[TableId::PeaceBids.index()]
    else {
        panic!("bid payload was replaced");
    };
    assert_eq!(actual_bids, &bids);
    assert!(
        matches!(&source.tables[TableId::PeaceSettlements.index()], replay_frame::frame::TableInput::Sampled(TableView::Unavailable { reason }) if reason.contains("peace_settlements"))
    );
}
