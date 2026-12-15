use content_reader_layers::test_support::Stack;

#[test]
fn raids_with_missing_dispatch_keep_their_names_and_refuse_their_targets() {
    content_reader_script::test_game::without_script_registry();
    let stack = Stack::new("raid_dispatch");
    stack.write(
        &stack.addon(),
        "common/raids/mod.txt",
        "types = { strike = { allowed = { check = { nested = yes } } } escort = { } }",
    );
    let catalog = crate::raids::read(&stack.layers(&[])).unwrap();
    assert!(catalog.types.is_empty());
    let names: Vec<_> = catalog.uncertain.iter().map(|raid| raid.name.as_str()).collect();
    assert_eq!(names, ["strike", "escort"]);
    assert!(catalog.unsupported.iter().all(|(_, reason)| reason.contains("missing dispatch")));
}

#[test]
fn name_reader_kinds_follow_logged_fields() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("name_kinds");
    stack.write(
        &stack.addon(),
        "common/units/names_divisions/mod.txt",
        "Mod = { type = unknown_type prefix = { lost } }",
    );
    let layers = stack.layers(&[]);
    let (_, notes) = crate::division_names::read(&layers).unwrap();
    assert!(
        notes
            .iter()
            .any(|(kind, _)| *kind == crate::DiagnosticKind::Logged)
    );
    assert!(
        notes
            .iter()
            .any(|(kind, _)| *kind == crate::DiagnosticKind::Misread)
    );
    let groups = crate::raids::names::Groups::read(&layers).unwrap();
    assert!(
        groups
            .warnings
            .iter()
            .any(|(kind, _)| *kind == crate::DiagnosticKind::Logged)
    );
}
