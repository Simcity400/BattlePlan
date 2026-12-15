use crate::input::Mods;
use crate::keys::{self, Action, Bound, Chord, GameDefaults, Key, Keymap, Overrides, ACTIONS};

fn chord(text: &str) -> Chord {
    text.parse().unwrap()
}

fn overrides(pairs: &[(Action, &[&str])]) -> Overrides {
    pairs.iter().map(|(action, chords)| (action.id().to_owned(), chords.iter().map(|text| chord(text)).collect())).collect()
}

#[test]
fn the_default_keymap_holds_the_keys_battleplan_handled_before_it() {
    let keymap = Keymap::default();
    let shown = |action: Action| keys::chord_text(keymap.chords(action));
    let today = [
        (Action::Sidebar, "Ctrl+B"),
        (Action::Diagnostics, "Ctrl+F3"),
        (Action::Search, "/"),
        (Action::FullScreen, "F11"),
        (Action::Expand, "Ctrl+Enter"),
        (Action::InterfaceLarger, "Ctrl++, Ctrl+Num +"),
        (Action::InterfaceSmaller, "Ctrl+-, Ctrl+Num -"),
        (Action::InterfaceReset, "Ctrl+0"),
        (Action::Play, "Space"),
        (Action::SpeedUp, "+, Num +"),
        (Action::SpeedDown, "-, Num -"),
        (Action::Speed(1), "1"),
        (Action::Speed(5), "5"),
        (Action::ZoomIn, "PgUp"),
        (Action::ZoomOut, "PgDn"),
        (Action::CameraNext, "F12"),
        (Action::WalkForward, "W"),
        (Action::WalkJump, "Space"),
        (Action::WalkGrow, "Q"),
        (Action::WalkShrink, "E"),
        (Action::WalkResetSize, "0"),
        (Action::WalkPerson, "V"),
        (Action::FlyTurnLeft, "A, Left"),
        (Action::FlyClimb, "W, Up"),
        (Action::FlyDive, "S, Down"),
        (Action::FlyThrottleUp, "E"),
        (Action::FlyThrottleDown, "Q"),
        (Action::FlyFreeLook, "C"),
    ];
    for (action, text) in today {
        assert_eq!(shown(action), text, "{}", action.label());
    }
    assert_eq!(ACTIONS.len(), 60);
    assert!(ACTIONS.iter().all(|action| Action::from_id(action.id()) == Some(*action)), "every id names its action");
    assert_eq!(keymap.bound(Action::PanUp), &Bound::NotRead(keys::NO_GAME_KEYS.into()), "the game's own keys are never guessed");
    assert!(keymap.conflicts().is_empty(), "{:?}", keymap.conflicts());
}

#[test]
fn an_override_replaces_only_its_action_an_empty_one_clears_and_one_equal_to_the_default_is_dropped() {
    let game = GameDefaults::new();
    let set = keys::set(&Overrides::new(), &game, Action::Search, vec![chord("Ctrl+K")]);
    let keymap = Keymap::resolve(&set, &game);
    assert_eq!(keymap.chords(Action::Search), [chord("Ctrl+K")]);
    assert!(keymap.changed(Action::Search) && !keymap.changed(Action::Sidebar));
    assert_eq!(keymap.chords(Action::Sidebar), [chord("Ctrl+B")]);
    let cleared = keys::set(&set, &game, Action::Sidebar, Vec::new());
    assert_eq!(Keymap::resolve(&cleared, &game).chords(Action::Sidebar), []);
    assert_eq!(cleared.get("app.sidebar"), Some(&Vec::new()), "a cleared action is stored as no keys");
    let back = keys::set(&cleared, &game, Action::Search, vec![chord("/")]);
    assert!(!back.contains_key("app.search"), "the default is never stored");
    assert_eq!(keys::reset(&back, Action::Sidebar), Overrides::new());
}

#[test]
fn chords_read_and_write_their_text_and_keep_shift_only_where_it_names_a_key() {
    for text in ["Ctrl+B", "Ctrl+Shift+F1", "Alt+Up", "Num +", "Num -", "Space", "PgDn", "Ctrl++", "/"] {
        assert_eq!(chord(text).to_string(), text);
    }
    assert_eq!(Chord::of(Key::Char('+'), Mods { shift: true, ..Mods::default() }), Some(chord("+")), "a symbol typed with Shift is the symbol");
    assert_eq!(Chord::of(Key::Char('q'), Mods { shift: true, ..Mods::default() }), Some(chord("Shift+Q")));
    assert_eq!(Chord::of(Key::Char('b'), Mods { logo: true, ..Mods::default() }), None, "the Windows key is never part of a chord");
    assert_eq!(chord("Ctrl+F").parts(), ["Ctrl", "F"]);
    assert_eq!(chord("Num -").parts(), ["Num −"]);
    assert!("Ctrl+Hyper".parse::<Chord>().is_err());
}

#[test]
fn reserved_chords_are_refused_by_name() {
    let plain = Mods::default();
    let ctrl = Mods { ctrl: true, ..plain };
    let alt = Mods { alt: true, ..plain };
    let shift = Mods { shift: true, ..plain };
    assert_eq!(keys::refused(Key::Escape, plain), Some(keys::ESC_KEPT));
    assert_eq!(keys::refused(Key::Tab, plain), Some(keys::TAB_KEPT));
    assert_eq!(keys::refused(Key::Tab, shift), Some(keys::TAB_KEPT));
    assert_eq!(keys::refused(Key::Enter, plain), Some(keys::ENTER_KEPT));
    assert_eq!(keys::refused(Key::Char('b'), Mods { logo: true, ..plain }), Some(keys::WINDOWS_KEY));
    assert_eq!(keys::refused(Key::Tab, alt), Some(keys::WINDOWS_KEEPS));
    assert_eq!(keys::refused(Key::F(4), alt), Some(keys::WINDOWS_KEEPS));
    assert_eq!(keys::refused(Key::Delete, Mods { ctrl: true, alt: true, ..plain }), Some(keys::WINDOWS_KEEPS));
    assert_eq!(keys::refused(Key::Escape, ctrl), Some(keys::WINDOWS_KEEPS));
    assert_eq!(keys::refused(Key::F(10), shift), Some(keys::MENUS_KEEP));
    assert_eq!(keys::refused(Key::Menu, plain), Some(keys::MENUS_KEEP));
    assert_eq!(keys::refused(Key::Enter, ctrl), None, "Ctrl+Enter is Expand Widget's");
    let stored = overrides(&[(Action::Search, &["Esc"])]);
    assert_eq!(keys::overrides_check(&stored).unwrap_err().0, "Key Bindings: Search: Esc Is Kept For Going Back.");
}

#[test]
fn a_stored_conflict_too_many_keys_or_an_unknown_action_is_refused_and_precedence_is_not_a_conflict() {
    let conflict = overrides(&[(Action::Search, &["Ctrl+B"])]);
    assert_eq!(keys::overrides_check(&conflict).unwrap_err().0, "Key Bindings: Ctrl+B is on both Toggle Sidebar and Search.");
    let three = overrides(&[(Action::Search, &["Ctrl+K", "Ctrl+J", "Ctrl+L"])]);
    assert_eq!(keys::overrides_check(&three).unwrap_err().0, "Key Bindings: Search holds at most two keys.");
    let mut unknown = Overrides::new();
    unknown.insert("app.teleport".into(), Vec::new());
    assert_eq!(keys::overrides_check(&unknown).unwrap_err().0, "Key Bindings: “app.teleport” isn’t an action this BattlePlan knows.");
    assert_eq!(keys::overrides_check(&Overrides::new()), Ok(()), "Space on Play Or Pause and on Walk › Jump, + on Speed Up and on Grow, never meet");
    let walk_on_map_key = overrides(&[(Action::WalkForward, &["Up"])]);
    let mut game = GameDefaults::new();
    game.insert(Action::PanUp, Bound::Keys(vec![chord("Up")]));
    assert!(Keymap::resolve(&walk_on_map_key, &game).conflicts().is_empty(), "the map and the walking camera are never on together");
}

#[test]
fn moving_a_key_takes_it_from_its_holder_and_reset_brings_the_game_default_back() {
    let mut game = GameDefaults::new();
    game.insert(Action::Find, Bound::Keys(vec![chord("Ctrl+F")]));
    let keymap = Keymap::resolve(&Overrides::new(), &game);
    assert_eq!(keymap.holder(Action::Search, chord("Ctrl+F")), Some(Action::Find), "App meets the map");
    let moved = keys::moved(&Overrides::new(), &game, &keymap, Action::Search, vec![chord("Ctrl+F")], Action::Find, chord("Ctrl+F"));
    let after = Keymap::resolve(&moved, &game);
    assert_eq!((after.chords(Action::Search), after.chords(Action::Find)), (&[chord("Ctrl+F")][..], &[][..]));
    assert!(after.changed(Action::Find) && after.conflicts().is_empty());
    assert_eq!(after.defaulted(Action::Find), &Bound::Keys(vec![chord("Ctrl+F")]));
    assert_eq!(after.holder(Action::Find, chord("Ctrl+F")), Some(Action::Search), "resetting Find asks to move the key back");
}

#[test]
fn the_game_writes_keys_its_own_way_and_a_chord_it_holds_that_battleplan_cannot_is_not_read() {
    assert_eq!(keys::from_game("ctrl+F1"), Some(chord("Ctrl+F1")));
    assert_eq!(keys::from_game("UP"), Some(chord("Up")));
    assert_eq!(keys::from_game("COMMA"), Some(chord(",")));
    assert_eq!(keys::from_game("KP_PLUS"), Some(chord("Num +")));
    assert_eq!(keys::from_game("ctrl+g+a"), None);
    assert_eq!(keys::game_chords("findview.gui", &["ctrl+g+f"]), Bound::NotRead("Couldn’t Read “ctrl+g+f” From findview.gui".into()));
    assert_eq!(keys::game_chords("00_keybinds.txt", &["w", "UP"]), Bound::Keys(vec![chord("W"), chord("Up")]));
    for text in ["F2", "q", "shift+q", "ctrl+F1", "COMMA", "PERIOD", "UP"] {
        assert_eq!(keys::game_text(keys::from_game(text).unwrap()), text, "the tooltip writes the chord back in the game's key names");
    }
}

#[test]
fn search_finds_names_by_substring_and_keys_by_whole_names() {
    let mut game = GameDefaults::new();
    game.insert(Action::Slot(1), Bound::Keys(vec![chord("F1")]));
    game.insert(Action::Slot(10), Bound::Keys(vec![chord("F10")]));
    game.insert(Action::AllModes, Bound::Keys(vec![chord("Ctrl+F1")]));
    let keymap = Keymap::resolve(&Overrides::new(), &game);
    let found = |query: &str| ACTIONS.into_iter().filter(|action| keys::matches(*action, query, &keymap)).collect::<Vec<_>>();
    assert_eq!(found("f1"), [Action::AllModes, Action::Slot(1)], "F1 and Ctrl+F1, not F10");
    assert_eq!(found("ctrl+b"), [Action::Sidebar]);
    assert_eq!(found("num"), [Action::InterfaceLarger, Action::InterfaceSmaller, Action::SpeedUp, Action::SpeedDown], "Ctrl+Num + holds the key Num + as a whole name");
    assert_eq!(found("TOGGLE"), [Action::Sidebar]);
    assert!(found("zzz").is_empty());
}
