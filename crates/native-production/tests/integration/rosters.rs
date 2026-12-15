use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, EquipmentStat, Focus, Goal, Idea, LeaderTrait, Operation, Sprite, TokenOf};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{ART, Facts, Identities, Identity, NAME, Names, Registration, State};
use game_model::industrial_organisations::State as OrgState;
use native_production::{design_comparison, design_stats, designs, designs_view, lines, lines_view, organisations, organisations_view};
use replay_data::rows::{
    CampaignRow, CountryAppearanceRow, CountryLinkRow, IndustrialOrganisationDetailsRow, IndustrialOrganisationRow, LexicalTokenRow, ProductionLineOutputRow, ProductionLineRow, TableId, TagHolderRow, TagNameRow,
    VariantDefinitionRow, VariantDesignState, VariantModuleRow, VariantStatEntry, VariantStatsRow, VariantUpgradeRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Population, Program, Side, View};
use widget_data::model::{Cell, Paint, RowKey, Valid};
use widget_data::{Bound, Fixed, Text, TextValue, Value};
use widget_models::table::{TableCell, TableModel, Tone};

const KQA: u32 = 200;
const KQB: u32 = 201;
const STRAY: u32 = 299;

const CARBINE: u64 = 5001;
const CANNON: u64 = 5002;
const GENERIC: u64 = 5003;
const NO_TOKEN_VAR: u64 = 5004;
const UNPLACED_VAR: u64 = 5005;
const PLAIN: u64 = 5006;
const SHIP: u64 = 5007;
const OLD_SHIP: u64 = 5008;
const SHIP_SPEED: u32 = 50;

const FOUNDRY: u64 = 7001;
const DOCKYARD_GUILD: u64 = 7002;
const MISSING_DETAILS_ORG: u64 = 7003;
const UNPLACED_ORG: u64 = 7004;

const LINE_A: u64 = 9001;
const LINE_B: u64 = 9002;
const LINE_ZERO_COST: u64 = 9003;
const LINE_UNPLACED: u64 = 9004;

const UNSELECTED_POLICY: u32 = engine_reference_values::fixed_tokens::FixedToken::Unselected.id();
const BASE_HOUR: i32 = 0;

fn identities() -> Identities {
    let mut ids = Identities::default();
    ids.known(0, BASE_HOUR + 200);
    for (tag, name, index) in [("KQA", "Keqqa Federation", 0), ("KQB", "Keqqb League", 1)] {
        ids.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    ids
}

struct SpriteDefs(Option<i32>, usize);

impl DefinitionSource for SpriteDefs {
    fn game_start(&self) -> Result<i32, String> {
        self.0.ok_or_else(|| "NGame.START_DATE is not defined".to_owned())
    }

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

    fn sprite(&self, name: &str) -> Result<Option<Sprite>, String> {
        match name {
            "GFX_zq_foundry_explicit" | "GFX_KQA_zq_dockyard_guild" => Ok(Some(Sprite { texture: Some("gfx/interface/zq_test.dds".to_owned()), frames: 1 })),
            _ => Ok(None),
        }
    }

    fn equipment_stat(&self, index: u32) -> Result<Option<EquipmentStat>, String> {
        let keyword = match index {
            SHIP_SPEED => "naval_speed".to_owned(),
            78 => "max_strength_factor".to_owned(),
            _ => format!("zq_stat_{index}"),
        };
        Ok(((index as usize) < self.1).then(|| EquipmentStat { keyword, label_key: format!("ZQ_STAT_{index}"), higher_is_better: index != 77 }))
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"native-production-rosters-sprites-v1");
    }
}

fn names() -> Names {
    let mut names = Names::default();
    names.insert("zq_carbine_kit", "Zeqq carbine");
    names.insert("KQA_zq_carbine_kit", "Keqqa pattern carbine");
    names.insert("zq_field_cannon", "Zeqq field cannon");
    names.insert("zq_foundry_works", "Zeqq Iron Foundry");
    names.insert("KQA_zq_dockyard_guild", "Keqqa Marine Guild");
    names.insert("zq_dockyard_guild", "Generic Marine Guild");
    names.insert("zq_mass_tooling", "Mass Tooling Policy");
    names.insert("zq_orphan_org", "Orphan Works");
    names.insert("ZQ_STAT_3", "Zeqq Bite");
    names.insert("ZQ_STAT_77", " Zeqq Cost: ");
    names
}

fn campaign() -> Campaign {
    campaign_of(false, 78)
}

fn campaign_of(loaded: bool, stats: usize) -> Campaign {
    campaign_read(loaded, stats, None)
}

fn campaign_read(loaded: bool, stats: usize, campaign_row: Option<fn(u32) -> Option<Option<i32>>>) -> Campaign {
    let tags = [TagNameRow { number: 0, tag: b"KQA".to_vec() }, TagNameRow { number: 1, tag: b"KQB".to_vec() }];
    let links = [CountryLinkRow { id: KQA, canonical_slot: 0 }, CountryLinkRow { id: KQB, canonical_slot: 1 }];
    let appearance = [CountryAppearanceRow { country: KQA, ..Default::default() }, CountryAppearanceRow { country: KQB, ..Default::default() }];
    let lexical = [
        LexicalTokenRow { token: 11, literal: b"zq_carbine_kit".to_vec() },
        LexicalTokenRow { token: 12, literal: b"zq_field_cannon".to_vec() },
        LexicalTokenRow { token: 21, literal: b"zq_foundry_works".to_vec() },
        LexicalTokenRow { token: 22, literal: b"zq_dockyard_guild".to_vec() },
        LexicalTokenRow { token: 23, literal: b"zq_orphan_org".to_vec() },
        LexicalTokenRow { token: 31, literal: b"zq_mass_tooling".to_vec() },
        LexicalTokenRow { token: UNSELECTED_POLICY, literal: b"undefined".to_vec() },
    ];
    let holders_at = |hour: u32| -> Vec<TagHolderRow> {
        if hour >= 26 {
            vec![holder("KQA", 0, 1, KQA), holder("KQB", 1, 0, KQB)]
        } else {
            vec![holder("KQA", 0, 0, KQA), holder("KQB", 1, 1, KQB)]
        }
    };
    let links_at = |hour: u32| -> Vec<CountryLinkRow> {
        if hour >= 26 {
            vec![CountryLinkRow { id: KQA, canonical_slot: 1 }, CountryLinkRow { id: KQB, canonical_slot: 0 }]
        } else {
            links.to_vec()
        }
    };
    let write = |synthetic: &mut replay_journal::synthetic::Synthetic, h: u32, run: u32| {
        match campaign_row.map(|row| row(h)) {
            Some(Some(start)) => snapshot(synthetic, TableId::Campaign, &[CampaignRow { id: b"campaign".to_vec(), start: start.into() }]),
            Some(None) => snapshot::<CampaignRow>(synthetic, TableId::Campaign, &[]),
            None => {}
        }
        snapshot(synthetic, TableId::TagNames, &tags);
        snapshot(synthetic, TableId::TagHolders, &holders_at(h));
        snapshot(synthetic, TableId::CountryLinks, &links_at(h));
        snapshot(synthetic, TableId::CountryAppearance, &appearance);
        snapshot(synthetic, TableId::LexicalTokens, &lexical);

        let obsolete_cannon = u8::from(h >= 2);
        let variants = [
            VariantDefinitionRow {
                id: CARBINE,
                equipment_token: 11,
                archetype_token: 11,
                creator_link: KQA,
                append_variant_name: 1,
                variant_name: b"Mk 2".to_vec(),
                icon_active: 1,
                icon_kind: 0,
                icon: b"GFX_zq_carbine".to_vec(),
                design: replay_data::rows::Recorded::Value(VariantDesignState {
                    stat_cache: VariantStatsRow::cache_stats_for(stats).map(|index| VariantStatEntry { index, value: i64::from(index) * 100_000 + 25_000 }).collect(),
                    ..Default::default()
                }),
                ..Default::default()
            },
            VariantDefinitionRow {
                id: CANNON,
                equipment_token: 12,
                archetype_token: 12,
                creator_link: KQA,
                obsolete: obsolete_cannon,
                display_name: b"Thunderer".to_vec(),
                icon_active: 1,
                icon_kind: 0,
                icon: b"GFX_zq_cannon".to_vec(),
                ..Default::default()
            },
            VariantDefinitionRow { id: GENERIC, equipment_token: 11, archetype_token: 11, creator_link: 0, ..Default::default() },
            VariantDefinitionRow { id: NO_TOKEN_VAR, equipment_token: 99, archetype_token: 99, creator_link: KQB, display_name: b"Nameless Type".to_vec(), ..Default::default() },
            VariantDefinitionRow { id: UNPLACED_VAR, equipment_token: 11, archetype_token: 11, creator_link: STRAY, display_name: b"Stray Gun".to_vec(), ..Default::default() },
            VariantDefinitionRow {
                id: PLAIN,
                equipment_token: 11,
                archetype_token: 11,
                creator_link: KQB,
                display_name: b"Plain Carbine".to_vec(),
                design: replay_data::rows::Recorded::Value(VariantDesignState::default()),
                ..Default::default()
            },
            VariantDefinitionRow {
                id: SHIP,
                equipment_token: 12,
                archetype_token: 12,
                creator_link: KQB,
                classifier_flags: dataset::variant_icons::CAPITAL_FLAG,
                display_name: b"Zeqq Cruiser".to_vec(),
                design: replay_data::rows::Recorded::Value(VariantDesignState {
                    stat_cache: VariantStatsRow::cache_stats_for(stats).map(|index| VariantStatEntry { index, value: if index == SHIP_SPEED { 3_150_000 } else { 0 } }).collect(),
                    ..Default::default()
                }),
                ..Default::default()
            },
            VariantDefinitionRow { id: OLD_SHIP, equipment_token: 12, archetype_token: 12, creator_link: KQB, classifier_flags: dataset::variant_icons::CAPITAL_FLAG, display_name: b"Zeqq Monitor".to_vec(), ..Default::default() },
        ];
        if h != 3 {
            snapshot(synthetic, TableId::VariantDefinitions, &variants);
        }
        snapshot(synthetic, TableId::VariantModules, &[VariantModuleRow { variant: CARBINE, source_ordinal: 0, slot: 1, definition_token: 11, definition_active: 1 }]);
        snapshot(synthetic, TableId::VariantUpgrades, &[VariantUpgradeRow { variant: CANNON, source_ordinal: 0, definition_token: 12, level: 2 }]);
        let mut lanes = [Some(1_250_000); 10];
        lanes[VariantStatsRow::RELIABILITY] = None;
        if h != 6 {
            snapshot(synthetic, TableId::VariantStats, &[VariantStatsRow { variant: CARBINE, values: lanes, organisation: FOUNDRY, ..Default::default() }, VariantStatsRow { variant: PLAIN, values: [Some(0); 10], ..Default::default() }]);
        }

        let org_rows = [
            IndustrialOrganisationRow { organisation: FOUNDRY, country: KQA, owner: KQA, token: 21, name: Vec::new(), icon: b"GFX_zq_foundry_explicit".to_vec(), ..Default::default() },
            IndustrialOrganisationRow { organisation: DOCKYARD_GUILD, country: KQA, owner: KQA, token: 22, name: Vec::new(), icon: Vec::new(), ..Default::default() },
            IndustrialOrganisationRow { organisation: MISSING_DETAILS_ORG, country: KQB, owner: KQB, token: 23, name: Vec::new(), icon: Vec::new(), ..Default::default() },
            IndustrialOrganisationRow { organisation: UNPLACED_ORG, country: STRAY, owner: STRAY, token: 21, name: Vec::new(), icon: Vec::new(), ..Default::default() },
        ];
        if h != 4 {
            snapshot(synthetic, TableId::IndustrialOrganisations, &org_rows);
        }
        let detail_rows = [
            IndustrialOrganisationDetailsRow {
                organisation: FOUNDRY,
                country: KQA,
                state: OrgState { size: 7, funds_raw: 123_450_000, points: 2, policy: 31, cooldown_hour: Some(BASE_HOUR + 72), ..Default::default() },
                unlocked: vec![1, 2, 3],
                ..Default::default()
            },
            IndustrialOrganisationDetailsRow {
                organisation: DOCKYARD_GUILD,
                country: KQA,
                state: OrgState { size: 4, funds_raw: 50_000, points: 0, policy: UNSELECTED_POLICY, cooldown_hour: None, ..Default::default() },
                unlocked: vec![1],
                ..Default::default()
            },
        ];
        if h != 5 {
            snapshot(synthetic, TableId::IndustrialOrganisationDetails, &detail_rows);
        }

        let line_rows = [
            ProductionLineRow {
                handle: LINE_A,
                country: KQA,
                kind: 0,
                variant: CARBINE,
                mio: FOUNDRY,
                active_factories: 12,
                requested_factories: 15,
                max_factories: 20,
                cost_raw: 200_000,
                speed_raw: 400_000,
                priority: 0,
                efficiency_raw: 1_638_400,
                ..Default::default()
            },
            ProductionLineRow {
                handle: LINE_B,
                country: KQA,
                kind: 0,
                variant: CANNON,
                mio: 0,
                active_factories: 5,
                requested_factories: 5,
                max_factories: 10,
                cost_raw: 500_000,
                speed_raw: 250_000,
                priority: 2,
                efficiency_raw: 3_276_800,
                ..Default::default()
            },
            ProductionLineRow {
                handle: LINE_ZERO_COST,
                country: KQB,
                kind: 0,
                variant: NO_TOKEN_VAR,
                mio: DOCKYARD_GUILD,
                active_factories: 3,
                requested_factories: 4,
                max_factories: 5,
                cost_raw: 0,
                speed_raw: 100_000,
                priority: 1,
                efficiency_raw: 32_768,
                ..Default::default()
            },
            ProductionLineRow {
                handle: LINE_UNPLACED,
                country: STRAY,
                kind: 0,
                variant: CARBINE,
                mio: 0,
                active_factories: 1,
                requested_factories: 1,
                max_factories: 1,
                cost_raw: 100_000,
                speed_raw: 100_000,
                priority: 0,
                efficiency_raw: 32_768,
                ..Default::default()
            },
        ];
        if h != 4 || loaded {
            snapshot(synthetic, TableId::ProductionLines, &line_rows);
        }
        let out_rows = [
            ProductionLineOutputRow { line: LINE_A, ordinal: 0, country: KQA, variant: CARBINE, mio: FOUNDRY, units: 300, since_hour: BASE_HOUR, observed_since_creation: true, ended: false, exact: true, ..Default::default() },
            ProductionLineOutputRow { line: LINE_A, ordinal: 1, country: KQA, variant: CARBINE, mio: FOUNDRY, units: 150, since_hour: BASE_HOUR + 1, observed_since_creation: true, ended: false, exact: true, ..Default::default() },
            ProductionLineOutputRow { line: LINE_A, ordinal: 2, country: KQA, variant: CARBINE, mio: FOUNDRY, units: 999, since_hour: BASE_HOUR, observed_since_creation: true, ended: true, exact: true, ..Default::default() },
            ProductionLineOutputRow {
                line: LINE_B,
                ordinal: 0,
                country: KQA,
                variant: CANNON,
                mio: 0,
                units: 80,
                since_hour: game_model::calendar::HOUR_EPOCH + 24 * 10,
                observed_since_creation: false,
                ended: false,
                exact: true,
                ..Default::default()
            },
            ProductionLineOutputRow { line: LINE_ZERO_COST, ordinal: 0, country: KQB, variant: NO_TOKEN_VAR, mio: 0, units: 10, since_hour: BASE_HOUR, observed_since_creation: true, ended: false, exact: false, ..Default::default() },
        ];
        let reloaded = [
            ProductionLineOutputRow { line: LINE_A, ordinal: 0, country: KQA, variant: CARBINE, mio: FOUNDRY, units: 20, since_hour: game_model::calendar::HOUR_EPOCH + 24 * 20, observed_since_creation: false, ended: false, exact: true, ..Default::default() },
            ProductionLineOutputRow { line: LINE_B, ordinal: 0, country: KQA, variant: CANNON, mio: 0, units: 5, since_hour: game_model::calendar::HOUR_EPOCH + 24 * 20, observed_since_creation: false, ended: false, exact: true, ..Default::default() },
        ];
        if run == 1 {
            snapshot(synthetic, TableId::ProductionLineOutput, &reloaded);
        } else if h != 5 || loaded {
            snapshot(synthetic, TableId::ProductionLineOutput, &out_rows);
        }
    };
    let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(SpriteDefs(None, stats)))), ..Facts::default() };
    if loaded {
        let recording = dataset::testing::recording_runs(&[(0, 3), (3, 3)], |synthetic, run, ordinal| write(synthetic, 3 * run + ordinal, run));
        return Campaign { recording, stretches: vec![(0, 0, 2), (1, 3, 5)], span: Span::new(0, 5).unwrap(), facts, witnessed: BTreeMap::new() };
    }
    let recording = recording(1, |synthetic, h| write(synthetic, h, 0));
    Campaign { recording, stretches: vec![(0, 0, 6), (0, 24, 27)], span: Span::new(0, 27).unwrap(), facts, witnessed: BTreeMap::new() }
}

fn states(campaign: &Campaign, dataset: &'static dataset::fold::Dataset) -> BTreeMap<i32, State> {
    let instance = dataset.descriptor.instance(dataset.descriptor.params([]).unwrap());
    dataset_fixtures::states(campaign, Registration::Chain(dataset), &instance)
}

fn name_key_at(campaign: &Campaign, dataset: &'static dataset::fold::Dataset, hour: i32, row: &str) -> dataset::keyed::NameKey {
    let instance = dataset.descriptor.instance(dataset.descriptor.params([]).unwrap());
    let &(run, first, _) = campaign.stretches.iter().find(|&&(_, first, last)| (first..=last).contains(&hour)).expect("a stretch holds the hour");
    let mut fold = (dataset.open)(&instance, &campaign.facts);
    let mut cursor = campaign.recording.cursor(run, dataset.inputs);
    for at in first..=hour {
        fold.hour(&cursor.at(at, at == first));
        fold.take(&mut Vec::new());
    }
    fold.keys().expect("the fold keeps its rows' name keys").get(&RowKey::new(row)).expect("the row has a name key")
}

fn cell<'a>(state: &'a State, key: &str, col: &str) -> &'a Cell {
    let row = state.table.position(&RowKey::new(key)).unwrap_or_else(|| panic!("missing row {key}; rows: {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
    let at = state.table.column(col).unwrap_or_else(|| panic!("missing column {col}"));
    state.table.cell(row, at)
}

fn project(view: &'static View, tag: Option<&str>, state: &State, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let given: Vec<(String, OptionValue)> = tag.into_iter().map(|t| ("country".to_owned(), OptionValue::Country(Some(Arc::from(t))))).collect();
    project_with(view, given, state, &Beside::NONE, hour)
}

fn project_with(view: &'static View, given: Vec<(String, OptionValue)>, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let options = view.options(given).unwrap();
    let (Program::Table(f) | Program::Stamped(views::Stamped::Table(f))) = view.program else { panic!("expected table view") };
    f(&options, state, &Population::default(), beside, hour)
}

#[test]
fn production_lines_dataset_and_view_compute_rates_outputs_mios_refusals_and_rekey() {
    let campaign = campaign();
    let by_hour = states(&campaign, &lines::DATASET);

    let h0 = &by_hour[&BASE_HOUR];
    assert_eq!(h0.population.unplaced, 1, "stray country line is counted unplaced");
    let row_a = format!("KQA#0/{LINE_A}");
    assert_eq!(cell(h0, &row_a, NAME.key), &Cell::Text(TextValue::Known(Text::new("Keqqa pattern carbine Mk 2").unwrap())));
    assert_eq!(cell(h0, &row_a, ART.key), &Cell::Art(dataset::art::equipment(dataset::art::EquipmentIcon::Sprite("GFX_zq_carbine"), "Keqqa pattern carbine Mk 2")));
    assert_eq!(cell(h0, &row_a, designs::EQUIPMENT.key), &Cell::Text(TextValue::Known(Text::new("Zeqq carbine").unwrap())), "a line names its design's equipment type as production.designs does");
    assert_eq!(cell(h0, &row_a, lines::ACTIVE.key), &Cell::Value(Value::known(Fixed::from(12))));
    assert_eq!(cell(h0, &row_a, lines::MAX.key), &Cell::Value(Value::known(Fixed::from(20))));
    assert_eq!(cell(h0, &row_a, lines::REQUESTED.key), &Cell::Value(Value::known(Fixed::from(15))));
    assert_eq!(cell(h0, &row_a, lines::EFFICIENCY.key), &Cell::Value(Value::known(Fixed::from(50))));
    assert_eq!(cell(h0, &row_a, lines::OUTPUT.key), &Cell::Value(Value::known(Fixed::new(1_400_000, 5).unwrap())));
    assert_eq!(cell(h0, &row_a, lines::PRODUCED.key), &Cell::Value(Value::known(Fixed::from(450))), "sums active output rows and skips ended rows");
    assert_eq!(cell(h0, &row_a, lines::PRIORITY.key), &Cell::Value(Value::known(Fixed::from(1))));
    assert_eq!(cell(h0, &row_a, lines::COST.key), &Cell::Value(Value::known(Fixed::new(200_000, 5).unwrap())));
    assert_eq!(cell(h0, &row_a, lines::MIO.key), &Cell::Text(TextValue::Known(Text::new("Zeqq Iron Foundry").unwrap())));
    assert_eq!(cell(h0, &row_a, lines::MIO_ART.key), &Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::sprite("GFX_zq_foundry_explicit", "Zeqq Iron Foundry"))));
    let key = name_key_at(&campaign, &lines::DATASET, BASE_HOUR, &row_a);
    let Some(dataset::keyed::Named::Cells(named)) = lines::named(&campaign.facts, &row_a, Some(&key), BASE_HOUR) else { panic!("the reader names the line from its key") };
    assert!(named.contains(cell(h0, &row_a, designs::EQUIPMENT.key)), "the reader names the equipment type from the row's key as the fold names it, because the recorder writes the row with no localisation: {named:?}");
    assert_eq!(named[named.len() - 2..], [cell(h0, &row_a, lines::MIO_ART.key).clone(), cell(h0, &row_a, lines::MIO.key).clone()], "and names and pictures the organisation as the fold does, last, from its localisation key and owner");
    let dataset::keyed::NameKey::List(parts) = &key else { panic!("a line's name key is its design and organisation") };
    let recorded = |text: &str| dataset::keyed::NameKey::Recorded(Arc::from(text));
    let before = dataset::keyed::NameKey::List(vec![parts[0].clone(), dataset::keyed::NameKey::List(vec![dataset::keyed::NameKey::Code(0), recorded("zq_foundry_works"), dataset::keyed::NameKey::List(vec![recorded("GFX_zq_foundry_explicit")]), dataset::keyed::NameKey::List(vec![recorded("GFX_zq_foundry_explicit")])])]);
    let Some(dataset::keyed::Named::Cells(old)) = lines::named(&campaign.facts, &row_a, Some(&before), BASE_HOUR) else { panic!("a line stored before organisations were keyed by name still reads") };
    assert_eq!(old.len(), named.len() - 1, "an old key answers every column but the organisation's name, so its stored name stays as it was: {old:?}");
    assert!(matches!(old.last(), Some(Cell::Art(_))), "and still pictures the organisation: {old:?}");
    let none = name_key_at(&campaign, &lines::DATASET, BASE_HOUR, &format!("KQA#0/{LINE_B}"));
    let Some(dataset::keyed::Named::Cells(unassigned)) = lines::named(&campaign.facts, &row_a, Some(&none), BASE_HOUR) else { panic!("a line with no organisation reads") };
    assert_eq!(unassigned.last(), Some(&Cell::Empty), "a line with no organisation has no icon and keeps its stored not-applicable name");

    let row_b = format!("KQA#0/{LINE_B}");
    assert_eq!(cell(h0, &row_b, lines::EFFICIENCY.key), &Cell::Value(Value::known(Fixed::from(100))));
    assert_eq!(cell(h0, &row_b, lines::OUTPUT.key), &Cell::Value(Value::known(Fixed::new(350_000, 5).unwrap())));
    assert!(matches!(cell(h0, &row_b, lines::PRODUCED.key), Cell::Value(Value::Partial { value, reason, bound: Bound::Partial }) if *value == Fixed::from(80) && reason.as_str().contains("Counted since")));
    let base = campaign_of(false, 78);
    let started = Campaign { facts: Facts { definitions: Arc::new(Definitions::with_source(Arc::new(SpriteDefs(Some(game_model::calendar::HOUR_EPOCH + 24 * 10), 78)))), ..base.facts.clone() }, ..base };
    assert_eq!(cell(&states(&started, &lines::DATASET)[&0], &row_b, lines::PRODUCED.key), &Cell::Value(Value::known(Fixed::from(80))), "a line counted since the game's first hour, NGame.START_DATE, was counted its whole life: nothing was made before the game began");
    assert!(matches!(cell(h0, &row_b, lines::MIO.key), Cell::Text(TextValue::NotApplicable(_))));

    let row_zero = format!("KQB#1/{LINE_ZERO_COST}");
    assert!(matches!(cell(h0, &row_zero, lines::OUTPUT.key), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("not positive")));
    assert!(matches!(cell(h0, &row_zero, lines::PRODUCED.key), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("Inexact")));

    let h4 = &by_hour[&(BASE_HOUR + 4)];
    assert!(h4.missing.as_deref().is_some_and(|m| m.ends_with("at this hour")), "missing ProductionLines refuses the hour");
    let h5 = &by_hour[&(BASE_HOUR + 5)];
    assert!(h5.missing.is_none(), "missing ProductionLineOutput keeps line rows and marks Produced not recorded");
    assert!(matches!(cell(h5, &row_a, lines::PRODUCED.key), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("Units made")));

    let h26 = &by_hour[&(BASE_HOUR + 26)];
    assert!(h26.table.position(&RowKey::new(format!("KQA#1/{LINE_A}"))).is_some(), "re-keys line row when KQA moves to slot 1");

    let view = &lines_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("production-lines", "default", "Production Lines", "Economy", "Table"));
    assert!(project(view, None, h0, BASE_HOUR).unwrap_err() == views::common::choose_country());
    let model = project(view, Some("KQA"), h0, BASE_HOUR).unwrap();
    let keys = widget_models::table::default_sorted_keys(&model);
    assert_eq!(keys.iter().map(RowKey::as_str).collect::<Vec<_>>(), [row_a.as_str(), row_b.as_str()], "sorted descending by active factories");
    let factories = model.columns().iter().position(|c| &*c.key == lines::ACTIVE.key).unwrap();
    assert_eq!(model.look(factories).kind, widget_models::table::Kind::OutOf, "factories read as assigned of requested");
    assert!(model.columns().iter().all(|c| ![lines::MAX.key, lines::REQUESTED.key].contains(&&*c.key)), "the maximum and requested factories are not columns of their own");
    let at = model.rows().position(&RowKey::new(row_a)).unwrap();
    let widget_models::table::TableCell::Who(design) = model.rows().cell(at, 1) else { panic!("the first column names the design") };
    assert_eq!(design.sub, Some(TextValue::Known(Text::new("Zeqq carbine").unwrap())), "the design's name is drawn over its equipment type");
    let widget_models::table::TableCell::Figure(figure) = model.rows().cell(at, factories) else { panic!("factories is a figure") };
    assert_eq!((&figure.value, &figure.of), (&Value::known(Fixed::from(12)), &Some(Value::known(Fixed::from(15)))));
    assert_eq!(figure.tips.iter().map(|tip| (&*tip.label, &tip.figure)).collect::<Vec<_>>(), [("Max Factories", &widget_models::table::TipFigure::Value(Value::known(Fixed::from(20)), widget_data::Format::Integer))], "the assignable maximum is a hover fact");
}

#[test]
fn a_line_keeps_the_campaign_start_across_a_handover_once_its_row_is_gone_and_is_judged_again_when_it_changes() {
    let row: fn(u32) -> Option<Option<i32>> = |h| match h {
        0..=1 => Some(Some(game_model::calendar::HOUR_EPOCH + 24 * 10)),
        2..=8 => None,
        _ => Some(Some(game_model::calendar::HOUR_EPOCH)),
    };
    let campaign = Campaign { stretches: vec![(0, 0, 12)], span: Span::new(0, 12).unwrap(), ..campaign_read(false, 78, Some(row)) };
    let row_b = format!("KQA#0/{LINE_B}");
    let by_hour = states(&campaign, &lines::DATASET);
    assert_eq!(cell(&by_hour[&8], &row_b, lines::PRODUCED.key), &Cell::Value(Value::known(Fixed::from(80))), "the line was first counted at the campaign's own start, read before the Campaign row was gone, so it was counted its whole life");
    assert!(
        matches!(cell(&by_hour[&9], &row_b, lines::PRODUCED.key), Cell::Value(Value::Partial { value, reason, bound: Bound::Partial }) if *value == Fixed::from(80) && reason.as_str().contains("Counted since")),
        "a start that comes back after the line was first counted makes it counted only since then, at that hour, though nothing else changed: {:?}",
        cell(&by_hour[&9], &row_b, lines::PRODUCED.key)
    );
    let instance = lines::DATASET.descriptor.instance(lines::DATASET.descriptor.params([]).unwrap());
    dataset_fixtures::hands_over(&campaign, Registration::Chain(&lines::DATASET), &instance).unwrap();
}

#[test]
fn a_production_lines_output_carries_across_a_load() {
    let by_hour = states(&campaign_of(true, 78), &lines::DATASET);
    let row_a = format!("KQA#0/{LINE_A}");
    let row_b = format!("KQA#0/{LINE_B}");
    assert_eq!(cell(&by_hour[&2], &row_a, lines::PRODUCED.key), &Cell::Value(Value::known(Fixed::from(450))));
    let first_hour = format!("An hour on {} was only partly recorded, so anything in it may not be counted", widget_data::date::format_day(3));
    assert_eq!(
        cell(&by_hour[&5], &row_a, lines::PRODUCED.key),
        &Cell::Value(Value::partial(Fixed::from(470), dataset::rows::reason(&first_hour), Bound::AtLeast)),
        "the line's units so far are carried on, and a run that starts the hour after its parent's last misses the update its first read follows"
    );
    let since_and_lost = format!("Counted since 11 Jan 0; earlier output was not recorded; {first_hour}");
    assert!(
        matches!(cell(&by_hour[&5], &row_b, lines::PRODUCED.key), Cell::Value(Value::Partial { value, reason, bound: Bound::AtLeast }) if *value == Fixed::from(85) && reason.as_str() == since_and_lost),
        "a line first seen before the recording keeps its first count date across the load: {:?}",
        cell(&by_hour[&5], &row_b, lines::PRODUCED.key)
    );
}

#[test]
fn equipment_designs_dataset_and_view_track_obsolete_state_types_and_refusals() {
    let campaign = campaign();
    let by_hour = states(&campaign, &designs::DATASET);

    let h0 = &by_hour[&BASE_HOUR];
    assert_eq!(h0.population.unplaced, 1, "stray creator design is unplaced");
    assert!(h0.table.rows().iter().all(|r| !r.key.as_str().ends_with(&format!("/{GENERIC}"))), "generic template with creator_link == 0 is omitted");
    let carbine_key = format!("KQA#0/{CARBINE}");
    let cannon_key = format!("KQA#0/{CANNON}");
    let unknown_key = format!("KQB#1/{NO_TOKEN_VAR}");
    assert_eq!(cell(h0, &carbine_key, NAME.key), &Cell::Text(TextValue::Known(Text::new("Keqqa pattern carbine Mk 2").unwrap())));
    assert_eq!(cell(h0, &carbine_key, designs::EQUIPMENT.key), &Cell::Text(TextValue::Known(Text::new("Zeqq carbine").unwrap())));
    assert_eq!(cell(h0, &carbine_key, designs::STATE.key), &Cell::Text(TextValue::Known(Text::new("Current").unwrap())));
    assert_eq!(cell(h0, &cannon_key, designs::STATE.key), &Cell::Text(TextValue::Known(Text::new("Current").unwrap())));
    assert!(matches!(cell(h0, &unknown_key, designs::EQUIPMENT.key), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("name was not recorded")));

    let h2 = &by_hour[&(BASE_HOUR + 2)];
    assert_eq!(cell(h2, &cannon_key, designs::STATE.key), &Cell::Text(TextValue::Known(Text::new("Obsolete").unwrap())));

    let h3 = &by_hour[&(BASE_HOUR + 3)];
    assert!(h3.missing.as_deref().is_some_and(|m| m.ends_with("at this hour")));

    assert_eq!(cell(h0, &carbine_key, designs::CUSTOMISABLE.key), &Cell::Value(Value::known(Fixed::from(1))), "a design with module rows can be customised");
    assert_eq!(cell(h0, &cannon_key, designs::CUSTOMISABLE.key), &Cell::Value(Value::known(Fixed::from(1))), "so can a design with upgrade rows");
    assert_eq!(cell(h0, &unknown_key, designs::CUSTOMISABLE.key), &Cell::Value(Value::Zero), "a design with neither cannot");
    assert_eq!(cell(h0, &carbine_key, designs::COST.key), &Cell::Value(Value::known(Fixed::from_i64(1_250_000, 5).unwrap())), "the cached build cost is the design's cost");
    assert_eq!(cell(h0, &carbine_key, designs::SPEED.key), &Cell::Value(Value::known(Fixed::from_i64(1_250_000, 5).unwrap())));
    assert!(matches!(cell(h0, &carbine_key, designs::RELIABILITY.key), Cell::Value(Value::NotRecorded(_))), "a stat the game holds no cached value for is not recorded, never zero");
    assert_eq!(cell(h0, &format!("KQB#1/{SHIP}"), designs::SPEED.key), &Cell::Value(Value::known(Fixed::from_i64(3_150_000, 5).unwrap())), "a ship's speed is its naval speed in the design's own stat cache");
    assert!(matches!(cell(h0, &format!("KQB#1/{OLD_SHIP}"), designs::SPEED.key), Cell::Value(Value::NotRecorded(why)) if why.as_str() == "This recording was made before the recorder kept ship speeds"), "a ship from a recording without stat caches says so: {:?}", cell(h0, &format!("KQB#1/{OLD_SHIP}"), designs::SPEED.key));
    assert!(matches!(cell(h0, &cannon_key, designs::COST.key), Cell::Value(Value::NotRecorded(_))), "a design with no stats row is not recorded");
    assert_eq!(cell(h0, &carbine_key, designs::MIO.key), &Cell::Text(TextValue::Known(Text::new("Zeqq Iron Foundry").unwrap())), "the design company is named as the organisations name it");
    assert_eq!(cell(h0, &carbine_key, designs::MIO_ART.key), &Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::sprite("GFX_zq_foundry_explicit", "Zeqq Iron Foundry"))), "and drawn with the organisation's own icon");
    assert!(matches!(cell(h0, &cannon_key, designs::MIO.key), Cell::Text(TextValue::NotRecorded(_))), "a design whose stats are not recorded has no known design company, never none");
    assert!(matches!(cell(&by_hour[&(BASE_HOUR + 4)], &carbine_key, designs::MIO.key), Cell::Text(TextValue::NotRecorded(_))), "an hour without the organisations names no design company");

    let view = &designs_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("equipment-designs", "default", "Equipment Designs", "Economy", "Table"));
    assert!(project(view, None, h2, BASE_HOUR + 2).unwrap_err() == views::common::choose_country());
    let model = project(view, Some("KQA"), h2, BASE_HOUR + 2).unwrap();
    let keys: Vec<&str> = (0..model.len()).map(|row| model.rows().key(row).as_str()).collect();
    let group = keys.iter().copied().find(|key| key.starts_with("category:") && !key.ends_with("/obsolete")).expect("customisable designs sit under their production category");
    let folded = format!("{group}/obsolete");
    let parent = |key: &str| model.rows().info(model.rows().position(&RowKey::from(key)).unwrap()).parent.as_ref().map(|parent| parent.as_str().to_owned());
    assert_eq!(parent(&carbine_key).as_deref(), Some(group), "a current design sits under its category");
    assert_eq!(parent(&cannon_key).as_deref(), Some(folded.as_str()), "an obsolete design is folded under its category's obsolete row");
    assert_eq!(parent(&folded).as_deref(), Some(group));
    let at = |key: &str| keys.iter().position(|k| *k == key).unwrap();
    assert!(at(&carbine_key) < at(&folded), "the obsolete row closes its category, after every current design, so no current design reads as obsolete");
    assert!(model.columns().iter().all(|c| &*c.key != designs::EQUIPMENT.key && &*c.key != designs::STATE.key), "the type and state are hover facts, not columns");
    for (key, variant) in [(&carbine_key, CARBINE), (&cannon_key, CANNON)] {
        assert_eq!(linked(&model, key), Some((designs_view::DETAIL.to_owned(), format!("design:{variant}"))), "a design row opens the equipment designer for its variant");
    }
    let other = project(view, Some("KQB"), h2, BASE_HOUR + 2).unwrap();
    assert!((0..other.len()).all(|row| other.rows().key(row).as_str() != unknown_key), "a design the game does not let the country customise is not listed");
    let company = model.columns().iter().position(|c| &*c.key == designs::MIO.key).expect("the design company is a column");
    let carbine_row = model.rows().position(&RowKey::from(carbine_key.as_str())).unwrap();
    assert!(matches!(model.rows().cell(carbine_row, company), widget_models::table::TableCell::Mark(_)), "a design built by a design company shows its icon");
    assert_eq!(model.spec().end_note.as_deref(), Some("1 Current \u{b7} 1 Obsolete \u{b7} 1 By An MIO, 1 Not Recorded"), "the foot counts the designs by a design company and names those it cannot tell");

    let all = |tag: &str| project_with(view, vec![("country".to_owned(), OptionValue::Country(Some(Arc::from(tag)))), (designs_view::SHOW_ALL.name.to_owned(), OptionValue::Toggle(true))], h2, &Beside::NONE, BASE_HOUR + 2).unwrap();
    assert!(designs_view::DEFAULT.options.iter().any(|o| o.name == designs_view::SHOW_ALL.name && o.kind == views::OptionKind::Toggle { default: false }), "Show All Equipment is a gear switch, off by default");
    let every = all("KQB");
    let plain_key = format!("KQB#1/{PLAIN}");
    assert!(every.rows().position(&RowKey::from(plain_key.as_str())).is_some(), "with Show All Equipment a design the game does not let the country customise is listed");
    assert_eq!(linked(&every, &plain_key), None, "a design the game has no designer for opens no designer window");
    let plain_row = every.rows().position(&RowKey::from(plain_key.as_str())).unwrap();
    let figure = |key: &str| match every.rows().cell(plain_row, every.columns().iter().position(|c| &*c.key == key).unwrap()) {
        TableCell::Figure(f) => f.value.clone(),
        other => panic!("expected a figure, got {other:?}"),
    };
    for key in [designs::RELIABILITY.key, designs::SPEED.key] {
        assert!(matches!(figure(key), Value::NotApplicable(why) if why.as_str() == designs::UNLISTED), "a {key} held as zero is blank, as the production tooltip leaves it out: {:?}", figure(key));
    }
    assert_eq!(figure(designs::COST.key), Value::Zero, "the tooltip shows the build cost even at zero");
    assert!(every.spec().end_note.as_deref().is_some_and(|note| note.contains("0 Customisable")), "the foot counts the customisable designs while every design shows: {:?}", every.spec().end_note);
    let kqa = all("KQA");
    assert_eq!(linked(&kqa, &carbine_key), Some((designs_view::DETAIL.to_owned(), format!("design:{CARBINE}"))), "a customisable design still opens its designer");
    let row = kqa.rows().position(&RowKey::from(carbine_key.as_str())).unwrap();
    assert_eq!(kqa.rows().info(row).collect.as_ref().map(|c| (&*c.into, &*c.option)), Some((design_comparison::KIND, design_comparison::DESIGNS_OPTION.name)), "every design row can be added to the page's design comparison");
}

#[test]
fn every_designs_stats_come_from_its_stat_cache_and_lanes_and_name_what_is_not_recorded() {
    let by_hour = states(&campaign(), &design_stats::DATASET);
    let h0 = &by_hour[&BASE_HOUR];
    assert_eq!(h0.population.unplaced, 1, "the stray creator's design is unplaced");
    let carbine = |keyword: &str| cell(h0, &format!("KQA#0/{CARBINE}/{keyword}"), design_stats::VALUE.key);
    assert_eq!(carbine("zq_stat_3"), &Cell::Value(Value::known(Fixed::from_i64(325_000, 5).unwrap())), "a cache stat is the game's own value");
    assert_eq!(cell(h0, &format!("KQA#0/{CARBINE}/zq_stat_3"), design_stats::STAT.key), &Cell::Text(TextValue::Known(Text::new("Zeqq Bite").unwrap())), "the stat is named through the recording's localisation");
    assert_eq!(cell(h0, &format!("KQA#0/{CARBINE}/zq_stat_4"), design_stats::STAT.key), &Cell::Text(TextValue::Known(Text::new("zq_stat_4").unwrap())), "an unlocalised stat shows its keyword");
    assert_eq!(carbine("zq_stat_77"), &Cell::Value(Value::known(Fixed::from_i64(1_250_000, 5).unwrap())), "build cost is the VariantStats lane");
    assert!(matches!(carbine("zq_stat_65"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("could not be checked")), "a withheld lane is not recorded, never zero");
    let cannon = |keyword: &str| cell(h0, &format!("KQA#0/{CANNON}/{keyword}"), design_stats::VALUE.key);
    assert!(matches!(cannon("zq_stat_3"), Cell::Value(Value::NotRecorded(why)) if why.as_str() == "This recording was made before the recorder kept every stat of every design"), "a design recorded without its stat cache is not recorded: {:?}", cannon("zq_stat_3"));
    assert!(matches!(cannon("zq_stat_77"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("stats were not recorded at this hour")));
    assert_eq!(h0.table.rows().iter().filter(|row| row.key.as_str().starts_with(&format!("KQA#0/{CARBINE}/"))).count(), 78, "one row for every stat");
    assert!(by_hour[&(BASE_HOUR + 3)].missing.as_deref().is_some_and(|m| m.ends_with("at this hour")));
    let lane = VariantStatsRow::LANE_STATS[0];
    let plain = |stat: u32| cell(h0, &format!("KQB#1/{PLAIN}/zq_stat_{stat}"), design_stats::VALUE.key);
    assert!(matches!(plain(lane), Cell::Value(Value::NotApplicable(why)) if why.as_str() == designs::UNLISTED), "a stat the game holds as zero is one its production tooltip does not list: {:?}", plain(lane));
    assert_eq!(plain(77), &Cell::Value(Value::Zero), "the tooltip lists the build cost on its own line even at zero");
    assert!(matches!(plain(3), Cell::Value(Value::NotRecorded(why)) if why.as_str() == "This recording was made before the recorder kept every stat of every design"), "a stat outside the lanes of a design with no stat cache is not recorded, never zero: {:?}", plain(3));
    let h6 = &by_hour[&(BASE_HOUR + 6)];
    assert_eq!(cell(h6, &format!("KQA#0/{CARBINE}/zq_stat_3"), design_stats::VALUE.key), &Cell::Value(Value::known(Fixed::from_i64(325_000, 5).unwrap())), "the stat cache stands without VariantStats");
    assert!(matches!(cell(h6, &format!("KQA#0/{CARBINE}/zq_stat_77"), design_stats::VALUE.key), Cell::Value(Value::NotRecorded(_))), "a lane is not recorded while VariantStats is not complete");

    let extended = states(&campaign_of(false, 79), &design_stats::DATASET);
    let updated = &extended[&BASE_HOUR];
    assert_eq!(cell(updated, &format!("KQA#0/{CARBINE}/zq_stat_77"), design_stats::VALUE.key), carbine("zq_stat_77"));
    assert_eq!(cell(updated, &format!("KQA#0/{CARBINE}/max_strength_factor"), design_stats::VALUE.key), &Cell::Value(Value::known(Fixed::from_i64(7_825_000, 5).unwrap())));
}

fn linked(model: &TableModel, key: &str) -> Option<(String, String)> {
    let row = model.rows().position(&RowKey::from(key))?;
    model.rows().info(row).detail.as_ref().map(|d| (d.detail.to_string(), d.subject.to_string()))
}

#[test]
fn industrial_organisations_dataset_and_view_track_details_policies_cooldowns_and_sprites() {
    let campaign = campaign();
    let by_hour = states(&campaign, &organisations::DATASET);

    let h0 = &by_hour[&BASE_HOUR];
    assert_eq!(h0.population.unplaced, 1, "stray org is unplaced");
    let foundry_key = format!("KQA#0/{FOUNDRY}");
    let guild_key = format!("KQA#0/{DOCKYARD_GUILD}");
    let orphan_key = format!("KQB#1/{MISSING_DETAILS_ORG}");

    assert_eq!(cell(h0, &foundry_key, NAME.key), &Cell::Text(TextValue::Known(Text::new("Zeqq Iron Foundry").unwrap())));
    assert_eq!(cell(h0, &foundry_key, ART.key), &Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::sprite("GFX_zq_foundry_explicit", "Zeqq Iron Foundry"))));
    assert_eq!(cell(h0, &foundry_key, organisations::SIZE.key), &Cell::Value(Value::known(Fixed::from(7))));
    assert_eq!(cell(h0, &foundry_key, organisations::FUNDS.key), &Cell::Value(Value::known(Fixed::from(1_234))));
    assert_eq!(cell(h0, &foundry_key, organisations::TRAITS.key), &Cell::Value(Value::known(Fixed::from(3))));
    assert_eq!(cell(h0, &foundry_key, organisations::POLICY.key), &Cell::Text(TextValue::Known(Text::new("Mass Tooling Policy").unwrap())));
    assert_eq!(cell(h0, &foundry_key, organisations::POINTS.key), &Cell::Value(Value::known(Fixed::from(2))));
    assert_eq!(cell(h0, &foundry_key, organisations::COOLDOWN.key), &Cell::Value(Value::known(Fixed::from(3))));

    assert_eq!(cell(h0, &guild_key, NAME.key), &Cell::Text(TextValue::Known(Text::new("Keqqa Marine Guild").unwrap())), "owner tag localisation takes precedence");
    assert_eq!(cell(h0, &guild_key, ART.key), &Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::sprite("GFX_KQA_zq_dockyard_guild", "Keqqa Marine Guild"))));
    assert_eq!(cell(h0, &guild_key, organisations::FUNDS.key), &Cell::Value(Value::known(Fixed::ZERO)));
    assert_eq!(cell(h0, &guild_key, organisations::POLICY.key), &Cell::Text(TextValue::Known(Text::new("None").unwrap())));
    assert!(matches!(cell(h0, &guild_key, organisations::COOLDOWN.key), Cell::Value(Value::NotApplicable(_))));

    assert!(matches!(cell(h0, &orphan_key, organisations::SIZE.key), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("not recorded")));

    let h24 = &by_hour[&(BASE_HOUR + 24)];
    assert_eq!(cell(h24, &foundry_key, organisations::COOLDOWN.key), &Cell::Value(Value::known(Fixed::from(2))), "cooldown counts down by one day after 24 hours");

    let h4 = &by_hour[&(BASE_HOUR + 4)];
    assert!(h4.missing.as_deref().is_some_and(|m| m.ends_with("at this hour")));
    let h5 = &by_hour[&(BASE_HOUR + 5)];
    assert!(h5.missing.is_none());
    assert!(matches!(cell(h5, &foundry_key, organisations::SIZE.key), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("Organisation sizes, funds and policies are")));

    let view = &organisations_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("industrial-organisations", "default", "Industrial Organisations", "Economy", "Table"));
    assert!(project(view, None, h0, BASE_HOUR).unwrap_err() == views::common::choose_country());
    let model = project(view, Some("KQA"), h0, BASE_HOUR).unwrap();
    let keys = widget_models::table::default_sorted_keys(&model);
    assert_eq!(keys.iter().map(RowKey::as_str).collect::<Vec<_>>(), [foundry_key.as_str(), guild_key.as_str()], "sorted descending by size");
    let columns: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    let at = |key: &str| columns.iter().position(|c| *c == key);
    assert!(at(organisations::POINTS.key) < at(organisations::TRAITS.key), "unspent points come before traits, so they show while room is short: {columns:?}");
    let every_unset = (0..h0.table.len()).filter(|&row| h0.table.rows()[row].key.as_str().starts_with("KQA#")).all(|row| matches!(h0.table.cell(row, h0.table.column(organisations::POLICY.key).unwrap()), Cell::Text(TextValue::Known(t)) if t.as_str() == "None"));
    assert_eq!(at(organisations::POLICY.key).is_none(), every_unset, "a policy column that would read None on every row is left out");
    for (key, organisation) in [(&foundry_key, FOUNDRY), (&guild_key, DOCKYARD_GUILD)] {
        assert_eq!(linked(&model, key), Some((organisations_view::DETAIL.to_owned(), format!("mio:{organisation}"))), "an organisation row opens its organisation's window");
    }
}

struct Nationalised(Names);

impl dataset::NameSource for Nationalised {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        match key {
            "zq_foundry_works" => Err("localisation zq_foundry_works holds the scripted expression \"[ZQ_foundry_name]\"".to_owned()),
            _ => self.0.get(key),
        }
    }

    fn scripted(&self, key: &str, _: &[(&str, dataset::Arg<'_>)]) -> Option<String> {
        (key == "zq_foundry_works").then(|| "[ZQ_foundry_name]".to_owned())
    }

    fn digest(&self, _: &mut dataset::definitions::Hasher) {}
}

struct Owners;

impl dataset::ScriptedSource for Owners {
    fn expand(&self, scope: dataset::Scope<'_>, hour: i32, key: &str, _: &str) -> Result<String, String> {
        match scope {
            dataset::Scope::Tag("KQA") => Ok(format!("Keqqa State Foundry ({hour})")),
            _ => Err(format!("localisation {key}: {scope:?} is not held")),
        }
    }
}

#[test]
fn an_organisation_named_by_scripted_text_is_evaluated_for_its_owner() {
    let mut campaign = campaign();
    campaign.facts.names = Arc::new(Names::with_source(Arc::new(Nationalised(names()))));
    campaign.facts.scripted = Arc::new(dataset::Scripted::with_source(Arc::new(Owners)));
    let foundry = format!("KQA#0/{FOUNDRY}");
    let by_hour = states(&campaign, &organisations::DATASET);
    assert_eq!(cell(&by_hour[&BASE_HOUR], &foundry, NAME.key), &Cell::Text(TextValue::Known(Text::new("Keqqa State Foundry (0)").unwrap())));
}

#[test]
fn stat_panels_carry_the_games_polarity_names_and_panels() {
    let by_hour = states(&campaign(), &dataset::stat_panels::DATASET);
    let h0 = &by_hour[&BASE_HOUR];
    let higher = |key: &str| cell(h0, key, dataset::stat_panels::HIGHER.key).clone();
    assert_eq!(higher("equipment/zq_stat_3"), Cell::Value(Value::known(Fixed::from(1))), "the recorded stat table says a higher value is better");
    assert!(matches!(higher("equipment/zq_stat_77"), Cell::Value(v) if v.measured().is_some_and(Fixed::is_zero)), "and here that a lower value is better");
    assert!(matches!(higher("division/manpower"), Cell::Value(Value::NotApplicable(_))), "a template stat the table does not hold has no direction, never a guessed one");
    assert_eq!(cell(h0, "equipment/zq_stat_77", dataset::stat_panels::NAME.key), &Cell::Text(TextValue::Known(Text::new("Zeqq Cost").unwrap())), "the game's trailing colon is trimmed");
    assert_eq!(cell(h0, "equipment/zq_stat_4", dataset::stat_panels::NAME.key), &Cell::Text(TextValue::Known(Text::new("ZQ_STAT_4").unwrap())), "an unlocalised stat shows its localisation key");
    let extended = states(&campaign_of(false, 79), &dataset::stat_panels::DATASET);
    assert_eq!(cell(&extended[&BASE_HOUR], "equipment/max_strength_factor", dataset::stat_panels::PERCENT.key), &Cell::Value(Value::known(Fixed::from(1))));
}

#[test]
fn a_design_comparison_reads_designs_from_any_country_and_marks_those_absent() {
    let campaign = campaign();
    let stats = states(&campaign, &design_stats::DATASET);
    let designs = states(&campaign, &designs::DATASET);
    let panels = states(&campaign, &dataset::stat_panels::DATASET);
    let countries = states(&campaign, &dataset::countries::DATASET);
    let sides = [Side::Read(Arc::new(designs[&BASE_HOUR].clone())), Side::Read(Arc::new(panels[&BASE_HOUR].clone())), Side::Read(Arc::new(countries[&BASE_HOUR].clone()))];
    let beside = Beside::new(design_comparison::DEFAULT.beside(), &sides);
    let picked = [format!("KQA#0/{CARBINE}"), format!("KQB#1/{PLAIN}"), format!("KQA#0/{GENERIC}")];
    let given = vec![(design_comparison::DESIGNS_OPTION.name.to_owned(), OptionValue::Rows(picked.iter().map(|key| Arc::from(key.as_str())).collect()))];
    let unset = design_comparison::DEFAULT.options(Vec::new()).unwrap();
    assert_eq!(design_comparison::DEFAULT.prompt(&unset), Some(widget_data::body::Choice::Row { prompt: None, action: "Choose Designs" }), "with no design picked the body is the one Choose Designs button");
    let model = project_with(&design_comparison::DEFAULT, given, &stats[&BASE_HOUR], &beside, BASE_HOUR).unwrap();
    let columns: Vec<(&str, &str)> = model.columns().iter().zip(model.spec().looks.iter()).filter(|(_, look)| look.subject.is_some()).map(|(c, _)| (&*c.key, &*c.label)).collect();
    assert_eq!(columns.iter().map(|(key, _)| (*key).to_owned()).collect::<Vec<_>>(), picked.to_vec(), "one column per picked design, from either country, in the order they were added");
    assert_eq!(columns[2].1, views::compare::NOT_AT_THIS_DATE, "a design not in the recording at the hour keeps its column and says so");
    let marks: Vec<Option<&str>> = model.spec().looks.iter().filter_map(|look| look.subject.as_ref()).map(|s| s.mark.as_deref()).collect();
    assert_eq!(marks, [Some(views::compare::BASELINE), None, None], "the first design present is the baseline");
    assert_eq!(model.spec().picks.as_deref(), Some(design_comparison::DESIGNS_OPTION.name), "head buttons rewrite the widget's own picks");
    let stat = |keyword: &str, column: usize| {
        let row = model.rows().position(&RowKey::new(format!("stat:{keyword}"))).unwrap_or_else(|| panic!("no row for {keyword}"));
        let col = model.columns().iter().position(|c| *c.key == picked[column]).unwrap();
        match model.rows().cell(row, col) {
            TableCell::Figure(f) => f.clone(),
            other => panic!("expected a figure, got {other:?}"),
        }
    };
    let lane = VariantStatsRow::LANE_STATS[VariantStatsRow::RELIABILITY + 1];
    let carbine = stat(&format!("zq_stat_{lane}"), 0);
    let plain = stat(&format!("zq_stat_{lane}"), 1);
    assert!(matches!(&plain.value, Value::NotApplicable(why) if why.as_str() == designs::UNLISTED), "a stat held as zero is blank, as the production tooltip leaves it out: {:?}", plain.value);
    assert!(!carbine.strong && !plain.strong && plain.note.is_none(), "a stat the tooltip does not list is not compared");
    let cost = stat("zq_stat_77", 1);
    assert!(cost.value.measured().is_some_and(Fixed::is_zero), "the build cost shows even at zero, as the tooltip shows it");
    assert!(cost.strong, "a lower value wins where the game counts lower as better");
    assert_eq!(cost.note_tone, Tone::Positive, "the difference from the baseline is toned by the game's polarity");
    let absent = stat("zq_stat_77", 2);
    assert!(matches!(absent.value, Value::NotApplicable(_)), "an absent design has no values at the hour, never zeros");
    let cache = model.rows().position(&RowKey::new("stat:zq_stat_3")).unwrap();
    let col = model.columns().iter().position(|c| *c.key == picked[1]).unwrap();
    assert!(matches!(model.rows().cell(cache, col), TableCell::Figure(f) if matches!(f.value, Value::NotRecorded(_))), "a design with no stat cache reads not recorded outside its lanes, never zero");
    assert!(model.spec().end_note.as_deref().is_some_and(|n| n.starts_with("3 Designs") && n.contains("1 Not At This Date")), "{:?}", model.spec().end_note);
}

#[test]
fn a_lines_output_handed_the_parents_reading_of_the_load_hour_counts_it() {
    let recording = dataset::testing::recording_runs(&[(0, 5), (4, 6)], |synthetic, run, ordinal| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KQA".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KQA", 0, 0, KQA)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: KQA, canonical_slot: 0 }]);
        snapshot(synthetic, TableId::CountryAppearance, &[CountryAppearanceRow { country: KQA, ..Default::default() }]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 11, literal: b"zq_carbine_kit".to_vec() }]);
        let line = ProductionLineRow { handle: LINE_A, country: KQA, kind: 0, variant: CARBINE, active_factories: 12, requested_factories: 15, max_factories: 20, cost_raw: 200_000, speed_raw: 400_000, efficiency_raw: 1_638_400, ..Default::default() };
        snapshot(synthetic, TableId::ProductionLines, &[line]);
        let units = (i64::from(ordinal) + i64::from(run == 0)) * 10;
        let since_hour = if run == 0 { BASE_HOUR } else { 4 };
        let output = ProductionLineOutputRow { line: LINE_A, ordinal: 0, country: KQA, variant: CARBINE, units, since_hour, observed_since_creation: run == 0, ended: false, exact: true, ..Default::default() };
        snapshot(synthetic, TableId::ProductionLineOutput, &[output]);
    });
    let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(SpriteDefs(None, 78)))), ..Facts::default() };
    let campaign = Campaign { recording, stretches: vec![(0, 0, 4), (1, 4, 9)], span: Span::new(0, 9).unwrap(), facts, witnessed: BTreeMap::new() };
    let instance = lines::DATASET.descriptor.instance(lines::DATASET.descriptor.defaults());
    let produced = |handed: i32| {
        let state = dataset_fixtures::across_a_load(&campaign, Registration::Chain(&lines::DATASET), &instance, (0, 0), (1, 4, 9), handed).state.expect("a table");
        cell(&state, &format!("KQA#0/{LINE_A}"), lines::PRODUCED.key).clone()
    };
    assert_eq!(produced(4), Cell::Value(Value::known(Fixed::from(100))), "handed the parent's reading of the hour of the load, the line's units count every hour an unbroken run would");
    let load_hour = format!("Anything in the hour of the load on {}, or done while the game was paused there, was not recorded", widget_data::date::format_day(4));
    assert_eq!(
        produced(3),
        Cell::Value(Value::partial(Fixed::from(90), dataset::rows::reason(&load_hour), widget_data::Bound::AtLeast)),
        "handed the hour before, the run counts the line again from zero and misses the units the parent counted in the hour of the load, so the line's units are a lower bound naming that load"
    );
}

#[test]
fn review_regressions_creator_remap_scripted_org_cooldown_seek_and_module_move() {
    {
        let tags = [TagNameRow { number: 0, tag: b"KQA".to_vec() }, TagNameRow { number: 1, tag: b"KQB".to_vec() }];
        let holders = [holder("KQA", 0, 0, KQA), holder("KQB", 1, 1, KQB)];
        let appearance = [CountryAppearanceRow { country: KQA, ..Default::default() }, CountryAppearanceRow { country: KQB, ..Default::default() }];
        let lexical = [LexicalTokenRow { token: 11, literal: b"zq_carbine_kit".to_vec() }, LexicalTokenRow { token: 12, literal: b"zq_field_cannon".to_vec() }];
        let rec = recording(2, |synthetic, h| {
            snapshot(synthetic, TableId::TagNames, &tags);
            snapshot(synthetic, TableId::TagHolders, &holders);
            let links = if h == 0 {
                [CountryLinkRow { id: KQA, canonical_slot: 0 }, CountryLinkRow { id: KQB, canonical_slot: 1 }]
            } else {
                [CountryLinkRow { id: KQA, canonical_slot: 1 }, CountryLinkRow { id: KQB, canonical_slot: 1 }]
            };
            snapshot(synthetic, TableId::CountryLinks, &links);
            snapshot(synthetic, TableId::CountryAppearance, &appearance);
            snapshot(synthetic, TableId::LexicalTokens, &lexical);
            snapshot(
                synthetic,
                TableId::VariantDefinitions,
                &[
                    VariantDefinitionRow {
                        id: CANNON,
                        equipment_token: 12,
                        archetype_token: 12,
                        creator_link: KQA,
                        display_name: b"Thunderer".to_vec(),
                        design: replay_data::rows::Recorded::Value(VariantDesignState {
                            stat_cache: vec![VariantStatEntry { index: 3, value: 1_000_000 }],
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    VariantDefinitionRow {
                        id: PLAIN,
                        equipment_token: 11,
                        archetype_token: 11,
                        creator_link: KQB,
                        display_name: b"Plain Carbine".to_vec(),
                        design: replay_data::rows::Recorded::Value(VariantDesignState {
                            stat_cache: vec![VariantStatEntry { index: 3, value: 500_000 + i64::from(h) * 100_000 }],
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                ],
            );
            snapshot(
                synthetic,
                TableId::VariantStats,
                &[
                    VariantStatsRow { variant: CANNON, values: [Some(1_000_000); 10], ..Default::default() },
                    VariantStatsRow { variant: PLAIN, values: [Some(500_000 + i64::from(h) * 100_000); 10], ..Default::default() },
                ],
            );
        });
        let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(SpriteDefs(None, 78)))), ..Facts::default() };
        let camp = Campaign { recording: rec, stretches: vec![(0, 0, 1)], span: Span::new(0, 1).unwrap(), facts, witnessed: BTreeMap::new() };
        let stepped = states(&camp, &design_stats::DATASET);
        let h1 = &stepped[&1];
        assert!(h1.table.rows().iter().any(|r| r.key.as_str().starts_with(&format!("KQB#1/{CANNON}/"))), "remapped creator moves Cannon stats under slot 1");
        assert!(!h1.table.rows().iter().any(|r| r.key.as_str().starts_with(&format!("KQA#0/{CANNON}/"))), "old slot 0 rows for Cannon are gone");
    }

    {
        struct YearScript;
        impl dataset::ScriptedSource for YearScript {
            fn expand(&self, _scope: dataset::Scope<'_>, hour: i32, _key: &str, text: &str) -> Result<String, String> {
                let yr = if hour >= 1 { "1937" } else { "1936" };
                Ok(text.replace("[GetYear]", yr))
            }
        }
        struct ScriptedNames;
        impl dataset::NameSource for ScriptedNames {
            fn lookup(&self, key: &str) -> Result<Option<String>, String> {
                match key {
                    "zq_carbine_kit" => Ok(Some("Carbine".to_owned())),
                    _ => Ok(None),
                }
            }
            fn scripted(&self, key: &str, _: &[(&str, dataset::Arg<'_>)]) -> Option<String> {
                (key == "zq_foundry_works").then(|| "Foundry [GetYear]".to_owned())
            }
            fn digest(&self, hash: &mut dataset::definitions::Hasher) {
                hash.update(b"scripted-org-names");
            }
        }
        let scripted_names = Names::with_source(Arc::new(ScriptedNames));
        let tags = [TagNameRow { number: 0, tag: b"KQA".to_vec() }];
        let holders = [holder("KQA", 0, 0, KQA)];
        let appearance = [CountryAppearanceRow { country: KQA, ..Default::default() }];
        let lexical = [LexicalTokenRow { token: 11, literal: b"zq_carbine_kit".to_vec() }, LexicalTokenRow { token: 21, literal: b"zq_foundry_works".to_vec() }];
        let rec = recording(2, |synthetic, h| {
            snapshot(synthetic, TableId::TagNames, &tags);
            snapshot(synthetic, TableId::TagHolders, &holders);
            snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: KQA, canonical_slot: 0 }]);
            snapshot(synthetic, TableId::CountryAppearance, &appearance);
            snapshot(synthetic, TableId::LexicalTokens, &lexical);
            snapshot(synthetic, TableId::IndustrialOrganisations, &[IndustrialOrganisationRow { organisation: FOUNDRY, country: KQA, owner: KQA, token: 21, ..Default::default() }]);
            snapshot(
                synthetic,
                TableId::IndustrialOrganisationDetails,
                &[IndustrialOrganisationDetailsRow { organisation: FOUNDRY, country: KQA, state: OrgState { size: 7, ..Default::default() }, ..Default::default() }],
            );
            snapshot(
                synthetic,
                TableId::VariantDefinitions,
                &[
                    VariantDefinitionRow { id: CARBINE, equipment_token: 11, archetype_token: 11, creator_link: KQA, display_name: b"Carbine A".to_vec(), ..Default::default() },
                    VariantDefinitionRow { id: PLAIN, equipment_token: 11, archetype_token: 11, creator_link: KQA, display_name: b"Carbine B".to_vec(), ..Default::default() },
                ],
            );
            snapshot(
                synthetic,
                TableId::VariantStats,
                &[
                    VariantStatsRow { variant: CARBINE, organisation: FOUNDRY, values: [Some(1_000_000); 10], ..Default::default() },
                    VariantStatsRow { variant: PLAIN, organisation: 0, values: [Some(500_000 + i64::from(h) * 100_000); 10], ..Default::default() },
                ],
            );
            snapshot(synthetic, TableId::VariantModules, &[] as &[VariantModuleRow]);
            snapshot(synthetic, TableId::VariantUpgrades, &[] as &[VariantUpgradeRow]);
        });
        let facts = Facts {
            identities: Arc::new(identities()),
            names: Arc::new(scripted_names),
            definitions: Arc::new(Definitions::with_source(Arc::new(SpriteDefs(None, 78)))),
            scripted: Arc::new(dataset::Scripted::with_source(Arc::new(YearScript))),
            ..Facts::default()
        };
        let camp = Campaign { recording: rec, stretches: vec![(0, 0, 1)], span: Span::new(0, 1).unwrap(), facts, witnessed: BTreeMap::new() };
        let stepped_designs = states(&camp, &designs::DATASET);
        assert_eq!(cell(&stepped_designs[&0], &format!("KQA#0/{CARBINE}"), designs::MIO.key), &Cell::Text(TextValue::Known(Text::new("Foundry 1936").unwrap())));
        assert_eq!(cell(&stepped_designs[&1], &format!("KQA#0/{CARBINE}"), designs::MIO.key), &Cell::Text(TextValue::Known(Text::new("Foundry 1937").unwrap())), "scripted org name on designs updates at hour 1 even when only another design changed");

        let stepped_orgs = states(&camp, &organisations::DATASET);
        assert_eq!(cell(&stepped_orgs[&0], &format!("KQA#0/{FOUNDRY}"), NAME.key), &Cell::Text(TextValue::Known(Text::new("Foundry 1936").unwrap())));
        assert_eq!(cell(&stepped_orgs[&1], &format!("KQA#0/{FOUNDRY}"), NAME.key), &Cell::Text(TextValue::Known(Text::new("Foundry 1937").unwrap())), "scripted org name on organisations updates on quiet hour 1");
    }

    {
        let day2 = 48;
        let day3 = 72;
        let tags = [TagNameRow { number: 0, tag: b"KQA".to_vec() }];
        let holders = [holder("KQA", 0, 0, KQA)];
        let lexical = [LexicalTokenRow { token: 21, literal: b"zq_foundry_works".to_vec() }];
        let rec = dataset::testing::recording_runs(&[(0, 73)], |synthetic, _, _h| {
            snapshot(synthetic, TableId::TagNames, &tags);
            snapshot(synthetic, TableId::TagHolders, &holders);
            snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: KQA, canonical_slot: 0 }]);
            snapshot(synthetic, TableId::LexicalTokens, &lexical);
            snapshot(synthetic, TableId::IndustrialOrganisations, &[IndustrialOrganisationRow { organisation: FOUNDRY, country: KQA, owner: KQA, token: 21, ..Default::default() }]);
            snapshot(
                synthetic,
                TableId::IndustrialOrganisationDetails,
                &[IndustrialOrganisationDetailsRow {
                    organisation: FOUNDRY,
                    country: KQA,
                    state: OrgState { size: 7, policy: 31, cooldown_hour: Some(day3), ..Default::default() },
                    ..Default::default()
                }],
            );
        });
        let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(SpriteDefs(None, 78)))), ..Facts::default() };
        let inst = organisations::DATASET.descriptor.instance(organisations::DATASET.descriptor.defaults());
        let mut fold = (organisations::DATASET.open)(&inst, &facts);
        let mut cursor1 = rec.cursor(0, organisations::DATASET.inputs);
        fold.hour(&cursor1.at(day3, true));
        fold.settle();
        let at_day3 = fold.state();
        assert!(matches!(cell(&at_day3, &format!("KQA#0/{FOUNDRY}"), organisations::COOLDOWN.key), Cell::Value(Value::NotApplicable(_))), "expired on day 3");

        let mut cursor2 = rec.cursor(0, organisations::DATASET.inputs);
        let _ = cursor2.at(day2 - 1, true);
        fold.hour(&cursor2.at(day2, false));
        fold.settle();
        let back_day2 = fold.state();
        assert_eq!(cell(&back_day2, &format!("KQA#0/{FOUNDRY}"), organisations::COOLDOWN.key), &Cell::Value(Value::known(Fixed::from(1))), "seeking back to day 2 restores 1-day cooldown");
    }
}
