use content_reader_layers::test_support::Stack;

#[test]
fn malformed_redeclarations_follow_each_native_database_s_duplicate_rule() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("withdrawn");
    let (base, addon) = (stack.base(), stack.addon());
    stack.write(
        &base,
        "common/idea_tags/00_idea.txt",
        "idea_categories = { economy = { slot = economy } kept = { slot = kept } }",
    );
    stack.write(
        &addon,
        "common/idea_tags/zz_mod.txt",
        "idea_categories = { economy = yes }",
    );
    stack.write(
        &base,
        "common/ideologies/00_ideologies.txt",
        "ideologies = { democratic = { color = { 0 0 255 } } kept = { color = { 1 2 3 } } }",
    );
    stack.write(
        &addon,
        "common/ideologies/zz_mod.txt",
        "ideologies = { democratic = yes }",
    );
    stack.write(
        &base,
        "common/country_leader/00_traits.txt",
        "leader_traits = { tough = { army_morale_factor = 0.1 } }",
    );
    stack.write(
        &addon,
        "common/country_leader/zz_mod.txt",
        "leader_traits = { tough = 1 }",
    );
    stack.write(
        &base,
        "common/modifier_definitions/00_defs.txt",
        "mod_speed = { value_type = percentage precision = 1 }",
    );
    stack.write(
        &addon,
        "common/modifier_definitions/zz_mod.txt",
        "@x = 1 mod_speed = fast",
    );
    stack.write(
        &base,
        "common/characters/00_chars.txt",
        "characters = { MOD_hero = { name = MOD_hero portraits = { civilian = { small = GFX_hero } } \
         advisor = { slot = political_advisor idea_token = MOD_hero_idea } } }",
    );
    stack.write(
        &addon,
        "common/characters/zz_mod.txt",
        "characters = { MOD_hero = yes }",
    );
    stack.write(
        &base,
        "common/resources/00_resources.txt",
        "resources = { oil = { icon_frame = 1 } }",
    );
    stack.write(
        &addon,
        "common/resources/zz_mod.txt",
        "resources = { oil = broken oil = { icon_frame = 5 } }",
    );
    let layers = stack.layers(&[]);

    let (ideas, _, warnings) = content_reader_politics::ideas::read(&layers, &[]).unwrap();
    assert_eq!(
        ideas.tags.resolve("economy").unwrap().unwrap().slots,
        ["economy"]
    );
    assert!(ideas.tags.resolve("kept").unwrap().is_some());
    assert!(!warnings.is_empty(), "{warnings:?}");

    let (ideologies, warnings) = content_reader_key_names::ideologies::read(&layers).unwrap();
    assert_eq!(
        ideologies.get("democratic").unwrap().unwrap().color,
        Ok([0.0, 0.0, 1.0, 1.0])
    );
    assert!(ideologies.get("kept").unwrap().is_some());
    assert!(!warnings.is_empty(), "{warnings:?}");

    let (traits, warnings) = crate::leader_traits::read(&layers).unwrap();
    assert_eq!(
        traits.get("tough").unwrap().unwrap().modifiers.values[0].value,
        10_000
    );
    assert!(!warnings.is_empty(), "{warnings:?}");

    let (definitions, warnings) = content_reader_key_names::modifier_definitions::read(&layers).unwrap();
    assert_eq!(definitions.get("mod_speed").unwrap().precision, 1);
    assert!(!warnings.is_empty(), "{warnings:?}");

    let (characters, warnings) = content_reader_key_names::characters::read(&layers, Default::default()).unwrap();
    assert!(matches!(
        characters.portraits("MOD_hero").unwrap().unwrap()
            [&("civilian".to_owned(), "small".to_owned())],
        content_reader_key_names::characters::Authored::Ambiguous(_)
    ));
    assert!(!warnings.is_empty(), "{warnings:?}");

    let (resources, warnings) = content_reader_key_names::resources::read(&layers).unwrap();
    assert_eq!(
        resources
            .declarations
            .iter()
            .map(|r| (r.token.as_str(), r.icon_frame))
            .collect::<Vec<_>>(),
        [("oil", Some(1)), ("oil", None)]
    );
    assert!(!warnings.is_empty(), "{warnings:?}");
    stack.write(
        &addon,
        "common/resources/zzz_later.txt",
        "resources = { oil = { icon_frame = 5 } }",
    );
    let (resources, _) = content_reader_key_names::resources::read(&stack.layers(&[])).unwrap();
    assert_eq!(
        resources
            .declarations
            .iter()
            .map(|r| (r.token.as_str(), r.icon_frame))
            .collect::<Vec<_>>(),
        [("oil", Some(1)), ("oil", None), ("oil", Some(5))]
    );
}
