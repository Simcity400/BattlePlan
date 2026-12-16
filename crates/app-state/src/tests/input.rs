use crate::check::Explore;
use crate::input::{Button, Delivery, Field, Input, InputEffect, InputEvent, Key, Mods, PointerId, Shortcut, Surface};
use crate::layout::PlacementId;
use crate::machine::{Ignored, Machine, Outcome};

const MOUSE: PointerId = PointerId(1);
const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false, logo: false };

fn surface(n: u32) -> Surface {
    [Surface::Chrome, Surface::Dashboard, Surface::Map(0), Surface::Widget(PlacementId(4)), Surface::Text(Field::Search), Surface::Text(Field::Other(2)), Surface::Detail(crate::details::DetailId(1))][n as usize % 7]
}

fn delivered(outcome: Outcome<InputEffect>) -> Surface {
    match outcome.effects()[..] {
        [InputEffect::Deliver { to, .. }] => to,
        ref other => panic!("expected one delivery, got {other:?}"),
    }
}

#[test]
fn input_routing_keeps_every_capture_owned_and_never_sticks() {
    Explore::<Input> {
        seed: 0x1a9b_7000,
        cases: 768,
        start: Input::default,
        decode: |input, choice, pick| {
            let pointer = PointerId(u64::from(pick % 2));
            let button = [Button::Primary, Button::Secondary, Button::Middle][pick as usize / 2 % 3];
            let key = [Key::Char('b'), Key::Char('/'), Key::F(3), Key::Char('x'), Key::Escape, Key::Char('3'), Key::Char(' ')][pick as usize / 6 % 7];
            let mods = Mods { ctrl: pick % 2 == 0, ..Mods::default() };
            match choice % 16 {
                13 => InputEvent::PointerCancel { pointer },
                14 | 15 => InputEvent::Grab { surface: if pick % 3 == 0 { surface(pick / 13) } else { input.focus() }, on: pick % 4 != 0 },
                0 | 1 => InputEvent::PointerDown { pointer, button, over: surface(pick / 7) },
                2 | 3 => InputEvent::PointerUp { pointer, button },
                4 => InputEvent::PointerMove { pointer, over: (pick % 5 != 0).then(|| surface(pick / 5)) },
                5 => InputEvent::Wheel { pointer, over: surface(pick / 3) },
                6 | 7 => InputEvent::KeyDown { code: pick % 3, key, mods, repeat: pick / 30 % 2 == 0 },
                8 => InputEvent::KeyUp { code: pick % 3 },
                9 => [InputEvent::Text("é".into()), InputEvent::Paste(String::new()), InputEvent::Compose("か".into()), InputEvent::Paste("GER".into())][pick as usize % 4].clone(),
                10 | 11 => InputEvent::Focus(surface(pick / 11)),
                _ if pick % 3 == 0 => InputEvent::SpeedKeys(pick % 2 == 0),
                _ => InputEvent::FocusLost,
            }
        },
        users: |_| vec![InputEvent::FocusLost],
        holds: |input| {
            for pointer in [PointerId(0), PointerId(1)] {
                assert!(input.holder(pointer).is_none() || input.kind().ends_with("holding"), "{input:?}");
            }
            assert!(input.grab().is_none() || input.kind().ends_with("holding"), "{input:?}");
            assert!(input.grab().is_none_or(|holder| holder == input.focus()), "grab only stays on the focused surface: {input:?}");
            assert_eq!(input.typing(), input.kind().starts_with("typing"));
        },
    }
    .run();
}

#[test]
fn a_pointer_belongs_to_the_surface_it_went_down_on_until_every_button_is_up() {
    let mut input = Input::default();
    assert_eq!(delivered(input.step(InputEvent::PointerDown { pointer: MOUSE, button: Button::Primary, over: Surface::Map(0) })), Surface::Map(0));
    assert_eq!(delivered(input.step(InputEvent::PointerMove { pointer: MOUSE, over: Some(Surface::Dashboard) })), Surface::Map(0));
    assert_eq!(delivered(input.step(InputEvent::PointerDown { pointer: MOUSE, button: Button::Secondary, over: Surface::Chrome })), Surface::Map(0));
    assert_eq!(delivered(input.step(InputEvent::PointerUp { pointer: MOUSE, button: Button::Primary })), Surface::Map(0));
    assert_eq!(delivered(input.step(InputEvent::Wheel { pointer: MOUSE, over: Surface::Chrome })), Surface::Map(0), "the drag still holds the pointer");
    assert_eq!(delivered(input.step(InputEvent::PointerUp { pointer: MOUSE, button: Button::Secondary })), Surface::Map(0));
    assert_eq!(delivered(input.step(InputEvent::PointerMove { pointer: MOUSE, over: Some(Surface::Dashboard) })), Surface::Dashboard);
    assert_eq!(input.step(InputEvent::PointerUp { pointer: MOUSE, button: Button::Primary }), Outcome::Ignored(Ignored::NotNow));
}

#[test]
fn a_key_belongs_to_whoever_took_its_key_down_whatever_changes_in_between() {
    let mut input = Input::default();
    input.step(InputEvent::Focus(Surface::Widget(PlacementId(3))));
    input.step(InputEvent::KeyDown { code: 30, key: Key::Char('a'), mods: Mods::default(), repeat: false });
    input.step(InputEvent::Focus(Surface::Text(Field::Other(1))));
    let shifted = Mods { shift: true, ..Mods::default() };
    assert_eq!(delivered(input.step(InputEvent::KeyDown { code: 30, key: Key::Char('A'), mods: shifted, repeat: true })), Surface::Widget(PlacementId(3)));
    assert_eq!(delivered(input.step(InputEvent::KeyUp { code: 30 })), Surface::Widget(PlacementId(3)));
    assert_eq!(delivered(input.step(InputEvent::Text("q".into()))), Surface::Text(Field::Other(1)), "text goes to the keyboard focus");
    input.step(InputEvent::PointerDown { pointer: MOUSE, button: Button::Primary, over: Surface::Map(0) });
    assert_eq!(delivered(input.step(InputEvent::Compose("か".into()))), Surface::Text(Field::Other(1)), "never to whatever is under the pointer");
}

#[test]
fn shortcuts_fire_outside_text_fields_but_ctrl_f3_fires_while_typing_and_find_moves_the_focus_to_search() {
    let mut input = Input::default();
    assert_eq!(input.step(InputEvent::KeyDown { code: 48, key: Key::Char('b'), mods: CTRL, repeat: false }).effects(), [InputEffect::Shortcut(Shortcut::Sidebar)]);
    assert_eq!(input.step(InputEvent::KeyDown { code: 48, key: Key::Char('b'), mods: CTRL, repeat: true }), Outcome::Ignored(Ignored::Unchanged), "a shortcut's repeats go nowhere");
    assert_eq!(input.step(InputEvent::KeyUp { code: 48 }), Outcome::none());
    assert_eq!(input.step(InputEvent::KeyDown { code: 61, key: Key::F(3), mods: CTRL, repeat: false }).effects(), [InputEffect::Shortcut(Shortcut::Diagnostics)]);
    input.step(InputEvent::KeyUp { code: 61 });
    assert_eq!(input.step(InputEvent::KeyDown { code: 53, key: Key::Char('/'), mods: Mods::default(), repeat: false }).effects(), [InputEffect::Shortcut(Shortcut::Search)]);
    assert_eq!(input.focus(), Surface::Text(Field::Search));
    input.step(InputEvent::KeyUp { code: 53 });
    let typed = input.step(InputEvent::KeyDown { code: 48, key: Key::Char('b'), mods: CTRL, repeat: false }).effects();
    assert!(matches!(&typed[..], [InputEffect::Deliver { to: Surface::Text(Field::Search), input: Delivery::KeyDown { .. } }]), "{typed:?}");
    input.step(InputEvent::KeyUp { code: 48 });
    assert_eq!(input.step(InputEvent::KeyDown { code: 61, key: Key::F(3), mods: CTRL, repeat: false }).effects(), [InputEffect::Shortcut(Shortcut::Diagnostics)], "Ctrl+F3 switches the technical overlay while a field has the keyboard");
    assert_eq!(input.focus(), Surface::Text(Field::Search), "and the field keeps it");
    assert_eq!(input.step(InputEvent::KeyUp { code: 61 }), Outcome::none());
    let slash = input.step(InputEvent::KeyDown { code: 53, key: Key::Char('/'), mods: Mods::default(), repeat: false }).effects();
    assert!(matches!(&slash[..], [InputEffect::Deliver { to: Surface::Text(Field::Search), input: Delivery::KeyDown { .. } }]), "a slash is typed, not a shortcut: {slash:?}");
}

#[test]
fn camera_capture_owns_playback_keys_until_it_releases() {
    let mut input = Input::default();
    let map = Surface::Map(0);
    let space = InputEvent::KeyDown { code: 57, key: Key::Char(' '), mods: Mods::default(), repeat: false };
    input.step(InputEvent::Focus(map));
    input.step(InputEvent::SpeedKeys(true));
    input.step(InputEvent::Grab { surface: map, on: true });
    assert_eq!(delivered(input.step(space.clone())), map, "Space reaches the camera, not playback");
    assert_eq!(delivered(input.step(InputEvent::KeyUp { code: 57 })), map);
    input.step(InputEvent::Grab { surface: map, on: false });
    assert_eq!(input.step(space).effects(), [InputEffect::Shortcut(Shortcut::Play)]);
}

#[test]
fn losing_window_focus_releases_every_capture_and_tells_each_owner() {
    let mut input = Input::default();
    input.step(InputEvent::PointerDown { pointer: MOUSE, button: Button::Primary, over: Surface::Map(2) });
    input.step(InputEvent::Focus(Surface::Dashboard));
    input.step(InputEvent::KeyDown { code: 72, key: Key::Other(72), mods: Mods::default(), repeat: false });
    let released = input.step(InputEvent::FocusLost).effects();
    assert_eq!(released, [InputEffect::Released { pointers: vec![(Surface::Map(2), MOUSE, vec![Button::Primary])], keys: vec![(Surface::Dashboard, 72)] }]);
    assert_eq!(input.kind(), "idle");
    assert_eq!(input.step(InputEvent::KeyUp { code: 72 }), Outcome::Ignored(Ignored::NotNow));
}

#[test]
fn losing_focus_releases_exactly_the_buttons_held() {
    let mut input = Input::default();
    input.step(InputEvent::PointerDown { pointer: MOUSE, button: Button::Secondary, over: Surface::Widget(PlacementId(4)) });
    input.step(InputEvent::PointerDown { pointer: MOUSE, button: Button::Other(3), over: Surface::Chrome });
    assert_eq!(input.step(InputEvent::FocusLost).effects(), [InputEffect::Released { pointers: vec![(Surface::Widget(PlacementId(4)), MOUSE, vec![Button::Secondary, Button::Other(3)])], keys: Vec::new() }], "focus loss releases the buttons held, not a primary one");
    input.step(InputEvent::PointerDown { pointer: MOUSE, button: Button::Middle, over: Surface::Dashboard });
    assert_eq!(input.step(InputEvent::PointerCancel { pointer: MOUSE }).effects(), [InputEffect::Released { pointers: vec![(Surface::Dashboard, MOUSE, vec![Button::Middle])], keys: Vec::new() }], "and so does the pointer leaving, a hidden window or a lost device");
    assert_eq!(input.step(InputEvent::PointerCancel { pointer: MOUSE }), Outcome::Ignored(Ignored::NotNow));
    assert_eq!(input.kind(), "idle");
}

#[test]
fn the_cursor_grab_needs_the_focused_map_and_ends_when_a_popover_takes_focus_or_the_window_loses_it() {
    let mut input = Input::default();
    assert_eq!(input.step(InputEvent::Grab { surface: Surface::Map(0), on: true }), Outcome::Ignored(Ignored::NotNow));
    assert!(input.grab().is_none());

    input.step(InputEvent::Focus(Surface::Map(0)));
    assert_eq!(input.step(InputEvent::Grab { surface: Surface::Map(0), on: true }).effects(), [InputEffect::Grab(true)]);
    assert_eq!(input.grab(), Some(Surface::Map(0)));
    assert_eq!(input.kind(), "holding");

    assert_eq!(input.step(InputEvent::Grab { surface: Surface::Chrome, on: true }), Outcome::Ignored(Ignored::NotNow), "only a map takes the cursor");
    assert_eq!(input.step(InputEvent::Focus(Surface::Chrome)).effects(), [InputEffect::Grab(false)], "a popover opening moves focus to the chrome");
    assert!(input.grab().is_none());
    assert_eq!(input.kind(), "idle");

    input.step(InputEvent::Focus(Surface::Map(0)));
    input.step(InputEvent::Grab { surface: Surface::Map(0), on: true });
    assert_eq!(input.step(InputEvent::FocusLost).effects(), [InputEffect::Grab(false)]);
    assert!(input.grab().is_none());
    assert_eq!(input.kind(), "idle");
}

#[test]
fn a_rebound_shortcut_fires_on_its_new_chord_once_and_its_old_chord_reaches_the_focus() {
    use crate::keys::{Action, Keymap, Overrides};
    let mut overrides = Overrides::new();
    overrides.insert(Action::Sidebar.id().into(), vec!["Ctrl+K".parse().unwrap()]);
    overrides.insert(Action::Diagnostics.id().into(), vec!["Ctrl+Shift+D".parse().unwrap()]);
    let mut input = Input::default();
    input.set_keymap(Keymap::resolve(&overrides, &Default::default()));
    assert_eq!(input.step(InputEvent::KeyDown { code: 37, key: Key::Char('k'), mods: CTRL, repeat: false }).effects(), [InputEffect::Shortcut(Shortcut::Sidebar)]);
    input.step(InputEvent::KeyUp { code: 37 });
    let old = input.step(InputEvent::KeyDown { code: 48, key: Key::Char('b'), mods: CTRL, repeat: false }).effects();
    assert!(matches!(&old[..], [InputEffect::Deliver { to: Surface::Chrome, input: Delivery::KeyDown { .. } }]), "Ctrl+B is an ordinary key now: {old:?}");
    input.step(InputEvent::KeyUp { code: 48 });
    input.step(InputEvent::Focus(Surface::Text(Field::Search)));
    let shift_ctrl = Mods { ctrl: true, shift: true, ..Mods::default() };
    assert_eq!(input.step(InputEvent::KeyDown { code: 32, key: Key::Char('d'), mods: shift_ctrl, repeat: false }).effects(), [InputEffect::Shortcut(Shortcut::Diagnostics)], "Diagnostics follows its chord while typing too");
    input.step(InputEvent::KeyUp { code: 32 });
    let f3 = input.step(InputEvent::KeyDown { code: 61, key: Key::F(3), mods: CTRL, repeat: false }).effects();
    assert!(matches!(&f3[..], [InputEffect::Deliver { .. }]), "{f3:?}");
}

#[test]
fn nothing_applies_while_a_key_is_being_recorded() {
    let mut input = Input::default();
    input.set_recording(true);
    let pressed = input.step(InputEvent::KeyDown { code: 48, key: Key::Char('b'), mods: CTRL, repeat: false }).effects();
    assert!(matches!(&pressed[..], [InputEffect::Deliver { to: Surface::Chrome, .. }]), "{pressed:?}");
}
