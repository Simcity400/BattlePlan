use content_reader_layers::test_support::Stack;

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
