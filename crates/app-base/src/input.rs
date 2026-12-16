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

pub use viewer::keys::{NUM_MINUS, NUM_PLUS};
use app_state::keys::{self as keymap, Bound, GameDefaults, GameKey, Keymap, Overrides, Source};

pub fn code(key: egui::Key, physical: Option<egui::Key>) -> u32 {
    physical.unwrap_or(key) as u32
}

pub fn keypad(event: &mut egui::Event, code: winit::keyboard::KeyCode) {
    let marked = match code {
        winit::keyboard::KeyCode::NumpadAdd => NUM_PLUS,
        winit::keyboard::KeyCode::NumpadSubtract => NUM_MINUS,
        _ => return,
    };
    if let egui::Event::Key { physical_key, .. } = event {
        *physical_key = Some(marked);
    }
}

pub fn key_of(key: egui::Key, physical: Option<egui::Key>) -> Key {
    use egui::Key as E;
    match physical {
        Some(NUM_PLUS) => return Key::NumPlus,
        Some(NUM_MINUS) => return Key::NumMinus,
        _ => {}
    }
    match key {
        E::Escape => Key::Escape,
        E::Space => Key::Char(' '),
        E::Enter => Key::Enter,
        E::Tab => Key::Tab,
        E::Backspace => Key::Backspace,
        E::ArrowUp => Key::Up,
        E::ArrowDown => Key::Down,
        E::ArrowLeft => Key::Left,
        E::ArrowRight => Key::Right,
        E::PageUp => Key::PageUp,
        E::PageDown => Key::PageDown,
        E::Home => Key::Home,
        E::End => Key::End,
        E::Insert => Key::Insert,
        E::Delete => Key::Delete,
        E::Plus | E::Equals => Key::Char('+'),
        E::Minus => Key::Char('-'),
        E::Slash => Key::Char('/'),
        other => {
            let name = other.name();
            if let Some(number) = name.strip_prefix('F').and_then(|rest| rest.parse::<u8>().ok()) {
                return Key::F(number);
            }
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(one), None) => Key::Char(one.to_ascii_lowercase()),
                _ => Key::Other(other as u32),
            }
        }
    }
}

pub fn key(key: egui::Key) -> Key {
    key_of(key, None)
}

pub fn egui_key(key: Key) -> Option<(egui::Key, Option<egui::Key>)> {
    use egui::Key as E;
    Some(match key {
        Key::NumPlus => (E::Plus, Some(NUM_PLUS)),
        Key::NumMinus => (E::Minus, Some(NUM_MINUS)),
        Key::Escape => (E::Escape, None),
        Key::Char(' ') => (E::Space, None),
        Key::Enter => (E::Enter, None),
        Key::Tab => (E::Tab, None),
        Key::Backspace => (E::Backspace, None),
        Key::Up => (E::ArrowUp, None),
        Key::Down => (E::ArrowDown, None),
        Key::Left => (E::ArrowLeft, None),
        Key::Right => (E::ArrowRight, None),
        Key::PageUp => (E::PageUp, None),
        Key::PageDown => (E::PageDown, None),
        Key::Home => (E::Home, None),
        Key::End => (E::End, None),
        Key::Insert => (E::Insert, None),
        Key::Delete => (E::Delete, None),
        Key::Char('+') => (E::Plus, None),
        Key::Char('-') => (E::Minus, None),
        Key::F(n) => (E::from_name(&format!("F{n}"))?, None),
        Key::Char(ch) => (E::from_name(&ch.to_ascii_uppercase().to_string()).or_else(|| E::from_name(&ch.to_string()))?, None),
        Key::Menu | Key::Other(_) => return None,
    })
}

pub fn chord_of(event: &egui::Event) -> Option<(Key, Mods)> {
    match event {
        egui::Event::Key { key, physical_key, pressed: true, modifiers, .. } => Some((key_of(*key, *physical_key), mods(*modifiers))),
        _ => None,
    }
}

pub fn names_key(event: &egui::Event, chords: &[app_state::keys::Chord]) -> bool {
    matches!(event, egui::Event::Key { key, physical_key, .. } if chords.iter().any(|chord| chord.key == key_of(*key, *physical_key)))
}

pub fn pressed(event: &egui::Event, chords: &[app_state::keys::Chord]) -> bool {
    matches!(event, egui::Event::Key { repeat: false, .. }) && chord_of(event).and_then(|(key, mods)| app_state::keys::Chord::of(key, mods)).is_some_and(|chord| chords.contains(&chord))
}

pub fn viewer_chord(chord: keymap::Chord) -> Option<viewer::keys::Chord> {
    let (key, _) = egui_key(chord.key)?;
    let key = match chord.key {
        Key::NumPlus => NUM_PLUS,
        Key::NumMinus => NUM_MINUS,
        _ => key,
    };
    Some(viewer::keys::Chord { ctrl: chord.ctrl, shift: chord.shift, alt: chord.alt, key, game: keymap::game_text(chord) })
}

pub fn viewer_keys(keymap: &Keymap, overrides: &Overrides) -> viewer::keys::Keys {
    let mut keys = viewer::keys::Keys::default();
    for action in keymap::ACTIONS.into_iter().filter(|action| !matches!(action.scope(), keymap::Scope::App | keymap::Scope::Playback)) {
        let authored = matches!(action.source(), Source::Game(GameKey::Button(_) | GameKey::Slot(_) | GameKey::Minimap));
        if authored && !overrides.contains_key(action.id()) {
            continue;
        }
        keys.set(action.id(), keymap.chords(action).iter().copied().filter_map(viewer_chord).collect());
    }
    keys
}

pub const CHOOSE_FOLDERS: &str = "Choose The Game And Paradox User Folders To Read The Game’s Keys";

pub type GameKeybinds = Result<content_reader_settings::keybinds::Keybinds, String>;

pub fn read_keybinds(game: Option<&std::path::Path>, user: Option<&std::path::Path>) -> GameKeybinds {
    match (game, user) {
        (Some(game), Some(user)) => content_reader_settings::keybinds::read_keybinds(game, user),
        _ => Err(CHOOSE_FOLDERS.to_owned()),
    }
}

pub type ButtonRead = Result<Vec<(String, String)>, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CampaignRead<T> {
    held: Option<(String, T)>,
}

impl<T> Default for CampaignRead<T> {
    fn default() -> Self {
        CampaignRead { held: None }
    }
}

impl<T> CampaignRead<T> {
    pub fn held(&self) -> Option<&T> {
        self.held.as_ref().map(|(_, read)| read)
    }

    pub fn follow(&mut self, campaign: Option<&str>, read: Option<T>) -> Option<&T> {
        let Some(campaign) = campaign else {
            self.held = None;
            return None;
        };
        match read {
            Some(read) => self.held = Some((campaign.to_owned(), read)),
            None if self.held.as_ref().is_some_and(|(held, _)| held != campaign) => self.held = None,
            None => {}
        }
        self.held.as_ref().map(|(_, read)| read)
    }
}

pub use viewer::keys::SLOT_MODE;

pub fn slot_modes(read: &[(String, String)]) -> std::collections::BTreeMap<u8, String> {
    (1..=keymap::MAP_SLOTS).filter_map(|slot| {
        let id = format!("{}{SLOT_MODE}", keymap::Action::Slot(slot).id());
        read.iter().find(|(held, _)| *held == id).map(|(_, name)| (slot, name.clone()))
    }).collect()
}

pub const INTERFACE_FILES: &str = "The Game’s Interface Files";

pub fn game_defaults(buttons: Option<&Result<Vec<(String, String)>, String>>, keybinds: &Result<content_reader_settings::keybinds::Keybinds, String>) -> GameDefaults {
    let mut game = GameDefaults::new();
    for action in keymap::ACTIONS {
        let bound = match action.source() {
            Source::Ours(_) | Source::Game(GameKey::Zoom { .. }) => continue,
            Source::Game(GameKey::Keybind(name)) => match keybinds {
                Ok(read) => read.named.get(name).map_or(Bound::Keys(Vec::new()), |keybind| keymap::game_chords(&keybind.file, &keybind.keys.iter().map(String::as_str).collect::<Vec<_>>())),
                Err(why) => Bound::NotRead(why.clone()),
            },
            Source::Game(_) => match buttons {
                Some(Ok(buttons)) => buttons.iter().find(|(id, _)| id == action.id()).map_or(Bound::Keys(Vec::new()), |(_, text)| keymap::game_chords(INTERFACE_FILES, &[text.as_str()])),
                Some(Err(why)) => Bound::NotRead(why.clone()),
                None => continue,
            },
        };
        game.insert(action, bound);
    }
    game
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
            Routed::Router(InputEvent::KeyDown { code: code(*pressed_key, *physical_key), key: key_of(*pressed_key, *physical_key), mods: mods(*modifiers), repeat: *repeat })
        }
        egui::Event::Key { key: released, physical_key, pressed: false, .. } => Routed::Router(InputEvent::KeyUp { code: code(*released, *physical_key) }),
        egui::Event::Text(text) => Routed::Router(InputEvent::Text(text.clone())),
        egui::Event::Copy | egui::Event::MouseMoved(_) => Routed::Focused,
        egui::Event::Paste(text) => Routed::Router(InputEvent::Paste(text.clone())),
        egui::Event::Ime(egui::ImeEvent::Commit(text)) => Routed::Router(InputEvent::Compose(text.clone())),
        egui::Event::WindowFocused(false) => Routed::Router(InputEvent::FocusLost),
        egui::Event::WindowFocused(true) | egui::Event::PointerGone | egui::Event::ModifiersChanged(_) => Routed::Everyone,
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
    #[test]
    fn the_map_s_button_shortcuts_stay_read_while_its_map_is_closed_and_go_with_its_campaign() {
        let read: super::ButtonRead = Ok(vec![("map.find".to_owned(), "ctrl+f".to_owned())]);
        let mut buttons = super::CampaignRead::default();
        assert_eq!(buttons.follow(Some("spain"), None), None, "nothing is read before the map reads it");
        assert_eq!(buttons.follow(Some("spain"), Some(read.clone())), Some(&read));
        assert_eq!(buttons.follow(Some("spain"), None), Some(&read), "Settings over a closed map still knows the campaign's keys");
        assert_eq!(buttons.follow(Some("poland"), None), None, "another campaign's mod stack may move them");
        assert_eq!(buttons.follow(None, Some(read)), None, "with no campaign there are no campaign keys");
    }

    use super::turn_end;

    #[test]
    fn modifier_only_changes_reach_the_map_even_if_chrome_has_focus() {
        for mods in [egui::Modifiers::SHIFT, egui::Modifiers::NONE] {
            let event = egui::Event::ModifiersChanged(mods);
            assert!(matches!(super::route(&event, |_| super::Surface::Chrome, None), super::Routed::Everyone));
        }
    }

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
