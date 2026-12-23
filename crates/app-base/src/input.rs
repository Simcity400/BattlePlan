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

pub use map_keys::{NUM_MINUS, NUM_PLUS};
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

pub(crate) fn egui_key(key: Key) -> Option<(egui::Key, Option<egui::Key>)> {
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

pub(crate) fn chord_of(event: &egui::Event) -> Option<(Key, Mods)> {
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

pub(crate) fn viewer_chord(chord: keymap::Chord) -> Option<map_keys::Chord> {
    let (key, _) = egui_key(chord.key)?;
    let key = match chord.key {
        Key::NumPlus => NUM_PLUS,
        Key::NumMinus => NUM_MINUS,
        _ => key,
    };
    Some(map_keys::Chord { ctrl: chord.ctrl, shift: chord.shift, alt: chord.alt, key, game: keymap::game_text(chord) })
}

pub fn viewer_keys(keymap: &Keymap, overrides: &Overrides) -> map_keys::Keys {
    let mut keys = map_keys::Keys::default();
    for action in keymap::ACTIONS.into_iter().filter(|action| !matches!(action.scope(), keymap::Scope::App | keymap::Scope::Playback)) {
        let authored = matches!(action.source(), Source::Game(GameKey::Button(_) | GameKey::Slot(_) | GameKey::Minimap));
        if authored && !overrides.contains_key(action.id()) {
            continue;
        }
        keys.set(action.id(), keymap.chords(action).iter().copied().filter_map(viewer_chord).collect());
    }
    keys
}

pub(crate) const CHOOSE_FOLDERS: &str = "Choose The Game And Paradox User Folders To Read The Game’s Keys";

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

pub use map_keys::SLOT_MODE;

pub fn slot_modes(read: &[(String, String)]) -> std::collections::BTreeMap<u8, String> {
    (1..=keymap::MAP_SLOTS).filter_map(|slot| {
        let id = format!("{}{SLOT_MODE}", keymap::Action::Slot(slot).id());
        read.iter().find(|(held, _)| *held == id).map(|(_, name)| (slot, name.clone()))
    }).collect()
}

pub(crate) const INTERFACE_FILES: &str = "The Game’s Interface Files";

pub fn game_defaults(buttons: Option<&Result<Vec<(String, String)>, String>>, keybinds: Option<&GameKeybinds>) -> GameDefaults {
    let mut game = GameDefaults::new();
    for action in keymap::ACTIONS {
        let bound = match action.source() {
            Source::Ours(_) | Source::Game(GameKey::Zoom { .. }) => continue,
            Source::Game(GameKey::Keybind(name)) => match keybinds {
                None => continue,
                Some(Ok(read)) => read.named.get(name).map_or(Bound::Keys(Vec::new()), |keybind| keymap::game_chords(&keybind.file, &keybind.keys.iter().map(String::as_str).collect::<Vec<_>>())),
                Some(Err(why)) => Bound::NotRead(why.clone()),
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
