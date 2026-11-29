use super::*;

#[test]
fn constant_and_scoped_values_keep_line_order() {
    content_reader_script::test_game::enter();
    let definitions = parse(
        br#"@base=0.2 SYN={icon=other enable={always=yes} remove_trigger={always=no}
            political_power_gain=@base stability_factor=var:power
            stability_factor=ROOT.power custom_modifier_tooltip=SYN_NOTE
            hidden_modifier={war_support_factor=0.5}
            added_modifier={political_power_gain=1}}
            SYN={political_power_gain=-0.12500} syn={political_power_gain=2}"#,
        &KeyNames::default(),
    )
    .unwrap();
    let first = &definitions[0];
    assert_eq!(first.name, "SYN");
    assert_eq!(first.icon, b"other");
    assert!(definitions[1].icon.is_empty());
    assert_eq!(first.modifiers.values[0].value, 20_000);
    assert_eq!(
        first.scoped_modifiers,
        [
            ("stability_factor".into(), b"var:power".to_vec()),
            ("stability_factor".into(), b"ROOT.power".to_vec()),
        ]
    );
    assert_eq!(first.modifiers.tooltips(), ["SYN_NOTE"]);
    assert!(first.modifiers.hidden.contains("war_support_factor"));
    assert_eq!(first.modifiers.children[0].values[0].value, 100_000);
    let mut database = Database::default();
    for definition in definitions {
        database
            .definitions
            .insert(definition.name.clone(), definition);
    }
    assert_eq!(
        database.find("SYN").unwrap().unwrap().modifiers.values[0].value,
        -12_500
    );
    assert_eq!(
        database.find("syn").unwrap().unwrap().modifiers.values[0].value,
        200_000
    );
    assert!(database.find("missing").unwrap().is_none());
}

#[test]
fn unknown_scoped_keys_skip_their_blocks_and_do_not_define_variables() {
    content_reader_script::test_game::enter();
    let definitions = parse(
        b"SYN={unregistered={@hidden=9} political_power_gain=@hidden}",
        &KeyNames::default(),
    )
    .unwrap();
    assert_eq!(
        definitions[0].scoped_modifiers,
        [("political_power_gain".into(), b"@hidden".to_vec())]
    );
    let mut names = KeyNames::default();
    names.effects.modifiers_gap = Some("synthetic registry suffix".into());
    let error = parse(b"SYN={unknown={@maybe=9}}", &names)
        .unwrap_err()
        .to_string();
    assert!(error.contains("unknown") && error.contains("registry"));
}

#[test]
fn registered_mod_data_keeps_its_scoped_operand() {
    content_reader_script::test_game::enter();
    let stack = content_reader_layers::test_support::Stack::new("dynamic_modifier_data");
    stack.write(&stack.addon(), "common/modifier_definitions/synthetic.txt", "data={}");
    stack.write(
        &stack.addon(),
        "common/dynamic_modifiers/synthetic.txt",
        "sample={data=1 data=var:rate}",
    );
    let database = read(&stack.layers(&[])).unwrap();
    let modifier = database.find("sample").unwrap().unwrap();
    assert!(modifier.modifiers.values.is_empty());
    assert_eq!(modifier.scoped_modifiers, [("data".into(), b"var:rate".to_vec())]);
}

#[test]
fn unverified_scalar_modifiers_refuse_only_their_own_description() {
    content_reader_script::test_game::enter();
    let mut names_with_gap = KeyNames::default();
    names_with_gap.effects.modifiers_gap = Some("synthetic registry suffix".into());
    for names in [KeyNames::default(), names_with_gap] {
        let definitions = parse(
            b"affected={icon=example political_power_gain=1 generated_rate=var:rate other_generated_rate=1 rate_\xe9=1} \
                unaffected={data=0 1=2 stability_factor=0.1 \"Stability_Factor\"=0.3}",
            &names,
        )
        .unwrap();
        let database = Database {
            definitions: definitions.into_iter().map(|entry| (entry.name.clone(), entry)).collect(),
            ..Default::default()
        };
        let affected = database.find("affected").unwrap().unwrap();
        assert_eq!(
            affected.check_description(|_| Ok(false)).unwrap_err(),
            "dynamic modifier affected: modifier registry does not verify generated_rate, other_generated_rate, rate_\\xe9",
        );
        assert_eq!(affected.icon, b"example");
        let unaffected = database.find("unaffected").unwrap().unwrap();
        assert_eq!(unaffected.check_description(|_| Ok(false)), Ok(()));
        assert_eq!(unaffected.modifiers.values[0].value, 30_000);
    }
}

#[test]
fn registry_gaps_keep_native_numeric_nested_values() {
    content_reader_script::test_game::enter();
    let mut names = KeyNames::default();
    names.effects.modifiers_gap = Some("synthetic registry suffix".into());
    for block in ["hidden_modifier", "added_modifier"] {
        for (operand, expected) in [
            ("0x10", 1_600_000),
            ("-0X10", -1_600_000),
            ("017", 1_500_000),
            ("2e3", 200_000),
            (r#"" 0x10 ""#, 1_600_000),
            (r#""""#, 0),
            (".0", 0),
            (r#"" .0 ""#, 0),
        ] {
            let source = format!(
                "D={{stability_factor=1 {block}={{candidate_rate=var:rate candidate_rate={operand}}}}}"
            );
            let definitions = parse(source.as_bytes(), &names).unwrap();
            let definition = &definitions[0];
            assert_eq!(
                definition.check_description(|key| Ok(key == b"candidate_rate")),
                Ok(()),
                "{source}",
            );
            let values = definition.modifiers.children.first().unwrap_or(&definition.modifiers);
            let value = values.values.iter().find(|value| value.name == "candidate_rate").unwrap();
            assert_eq!(value.value, expected, "{source}");
            let missing = definition.check_description(|_| Ok(false)).unwrap_err();
            assert!(missing.contains("candidate_rate"), "{missing}");
        }
    }
}

#[test]
fn nested_skips_keep_the_last_native_operand() {
    content_reader_script::test_game::enter();
    for block in ["hidden_modifier", "added_modifier"] {
        for (operands, unverified) in [
            ("unused={x=1}", None),
            ("unused={1 2}", None),
            ("unused={}", None),
            ("unused=var:rate UNUSED={}", None),
            ("unused={} UNUSED=var:rate", Some("UNUSED")),
            (r#"unused="{""#, Some("unused")),
        ] {
            let source = format!("D={{stability_factor=1 {block}={{{operands}}}}}");
            let definitions = parse(source.as_bytes(), &KeyNames::default()).unwrap();
            let description = definitions[0].check_description(|_| Ok(false));
            if let Some(key) = unverified {
                assert_eq!(
                    description,
                    Err(format!("dynamic modifier D: modifier registry does not verify {key}")),
                    "{source}",
                );
            } else {
                assert_eq!(description, Ok(()), "{source}");
            }
        }
    }
}
