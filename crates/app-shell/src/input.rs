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
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(one), None) => Key::Char(one.to_ascii_lowercase()),
        _ => Key::Other(key as u32),
    }
}

pub enum Routed {
    Router(InputEvent),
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
        egui::Event::Paste(text) => Routed::Router(InputEvent::Paste(text.clone())),
        egui::Event::Ime(egui::ImeEvent::Commit(text)) => Routed::Router(InputEvent::Compose(text.clone())),
        egui::Event::WindowFocused(false) => Routed::Router(InputEvent::FocusLost),
        egui::Event::WindowFocused(true) | egui::Event::PointerGone => Routed::Everyone,
        _ => Routed::Chrome,
    }
}

pub fn key_released(key: egui::Key) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE }
}
