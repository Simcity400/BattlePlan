use app_state::input::{Button, InputEvent, Key, Mods, PointerId, Surface};

pub const POINTER: PointerId = PointerId(0);

pub fn button(button: egui::PointerButton) -> Button {
    match button {
        egui::PointerButton::Primary => Button::Primary,
        egui::PointerButton::Secondary => Button::Secondary,
        egui::PointerButton::Middle => Button::Middle,
        other => Button::Other(other as u16),
    }
}

pub fn native(button: Button) -> Option<egui::PointerButton> {
    Some(match button {
        Button::Primary => egui::PointerButton::Primary,
        Button::Secondary => egui::PointerButton::Secondary,
        Button::Middle => egui::PointerButton::Middle,
        Button::Other(3) => egui::PointerButton::Extra1,
        Button::Other(4) => egui::PointerButton::Extra2,
        Button::Other(_) => return None,
    })
}

pub fn mods(modifiers: egui::Modifiers) -> Mods {
    Mods { ctrl: modifiers.ctrl, shift: modifiers.shift, alt: modifiers.alt, logo: modifiers.mac_cmd }
}

pub fn code(key: egui::Key, physical: Option<egui::Key>) -> u32 {
    physical.unwrap_or(key) as u32
}

pub fn key(key: egui::Key) -> Key {
    let name = key.name();
    if key == egui::Key::Escape {
        return Key::Escape;
    }
    if let Some(number) = name.strip_prefix('F').and_then(|rest| rest.parse::<u8>().ok()) {
        return Key::F(number);
    }
    if key == egui::Key::Slash {
        return Key::Char('/');
    }
    if key == egui::Key::Space {
        return Key::Char(' ');
    }
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(one), None) => Key::Char(one.to_ascii_lowercase()),
        _ => Key::Other(key as u32),
    }
}

pub enum Routed {
    Router(InputEvent),
    Focused,
    Everyone,
    Chrome,
}

pub fn route(event: &egui::Event, over: impl Fn(egui::Pos2) -> Surface, last: Option<egui::Pos2>) -> Routed {
    match event {
        egui::Event::PointerMoved(at) => Routed::Router(InputEvent::PointerMove { pointer: POINTER, over: Some(over(*at)) }),
        egui::Event::PointerButton { pos, button: pressed_button, pressed: true, .. } => Routed::Router(InputEvent::PointerDown { pointer: POINTER, button: button(*pressed_button), over: over(*pos) }),
        egui::Event::PointerButton { button: released, pressed: false, .. } => Routed::Router(InputEvent::PointerUp { pointer: POINTER, button: button(*released) }),
        egui::Event::MouseWheel { .. } => match last {
            Some(at) => Routed::Router(InputEvent::Wheel { pointer: POINTER, over: over(at) }),
            None => Routed::Chrome,
        },
        egui::Event::Key { key: pressed_key, physical_key, pressed: true, repeat, modifiers } => {
            Routed::Router(InputEvent::KeyDown { code: code(*pressed_key, *physical_key), key: key(*pressed_key), mods: mods(*modifiers), repeat: *repeat })
        }
        egui::Event::Key { key: released, physical_key, pressed: false, .. } => Routed::Router(InputEvent::KeyUp { code: code(*released, *physical_key) }),
        egui::Event::Text(text) => Routed::Router(InputEvent::Text(text.clone())),
        egui::Event::Copy | egui::Event::MouseMoved(_) => Routed::Focused,
        egui::Event::Paste(text) => Routed::Router(InputEvent::Paste(text.clone())),
        egui::Event::Ime(egui::ImeEvent::Commit(text)) => Routed::Router(InputEvent::Compose(text.clone())),
        egui::Event::WindowFocused(false) => Routed::Router(InputEvent::FocusLost),
        egui::Event::WindowFocused(true) | egui::Event::PointerGone => Routed::Everyone,
        _ => Routed::Chrome,
    }
}

pub fn turn_end(events: &[egui::Event]) -> usize {
    events.iter().position(|event| matches!(event, egui::Event::PointerButton { .. })).map_or(events.len(), |at| at + 1)
}

pub fn key_released(key: egui::Key) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE }
}

pub fn menu_key(key: &winit::keyboard::Key, pressed: bool) -> Option<egui::Event> {
    (*key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::ContextMenu)).then_some(egui::Event::Key { key: egui::Key::F10, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::SHIFT })
}

#[cfg(test)]
mod tests {
    use super::turn_end;

    #[test]
    fn the_context_menu_key_opens_a_menu_as_shift_f10_does() {
        use winit::keyboard::{Key, NamedKey};
        let shift_f10 = |pressed| egui::Event::Key { key: egui::Key::F10, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::SHIFT };
        assert_eq!(super::menu_key(&Key::Named(NamedKey::ContextMenu), true), Some(shift_f10(true)));
        assert_eq!(super::menu_key(&Key::Named(NamedKey::ContextMenu), false), Some(shift_f10(false)));
        assert_eq!(super::menu_key(&Key::Named(NamedKey::F10), true), None, "every other key is egui's to translate");
        assert_eq!(super::menu_key(&Key::Character("m".into()), true), None);
    }

    fn turns(mut batch: Vec<egui::Event>) -> Vec<Vec<egui::Event>> {
        let mut out = Vec::new();
        while !batch.is_empty() {
            let end = turn_end(&batch);
            out.push(batch.drain(..end).collect());
        }
        out
    }

    fn moved(x: f32) -> egui::Event {
        egui::Event::PointerMoved(egui::pos2(x, 20.0))
    }

    fn button(x: f32, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: egui::pos2(x, 20.0), button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }
    }

    #[test]
    fn a_turn_ends_at_each_button_change_and_the_moves_between_share_one_turn() {
        let mut drag = vec![moved(10.0), button(10.0, true)];
        drag.extend((1..=20u8).map(|step| moved(10.0 + f32::from(step))));
        drag.extend([button(30.0, false), moved(40.0)]);
        let sizes: Vec<usize> = turns(drag).iter().map(Vec::len).collect();
        assert_eq!(sizes, [2, 21, 1], "a drag's twenty moves wait one turn behind its press, together, and only what follows its release waits again");
        let key = |pressed| egui::Event::Key { key: egui::Key::A, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 3.0), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE };
        assert_eq!(turns(vec![moved(5.0), key(true), wheel, egui::Event::Text("a".into()), key(false), moved(6.0)]).len(), 1, "keys, text and the wheel never end a turn");
    }

    #[test]
    fn a_double_click_split_into_turns_at_one_time_still_counts_as_a_double_click() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 100.0));
        let target = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(100.0, 40.0));
        let mut pass = |events: Vec<egui::Event>| {
            let mut double = false;
            let raw = egui::RawInput { screen_rect: Some(screen), time: Some(1.0), events, ..Default::default() };
            ctx.run_ui(raw, |ui| double = ui.put(target, egui::Button::new("A")).double_clicked()).textures_delta.clear();
            double
        };
        pass(Vec::new());
        let split = turns(vec![moved(50.0), button(50.0, true), button(50.0, false), button(50.0, true), button(50.0, false)]);
        assert_eq!(split.len(), 4, "each press and release ends its own turn");
        let doubled: Vec<bool> = split.into_iter().map(&mut pass).collect();
        assert_eq!(doubled, [false, false, false, true], "the second release is a double click on the button");
    }
}
