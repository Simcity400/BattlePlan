use super::*;
use content_reader_key_names::equipment::Database;
use content_reader_layers::ResolvedLayers;
use content_reader_script::equipment_stats::category_mask;
use replay_data::rows::{
    CountryAppearanceRow, CountryLinkRow, CountryRow, TableRows, VariantStatEntry,
};
use replay_frame::frame::Metrics;
use std::fs;

fn localisation(pairs: &[(&str, &str)]) -> Localisation {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn no_residuals() -> BTreeMap<usize, i64> {
    BTreeMap::new()
}

fn inputs<'a>(
    kind: DesignerKind,
    equipment: &'a Equipment,
    db: &'a Database,
    definition: &'a VariantDefinitionRow,
) -> ExtractInputs<'a> {
    ExtractInputs {
        kind,
        tag: "AAA",
        equipment_key: "synthetic",
        archetype_key: "synthetic",
        equipment,
        equipment_db: db,
        definition,
        design_state: None,
        design_state_reason: None,
        stats_row: None,
        figures: None,
        stats: RecordedStats::MissingRow {
            residuals: no_residuals(),
        },
        module_rows: Ok(&[]),
        upgrade_rows: Ok(&[]),
        lexical: &[],
        mio_lookup: None,
    }
}

fn frame_with(views: Vec<(TableId, TableView)>) -> DecodedFrame {
    let mut tables = std::array::from_fn(|_| TableView::Unavailable {
        reason: "fixture".into(),
    });
    for (id, view) in views {
        tables[id.index()] = view;
    }
    DecodedFrame {
        branch: 1,
        hour: 0,
        tables: tables.map(Into::into),
        metrics: Metrics::default(),
    }
}

fn test_database() -> Database {
    content_reader_script::test_game::enter();
    let dir = std::env::temp_dir().join(format!(
        "battleplan-equipment-designer-test-{}",
        uuid::Uuid::new_v4()
    ));
    let eq_dir = dir.join("common").join("units").join("equipment");
    fs::create_dir_all(&eq_dir).unwrap();
    fs::write(
        eq_dir.join("synthetic.txt"),
        br#"
        equipments = {
            ship_hull_light = {
                is_archetype = yes
                type = screen_ship
                module_slots = {
                    fixed_ship_battery_slot = { required = yes }
                }
            }
            ship_hull_light_2 = {
                archetype = ship_hull_light
                module_slots = inherit
            }
            light_tank_chassis = {
                is_archetype = yes
                type = armor
                module_slots = {
                    turret_type_slot = { required = yes }
                }
            }
            light_tank_chassis_1 = {
                archetype = light_tank_chassis
                module_slots = inherit
            }
            small_plane_airframe = {
                is_archetype = yes
                type = fighter
                module_slots = {
                    fixed_main_weapon_slot = { required = yes }
                }
            }
            small_plane_airframe_1 = {
                archetype = small_plane_airframe
                module_slots = inherit
            }
            armored_car_equipment = {
                is_archetype = yes
                type = armor
            }
            armored_car_equipment_1 = {
                archetype = armored_car_equipment
            }
        }
        "#,
    )
    .unwrap();
    let layers = ResolvedLayers::from_folders(&[(&dir, &[][..])]).unwrap();
    let db = Database::load(&layers).unwrap();
    let _ = fs::remove_dir_all(&dir);
    db
}

#[test]
fn module_and_slot_sprite_resolution_prefers_direct_then_gfx_then_fallback() {
    assert_eq!(
        resolve_fitted_module_sprite("ship_light_battery_2", "custom_gun", |name| {
            name == "GFX_EMI_ship_light_battery_2" || name == "GFX_EMI_custom_gun"
        }),
        "GFX_EMI_ship_light_battery_2"
    );
    assert_eq!(
        resolve_fitted_module_sprite("ship_light_battery_2", "custom_gun", |name| {
            name == "GFX_EMI_custom_gun"
        }),
        "GFX_EMI_custom_gun"
    );
    assert_eq!(
        resolve_fitted_module_sprite("ship_light_battery_2", "custom_gun", |name| {
            name == "GFX_SMI_ship_light_battery_2"
        }),
        "GFX_SMI_ship_light_battery_2"
    );
    assert_eq!(
        resolve_fitted_module_sprite("ship_light_battery_2", "GFX_mod_override", |name| {
            name == "GFX_mod_override"
        }),
        "GFX_mod_override"
    );
    assert_eq!(
        resolve_fitted_module_sprite("unknown_mod", "", |_| false),
        "GFX_EMI_unknown"
    );

    assert_eq!(
        resolve_empty_slot_sprite("fixed_ship_radar_slot", "radar_slot", |name| {
            name == "GFX_EMSI_fixed_ship_radar_slot"
        }),
        "GFX_EMSI_fixed_ship_radar_slot"
    );
    assert_eq!(
        resolve_empty_slot_sprite("custom_slot_1", "ship_torpedo_slot", |name| {
            name == "GFX_EMSI_ship_torpedo_slot"
        }),
        "GFX_EMSI_ship_torpedo_slot"
    );
    assert_eq!(
        resolve_empty_slot_sprite("custom_slot_1", "", |_| false),
        "GFX_EMSI_empty"
    );
    assert_eq!(locked_slot_sprite(), "GFX_EMSI_locked");
}

#[test]
fn stat_columns_distinguish_recorded_values_from_not_recorded_rows() {
    content_reader_script::test_game::enter();
    let mut values = [None; 10];
    values[VariantStatsRow::MAXIMUM_SPEED] = Some(3_500_000);
    values[VariantStatsRow::RELIABILITY] = Some(85_000);
    values[VariantStatsRow::FUEL_CONSUMPTION] = Some(800_000);
    let recorded = RecordedStats::Available {
        values,
        residuals: no_residuals(),
    };
    let ship = build_stat_columns(DesignerKind::Ship, &recorded, None, Some(300), None);
    assert_eq!(ship.base[0].value, None);
    assert_eq!(ship.base[1].value, None);
    assert!(ship.base[1].detail.is_none(), "a stat the recording lacks is a dash with no explanation");
    assert_eq!(ship.base[4].value.as_deref(), Some("85.0%"));
    assert_eq!(ship.base[6].value.as_deref(), Some("300"));
    assert_eq!(ship.misc[0].value.as_deref(), Some("8.00"));
    assert!(ship.combat.iter().all(|line| line.value.is_none()));

    let tank = build_stat_columns(DesignerKind::Tank, &recorded, None, None, None);
    assert_eq!(tank.base[0].value.as_deref(), Some("35.0 km/h"));
    assert_eq!(tank.base[1].value.as_deref(), Some("85.0%"));

    let mut hovered = values;
    hovered[VariantStatsRow::MAXIMUM_SPEED] = Some(4_000_000);
    hovered[VariantStatsRow::FUEL_CONSUMPTION] = Some(800_050);
    let mut preview = build_stat_columns(DesignerKind::Tank, &RecordedStats::Available { values: hovered, residuals: no_residuals() }, None, None, None);
    mark_changes(&mut preview.base, &tank.base);
    mark_changes(&mut preview.misc, &tank.misc);
    assert!(preview.base[0].value.as_deref().is_some_and(|value| value.starts_with(&format!("40.0 km/h{ICON}"))), "a previewed change carries the game's arrow: {:?}", preview.base[0].value);
    assert_eq!(preview.base[1].value, tank.base[1].value, "an unchanged stat has none");
    assert_eq!(preview.misc[1].value.as_deref(), Some("8.00"), "nor does a change of a thousandth or less");
    assert_eq!([change_icon(true, 101), change_icon(true, -101), change_icon(false, -101), change_icon(false, 101)], [Some("increase_texticon"), Some("decrease_texticon"), Some("increase_reversed_texticon"), Some("decrease_reversed_texticon")], "the game's icons for a rise and a fall, reversed where less is better");
    assert_eq!([change_icon(true, 100), change_icon(false, -100)], [None, None]);

    for domain in [UpgradeDomain::Land, UpgradeDomain::Air, UpgradeDomain::Naval] {
        assert_eq!(build_stat_columns(DesignerKind::Upgrade(domain), &recorded, None, None, None), StatColumns::default(), "the classic upgrade designer has no fixed rows");
    }
    let soft = stat_index(b"soft_attack").unwrap();
    let speed = stat_index(b"maximum_speed").unwrap();
    let breakthrough = stat_index(b"breakthrough").unwrap();
    let reliability = content_reader_script::equipment_stats::RELIABILITY_STAT;
    let cost = content_reader_script::equipment_stats::BUILD_COST_IC_STAT;
    let original: BTreeMap<usize, i64> = [(soft, 1_000_000), (speed, 400_000), (reliability, 80_000), (cost, 500_000)].into();
    let edited: BTreeMap<usize, i64> = [(soft, 1_200_000), (speed, 400_000), (reliability, 80_050), (cost, 450_000), (breakthrough, 100_000)].into();
    let loc = localisation(&[
        ("DESIGNER_UNSAVED_CHANGES", "Unsaved changes: "),
        ("STAT_SYNTHETIC_SOFT_ATTACK_VALUE", "$VALUE|1$"),
        ("STAT_SYNTHETIC_SOFT_ATTACK_DIFF", " $VALUE|1$"),
        ("STAT_SYNTHETIC_COST_VALUE", "$VALUE|2$"),
        ("STAT_SYNTHETIC_COST_DIFF", " $VALUE|2$"),
        ("STAT_SYNTHETIC_RELIABILITY_DIFF", " $VALUE|3$"),
    ]);
    let changed = changed_stat_lines(&original, &edited, &loc);
    let rows: Vec<(&str, Option<&str>)> = changed.lines.iter().map(|line| (line.label_key, line.value.as_deref())).collect();
    let soft_value = format!("12.0{ICON}increase_texticon ");
    let cost_value = format!("4.50{ICON}increase_reversed_texticon ");
    assert_eq!(
        rows,
        [("STAT_SYNTHETIC_SOFT_ATTACK", Some(soft_value.as_str())), ("STAT_SYNTHETIC_RELIABILITY", Some("0.80")), ("STAT_SYNTHETIC_COST", Some(cost_value.as_str()))],
        "only the stats that differ from the design as recorded, in the game's stat order, each as its _VALUE with the change icon past a thousandth"
    );
    assert_eq!(changed.lines[0].stat, Some(soft));
    assert_eq!(changed.lines[0].change, Some(format!("Unsaved changes:  2.0{ICON}increase_texticon ")), "the hover ends with the game's unsaved-change line and the stat's _DIFF");
    assert!(changed.lines[1].change.as_deref().is_some_and(|change| change.starts_with("Unsaved changes:  0.00")), "any change at all lists the stat: {:?}", changed.lines[1].change);
    assert_eq!(changed.undecided, ["breakthrough"], "a stat the recording holds no value of its own for is named, never guessed");
    assert_eq!(changed.missing_keys, ["STAT_SYNTHETIC_RELIABILITY_VALUE"]);
    assert!(changed_stat_lines(&original, &original, &loc).lines.is_empty(), "an unchanged design lists nothing");

    let db = test_database();
    let equipment = db.named("light_tank_chassis_1").unwrap();
    let definition = VariantDefinitionRow::default();
    let mut data = extract_design_data(inputs(DesignerKind::Upgrade(UpgradeDomain::Land), equipment, &db, &definition));
    data.stats = RecordedStats::Available { values, residuals: edited };
    data.editing.original = original;
    let mut warnings = Vec::new();
    assert!(upgrade_stat_lines(&data, &loc, &mut warnings).is_empty() && warnings.is_empty(), "the game's working copy of an unedited design is the design itself, so its grid is empty");
    data.editing.edit.levels.insert("synthetic_upgrade".to_owned(), 2);
    assert_eq!(upgrade_stat_lines(&data, &loc, &mut warnings).len(), 3);
    assert!(warnings.iter().any(|line| line.contains("breakthrough")), "{warnings:?}");
    warnings.clear();
    data.editing.refused = Some("The design's state is missing".to_owned());
    assert!(upgrade_stat_lines(&data, &loc, &mut warnings).is_empty());
    assert!(warnings.iter().any(|line| line.contains("The design's state is missing")), "{warnings:?}");

    let unavailable = RecordedStats::Unavailable {
        reason: "table truncated".to_owned(),
        residuals: no_residuals(),
    };
    let missing_all = build_stat_columns(DesignerKind::Plane, &unavailable, None, None, None);
    assert!(missing_all.base.iter().all(|line| line.value.is_none()));
    assert!(
        missing_all.base[0]
            .detail
            .as_deref()
            .is_some_and(|d| d.contains("table truncated"))
    );
    assert!(missing_all.combat.iter().all(|line| line.value.is_none()));
    assert!(missing_all.misc.iter().all(|line| line.value.is_none()));
}

#[test]
fn designer_classification_reads_the_designs_recorded_categories_and_refuses_an_undecidable_one_by_name() {
    let db = test_database();
    let ship = db.named("ship_hull_light_2").unwrap();
    let tank = db.named("light_tank_chassis_1").unwrap();
    let plane = db.named("small_plane_airframe_1").unwrap();
    let car = db.named("armored_car_equipment_1").unwrap();
    let screen = category_mask("screen_ship").unwrap();
    let armor = category_mask("armor").unwrap();
    let fighter = category_mask("fighter").unwrap();
    let convoy = category_mask("convoy").unwrap();

    let all_dlc = Ok(u32::MAX);
    assert_eq!(classify_designer(ship, screen, all_dlc).unwrap(), DesignerKind::Ship);
    assert_eq!(classify_designer(tank, armor, all_dlc).unwrap(), DesignerKind::Tank);
    assert_eq!(classify_designer(plane, fighter, all_dlc).unwrap(), DesignerKind::Plane);
    assert_eq!(
        classify_designer(car, armor, all_dlc).unwrap(),
        DesignerKind::Upgrade(UpgradeDomain::Land)
    );
    assert_eq!(
        classify_designer(tank, fighter, all_dlc).unwrap(),
        DesignerKind::Plane,
        "the design's recorded categories decide, not its script type"
    );

    assert_eq!(
        classify_designer(ship, screen, Ok(0)).unwrap(),
        DesignerKind::Upgrade(UpgradeDomain::Naval)
    );
    assert_eq!(
        classify_designer(tank, armor, Ok(0)).unwrap(),
        DesignerKind::Upgrade(UpgradeDomain::Land)
    );
    assert_eq!(
        classify_designer(plane, fighter, Ok(0)).unwrap(),
        DesignerKind::Upgrade(UpgradeDomain::Air)
    );

    let refused = classify_designer(ship, screen, Err("SimulationFeatures unavailable")).unwrap_err();
    assert!(refused.contains("SimulationFeatures unavailable"));
    assert!(classify_designer(tank, armor, Err("absent")).is_err());
    assert!(classify_designer(plane, fighter, Err("absent")).is_err());
    assert_eq!(
        classify_designer(car, armor, Err("absent")).unwrap(),
        DesignerKind::Upgrade(UpgradeDomain::Land)
    );

    let unmapped = classify_designer(ship, convoy, all_dlc).unwrap_err();
    assert!(unmapped.contains("ship_hull_light_2"), "{unmapped}");
    assert!(unmapped.contains("convoy"), "{unmapped}");
    assert!(unmapped.contains("no modular designer"), "{unmapped}");
    let uncategorised = classify_designer(car, 0, all_dlc).unwrap_err();
    assert!(uncategorised.contains("armored_car_equipment_1"), "{uncategorised}");

    content_reader_script::test_game::with(|game| {
        game.auxiliary(|tables| {
            tables.category_families = Err(engine_executable::availability::Withheld::new(
                engine_executable::executable_tables::auxiliary::CATEGORY_FAMILIES,
                "not decoded from this build",
            ));
        })
    });
    let withheld = classify_designer(tank, armor, all_dlc).unwrap_err();
    assert!(withheld.contains("does not hold the game's equipment categories"), "{withheld}");
    assert!(withheld.contains("not decoded from this build"), "{withheld}");
    content_reader_script::test_game::enter();
}

#[test]
fn a_withheld_category_table_refuses_the_designer_by_equipment_name_before_any_script_is_read() {
    let dir = std::env::temp_dir().join(format!(
        "battleplan-designer-withheld-{}",
        uuid::Uuid::new_v4()
    ));
    let eq_dir = dir.join("common").join("units").join("equipment");
    fs::create_dir_all(&eq_dir).unwrap();
    fs::write(
        eq_dir.join("synthetic.txt"),
        b"equipments = { synthetic_tank_chassis = { is_archetype = yes type = armor } }",
    )
    .unwrap();
    let layers = ResolvedLayers::from_folders(&[(&dir, &[][..])]).unwrap();
    content_reader_script::test_game::with(|game| {
        game.auxiliary(|tables| {
            tables.category_names = Err(engine_executable::availability::Withheld::new(
                "equipment categories",
                "not decoded from this build",
            ));
        })
    });
    let refused = designer_database(&layers, "synthetic_tank_chassis").err();
    content_reader_script::test_game::enter();
    let _ = fs::remove_dir_all(&dir);
    let Some(GameWindowError::Refused(reason)) = refused else {
        panic!("a withheld category table must refuse the designer, got {refused:?}");
    };
    assert!(reason.contains("synthetic_tank_chassis"), "{reason}");
    assert!(reason.contains("equipment categories withheld: not decoded from this build"), "{reason}");
}

#[test]
fn a_stat_hover_lists_each_source_of_the_stat_as_the_game_writes_it() {
    let db = test_database();
    let equipment = db.named("light_tank_chassis_1").unwrap();
    let definition = VariantDefinitionRow::default();
    let mut data = extract_design_data(inputs(DesignerKind::Tank, equipment, &db, &definition));
    let soft = stat_index(b"soft_attack").unwrap();
    let part = |additive, multiplier| content_reader_key_names::equipment::StatContribution { additive, multiplier, ..Default::default() };
    let mut sources = vec![Vec::new(); content_reader_script::equipment_stats::STAT_COUNT];
    sources[soft] = vec![
        (SourceName::Content("light_tank_chassis_1".to_owned()), part(1_000_000, 0)),
        (SourceName::Named { name: b"BONUS_NAME".to_vec(), prefix: b"BONUS_PREFIX".to_vec() }, part(0, 10_000)),
        (SourceName::Idea(Ok(IdeaText::Key("SYN_spirit".to_owned()))), part(0, 20_000)),
        (SourceName::Trait(b"Tank Expert".to_vec()), part(0, 5_000)),
        (SourceName::Idea(Err("the idea synthetic_unnamed".to_owned())), part(0, 1_000)),
        (SourceName::Team, part(0, 0)),
    ];
    data.sources = Ok(sources);
    let loc = localisation(&[
        ("AAA_light_tank_chassis_1", "§YLight Tank§!"),
        ("BONUS_PREFIX", "Spirit: "),
        ("BONUS_NAME", "Steel"),
        ("SYN_spirit", "Spirit of Steel"),
        ("light_armor", "Light Armor"),
        ("DOCTRINE_ARMOR", "Armor Doctrine"),
        ("STAT_SYNTHETIC_SOFT_ATTACK_DIFF", "§G+$VALUE|1$§!"),
    ]);
    let mut warnings = Vec::new();
    assert_eq!(
        stat_breakdown(&data, soft, false, &loc, &mut warnings),
        "\u{11}YLight Tank\u{11}!: \u{11}G+10.0\u{11}!\nSpirit of Steel: \u{11}G+2.0\u{11}!\nSpirit: Steel: \u{11}G+1.0\u{11}!\nTank Expert: \u{11}G+0.5\u{11}!\n",
        "a line per source, named for the design's country and kept in the game's colours: an idea by the name the game gives it, a trait's bonus by its own recorded name; its multiplier taken against the additive sum, largest first for a stat where more is better, a zero part left out"
    );
    assert!(warnings.iter().any(|warning| warning.contains("the idea synthetic_unnamed")), "a source the window cannot name is left out and named in the warnings, never guessed: {warnings:?}");
    let dropped = localisation(&[
        ("AAA_light_tank_chassis_1", "§YLight Tank§!"),
        ("BONUS_PREFIX", "Spirit: "),
        ("BONUS_NAME", "Steel"),
        ("STAT_SYNTHETIC_SOFT_ATTACK_DIFF", "§G+$VALUE|1$§!"),
    ])
    .withholding("SYN_spirit", "the text is not recorded: Utility replaced localisation/english/ideas_l_english.yml");
    let mut warnings = Vec::new();
    let shown = stat_breakdown(&data, soft, false, &dropped, &mut warnings);
    assert!(!shown.contains("SYN_spirit"), "a withheld idea name is never shown as its key: {shown}");
    assert!(warnings.iter().any(|warning| warning.contains("SYN_spirit") && warning.contains("Utility")), "{warnings:?}");
    let mut stats = vec![0; content_reader_script::equipment_stats::STAT_COUNT];
    stats[soft] = 200_000;
    let bonus = |name: BonusName, scale: i64, steps: Vec<BTreeMap<usize, i64>>| SubunitBonus { name, scale, steps };
    data.subunit = Some(Ok(SubunitPart {
        key: "light_armor".to_owned(),
        stats,
        support: false,
        fuel_factor: 100_000,
        equipment: BTreeMap::from([(soft, 1_500_000)]),
        limits: Ok(designer_rules::Limits { max_casualty_trickleback: 100_000 }),
        bonuses: Ok(vec![
            bonus(BonusName::Key("DOCTRINE_ARMOR".to_owned()), 100_000, vec![BTreeMap::from([(soft, 100_000)])]),
            bonus(BonusName::Unknown("a doctrine's sub-unit bonus".to_owned()), 100_000, vec![BTreeMap::from([(soft, 50_000)])]),
            bonus(BonusName::Key("DOCTRINE_ARMOR_OTHER".to_owned()), 100_000, vec![BTreeMap::new()]),
            bonus(BonusName::Doctrine("mobile_warfare".to_owned()), 100_000, vec![BTreeMap::from([(soft, 20_000)]), BTreeMap::from([(soft, 10_000)])]),
        ]),
        technologies: Ok(vec![
            Ok(bonus(BonusName::Country("tank_tech".to_owned()), 200_000, vec![BTreeMap::from([(soft, 5_000)])])),
            Err("the technology broken_tech, whose sub-unit bonuses cannot be read".to_owned()),
        ]),
    }));
    let loc = localisation(&[
        ("AAA_light_tank_chassis_1", "\u{a7}YLight Tank\u{a7}!"),
        ("BONUS_PREFIX", "Spirit: "),
        ("BONUS_NAME", "Steel"),
        ("SYN_spirit", "Spirit of Steel"),
        ("light_armor", "Light Armor"),
        ("DOCTRINE_ARMOR", "Armor Doctrine"),
        ("MODIFIER_DOCTRINE_PREFIX", "Doctrine: "),
        ("mobile_warfare", "Mobile Warfare"),
        ("AAA_tank_tech", "Basic Tanks"),
        ("STAT_SYNTHETIC_SOFT_ATTACK_DIFF", "\u{a7}G+$VALUE|1$\u{a7}!"),
    ]);
    let mut warnings = Vec::new();
    assert_eq!(
        stat_breakdown(&data, soft, true, &loc, &mut warnings),
        "Light Armor: \u{11}G+31.4\u{11}!\nArmor Doctrine: \u{11}G+15.0\u{11}!\n\u{11}YLight Tank\u{11}!: \u{11}G+10.0\u{11}!\nSpirit: Steel: \u{11}G+1.0\u{11}!\nDoctrine: Mobile Warfare: \u{11}G+4.5\u{11}!\nSpirit of Steel: \u{11}G+2.0\u{11}!\nBasic Tanks: \u{11}G+1.5\u{11}!\nTank Expert: \u{11}G+0.5\u{11}!\n",
        "the sub-unit's line is its stat with the equipment, (1 + 2) × 15 = 45, less the equipment's own 13.6; a country bonus's line is the sub-unit rebuilt with the bonus less that; a doctrine's bonus is named MODIFIER_DOCTRINE_PREFIX and the doctrine's name, its exact and category parts each added; a researched technology's line is its bonus times its level, (1 + 2 + 0.05 × 2) × 15 less 45, named for the country; a bonus that leaves the stat unchanged is no line; the lines join the design's in the game's ranking, where \"Spirit: Steel\" shares the name table bucket of \"Doctrine: Mobile Warfare\" and so goes before it"
    );
    assert!(warnings.iter().any(|warning| warning.contains("a doctrine's sub-unit bonus")), "a country bonus the window cannot name is left out by name: {warnings:?}");
    assert!(warnings.iter().any(|warning| warning.contains("broken_tech")), "a technology whose bonus cannot be read is left out by name: {warnings:?}");
    assert!(!warnings.iter().any(|warning| warning.contains("technology's sub-unit line")), "the technologies' lines are no longer left out: {warnings:?}");
    let withheld = loc.clone().withholding("DOCTRINE_ARMOR_OTHER", "the text is not recorded: Utility replaced localisation/english/doctrines_l_english.yml");
    let mut warnings = Vec::new();
    stat_breakdown(&data, soft, true, &withheld, &mut warnings);
    assert!(!warnings.iter().any(|warning| warning.contains("DOCTRINE_ARMOR_OTHER")), "a bonus that leaves the stat unchanged is no line, so its withheld name is never asked for: {warnings:?}");
    data.subunit = Some(Err("the sub-unit the design fits, from sub-units missing at this hour".to_owned()));
    let mut warnings = Vec::new();
    assert!(!stat_breakdown(&data, soft, true, &loc, &mut warnings).contains("Light Armor"));
    assert!(warnings.iter().any(|warning| warning.contains("from sub-units missing")), "{warnings:?}");
    data.subunit = None;
    let cost = content_reader_script::equipment_stats::BUILD_COST_IC_STAT;
    let mut sources = data.sources.clone().unwrap();
    sources[cost] = vec![(SourceName::Content("light_tank_chassis_1".to_owned()), part(800_000, 0))];
    data.sources = Ok(sources);
    let loc = localisation(&[
        ("AAA_light_tank_chassis_1", "Light Tank"),
        ("EQUIPMENT_DESIGNER_PRODUCTION_COST_DESC", "What one costs to build."),
        ("STAT_SYNTHETIC_COST_DIFF", "$VALUE|1$"),
        ("STAT_SYNTHETIC_COST_DESC", "Built at $SPEED|1$ a day."),
        ("STAT_SYNTHETIC_SPEED_AIR_DESC", "How fast it flies."),
        ("STAT_SYNTHETIC_SPEED_DESC", "How fast it goes."),
        ("STAT_SYNTHETIC_ARMOR_TRAIN_DESC", "A train's plating."),
    ]);
    let tooltip = production_cost_tooltip(&data, &loc);
    assert_eq!(
        (tooltip.title.as_str(), tooltip.body.as_deref()),
        ("What one costs to build.", Some("\nLight Tank: 8.0\n")),
        "the production cost's hover is the game's description, a blank line and the cost's breakdown, with no sub-unit lines"
    );
    let mut warnings = Vec::new();
    data.factory_speed = Ok(450_000);
    assert_eq!(stat_header(&data, Some(cost), "STAT_SYNTHETIC_COST", "Cost:", &loc, &mut warnings), ("Built at 4.5 a day.".to_owned(), String::new(), true), "build cost's hover is its description with the factory speed as SPEED, and no name");
    let speed = stat_index(b"maximum_speed");
    assert_eq!(stat_header(&data, speed, "STAT_SYNTHETIC_SPEED", "Speed:", &loc, &mut warnings), ("\u{11}YSpeed\u{11}!".to_owned(), "How fast it goes.".to_owned(), false), "a tank's speed is the plain name and description");
    data.category_mask = engine_executable::native_values::equipment_type::PLANE_MASK;
    assert_eq!(stat_header(&data, speed, "STAT_SYNTHETIC_SPEED", "Speed:", &loc, &mut warnings).0, "How fast it flies.", "a plane's maximum speed is only its air description");
    data.category_mask = engine_executable::native_values::equipment_type::TRAIN_MASK;
    assert_eq!(stat_header(&data, stat_index(b"armor_value"), "STAT_SYNTHETIC_ARMOR", "Armor:", &loc, &mut warnings).0, "A train's plating.", "a train's armour is only its train description");
    data.factory_speed = Err("NProduction BASE_FACTORY_SPEED_MIL: missing".to_owned());
    let _ = stat_header(&data, Some(cost), "STAT_SYNTHETIC_COST", "Cost:", &loc, &mut warnings);
    assert!(warnings.iter().any(|warning| warning.contains("BASE_FACTORY_SPEED_MIL")), "a missing define is named: {warnings:?}");
    let mut text = "Light Tank: 10.0\n".to_owned();
    ensure_trailing_newlines(&mut text, 2);
    assert_eq!(text, "Light Tank: 10.0\n\n", "the unsaved-change line follows the breakdown after one blank line");
    let mut empty = String::new();
    ensure_trailing_newlines(&mut empty, 2);
    assert!(empty.is_empty(), "with no breakdown it starts the hover's own part");
    data.sources = Err("The design's state is missing".to_owned());
    assert!(stat_breakdown(&data, soft, true, &loc, &mut warnings).is_empty());
    assert!(warnings.iter().any(|warning| warning.contains("The design's state is missing")));
    let scale = ShipScale { supply: 36_000, carrier: 2, submarine_carrier: 3 };
    let supply = stat_index(b"supply_consumption").unwrap();
    assert_eq!(
        (scale.shown(supply, 50_000), scale.shown(content_reader_script::equipment_stats::CARRIER_SIZE_STAT, 100_000), scale.shown(SUBMARINE_CARRIER_SIZE_STAT, 100_000), scale.shown(soft, 7)),
        (18_000, 200_000, 300_000, 7),
        "a ship's breakdown shows supply use by NNavy SUPPLY_NEED_FACTOR and carrier sizes by the NAir increments, as its stat rows do"
    );
}

#[test]
fn loc_refs_expand_nested_tokens_and_preserve_unknown_tokens() {
    let loc: Localisation = [
        ("tank_engine_upgrade", "$ARMOR_ENGINE_LABEL$"),
        ("ARMOR_ENGINE_LABEL", "§YEngine§!"),
        ("tank_armor_upgrade", "$ARMOR_PLATE_LABEL$"),
        ("ARMOR_PLATE_LABEL", "Armor"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    assert_eq!(loc_or(&loc, "tank_engine_upgrade"), "\u{11}YEngine\u{11}!", "the game's colour codes stay for the game's text layout to draw");
    assert_eq!(loc_or(&loc, "tank_armor_upgrade"), "Armor");
    assert_eq!(
        expand_loc_refs(&loc, "$UNKNOWN_TOKEN$ + $ARMOR_ENGINE_LABEL$", 4),
        "$UNKNOWN_TOKEN$ + \u{11}YEngine\u{11}!"
    );
    let tagged = [("GER_tank_chassis", "$ARMOR_PLATE_LABEL$ Panzer"), ("tank_chassis", "Chassis"), ("tank_turret", "$ARMOR_PLATE_LABEL$ Turret"), ("tank_hull", "$ARMOR_PLATE_LABEL|Y$ Hull")]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect::<Localisation>()
        .withholding("ARMOR_PLATE_LABEL", "the text is not recorded: Utility replaced localisation/english/equipment_l_english.yml");
    assert_eq!(
        loc_for_tag(&tagged, "ger", "tank_chassis"),
        content_reader_localisation::localisation::WITHHELD_TEXT,
        "a country name built on a withheld text is withheld, never shown with its raw reference"
    );
    assert_eq!(
        loc_for_tag(&tagged, "ger", "tank_turret"),
        content_reader_localisation::localisation::WITHHELD_TEXT,
        "a generic name built on a withheld text is withheld whole, never partly filled in"
    );
    assert_eq!(
        loc_or(&tagged, "tank_hull"),
        content_reader_localisation::localisation::WITHHELD_TEXT,
        "a reference with a format still reaches the withheld text"
    );
    let deep: Localisation = [
        ("tank_deep", "$DEEP_B$ Panzer"),
        ("DEEP_B", "$DEEP_C$"),
        ("DEEP_C", "$DEEP_D$"),
        ("DEEP_D", "$DEEP_E$"),
        ("DEEP_E", "$DEEP_F$"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect::<Localisation>()
    .withholding("DEEP_F", "the text is not recorded: Utility replaced localisation/english/equipment_l_english.yml");
    assert_eq!(
        loc_or(&deep, "tank_deep"),
        content_reader_localisation::localisation::WITHHELD_TEXT,
        "a withheld text deeper than the designer's own expansion still withholds the name"
    );
}

#[test]
fn extract_design_data_preserves_missing_tables_and_withheld_cost() {
    let db = test_database();
    let ship = db.named("ship_hull_light_2").unwrap();
    let mut definition = VariantDefinitionRow::default();
    definition.id = 42;
    definition.design = Recorded::NotRecorded;

    let mut stats_values = [None; 10];
    stats_values[VariantStatsRow::RELIABILITY] = Some(80_000);
    let stats_row = VariantStatsRow {
        variant: 42,
        organisation: 0,
        values: stats_values,
        ..VariantStatsRow::default()
    };
    let design_state_with_cost = VariantDesignState {
        build_cost: 900_000,
        manpower: 250,
        auto_upgraded: 1,
        role_icon_index: 2,
        ..VariantDesignState::default()
    };

    let withheld_cost = extract_design_data(ExtractInputs {
        kind: DesignerKind::Ship,
        tag: "GER",
        equipment_key: "ship_hull_light_2",
        archetype_key: "ship_hull_light",
        equipment: ship,
        equipment_db: &db,
        definition: &definition,
        design_state: Some(&design_state_with_cost),
        design_state_reason: None,
        stats_row: Some(&stats_row),
        figures: None,
        stats: RecordedStats::Available {
            values: stats_values,
            residuals: no_residuals(),
        },
        module_rows: Err("VariantModules unavailable".to_owned()),
        upgrade_rows: Err("VariantUpgrades unavailable".to_owned()),
        lexical: &[],
        mio_lookup: None,
    });
    assert_eq!(withheld_cost.build_cost, None);
    assert!(matches!(
        withheld_cost.fitted_modules,
        RecordedModules::Unavailable(_)
    ));
    assert!(matches!(
        withheld_cost.upgrades,
        RecordedUpgrades::Unavailable { .. }
    ));
    let resources = viewer_native_gui::test_support::gui::fixture();
    let slot_icon = slot_icon_for(
        "fixed_ship_battery_slot",
        "",
        &withheld_cost,
        &db,
        &resources,
    );
    assert!(matches!(
        slot_icon,
        SlotIcon::Unknown { ref sprite, .. } if sprite == "GFX_EMI_unknown"
    ));

    let missing_design = extract_design_data(ExtractInputs {
        kind: DesignerKind::Ship,
        tag: "GER",
        equipment_key: "ship_hull_light_2",
        archetype_key: "ship_hull_light",
        equipment: ship,
        equipment_db: &db,
        definition: &definition,
        design_state: None,
        design_state_reason: Some("Not recorded".to_owned()),
        stats_row: None,
        figures: None,
        stats: RecordedStats::MissingRow {
            residuals: no_residuals(),
        },
        module_rows: Ok(&[]),
        upgrade_rows: Ok(&[]),
        lexical: &[],
        mio_lookup: None,
    });
    assert_eq!(missing_design.auto_upgraded, None);
    assert_eq!(missing_design.build_resources, None);
    assert_eq!(missing_design.niche_frame, None);
    assert_eq!(missing_design.manpower, None);
    assert_eq!(missing_design.build_cost, None);
}

#[test]
fn compose_module_slots_refuses_when_mod_slots_exceed_window_markers() {
    content_reader_script::test_game::enter();
    let db = test_database();
    let ship = db.named("ship_hull_light_2").unwrap();
    let gui = native::read_at(
        br#"guiTypes = {
            containerWindowType = {
                name = "countryequipmentdesignerview"
                size = { width = 200 height = 200 }
                containerWindowType = {
                    name = "equipment_modules"
                    size = { width = 200 height = 200 }
                }
            }
            containerWindowType = {
                name = "equipment_designer_module_slot_entry"
                size = { width = 20 height = 20 }
            }
        }"#,
        [400, 300],
    );
    let root = gui.template("countryequipmentdesignerview").unwrap();
    let slot_root = gui
        .template("equipment_designer_module_slot_entry")
        .unwrap();
    let resources = viewer_native_gui::test_support::gui::fixture();
    let layout = layout_window(root, &resources, [400, 300], |_| {}).unwrap();
    let data = extract_design_data(ExtractInputs {
        kind: DesignerKind::Ship,
        tag: "GER",
        equipment_key: "ship_hull_light_2",
        archetype_key: "ship_hull_light",
        equipment: ship,
        equipment_db: &db,
        definition: &VariantDefinitionRow::default(),
        design_state: None,
        design_state_reason: None,
        stats_row: None,
        figures: None,
        stats: RecordedStats::MissingRow {
            residuals: no_residuals(),
        },
        module_rows: Ok(&[]),
        upgrade_rows: Ok(&[]),
        lexical: &[],
        mio_lookup: None,
    });
    let mut plan = ComposedPlan::default();
    let err = compose_module_slots(
        &layout,
        root,
        slot_root,
        &resources,
        &Localisation::default(),
        (&data, &db, &picker::Picking { data: &data, equipment: None, database: &db, xp: None, factors: None, role_icons: None, admission: None }),
        &mut plan,
    )
    .unwrap_err();
    assert!(matches!(err, GameWindowError::Refused(_)));
    assert!(err.to_string().contains("exceeding"));
}

#[test]
fn a_picker_entry_acts_from_one_region_and_previews_its_module_while_hovered() {
    let (db, _) = content_reader_key_names::equipment::fixture::load(&[
        ("common/units/equipment/modules/m.txt", "equipment_modules = {
            light_cannon = { category = tank_small_main_armament }
            heavy_cannon = { category = tank_small_main_armament }
        }"),
        ("common/units/equipment/t.txt", "equipments = {
            light_tank_chassis = { is_archetype = yes type = armor module_slots = { main_armament_slot = { required = no allowed_module_categories = { tank_small_main_armament } } } }
            light_tank_chassis_1 = { archetype = light_tank_chassis module_slots = inherit }
        }"),
    ]);
    let equipment = db.named("light_tank_chassis_1").unwrap();
    let guis = crate::load_native_guis_from_bytes(
        "picker.gui",
        br#"guiTypes = {
            containerWindowType = {
                name = "designer"
                size = { width = 400 height = 300 }
                containerWindowType = {
                    name = "module_selector_window"
                    size = { width = 300 height = 200 }
                    gridBoxType = {
                        name = "gb_modules"
                        position = { x = 0 y = 0 }
                        size = { width = 300 height = 200 }
                        slotsize = { width = 150 height = 40 }
                        max_slots_horizontal = 2
                        add_horizontal = yes
                    }
                }
            }
            containerWindowType = {
                name = "equipment_module_entry"
                size = { width = 150 height = 40 }
                iconType = { name = "background" spriteType = "GFX_even" }
                instantTextBoxType = { name = "name" font = "Main_14" maxWidth = 100 maxHeight = 20 }
            }
            containerWindowType = {
                name = "equipment_module_category_entry"
                size = { width = 150 height = 40 }
                iconType = { name = "background" spriteType = "GFX_even" }
            }
        }"#,
    )
    .unwrap();
    let root = guis.template("designer").unwrap();
    let resources = viewer_native_gui::test_support::gui::fixture();
    let layout = layout_window(root, &resources, [400, 300], |_| {}).unwrap();
    let definition = VariantDefinitionRow::default();
    let mut data = extract_design_data(inputs(DesignerKind::Tank, equipment, &db, &definition));
    data.editing = Editing { edit: edit::Edit::default().opening("main_armament_slot"), unlocked_only: false, ..Editing::default() };
    let picking = picker::Picking { data: &data, equipment: Some(equipment), database: &db, xp: None, factors: None, role_icons: None, admission: None };
    let mut plan = ComposedPlan::default();
    picking.compose(&mut plan, &layout, root, &guis, &resources, &Localisation::default()).unwrap();
    assert_eq!(plan.sub_windows.len(), 2, "free choice lists both modules though the country unlocked neither");
    for (index, entry) in plan.sub_windows.iter().enumerate() {
        assert_eq!(entry.views.len(), 1, "entry {index} acts from one region, so keyboard focus stops on it once: {:?}", entry.views.keys().collect::<Vec<_>>());
        let target = entry.views.keys().next().unwrap();
        assert!(target.ends_with("background"), "the entry acts from its background: {target}");
        assert_eq!(entry.regions.iter().filter(|region| region.path == *target).count(), 1, "the acting region is drawn once");
        assert_eq!(entry.labels.keys().collect::<Vec<_>>(), [target], "and is named once");
        assert_eq!(entry.tooltip_overrides.keys().collect::<Vec<_>>(), [target], "and has its hover once");
        let preview = plan.previews.get(&format!("{}{target}", entry.path_prefix)).expect("a module entry previews its module while hovered");
        let hovered = edit::Edit::read(Some(preview.as_str())).unwrap();
        assert_eq!(hovered.hover.as_ref().map(|hover| hover.slot.as_str()), Some("main_armament_slot"));
        let (base, _) = hovered.without_hover();
        assert_eq!(base, data.editing.edit, "the preview keeps the edit and the open picker, adding only the hovered module");
    }
    assert_eq!(picking.shown_module("main_armament_slot"), None, "unhovered, the picker's slot shows what the edit fits");
    let mut hovered = data.clone();
    hovered.editing.hover = Some(edit::Hover { slot: "main_armament_slot".to_owned(), module: Some("heavy_cannon".to_owned()) });
    let previewing = picker::Picking { data: &hovered, equipment: Some(equipment), database: &db, xp: None, factors: None, role_icons: None, admission: None };
    assert_eq!(previewing.shown_module("main_armament_slot"), Some("heavy_cannon"), "while an entry is hovered the picker's slot art is the hovered module, as the game's hover sets icon_module_slot");
    assert_eq!(previewing.shown_module("turret_type_slot"), None, "and only for the picker's own slot");
}

#[test]
fn a_required_slots_hover_says_so_in_red_only_while_the_slot_is_empty() {
    let (db, _) = content_reader_key_names::equipment::fixture::load(&[
        ("common/units/equipment/modules/m.txt", "equipment_modules = {
            light_cannon = { category = tank_small_main_armament }
        }"),
        ("common/units/equipment/t.txt", "equipments = {
            light_tank_chassis = { is_archetype = yes type = armor module_slots = { main_armament_slot = { required = yes allowed_module_categories = { tank_small_main_armament } } } }
            light_tank_chassis_1 = { archetype = light_tank_chassis module_slots = inherit }
        }"),
    ]);
    let equipment = db.named("light_tank_chassis_1").unwrap();
    let definition = VariantDefinitionRow::default();
    let data = extract_design_data(inputs(DesignerKind::Tank, equipment, &db, &definition));
    let picking = picker::Picking { data: &data, equipment: Some(equipment), database: &db, xp: None, factors: None, role_icons: None, admission: None };
    let loc = localisation(&[
        ("light_cannon", "Light Cannon"),
        ("EQUIPMENT_DESIGNER_SLOT_EMPTY_TOOLTIP", "Empty"),
        ("EQUIPMENT_DESIGNER_SLOT_MODULE_TOOLTIP", "Fitted: $NAME$"),
        ("EQUIPMENT_DESIGNER_SLOT_REQUIRED_TOOLTIP", "This slot must be filled"),
    ]);
    let empty = picking.slot_tooltip(&loc, "main_armament_slot", None).body.unwrap_or_default();
    assert_eq!(empty.lines().last(), Some("\u{11}RThis slot must be filled\u{11}!"), "an empty required slot says so in the game's red: {empty:?}");
    let fitted = picking.slot_tooltip(&loc, "main_armament_slot", Some("light_cannon")).body.unwrap_or_default();
    assert_eq!(fitted.lines().last(), Some("This slot must be filled"), "a filled one says it in plain text: {fitted:?}");
}

#[test]
fn a_module_the_country_may_not_fit_is_blocked_by_its_block_limit_or_allowed_trigger_as_the_game_checks() {
    let (db, _) = content_reader_key_names::equipment::fixture::load(&[(
        "common/units/equipment/modules/m.txt",
        "equipment_modules = {
            limit = { has_dlc = \"By Blood Alone\" }
            dlc_engine = { category = engine }
        }
        equipment_modules = {
            limit = { has_tech = jet_engines }
            jet_engine = { category = engine }
        }
        equipment_modules = {
            plain_engine = { category = engine }
        }",
    )]);
    let modules = ["dlc_engine", "jet_engine", "plain_engine"];
    let never = |_: &[content_reader_parser::parser::Item]| -> Result<String, String> { Err("no allowed trigger to describe".to_owned()) };
    let limited = picker::admit(&db, true, &modules, |_| Ok(false), never);
    assert_eq!(limited.blocked.keys().map(String::as_str).collect::<Vec<_>>(), ["dlc_engine", "jet_engine"], "limited to its unlocks, every failing limit blocks its modules, and a module with none is never asked about");
    assert_eq!(limited.blocked.get("dlc_engine"), Some(&None), "a module with no allowed trigger of its own gets no trigger text, as the game writes none");
    let free = picker::admit(&db, false, &modules, |_| Ok(false), never);
    assert_eq!(free.blocked.keys().map(String::as_str).collect::<Vec<_>>(), ["dlc_engine"], "free choice still applies a limit on content (has_dlc), a rule of the design, but not one on the country's technology");
    let unknown = picker::admit(&db, true, &modules, |_| Err("has_tech is not recorded".to_owned()), never);
    assert!(unknown.blocked.is_empty(), "an undecided trigger never blocks by guess");
    assert!(unknown.warnings.iter().any(|warning| warning.contains("jet_engine") && warning.contains("has_tech is not recorded")), "and names the module and the reason: {:?}", unknown.warnings);
}

#[test]
fn roles_resources_and_missing_inputs_never_guess() {
    content_reader_script::test_game::enter();
    let loc = localisation(&[
        ("tank_designer_anti_tank", "Synthetic role AT"),
        ("tank_designer_light_tank_chassis", "Synthetic Light Tank"),
        ("armor", "Armor technology"),
        ("plane_designer_cas", "Synthetic role CAS"),
        ("custom_ore", "Custom Ore"),
    ]);

    let td_mask = category_mask("armor").unwrap() | category_mask("anti_tank").unwrap();
    assert_eq!(
        resolve_tank_role_and_frame("medium_tank_chassis", td_mask, &loc),
        Some(("Synthetic role AT".to_owned(), None))
    );
    assert_eq!(
        resolve_tank_role_and_frame("light_tank_chassis", category_mask("armor").unwrap(), &loc),
        Some(("Synthetic Light Tank".to_owned(), None)),
        "a tank with no special role is named for its chassis, never for its technology category"
    );
    assert_eq!(
        resolve_tank_role_and_frame("custom_mod_mech_chassis", category_mask("armor").unwrap(), &loc),
        None
    );

    let cas_mask = category_mask("cas").unwrap();
    assert_eq!(
        resolve_plane_role(cas_mask, &loc).as_deref(),
        Some("Synthetic role CAS")
    );
    assert_eq!(resolve_plane_role(0, &loc), None);

    let empty_resources = ResourceDatabase::default();
    let mut warnings = Vec::new();
    assert_eq!(
        format_resources_text(None, &empty_resources, &loc, &mut warnings),
        ""
    );
    let bill = vec![
        RecordedResource {
            key: Some("custom_ore".to_owned()),
            token: 1,
            amount: 300_000,
        },
        RecordedResource {
            key: None,
            token: 99,
            amount: 200_000,
        },
    ];
    assert_eq!(
        format_resources_text(Some(&bill), &empty_resources, &loc, &mut warnings),
        "3 Custom Ore 2"
    );
    assert_eq!(warnings.len(), 2);
    assert!(warnings[0].contains("custom_ore"));
    assert!(warnings[1].contains("99"));
}

#[test]
fn the_role_comes_from_the_variants_own_classification() {
    let db = test_database();
    let tank = db.named("light_tank_chassis_1").unwrap();
    let definition = VariantDefinitionRow {
        classifier_flags: 0b1010,
        ..VariantDefinitionRow::default()
    };
    let data = extract_design_data(inputs(DesignerKind::Tank, tank, &db, &definition));
    assert_eq!(data.category_mask, 0b1010);
    assert_ne!(db.category(tank), 0b1010);
}

#[test]
fn unresolved_modules_upgrades_and_manufacturers_stay_visible_as_unknown() {
    let db = test_database();
    let ship = db.named("ship_hull_light_2").unwrap();
    let definition = VariantDefinitionRow::default();
    let lexical = [LexicalTokenRow {
        token: 5,
        literal: b"fixed_ship_battery_slot".to_vec(),
    }];
    let modules = [VariantModuleRow {
        slot: 5,
        definition_token: 77,
        definition_active: 1,
        ..VariantModuleRow::default()
    }];
    let upgrades = [VariantUpgradeRow {
        definition_token: 88,
        level: 3,
        ..VariantUpgradeRow::default()
    }];
    let state = VariantDesignState {
        design_team: 12,
        design_team_traits: 0,
        ..VariantDesignState::default()
    };
    let mut fed = inputs(DesignerKind::Ship, ship, &db, &definition);
    fed.lexical = &lexical;
    fed.module_rows = Ok(&modules);
    fed.upgrade_rows = Ok(&upgrades);
    fed.design_state = Some(&state);
    fed.mio_lookup = Some(Err("IndustrialOrganisations is truncated".to_owned()));
    let data = extract_design_data(fed);

    let RecordedModules::Available { slots, .. } = &data.fitted_modules else {
        panic!("modules were recorded");
    };
    assert!(matches!(
        slots.get("fixed_ship_battery_slot"),
        Some(FittedSlot::Unresolved { token: 77, .. })
    ));
    let resources = viewer_native_gui::test_support::gui::fixture();
    assert!(matches!(
        slot_icon_for("fixed_ship_battery_slot", "", &data, &db, &resources),
        SlotIcon::Unknown { ref sprite, .. } if sprite == "GFX_EMI_unknown"
    ));

    let RecordedUpgrades::Available {
        unresolved_reason, ..
    } = &data.upgrades
    else {
        panic!("upgrades were recorded");
    };
    assert!(unresolved_reason.as_deref().is_some_and(|why| why.contains("88")));

    assert_eq!(
        data.mio,
        RecordedMio::Unresolved {
            id: 12,
            trait_count: Some(0),
            reason: "Not recorded: IndustrialOrganisations is unavailable at this hour (IndustrialOrganisations is truncated).".to_owned(),
        }
    );
}

#[test]
fn a_named_bonus_designs_recorded_residual_stats_are_shown() {
    content_reader_script::test_game::with(|game| {
        game.auxiliary(|tables| {
            tables.stat_metadata = Ok(vec![
                ("lg_attack", "STAT_NAVY_LG_ATTACK", true),
                ("naval_speed", "STAT_NAVY_MAXIMUM_SPEED", false),
            ]);
        })
    });
    let attack = stat_index(b"lg_attack").unwrap();
    let mut state = VariantDesignState {
        named_bonuses: vec![1],
        stat_cache: vec![
            VariantStatEntry { index: attack as u32, value: 2_850_000 },
            VariantStatEntry { index: stat_index(b"naval_speed").unwrap() as u32, value: 3_250_000 },
        ],
        ..VariantDesignState::default()
    };
    let mut warnings = Vec::new();
    for kind in [DesignerKind::Tank, DesignerKind::Plane, DesignerKind::Ship] {
        let residuals = extract_unresolved_residuals(Some(&state), kind, &mut warnings);
        assert_eq!(residuals.get(&attack), Some(&2_850_000));
    }

    state.named_bonuses.clear();
    for kind in [DesignerKind::Tank, DesignerKind::Plane] {
        assert!(extract_unresolved_residuals(Some(&state), kind, &mut warnings).is_empty());
    }
    let mut columns = |kind| {
        let stats = RecordedStats::Available {
            values: [None; 10],
            residuals: extract_unresolved_residuals(Some(&state), kind, &mut warnings),
        };
        build_stat_columns(kind, &stats, None, None, None)
    };
    let ship = columns(DesignerKind::Ship);
    assert_eq!(ship.combat[0].value.as_deref(), Some("28.5"));
    assert_eq!(ship.base[0].value.as_deref(), Some("32.5 kn"));
    use content_reader_script::test_game;
    test_game::with(test_game::with_strength_factor);
    state.stat_cache = vec![VariantStatEntry { index: 78, value: 12_345 }];
    let residuals = extract_unresolved_residuals(Some(&state), DesignerKind::Ship, &mut warnings);
    assert_eq!(residuals.get(&78), Some(&12_345));
    assert!(warnings.is_empty(), "{warnings:?}");
    test_game::enter();
    assert!(extract_unresolved_residuals(Some(&state), DesignerKind::Ship, &mut warnings).is_empty());
    assert_eq!(warnings.len(), 1);
}

fn subunit(scope: u32, token: u32, ordinal: u32, unlocked: bool, archetype: u32, stats: &[(usize, i64)]) -> SubunitDesignRow {
    let mut block = vec![0; VariantStatsRow::BASE_STAT_COUNT];
    for &(index, value) in stats {
        block[index] = value;
    }
    SubunitDesignRow {
        scope,
        token,
        design: replay_data::rows::SubunitDesign {
            stats: block,
            types: 0b10,
            requirements: vec![replay_data::rows::LocalSubunitRequirement { archetype_token: archetype, amount_raw: 6_000_000 }],
            ..Default::default()
        },
        listing: Recorded::Value(replay_data::rows::SubunitListing { ordinal, unlocked, module_needs: Vec::new() }),
        cost_modifier: Recorded::NotRecorded,
        adjusters: Recorded::NotRecorded,
    }
}

#[test]
fn a_tank_shows_hp_and_supply_use_of_its_countrys_first_unlocked_matching_subunit() {
    let db = test_database();
    let layers = ResolvedLayers::from_folders(&[]).unwrap();
    let definition = VariantDefinitionRow { id: 9, creator_link: 4, archetype_token: 70, classifier_flags: 0b10, ..Default::default() };
    let state = VariantDesignState {
        stat_cache: vec![
            VariantStatEntry { index: 0x3d, value: 50_000 },
            VariantStatEntry { index: 0x0b, value: 0 },
        ],
        ..VariantDesignState::default()
    };
    let light_armor = [(0x3d, 200_000), (0x0b, 22_000)];
    let mut designs = vec![
        subunit(SubunitDesignRow::GLOBAL, 11, 1, true, 70, &[(0x3d, 900_000)]),
        subunit(4, 10, 2, true, 70, &[(0x3d, 100_000)]),
        subunit(4, 11, 0, false, 70, &[(0x3d, 700_000)]),
        subunit(4, 12, 1, true, 70, &light_armor),
        subunit(5, 13, 0, true, 70, &[(0x3d, 800_000)]),
    ];
    let composed_figures = |designs: &[SubunitDesignRow], state: &VariantDesignState| {
        subunit_figures(DesignerKind::Tank, SubunitInputs { definition: &definition, design_state: Some(state), designs, modules: &[], lexical: &[], equipment_db: &db, lanes: None }, &layers)
    };
    let figures = |designs: &[SubunitDesignRow], state: &VariantDesignState| composed_figures(designs, state).map(|figures| SubunitFigures { composed: BTreeMap::new(), ..figures });
    assert_eq!(
        figures(&designs, &state),
        Some(SubunitFigures { max_strength: Some(350_000), supply_consumption: Some(22_000), ..Default::default() }),
        "the creator's own list, in list order, skipping a locked copy: 2 + (1 + 2) x 0.5 and 0.22"
    );
    let columns = build_stat_columns(DesignerKind::Tank, &RecordedStats::MissingRow { residuals: no_residuals() }, figures(&designs, &state), None, None);
    assert_eq!((columns.base[2].value.as_deref(), columns.base[3].value.as_deref()), (Some("3.5"), Some("0.22")));
    assert!(columns.base[2].detail.is_none() && columns.base[3].detail.is_none());
    let soft = stat_index(b"soft_attack").unwrap();
    let mut armed = state.clone();
    armed.stat_cache.push(VariantStatEntry { index: soft as u32, value: 1_250_000 });
    let shown = build_stat_columns(DesignerKind::Tank, &RecordedStats::MissingRow { residuals: no_residuals() }, composed_figures(&designs, &armed), None, None);
    let soft_line = shown.combat.iter().find(|line| line.label_key == "STAT_ARMY_SOFT_ATTACK").unwrap();
    assert_eq!(soft_line.value.as_deref(), Some("12.5"), "a design with no named bonus shows each stat line as the game's designer composes it");
    let mut fast = designs.clone();
    fast[3].design.stats[0x3e] = 10_000;
    let mut lanes = [None; 10];
    lanes[VariantStatsRow::MAXIMUM_SPEED] = Some(600_000);
    let doctrine = subunit_figures(DesignerKind::Tank, SubunitInputs { definition: &definition, design_state: Some(&state), designs: &fast, modules: &[], lexical: &[], equipment_db: &db, lanes: Some(lanes) }, &layers);
    let columns = build_stat_columns(DesignerKind::Tank, &RecordedStats::Available { values: lanes, residuals: no_residuals() }, doctrine, None, None);
    assert_eq!(columns.base[0].value.as_deref(), Some("6.6 km/h"), "a recorded lane stat takes the sub-unit's modifier too, as a doctrine's +10% speed shows in the game's designer");
    let flame = build_stat_columns(DesignerKind::Tank, &RecordedStats::MissingRow { residuals: no_residuals() }, Some(SubunitFigures { max_strength: Some(25_000), supply_consumption: Some(2_500), ..Default::default() }), None, None);
    assert_eq!((flame.base[2].value.as_deref(), flame.base[3].value.as_deref()), (Some("0.2"), Some("0.02")), "the game's formatter cuts to the shown decimals: 0.025 shows 0.02, as a flame tank's Supply Use does in game");

    designs.retain(|row| row.scope != 4 || row.token == 11);
    assert_eq!(
        figures(&designs, &state),
        Some(SubunitFigures { max_strength: Some(50_000), supply_consumption: Some(0), ..Default::default() }),
        "no unlocked sub-unit takes the design: the design's own figures"
    );
    designs[1].listing = Recorded::NotRecorded;
    assert_eq!(figures(&designs, &state), None, "a recording made before the sub-unit lists were recorded");
    let plain = build_stat_columns(DesignerKind::Tank, &RecordedStats::MissingRow { residuals: no_residuals() }, None, None, None);
    assert_eq!((plain.base[2].value.as_ref(), plain.base[2].detail.as_ref()), (None, None), "the plain state, with no note");
}

#[test]
fn a_plane_shows_supply_use_as_its_subunits_wing_size_times_the_air_supply_need_factor() {
    content_reader_script::test_game::enter();
    let dir = std::env::temp_dir().join(format!("battleplan-plane-supply-test-{}", uuid::Uuid::new_v4()));
    let units = dir.join("common").join("units");
    fs::create_dir_all(units.join("equipment")).unwrap();
    fs::create_dir_all(dir.join("common").join("defines")).unwrap();
    fs::write(
        units.join("equipment").join("air.txt"),
        b"equipments = { small_plane_airframe = { is_archetype = yes type = fighter } cv_small_plane_airframe = { is_archetype = yes type = fighter carrier_capable = yes } }",
    )
    .unwrap();
    fs::write(
        units.join("air.txt"),
        b"sub_units = { fighter = { type = fighter need = { small_plane_airframe = 1 } land_air_wing_size = 100 } cv_fighter = { type = fighter need = { cv_small_plane_airframe = 1 } carrier_air_wing_size = 10 land_air_wing_size = 100 } }",
    )
    .unwrap();
    fs::write(dir.join("common").join("defines").join("00_defines.lua"), b"NDefines = { NAir = { SUPPLY_NEED_FACTOR = 0.36 } }").unwrap();
    let layers = ResolvedLayers::from_folders(&[(&dir, &[][..])]).unwrap();
    let db = Database::load(&layers).unwrap();
    let lexical = [
        LexicalTokenRow { token: 21, literal: b"fighter".to_vec() },
        LexicalTokenRow { token: 22, literal: b"cv_fighter".to_vec() },
    ];
    let designs = [subunit(4, 21, 0, true, 70, &[]), subunit(4, 22, 1, true, 71, &[])];
    let supply = |archetype_token: u32| {
        let definition = VariantDefinitionRow { id: 9, creator_link: 4, archetype_token, classifier_flags: 0b10, ..Default::default() };
        subunit_figures(DesignerKind::Plane, SubunitInputs { definition: &definition, design_state: None, designs: &designs, modules: &[], lexical: &lexical, equipment_db: &db, lanes: None }, &layers)
    };
    assert_eq!(supply(70), Some(SubunitFigures { max_strength: None, supply_consumption: Some(36_000), ..Default::default() }), "a land wing of 100 at 0.36 per 100 planes");
    assert_eq!(supply(71).and_then(|figures| figures.supply_consumption), Some(3_600), "a carrier-capable airframe uses its carrier wing size");
    assert_eq!(supply(72).and_then(|figures| figures.supply_consumption), Some(0), "no sub-unit takes the design");
    let columns = build_stat_columns(DesignerKind::Plane, &RecordedStats::MissingRow { residuals: no_residuals() }, supply(70), None, None);
    let line = columns.base.iter().chain(&columns.combat).chain(&columns.misc).find(|line| line.label_key == "STAT_ARMY_SUPPLY_CONSUMPTION").unwrap();
    assert_eq!((line.value.as_deref(), line.detail.as_deref()), (Some("0.36"), None));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_truncated_table_answers_for_a_key_it_witnessed_and_refuses_one_it_did_not() {
    let rows = TableRows::VariantDefinitions(vec![VariantDefinitionRow {
        id: 5,
        ..VariantDefinitionRow::default()
    }]);
    let frame = frame_with(vec![(
        TableId::VariantDefinitions,
        TableView::Truncated { rows, missing: 3 },
    )]);
    let found =
        witnessed_single_key::<tables::VariantDefinitions, _>(&frame, 5_u64, |row| row.id).unwrap();
    assert_eq!(found.map(|row| row.id), Some(5));
    let refused =
        witnessed_single_key::<tables::VariantDefinitions, _>(&frame, 6_u64, |row| row.id).unwrap_err();
    assert!(refused.contains("truncated"));
}

#[test]
fn the_designs_country_is_joined_through_country_links_and_never_borrowed() {
    let frame = frame_with(vec![
        (
            TableId::Countries,
            TableView::Complete(TableRows::Countries(vec![
                CountryRow {
                    id: 3,
                    canonical_slot: 3,
                    tag: b"CCC".to_vec(),
                    ..CountryRow::default()
                },
                CountryRow {
                    id: 77,
                    canonical_slot: 77,
                    tag: b"EEE".to_vec(),
                    ..CountryRow::default()
                },
            ])),
        ),
        (
            TableId::CountryLinks,
            TableView::Complete(TableRows::CountryLinks(vec![
                CountryLinkRow {
                    id: 3,
                    canonical_slot: 77,
                },
                CountryLinkRow {
                    id: 77,
                    canonical_slot: 3,
                },
            ])),
        ),
        (
            TableId::CountryAppearance,
            TableView::Complete(TableRows::CountryAppearance(vec![
                CountryAppearanceRow {
                    country: 3,
                    ..CountryAppearanceRow::default()
                },
                CountryAppearanceRow {
                    country: 77,
                    ..CountryAppearanceRow::default()
                },
            ])),
        ),
    ]);
    let created_by = |link| VariantDefinitionRow {
        creator_link: link,
        ..VariantDefinitionRow::default()
    };
    assert_eq!(resolve_variant_tag(&frame, &created_by(77)), "CCC");
    assert_eq!(resolve_variant_tag(&frame, &created_by(3)), "EEE");
    assert_eq!(resolve_variant_tag(&frame, &created_by(0)), "");
}

#[test]
fn a_mod_designer_with_upgrade_controls_reads_variant_upgrades() {
    content_reader_script::test_game::enter();
    let gui = native::read_at(
        br#"guiTypes = {
            containerWindowType = {
                name = "plane_designer_view"
                size = { width = 200 height = 200 }
                containerWindowType = {
                    name = "equipment_modules"
                    size = { width = 200 height = 200 }
                    containerWindowType = { name = "equipment_upgrade_0" size = { width = 20 height = 20 } }
                }
            }
            containerWindowType = {
                name = "plain_plane_view"
                size = { width = 200 height = 200 }
                containerWindowType = { name = "equipment_modules" size = { width = 200 height = 200 } }
            }
        }"#,
        [400, 300],
    );
    assert!(reads_upgrades(DesignerKind::Plane, gui.template("plane_designer_view")));
    assert!(!reads_upgrades(DesignerKind::Plane, gui.template("plain_plane_view")));
    assert!(reads_upgrades(DesignerKind::Upgrade(UpgradeDomain::Air), None));
}

fn hidden(layout: &Layout, name: &str) -> bool {
    !layout.parts.iter().any(|part| part.path.ends_with(name))
}

#[test]
fn an_unknown_auto_upgrade_hides_the_box_and_shows_n_a_with_its_reason_and_only_the_design_steps_are_drawn() {
    content_reader_script::test_game::enter();
    let db = test_database();
    let tank = db.named("light_tank_chassis_1").unwrap();
    let gui = native::read_at(
        br#"guiTypes = {
            containerWindowType = {
                name = "tank_designer_view"
                size = { width = 300 height = 200 }
                buttonType = {
                    name = "auto_upgraded_checkbox_button"
                    position = { x = 40 y = 50 }
                    spriteType = "GFX_even"
                }
                buttonType = { name = "save_button" position = { x = 100 y = 50 } spriteType = "GFX_even" }
                iconType = { name = "experience_bg" position = { x = 10 y = 150 } spriteType = "GFX_even" }
                instantTextBoxType = { name = "experience" position = { x = 10 y = 150 } font = "Main_14" text = "XP" maxWidth = 40 maxHeight = 20 }
                instantTextBoxType = { name = "refit_cost" position = { x = 60 y = 150 } font = "Main_14" text = "Refit" maxWidth = 40 maxHeight = 20 }
                buttonType = { name = "design_team_button" position = { x = 120 y = 150 } spriteType = "GFX_even" }
                containerWindowType = {
                    name = "engine_upgrade"
                    size = { width = 60 height = 20 }
                    buttonType = { name = "btn_inc" spriteType = "GFX_even" }
                    buttonType = { name = "btn_dec" position = { x = 20 y = 0 } spriteType = "GFX_even" }
                }
            }
            containerWindowType = {
                name = "stat_entry"
                size = { width = 60 height = 20 }
                instantTextBoxType = { name = "label" font = "Main_14" maxWidth = 40 maxHeight = 20 }
                instantTextBoxType = { name = "value" position = { x = 40 y = 0 } font = "Main_14" maxWidth = 20 maxHeight = 20 }
            }
        }"#,
        [400, 300],
    );
    let root = gui.template("tank_designer_view").unwrap();
    let stat_root = gui.template("stat_entry").unwrap();
    let resources = viewer_native_gui::test_support::gui::fixture();
    let loc = Localisation::default();
    let definition = VariantDefinitionRow::default();
    let state = VariantDesignState::default();
    let resource_db = ResourceDatabase::default();
    let lay_out = |data: &EquipmentDesignData| {
        let mut tooltips = BTreeMap::new();
        layout_window(root, &resources, [400, 300], |instance| {
            configure_main_window(
                root,
                &resources,
                &loc,
                instance,
                MainWindowContext {
                    dropdown: &roles::Dropdown { data, roles: Vec::new() },
                    picking: &picker::Picking { data, equipment: None, database: &Database::default(), xp: None, factors: None, role_icons: None, admission: None },
                    data,
                    resource_db: &resource_db,
                    equipment_icon: &ResolvedEquipmentIcon::NoneExpected,
                    mio_sprite: None,
                },
                &mut tooltips,
            );
        })
        .unwrap()
    };

    let mut unknown_inputs = inputs(DesignerKind::Tank, tank, &db, &definition);
    unknown_inputs.design_state_reason = Some("Not recorded: synthetic reason.".to_owned());
    let unknown = extract_design_data(unknown_inputs);
    assert_eq!(unknown.auto_upgraded, None);
    let layout = lay_out(&unknown);
    assert!(hidden(&layout, "auto_upgraded_checkbox_button"));
    for control in ["save_button", "experience_bg"] {
        assert!(!hidden(&layout, control), "{control} is drawn as the game draws the designer's bar");
    }
    assert!(hidden(&layout, "experience"), "an experience the recording does not hold is not drawn, rather than the box's raw default text");
    assert!(hidden(&layout, "refit_cost"), "no refit is under way, so the refit cost is not drawn");
    for control in ["btn_inc", "btn_dec"] {
        assert!(!hidden(&layout, control), "{control} steps an upgrade in the window, as the game's does");
    }
    assert!(hidden(&layout, "design_team_button"), "a design with no design company draws no empty slot inviting one to be assigned");
    let mut plan = ComposedPlan::default();
    compose_unknown_auto_upgrade(&layout, root, stat_root, &resources, &loc, &unknown, &mut plan).unwrap();
    assert_eq!(plan.sub_windows.len(), 1);
    assert_eq!(plan.sub_windows[0].path_prefix, "auto_upgraded_missing/");
    let region = &plan.extra_regions[0];
    assert!(region.path.ends_with("auto_upgraded_checkbox_button"));
    assert_eq!(
        region.tooltip.as_ref().map(|tip| (tip.body.as_deref(), tip.missing.as_slice())),
        Some((None, &["Not recorded: synthetic reason.".to_owned()][..]))
    );

    let mut known_inputs = inputs(DesignerKind::Tank, tank, &db, &definition);
    known_inputs.design_state = Some(&state);
    let known = extract_design_data(known_inputs);
    assert_eq!(known.auto_upgraded, Some(false));
    let layout = lay_out(&known);
    assert!(!hidden(&layout, "auto_upgraded_checkbox_button"));
    let mut plan = ComposedPlan::default();
    compose_unknown_auto_upgrade(&layout, root, stat_root, &resources, &loc, &known, &mut plan).unwrap();
    assert!(plan.sub_windows.is_empty() && plan.extra_regions.is_empty());
}

#[test]
fn the_upgrade_designer_shows_an_assigned_design_company_and_no_empty_slot_without_one() {
    content_reader_script::test_game::enter();
    let db = test_database();
    let equipment = db.named("light_tank_chassis_1").unwrap();
    let gui = native::read_at(
        br#"guiTypes = {
            containerWindowType = {
                name = "equipment_upgrade_designer_window"
                size = { width = 300 height = 200 }
                containerWindowType = {
                    name = "change_design_team"
                    position = { x = 20 y = 100 }
                    size = { width = 200 height = 60 }
                    instantTextBoxType = { name = "change_design_team_label" position = { x = 60 y = 10 } font = "Main_14" text = "Company" maxWidth = 80 maxHeight = 20 }
                    buttonType = { name = "open_roster" position = { x = 10 y = 0 } spriteType = "GFX_even" }
                }
            }
        }"#,
        [400, 300],
    );
    let root = gui.template("equipment_upgrade_designer_window").unwrap();
    let resources = viewer_native_gui::test_support::gui::fixture();
    let loc = Localisation::default();
    let definition = VariantDefinitionRow::default();
    let resource_db = ResourceDatabase::default();
    let lay_out = |data: &EquipmentDesignData| {
        let mut tooltips = BTreeMap::new();
        let layout = layout_window(root, &resources, [400, 300], |instance| {
            configure_main_window(
                root,
                &resources,
                &loc,
                instance,
                MainWindowContext { dropdown: &roles::Dropdown { data, roles: Vec::new() }, picking: &picker::Picking { data, equipment: None, database: &Database::default(), xp: None, factors: None, role_icons: None, admission: None }, data, resource_db: &resource_db, equipment_icon: &ResolvedEquipmentIcon::NoneExpected, mio_sprite: None },
                &mut tooltips,
            );
        })
        .unwrap();
        (layout, tooltips)
    };
    let mut data = extract_design_data(inputs(DesignerKind::Upgrade(UpgradeDomain::Land), equipment, &db, &definition));

    data.mio = RecordedMio::Resolved(ResolvedMio { name: "Synthetic Works".to_owned(), sprite: None, trait_count: Some(2) });
    let (layout, tooltips) = lay_out(&data);
    assert!(!hidden(&layout, "open_roster") && !hidden(&layout, "change_design_team_label"), "the design's company is a recorded fact, drawn in its slot under its label");
    assert!(tooltips.keys().any(|path| path.ends_with("open_roster")), "and named on hover");

    data.mio = RecordedMio::None;
    let (layout, _) = lay_out(&data);
    assert!(hidden(&layout, "open_roster") && hidden(&layout, "change_design_team_label"), "with no company there is no empty slot inviting one to be assigned");
}

#[test]
fn a_missing_or_refused_icon_hides_the_template_art_and_gives_no_hover() {
    content_reader_script::test_game::enter();
    let gui = native::read_at(
        br#"guiTypes = {
            containerWindowType = {
                name = "designer"
                size = { width = 200 height = 200 }
                containerWindowType = {
                    name = "icon_selection_container"
                    size = { width = 100 height = 100 }
                    buttonType = { name = "btn_equipment_icon" spriteType = "GFX_even" }
                }
            }
        }"#,
        [400, 300],
    );
    let root = gui.template("designer").unwrap();
    let resources = viewer_native_gui::test_support::gui::fixture();
    for icon in [
        ResolvedEquipmentIcon::Missing {
            reason: "no layer holds it".to_owned(),
        },
        ResolvedEquipmentIcon::Refused {
            reason: "not a plain sprite".to_owned(),
            construct: "corneredTileSpriteType".to_owned(),
        },
    ] {
        let layout = layout_window(root, &resources, [400, 300], |instance| {
            apply_equipment_icon(
                instance,
                root,
                "icon_selection_container/btn_equipment_icon",
                &icon,
                &resources,
            );
        })
        .unwrap();
        assert!(hidden(&layout, "btn_equipment_icon"), "{icon:?}");
    }
}

#[test]
fn stat_rows_follow_the_declared_grid_show_a_missing_key_by_name_and_refuse_a_renamed_value() {
    let db = test_database();
    let definition = VariantDefinitionRow::default();
    let data = extract_design_data(inputs(DesignerKind::Upgrade(UpgradeDomain::Land), db.named("light_tank_chassis_1").unwrap(), &db, &definition));
    content_reader_script::test_game::enter();
    let gui = native::read_at(
        br#"guiTypes = {
            containerWindowType = {
                name = "designer"
                size = { width = 400 height = 200 }
                gridBoxType = {
                    name = "stats_grid"
                    position = { x = 0 y = 0 }
                    size = { width = 300 height = 100 }
                    slotsize = { width = 150 height = 25 }
                    max_slots_horizontal = 2
                    add_horizontal = yes
                }
            }
            containerWindowType = {
                name = "stat_entry"
                size = { width = 100 height = 20 }
                instantTextBoxType = { name = "label" font = "Main_14" maxWidth = 60 maxHeight = 20 }
                instantTextBoxType = { name = "value" position = { x = 60 y = 0 } font = "Main_14" maxWidth = 40 maxHeight = 20 }
            }
            containerWindowType = {
                name = "renamed_entry"
                size = { width = 100 height = 20 }
                instantTextBoxType = { name = "label" font = "Main_14" maxWidth = 60 maxHeight = 20 }
                instantTextBoxType = { name = "amount" font = "Main_14" maxWidth = 40 maxHeight = 20 }
            }
        }"#,
        [400, 300],
    );
    let root = gui.template("designer").unwrap();
    let grid = find_direct(root, "stats_grid").unwrap();
    let resources = viewer_native_gui::test_support::gui::fixture();
    let layout = layout_window(root, &resources, [400, 300], |_| {}).unwrap();
    let loc = localisation(&[("STAT_SYNTHETIC_A", "Alpha"), ("STAT_SYNTHETIC_A_DESC", "What alpha does")]);
    let mut lines = ["STAT_SYNTHETIC_A", "STAT_SYNTHETIC_B", "STAT_SYNTHETIC_C"].map(|key| StatLine {
        label_key: key,
        stat: None,
        raw: Some(100_000),
        value: Some("1".to_owned()),
        detail: None,
        change: None,
    });
    lines[0].change = Some("Unsaved changes:  +1".to_owned());
    let mut plan = ComposedPlan::default();
    compose_stat_grid(
        &layout,
        grid,
        gui.template("stat_entry").unwrap(),
        StatGridSpec {
            data: &data,
            stat_window_name: "stat_entry",
            value_child: "value",
            lines: &lines,
        },
        &resources,
        &loc,
        &mut plan,
    )
    .unwrap();
    let origins: Vec<[f32; 2]> = plan
        .sub_windows
        .iter()
        .map(|sub| {
            let [x, y, ..] = sub.regions[0].rect;
            [x, y]
        })
        .collect();
    assert_eq!(origins[1][0] - origins[0][0], 150.0);
    assert_eq!(origins[2][1] - origins[0][1], 25.0);
    assert_eq!(origins[2][0], origins[0][0]);
    let missing_title = |index: usize| {
        plan.sub_windows[index]
            .tooltip_overrides
            .values()
            .next()
            .map(|tip| tip.title.clone())
    };
    assert_eq!(missing_title(0), Some(format!("{COLOR}YAlpha{COLOR}!")), "the game writes the stat's name in yellow");
    assert_eq!(missing_title(1), Some(format!("{COLOR}YSTAT_SYNTHETIC_B{COLOR}!")), "a name the localisation lacks shows its key");
    let body = |index: usize| plan.sub_windows[index].tooltip_overrides.values().next().and_then(|tip| tip.body.clone());
    assert_eq!(body(0).as_deref(), Some("What alpha does\n\nUnsaved changes:  +1"), "an edited stat's hover ends, after a blank line, with its unsaved change");
    assert_eq!(body(1), None);
    assert!(plan.warnings.iter().any(|line| line.contains("STAT_SYNTHETIC_B")));

    let refused = compose_stat_grid(
        &layout,
        grid,
        gui.template("renamed_entry").unwrap(),
        StatGridSpec {
            data: &data,
            stat_window_name: "renamed_entry",
            value_child: "value",
            lines: &lines,
        },
        &resources,
        &loc,
        &mut ComposedPlan::default(),
    )
    .unwrap_err();
    assert!(matches!(refused, GameWindowError::Refused(ref why) if why.contains("'value'")));
}

#[test]
fn the_cached_frame_changes_with_the_selected_icon() {
    let db = test_database();
    let ship = db.named("ship_hull_light_2").unwrap();
    let definition = VariantDefinitionRow::default();
    let data = extract_design_data(inputs(DesignerKind::Ship, ship, &db, &definition));
    let sprite = |name: &str| Icon::Sprite(name.to_owned());
    assert_ne!(
        fingerprint_frame(&data, &sprite("GFX_icon_democratic")),
        fingerprint_frame(&data, &sprite("GFX_icon_fascist"))
    );
}



#[test]
fn a_doctrine_bonus_is_named_from_the_registry_its_source_kind_picks_as_the_game_looks_it_up() {
    use content_reader_military::doctrines::{Database as Doctrines, Name};
    use content_reader_parser::tokens::Token;
    let lexical = vec![
        LexicalTokenRow { token: 900, literal: b"mobile_warfare".to_vec() },
        LexicalTokenRow { token: 901, literal: b"blitzkrieg".to_vec() },
    ];
    let mut database = Doctrines::default();
    database.grand.insert(Token::c_str(b"mobile_warfare"), Name { value: b"MOBILE_WARFARE_NAME".to_vec(), refusal: None });
    database.sub.insert(Token::c_str(b"blitzkrieg"), Name { value: b"BLITZKRIEG_NAME".to_vec(), refusal: None });
    database.sub.insert(Token::c_str(b"mobile_warfare"), Name { value: Vec::new(), refusal: Some("a bound name".to_owned()) });
    let database = Arc::new(database);
    let doctrines = || -> Result<Arc<Doctrines>, String> { Ok(Arc::clone(&database)) };
    let row = |source_kind: u8, source_id: u32| replay_data::rows::CountryUnitBonusRow { source_kind, source_id, ..Default::default() };
    let doctrine = |key: &str| BonusName::Doctrine(key.to_owned());
    assert_eq!(bonus_name(&row(3, 900), &lexical, &doctrines), doctrine("MOBILE_WARFARE_NAME"), "a grand doctrine's bonus");
    assert_eq!(bonus_name(&row(6, 900), &lexical, &doctrines), doctrine("MOBILE_WARFARE_NAME"), "a grand doctrine milestone's bonus is named from the grand doctrines too");
    assert_eq!(bonus_name(&row(4, 901), &lexical, &doctrines), doctrine("BLITZKRIEG_NAME"), "a sub-doctrine's bonus");
    assert_eq!(bonus_name(&row(5, 901), &lexical, &doctrines), doctrine("BLITZKRIEG_NAME"), "a mastery reward's bonus is named from the sub-doctrines");
    assert_eq!(bonus_name(&row(3, 901), &lexical, &doctrines), BonusName::Empty, "a token the registry does not hold names nothing, as the game's lookup misses");
    assert!(matches!(bonus_name(&row(4, 900), &lexical, &doctrines), BonusName::Unknown(why) if why.contains("a bound name")), "a name the window cannot read is left out by name");
    assert!(matches!(bonus_name(&row(3, 902), &lexical, &doctrines), BonusName::Unknown(why) if why.contains("902")), "an unspelled token is left out by name");
    let unread = || -> Result<Arc<Doctrines>, String> { Err("no doctrines".to_owned()) };
    assert!(matches!(bonus_name(&row(3, 900), &lexical, &unread), BonusName::Unknown(why) if why.contains("no doctrines")));
    let labelled = replay_data::rows::CountryUnitBonusRow { label: b"SPIRIT_KEY".to_vec(), ..row(3, 900) };
    assert_eq!(bonus_name(&labelled, &lexical, &unread), BonusName::Key("SPIRIT_KEY".to_owned()), "a label wins before any doctrine lookup");
}

#[test]
fn a_technologys_sub_unit_bonus_is_its_exact_block_then_each_of_the_sub_units_categories_in_order() {
    content_reader_script::test_game::enter();
    let items = content_reader_parser::parser::parse(
        b"category_other = { soft_attack = 1 } category_tanks = { soft_attack = 0.05 hard_attack = 0.02 } light_armor = { soft_attack = 0.1 breakthrough = 0.2 } infantry = { soft_attack = 3 }",
    )
    .unwrap()
    .items;
    let technology = content_reader_military::technology::Definition { id: b"tank_tech".to_vec(), unit_bonus: items, ..Default::default() };
    let [soft, hard, breakthrough] = [b"soft_attack".as_slice(), b"hard_attack", b"breakthrough"].map(|key| stat_index(key).unwrap());
    assert_eq!(
        technology_steps(&technology, "light_armor", &["category_tanks".to_owned(), "category_missing".to_owned()]),
        [BTreeMap::from([(soft, 10_000), (breakthrough, 20_000)]), BTreeMap::from([(soft, 5_000), (hard, 2_000)])],
        "the sub-unit's own block first, then each of its categories in the sub-unit's order; another unit's or category's block is not its bonus"
    );
    assert!(technology_steps(&technology, "artillery", &[]).is_empty(), "a technology with no block for the sub-unit grants it nothing");
}

#[test]
fn the_save_button_reads_the_games_label_with_the_branchs_experience_and_what_the_change_costs() {
    use replay_data::rows::{DesignCountryModifierRow, DesignCountryTemplatesRow, ModifierDefinitionRow};
    let loc = localisation(&[("EQUIPMENT_DESIGNER_SAVE", "Keep £$XPICON$ $XPCOST|Y0$")]);
    let edited = save_label(&loc, edit::Experience::Navy, &Ok(1_200_000));
    assert!(edited.starts_with("Keep \u{13}navy_experience ") && edited.contains("12"), "the branch's experience icon and the conversion cost: {edited:?}");
    let unedited = save_label(&loc, edit::Experience::Army, &Ok(0));
    assert!(unedited.starts_with("Keep \u{13}army_experience ") && unedited.contains('0'), "an unchanged design saves for nothing, as the game's label says: {unedited:?}");
    let unknown = save_label(&loc, edit::Experience::Air, &Err("not recorded".to_owned()));
    assert!(unknown.starts_with("Keep \u{13}air_experience") && !unknown.chars().any(|c| c.is_ascii_digit()), "a cost the recording cannot give is left blank, never guessed: {unknown:?}");
    assert_eq!(save_label(&Localisation::default(), edit::Experience::Army, &Ok(0)), "EQUIPMENT_DESIGNER_SAVE", "a stack without the label names its key");

    let lexical = vec![
        LexicalTokenRow { token: 50, literal: b"equipment_upgrade_xp_cost".to_vec() },
        LexicalTokenRow { token: 51, literal: b"module_ship_torpedo_1_design_cost_factor".to_vec() },
        LexicalTokenRow { token: 52, literal: b"test_glider_design_cost_factor".to_vec() },
        LexicalTokenRow { token: 53, literal: b"test_kite_design_cost_factor".to_vec() },
    ];
    let frame = frame_with(vec![
        (
            TableId::ModifierDefinitions,
            TableView::Complete(TableRows::ModifierDefinitions(vec![
                ModifierDefinitionRow { index: 0x1d7, token: 50, ..Default::default() },
                ModifierDefinitionRow { index: 0x700, token: 51, ..Default::default() },
                ModifierDefinitionRow { index: 0x701, token: 52, ..Default::default() },
                ModifierDefinitionRow { index: 0x702, token: 53, ..Default::default() },
            ])),
        ),
        (
            TableId::DesignCountryModifiers,
            TableView::Complete(TableRows::DesignCountryModifiers(vec![
                DesignCountryModifierRow { country: 7, modifier: 0x1d7, value: Some(-20_000), failure: 0 },
                DesignCountryModifierRow { country: 9, modifier: 0x1d7, value: Some(0), failure: 0 },
                DesignCountryModifierRow { country: 9, modifier: DesignCountryModifierRow::BRIGADE_HEIGHT, value: Some(0), failure: 0 },
                DesignCountryModifierRow { country: 9, modifier: 0x702, value: Some(-15_000), failure: 0 },
            ])),
        ),
        (
            TableId::DesignCountryTemplates,
            TableView::Complete(TableRows::DesignCountryTemplates(vec![DesignCountryTemplatesRow { country: 7, uses: vec![1, 2, 3], factors: vec![10_000, 30_000, 50_000], equipment: vec![vec![40], vec![41, 40], vec![99]], failure: 0 }])),
        ),
    ]);
    assert_eq!(country_modifier(&frame, &lexical, 7, "equipment_upgrade_xp_cost", false), Ok(-20_000), "a modifier is found by the name the game registers it under");
    assert!(country_modifier(&frame, &lexical, 7, "module_ship_torpedo_1_design_cost_factor", true).is_err_and(|why| why.contains("does not hold")), "a value the recording lacks is named, never zero");
    assert_eq!(country_modifier(&frame, &lexical, 9, "module_ship_torpedo_1_design_cost_factor", true), Ok(0), "a module factor the census leaves out beside the country's brigade height row is zero");
    assert!(country_modifier(&frame, &lexical, 9, "naval_equipment_upgrade_xp_cost", true).is_err_and(|why| why.contains("do not name")));
    assert_eq!(ModuleFactors { frame: &frame, lexical: &lexical, country: 9 }.of("ship_torpedo_1"), Ok(0), "the picker reads each module's factor the same way");
    let layers = ResolvedLayers::from_folders(&[]).unwrap();
    let facts = |country: u32| RecordedSaveFacts { frame: &frame, lexical: &lexical, layers: &layers, country, equipment: [None, None] };
    assert_eq!(edit::SaveFacts::archetype_factor(&facts(9), "test_glider"), Ok(0), "a design changed to a type the country has never designed takes that archetype's factor from the census: zero beside the brigade height row");
    assert_eq!(edit::SaveFacts::archetype_factor(&facts(9), "test_kite"), Ok(-15_000), "a written archetype factor is read as recorded");
    assert!(
        edit::SaveFacts::archetype_factor(&facts(7), "test_glider").is_err_and(|why| why.contains("does not hold")),
        "without the country's census row an archetype factor the recording lacks is named, never zero"
    );
    assert!(country_modifier(&frame, &lexical, 7, "naval_equipment_upgrade_xp_cost", false).is_err_and(|why| why.contains("do not name")));
    assert_eq!(template_discount(&frame, 7, [Some(41), Some(40)]), Ok(30_000), "the largest discount of a template naming the design's type or its archetype");
    assert_eq!(template_discount(&frame, 7, [Some(42), Some(43)]), Ok(0), "no template, no discount");
    assert!(template_discount(&frame, 8, [Some(41), Some(40)]).is_err(), "a country whose templates are not recorded is named");
}

#[test]
fn the_upgrade_designers_save_button_reads_its_branchs_save_with_the_cost_or_rename() {
    let loc = localisation(&[("DESIGNER_NAVY_SAVE", "Save £navy_experience $VALUE|Y0$"), ("DESIGNER_RENAME", "Rename")]);
    let saved = upgrade_save_label(&loc, edit::Experience::Navy, &Ok(edit::UpgradeSave::Save), &Ok(300_000)).unwrap();
    assert!(saved.starts_with("Save \u{13}navy_experience") && saved.contains('3'), "the branch's save label with the base conversion cost: {saved:?}");
    let blank = upgrade_save_label(&loc, edit::Experience::Navy, &Ok(edit::UpgradeSave::Save), &Err("cost".to_owned())).unwrap();
    assert!(!blank.chars().any(|c| c.is_ascii_digit()), "an unknown cost is left blank: {blank:?}");
    assert_eq!(upgrade_save_label(&loc, edit::Experience::Army, &Ok(edit::UpgradeSave::Rename), &Ok(300_000)), Ok("Rename".to_owned()), "a rename shows no cost");
    assert!(upgrade_save_label(&loc, edit::Experience::Air, &Err("the company".to_owned()), &Ok(0)).is_err_and(|why| why.contains("the company")), "an undecided label is named, never guessed");
}

#[test]
fn a_ship_over_its_countrys_production_cost_cap_says_so_in_the_production_cost_hover() {
    use replay_data::rows::{DesignCountryModifierRow, ModifierDefinitionRow};
    let lexical = vec![
        LexicalTokenRow { token: 40, literal: b"ship_hull_heavy".to_vec() },
        LexicalTokenRow { token: 41, literal: b"production_cost_max_ship_hull_heavy".to_vec() },
        LexicalTokenRow { token: 42, literal: b"light_tank_chassis".to_vec() },
    ];
    let definition = VariantDefinitionRow { creator_link: 7, archetype_token: 40, ..Default::default() };
    let frame = |value: Option<Option<i64>>| {
        frame_with(vec![
            (TableId::ModifierDefinitions, TableView::Complete(TableRows::ModifierDefinitions(vec![ModifierDefinitionRow { index: 0x2c5, token: 41, ..Default::default() }]))),
            (
                TableId::DesignCountryModifiers,
                TableView::Complete(TableRows::DesignCountryModifiers(value.into_iter().map(|value| DesignCountryModifierRow { country: 7, modifier: 0x2c5, value, failure: u8::from(value.is_none()) }).collect())),
            ),
        ])
    };
    let modifier = "production_cost_max_ship_hull_heavy".to_owned();
    assert_eq!(production_cost_cap(&frame(Some(Some(2_450_000))), &lexical, &definition), Some(Ok(ProductionCostCap { modifier: modifier.clone(), value: 2_450_000 })), "the country's production_cost_max_ modifier for the design's archetype");
    assert!(matches!(production_cost_cap(&frame(None), &lexical, &definition), Some(Err(why)) if why.contains("does not hold")), "a recording made before the value was recorded says so");
    assert!(matches!(production_cost_cap(&frame(Some(None)), &lexical, &definition), Some(Err(why)) if why.contains("not readable")));
    let tank = VariantDefinitionRow { archetype_token: 42, ..definition };
    assert_eq!(production_cost_cap(&frame(None), &lexical, &tank), None, "an archetype the game registers no cap for has no line");
    let unnamed = VariantDefinitionRow { classifier_flags: engine_executable::native_values::equipment_type::SHIP_MASK, ..tank };
    assert!(matches!(production_cost_cap(&frame(None), &lexical, &unnamed), Some(Err(why)) if why.contains("do not name")), "a ship's archetype always has a cap, so a missing definition is named");

    let db = test_database();
    let equipment = db.named("ship_hull_light_2").unwrap();
    let mut data = extract_design_data(inputs(DesignerKind::Ship, equipment, &db, &VariantDefinitionRow::default()));
    let loc = localisation(&[("EQUIPMENT_DESIGNER_PRODUCTION_COST_DESC", "What one costs to build."), ("COST_RESTRICTED_DESIGN", "Designs costing over $MAX$ cannot be produced")]);
    data.restricted = Some(Ok(ProductionCostCap { modifier: modifier.clone(), value: 2_450_000 }));
    let tooltip = production_cost_tooltip(&data, &loc);
    assert_eq!(tooltip.body.as_deref(), Some("\nDesigns costing over 25 cannot be produced\n\n"), "a blank line, then the line with the cap rounded to a whole as the game rounds it");
    assert!(tooltip.missing.iter().any(|why| why.contains(&modifier) && why.contains("sources")), "the modifier's breakdown by source, which the recording lacks, is named: {:?}", tooltip.missing);
    data.restricted = Some(Ok(ProductionCostCap { modifier, value: 49_999 }));
    assert_eq!(production_cost_tooltip(&data, &loc).body, None, "a cap that rounds to zero adds nothing");
    let lines = localisation(&[
        ("DIVISION_PRODUCTION_COST_LAND", "Land $VALUE|2$"),
        ("DIVISION_PRODUCTION_COST_NAVAL", "Naval $VALUE|0$"),
        ("DIVISION_PRODUCTION_COST_NAVAL_MAX", "Naval $VALUE|0$/$MAX|0$"),
        ("DIVISION_PRODUCTION_COST_NAVAL_MAX_EXCEEDED", "Over $VALUE|0$/$MAX|0$"),
    ]);
    assert_eq!(format_production_cost(DesignerKind::Tank, Some(450_000), None, &lines), "Land 4.50", "the tank, plane and ship designers write the game's own production cost line");
    assert_eq!(format_production_cost(DesignerKind::Ship, Some(250_000_000), None, &lines), "Naval 2500");
    assert_eq!(format_production_cost(DesignerKind::Ship, Some(250_000_000), Some(300_000_000), &lines), "Naval 2500/3000", "under a cost cap the line names the cap");
    assert_eq!(format_production_cost(DesignerKind::Ship, Some(350_000_000), Some(300_000_000), &lines), "Over 3500/3000", "and over it the game's exceeded form");
    assert_eq!(format_production_cost(DesignerKind::Plane, Some(450_000), None, &localisation(&[])), "DIVISION_PRODUCTION_COST_LAND 4.50", "a stack without the line names its key and keeps the cost");
    data.restricted = Some(Err("the country's production_cost_max_ship_hull_heavy, which this recording does not hold".to_owned()));
    assert!(production_cost_tooltip(&data, &loc).missing.iter().any(|why| why.contains("does not hold")));
}

#[test]
fn a_design_without_a_live_company_is_never_offered_its_bonuses_and_a_missing_fact_is_named() {
    use content_reader_parser::parser::Item;
    use replay_data::rows::DesignOrganisationLivenessRow;
    let dir = std::env::temp_dir().join(format!("battleplan-design-company-test-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let layers = ResolvedLayers::from_folders(&[(&dir, &[][..])]).unwrap();
    let frame = frame_with(vec![(
        TableId::DesignOrganisationLiveness,
        TableView::Complete(TableRows::DesignOrganisationLiveness(vec![
            DesignOrganisationLivenessRow { organisation: 90, live: false },
            DesignOrganisationLivenessRow { organisation: 91, live: true },
        ])),
    )]);
    let database = Database::default();
    let facts = CompanyFacts { frame: &frame, lexical: &[], layers: &layers, database: &database, equipment_key: "synthetic" };
    let unread = |_: u64, _: &[Item], _: &[Item]| -> Result<bool, String> { panic!("no trigger is read") };
    let design = |team: u64| VariantDesignState { design_team: team, ..Default::default() };
    assert_eq!(company_would_change(&facts, Some(&design(0)), unread), Ok(false), "a design without a company");
    assert_eq!(company_would_change(&facts, Some(&design(90)), unread), Ok(false), "a company the game no longer resolves gives nothing, as DesignTeamWouldChangeBonuses finds no organisation");
    assert!(company_would_change(&facts, Some(&design(92)), unread).is_err_and(|why| why.contains("still exists")), "whether a company exists is never guessed");
    assert!(company_would_change(&facts, Some(&design(91)), unread).is_err_and(|why| why.contains("the company")), "a live company the hour does not hold is named");
    assert!(company_would_change(&facts, None, unread).is_err());
    let _ = fs::remove_dir_all(&dir);
}
