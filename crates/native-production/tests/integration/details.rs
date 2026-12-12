use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::testing::{Campaign, holder, recording, snapshot};
use replay_journal::synthetic::{Input, Sample};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use game_model::production_detail::{
    FACTORS, PURPOSE_NEW, PURPOSE_REFIT, ProducedMeasure, ProducedUnknown, evaluate_line_breakdown, evaluate_produced, modifier_keys, window_back,
};
use native_production::detail::{line_breakdown, produced};
use replay_data::rows::{
    CountryLinkRow, CountryProductionModifiersRow, IndustrialOrganisationRow, LexicalTokenRow, ModifierBreakdownNode, ProductionCountryTotalRow, ProductionCoverageRow, ProductionLineModifiersRow,
    ProductionLineRow, ProductionModifierTree, ProductionTotalRow, Recorded, RocketProductionOutputRow, TableId, TagNameRow, VariantDefinitionRow,
};
use timeline::Span;
use widget_data::model::Paint;
use widget_data::{Text, TextValue};

const KQA: u32 = 400;
const KQB: u32 = 401;

const CARBINE: u64 = 6101;
const REFIT_TANK: u64 = 6102;
const ROCKET: u64 = 6103;
const NO_TYPE_VAR: u64 = 6104;

const FOUNDRY: u64 = 8101;
const LINE_MIL: u64 = 9101;
const LINE_NAVAL: u64 = 9102;

const BASE_HOUR: i32 = 0;

const MODIFIER_KEYS: [u32; 11] = [
    modifier_keys::LINE_CHANGE_PRODUCTION_EFFICIENCY_FACTOR,
    modifier_keys::OUT_OF_POWER_IMPACT_FACTOR,
    modifier_keys::PRODUCTION_FACTORY_MAX_EFFICIENCY_FACTOR,
    modifier_keys::PRODUCTION_FACTORY_EFFICIENCY_GAIN_FACTOR,
    modifier_keys::PRODUCTION_FACTORY_START_EFFICIENCY_FACTOR,
    modifier_keys::INDUSTRIAL_CAPACITY_FACTORY,
    modifier_keys::INDUSTRIAL_CAPACITY_FACTORY_POWERED,
    modifier_keys::INDUSTRIAL_CAPACITY_DOCKYARD,
    modifier_keys::INDUSTRIAL_CAPACITY_DOCKYARD_POWERED,
    modifier_keys::EQUIPMENT_CONVERSION_SPEED,
    modifier_keys::REFIT_SPEED,
];

fn identities() -> Identities {
    let mut ids = Identities::default();
    ids.known(0, BASE_HOUR + 100);
    for (tag, name, index) in [("KQA", "Keqqa Federation", 0), ("KQB", "Keqqb League", 1)] {
        ids.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    ids
}

fn names() -> Names {
    let mut names = Names::default();
    names.insert("zq_carbine_arch", "Zeqq Carbines");
    names.insert("zq_tank_arch", "Zeqq Tanks");
    names.insert("zq_rocket_arch", "Zeqq Rockets");
    names.insert("zq_foundry_token", "Zeqq Iron Foundry");
    names.insert("zq_war_economy", "Zeqq War Economy");
    names.insert("zq_tool_tech", "Zeqq Tooling");
    names.insert("zq_dock_spirit", "Zeqq Shipwrights");
    names
}

fn facts() -> Facts {
    Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::default()), ..Facts::default() }
}

fn variant(id: u64, display_name: &str, archetype_token: u32) -> VariantDefinitionRow {
    VariantDefinitionRow { id, creator_link: KQA, display_name: display_name.as_bytes().to_vec(), archetype_token, ..VariantDefinitionRow::default() }
}

fn produced_campaign() -> Campaign {
    let tag_names = vec![TagNameRow { number: 0, tag: b"KQA".to_vec() }, TagNameRow { number: 1, tag: b"KQB".to_vec() }];
    let links = vec![CountryLinkRow { id: KQA, canonical_slot: 0 }, CountryLinkRow { id: KQB, canonical_slot: 1 }];
    let lexical = vec![
        LexicalTokenRow { token: 11, literal: b"zq_carbine_arch".to_vec() },
        LexicalTokenRow { token: 12, literal: b"zq_tank_arch".to_vec() },
        LexicalTokenRow { token: 13, literal: b"zq_rocket_arch".to_vec() },
    ];
    let defs = vec![
        variant(CARBINE, "Keqqa Carbine Mk 1", 11),
        variant(REFIT_TANK, "Keqqa Tank Mk 2", 12),
        variant(ROCKET, "Keqqa Rocket Mk 1", 13),
        variant(NO_TYPE_VAR, "Keqqa Prototype", 0),
    ];

    let holders_normal = vec![holder("KQA", 0, 0, KQA), holder("KQB", 1, 1, KQB)];
    let holders_swapped = vec![holder("KQA", 0, 1, KQA), holder("KQB", 1, 0, KQB)];

    let base_coverage = vec![
        ProductionCoverageRow { country: ProductionCoverageRow::RUN, source: ProductionCoverageRow::LINES, observation_since: Some(BASE_HOUR), units_unknown_from: None, spending_unknown_from: None, spending_reason: 0 },
        ProductionCoverageRow { country: ProductionCoverageRow::RUN, source: ProductionCoverageRow::ROCKET, observation_since: Some(BASE_HOUR), units_unknown_from: None, spending_unknown_from: None, spending_reason: 0 },
    ];

    let country_totals = vec![
        ProductionCountryTotalRow { country: KQA, units: 100, ..ProductionCountryTotalRow::default() },
        ProductionCountryTotalRow { country: KQB, units: 0, ..ProductionCountryTotalRow::default() },
    ];

    let totals_h0 = vec![
        ProductionTotalRow { country: KQA, variant: CARBINE, purpose: PURPOSE_NEW, units: 100, inexact_rows: 0, spent: Recorded::Value(50_000_000), spent_reason: 0, archetype: 11, ..ProductionTotalRow::default() },
        ProductionTotalRow { country: KQA, variant: REFIT_TANK, purpose: PURPOSE_REFIT, units: 10, inexact_rows: 0, spent: Recorded::Value(20_000_000), spent_reason: 0, archetype: 12, ..ProductionTotalRow::default() },
        ProductionTotalRow { country: KQA, variant: NO_TYPE_VAR, purpose: PURPOSE_NEW, units: 5, inexact_rows: 0, spent: Recorded::NotRecorded, spent_reason: 3, archetype: 0, ..ProductionTotalRow::default() },
    ];
    let totals_h24 = vec![
        ProductionTotalRow { country: KQA, variant: CARBINE, purpose: PURPOSE_NEW, units: 160, inexact_rows: 0, spent: Recorded::Value(80_000_000), spent_reason: 0, archetype: 11, ..ProductionTotalRow::default() },
        ProductionTotalRow { country: KQA, variant: REFIT_TANK, purpose: PURPOSE_REFIT, units: 14, inexact_rows: 0, spent: Recorded::Value(28_000_000), spent_reason: 0, archetype: 12, ..ProductionTotalRow::default() },
        ProductionTotalRow { country: KQA, variant: NO_TYPE_VAR, purpose: PURPOSE_NEW, units: 5, inexact_rows: 0, spent: Recorded::NotRecorded, spent_reason: 3, archetype: 0, ..ProductionTotalRow::default() },
    ];
    let rockets_h0 = vec![
        RocketProductionOutputRow { country: 0, variant: 0, since_hour: BASE_HOUR, exact: true, ticks: 1, units_exact: true, ..RocketProductionOutputRow::default() },
        RocketProductionOutputRow { country: KQA, variant: ROCKET, spent_raw: 10_000_000, since_hour: BASE_HOUR, exact: true, ticks: 2, units: 4, units_exact: true, deliveries: 2, ..RocketProductionOutputRow::default() },
    ];
    let rockets_h24 = vec![
        RocketProductionOutputRow { country: 0, variant: 0, since_hour: BASE_HOUR, exact: true, ticks: 2, units_exact: true, ..RocketProductionOutputRow::default() },
        RocketProductionOutputRow { country: KQA, variant: ROCKET, spent_raw: 15_000_000, since_hour: BASE_HOUR, exact: true, ticks: 3, units: 6, units_exact: true, deliveries: 3, ..RocketProductionOutputRow::default() },
    ];

    let recording = recording(1, |synthetic, ordinal| {
        let h = BASE_HOUR + ordinal as i32;
        let holders = if h >= BASE_HOUR + 25 { &holders_swapped } else { &holders_normal };
        let totals = if h >= BASE_HOUR + 24 { &totals_h24 } else { &totals_h0 };
        snapshot(synthetic, TableId::TagHolders, holders);
        snapshot(synthetic, TableId::TagNames, &tag_names);
        snapshot(synthetic, TableId::CountryLinks, &links);
        snapshot(synthetic, TableId::LexicalTokens, &lexical);
        snapshot(synthetic, TableId::VariantDefinitions, &defs);
        snapshot(synthetic, TableId::ProductionCountryTotals, &country_totals);
        snapshot(synthetic, TableId::ProductionTotals, totals);
        snapshot(synthetic, TableId::ProductionCoverage, &base_coverage);
        if h == BASE_HOUR + 26 {
            synthetic.table::<RocketProductionOutputRow>(TableId::RocketProductionOutput, Input::Unavailable { reason: "rocket output unavailable in test", read: false, sample: Sample::FromReadBit }).unwrap();
        } else if h >= BASE_HOUR + 24 {
            snapshot(synthetic, TableId::RocketProductionOutput, &rockets_h24);
        } else {
            snapshot(synthetic, TableId::RocketProductionOutput, &rockets_h0);
        }
    });
    Campaign { recording, stretches: vec![(0, BASE_HOUR, BASE_HOUR + 26)], span: Span::new(BASE_HOUR, BASE_HOUR + 26).unwrap(), facts: facts(), witnessed: BTreeMap::new() }
}

fn tree(key: u32, children: &[(&str, i64)]) -> ProductionModifierTree {
    let total: i64 = children.iter().map(|(_, v)| *v).sum();
    let mut nodes = vec![ModifierBreakdownNode { children: children.len() as u32, value: total, name: Vec::new() }];
    for &(name, value) in children {
        nodes.push(ModifierBreakdownNode { children: 0, value, name: name.as_bytes().to_vec() });
    }
    ProductionModifierTree { key, nodes, failure: Vec::new() }
}

fn country_modifiers() -> CountryProductionModifiersRow {
    let mut by_key: BTreeMap<u32, ProductionModifierTree> = BTreeMap::new();
    for key in MODIFIER_KEYS {
        by_key.insert(key, tree(key, &[]));
    }
    by_key.insert(modifier_keys::OUT_OF_POWER_IMPACT_FACTOR, tree(modifier_keys::OUT_OF_POWER_IMPACT_FACTOR, &[("zq_war_economy", -20_000)]));
    by_key.insert(modifier_keys::PRODUCTION_FACTORY_MAX_EFFICIENCY_FACTOR, tree(modifier_keys::PRODUCTION_FACTORY_MAX_EFFICIENCY_FACTOR, &[("zq_tool_tech", 10_000)]));
    by_key.insert(modifier_keys::PRODUCTION_FACTORY_EFFICIENCY_GAIN_FACTOR, tree(modifier_keys::PRODUCTION_FACTORY_EFFICIENCY_GAIN_FACTOR, &[("zq_tool_tech", 15_000)]));
    by_key.insert(modifier_keys::PRODUCTION_FACTORY_START_EFFICIENCY_FACTOR, tree(modifier_keys::PRODUCTION_FACTORY_START_EFFICIENCY_FACTOR, &[("zq_tool_tech", 5_000)]));
    by_key.insert(modifier_keys::INDUSTRIAL_CAPACITY_FACTORY, tree(modifier_keys::INDUSTRIAL_CAPACITY_FACTORY, &[("zq_war_economy", 20_000)]));
    by_key.insert(modifier_keys::INDUSTRIAL_CAPACITY_FACTORY_POWERED, tree(modifier_keys::INDUSTRIAL_CAPACITY_FACTORY_POWERED, &[("zq_tool_tech", 10_000)]));
    by_key.insert(modifier_keys::INDUSTRIAL_CAPACITY_DOCKYARD, tree(modifier_keys::INDUSTRIAL_CAPACITY_DOCKYARD, &[("zq_dock_spirit", 25_000)]));
    by_key.insert(modifier_keys::INDUSTRIAL_CAPACITY_DOCKYARD_POWERED, tree(modifier_keys::INDUSTRIAL_CAPACITY_DOCKYARD_POWERED, &[("zq_dock_spirit", 5_000)]));
    by_key.insert(modifier_keys::LINE_CHANGE_PRODUCTION_EFFICIENCY_FACTOR, tree(modifier_keys::LINE_CHANGE_PRODUCTION_EFFICIENCY_FACTOR, &[("zq_tool_tech", 20_000)]));
    by_key.insert(modifier_keys::EQUIPMENT_CONVERSION_SPEED, tree(modifier_keys::EQUIPMENT_CONVERSION_SPEED, &[("zq_war_economy", 30_000)]));
    by_key.insert(modifier_keys::REFIT_SPEED, tree(modifier_keys::REFIT_SPEED, &[("zq_dock_spirit", 40_000)]));

    CountryProductionModifiersRow {
        country: KQA,
        power_raw: 75_000,
        base_start: 10_000,
        base_cap: 50_000,
        gain_raw: 100_000,
        balance_raw: 100_000,
        factory_speed: [450_000, 475_000, 250_000, 250_000],
        retention: [90_000, 70_000, 30_000, 10_000],
        conversion_raw: 40_000,
        trees: MODIFIER_KEYS.iter().map(|k| by_key.remove(k).unwrap()).collect(),
    }
}

fn breakdown_campaign() -> Campaign {
    let tag_names = vec![TagNameRow { number: 0, tag: b"KQA".to_vec() }, TagNameRow { number: 1, tag: b"KQB".to_vec() }];
    let holders = vec![holder("KQA", 0, 0, KQA), holder("KQB", 1, 1, KQB)];
    let links = vec![CountryLinkRow { id: KQA, canonical_slot: 0 }, CountryLinkRow { id: KQB, canonical_slot: 1 }];
    let lexical = vec![LexicalTokenRow { token: 11, literal: b"zq_carbine_arch".to_vec() }, LexicalTokenRow { token: 21, literal: b"zq_foundry_token".to_vec() }];
    let defs = vec![variant(CARBINE, "Keqqa Carbine Mk 1", 11), variant(REFIT_TANK, "Keqqa Cruiser Mk 1", 11)];
    let orgs = vec![IndustrialOrganisationRow { organisation: FOUNDRY, country: KQA, owner: KQA, token: 21, ..IndustrialOrganisationRow::default() }];

    let lines = vec![
        ProductionLineRow {
            handle: LINE_MIL,
            country: KQA,
            variant: CARBINE,
            mio: FOUNDRY,
            active_factories: 2,
            max_factories: 15,
            cost_raw: 50_000,
            speed_raw: 1_250_000,
            efficiency_raw: 16_384 * 100,
            ..ProductionLineRow::default()
        },
        ProductionLineRow {
            handle: LINE_NAVAL,
            country: KQA,
            variant: REFIT_TANK,
            mio: 0,
            active_factories: 3,
            max_factories: 5,
            cost_raw: 100_000,
            speed_raw: 950_000,
            efficiency_raw: 32_768 * 100,
            ..ProductionLineRow::default()
        },
    ];
    let line_mods = vec![
        ProductionLineModifiersRow {
            line: LINE_MIL,
            country: KQA,
            variant: CARBINE,
            organisation: FOUNDRY,
            active_factories: 2,
            resource_penalty_raw: 100_000,
            bonuses: [10_000, 5_000, 0, 2_000, 5_000, 0, 0],
            factory_efficiencies: vec![16_384 * 100, 16_384 * 100],
            ..ProductionLineModifiersRow::default()
        },
        ProductionLineModifiersRow {
            line: LINE_NAVAL,
            country: KQA,
            variant: REFIT_TANK,
            organisation: 0,
            active_factories: 3,
            resource_penalty_raw: 80_000,
            naval_efficiency: true,
            naval_output: true,
            refit_output: true,
            bonuses: [0; 7],
            factory_efficiencies: vec![],
            ..ProductionLineModifiersRow::default()
        },
    ];
    let cmods = vec![country_modifiers()];

    let recording = recording(1, |synthetic, ordinal| {
        let h = BASE_HOUR + ordinal as i32;
        snapshot(synthetic, TableId::TagHolders, &holders);
        snapshot(synthetic, TableId::TagNames, &tag_names);
        snapshot(synthetic, TableId::CountryLinks, &links);
        snapshot(synthetic, TableId::LexicalTokens, &lexical);
        snapshot(synthetic, TableId::VariantDefinitions, &defs);
        snapshot(synthetic, TableId::IndustrialOrganisations, &orgs);
        snapshot(synthetic, TableId::ProductionLines, &lines);
        if h == BASE_HOUR + 1 {
            synthetic.table::<ProductionLineModifiersRow>(TableId::ProductionLineModifiers, Input::Unavailable { reason: "line modifiers withheld at h1", read: false, sample: Sample::FromReadBit }).unwrap();
        } else {
            snapshot(synthetic, TableId::ProductionLineModifiers, &line_mods);
        }
        if h == BASE_HOUR + 2 {
            synthetic.table::<CountryProductionModifiersRow>(TableId::CountryProductionModifiers, Input::Unavailable { reason: "country modifiers withheld at h2", read: false, sample: Sample::FromReadBit }).unwrap();
        } else {
            snapshot(synthetic, TableId::CountryProductionModifiers, &cmods);
        }
    });
    Campaign { recording, stretches: vec![(0, BASE_HOUR, BASE_HOUR + 2)], span: Span::new(BASE_HOUR, BASE_HOUR + 2).unwrap(), facts: facts(), witnessed: BTreeMap::new() }
}

fn states(campaign: &Campaign, dataset: &'static dataset::fold::Dataset) -> BTreeMap<i32, State> {
    let instance = dataset.descriptor.instance(dataset.descriptor.params([]).unwrap());
    dataset_fixtures::states(campaign, Registration::Chain(dataset), &instance)
}

#[test]
fn produced_models_dataset_handles_refit_periods_rockets_slot_swaps_and_missing_states() {
    let campaign = produced_campaign();
    let by_hour = states(&campaign, &produced::QUERY);

    let h0 = produced::read_country_snapshot(&by_hour[&BASE_HOUR], "KQA#0", BASE_HOUR, false).unwrap().unwrap();
    let h24 = produced::read_country_snapshot(&by_hour[&(BASE_HOUR + 24)], "KQA#0", BASE_HOUR + 24, false).unwrap().unwrap();

    let total_no_refits = evaluate_produced(&h24, None, ProducedMeasure::Total, false, None);
    assert_eq!(total_no_refits.units_total.value, Some(171), "160 carbines + 5 prototype + 6 rockets; excludes 14 refit tanks");
    assert_eq!(total_no_refits.ic_total.value, None, "unknown IC on NO_TYPE_VAR prevents exact IC total");
    assert_eq!(total_no_refits.ic_total.reason, Some(ProducedUnknown::LostOutput));
    assert_eq!(total_no_refits.models.len(), 3, "CARBINE + ROCKET + NO_TYPE_VAR (REFIT_TANK omitted when refits is false)");
    assert_eq!(total_no_refits.models.iter().find(|m| !m.rocket && m.variant == CARBINE).unwrap().ic.value, Some(80_000_000));
    assert_eq!(total_no_refits.models.iter().find(|m| m.rocket && m.variant == ROCKET).unwrap().ic.value, Some(15_000_000));
    let no_type = total_no_refits.models.iter().find(|m| m.variant == NO_TYPE_VAR).unwrap();
    assert!(!no_type.type_recorded);
    assert_eq!(no_type.ic.reason, Some(ProducedUnknown::LostOutput));

    let day_before = window_back(ProducedMeasure::Day, BASE_HOUR + 24).unwrap();
    assert_eq!(day_before, BASE_HOUR);
    let day_no_refits = evaluate_produced(&h24, Some(&h0), ProducedMeasure::Day, false, None);
    assert_eq!(day_no_refits.units_total.value, Some(62), "60 carbines + 2 rockets in 24h; 0 change on NO_TYPE_VAR");
    assert_eq!(day_no_refits.models.iter().find(|m| !m.rocket && m.variant == CARBINE).unwrap().units.value, Some(60));
    assert_eq!(day_no_refits.models.iter().find(|m| m.rocket && m.variant == ROCKET).unwrap().units.value, Some(2));

    let day_with_refits = evaluate_produced(&h24, Some(&h0), ProducedMeasure::Day, true, None);
    assert_eq!(day_with_refits.units_total.value, Some(66), "60 carbines + 4 refit tanks + 2 rockets");
    assert_eq!(day_with_refits.models.iter().find(|m| !m.rocket && m.variant == REFIT_TANK).unwrap().units.value, Some(4));

    let kqb_zero = produced::read_country_snapshot(&by_hour[&(BASE_HOUR + 24)], "KQB#1", BASE_HOUR + 24, false).unwrap().unwrap();
    let zero_view = evaluate_produced(&kqb_zero, None, ProducedMeasure::Total, false, None);
    assert!(zero_view.models.is_empty(), "recorded zero country shows empty list, not missing");
    assert_eq!(zero_view.ic_total.value, Some(0));
    assert_eq!(zero_view.units_total.value, Some(0));

    let swapped_before = produced::read_country_snapshot(&by_hour[&BASE_HOUR], "KQA#1", BASE_HOUR, true).unwrap();
    assert!(swapped_before.is_some(), "tag fallback matches prior holder slot across slot swap");

    let no_rockets = produced::read_country_snapshot(&by_hour[&(BASE_HOUR + 26)], "KQA#1", BASE_HOUR + 26, false).unwrap().unwrap();
    assert!(!no_rockets.world_rockets, "unavailable RocketProductionOutput marks world_rockets false while keeping factory designs");
    assert!(no_rockets.models.contains_key(&(false, CARBINE)));
    let incomplete = evaluate_produced(&no_rockets, None, ProducedMeasure::Total, false, None);
    assert_eq!(incomplete.units_total.reason, Some(ProducedUnknown::RocketTableUnavailable));
    assert_eq!(incomplete.models.iter().find(|m| m.variant == CARBINE).unwrap().units.value, Some(160));
}

#[test]
fn line_breakdown_dataset_scales_all_fourteen_factors_and_keeps_witnessed_fallbacks() {
    let campaign = breakdown_campaign();
    let by_hour = states(&campaign, &line_breakdown::QUERY);

    let mil = line_breakdown::read_line_breakdown_inputs(&by_hour[&BASE_HOUR], &format!("KQA#0/{LINE_MIL}"), BASE_HOUR).unwrap();
    assert_eq!(mil.line_name.as_deref(), Some("Keqqa Carbine Mk 1"));
    assert_eq!(mil.organisation.as_deref(), Some("Zeqq Iron Foundry"));

    for &(factor_id, _, _) in FACTORS {
        let reply = evaluate_line_breakdown(&mil, factor_id);
        assert!(reply.missing.is_none(), "factor {factor_id} is available at h0");
        assert!(reply.group.is_some(), "factor {factor_id} returns a group");
    }

    let output_reply = evaluate_line_breakdown(&mil, "output");
    let output_group = output_reply.group.unwrap();
    assert_eq!(output_group.total_raw, Some(1_250_000));
    assert!(output_group.parts.iter().any(|p| p.label.as_deref() == Some("Zeqq War Economy")), "localised modifier source name survives through dataset");
    assert!(output_group.parts.iter().any(|p| p.label.as_deref() == Some("Zeqq Iron Foundry")), "MIO bonus is attributed to organisation name");

    let naval = line_breakdown::read_line_breakdown_inputs(&by_hour[&BASE_HOUR], &format!("KQA#0/{LINE_NAVAL}"), BASE_HOUR).unwrap();
    let naval_out = evaluate_line_breakdown(&naval, "output").group.unwrap();
    assert_eq!(naval_out.total_raw, Some(950_000));
    assert!(naval_out.parts.iter().any(|p| p.label.as_deref() == Some("Zeqq Shipwrights")), "naval output includes dockyard + refit bonuses");

    let h1_mil = line_breakdown::read_line_breakdown_inputs(&by_hour[&(BASE_HOUR + 1)], &format!("KQA#0/{LINE_MIL}"), BASE_HOUR + 1).unwrap();
    let h1_eff = evaluate_line_breakdown(&h1_mil, "efficiency");
    assert!(h1_eff.missing.is_none() && h1_eff.group.as_ref().and_then(|g| g.total_raw) == Some(5_000_000));
    assert_eq!(h1_eff.warnings, ["This was not available at this hour"], "the withheld line modifiers are named as not available, and the witnessed efficiency stays");
    let h1_cap = evaluate_line_breakdown(&h1_mil, "cap");
    assert!(h1_cap.group.is_none() && h1_cap.missing.as_deref() == Some("This was not available at this hour"));

    let h2_mil = line_breakdown::read_line_breakdown_inputs(&by_hour[&(BASE_HOUR + 2)], &format!("KQA#0/{LINE_MIL}"), BASE_HOUR + 2).unwrap();
    let h2_out = evaluate_line_breakdown(&h2_mil, "output");
    assert!(h2_out.missing.is_none() && h2_out.group.as_ref().and_then(|g| g.total_raw) == Some(1_250_000));
    assert_eq!(h2_out.warnings, ["This was not available at this hour"], "the withheld country modifiers are named as not available, and the witnessed output stays");
    let h2_power = evaluate_line_breakdown(&h2_mil, "power");
    assert!(h2_power.group.is_none() && h2_power.missing.is_some());

    let wrong_holder = line_breakdown::read_line_breakdown_inputs(&by_hour[&BASE_HOUR], &format!("KQB#1/{LINE_MIL}"), BASE_HOUR).unwrap_err();
    assert!(wrong_holder.contains("not the country's"));
    let absent_line = line_breakdown::read_line_breakdown_inputs(&by_hour[&BASE_HOUR], "KQA#0/99999", BASE_HOUR).unwrap_err();
    assert!(absent_line.contains("does not exist"));
}

fn loaded_models(missed: bool) -> Campaign {
    let recording = dataset::testing::recording_runs(&[(0, 5), (5, 5)], |synthetic, run, ordinal| {
        let from = if run == 0 { 0 } else { 5 };
        let made = i64::from(ordinal + 1);
        snapshot(synthetic, TableId::TagHolders, &[holder("KQA", 0, 0, KQA)]);
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KQA".to_vec() }]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: KQA, canonical_slot: 0 }]);
        let mut lexical = vec![LexicalTokenRow { token: 11, literal: b"zq_carbine_arch".to_vec() }];
        let mut defs = vec![variant(CARBINE, "Keqqa Carbine Mk 1", 11)];
        let mut totals = vec![ProductionTotalRow { country: KQA, variant: CARBINE, purpose: PURPOSE_NEW, units: 10 * made, spent: Recorded::Value(1_000_000 * made), archetype: 11, ..ProductionTotalRow::default() }];
        if run == 0 {
            lexical.push(LexicalTokenRow { token: 12, literal: b"zq_tank_arch".to_vec() });
            defs.push(variant(REFIT_TANK, "Keqqa Tank Mk 2", 12));
            totals.push(ProductionTotalRow { country: KQA, variant: REFIT_TANK, purpose: PURPOSE_NEW, units: made, spent: Recorded::Value(2_000_000 * made), archetype: 12, ..ProductionTotalRow::default() });
        }
        snapshot(synthetic, TableId::LexicalTokens, &lexical);
        snapshot(synthetic, TableId::VariantDefinitions, &defs);
        snapshot(synthetic, TableId::ProductionCountryTotals, &[ProductionCountryTotalRow { country: KQA, units: 10 * made, ..ProductionCountryTotalRow::default() }]);
        snapshot(synthetic, TableId::ProductionTotals, &totals);
        let coverage = |source| ProductionCoverageRow { country: ProductionCoverageRow::RUN, source, observation_since: Some(from), units_unknown_from: None, spending_unknown_from: None, spending_reason: 0 };
        snapshot(synthetic, TableId::ProductionCoverage, &[coverage(ProductionCoverageRow::LINES), coverage(ProductionCoverageRow::ROCKET)]);
        snapshot(
            synthetic,
            TableId::RocketProductionOutput,
            &[
                RocketProductionOutputRow { country: 0, variant: 0, since_hour: from, exact: true, units_exact: true, ..RocketProductionOutputRow::default() },
                RocketProductionOutputRow { country: KQA, variant: ROCKET, spent_raw: 500_000 * made, since_hour: from, exact: true, units: made, units_exact: true, ..RocketProductionOutputRow::default() },
            ],
        );
    });
    Campaign { recording, stretches: vec![(0, 0, if missed { 3 } else { 4 }), (1, 5, 9)], span: Span::new(0, 9).unwrap(), facts: facts(), witnessed: BTreeMap::new() }
}

#[test]
fn produced_models_carry_across_a_load() {
    let carried = states(&loaded_models(false), &produced::QUERY);
    let total = |states: &BTreeMap<i32, State>, hour: i32| {
        let snapshot = produced::read_country_snapshot(&states[&hour], "KQA#0", hour, false).unwrap().unwrap();
        evaluate_produced(&snapshot, None, ProducedMeasure::Total, false, None)
    };
    let at_nine = total(&carried, 9);
    assert_eq!((at_nine.units_total.value, at_nine.ic_total.value), (Some(100 + 5 + 10), Some(10_000_000 + 10_000_000 + 5_000_000)), "the recorder counts production again from zero after a load, and the branch's total so far is carried on");
    let carbine = at_nine.models.iter().find(|model| !model.rocket && model.variant == CARBINE).unwrap();
    assert_eq!((carbine.units.value, carbine.ic.value), (Some(100), Some(10_000_000)), "each design's units and IC carry on");
    let tank = at_nine.models.iter().find(|model| !model.rocket && model.variant == REFIT_TANK).expect("a design only the earlier run produced keeps its row");
    assert_eq!((tank.units.value, tank.name.as_deref(), tank.type_name.as_deref()), (Some(5), Some("Keqqa Tank Mk 2"), Some("Zeqq Tanks")), "and keeps its names though this run's definitions no longer hold it");
    let rocket = at_nine.models.iter().find(|model| model.rocket && model.variant == ROCKET).unwrap();
    assert_eq!(rocket.units.value, Some(10), "rocket site output carries on too");
    assert_eq!(at_nine.units_total.reason, Some(ProducedUnknown::MissedAtLoad), "a run that starts the hour after its parent's last misses the update its first read follows, so the carried total is a lower bound");

    let missed = total(&states(&loaded_models(true), &produced::QUERY), 9);
    assert_eq!((missed.units_total.value, missed.units_total.reason), (Some(90 + 4 + 9), Some(ProducedUnknown::MissedAtLoad)), "hours missed at the load make the carried total a lower bound");

    let day = |states: &BTreeMap<i32, State>| {
        let now = produced::read_country_snapshot(&states[&9], "KQA#0", 9, false).unwrap().unwrap();
        let before = produced::read_country_snapshot(&states[&7], "KQA#0", 7, false).unwrap().unwrap();
        evaluate_produced(&now, Some(&before), ProducedMeasure::Total, false, Some(7))
    };
    assert_eq!(day(&carried).units_total.value, Some(20 + 2), "a period inside the new run is the difference of two carried totals");
}

#[test]
fn produced_models_handed_the_parents_reading_of_the_load_hour_count_it() {
    let recording = dataset::testing::recording_runs(&[(0, 5), (4, 6)], |synthetic, run, ordinal| {
        let from = if run == 0 { 0 } else { 4 };
        let made = i64::from(ordinal) + i64::from(run == 0);
        snapshot(synthetic, TableId::TagHolders, &[holder("KQA", 0, 0, KQA)]);
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KQA".to_vec() }]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: KQA, canonical_slot: 0 }]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 11, literal: b"zq_carbine_arch".to_vec() }]);
        snapshot(synthetic, TableId::VariantDefinitions, &[variant(CARBINE, "Keqqa Carbine Mk 1", 11)]);
        snapshot(synthetic, TableId::ProductionCountryTotals, &[ProductionCountryTotalRow { country: KQA, units: 10 * made, ..ProductionCountryTotalRow::default() }]);
        snapshot(synthetic, TableId::ProductionTotals, &[ProductionTotalRow { country: KQA, variant: CARBINE, purpose: PURPOSE_NEW, units: 10 * made, spent: Recorded::Value(1_000_000 * made), archetype: 11, ..ProductionTotalRow::default() }]);
        let coverage = |source| ProductionCoverageRow { country: ProductionCoverageRow::RUN, source, observation_since: Some(from), units_unknown_from: None, spending_unknown_from: None, spending_reason: 0 };
        snapshot(synthetic, TableId::ProductionCoverage, &[coverage(ProductionCoverageRow::LINES), coverage(ProductionCoverageRow::ROCKET)]);
        snapshot(synthetic, TableId::RocketProductionOutput, &[RocketProductionOutputRow { country: 0, variant: 0, since_hour: from, exact: true, units_exact: true, ..RocketProductionOutputRow::default() }]);
    });
    let campaign = Campaign { recording, stretches: vec![(0, 0, 4), (1, 4, 9)], span: Span::new(0, 9).unwrap(), facts: facts(), witnessed: BTreeMap::new() };
    let instance = produced::QUERY.descriptor.instance(produced::QUERY.descriptor.defaults());
    let at = |handed: i32| dataset_fixtures::across_a_load(&campaign, Registration::Chain(&produced::QUERY), &instance, (0, 0), (1, 4, 9), handed).state.expect("a table");
    let units = |state: &State| {
        let snapshot = produced::read_country_snapshot(state, "KQA#0", 9, false).unwrap().unwrap();
        let total = evaluate_produced(&snapshot, None, ProducedMeasure::Total, false, None).units_total;
        (total.value, total.reason)
    };
    let flags = |state: &State| state.table.cell(state.table.position(&widget_data::model::RowKey::from("C/KQA#0")).unwrap(), state.table.column(produced::FLAGS.key).unwrap()).value().cloned();
    let (taken, before) = (at(4), at(3));
    assert_eq!(units(&taken), (Some(100), None), "handed the parent's reading of the hour of the load, the branch counts every hour an unbroken run would");
    assert_eq!(units(&before), (Some(90), Some(ProducedUnknown::MissedAtLoad)), "handed the hour before, the run counts again from zero and misses what the parent counted in the hour of the load, so the total is a lower bound");
    let load_hour = format!("Anything in the hour of the load on {}, or done while the game was paused there, was not recorded", widget_data::date::format_day(4));
    assert!(matches!(flags(&before), Some(widget_data::Value::Partial { reason, .. }) if reason.as_str() == load_hour), "the country row names that load: {:?}", flags(&before));
    assert!(matches!(flags(&taken), Some(widget_data::Value::Known(_))), "and says nothing when nothing was missed");
}
