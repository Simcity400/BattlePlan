use content_reader_script::localization_binding::FormattedLocalization;
use content_reader_layers::test_support::Stack;

use crate::faction_templates::read;

#[test]
fn a_mod_adds_replaces_and_removes_idea_categories_and_ideas() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("ideas");
    let (base, addon) = (stack.base(), stack.addon());
    stack.write(
        &base,
        "common/idea_tags/00_idea.txt",
        "idea_categories = { political_advisor = { character_slot = political_advisor } \
         economy = { slot = economy_slot } }",
    );
    stack.write(
        &addon,
        "common/idea_tags/00_idea.txt",
        "idea_categories = { political_advisor = { character_slot = political_advisor } }",
    );
    stack.write(
        &addon,
        "common/idea_tags/mod_tags.txt",
        "idea_categories = { mod_council = { slot = mod_seat cost = @council_cost } }",
    );
    stack.write(
        &base,
        "common/ideas/b_base.txt",
        "ideas = { country = { base_spirit = { modifier = { stability_factor = 0.1 } } } }",
    );
    stack.write(
        &addon,
        "common/ideas/a_mod.txt",
        "@mod_cost = 150 \
         ideas = { mod_seat = { mod_law = { cost = @mod_cost removal_cost = [?scripted] \
         modifier = { stability_factor = [?mod_value]  } } } \
         country = { base_spirit = { modifier = { stability_factor = 0.5 } } } }",
    );
    stack.write(
        &addon,
        "common/ideas/nested/ignored.txt",
        "ideas = { country = { nested_spirit = { } } }",
    );
    stack.write(
        &addon,
        "common/idea_tags/extra/ignored.txt",
        "idea_categories = { nested_category = { slot = nested_slot } }",
    );
    let layers = stack.layers(&[]);
    let (content, _, warnings) = crate::ideas::read(&layers, &[]).unwrap();
    let names: Vec<_> = content
        .tags
        .categories()
        .0
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(names, ["political_advisor", "mod_council"]);
    assert!(content.tags.resolve("economy").unwrap().is_none());
    assert!(content.tags.resolve("nested_category").unwrap().is_none());
    assert_eq!(
        content.tags.resolve("mod_council").unwrap().unwrap().cost,
        None
    );
    let law = content.idea("mod_law").unwrap().unwrap();
    assert_eq!((law.cost, law.removal_cost), (Some(150.0), None));
    assert!(content.idea("nested_spirit").unwrap().is_none());
    assert_eq!(
        content
            .idea("base_spirit")
            .unwrap()
            .unwrap()
            .modifiers
            .values[0]
            .value,
        10_000
    );
    let refused = warnings
        .iter()
        .find(|w| w.1.contains("failed native numeric conversion") && w.1.contains("mod_law"))
        .expect("refused forms are counted");
    for named in [
        "mod_law: removal_cost = [?scripted]",
        "mod_law: stability_factor = [?mod_value]",
    ] {
        assert!(refused.1.contains(named), "{named} in {refused:?}");
    }
    assert!(refused.1.contains("2 content values"), "{refused:?}");
    assert!(
        warnings
            .iter()
            .any(|w| w.1.contains("mod_council: cost = @council_cost")),
        "{warnings:?}"
    );
}

#[test]
fn faction_templates_resolve_mod_files_merge_names_and_localisation() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("faction_templates");
    let (base, addon) = (stack.base(), stack.addon());
    stack.write(
        &base,
        "common/factions/templates/a.txt",
        "pact={name=shared_name} removed_by_file={name=old}\n",
    );
    stack.write(
        &addon,
        "common/factions/templates/a.txt",
        "pact={name=shared_name}\n",
    );
    stack.write(
        &base,
        "common/factions/templates/b.txt",
        "merged={name=kept_name}\n",
    );
    stack.write(
        &addon,
        "common/factions/templates/z.txt",
        "MERGED={icon=GFX_mod}\n",
    );
    stack.write(
        &addon,
        "common/factions/templates/sub/ignored.txt",
        "nested={name=ignored}\n",
    );
    stack.write(
        &addon,
        "common/factions/templates/ignored.TXT",
        "uppercase={name=ignored}\n",
    );
    stack.write(
        &base,
        "localisation/english/names_l_english.yml",
        "\u{feff}l_english:\n shared_name:0 \"Base pact\"\n",
    );
    stack.write(
        &addon,
        "localisation/english/names_l_english.yml",
        "\u{feff}l_english:\n shared_name:0 \"Mod pact\"\n",
    );
    let layers = stack.layers(&[]);
    let templates = read(&layers).unwrap();
    let localisation = content_reader_localisation::localisation::read(&layers, "english").unwrap();
    let FormattedLocalization::Key(key) = &templates.get("PACT").unwrap().unwrap().nodes[0].key
    else {
        panic!("expected the template's localisation key");
    };
    assert_eq!(localisation.localise(key).unwrap(), "Mod pact");
    assert_eq!(
        templates.get("merged").unwrap().unwrap().nodes[0].key,
        FormattedLocalization::Key(b"kept_name".to_vec())
    );
    for absent in ["removed_by_file", "nested", "uppercase"] {
        assert!(templates.get(absent).unwrap().is_none());
    }
    assert!(templates.warnings.is_empty(), "{:?}", templates.warnings);
}
