use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Building, Decision, DefinitionSource, Definitions, Focus, Goal, Idea, LeaderTrait, Operation, TokenOf};
use dataset::parts::{NAME, VALUE};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{COMPOSITION, Facts, Identities, Identity, Names, Registration, State};
use native_production::civilian_use;
use native_production::construction;
use native_production::repairs;
use native_production::spending;
use replay_data::rows::{
    CivilianFactorySinks, ConstructionFactoryUse, CountryFactoriesRow, ModifierBreakdownNode, CONSTRUCTION_BUILDING, CONSTRUCTION_RAILWAY,
    ConstructionSpendRow, CountryAppearanceRow, CountryLinkRow, DockyardRepairRateRow, EquipmentDomain, LexicalTokenRow, OutputPurpose, ProductionCountryTotalRow, ProductionCoverageRow,
    ProductionTotalRow, Recorded, RocketProductionOutputRow, TableId, TagHolderRow, TagNameRow, VariantDefinitionRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Population, Program, Side, View};
use widget_models::breakdown::{BreakdownModel, child_key};
use widget_data::model::{Cell, Paint, RowKey, Valid};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

const KRR: u32 = 100;
const MNN: u32 = 101;
const STRAY: u32 = 102;
const RIFLE: u64 = 1001;
const FIGHTER: u64 = 1002;
const SKIFF: u64 = 1003;
const UNDEFINED: u64 = 1004;
const COMET: u64 = 1005;
const CONVOY: u64 = 1006;
const UNRESOLVED_HOUR: i32 = 3;
const UNKNOWN_HOUR: i32 = 4;
const REFUSED_HOUR: i32 = 5;

fn identities() -> Identities {
    let mut ids = Identities::default();
    ids.known(0, 100);
    for (tag, name, index) in [("KRR", "Korr Republic", 0), ("MNN", "Menn Union", 1)] {
        ids.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    ids
}

struct BuildingDefs;

impl DefinitionSource for BuildingDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> {
        Ok(None)
    }

    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn decision(&self, _: &str) -> Result<Option<Decision>, String> {
        Ok(None)
    }

    fn focus(&self, _: &str) -> Result<Option<Focus>, String> {
        Ok(None)
    }

    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
        Ok(None)
    }

    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, _: &str) -> Result<Option<Operation>, String> {
        Ok(None)
    }

    fn building(&self, token: &str) -> Result<Option<Building>, String> {
        match token {
            "rail_way" => Ok(Some(Building { name_key: "rail_way".to_owned(), icon_frame: Some(3), special_icon: None })),
            "zq_plant_civil" => Ok(Some(Building { name_key: "zq_plant_civil".to_owned(), icon_frame: Some(1), special_icon: None })),
            _ => Ok(None),
        }
    }

    fn equipment_category(&self, token: &str) -> Result<Option<String>, String> {
        Ok(match token {
            "zq_rifle_kit" => Some("interface_category_land".to_owned()),
            "zq_fighter_frame" => Some("interface_category_air".to_owned()),
            _ => None,
        })
    }

    fn equipment_reworkable(&self, token: &str, target: dataset::definitions::ReworkTarget) -> Result<Option<bool>, String> {
        use dataset::definitions::ReworkTarget;
        Ok(match token {
            "zq_fighter_frame" => Some(true),
            "zq_hull_light" => match target {
                ReworkTarget::Archetype => None,
                ReworkTarget::Design { shared_ship_root, .. } => shared_ship_root,
            },
            "zq_rifle_kit" => match target {
                ReworkTarget::Archetype => None,
                ReworkTarget::Design { parent, domestic: Some(true), .. } => parent,
                ReworkTarget::Design { domestic, .. } => domestic,
            },
            _ => Some(false),
        })
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"native-production-test-buildings-v3");
    }
}

fn names() -> Names {
    let mut names = Names::default();
    names.insert("zq_rifle_kit", "Zeqq rifle kit");
    names.insert("zq_fighter_frame", "Zeqq fighter frame");
    names.insert("zq_rocket_frame", "Zeqq rocket frame");
    names.insert("zq_plant_civil", "Zeqq civil works");
    names.insert("zz_rocket_pad", "Zeqq Rocket Pad");
    names.insert("rail_way", "Zeqq Iron Way");
    names.insert("PRODUCTION_EQUIPMENT_FILTER", "Zeqq infantry kit");
    names.insert("CREATE_AGENCY_MODIFIER_NAME", "Agency Creation");
    names
}

fn civilian(country: u32, used: i32, projects: i32, sinks: CivilianFactorySinks) -> CountryFactoriesRow {
    CountryFactoriesRow { country, civilian_used: used, civilian_unavailable: 5 + projects, consumer_goods: 4, special_projects: projects, trade_imports: 1, sinks, ..Default::default() }
}

fn source(children: u32, value: i64, name: &str) -> ModifierBreakdownNode {
    ModifierBreakdownNode { children, value, name: name.as_bytes().to_vec() }
}

fn line_use(kind: u8, repairing: bool, factories: i32) -> ConstructionFactoryUse {
    ConstructionFactoryUse { kind, building_type: if kind == CONSTRUCTION_BUILDING { 11 } else { 0 }, repairing, factories }
}

fn variant(id: u64, domain: EquipmentDomain, token: u32, name: &str) -> VariantDefinitionRow {
    VariantDefinitionRow { id, equipment_token: token, archetype_token: token, creator_link: KRR, classifier_flags: domain.flags(), display_name: name.as_bytes().to_vec(), ..Default::default() }
}

fn line(country: u32, variant: u64, purpose: OutputPurpose, spent: Recorded<i64>) -> ProductionTotalRow {
    ProductionTotalRow { country, variant, purpose: purpose.raw(), spent, ..Default::default() }
}

fn coverage(source: u8, unknown_from: Option<i32>) -> ProductionCoverageRow {
    ProductionCoverageRow { country: ProductionCoverageRow::RUN, source, observation_since: Some(0), spending_unknown_from: unknown_from, spending_reason: ProductionTotalRow::MISSED_PUBLICATION, ..Default::default() }
}

fn rate(country: u32, part: u8, design: u64, rate: Option<i64>, split: bool) -> DockyardRepairRateRow {
    DockyardRepairRateRow { country, part, design, rate: rate.map_or(Recorded::NotRecorded, Recorded::Value), split_known: Recorded::Value(split), ..Default::default() }
}

fn spend(slot: u32, repair: bool, railway: bool, token: u32, total: Option<i64>, unknown: i64) -> ConstructionSpendRow {
    ConstructionSpendRow {
        slot,
        country: if slot == TagHolderRow::NONE { 0 } else { KRR },
        repair,
        railway,
        building_type: if railway { TagHolderRow::NONE } else { token },
        state: 5,
        to_state: if railway { 6 } else { TagHolderRow::NONE },
        total: total.map_or(Recorded::NotRecorded, Recorded::Value),
        unknown,
    }
}

fn campaign() -> Campaign {
    campaign_with(&[])
}

fn campaign_with(extra: &[ProductionTotalRow]) -> Campaign {
    let recording = recording(1, |s, ordinal| {
        let h = ordinal as i32;
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }, CountryAppearanceRow { country: MNN, ..Default::default() }]);
        let literal = |token: u32, text: &str| LexicalTokenRow { token, literal: text.as_bytes().to_vec() };
        snapshot(s, TableId::LexicalTokens, &[literal(7, "zq_rifle_kit"), literal(8, "zq_fighter_frame"), literal(9, "zq_hull_light"), literal(10, "zq_rocket_frame"), literal(11, "zq_plant_civil"), literal(12, "zq_convoy_hull")]);
        snapshot(
            s,
            TableId::VariantDefinitions,
            &[
                VariantDefinitionRow {
                    design: if h == 6 {
                        Recorded::NotRecorded
                    } else {
                        Recorded::Value(std::sync::Arc::new(replay_data::rows::VariantDesignState { parent: (h != 2).then_some(1007), ..Default::default() }))
                    },
                    origin_link: if h == 1 { MNN } else { 0 },
                    ..variant(RIFLE, EquipmentDomain::Land, 7, "Zarvel")
                },
                variant(FIGHTER, EquipmentDomain::Air, 8, "Quillet"),
                VariantDefinitionRow {
                    design: Recorded::Value(std::sync::Arc::new(replay_data::rows::VariantDesignState { parent: (h != 1).then_some(CONVOY), ..Default::default() })),
                    ..variant(SKIFF, EquipmentDomain::Naval, 9, "Brannok")
                },
                variant(COMET, EquipmentDomain::Air, 10, "Ostrin"),
                VariantDefinitionRow {
                    design: Recorded::Value(std::sync::Arc::new(replay_data::rows::VariantDesignState { parent: (h == 3).then_some(SKIFF), ..Default::default() })),
                    ..variant(CONVOY, EquipmentDomain::Naval, 12, "Haulet")
                },
            ],
        );
        if h != REFUSED_HOUR {
            let mut totals = vec![
                line(KRR, RIFLE, OutputPurpose::New, Recorded::Value(if h >= 2 { 600_000 } else { 500_000 })),
                ProductionTotalRow { unproven: Recorded::Value(40_000), ..line(KRR, RIFLE, OutputPurpose::Unknown, Recorded::Value(40_000)) },
                line(KRR, FIGHTER, OutputPurpose::New, Recorded::Value(300_000)),
                line(KRR, FIGHTER, OutputPurpose::Converted, Recorded::Value(100_000)),
                line(KRR, SKIFF, OutputPurpose::New, Recorded::Value(700_000)),
                line(KRR, SKIFF, OutputPurpose::Refit, Recorded::Value(200_000)),
                ProductionTotalRow { spent_reason: ProductionTotalRow::LOST_OUTPUT, ..line(MNN, RIFLE, OutputPurpose::New, Recorded::NotRecorded) },
                line(STRAY, RIFLE, OutputPurpose::New, Recorded::Value(10_000)),
            ];
            if h == UNRESOLVED_HOUR {
                totals.push(line(KRR, UNDEFINED, OutputPurpose::New, Recorded::Value(50_000)));
            }
            totals.extend_from_slice(extra);
            snapshot(s, TableId::ProductionTotals, &totals);
        }
        let country = |country: u32| ProductionCountryTotalRow { country, spent: Recorded::Value(1), spent_without_refits: Recorded::Value(1), ..Default::default() };
        snapshot(s, TableId::ProductionCountryTotals, &[country(KRR), country(MNN)]);
        snapshot(s, TableId::ProductionCoverage, &[coverage(ProductionCoverageRow::LINES, (h == UNKNOWN_HOUR).then_some(UNKNOWN_HOUR)), coverage(ProductionCoverageRow::ROCKET, None)]);
        snapshot(s, TableId::RocketProductionOutput, &[RocketProductionOutputRow::default(), RocketProductionOutputRow { country: KRR, variant: COMET, spent_raw: 50_000, ..Default::default() }]);
        let mut rates = vec![
            rate(KRR, DockyardRepairRateRow::TOTAL, 0, Some(240_000), h != UNRESOLVED_HOUR),
            rate(KRR, DockyardRepairRateRow::DESIGN, SKIFF, Some(180_000), true),
            rate(KRR, DockyardRepairRateRow::UNATTRIBUTED, 0, Some(60_000), true),
        ];
        if h == 1 {
            rates.extend([rate(MNN, DockyardRepairRateRow::TOTAL, 0, Some(100_000), true), rate(MNN, DockyardRepairRateRow::DESIGN, SKIFF, Some(100_000), true)]);
        }
        snapshot(s, TableId::DockyardRepairRates, &rates);
        let lines = if h < 3 {
            vec![line_use(CONSTRUCTION_BUILDING, false, 7), line_use(CONSTRUCTION_RAILWAY, false, 3)]
        } else {
            vec![line_use(CONSTRUCTION_BUILDING, false, 4), line_use(CONSTRUCTION_BUILDING, true, 3), line_use(CONSTRUCTION_RAILWAY, false, 3)]
        };
        let projects = vec![source(2, 500_000, ""), source(0, 300_000, "CREATE_AGENCY_MODIFIER_NAME"), source(0, 200_000, "zq_decision")];
        let starved = vec![source(1, 400_000, ""), source(0, 400_000, "zq_decision")];
        snapshot(
            s,
            TableId::CountryFactories,
            &[
                civilian(KRR, 10, 5, CivilianFactorySinks { projects, construction: lines, ..Default::default() }),
                CountryFactoriesRow { civilian_unavailable: 9, ..civilian(MNN, 2, 3, CivilianFactorySinks { projects: starved, ..Default::default() }) },
            ],
        );
        if h != REFUSED_HOUR {
            snapshot(
                s,
                TableId::ConstructionSpend,
                &[
                    spend(0, false, false, 11, Some(300_000 + i64::from(h) * 10_000), 0),
                    spend(0, true, false, 11, Some(50_000), 0),
                    spend(0, false, true, 0, Some(120_000), 0),
                    spend(0, false, false, 13, Some(80_000), 1),
                    spend(1, false, false, 11, None, 0),
                    spend(TagHolderRow::NONE, false, false, 11, Some(9_000), 0),
                ],
            );
        }
    });
    Campaign {
        recording,
        stretches: vec![(0, 0, 6), (0, 9, 10), (0, 11, 12)],
        span: Span::new(0, 12).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(BuildingDefs))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    }
}

fn states(campaign: &Campaign, dataset: &'static dataset::Dataset, params: &[(&str, &str)]) -> BTreeMap<i32, State> {
    let descriptor = dataset.descriptor;
    let instance = descriptor.instance(descriptor.params(params.iter().copied()).unwrap());
    dataset_fixtures::states(campaign, Registration::Chain(dataset), &instance)
}

fn countries(campaign: &Campaign) -> BTreeMap<i32, State> {
    let instance = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    dataset_fixtures::states(campaign, Registration::Chain(&dataset::countries::DATASET), &instance)
}

fn scope(campaign: &Campaign, scope: &str) -> BTreeMap<i32, State> {
    states(campaign, &spending::DATASET, &[("scope", scope)])
}

fn cell<'a>(state: &'a State, key: &str, column: &str) -> &'a Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key} missing; have {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
    state.table.cell(row, state.table.column(column).unwrap())
}

fn value<'a>(state: &'a State, key: &str) -> &'a Value {
    cell(state, key, VALUE).value().unwrap_or_else(|| panic!("{key} holds no value"))
}

fn keys(state: &State) -> Vec<&str> {
    state.table.rows().iter().map(|r| r.key.as_str()).collect()
}

fn ic(units: i64) -> Value {
    Value::known(Fixed::from_i64(units, 5).unwrap())
}

fn says(value: &Value, part: &str) -> bool {
    value.reason().is_some_and(|why| why.as_str().contains(part))
}

fn name(state: &State, key: &str) -> TextValue {
    match cell(state, key, NAME.key) {
        Cell::Text(text) => text.clone(),
        other => panic!("{key} name is {other:?}"),
    }
}

#[test]
fn military_production_splits_what_military_factories_spent_by_land_and_air_type_and_design_with_no_rocket_sites() {
    let campaign = campaign();
    let by_hour = scope(&campaign, "military");
    let h2 = &by_hour[&2];
    assert_eq!(value(h2, "KRR#0/land/t7/v1001"), &ic(640_000), "new and unrecorded-purpose output of one design add up");
    assert_eq!(value(h2, "KRR#0/land/t7"), &ic(640_000));
    assert_eq!(value(h2, "KRR#0/air/t8/v1002"), &ic(400_000), "converted output counts towards military production");
    assert!(!keys(h2).iter().any(|k| k.contains("/rocket")), "rocket sites are not military factories: the view shows only what its factories spent");
    assert_eq!(value(h2, "KRR#0"), &ic(1_040_000), "land and air output only, though the recording holds rocket site spending");
    assert!(!keys(h2).iter().any(|k| k.contains("v1003")), "naval designs are not military production");
    assert_eq!(name(h2, "KRR#0/land/t7"), TextValue::Known(Text::new("Zeqq rifle kit").unwrap()));
    assert_eq!(name(h2, "KRR#0/land/t7/v1001"), TextValue::Known(Text::new("Zarvel").unwrap()));
    assert!(matches!(cell(h2, "KRR#0/land/t7/v1001", dataset::parts::ART.key), Cell::Art(_)));
    let text = |key: &str, column: &str| match cell(h2, key, column) {
        Cell::Text(TextValue::Known(text)) => Some(text.as_str().to_owned()),
        _ => None,
    };
    for key in ["KRR#0/land/t7", "KRR#0/land/t7/v1001"] {
        assert_eq!(text(key, "category").as_deref(), Some("Zeqq infantry kit"), "{key} is named by the game's production filter heading");
        assert_eq!(text(key, "category-key").as_deref(), Some("interface_category_land"));
        assert_eq!(text(key, "factory").as_deref(), Some("Military Factories"));
        assert!(matches!(cell(h2, key, "category-art"), Cell::Art(_)));
    }
    assert_eq!(text("KRR#0/air/t8/v1002", "category-key").as_deref(), Some("interface_category_air"));
    for (key, reworks) in [("KRR#0/land/t7", 0), ("KRR#0/air/t8", 1)] {
        assert_eq!(cell(h2, key, "reworks").value().and_then(Value::measured), Some(Fixed::integer(reworks)), "{key} says what its recorded definition allows");
    }
    assert!(matches!(cell(h2, "KRR#0/land/t7/v1001", "reworks"), Cell::Empty), "a design leaves it to its equipment type");
    assert!(matches!(cell(h2, "KRR#0/land", "category"), Cell::Empty), "a source part has no category");
    assert!(says(value(h2, "MNN#1/land/t7/v1001"), "Final production output was not recorded"));
    assert!(matches!(value(h2, "MNN#1"), Value::NotRecorded(_)), "a whole of nothing but unrecorded parts is not recorded");
    assert_eq!(h2.population.unplaced, 1, "the stray country's production is counted as unplaced");

    let models = states(&campaign, &native_production::detail::produced::QUERY, &[]);
    for (hour, allowed) in [(1, Some(false)), (2, Some(false)), (3, Some(true)), (6, None)] {
        let produced = cell(&models[&hour], "M/KRR#0/d:1001", "reworks").value().and_then(Value::measured).map(|v| !v.is_zero());
        let spending = cell(&by_hour[&hour], "KRR#0/land/t7", "reworks").value().and_then(Value::measured).map(|v| !v.is_zero());
        assert_eq!((produced, spending), (allowed, allowed), "hour {hour}: root, derived, licensed and unrecorded designs agree across datasets");
    }

    let h3 = &by_hour[&UNRESOLVED_HOUR];
    assert!(matches!(value(h3, "KRR#0/~unresolved/~type/v1004"), Value::Known(_)), "a design without a definition sits under Type not resolved");
    assert!(says(value(h3, "KRR#0"), "which factories spent their IC is not known"));

    let h4 = &by_hour[&UNKNOWN_HOUR];
    assert!(matches!(cell(h4, "KRR#0", COMPOSITION.key), Cell::Text(_)), "the whole says why it is not split");
    assert!(says(value(h4, "KRR#0"), "publication was missed"), "factory spending not recorded leaves the whole not recorded");
    assert!(says(value(h4, "MNN#1"), "publication was missed"));
    assert!(matches!(cell(h4, "MNN#1", COMPOSITION.key), Cell::Text(_)), "and says why it is not split");

    assert!(by_hour[&REFUSED_HOUR].missing.as_deref().is_some_and(|why| why.ends_with("at this hour")), "{:?}", by_hour[&REFUSED_HOUR].missing);
    assert!(by_hour[&7].missing.is_some(), "a gap hour is refused");
    assert_eq!(value(&by_hour[&9], "KRR#0/land/t7/v1001"), &ic(640_000), "a new stretch reads the totals again");

    let mut bare = self::campaign();
    bare.facts.definitions = Arc::new(Definitions::default());
    let bare_h2 = &scope(&bare, "military")[&2];
    assert!(!keys(bare_h2).iter().any(|k| k.contains("/rocket")), "no rocket part, with or without the recorded definitions");
    assert!(matches!(cell(bare_h2, "KRR#0/land/t7", "reworks"), Cell::Value(Value::NotRecorded(_))), "without the recorded definitions whether a type refits is not recorded");
}

#[test]
fn dockyard_production_and_factory_purposes_keep_their_own_designs() {
    let campaign = campaign();
    let naval = &scope(&campaign, "dockyards")[&2];
    assert_eq!(value(naval, "KRR#0/naval/t9/v1003"), &ic(700_000), "refits are left out of naval production");
    assert!(name(naval, "KRR#0/naval/t9").text().is_some(), "an unlocalised type shows its key: {:?}", name(naval, "KRR#0/naval/t9"));
    assert!(!keys(naval).iter().any(|k| k.contains("v1001") || k.contains("v1002")));
    let refitted = &states(&campaign, &spending::DATASET, &[("scope", "dockyards"), ("refits", "with")])[&2];
    assert_eq!(value(refitted, "KRR#0/naval/t9/v1003"), &ic(900_000), "counting refitted ships adds the refit lines to their design");

    let air = &scope(&campaign, "air")[&2];
    assert_eq!(value(air, "KRR#0/new/t8/v1002"), &ic(300_000));
    assert_eq!(value(air, "KRR#0/converted/t8/v1002"), &ic(100_000));
    assert!(!keys(air).iter().any(|k| k.contains("v1001")));

    let land = &scope(&campaign, "land")[&2];
    assert_eq!(value(land, "KRR#0/new/t7/v1001"), &ic(600_000));
    assert_eq!(value(land, "KRR#0/purpose-unrecorded/t7/v1001"), &ic(40_000));
    assert!(matches!(value(land, "KRR#0"), Value::Partial { bound: Bound::Partial, .. }) && says(value(land, "KRR#0"), "converted was not recorded"));

    let by_hour = scope(&campaign, "dockyard-purposes");
    assert_eq!(value(&by_hour[&2], "KRR#0/new/t9/v1003"), &ic(700_000));
    assert_eq!(value(&by_hour[&2], "KRR#0/refit/t9/v1003"), &ic(200_000));
    assert!(says(value(&by_hour[&UNKNOWN_HOUR], "KRR#0/new"), "publication was missed"));
    assert!(says(value(&by_hour[&UNKNOWN_HOUR], "KRR#0/refit"), "publication was missed"));
}

#[test]
fn repairs_sum_each_hours_rate_from_the_branch_start_and_mark_an_unsplit_hour() {
    let campaign = campaign();
    let by_hour = states(&campaign, &repairs::DATASET, &[]);
    let registration = Registration::Chain(&repairs::DATASET);
    dataset_fixtures::read_again_at_a_load(&campaign, registration, &repairs::DATASET.descriptor.instance(repairs::DATASET.descriptor.defaults()), (0, 0), 2, 6);
    let h2 = &by_hour[&2];
    assert_eq!(value(h2, "KRR#0/t9/v1003"), &ic(22_500), "three hours at a daily rate of 1.8 IC");
    assert_eq!(value(h2, "KRR#0/~unattributed"), &ic(7_500));
    assert_eq!(value(h2, "KRR#0"), &ic(30_000));
    let mnn = value(h2, "MNN#1/t9/v1003");
    assert_eq!(mnn.measured(), Some(Fixed::from_i64(41_667, 6).unwrap()), "{mnn:?}");
    assert!(!says(mnn, "decimal"), "a sum of hourly twenty-fourths is carried to a millionth of an IC and is not partial for that: {mnn:?}");
    assert!(says(value(h2, "MNN#1/~unrecorded"), "not recorded"), "an hour without the country's row is not counted");

    let h3 = &by_hour[&UNRESOLVED_HOUR];
    assert_eq!(value(h3, "KRR#0/~unattributed"), &ic(17_500), "an hour the split is not known counts as unattributed");
    assert!(says(value(h3, "KRR#0/t9/v1003"), "split by design is not known"));
    let skiff = |hour: i32| value(&by_hour[&hour], "KRR#0/t9/v1003").measured().unwrap();
    assert_eq!(skiff(9), skiff(6).checked_add(Fixed::from_i64(7_500, 5).unwrap()).unwrap(), "a new stretch goes on with the sums, the hours between not counted");
    assert!(value(&by_hour[&9], "KRR#0/~unrecorded").reason().is_some(), "and the hours between are named as a part");
    assert_eq!(skiff(11), skiff(10).checked_add(Fixed::from_i64(7_500, 5).unwrap()).unwrap(), "so does a stretch that follows another without a gap");
}

#[test]
fn repairs_banked_by_a_country_object_the_game_recreated_at_a_load_stay_on_that_country() {
    const EARLIER: u32 = 440;
    let recording = recording(1, |s, ordinal| {
        let h = ordinal as i32;
        let id = if h < 2 { EARLIER } else { KRR };
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, id)]);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: EARLIER, canonical_slot: 0 }, CountryLinkRow { id: KRR, canonical_slot: 0 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: id, ..Default::default() }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 9, literal: b"zq_hull_light".to_vec() }]);
        snapshot(s, TableId::VariantDefinitions, &[variant(SKIFF, EquipmentDomain::Naval, 9, "Brannok")]);
        snapshot(s, TableId::DockyardRepairRates, &[rate(id, DockyardRepairRateRow::TOTAL, 0, Some(240_000), true), rate(id, DockyardRepairRateRow::DESIGN, SKIFF, Some(240_000), true)]);
    });
    let campaign = Campaign { recording, stretches: vec![(0, 0, 1), (0, 2, 3)], span: Span::new(0, 3).unwrap(), ..campaign() };
    let after = &states(&campaign, &repairs::DATASET, &[])[&3];
    assert_eq!((after.population.unplaced, after.population.refused.as_ref()), (0, None), "the earlier object's link names the country's slot, so nothing is left unplaced");
    assert_eq!(value(after, "KRR#0/t9/v1003"), &ic(40_000), "four hours at a daily rate of 2.4 IC, two of them banked by the earlier object");
}

#[test]
fn construction_splits_new_buildings_and_repairs_by_building_type() {
    let campaign = campaign();
    let by_hour = states(&campaign, &construction::DATASET, &[]);
    let h2 = &by_hour[&2];
    assert_eq!(value(h2, "KRR#0/new/b11"), &ic(320_000));
    assert_eq!(value(h2, "KRR#0/repair/b11"), &ic(50_000));
    assert_eq!(value(h2, "KRR#0/new/railway"), &ic(120_000));
    assert_eq!(name(h2, "KRR#0/new/railway"), TextValue::Known(Text::new("Zeqq Iron Way").unwrap()));
    assert!(matches!(value(h2, "KRR#0/new/b13"), Value::Partial { bound: Bound::AtLeast, .. }), "a type with output not known is a lower bound");
    assert!(matches!(value(h2, "KRR#0"), Value::Partial { bound: Bound::AtLeast, .. }));
    assert_eq!(name(h2, "KRR#0/new/b11"), TextValue::Known(Text::new("Zeqq civil works").unwrap()));
    assert!(matches!(name(h2, "KRR#0/new/b13"), TextValue::NotRecorded(_)), "a token the recording does not spell is not named");
    assert!(says(value(h2, "MNN#1/new/b11"), "not recorded"));
    assert_eq!(h2.population.unplaced, 1);
    assert!(by_hour[&REFUSED_HOUR].missing.as_deref().is_some_and(|why| why.ends_with("at this hour")), "{:?}", by_hour[&REFUSED_HOUR].missing);

    let mut bare = self::campaign();
    bare.facts.definitions = Arc::new(Definitions::default());
    let bare_h2 = &states(&bare, &construction::DATASET, &[])[&2];
    assert!(matches!(name(bare_h2, "KRR#0/new/railway"), TextValue::Partial { text, reason, .. } if text.as_str() == "Railways" && reason.as_str().contains("game content")));
}

fn loaded_campaign(missed: bool) -> Campaign {
    let first_run_last = if missed { 4 } else { 5 };
    let recording = dataset::testing::recording_runs(&[(0, 6), (6, 4)], |s, run, ordinal| {
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }, CountryAppearanceRow { country: MNN, ..Default::default() }]);
        let literal = |token: u32, text: &str| LexicalTokenRow { token, literal: text.as_bytes().to_vec() };
        snapshot(s, TableId::LexicalTokens, &[literal(7, "zq_rifle_kit"), literal(11, "zq_plant_civil")]);
        let mut rifles = vec![VariantDefinitionRow {
            design: Recorded::Value(std::sync::Arc::new(replay_data::rows::VariantDesignState { parent: (run > 0).then_some(1007), ..Default::default() })),
            ..variant(RIFLE, EquipmentDomain::Land, 7, "Zarvel")
        }];
        let step = if run == 0 { 100_000 } else { 10_000 };
        let spent = step * (i64::from(ordinal) + 1);
        let mut totals = vec![line(KRR, RIFLE, OutputPurpose::New, Recorded::Value(spent))];
        if run == 0 {
            rifles.push(VariantDefinitionRow {
                design: Recorded::Value(Default::default()),
                ..variant(1007, EquipmentDomain::Land, 7, "Zarvel prototype")
            });
            totals.push(ProductionTotalRow { units: 1, ..line(KRR, 1007, OutputPurpose::New, Recorded::Value(0)) });
        }
        snapshot(s, TableId::VariantDefinitions, &rifles);
        snapshot(s, TableId::ProductionTotals, &totals);
        let country = ProductionCountryTotalRow { country: KRR, spent: Recorded::Value(spent), spent_without_refits: Recorded::Value(spent), ..Default::default() };
        snapshot(s, TableId::ProductionCountryTotals, &[country]);
        snapshot(s, TableId::ProductionCoverage, &[coverage(ProductionCoverageRow::LINES, None), coverage(ProductionCoverageRow::ROCKET, None)]);
        snapshot(s, TableId::ConstructionSpend, &[spend(0, false, false, 11, Some(spent), 0)]);
        snapshot(s, TableId::DockyardRepairRates, &[rate(KRR, DockyardRepairRateRow::TOTAL, 0, Some(240_000), true), rate(KRR, DockyardRepairRateRow::UNATTRIBUTED, 0, Some(240_000), true)]);
    });
    Campaign {
        recording,
        stretches: vec![(0, 0, first_run_last), (1, 6, 9)],
        span: Span::new(0, 9).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(BuildingDefs))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn spending_and_repairs_carried_across_a_load_that_gave_the_country_a_new_object_stay_on_that_country() {
    const REMADE: u32 = 453;
    let recording = dataset::testing::recording_runs(&[(0, 6), (6, 4)], |s, run, ordinal| {
        let id = if run == 0 { KRR } else { REMADE };
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, id)]);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: REMADE, canonical_slot: 0 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: id, ..Default::default() }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 7, literal: b"zq_rifle_kit".to_vec() }]);
        snapshot(s, TableId::VariantDefinitions, &[variant(RIFLE, EquipmentDomain::Land, 7, "Zarvel")]);
        let spent = if run == 0 { 100_000 } else { 10_000 } * (i64::from(ordinal) + 1);
        snapshot(s, TableId::ProductionTotals, &[line(id, RIFLE, OutputPurpose::New, Recorded::Value(spent))]);
        snapshot(s, TableId::ProductionCountryTotals, &[ProductionCountryTotalRow { country: id, spent: Recorded::Value(spent), spent_without_refits: Recorded::Value(spent), ..Default::default() }]);
        snapshot(s, TableId::ProductionCoverage, &[coverage(ProductionCoverageRow::LINES, None), coverage(ProductionCoverageRow::ROCKET, None)]);
        snapshot(s, TableId::DockyardRepairRates, &[rate(id, DockyardRepairRateRow::TOTAL, 0, Some(240_000), true), rate(id, DockyardRepairRateRow::UNATTRIBUTED, 0, Some(240_000), true)]);
    });
    let campaign = Campaign { recording, stretches: vec![(0, 0, 5), (1, 6, 9)], span: Span::new(0, 9).unwrap(), ..loaded_campaign(false) };
    let military = &scope(&campaign, "military")[&9];
    assert_eq!((military.population.unplaced, military.population.refused.as_ref()), (0, None), "the earlier object's link names the country's slot");
    assert_eq!(value(military, "KRR#0/land/t7/v1001").measured(), ic(640_000).measured(), "the total banked by the earlier object carries on under the country");
    let repaired = &states(&campaign, &repairs::DATASET, &[])[&9];
    assert_eq!((repaired.population.unplaced, value(repaired, "KRR#0")), (0, &ic(100_000)), "repairs sum every hour of the branch whichever object the game gave the country");
}

#[test]
fn spending_construction_and_repairs_carry_their_totals_across_a_load() {
    let carried = loaded_campaign(false);
    let military = scope(&carried, "military");
    assert_eq!(value(&military[&5], "KRR#0/land/t7/v1001"), &ic(600_000), "before the load the run's own total");
    let first_hour = format!("An hour on {} was only partly recorded, so anything in it may not be counted", widget_data::date::format_day(6));
    let lower = |units: i64, why: &str| Value::partial(Fixed::from_i64(units, 5).unwrap(), dataset::rows::reason(why), Bound::AtLeast);
    assert_eq!(value(&military[&9], "KRR#0/land/t7/v1001"), &lower(640_000, &first_hour), "the branch's total so far is carried on, and a run that starts the hour after its parent's last misses the update its first read follows");
    assert_eq!(value(&military[&9], "KRR#0"), &lower(640_000, &first_hour));
    let produced = states(&carried, &native_production::detail::produced::QUERY, &[]);
    for (hour, allowed) in [(5, false), (9, true)] {
        let model = cell(&produced[&hour], "M/KRR#0/d:1007", "reworks");
        assert_eq!(model.value().and_then(Value::measured).map(|v| !v.is_zero()), Some(allowed), "the carried prototype uses the current type's eligibility");
    }
    let built = states(&carried, &construction::DATASET, &[]);
    assert_eq!(value(&built[&5], "KRR#0/new/b11"), &ic(600_000));
    assert_eq!(value(&built[&9], "KRR#0/new/b11"), &lower(640_000, &first_hour), "construction carries the same way");
    let repaired = states(&carried, &repairs::DATASET, &[]);
    assert_eq!((value(&repaired[&5], "KRR#0"), value(&repaired[&9], "KRR#0")), (&ic(60_000), &ic(100_000)), "repairs sum every hour of the branch, across the load");

    let missed = loaded_campaign(true);
    let late = format!("An hour on {} was not recorded, so anything in it is not counted. {first_hour}", widget_data::date::format_day(5));
    let whole = value(&scope(&missed, "military")[&9], "KRR#0").clone();
    assert_eq!(whole, lower(540_000, &late), "hours missed at the load make the carried total a lower bound naming them, and the parent's last hour, read whole before the gap, is not one of them");
    let built = value(&states(&missed, &construction::DATASET, &[])[&9], "KRR#0").clone();
    assert_eq!(built.reason().map(|why| &**why), Some(late.as_str()), "{built:?}");
    let repaired = states(&missed, &repairs::DATASET, &[]);
    assert!(matches!(value(&repaired[&9], "KRR#0/~unattributed"), Value::Partial { value, .. } if *value == Fixed::from_i64(90_000, 5).unwrap()), "the hours missed at the load are not counted, and the rest of the branch is");
    assert!(value(&repaired[&9], "KRR#0/~unrecorded").reason().is_some(), "and the missed hours are named as a part");

    for (dataset, params) in [(&spending::DATASET, &[("scope", "military")][..]), (&construction::DATASET, &[][..])] {
        let unkeyed = unkeyed_after_take(&carried, dataset, params);
        assert!(unkeyed.is_empty(), "{}: the recorder writes each part row with the name key the reader names it by, from the hour the row is born: {unkeyed:?}", dataset.descriptor.name);
    }
}

fn unkeyed_after_take(campaign: &Campaign, dataset: &'static dataset::Dataset, params: &[(&str, &str)]) -> Vec<(i32, String)> {
    let descriptor = dataset.descriptor;
    let instance = descriptor.instance(descriptor.params(params.iter().copied()).unwrap());
    let mut out = Vec::new();
    for &(run, first, last) in &campaign.stretches {
        let mut fold = (dataset.open)(&instance, &campaign.facts);
        let mut cursor = campaign.recording.cursor(run, dataset.inputs);
        for hour in first..=last {
            fold.hour(&cursor.at(hour, hour == first));
            fold.take(&mut Vec::new());
            let keyed = fold.keys().expect("the fold keeps its rows' name keys");
            out.extend(fold.shown().table.rows().iter().filter(|row| row.key.as_str().contains('/') && keyed.get(&row.key).is_none()).map(|row| (hour, row.key.as_str().to_owned())));
        }
    }
    out
}

fn options(view: &'static View, pairs: &[(&str, OptionValue)]) -> views::Options {
    view.options(pairs.iter().map(|(k, v)| ((*k).to_owned(), v.clone()))).unwrap()
}

fn country(tag: &str) -> (&'static str, OptionValue) {
    ("country", OptionValue::Country(Some(Arc::from(tag))))
}

fn project(view: &'static View, options: &views::Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    let (Program::Breakdown(program) | Program::Stamped(views::Stamped::Breakdown(program))) = view.program else { panic!("{} is a ring", view.id()) };
    program(options, state, &Population::default(), beside, hour)
}

fn row_value<'m>(model: &'m BreakdownModel, key: &str) -> &'m Value {
    let rows = &model.rows;
    let at = rows.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key:?} missing; have {:?}", rows.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
    rows.cell(at, rows.column(widget_models::breakdown::col::VALUE).unwrap()).value().unwrap()
}

fn model_keys(model: &BreakdownModel) -> Vec<String> {
    model.rows.rows().iter().map(|r| r.key.as_str().replace(widget_models::breakdown::PATH, "/")).collect()
}

fn title(model: &BreakdownModel, key: &str) -> Option<String> {
    let rows = &model.rows;
    let at = rows.position(&RowKey::from(key))?;
    rows.cell(at, rows.column(widget_models::breakdown::col::TITLE).unwrap()).text().and_then(|t| t.text()).map(|t| t.as_str().to_owned())
}

#[test]
fn spending_views_are_three_views_per_widget_and_split_each_type_by_purpose() {
    use native_production::spending_views::{BUILDING_MOSAIC, BUILDING_PARTS, BUILDING_RING, DOCKYARD_MOSAIC, DOCKYARD_PARTS, DOCKYARD_RING, FACTORY_MOSAIC, FACTORY_PARTS, FACTORY_RING};
    let nine = [&FACTORY_PARTS, &FACTORY_RING, &FACTORY_MOSAIC, &DOCKYARD_PARTS, &DOCKYARD_RING, &DOCKYARD_MOSAIC, &BUILDING_PARTS, &BUILDING_RING, &BUILDING_MOSAIC];
    for view in nine {
        assert!(native_production::VIEWS.iter().any(|v| v.id() == view.id()), "{} is registered", view.id());
    }
    let ids: Vec<String> = nine.iter().map(|v| v.id()).collect();
    assert_eq!(ids, ["military-factory-spending/parts", "military-factory-spending/ring", "military-factory-spending/mosaic", "dockyard-spending/parts", "dockyard-spending/ring", "dockyard-spending/mosaic", "construction-spending/parts", "construction-spending/ring", "construction-spending/mosaic"]);
    assert!(!native_production::VIEWS.iter().any(|v| v.kind == "production-spending"), "Military Production Spending folds into Military Factory Spending");
    assert_eq!(FACTORY_PARTS.sources(&options(&FACTORY_PARTS, &[])).unwrap()[0].to_string(), "production.spending?refits=without&scope=land", "scope All reads land first and air beside it");
    assert_eq!(FACTORY_PARTS.sources(&options(&FACTORY_PARTS, &[("scope", OptionValue::Choice(Arc::from("air")))])).unwrap()[0].to_string(), "production.spending?refits=without&scope=air");

    let campaign = campaign();
    let land = scope(&campaign, "land");
    let air = scope(&campaign, "air");
    let view = &FACTORY_PARTS;
    assert!(project(view, &options(view, &[]), &land[&2], &Beside::NONE, 2).unwrap_err() == views::common::choose_country());
    let only_land = project(view, &options(view, &[country("KRR"), ("scope", OptionValue::Choice(Arc::from("land")))]), &land[&2], &Beside::NONE, 2).unwrap();
    let got = model_keys(&only_land);
    let leaf = got.iter().find(|k| k.ends_with("/t7/new/v1001")).unwrap_or_else(|| panic!("a category, then the equipment type, then the purpose, then the design: {got:?}"));
    let category = leaf.split('/').next().unwrap().to_owned();
    assert_eq!(title(&only_land, &child_key(&category, "t7")).as_deref().map(|t| t.ends_with(" Spending")), Some(true));
    assert_eq!(title(&only_land, &child_key(&child_key(&category, "t7"), "new")).as_deref().map(|t| t.ends_with(" New Production")), Some(true));

    let sides = [Side::Read(Arc::new(air[&2].clone()))];
    let all = project(view, &options(view, &[country("KRR")]), &land[&2], &Beside::new(view.beside(), &sides), 2).unwrap();
    let got = model_keys(&all);
    assert!(got.iter().any(|k| k.ends_with("/t7/new/v1001")), "scope All holds land equipment: {got:?}");
    assert!(got.iter().any(|k| k.ends_with("/t8/new/v1002")), "and air equipment: {got:?}");
    let tops: Vec<&Value> = all.rows.rows().iter().enumerate().filter(|(i, _)| all.rows.cell(*i, all.rows.column(widget_models::breakdown::col::PARENT).unwrap()).key().is_none()).map(|(i, _)| all.rows.cell(i, all.rows.column(widget_models::breakdown::col::VALUE).unwrap()).value().unwrap()).collect();
    assert_eq!(all.spec.0.whole, Value::sum(tops).unwrap(), "the whole is every category together");
    assert_eq!(all.spec.0.unit.as_deref(), Some("IC"));
    assert_eq!(all.spec.0.format, widget_data::Format::Number(widget_data::NumberFormat::new(0)), "whole IC by default");
    let decimals = project(view, &options(view, &[country("KRR"), ("icDecimals", OptionValue::Count(Some(2)))]), &land[&2], &Beside::new(view.beside(), &sides), 2).unwrap();
    assert_eq!((decimals.spec.0.format.clone(), decimals.spec.0.whole.clone()), (widget_data::Format::Number(widget_data::NumberFormat::new(2)), all.spec.0.whole.clone()), "decimals change how IC is printed, never the amount");
    let without = project(view, &options(view, &[country("KRR"), ("refits", OptionValue::Toggle(false))]), &land[&2], &Beside::new(view.beside(), &sides), 2).unwrap();
    assert!(!model_keys(&without).iter().any(|k| k.ends_with("/conversions")), "Count Conversions off leaves conversions out");
    assert!(held(&without, &[]).is_empty(), "turned off, Count Conversions can still be turned on again");

    let rifles = campaign_with(&[ProductionTotalRow { spent_reason: ProductionTotalRow::LOST_OUTPUT, ..line(KRR, RIFLE, OutputPurpose::Converted, Recorded::NotRecorded) }]);
    let (land, air) = (scope(&rifles, "land"), scope(&rifles, "air"));
    let sides = [Side::Read(Arc::new(air[&2].clone()))];
    let all = project(view, &options(view, &[country("KRR")]), &land[&2], &Beside::new(view.beside(), &sides), 2).unwrap();
    let got = model_keys(&all);
    assert!(!got.iter().any(|k| k.ends_with("/t7/conversions")), "an equipment type the recorded content cannot convert has no Conversions: {got:?}");
    assert!(got.iter().any(|k| k.ends_with("/t8/conversions")), "one that can keeps them: {got:?}");
    assert!(held(&all, &[]).is_empty(), "Count Conversions is open while any type shown can be converted");
    let rifle = got.iter().find(|k| k.ends_with("/t7")).unwrap().replace('/', &widget_models::breakdown::PATH.to_string());
    assert_eq!(held(&all, &[&rifle]), [("refits".to_owned(), native_production::produced_view::NOTHING_CONVERTS.to_owned())], "drilled into a type that cannot be converted, Count Conversions is held with its reason");
    let only_land = project(view, &options(view, &[country("KRR"), ("scope", OptionValue::Choice(Arc::from("land")))]), &land[&2], &Beside::NONE, 2).unwrap();
    assert_eq!(held(&only_land, &[]), [("refits".to_owned(), native_production::produced_view::NOTHING_CONVERTS.to_owned())], "and so is a scope where nothing can be converted");
    for laid in [&FACTORY_RING, &FACTORY_MOSAIC] {
        let other = project(laid, &options(laid, &[country("KRR")]), &land[&2], &Beside::new(laid.beside(), &sides), 2).unwrap();
        assert_eq!(other.spec.0.whole, all.spec.0.whole, "{}: the same reading in another view", laid.id());
    }

    let used = states(&campaign, &civilian_use::DATASET, &[]);
    let construction = states(&campaign, &construction::DATASET, &[]);
    let reads = BUILDING_PARTS.beside();
    let named = countries(&campaign);
    let sides = [Side::Read(Arc::new(named[&6].clone())), Side::Read(Arc::new(construction[&6].clone())), Side::Without("no log".into())];
    let new = child_key("construction", "new");
    for laid in [&BUILDING_PARTS, &BUILDING_RING, &BUILDING_MOSAIC] {
        let model = project(laid, &options(laid, &[country("KRR")]), &used[&6], &Beside::new(reads, &sides), 6).unwrap();
        assert_eq!(model.spec.0.unit.as_deref(), Some("Factory-Days"), "{}", laid.id());
        assert_eq!(model.spec.0.whole, ic(500_000), "{}: twenty civilian factories in use for six hours are five factory-days", laid.id());
        assert_eq!(row_value(&model, "construction"), &ic(250_000));
        assert_eq!(row_value(&model, &child_key(&new, "b11")), &ic(137_500), "{}: the factories the game assigned to the line each hour, seven for three hours then four", laid.id());
        assert_eq!(row_value(&model, &child_key(&child_key("construction", "repair"), "b11")), &ic(37_500));
        assert_eq!(row_value(&model, &child_key(&new, "railway")), &ic(75_000));
        assert!(title(&model, &child_key(&new, "b11")).is_some_and(|t| t.ends_with(" Construction")), "{}", laid.id());
        assert_eq!(row_value(&model, "consumer-goods"), &ic(100_000));
        assert_eq!(row_value(&model, "trade-imports"), &ic(25_000));
        assert_eq!(row_value(&model, "national-projects"), &ic(125_000));
        let mut sources: Vec<(String, Value)> = model_keys(&model).into_iter().filter(|key| key.starts_with("national-projects/s")).map(|key| { let value = row_value(&model, &key.replace('/', &widget_models::breakdown::PATH.to_string())).clone(); (key, value) }).collect();
        sources.sort_by_key(|(_, value)| value.measured());
        assert_eq!(sources.iter().map(|(_, value)| value.clone()).collect::<Vec<_>>(), [ic(50_000), ic(75_000)], "{}: each civilian_factory_use source the game names is its own part", laid.id());
        assert!(!model_keys(&model).iter().any(|key| key.ends_with(civilian_use::UNSPLIT)), "{}", laid.id());
        match model.spec.0.detail(Some(&RowKey::from("construction"))) {
            Some(widget_models::breakdown::Detail::Table(table)) => assert_eq!(&*table.title, native_production::spending_views::CONSTRUCTION_IC_TITLE, "the construction IC stays readable"),
            other => panic!("{}: {other:?}", laid.id()),
        }
    }
    let menn = project(&BUILDING_PARTS, &options(&BUILDING_PARTS, &[country("MNN")]), &used[&6], &Beside::new(reads, &sides), 6).unwrap();
    let unsplit = |top: &str| row_value(&menn, &child_key(top, civilian_use::UNSPLIT)).clone();
    assert_eq!(unsplit("national-projects"), ic(75_000), "national projects short of what their sources ask are one part the game does not split");
    assert_eq!(unsplit("construction"), ic(50_000), "construction lines that do not add up to the game's total are one part, named with why");
    assert_eq!(row_value(&menn, "other"), &ic(25_000), "a factory the game counts in use but names nowhere is Other, never folded into a named part");
    assert_eq!(menn.spec.0.whole, ic(275_000), "the whole is the game's own civilian factories in use: two building and nine withheld");
}

#[test]
fn dockyard_spending_holds_new_ships_refits_and_repairs_inside_each_ship_type() {
    use native_production::spending_views::DOCKYARD_PARTS as view;
    let campaign = campaign();
    let built = scope(&campaign, "dockyard-purposes");
    let produced = states(&campaign, &native_production::detail::produced::QUERY, &[]);
    for (hour, allowed) in [(1, Some(false)), (2, Some(true)), (3, None)] {
        let ships = cell(&produced[&hour], "M/KRR#0/d:1003", "reworks").value().and_then(Value::measured).map(|v| !v.is_zero());
        let spending = cell(&built[&hour], "KRR#0/new/t9", "reworks").value().and_then(Value::measured).map(|v| !v.is_zero());
        assert_eq!((ships, spending), (allowed, allowed), "hour {hour}: distinct, shared and cyclic ship roots agree");
    }
    let repaired = states(&campaign, &repairs::DATASET, &[]);
    let options = options(&view, &[country("KRR")]);
    let sides = [Side::Read(Arc::new(repaired[&2].clone()))];
    for hour in [1, 3] {
        let model = project(&view, &options, &built[&hour], &Beside::NONE, hour).unwrap();
        let refits = model_keys(&model).into_iter().find(|key| key.ends_with("/t9/refits")).expect("the skiff's measured refits");
        assert_eq!(row_value(&model, &refits.replace('/', &widget_models::breakdown::PATH.to_string())), &ic(200_000));
    }
    let model = project(&view, &options, &built[&2], &Beside::new(view.beside(), &sides), 2).unwrap();
    assert_eq!(model.spec.0.whole, ic(930_000), "new ships, refits and repairs make the whole");
    let got = model_keys(&model);
    let leaf = got.iter().find(|k| k.ends_with("/t9/repairs/v1003")).unwrap_or_else(|| panic!("repairs sit inside the ship type, under its category: {got:?}"));
    assert_eq!(row_value(&model, &leaf.replace('/', &widget_models::breakdown::PATH.to_string())), &ic(22_500));
    assert!(model.rows.rows().iter().all(|r| !["new", "refit", "repair"].contains(&r.key.as_str())), "the purpose is never the first level");
    let without = project(&view, &view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))), ("refits".to_owned(), OptionValue::Toggle(false))]).unwrap(), &built[&2], &Beside::new(view.beside(), &sides), 2).unwrap();
    assert!(!model_keys(&without).iter().any(|k| k.ends_with("/refits")), "Count Refits off leaves refits out");

    let convoys = campaign_with(&[line(KRR, CONVOY, OutputPurpose::New, Recorded::Value(50_000)), ProductionTotalRow { spent_reason: ProductionTotalRow::LOST_OUTPUT, ..line(KRR, CONVOY, OutputPurpose::Refit, Recorded::NotRecorded) }]);
    let built = scope(&convoys, "dockyard-purposes");
    let model = project(&view, &options, &built[&2], &Beside::new(view.beside(), &sides), 2).unwrap();
    let got = model_keys(&model);
    assert!(got.iter().any(|k| k.ends_with("/t12/new/v1006")), "{got:?}");
    assert!(!got.iter().any(|k| k.contains("/t12/refits")), "a type the recorded content cannot refit, such as a convoy, has no Refits: {got:?}");
    assert!(got.iter().any(|k| k.ends_with("/t9/refits")), "a type that can keeps them: {got:?}");
    assert!(held(&model, &[]).is_empty());
    let convoy = got.iter().find(|k| k.ends_with("/t12")).unwrap().replace('/', &widget_models::breakdown::PATH.to_string());
    assert_eq!(held(&model, &[&convoy]), [("refits".to_owned(), native_production::produced_view::NOTHING_REFITS.to_owned())], "drilled into the convoy, Count Refits is held with its reason");
    let skiff = got.iter().find(|k| k.ends_with("/t9")).unwrap().replace('/', &widget_models::breakdown::PATH.to_string());
    assert!(held(&model, &[&skiff]).is_empty(), "drilled into a type that can be refit, it is open");
}

fn held(model: &BreakdownModel, path: &[&str]) -> Vec<(String, String)> {
    widget_models::breakdown::held_options_at(model, path.last().copied()).into_iter().map(|held| (held.option.to_string(), held.why.to_string())).collect()
}

#[test]
fn production_spending_stored_bytes_and_version_pins() {
    let campaign = campaign();
    for (dataset, params) in [
        (&spending::DATASET, vec![("scope", "military")]),
        (&spending::DATASET, vec![("scope", "dockyard-purposes")]),
        (&repairs::DATASET, vec![]),
        (&construction::DATASET, vec![]),
    ] {
        let descriptor = dataset.descriptor;
        let instance = descriptor.instance(descriptor.params(params).unwrap());
        if dataset.seed == dataset::Seed::RunStart {
            dataset_fixtures::shapes::property(&campaign, Registration::Chain(dataset), &instance, 16).unwrap();
        }
    }
}

fn project_row(id: u64, date: i64, slot: i64, building: &str, levels: &str, status: &str) -> dataset::log_read::Row {
    let text = |t: &str| Cell::Text(TextValue::Known(Text::new(t).unwrap()));
    let cells = vec![Cell::Int(date), text(building), Cell::Empty, Cell::Int(slot), text("Zeqq Heights"), text(levels), Cell::Value(Value::known(Fixed::from(5))), text(status)];
    dataset::log_read::Row { position: id, occurrence: dataset::log::Occurrence::of(date as i32, dataset::log::Birth { id, index: vec![(3, slot as u64)], cells, children: Vec::new() }) }
}

#[test]
fn construction_spending_drills_from_a_building_type_into_its_projects() {
    use native_production::construction_log::LOG;
    use native_production::spending_views::{BUILDING_PARTS as view, PROJECTS};
    use widget_models::breakdown::{Detail, DetailCell};
    let campaign = campaign();
    let used = states(&campaign, &civilian_use::DATASET, &[]);
    let page = dataset::log_read::Page {
        hour: 2,
        ask: dataset::log_read::Ask { offset: 0, limit: u32::MAX, filter: None, sift: Default::default() },
        total: 4,
        bounded: false,
        rows: vec![
            project_row(0, 1, 0, "Zeqq civil works", "1 of 2", "Building"),
            project_row(1, 2, 0, "Zeqq civil works", "0 of 1", "Repairing"),
            project_row(2, 2, 1, "Zeqq civil works", "0 of 3", "Building"),
            project_row(3, 0, 0, "Zeqq Iron Way", "0 of 1", "Waiting"),
        ],
        gaps: Vec::new(),
        light: None,
        cost: dataset::log_read::Cost::default(),
    };
    let reads = [views::Read { dataset: &LOG, params: &[] }];
    let windows = [views::WindowSide::Read(views::Slice { window: views::Window::new(views::Base::Log(Box::new(page)), 0, 2, Vec::new()), through: 2 })];
    let labels = [views::series::LABELS];
    let named = [Side::Read(Arc::new(countries(&campaign)[&4].clone()))];
    let beside = Beside::with_windows(&labels, &named, &reads, &windows);
    let model = project(&view, &options(&view, &[country("KRR")]), &used[&4], &beside, 4).unwrap();
    let projects = |key: &str| match model.spec.0.detail(Some(&RowKey::from(key))) {
        Some(Detail::Table(table)) => {
            assert_eq!(&*table.title, PROJECTS);
            table.rows.iter().map(|row| row.iter().filter_map(|cell| match cell { DetailCell::Text(t) => t.text().map(|t| t.as_str().to_owned()), _ => None }).collect::<Vec<_>>()).collect::<Vec<_>>()
        }
        other => panic!("{key}: {other:?}"),
    };
    let new = child_key("construction", "new");
    let built = projects(&child_key(&new, "b11"));
    assert_eq!(built.len(), 1, "a building type drills into the chosen country's projects that build it: {built:?}");
    assert!(built[0].contains(&"1 of 2".to_owned()) && built[0].contains(&"Building".to_owned()), "{built:?}");
    let repaired = projects(&child_key(&child_key("construction", "repair"), "b11"));
    assert!(repaired.len() == 1 && repaired[0].contains(&"Repairing".to_owned()), "repairs drill into the projects that repair it: {repaired:?}");
    assert_eq!(projects(&child_key(&new, "railway")).len(), 1, "a railway drills into its lines");
}

fn loaded_at_the_parents_last_hour() -> Campaign {
    let recording = dataset::testing::recording_runs(&[(0, 5), (4, 6)], |s, run, ordinal| {
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 7, literal: b"zq_rifle_kit".to_vec() }, LexicalTokenRow { token: 11, literal: b"zq_plant_civil".to_vec() }]);
        snapshot(s, TableId::VariantDefinitions, &[variant(RIFLE, EquipmentDomain::Land, 7, "Zarvel")]);
        let spent = 100_000 * (i64::from(ordinal) + i64::from(run == 0));
        snapshot(s, TableId::ProductionTotals, &[line(KRR, RIFLE, OutputPurpose::New, Recorded::Value(spent))]);
        snapshot(s, TableId::ProductionCountryTotals, &[ProductionCountryTotalRow { country: KRR, spent: Recorded::Value(spent), spent_without_refits: Recorded::Value(spent), ..Default::default() }]);
        snapshot(s, TableId::ProductionCoverage, &[coverage(ProductionCoverageRow::LINES, None), coverage(ProductionCoverageRow::ROCKET, None)]);
        snapshot(s, TableId::ConstructionSpend, &[spend(0, false, false, 11, Some(spent), 0)]);
    });
    Campaign { recording, stretches: vec![(0, 0, 4), (1, 4, 9)], span: Span::new(0, 9).unwrap(), ..loaded_campaign(false) }
}

#[test]
fn spending_and_construction_handed_the_parents_reading_of_the_load_hour_count_it() {
    let campaign = loaded_at_the_parents_last_hour();
    for (dataset, params, key) in [(&spending::DATASET, &[("scope", "military")][..], "KRR#0/land/t7/v1001"), (&construction::DATASET, &[][..], "KRR#0/new/b11")] {
        let descriptor = dataset.descriptor;
        let instance = descriptor.instance(descriptor.params(params.iter().copied()).unwrap());
        let at = |handed: i32| dataset_fixtures::across_a_load(&campaign, Registration::Chain(dataset), &instance, (0, 0), (1, 4, 9), handed).state.expect("a table");
        assert_eq!(value(&at(4), key), &ic(1_000_000), "{}: handed the parent's reading of the hour of the load, the branch counts every hour an unbroken run would", descriptor.name);
        let load_hour = format!("Anything in the hour of the load on {}, or done while the game was paused there, was not recorded", widget_data::date::format_day(4));
        assert_eq!(
            value(&at(3), key),
            &Value::partial(Fixed::from_i64(900_000, 5).unwrap(), dataset::rows::reason(&load_hour), Bound::AtLeast),
            "{}: handed the hour before, the run counts again from zero and misses the spending the parent counted in the hour of the load, so the total is a lower bound naming that load",
            descriptor.name
        );
    }
}

#[test]
fn spending_over_a_range_counts_only_what_was_spent_after_the_range_starts() {
    use native_production::spending_views::{DOCKYARD_PARTS, FACTORY_PARTS};
    let campaign = campaign();
    let none = || Side::Without("not read".into());
    let since = |view: &'static View, from: Option<i64>, more: &[(&str, OptionValue)]| {
        let mut pairs = vec![country("KRR"), ("flow-since", OptionValue::Number(from))];
        pairs.extend(more.iter().cloned());
        options(view, &pairs)
    };
    let whole = |model: Valid<BreakdownModel>| model.spec.0.whole.clone();

    let land = scope(&campaign, "land");
    let view = &FACTORY_PARTS;
    let only_land = [("scope", OptionValue::Choice(Arc::from("land")))];
    let sides = [none(), none(), none(), Side::Read(Arc::new(land[&1].clone()))];
    let to_two = whole(project(view, &since(view, None, &only_land), &land[&2], &Beside::new(view.beside(), &sides), 2).unwrap());
    let to_one = whole(project(view, &since(view, None, &only_land), &land[&1], &Beside::NONE, 1).unwrap());
    let model = project(view, &since(view, Some(1), &only_land), &land[&2], &Beside::new(view.beside(), &sides), 2).unwrap();
    let values = model.rows.column(widget_models::breakdown::col::VALUE).unwrap();
    assert!((0..model.rows.len()).all(|row| model.rows.cell(row, values).value() != Some(&Value::Zero)), "a part with nothing spent in the range is left out, never drawn at zero");
    let between = whole(model);
    assert_ne!(to_one, Value::Zero, "the fixture spends before the range starts");
    assert_eq!(between, to_two.difference(&to_one).unwrap(), "a range reads from its start, not from the stretch start");

    let built = scope(&campaign, "dockyard-purposes");
    let view = &DOCKYARD_PARTS;
    let sides = [none(), none(), none(), Side::Read(Arc::new(built[&1].clone())), none()];
    let to_two = whole(project(view, &since(view, None, &[]), &built[&2], &Beside::NONE, 2).unwrap());
    let to_one = whole(project(view, &since(view, None, &[]), &built[&1], &Beside::NONE, 1).unwrap());
    let between = whole(project(view, &since(view, Some(1), &[]), &built[&2], &Beside::new(view.beside(), &sides), 2).unwrap());
    assert_eq!(between, to_two.difference(&to_one).unwrap(), "dockyard spending over a range starts at the range too");
}
