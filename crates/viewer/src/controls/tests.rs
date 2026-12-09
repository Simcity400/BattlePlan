use super::*;
use std::time::Duration;

fn key(key: egui::Key, pressed: bool) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn window(events: &[egui::Event], focused: bool, now: Instant) -> Window<'_> {
    Window {
        events,
        focused,
        modifiers: egui::Modifiers::NONE,
        now,
    }
}

#[test]
fn approach_is_independent_of_the_frame_rate() {
    let mut fast = 0.0;
    for _ in 0..100 {
        fast = approach(fast, 1.0, 0.2, 0.01);
    }
    let mut slow = 0.0;
    for _ in 0..10 {
        slow = approach(slow, 1.0, 0.2, 0.1);
    }
    assert!((fast - slow).abs() < 1e-5, "{fast} {slow}");
    assert!((fast - (1.0 - (-5.0f32).exp())).abs() < 1e-5);
}

#[test]
fn frames_measure_wall_time_and_hold_keys_until_released() {
    let mut input = Input::default();
    let start = Instant::now();
    let first = input.frame(window(&[key(egui::Key::W, true)], true, start));
    assert_eq!(first.dt, 0.0);
    assert!(first.held(egui::Key::W) && first.pressed.contains(&egui::Key::W));
    let second = input.frame(window(&[], true, start + Duration::from_millis(16)));
    assert!((second.dt - 0.016).abs() < 1e-6);
    assert!(second.held(egui::Key::W) && second.pressed.is_empty());
    let stalled = input.frame(window(&[], true, start + Duration::from_secs(3)));
    assert_eq!(stalled.dt, LONGEST_STEP);
    let released = input.frame(window(
        &[key(egui::Key::W, false)],
        true,
        start + Duration::from_secs(4),
    ));
    assert!(!released.held(egui::Key::W));
}

#[test]
fn escape_and_focus_loss_release_the_pointer_and_held_input() {
    let mut input = Input::default();
    let now = Instant::now();
    input.capture();
    let motion = egui::Event::MouseMoved(egui::vec2(4.0, -2.0));
    let frame = input.frame(window(
        &[key(egui::Key::D, true), motion.clone()],
        true,
        now,
    ));
    assert!(frame.captured && frame.held(egui::Key::D));
    assert_eq!(frame.look, [4.0, -2.0]);
    let frame = input.frame(window(
        &[key(egui::Key::Escape, true), motion],
        true,
        now,
    ));
    assert!(!frame.captured && frame.held.is_empty());
    assert_eq!(frame.look, [0.0; 2]);
    input.capture();
    let frame = input.frame(window(&[key(egui::Key::D, true)], false, now));
    assert!(
        !frame.captured
            && frame.held.is_empty()
            && frame.pressed.is_empty()
            && frame.double_tapped.is_empty()
    );
    let tap_unfocused = input.frame(window(
        &[
            key(egui::Key::Space, true),
            key(egui::Key::Space, false),
            key(egui::Key::Space, true),
        ],
        false,
        now,
    ));
    assert!(
        tap_unfocused.pressed.is_empty() && tap_unfocused.double_tapped.is_empty()
    );
}

#[test]
fn key_double_taps_are_reported_once() {
    let mut input = Input::default();
    let start = Instant::now();
    let tap = |input: &mut Input, at: u64| {
        let events = [key(egui::Key::Space, true), key(egui::Key::Space, false)];
        input.frame(window(&events, true, start + Duration::from_millis(at)))
    };
    assert!(!tap(&mut input, 0).double_tapped(egui::Key::Space));
    assert!(tap(&mut input, 200).double_tapped(egui::Key::Space));
    assert!(!tap(&mut input, 350).double_tapped(egui::Key::Space));
    assert!(!tap(&mut input, 1000).double_tapped(egui::Key::Space));
}

fn placed(
    key: egui::Key,
    physical: egui::Key,
    pressed: bool,
    modifiers: egui::Modifiers,
) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(physical),
        pressed,
        repeat: false,
        modifiers,
    }
}

#[test]
fn keys_are_held_by_their_place_on_the_keyboard() {
    let mut input = Input::default();
    let now = Instant::now();
    let down = placed(
        egui::Key::Plus,
        egui::Key::Equals,
        true,
        egui::Modifiers::SHIFT,
    );
    let up = placed(
        egui::Key::Equals,
        egui::Key::Equals,
        false,
        egui::Modifiers::NONE,
    );
    let frame = input.frame(window(&[down], true, now));
    assert!(frame.held(egui::Key::Equals) && frame.pressed == [egui::Key::Equals]);
    assert!(input.frame(window(&[up], true, now)).held.is_empty());
    let azerty = placed(egui::Key::Z, egui::Key::W, true, egui::Modifiers::NONE);
    let frame = input.frame(window(&[azerty], true, now));
    assert!(frame.held(egui::Key::W) && !frame.held(egui::Key::Z));
    let tap = [
        placed(egui::Key::Z, egui::Key::W, false, egui::Modifiers::NONE),
        placed(egui::Key::Z, egui::Key::W, true, egui::Modifiers::NONE),
    ];
    assert!(
        input
            .frame(window(&tap, true, now))
            .double_tapped(egui::Key::W)
    );
    let frame = input.frame(window(&[key(egui::Key::Space, true)], true, now));
    assert!(frame.held(egui::Key::Space));
}
