use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::layout::PlacementId;
use crate::machine::{table, Event, Ignored, Kind, Machine, Outcome, Token, Transition};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Field {
    Search,
    Other(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Surface {
    Chrome,
    Dashboard,
    Map(u32),
    Widget(PlacementId),
    Text(Field),
    Detail(crate::details::DetailId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PointerId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Button {
    Primary,
    Secondary,
    Middle,
    Other(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Key {
    Char(char),
    F(u8),
    Escape,
    Other(u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub logo: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    ToggleSidebar,
    ToggleDiagnostics,
    FindCampaign,
    SpeedLevel(u8),
    SpeedUp,
    SpeedDown,
    PlayPause,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holder {
    Surface(Surface),
    Shortcut,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    focus: Surface,
    pointers: BTreeMap<PointerId, (Surface, BTreeSet<Button>)>,
    keys: BTreeMap<u32, Holder>,
    grab: Option<Surface>,
    speed_keys: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputEvent {
    PointerDown { pointer: PointerId, button: Button, over: Surface },
    PointerUp { pointer: PointerId, button: Button },
    PointerCancel { pointer: PointerId },
    PointerMove { pointer: PointerId, over: Option<Surface> },
    Wheel { pointer: PointerId, over: Surface },
    KeyDown { code: u32, key: Key, mods: Mods, repeat: bool },
    KeyUp { code: u32 },
    Text(String),
    Paste(String),
    Compose(String),
    Focus(Surface),
    FocusLost,
    Grab { surface: Surface, on: bool },
    SpeedKeys(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery {
    Down { pointer: PointerId, button: Button },
    Up { pointer: PointerId, button: Button },
    Move { pointer: PointerId },
    Wheel { pointer: PointerId },
    KeyDown { code: u32, key: Key, mods: Mods, repeat: bool },
    KeyUp { code: u32 },
    Text(String),
    Paste(String),
    Compose(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputEffect {
    Deliver { to: Surface, input: Delivery },
    Released { pointers: Vec<(Surface, PointerId, Vec<Button>)>, keys: Vec<(Surface, u32)> },
    Shortcut(Shortcut),
    Grab(bool),
}

impl Kind for InputEvent {
    fn kind(&self) -> &'static str {
        match self {
            InputEvent::PointerDown { .. } => "pointer-down",
            InputEvent::PointerUp { .. } => "pointer-up",
            InputEvent::PointerCancel { .. } => "pointer-cancel",
            InputEvent::PointerMove { .. } => "pointer-move",
            InputEvent::Wheel { .. } => "wheel",
            InputEvent::KeyDown { repeat: false, .. } => "key-down",
            InputEvent::KeyDown { repeat: true, .. } => "key-repeat",
            InputEvent::KeyUp { .. } => "key-up",
            InputEvent::Text(_) => "text",
            InputEvent::Paste(_) => "paste",
            InputEvent::Compose(_) => "compose",
            InputEvent::Focus(_) => "focus",
            InputEvent::FocusLost => "focus-lost",
            InputEvent::Grab { .. } => "grab",
            InputEvent::SpeedKeys(_) => "speed-keys",
        }
    }
}

impl Event for InputEvent {}

impl Kind for InputEffect {
    fn kind(&self) -> &'static str {
        match self {
            InputEffect::Deliver { .. } => "deliver",
            InputEffect::Released { .. } => "released",
            InputEffect::Shortcut(_) => "shortcut",
            InputEffect::Grab(_) => "grab",
        }
    }
}

impl Default for Input {
    fn default() -> Self {
        Input { focus: Surface::Chrome, pointers: BTreeMap::new(), keys: BTreeMap::new(), grab: None, speed_keys: false }
    }
}

fn shortcut(key: Key, mods: Mods) -> Option<Shortcut> {
    let plain = !mods.ctrl && !mods.alt && !mods.logo;
    match key {
        Key::Char('b' | 'B') if mods.ctrl && !mods.alt && !mods.logo => Some(Shortcut::ToggleSidebar),
        Key::F(3) if mods.ctrl && !mods.alt && !mods.logo => Some(Shortcut::ToggleDiagnostics),
        Key::Char('/') if plain => Some(Shortcut::FindCampaign),
        _ => None,
    }
}

fn speed_shortcut(key: Key, mods: Mods) -> Option<Shortcut> {
    if mods.ctrl || mods.alt || mods.logo {
        return None;
    }
    match key {
        Key::Char(digit @ '1'..='5') => digit.to_digit(10).map(|n| Shortcut::SpeedLevel(n as u8)),
        Key::Char('+' | '=') => Some(Shortcut::SpeedUp),
        Key::Char('-') => Some(Shortcut::SpeedDown),
        Key::Char(' ') if !mods.shift => Some(Shortcut::PlayPause),
        _ => None,
    }
}

impl Input {
    pub fn focus(&self) -> Surface {
        self.focus
    }

    pub fn holder(&self, pointer: PointerId) -> Option<Surface> {
        self.pointers.get(&pointer).map(|(owner, _)| *owner)
    }

    pub fn typing(&self) -> bool {
        matches!(self.focus, Surface::Text(_))
    }

    pub fn speed_keys(&self) -> bool {
        self.speed_keys
    }

    pub fn grab(&self) -> Option<Surface> {
        self.grab
    }

    fn deliver(to: Surface, input: Delivery) -> Outcome<InputEffect> {
        Outcome::one(InputEffect::Deliver { to, input })
    }
}

impl Machine for Input {
    type Event = InputEvent;
    type Effect = InputEffect;

    const TABLE: &'static [Transition] = INPUT_TABLE;
    const RESTING: &'static [&'static str] = &["idle", "typing"];

    fn step(&mut self, event: InputEvent) -> Outcome<InputEffect> {
        match event {
            InputEvent::PointerDown { pointer, button, over } => {
                let (owner, buttons) = self.pointers.entry(pointer).or_insert_with(|| (over, BTreeSet::new()));
                buttons.insert(button);
                Input::deliver(*owner, Delivery::Down { pointer, button })
            }
            InputEvent::PointerUp { pointer, button } => {
                let Some((owner, buttons)) = self.pointers.get_mut(&pointer) else { return Outcome::Ignored(Ignored::NotNow) };
                if !buttons.remove(&button) {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                let owner = *owner;
                if buttons.is_empty() {
                    self.pointers.remove(&pointer);
                }
                Input::deliver(owner, Delivery::Up { pointer, button })
            }
            InputEvent::PointerCancel { pointer } => match self.pointers.remove(&pointer) {
                Some((owner, buttons)) => Outcome::one(InputEffect::Released { pointers: vec![(owner, pointer, buttons.into_iter().collect())], keys: Vec::new() }),
                None => Outcome::Ignored(Ignored::NotNow),
            },
            InputEvent::PointerMove { pointer, over } => match self.holder(pointer).or(over) {
                Some(to) => Input::deliver(to, Delivery::Move { pointer }),
                None => Outcome::Ignored(Ignored::NotNow),
            },
            InputEvent::Wheel { pointer, over } => Input::deliver(self.holder(pointer).unwrap_or(over), Delivery::Wheel { pointer }),
            InputEvent::KeyDown { code, key, mods, repeat: true } => match self.keys.get(&code) {
                Some(Holder::Surface(owner)) => Input::deliver(*owner, Delivery::KeyDown { code, key, mods, repeat: true }),
                Some(Holder::Shortcut) => Outcome::Ignored(Ignored::Unchanged),
                None => Outcome::Ignored(Ignored::NotNow),
            },
            InputEvent::KeyDown { code, key, mods, repeat: false } => match shortcut(key, mods).filter(|found| *found == Shortcut::ToggleDiagnostics || !self.typing()).or_else(|| speed_shortcut(key, mods).filter(|_| self.speed_keys && !self.typing())) {
                Some(found) => {
                    self.keys.insert(code, Holder::Shortcut);
                    let mut out = Vec::new();
                    if found == Shortcut::FindCampaign {
                        self.focus = Surface::Text(Field::Search);
                        if self.grab.take().is_some() {
                            out.push(InputEffect::Grab(false));
                        }
                    }
                    out.push(InputEffect::Shortcut(found));
                    Outcome::Applied(out)
                }
                None => {
                    self.keys.insert(code, Holder::Surface(self.focus));
                    Input::deliver(self.focus, Delivery::KeyDown { code, key, mods, repeat: false })
                }
            },
            InputEvent::KeyUp { code } => match self.keys.remove(&code) {
                Some(Holder::Surface(owner)) => Input::deliver(owner, Delivery::KeyUp { code }),
                Some(Holder::Shortcut) => Outcome::none(),
                None => Outcome::Ignored(Ignored::NotNow),
            },
            InputEvent::Text(text) | InputEvent::Paste(text) | InputEvent::Compose(text) if text.is_empty() => Outcome::Ignored(Ignored::NotNow),
            InputEvent::Text(text) => Input::deliver(self.focus, Delivery::Text(text)),
            InputEvent::Paste(text) => Input::deliver(self.focus, Delivery::Paste(text)),
            InputEvent::Compose(text) => Input::deliver(self.focus, Delivery::Compose(text)),
            InputEvent::Focus(surface) => {
                if self.focus == surface {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.focus = surface;
                if self.grab.is_some_and(|holder| holder != surface) {
                    self.grab = None;
                    return Outcome::one(InputEffect::Grab(false));
                }
                Outcome::none()
            }
            InputEvent::FocusLost => {
                let released_grab = self.grab.take().is_some();
                if self.pointers.is_empty() && self.keys.is_empty() && !released_grab {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                let mut out = Vec::new();
                if released_grab {
                    out.push(InputEffect::Grab(false));
                }
                if !self.pointers.is_empty() || !self.keys.is_empty() {
                    let pointers = std::mem::take(&mut self.pointers).into_iter().map(|(pointer, (owner, buttons))| (owner, pointer, buttons.into_iter().collect())).collect();
                    let keys = std::mem::take(&mut self.keys)
                        .into_iter()
                        .filter_map(|(code, holder)| match holder {
                            Holder::Surface(owner) => Some((owner, code)),
                            Holder::Shortcut => None,
                        })
                        .collect();
                    out.push(InputEffect::Released { pointers, keys });
                }
                Outcome::Applied(out)
            }
            InputEvent::Grab { surface, on: true } => {
                if self.focus != surface || !matches!(surface, Surface::Map(_)) {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                if self.grab == Some(surface) {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.grab = Some(surface);
                Outcome::one(InputEffect::Grab(true))
            }
            InputEvent::SpeedKeys(live) => {
                if self.speed_keys == live {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.speed_keys = live;
                Outcome::none()
            }
            InputEvent::Grab { surface, on: false } => {
                if self.grab != Some(surface) {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.grab = None;
                Outcome::one(InputEffect::Grab(false))
            }
        }
    }

    fn kind(&self) -> &'static str {
        match (self.typing(), self.pointers.is_empty() && self.keys.is_empty() && self.grab.is_none()) {
            (false, true) => "idle",
            (false, false) => "holding",
            (true, true) => "typing",
            (true, false) => "typing-holding",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        Vec::new()
    }
}

const INPUT_TABLE: &[Transition] = table! {
    "holding", "compose" => "holding" ["deliver"];
    "holding", "focus" => "holding";
    "holding", "focus" => "holding" ["grab"];
    "holding", "focus" => "idle" ["grab"];
    "holding", "focus" => "typing" ["grab"];
    "holding", "focus" => "typing-holding";
    "holding", "focus" => "typing-holding" ["grab"];
    "holding", "focus-lost" => "idle" ["grab"];
    "holding", "focus-lost" => "idle" ["grab", "released"];
    "holding", "focus-lost" => "idle" ["released"];
    "holding", "grab" => "holding" ["grab"];
    "holding", "grab" => "idle" ["grab"];
    "holding", "speed-keys" => "holding";
    "holding", "key-down" => "holding" ["deliver"];
    "holding", "key-down" => "holding" ["shortcut"];
    "holding", "key-down" => "typing-holding" ["grab", "shortcut"];
    "holding", "key-down" => "typing-holding" ["shortcut"];
    "holding", "key-repeat" => "holding" ["deliver"];
    "holding", "key-up" => "holding" ["deliver"];
    "holding", "key-up" => "holding";
    "holding", "key-up" => "idle" ["deliver"];
    "holding", "key-up" => "idle";
    "holding", "paste" => "holding" ["deliver"];
    "holding", "pointer-down" => "holding" ["deliver"];
    "holding", "pointer-move" => "holding" ["deliver"];
    "holding", "pointer-up" => "holding" ["deliver"];
    "holding", "pointer-up" => "idle" ["deliver"];
    "holding", "pointer-cancel" => "holding" ["released"];
    "holding", "pointer-cancel" => "idle" ["released"];
    "holding", "text" => "holding" ["deliver"];
    "holding", "wheel" => "holding" ["deliver"];
    "idle", "compose" => "idle" ["deliver"];
    "idle", "focus" => "idle";
    "idle", "focus" => "typing";
    "idle", "grab" => "holding" ["grab"];
    "idle", "speed-keys" => "idle";
    "idle", "key-down" => "holding" ["deliver"];
    "idle", "key-down" => "holding" ["shortcut"];
    "idle", "key-down" => "typing-holding" ["shortcut"];
    "idle", "paste" => "idle" ["deliver"];
    "idle", "pointer-down" => "holding" ["deliver"];
    "idle", "pointer-move" => "idle" ["deliver"];
    "idle", "text" => "idle" ["deliver"];
    "idle", "wheel" => "idle" ["deliver"];
    "typing", "compose" => "typing" ["deliver"];
    "typing", "focus" => "idle";
    "typing", "focus" => "typing";
    "typing", "key-down" => "typing-holding" ["deliver"];
    "typing", "key-down" => "typing-holding" ["shortcut"];
    "typing", "paste" => "typing" ["deliver"];
    "typing", "speed-keys" => "typing";
    "typing", "pointer-down" => "typing-holding" ["deliver"];
    "typing", "pointer-move" => "typing" ["deliver"];
    "typing", "text" => "typing" ["deliver"];
    "typing", "wheel" => "typing" ["deliver"];
    "typing-holding", "compose" => "typing-holding" ["deliver"];
    "typing-holding", "focus" => "holding";
    "typing-holding", "focus" => "typing-holding";
    "typing-holding", "focus-lost" => "typing" ["released"];
    "typing-holding", "key-down" => "typing-holding" ["deliver"];
    "typing-holding", "key-down" => "typing-holding" ["shortcut"];
    "typing-holding", "key-repeat" => "typing-holding" ["deliver"];
    "typing-holding", "key-up" => "typing" ["deliver"];
    "typing-holding", "key-up" => "typing";
    "typing-holding", "key-up" => "typing-holding" ["deliver"];
    "typing-holding", "key-up" => "typing-holding";
    "typing-holding", "paste" => "typing-holding" ["deliver"];
    "typing-holding", "speed-keys" => "typing-holding";
    "typing-holding", "pointer-down" => "typing-holding" ["deliver"];
    "typing-holding", "pointer-move" => "typing-holding" ["deliver"];
    "typing-holding", "pointer-up" => "typing" ["deliver"];
    "typing-holding", "pointer-up" => "typing-holding" ["deliver"];
    "typing-holding", "pointer-cancel" => "typing" ["released"];
    "typing-holding", "pointer-cancel" => "typing-holding" ["released"];
    "typing-holding", "text" => "typing-holding" ["deliver"];
    "typing-holding", "wheel" => "typing-holding" ["deliver"];
};
