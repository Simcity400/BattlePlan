use dataset::testing::plans;
use dataset::{Registration, Seed};
use proptest::test_runner::{Config, TestCaseError, TestError, TestRunner};

use crate::shapes::{SHAPES, check, cuts};

fn registration(name: &str) -> Registration {
    catalogue::datasets().find(|r| r.name() == name).unwrap_or_else(|| panic!("{name} is not in the catalogue"))
}

fn cases() -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(32)
}

fn run(name: &str) {
    let registration = registration(name);
    let descriptor = registration.descriptor();
    let instance = descriptor.instance(descriptor.defaults());
    let mut runner = TestRunner::new(Config { cases: cases(), failure_persistence: None, ..Config::default() });
    let result = runner.run(&(plans(), cuts()), |(plan, (cuts, slice))| {
        check(&plan.write(), registration, &instance, &cuts, slice).map(drop).map_err(TestCaseError::fail)
    });
    match result {
        Ok(()) => {}
        Err(TestError::Fail(why, (plan, input))) => panic!("{why}\nminimal plan {plan:?}\nminimal cuts {input:?}"),
        Err(TestError::Abort(why)) => panic!("{why}"),
    }
}

#[test]
fn every_carried_registration_has_one_declared_shape() {
    let carried: Vec<&str> = catalogue::datasets().filter(|r| r.seed() != Seed::HourBefore).map(Registration::name).collect();
    let mut missing: Vec<&str> = carried.iter().copied().filter(|name| !SHAPES.iter().any(|(n, ..)| n == name)).collect();
    missing.sort_unstable();
    assert!(missing.is_empty(), "carried registrations with no declared shape: {missing:?}");
    let stray: Vec<&str> = SHAPES.iter().map(|(n, ..)| *n).filter(|n| !carried.contains(n)).collect();
    assert!(stray.is_empty(), "declared shapes for registrations that are not carried: {stray:?}");
    assert_eq!(SHAPES.len(), carried.len());
}

macro_rules! shapes {
    ($($test:ident: $name:literal),* $(,)?) => {
        $(
            #[test]
            fn $test() {
                run($name);
            }
        )*
    };
}

shapes! {
    a_recorded_shape_assembles_wars_casualty_totals: "wars.casualty-totals",
    a_recorded_shape_assembles_wars_casualty_pairs: "wars.casualty-pairs",
    a_recorded_shape_assembles_wars_casualty_breakdown: "wars.casualty-breakdown",
    a_recorded_shape_assembles_wars_contributions: "wars.contributions",
    a_recorded_shape_assembles_wars_faction_names: "wars.faction-names",
    a_recorded_shape_assembles_wars_territory_transfers: "wars.territory-transfers",
    a_recorded_shape_assembles_wars_war_labels: "wars.war-labels",
    a_recorded_shape_assembles_land_division_choices: "land.division-choices",
    a_recorded_shape_assembles_land_leader_choices: "land.leader-choices",
    a_recorded_shape_assembles_land_leader_career: "land.leader-career",
    a_recorded_shape_assembles_land_leader_commands: "land.leader-commands",
    a_recorded_shape_assembles_land_leader_command_names: "land.leader-command-names",
    a_recorded_shape_assembles_land_service_record: "land.service-record",
    a_recorded_shape_assembles_land_losses_month_totals: "land.losses-month-totals",
    a_recorded_shape_assembles_land_equipment_losses_months: "land.equipment-losses-months",
    a_recorded_shape_assembles_intelligence_raids: "intelligence.raids",
    a_recorded_shape_assembles_air_aces: "air.aces",
    a_recorded_shape_assembles_air_bombing: "air.bombing",
    a_recorded_shape_assembles_naval_losses: "naval.losses",
    a_recorded_shape_assembles_naval_sunk_classes: "naval.sunk-classes",
    a_recorded_shape_assembles_players_apm: "players.apm",
    a_recorded_shape_assembles_players_clock: "players.clock",
    a_recorded_shape_assembles_politics_focus: "politics.focus",
    a_recorded_shape_assembles_politics_idea_names: "politics.idea-names",
    a_recorded_shape_assembles_politics_active_ideas: "politics.active-ideas",
    a_recorded_shape_assembles_politics_power_spending: "politics.power-spending",
    a_recorded_shape_assembles_production_losses: "production.losses",
    a_recorded_shape_assembles_production_repairs: "production.repairs",
    a_recorded_shape_assembles_research_technologies: "research.technologies",
    a_recorded_shape_assembles_research_projects: "research.projects",
    a_recorded_shape_assembles_research_project_names: "research.project-names",
    a_recorded_shape_assembles_wars_faction_rules: "wars.faction-rules",
    a_recorded_shape_assembles_wars_participants: "wars.participants",
    a_recorded_shape_assembles_economy_market_ledger: "economy.market-ledger",
    a_recorded_shape_assembles_intelligence_operations_log: "intelligence.operations-log",
    a_recorded_shape_assembles_intelligence_raid_log: "intelligence.raid-log",
    a_recorded_shape_assembles_land_battles_log: "land.battles-log",
    a_recorded_shape_assembles_land_battle_links: "land.battle-links",
    a_recorded_shape_assembles_land_battle_details: "land.battle-details",
    a_recorded_shape_assembles_naval_battles_log: "naval.battles-log",
    a_recorded_shape_assembles_naval_battle_links: "naval.battle-links",
    a_recorded_shape_assembles_naval_battle_details: "naval.battle-details",
    a_recorded_shape_assembles_naval_sinkings_log: "naval.sinkings-log",
    a_recorded_shape_assembles_politics_feed: "politics.feed",
    a_recorded_shape_assembles_politics_decisions: "politics.decisions",
    a_recorded_shape_assembles_politics_event_choices: "politics.event-choices",
    a_recorded_shape_assembles_production_construction_log: "production.construction-log",
    a_recorded_shape_assembles_production_spending_months: "production.spending-months",
    a_recorded_shape_assembles_production_spending_month_totals: "production.spending-month-totals",
    a_recorded_shape_assembles_production_produced: "production.produced",
    a_recorded_shape_assembles_world_threat_events: "world.threat-events",
}
