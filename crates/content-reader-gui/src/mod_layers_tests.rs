use content_reader_layers::test_support::Stack;

fn resource_icon(stack: &Stack) -> (std::io::Result<String>, Vec<String>) {
    let mut warnings = Vec::new();
    let sprite = crate::gui::native::window_button_sprite(
        &crate::gui::native::read_layers(&stack.layers(&[])).unwrap(),
        "resources_info_entry",
        "resources_icon",
        &mut warnings,
    );
    (sprite, warnings)
}

#[test]
fn a_gui_window_is_found_in_whichever_file_declares_it_and_a_later_file_replaces_it() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("gui");
    stack.write(
        &stack.addon(),
        "interface/mod/mod_trade.gui",
        "guiTypes = { containerWindowType = { name = resources_info_entry \
         buttonType = { name = resources_icon spriteType = GFX_mod_resources_strip } } }",
    );
    let (sprite, warnings) = resource_icon(&stack);
    assert_eq!(sprite.unwrap(), "GFX_mod_resources_strip");
    assert!(warnings.is_empty(), "{warnings:?}");
    stack.write(
        &stack.base(),
        "interface/countrytradeview.gui",
        "guiTypes = { containerWindowType = { name = resources_info_entry \
         buttonType = { name = resources_icon spriteType = GFX_resources_strip } } }",
    );
    let (sprite, warnings) = resource_icon(&stack);
    assert_eq!(sprite.unwrap(), "GFX_mod_resources_strip");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("resources_info_entry is declared 2 times"),
        "{warnings:?}"
    );
    assert!(
        warnings[0].contains("interface/mod/mod_trade.gui"),
        "{warnings:?}"
    );
    stack.write(
        &stack.addon(),
        "interface/load_screen.gui",
        "guiTypes = { containerWindowType = { name = resources_info_entry \
         buttonType = { name = resources_icon spriteType = GFX_load_screen } } }",
    );
    assert_eq!(
        crate::gui::native::read_layers(&stack.layers(&[]))
            .unwrap()
            .files[0]
            .0,
        "interface/load_screen.gui"
    );
    assert_eq!(resource_icon(&stack).0.unwrap(), "GFX_mod_resources_strip");
}

#[test]
fn every_declaration_of_a_gui_window_in_one_file_is_weighed_as_the_registry_does() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("gui_one_file");
    let row = |sprite: &str| {
        format!(
            "containerWindowType = {{ name = resources_info_entry \
             buttonType = {{ name = resources_icon spriteType = {sprite} }} }}"
        )
    };
    stack.write(
        &stack.addon(),
        "interface/mod_trade.gui",
        &format!("guiTypes = {{ {} {} }}", row("GFX_A"), row("GFX_B")),
    );
    let (sprite, warnings) = resource_icon(&stack);
    assert_eq!(sprite.unwrap(), "GFX_A");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("resources_info_entry is declared 2 times"),
        "{warnings:?}"
    );
    stack.write(
        &stack.addon(),
        "interface/mod_trade.gui",
        &format!(
            "guiTypes = {{ {} {} {} }}",
            row("GFX_A"),
            row("GFX_B"),
            row("GFX_C")
        ),
    );
    let (sprite, warnings) = resource_icon(&stack);
    assert_eq!(sprite.unwrap(), "GFX_C");
    assert!(
        warnings[0].contains("resources_info_entry is declared 3 times"),
        "{warnings:?}"
    );
    stack.write(
        &stack.addon(),
        "interface/mod_trade.gui",
        &format!(
            "guiTypes = {{ {} {} }} guiTypes = {{ {} }}",
            row("GFX_A"),
            row("GFX_B"),
            row("GFX_D")
        ),
    );
    let (sprite, warnings) = resource_icon(&stack);
    assert_eq!(sprite.unwrap(), "GFX_D");
    assert!(
        warnings[0].contains("resources_info_entry is declared 3 times"),
        "{warnings:?}"
    );
    stack.write(
        &stack.addon(),
        "interface/mod_trade.gui",
        &format!(
            "guiTypes = {{ {} {} iconType = {{ spriteType = GFX_unnamed }} }}",
            row("GFX_A"),
            row("GFX_B")
        ),
    );
    let (sprite, warnings) = resource_icon(&stack);
    assert_eq!(sprite.unwrap(), "GFX_A");
    assert!(
        warnings[0].contains("resources_info_entry is declared 2 times"),
        "{warnings:?}"
    );
    stack.write(
        &stack.addon(),
        "interface/mod_trade.gui",
        &format!(
            "guiTypes = {{ {} {} iconType = {{ spriteType = GFX_unnamed }} }} guiTypes = {{ {} }}",
            row("GFX_A"),
            row("GFX_B"),
            row("GFX_C")
        ),
    );
    assert_eq!(resource_icon(&stack).0.unwrap(), "GFX_C");
    stack.write(
        &stack.addon(),
        "interface/mod_trade.gui",
        &format!(
            "guiTypes = {{ {} {} iconType = {{ spriteType = GFX_unnamed }} }}",
            row("GFX_A"),
            row("GFX_B")
        ),
    );
    stack.write(
        &stack.addon(),
        "interface/zz_trade.gui",
        &format!("guiTypes = {{ {} }}", row("GFX_D")),
    );
    let (sprite, warnings) = resource_icon(&stack);
    assert_eq!(sprite.unwrap(), "GFX_D");
    assert!(
        warnings[0].starts_with("resources_info_entry is declared 3 times"),
        "{warnings:?}"
    );
}

#[test]
fn a_gui_override_is_closed_at_eof_and_a_stray_close_ends_the_file() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("gui_unclosed");
    stack.write(
        &stack.base(),
        "interface/topbar.gui",
        "guiTypes = { containerWindowType = { name = topbar \
         buttonType = { name = player_flag quadTextureSprite = GFX_shield_medium } } }",
    );
    let flag = |stack: &Stack| {
        let mut warnings = Vec::new();
        let sprite = crate::gui::native::window_button_sprite(
            &crate::gui::native::read_layers(&stack.layers(&[])).unwrap(),
            "topbar",
            "player_flag",
            &mut warnings,
        );
        (sprite, warnings)
    };
    stack.write(
        &stack.addon(),
        "interface/zz_mod.gui",
        "guiTypes = { containerWindowType = { name = topbar \
         buttonType = { name = player_flag quadTextureSprite = GFX_mod_shield } }",
    );
    assert_eq!(flag(&stack).0.unwrap(), "GFX_mod_shield");
    let broken = "guiTypes = { containerWindowType = { name = topbar } } } \
                  guiTypes = { containerWindowType = { name = other } }";
    assert!(content_reader_parser::parser::parse(broken.as_bytes()).is_err());
    stack.write(&stack.addon(), "interface/zz_mod.gui", broken);
    let (sprite, warnings) = flag(&stack);
    let error = sprite.unwrap_err().to_string();
    assert!(error.contains("topbar has no player_flag"), "{error}");
    assert!(
        warnings[0].contains("topbar is declared 2 times"),
        "{warnings:?}"
    );
    stack.write(
        &stack.addon(),
        "interface/zzz_mod.gui",
        "guiTypes = { containerWindowType = { name = topbar \
         buttonType = { name = player_flag quadTextureSprite = GFX_later } } }",
    );
    assert_eq!(flag(&stack).0.unwrap(), "GFX_later");
    stack.write(
        &stack.addon(),
        "interface/zzz_mod.gui",
        "guiTypes = { containerWindowType = { name = topbar_extra } } }",
    );
    stack.write(
        &stack.addon(),
        "interface/zz_mod.gui",
        "guiTypes = { containerWindowType = { name = topbar \
         buttonType = { name = player_flag quadTextureSprite = GFX_mod_shield } } }",
    );
    let (sprite, warnings) = flag(&stack);
    assert_eq!(sprite.unwrap(), "GFX_mod_shield");
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("topbar is declared 2 times")),
        "{warnings:?}"
    );
}

#[test]
fn a_gui_button_is_the_first_direct_button_of_its_name_in_its_own_window() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("gui_scope");
    stack.write(
        &stack.base(),
        "interface/topbar.gui",
        "guiTypes = { containerWindowType = { name = topbar \
         buttonType = { name = player_flag quadTextureSprite = GFX_shield_medium } } }",
    );
    stack.write(
        &stack.addon(),
        "interface/mod_diplomacy.gui",
        "guiTypes = { containerWindowType = { name = topbar_extra \
         buttonType = { name = player_flag quadTextureSprite = GFX_mod_flag } } \
         iconType = { name = player_flag spriteType = GFX_mod_icon } }",
    );
    let flag = |stack: &Stack| {
        crate::gui::native::window_button_sprite(
            &crate::gui::native::read_layers(&stack.layers(&[])).unwrap(),
            "topbar",
            "player_flag",
            &mut Vec::new(),
        )
    };
    assert_eq!(flag(&stack).unwrap(), "GFX_shield_medium");
    for (window, expected) in [
        (
            "containerWindowType = { name = TopBar \
             buttonType = { name = Player_Flag quadTextureSprite = GFX_cased } }",
            Ok("GFX_cased"),
        ),
        (
            "containerWindowType = { name = topbar containerWindowType = { name = inner \
             buttonType = { name = player_flag quadTextureSprite = GFX_nested } } }",
            Err("has no player_flag"),
        ),
        (
            "containerWindowType = { name = topbar \
             iconType = { name = player_flag spriteType = GFX_icon } \
             buttonType = { name = player_flag quadTextureSprite = GFX_later } }",
            Err("has no player_flag button"),
        ),
        (
            "containerWindowType = { name = topbar \
             buttonType = { name = player_flag quadTextureSprite = GFX_first } \
             buttonType = { name = player_flag quadTextureSprite = GFX_second } }",
            Ok("GFX_first"),
        ),
        (
            "windowType = { name = topbar \
             buttonType = { name = player_flag quadTextureSprite = GFX_window } }",
            Err("is windowType, not the containerWindowType"),
        ),
    ] {
        stack.write(
            &stack.addon(),
            "interface/zz_topbar.gui",
            &format!("guiTypes = {{ {window} }}"),
        );
        match (flag(&stack), expected) {
            (Ok(sprite), Ok(expected)) => assert_eq!(sprite, expected, "{window}"),
            (Err(error), Err(expected)) => {
                assert!(error.to_string().contains(expected), "{window}: {error}")
            }
            (result, _) => panic!("{window}: {result:?}"),
        }
    }
}

#[test]
fn a_gui_unread_suffix_refuses_only_until_a_later_declaration_settles_it() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("gui_poison");
    let row = "guiTypes = { containerWindowType = { name = resources_info_entry \
               buttonType = { name = resources_icon spriteType = GFX_kept } } }";
    stack.write(&stack.base(), "interface/00_row.gui", row);
    stack.write(
        &stack.addon(),
        "interface/zz_poison.gui",
        "guiTypes = { containerWindowType = { name = other \
         gridBoxType = { name = grid max_slots = { 1 2 3 4 q = 5 } } } }",
    );
    let (sprite, _) = resource_icon(&stack);
    let error = sprite.unwrap_err().to_string();
    assert!(
        error.contains("zz_poison.gui") && error.contains("unread suffix"),
        "{error}"
    );
    stack.write(&stack.addon(), "interface/zzz_row.gui", row);
    let (sprite, warnings) = resource_icon(&stack);
    assert_eq!(sprite.unwrap(), "GFX_kept");
    assert!(
        warnings.iter().all(|warning| !warning.contains("poison")),
        "{warnings:?}"
    );
}

#[test]
fn unrelated_gui_refusals_do_not_reach_a_window_lookup() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("gui_unrelated");
    stack.write(
        &stack.base(),
        "interface/row.gui",
        "guiTypes = { containerWindowType = { name = resources_info_entry \
         buttonType = { name = resources_icon spriteType = GFX_kept } } }",
    );
    stack.write(
        &stack.addon(),
        "interface/zz_other.gui",
        "guiTypes = { containerWindowType = { name = other \
         extendedScrollbarType = { name = scroll background = { parent = missing } } } }",
    );
    let guis = crate::gui::native::read_layers(&stack.layers(&[])).unwrap();
    let unrelated = guis.template("other").unwrap().subtree_refusals();
    assert!(!unrelated.is_empty());
    assert!(
        unrelated
            .iter()
            .all(|refusal| refusal.cause != crate::gui::native::Cause::Unaligned)
    );
    let (sprite, warnings) = resource_icon(&stack);
    assert_eq!(sprite.unwrap(), "GFX_kept");
    assert!(warnings.is_empty(), "{warnings:?}");
}
