use content_reader_layers::test_support::Stack;

#[test]
fn a_mod_ideology_brings_its_colour_and_a_replaced_folder_drops_the_base_ones() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("ideologies");
    let (base, addon) = (stack.base(), stack.addon());
    stack.write(
        &base,
        "common/ideologies/00_ideologies.txt",
        "ideologies = { democratic = { types = { conservatism = { } } color = { 0 0 255 } } }",
    );
    stack.write(
        &addon,
        "common/ideologies/mod_ideologies.txt",
        "ideologies = { technocracy = { types = { futurism = { } } color = { 12 200 180 } } \
         mystic = { color = 16711680 } }",
    );
    let (added, warnings) = crate::ideologies::read(&stack.layers(&[])).unwrap();
    assert_eq!(
        added
            .groups()
            .0
            .iter()
            .map(|g| (g.token.as_str(), g.color.clone().ok()))
            .collect::<Vec<_>>(),
        [
            ("democratic", Some([0.0, 0.0, 1.0, 1.0])),
            (
                "technocracy",
                Some([12.0 / 255.0, 200.0 / 255.0, 180.0 / 255.0, 1.0])
            ),
            (
                "mystic",
                Some([113.0 / 255.0, 22.0 / 255.0, 128.0 / 255.0, 22.0 / 255.0])
            )
        ]
    );
    assert_eq!(
        added.group_of("futurism").unwrap().unwrap().token,
        "technocracy"
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    let (replaced, _) = crate::ideologies::read(&stack.layers(&["common/ideologies"])).unwrap();
    assert!(replaced.get("democratic").unwrap().is_none());
    assert!(replaced.get("technocracy").unwrap().is_some());
}

#[test]
fn every_portrait_role_the_engine_accepts_is_read_and_others_are_refused_by_name() {
    let stack = Stack::new("characters");
    stack.write(
        &stack.addon(),
        "common/characters/mod_characters.txt",
        "characters = { \
           MOD_pilot = { portraits = { air = { small = GFX_pilot_small } } } \
           MOD_spy = { portraits = { operative = { small = GFX_spy_small } } } \
           MOD_scholar = { portraits = { scientist = { small = GFX_scholar_small } } } \
           MOD_wrong = { portraits = { airforce = { small = GFX_wrong } } } \
           MOD_adviser = { advisor = { slot = political_advisor } } }",
    );
    let (characters, warnings) =
        crate::characters::read(&stack.layers(&[]), Default::default()).unwrap();
    let small = |token: &str, role: &str| {
        characters
            .portraits(token)
            .unwrap()
            .unwrap()
            .get(&(role.to_owned(), "small".to_owned()))
            .cloned()
    };
    assert_eq!(
        small("MOD_pilot", "air"),
        Some(crate::characters::Authored::Asset("GFX_pilot_small".into()))
    );
    assert_eq!(
        small("MOD_spy", "operative"),
        Some(crate::characters::Authored::Asset("GFX_spy_small".into()))
    );
    assert_eq!(
        small("MOD_scholar", "scientist"),
        Some(crate::characters::Authored::Asset(
            "GFX_scholar_small".into()
        ))
    );
    let refused = warnings
        .iter()
        .map(|(_, message)| message.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    assert!(
        refused.contains("MOD_wrong: portrait role `airforce` is not one the game reads"),
        "{refused}"
    );
    assert!(
        refused.contains("MOD_adviser: advisor idea_token or slot missing"),
        "{refused}"
    );
}

#[test]
fn a_mod_resource_takes_its_frame_through_a_file_variable() {
    let stack = Stack::new("resources");
    stack.write(
        &stack.base(),
        "common/resources/00_resources.txt",
        "resources = { oil = { icon_frame = 1 } }",
    );
    stack.write(
        &stack.addon(),
        "common/resources/mod_resources.txt",
        "@ore_frame = 7 resources = { mod_ore = { icon_frame = @ore_frame } mod_gas = { icon_frame = @missing } }",
    );
    let (resources, warnings) = crate::resources::read(&stack.layers(&[])).unwrap();
    assert_eq!(
        resources
            .declarations
            .iter()
            .map(|r| (r.token.as_str(), r.icon_frame))
            .collect::<Vec<_>>(),
        [("oil", Some(1)), ("mod_ore", Some(7)), ("mod_gas", None)]
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.1.contains("mod_gas: icon_frame = @missing")),
        "{warnings:?}"
    );
}

#[test]
fn resource_and_modifier_integer_notes_do_not_count_misread_blocks_as_scans() {
    let stack = Stack::new("integer_notes");
    for (path, key) in [
        ("common/resources/mod.txt", "icon_frame"),
        ("common/modifier_definitions/mod.txt", "precision"),
    ] {
        let body = format!("mod_value = {{ {key} = {{ }} }}");
        let text = if key == "icon_frame" {
            format!("resources = {{ {body} }}")
        } else {
            body
        };
        stack.write(&stack.addon(), path, &text);
    }
    let layers = stack.layers(&[]);
    let (_, resource_notes) = crate::resources::read(&layers).unwrap();
    let (_, definition_notes) = crate::modifier_definitions::read(&layers).unwrap();
    for notes in [resource_notes, definition_notes] {
        assert!(!notes.is_empty());
        assert!(
            notes
                .iter()
                .all(|note| !note.1.contains("numeric conversion")),
            "{notes:?}"
        );
    }
    std::fs::write(
        stack.addon().join("common/resources/mod.txt"),
        b"resources = { mod_value = { icon_frame = \"\xfe\" } }",
    )
    .unwrap();
    std::fs::write(
        stack.addon().join("common/modifier_definitions/mod.txt"),
        b"mod_value = { precision = \"\xfe\" }",
    )
    .unwrap();
    let layers = stack.layers(&[]);
    let (_, resource_notes) = crate::resources::read(&layers).unwrap();
    let (_, definition_notes) = crate::modifier_definitions::read(&layers).unwrap();
    for (notes, key) in [
        (resource_notes, "icon_frame"),
        (definition_notes, "precision"),
    ] {
        assert!(
            notes
                .iter()
                .any(|note| note.1.contains(&format!("{key} = \u{fffd}"))),
            "{notes:?}"
        );
    }
}

#[test]
fn a_mod_may_blank_a_base_building_file() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("buildings");
    stack.write(
        &stack.base(),
        "common/buildings/00_buildings.txt",
        "buildings = { infrastructure = { max_level = 5 } }",
    );
    stack.write(
        &stack.base(),
        "common/buildings/01_extra.txt",
        "buildings = { mod_removed = { max_level = 1 } }",
    );
    stack.write(&stack.addon(), "common/buildings/01_extra.txt", "");
    let buildings = crate::buildings::read(&stack.layers(&[])).unwrap();
    assert!(buildings.types.contains_key("infrastructure"));
    assert!(!buildings.types.contains_key("mod_removed"));
    assert!(
        crate::buildings::parse(b"", &content_reader_script::key_names::KeyNames::default())
            .unwrap()
            .types
            .is_empty()
    );
}
