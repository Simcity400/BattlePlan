use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::input::Mods;
use crate::machine::Refusal;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Key {
    Char(char),
    F(u8),
    Escape,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Insert,
    Delete,
    Enter,
    Tab,
    Backspace,
    NumPlus,
    NumMinus,
    Menu,
    Other(u32),
}

const NAMED: [(Key, &str, &str); 18] = [
    (Key::Escape, "Esc", "Esc"),
    (Key::Up, "Up", "↑"),
    (Key::Down, "Down", "↓"),
    (Key::Left, "Left", "←"),
    (Key::Right, "Right", "→"),
    (Key::PageUp, "PgUp", "PgUp"),
    (Key::PageDown, "PgDn", "PgDn"),
    (Key::Home, "Home", "Home"),
    (Key::End, "End", "End"),
    (Key::Insert, "Ins", "Ins"),
    (Key::Delete, "Del", "Del"),
    (Key::Enter, "Enter", "Enter"),
    (Key::Tab, "Tab", "Tab"),
    (Key::Backspace, "Backspace", "Backspace"),
    (Key::NumPlus, "Num +", "Num +"),
    (Key::NumMinus, "Num -", "Num −"),
    (Key::Menu, "Menu", "Menu"),
    (Key::Char(' '), "Space", "Space"),
];

impl Key {
    pub(crate) fn modifier_free(self) -> bool {
        matches!(self, Key::Char(ch) if !ch.is_ascii_alphanumeric() && ch != ' ')
    }

    pub fn name(self) -> String {
        if let Some((_, name, _)) = NAMED.iter().find(|(key, ..)| *key == self) {
            return (*name).to_owned();
        }
        match self {
            Key::Char(ch) => ch.to_ascii_uppercase().to_string(),
            Key::F(n) => format!("F{n}"),
            Key::Other(code) => format!("Key {code}"),
            _ => String::new(),
        }
    }

    pub fn cap(self) -> String {
        if let Some((_, _, cap)) = NAMED.iter().find(|(key, ..)| *key == self) {
            return (*cap).to_owned();
        }
        match self {
            Key::Char('-') => "−".to_owned(),
            other => other.name(),
        }
    }

    fn parse(text: &str) -> Option<Key> {
        if let Some((key, ..)) = NAMED.iter().find(|(_, name, cap)| text.eq_ignore_ascii_case(name) || text == *cap) {
            return Some(*key);
        }
        if let Some(number) = text.strip_prefix(['F', 'f']).and_then(|rest| rest.parse::<u8>().ok()).filter(|n| (1..=24).contains(n)) {
            return Some(Key::F(number));
        }
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (Some('−'), None) => Some(Key::Char('-')),
            (Some('='), None) => Some(Key::Char('+')),
            (Some(ch), None) if ch.is_ascii_graphic() => Some(Key::Char(ch.to_ascii_lowercase())),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

impl Chord {
    pub const fn key(key: Key) -> Chord {
        Chord { ctrl: false, shift: false, alt: false, key }
    }

    pub const fn ctrl(key: Key) -> Chord {
        Chord { ctrl: true, shift: false, alt: false, key }
    }

    pub fn of(key: Key, mods: Mods) -> Option<Chord> {
        if mods.logo {
            return None;
        }
        Some(Chord { ctrl: mods.ctrl, shift: mods.shift && !key.modifier_free(), alt: mods.alt, key })
    }

    pub fn parts(self) -> Vec<String> {
        let mut parts: Vec<String> = [(self.ctrl, "Ctrl"), (self.shift, "Shift"), (self.alt, "Alt")].into_iter().filter(|(on, _)| *on).map(|(_, name)| name.to_owned()).collect();
        parts.push(self.key.cap());
        parts
    }

    pub(crate) fn search_names(self) -> Vec<String> {
        let mut names: Vec<String> = [(self.ctrl, "ctrl"), (self.shift, "shift"), (self.alt, "alt")].into_iter().filter(|(on, _)| *on).map(|(_, name)| name.to_owned()).collect();
        names.push(self.key.name().to_lowercase());
        names.push(self.key.cap().to_lowercase());
        names
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [(self.ctrl, "Ctrl+"), (self.shift, "Shift+"), (self.alt, "Alt+")] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(&self.key.name())
    }
}

impl FromStr for Chord {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Chord, Refusal> {
        let mut chord = Chord::key(Key::Other(0));
        let mut rest = text.trim();
        loop {
            let lower = rest.to_ascii_lowercase();
            let Some((flag, len)) = [("ctrl+", 5), ("shift+", 6), ("alt+", 4)].into_iter().find(|(prefix, _)| lower.starts_with(prefix)) else { break };
            match flag {
                "ctrl+" => chord.ctrl = true,
                "shift+" => chord.shift = true,
                _ => chord.alt = true,
            }
            rest = &rest[len..];
        }
        chord.key = Key::parse(rest).ok_or_else(|| Refusal(format!("“{text}” isn’t a key BattlePlan knows.")))?;
        chord.shift &= !chord.key.modifier_free();
        Ok(chord)
    }
}

impl Serialize for Chord {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Chord {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(|refused: Refusal| serde::de::Error::custom(refused.0))
    }
}

pub fn chord_text(chords: &[Chord]) -> String {
    chords.iter().map(Chord::to_string).collect::<Vec<_>>().join(", ")
}

pub const RENAME_KEY: Chord = Chord::key(Key::F(2));
pub(crate) const BACK_KEY: Chord = Chord::key(Key::Escape);

pub fn expand_key(keymap: &Keymap, restore: bool) -> Option<Chord> {
    if restore { Some(BACK_KEY) } else { keymap.first(Action::Expand) }
}

pub(crate) const ESC_KEPT: &str = "Esc Is Kept For Going Back";
pub(crate) const TAB_KEPT: &str = "Tab Is Kept For Moving Focus";
pub(crate) const ENTER_KEPT: &str = "Enter Is Kept For Controls";
pub(crate) const WINDOWS_KEY: &str = "The Windows Key Belongs To Windows";
pub(crate) const WINDOWS_KEEPS: &str = "Windows Keeps This Key";
pub(crate) const MENUS_KEEP: &str = "Kept For Menus";

pub fn refused(key: Key, mods: Mods) -> Option<&'static str> {
    if mods.logo {
        return Some(WINDOWS_KEY);
    }
    let plain = !mods.ctrl && !mods.alt;
    match key {
        Key::Escape if plain && !mods.shift => Some(ESC_KEPT),
        Key::Escape if mods.ctrl && !mods.alt => Some(WINDOWS_KEEPS),
        Key::Tab if plain => Some(TAB_KEPT),
        Key::Tab if mods.alt => Some(WINDOWS_KEEPS),
        Key::Enter if plain && !mods.shift => Some(ENTER_KEPT),
        Key::F(4) if mods.alt => Some(WINDOWS_KEEPS),
        Key::Delete if mods.ctrl && mods.alt => Some(WINDOWS_KEEPS),
        Key::F(10) if mods.shift && plain => Some(MENUS_KEEP),
        Key::Menu => Some(MENUS_KEEP),
        _ => None,
    }
}

fn refused_chord(chord: Chord) -> Option<&'static str> {
    refused(chord.key, Mods { ctrl: chord.ctrl, shift: chord.shift, alt: chord.alt, logo: false })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    App,
    Playback,
    Map,
    Cameras,
    Walk,
    Fly,
}

impl Scope {
    pub fn meets(self, other: Scope) -> bool {
        use Scope::{App, Cameras, Map, Playback};
        match (self, other) {
            (App | Cameras, _) | (_, App | Cameras) => true,
            (Playback, Playback | Map) | (Map, Playback) => true,
            (a, b) => a == b,
        }
    }

    fn rank(self) -> u8 {
        match self {
            Scope::App => 0,
            Scope::Walk | Scope::Fly => 1,
            Scope::Playback => 2,
            Scope::Cameras => 3,
            Scope::Map => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    App,
    Playback,
    Map,
    MapModes,
    Walk,
    Fly,
}

impl Section {
    pub const ALL: [Section; 6] = [Section::App, Section::Playback, Section::Map, Section::MapModes, Section::Walk, Section::Fly];

    pub fn label(self) -> &'static str {
        match self {
            Section::App => "App",
            Section::Playback => "Playback",
            Section::Map => "Map",
            Section::MapModes => "Map Modes",
            Section::Walk => "Walk",
            Section::Fly => "Fly",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameKey {
    Keybind(&'static str),
    Button(&'static str),
    Slot(u8),
    Minimap,
    Zoom { into: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Ours(&'static [Chord]),
    Game(GameKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    Sidebar,
    Search,
    FullScreen,
    Expand,
    PageNext,
    PagePrevious,
    Diagnostics,
    InterfaceLarger,
    InterfaceSmaller,
    InterfaceReset,
    Play,
    SpeedUp,
    SpeedDown,
    Speed(u8),
    PanUp,
    PanDown,
    PanLeft,
    PanRight,
    ZoomIn,
    ZoomOut,
    Find,
    Minimap,
    AllModes,
    DayNight,
    PlayerCounters,
    CounterColours,
    AlliedPlans,
    Fog,
    Radar,
    Slot(u8),
    CameraNext,
    WalkForward,
    WalkBack,
    WalkLeft,
    WalkRight,
    WalkJump,
    WalkGrow,
    WalkShrink,
    WalkResetSize,
    WalkPerson,
    FlyThrottleUp,
    FlyThrottleDown,
    FlyTurnLeft,
    FlyTurnRight,
    FlyClimb,
    FlyDive,
    FlyFreeLook,
    FlyView,
}

pub const MAP_SLOTS: u8 = 11;

const fn c(ch: char) -> Chord {
    Chord::key(Key::Char(ch))
}

pub const ACTIONS: [Action; 62] = [
    Action::Sidebar,
    Action::Search,
    Action::FullScreen,
    Action::Expand,
    Action::PageNext,
    Action::PagePrevious,
    Action::Diagnostics,
    Action::InterfaceLarger,
    Action::InterfaceSmaller,
    Action::InterfaceReset,
    Action::Play,
    Action::SpeedUp,
    Action::SpeedDown,
    Action::Speed(1),
    Action::Speed(2),
    Action::Speed(3),
    Action::Speed(4),
    Action::Speed(5),
    Action::PanUp,
    Action::PanDown,
    Action::PanLeft,
    Action::PanRight,
    Action::ZoomIn,
    Action::ZoomOut,
    Action::Find,
    Action::Minimap,
    Action::AllModes,
    Action::DayNight,
    Action::PlayerCounters,
    Action::CounterColours,
    Action::AlliedPlans,
    Action::Fog,
    Action::Radar,
    Action::Slot(1),
    Action::Slot(2),
    Action::Slot(3),
    Action::Slot(4),
    Action::Slot(5),
    Action::Slot(6),
    Action::Slot(7),
    Action::Slot(8),
    Action::Slot(9),
    Action::Slot(10),
    Action::Slot(11),
    Action::CameraNext,
    Action::WalkForward,
    Action::WalkBack,
    Action::WalkLeft,
    Action::WalkRight,
    Action::WalkJump,
    Action::WalkGrow,
    Action::WalkShrink,
    Action::WalkResetSize,
    Action::WalkPerson,
    Action::FlyThrottleUp,
    Action::FlyThrottleDown,
    Action::FlyTurnLeft,
    Action::FlyTurnRight,
    Action::FlyClimb,
    Action::FlyDive,
    Action::FlyFreeLook,
    Action::FlyView,
];

const SLOT_IDS: [&str; MAP_SLOTS as usize] = ["map.slot-1", "map.slot-2", "map.slot-3", "map.slot-4", "map.slot-5", "map.slot-6", "map.slot-7", "map.slot-8", "map.slot-9", "map.slot-10", "map.slot-11"];
const SLOT_LABELS: [&str; MAP_SLOTS as usize] = ["Map Mode Slot 1", "Map Mode Slot 2", "Map Mode Slot 3", "Map Mode Slot 4", "Map Mode Slot 5", "Map Mode Slot 6", "Map Mode Slot 7", "Map Mode Slot 8", "Map Mode Slot 9", "Map Mode Slot 10", "Map Mode Slot 11"];
const SPEED_IDS: [&str; 5] = ["playback.level-1", "playback.level-2", "playback.level-3", "playback.level-4", "playback.level-5"];
const SPEED_LABELS: [&str; 5] = ["Speed 1", "Speed 2", "Speed 3", "Speed 4", "Speed 5"];
const SPEED_KEYS: [[Chord; 1]; 5] = [[c('1')], [c('2')], [c('3')], [c('4')], [c('5')]];

impl Action {
    pub fn id(self) -> &'static str {
        match self {
            Action::Sidebar => "app.sidebar",
            Action::Search => "app.search",
            Action::FullScreen => "app.full-screen",
            Action::Expand => "widget.expand",
            Action::PageNext => "app.page-next",
            Action::PagePrevious => "app.page-previous",
            Action::Diagnostics => "app.diagnostics",
            Action::InterfaceLarger => "app.interface-larger",
            Action::InterfaceSmaller => "app.interface-smaller",
            Action::InterfaceReset => "app.interface-reset",
            Action::Play => "playback.play",
            Action::SpeedUp => "playback.up",
            Action::SpeedDown => "playback.down",
            Action::Speed(n) => SPEED_IDS.get(usize::from(n).wrapping_sub(1)).copied().unwrap_or(""),
            Action::PanUp => "map.pan-up",
            Action::PanDown => "map.pan-down",
            Action::PanLeft => "map.pan-left",
            Action::PanRight => "map.pan-right",
            Action::ZoomIn => "map.zoom-in",
            Action::ZoomOut => "map.zoom-out",
            Action::Find => "map.find",
            Action::Minimap => "map.minimap",
            Action::AllModes => "map.all-modes",
            Action::DayNight => "map.day-night",
            Action::PlayerCounters => "map.player-counters",
            Action::CounterColours => "map.counter-colours",
            Action::AlliedPlans => "map.allied-plans",
            Action::Fog => "map.fog",
            Action::Radar => "map.radar",
            Action::Slot(n) => SLOT_IDS.get(usize::from(n).wrapping_sub(1)).copied().unwrap_or(""),
            Action::CameraNext => "camera.next",
            Action::WalkForward => "walk.forward",
            Action::WalkBack => "walk.back",
            Action::WalkLeft => "walk.left",
            Action::WalkRight => "walk.right",
            Action::WalkJump => "walk.jump",
            Action::WalkGrow => "walk.grow",
            Action::WalkShrink => "walk.shrink",
            Action::WalkResetSize => "walk.reset-size",
            Action::WalkPerson => "walk.person",
            Action::FlyThrottleUp => "fly.throttle-up",
            Action::FlyThrottleDown => "fly.throttle-down",
            Action::FlyTurnLeft => "fly.turn-left",
            Action::FlyTurnRight => "fly.turn-right",
            Action::FlyClimb => "fly.climb",
            Action::FlyDive => "fly.dive",
            Action::FlyFreeLook => "fly.free-look",
            Action::FlyView => "fly.view",
        }
    }

    pub fn from_id(id: &str) -> Option<Action> {
        ACTIONS.into_iter().find(|action| action.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::Sidebar => "Toggle Sidebar",
            Action::Search => "Search",
            Action::FullScreen => "Full Screen",
            Action::Expand => "Expand Widget",
            Action::PageNext => "Next Page",
            Action::PagePrevious => "Previous Page",
            Action::Diagnostics => "Diagnostics",
            Action::InterfaceLarger => "Larger Interface",
            Action::InterfaceSmaller => "Smaller Interface",
            Action::InterfaceReset => "Reset Interface Scale",
            Action::Play => "Play Or Pause",
            Action::SpeedUp => "Speed Up",
            Action::SpeedDown => "Speed Down",
            Action::Speed(n) => SPEED_LABELS.get(usize::from(n).wrapping_sub(1)).copied().unwrap_or(""),
            Action::PanUp => "Pan Up",
            Action::PanDown => "Pan Down",
            Action::PanLeft => "Pan Left",
            Action::PanRight => "Pan Right",
            Action::ZoomIn => "Zoom In",
            Action::ZoomOut => "Zoom Out",
            Action::Find => "Find",
            Action::Minimap => "Minimap",
            Action::AllModes => "All Map Modes",
            Action::DayNight => "Day And Night",
            Action::PlayerCounters => "Player Counters Only",
            Action::CounterColours => "Counter Colours",
            Action::AlliedPlans => "Allied Plans",
            Action::Fog => "Fog Of War",
            Action::Radar => "Radar",
            Action::Slot(n) => SLOT_LABELS.get(usize::from(n).wrapping_sub(1)).copied().unwrap_or(""),
            Action::CameraNext => "Switch Camera",
            Action::WalkForward => "Forward",
            Action::WalkBack => "Back",
            Action::WalkLeft => "Left",
            Action::WalkRight => "Right",
            Action::WalkJump => "Jump · Twice To Fly",
            Action::WalkGrow => "Grow",
            Action::WalkShrink => "Shrink",
            Action::WalkResetSize => "Reset Size",
            Action::WalkPerson => "First Or Third Person",
            Action::FlyThrottleUp => "Throttle Up",
            Action::FlyThrottleDown => "Throttle Down",
            Action::FlyTurnLeft => "Turn Left",
            Action::FlyTurnRight => "Turn Right",
            Action::FlyClimb => "Climb",
            Action::FlyDive => "Dive",
            Action::FlyFreeLook => "Center Camera",
            Action::FlyView => "Chase Or Nose View",
        }
    }

    pub fn section(self) -> Section {
        match self {
            Action::Sidebar | Action::Search | Action::FullScreen | Action::Expand | Action::PageNext | Action::PagePrevious | Action::Diagnostics | Action::InterfaceLarger | Action::InterfaceSmaller | Action::InterfaceReset => Section::App,
            Action::Play | Action::SpeedUp | Action::SpeedDown | Action::Speed(_) => Section::Playback,
            Action::Slot(_) => Section::MapModes,
            Action::CameraNext | Action::WalkForward | Action::WalkBack | Action::WalkLeft | Action::WalkRight | Action::WalkJump | Action::WalkGrow | Action::WalkShrink | Action::WalkResetSize | Action::WalkPerson => Section::Walk,
            Action::FlyThrottleUp | Action::FlyThrottleDown | Action::FlyTurnLeft | Action::FlyTurnRight | Action::FlyClimb | Action::FlyDive | Action::FlyFreeLook | Action::FlyView => Section::Fly,
            _ => Section::Map,
        }
    }

    pub fn scope(self) -> Scope {
        match self.section() {
            Section::App => Scope::App,
            Section::Playback => Scope::Playback,
            Section::Map | Section::MapModes => Scope::Map,
            Section::Walk if self == Action::CameraNext => Scope::Cameras,
            Section::Walk => Scope::Walk,
            Section::Fly => Scope::Fly,
        }
    }

    pub fn source(self) -> Source {
        const CTRL_B: [Chord; 1] = [Chord::ctrl(Key::Char('b'))];
        const SLASH: [Chord; 1] = [c('/')];
        const F11: [Chord; 1] = [Chord::key(Key::F(11))];
        const CTRL_ENTER: [Chord; 1] = [Chord::ctrl(Key::Enter)];
        const CTRL_PAGE_DOWN: [Chord; 1] = [Chord::ctrl(Key::PageDown)];
        const CTRL_PAGE_UP: [Chord; 1] = [Chord::ctrl(Key::PageUp)];
        const CTRL_F3: [Chord; 1] = [Chord::ctrl(Key::F(3))];
        const SPACE: [Chord; 1] = [c(' ')];
        const PLUS: [Chord; 2] = [c('+'), Chord::key(Key::NumPlus)];
        const MINUS: [Chord; 2] = [c('-'), Chord::key(Key::NumMinus)];
        const F12: [Chord; 1] = [Chord::key(Key::F(12))];
        const CTRL_PLUS: [Chord; 2] = [Chord::ctrl(Key::Char('+')), Chord::ctrl(Key::NumPlus)];
        const CTRL_MINUS: [Chord; 2] = [Chord::ctrl(Key::Char('-')), Chord::ctrl(Key::NumMinus)];
        const CTRL_ZERO: [Chord; 1] = [Chord::ctrl(Key::Char('0'))];
        const W: [Chord; 1] = [c('w')];
        const S: [Chord; 1] = [c('s')];
        const A: [Chord; 1] = [c('a')];
        const D: [Chord; 1] = [c('d')];
        const A_LEFT: [Chord; 2] = [c('a'), Chord::key(Key::Left)];
        const D_RIGHT: [Chord; 2] = [c('d'), Chord::key(Key::Right)];
        const Q: [Chord; 1] = [c('q')];
        const E: [Chord; 1] = [c('e')];
        const W_UP: [Chord; 2] = [c('w'), Chord::key(Key::Up)];
        const S_DOWN: [Chord; 2] = [c('s'), Chord::key(Key::Down)];
        const GROW: [Chord; 1] = [c('q')];
        const SHRINK: [Chord; 1] = [c('e')];
        const ZERO: [Chord; 1] = [c('0')];
        const V: [Chord; 1] = [c('v')];
        const C: [Chord; 1] = [c('c')];
        match self {
            Action::Sidebar => Source::Ours(&CTRL_B),
            Action::Search => Source::Ours(&SLASH),
            Action::FullScreen => Source::Ours(&F11),
            Action::Expand => Source::Ours(&CTRL_ENTER),
            Action::PageNext => Source::Ours(&CTRL_PAGE_DOWN),
            Action::PagePrevious => Source::Ours(&CTRL_PAGE_UP),
            Action::Diagnostics => Source::Ours(&CTRL_F3),
            Action::InterfaceLarger => Source::Ours(&CTRL_PLUS),
            Action::InterfaceSmaller => Source::Ours(&CTRL_MINUS),
            Action::InterfaceReset => Source::Ours(&CTRL_ZERO),
            Action::Play | Action::WalkJump => Source::Ours(&SPACE),
            Action::SpeedUp => Source::Ours(&PLUS),
            Action::SpeedDown => Source::Ours(&MINUS),
            Action::Speed(n) => Source::Ours(SPEED_KEYS.get(usize::from(n).wrapping_sub(1)).map_or(&[], |keys| keys.as_slice())),
            Action::PanUp => Source::Game(GameKey::Keybind("camera_pan_up")),
            Action::PanDown => Source::Game(GameKey::Keybind("camera_pan_down")),
            Action::PanLeft => Source::Game(GameKey::Keybind("camera_pan_left")),
            Action::PanRight => Source::Game(GameKey::Keybind("camera_pan_right")),
            Action::ZoomIn => Source::Game(GameKey::Zoom { into: true }),
            Action::ZoomOut => Source::Game(GameKey::Zoom { into: false }),
            Action::Find => Source::Game(GameKey::Button("open_find_view_button")),
            Action::Minimap => Source::Game(GameKey::Minimap),
            Action::AllModes => Source::Game(GameKey::Button("mapmodes_all")),
            Action::DayNight => Source::Game(GameKey::Button("day_night_toggle")),
            Action::PlayerCounters => Source::Game(GameKey::Button("player_counters_toggle")),
            Action::CounterColours => Source::Game(GameKey::Button("button_counters_color_mode")),
            Action::AlliedPlans => Source::Game(GameKey::Button("button_allied_plans")),
            Action::Fog => Source::Game(GameKey::Button("button_fog")),
            Action::Radar => Source::Game(GameKey::Button("button_radar")),
            Action::Slot(n) => Source::Game(GameKey::Slot(n)),
            Action::CameraNext => Source::Ours(&F12),
            Action::WalkForward => Source::Ours(&W),
            Action::WalkBack => Source::Ours(&S),
            Action::FlyThrottleUp => Source::Ours(&E),
            Action::FlyThrottleDown => Source::Ours(&Q),
            Action::WalkLeft => Source::Ours(&A),
            Action::WalkRight => Source::Ours(&D),
            Action::FlyTurnLeft => Source::Ours(&A_LEFT),
            Action::FlyTurnRight => Source::Ours(&D_RIGHT),
            Action::FlyClimb => Source::Ours(&W_UP),
            Action::FlyDive => Source::Ours(&S_DOWN),
            Action::WalkGrow => Source::Ours(&GROW),
            Action::WalkShrink => Source::Ours(&SHRINK),
            Action::WalkResetSize => Source::Ours(&ZERO),
            Action::WalkPerson | Action::FlyView => Source::Ours(&V),
            Action::FlyFreeLook => Source::Ours(&C),
        }
    }

    pub fn from_game(self) -> bool {
        matches!(self.source(), Source::Game(_))
    }
}

pub const MOST_CHORDS: usize = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bound {
    Keys(Vec<Chord>),
    NotRead(String),
}

impl Bound {
    pub fn chords(&self) -> &[Chord] {
        match self {
            Bound::Keys(chords) => chords,
            Bound::NotRead(_) => &[],
        }
    }
}

static NO_KEYS: Bound = Bound::Keys(Vec::new());

pub type GameDefaults = BTreeMap<Action, Bound>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameKeys {
    pub defaults: GameDefaults,
    pub modes: BTreeMap<u8, String>,
}

pub(crate) const NO_GAME_KEYS: &str = "The Game’s Keys Aren’t Read Yet";

pub fn not_read(file: &str, text: &str) -> String {
    format!("Couldn’t Read “{text}” From {file}")
}

pub fn game_chords(file: &str, texts: &[&str]) -> Bound {
    let mut chords = Vec::new();
    for text in texts.iter().map(|text| text.trim()).filter(|text| !text.is_empty()) {
        match from_game(text) {
            Some(chord) if !chords.contains(&chord) => chords.push(chord),
            Some(_) => {}
            None => return Bound::NotRead(not_read(file, text)),
        }
    }
    chords.truncate(MOST_CHORDS);
    Bound::Keys(chords)
}

const GAME_NAMES: [(&str, Key); 22] = [
    ("UP", Key::Up),
    ("DOWN", Key::Down),
    ("LEFT", Key::Left),
    ("RIGHT", Key::Right),
    ("PRIOR", Key::PageUp),
    ("NEXT", Key::PageDown),
    ("PAGEUP", Key::PageUp),
    ("PAGEDOWN", Key::PageDown),
    ("HOME", Key::Home),
    ("END", Key::End),
    ("INSERT", Key::Insert),
    ("DELETE", Key::Delete),
    ("RETURN", Key::Enter),
    ("TAB", Key::Tab),
    ("BACK", Key::Backspace),
    ("ESCAPE", Key::Escape),
    ("SPACE", Key::Char(' ')),
    ("COMMA", Key::Char(',')),
    ("PERIOD", Key::Char('.')),
    ("KP_PLUS", Key::NumPlus),
    ("KP_MINUS", Key::NumMinus),
    ("SLASH", Key::Char('/')),
];

pub fn from_game(text: &str) -> Option<Chord> {
    let mut chord = Chord::key(Key::Other(0));
    let mut key = None;
    for part in text.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => chord.ctrl = true,
            "shift" => chord.shift = true,
            "alt" => chord.alt = true,
            _ if key.is_some() => return None,
            _ => key = Some(game_key(part)?),
        }
    }
    chord.key = key?;
    chord.shift &= !chord.key.modifier_free();
    Some(chord)
}

fn game_key(part: &str) -> Option<Key> {
    if let Some((_, key)) = GAME_NAMES.iter().find(|(name, _)| part.eq_ignore_ascii_case(name)) {
        return Some(*key);
    }
    if let Some(number) = part.strip_prefix(['F', 'f']).and_then(|rest| rest.parse::<u8>().ok()).filter(|n| (1..=24).contains(n)) {
        return Some(Key::F(number));
    }
    let mut chars = part.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) if ch.is_ascii_alphanumeric() || ",./-;'[]\\`".contains(ch) => Some(Key::Char(ch.to_ascii_lowercase())),
        (Some('+' | '='), None) => Some(Key::Char('+')),
        _ => None,
    }
}

pub fn game_text(chord: Chord) -> String {
    let mut parts: Vec<String> = [(chord.ctrl, "ctrl"), (chord.shift, "shift"), (chord.alt, "alt")].into_iter().filter(|(on, _)| *on).map(|(_, name)| name.to_owned()).collect();
    let key = match chord.key {
        Key::F(n) => format!("F{n}"),
        Key::Char(' ') => "SPACE".to_owned(),
        Key::Char(',') => "COMMA".to_owned(),
        Key::Char('.') => "PERIOD".to_owned(),
        Key::Char(ch) => ch.to_string(),
        other => GAME_NAMES.iter().find(|(_, key)| *key == other).map_or_else(|| other.name(), |(name, _)| (*name).to_owned()),
    };
    parts.push(key);
    parts.join("+")
}

pub type Overrides = BTreeMap<String, Vec<Chord>>;

pub(crate) fn overrides_check(overrides: &Overrides) -> Result<(), Refusal> {
    for (id, chords) in overrides {
        let action = Action::from_id(id).ok_or_else(|| Refusal(format!("Key Bindings: “{id}” isn’t an action this BattlePlan knows.")))?;
        if chords.len() > MOST_CHORDS {
            return Err(Refusal(format!("Key Bindings: {} holds at most two keys.", action.label())));
        }
        if let Some(why) = chords.iter().find_map(|chord| refused_chord(*chord)) {
            return Err(Refusal(format!("Key Bindings: {}: {why}.", action.label())));
        }
    }
    let keymap = Keymap::resolve(overrides, &GameDefaults::new());
    if let Some((one, other, chord)) = keymap.conflicts().into_iter().next() {
        return Err(Refusal(format!("Key Bindings: {chord} is on both {} and {}.", one.label(), other.label())));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    defaults: BTreeMap<Action, Bound>,
    bound: BTreeMap<Action, Bound>,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap::resolve(&Overrides::new(), &GameDefaults::new())
    }
}

pub(crate) fn default_of(action: Action, game: &GameDefaults) -> Bound {
    match action.source() {
        Source::Ours(chords) => Bound::Keys(chords.to_vec()),
        Source::Game(GameKey::Zoom { into }) => Bound::Keys(vec![Chord::key(if into { Key::PageUp } else { Key::PageDown })]),
        Source::Game(_) => game.get(&action).cloned().unwrap_or_else(|| Bound::NotRead(NO_GAME_KEYS.to_owned())),
    }
}

impl Keymap {
    pub fn resolve(overrides: &Overrides, game: &GameDefaults) -> Keymap {
        let mut defaults = BTreeMap::new();
        let mut bound = BTreeMap::new();
        for action in ACTIONS {
            let default = default_of(action, game);
            let shown = overrides.get(action.id()).map_or_else(|| default.clone(), |chords| Bound::Keys(chords.clone()));
            defaults.insert(action, default);
            bound.insert(action, shown);
        }
        Keymap { defaults, bound }
    }

    pub fn bound(&self, action: Action) -> &Bound {
        self.bound.get(&action).unwrap_or(&NO_KEYS)
    }

    pub fn chords(&self, action: Action) -> &[Chord] {
        self.bound(action).chords()
    }

    pub fn first(&self, action: Action) -> Option<Chord> {
        self.chords(action).first().copied()
    }

    pub fn defaulted(&self, action: Action) -> &Bound {
        self.defaults.get(&action).unwrap_or(&NO_KEYS)
    }

    pub fn changed(&self, action: Action) -> bool {
        self.bound(action) != self.defaulted(action)
    }

    pub fn action(&self, scopes: &[Scope], chord: Chord) -> Option<Action> {
        ACTIONS.into_iter().filter(|action| scopes.contains(&action.scope()) && self.chords(*action).contains(&chord)).min_by_key(|action| action.scope().rank())
    }

    pub fn holder(&self, of: Action, chord: Chord) -> Option<Action> {
        ACTIONS.into_iter().find(|other| *other != of && other.scope().meets(of.scope()) && self.chords(*other).contains(&chord))
    }

    pub fn conflicts(&self) -> Vec<(Action, Action, Chord)> {
        let mut out = Vec::new();
        for (at, one) in ACTIONS.iter().enumerate() {
            for other in &ACTIONS[at + 1..] {
                if !one.scope().meets(other.scope()) {
                    continue;
                }
                if let Some(chord) = self.chords(*one).iter().find(|chord| self.chords(*other).contains(chord)) {
                    out.push((*one, *other, *chord));
                }
            }
        }
        out
    }

    pub fn outside(&self, action: Action) -> Option<(Action, Chord)> {
        self.conflicts().into_iter().find_map(|(one, other, chord)| match (one == action, other == action) {
            (true, _) => Some((other, chord)),
            (_, true) => Some((one, chord)),
            _ => None,
        })
    }

    pub fn winner(one: Action, other: Action) -> Action {
        if other.scope().rank() < one.scope().rank() { other } else { one }
    }

    pub fn changed_count(&self) -> usize {
        ACTIONS.into_iter().filter(|action| self.changed(*action)).count()
    }
}

pub fn set(overrides: &Overrides, game: &GameDefaults, action: Action, chords: Vec<Chord>) -> Overrides {
    let mut next = overrides.clone();
    if default_of(action, game) == Bound::Keys(chords.clone()) {
        next.remove(action.id());
    } else {
        next.insert(action.id().to_owned(), chords);
    }
    next
}

pub fn reset(overrides: &Overrides, action: Action) -> Overrides {
    let mut next = overrides.clone();
    next.remove(action.id());
    next
}

pub fn moved(overrides: &Overrides, game: &GameDefaults, keymap: &Keymap, to: Action, chords: Vec<Chord>, from: Action, chord: Chord) -> Overrides {
    let left: Vec<Chord> = keymap.chords(from).iter().copied().filter(|held| *held != chord).collect();
    set(&set(overrides, game, from, left), game, to, chords)
}

pub fn matches(action: Action, query: &str, keymap: &Keymap) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    action.label().to_lowercase().contains(&query) || keymap.chords(action).iter().any(|chord| chord_matches(*chord, &query))
}

pub(crate) fn chord_matches(chord: Chord, query: &str) -> bool {
    let wanted: Vec<&str> = query.split(['+', ' ']).map(str::trim).filter(|part| !part.is_empty()).collect();
    if wanted.is_empty() {
        return false;
    }
    let names = chord.search_names();
    if wanted.len() == 1 && wanted[0] == "num" {
        return matches!(chord.key, Key::NumPlus | Key::NumMinus);
    }
    wanted.iter().all(|part| names.iter().any(|name| name == part || name.replace(' ', "") == *part))
}

pub fn matched_part(chord: Chord, query: &str) -> Vec<bool> {
    let wanted: Vec<String> = query.to_lowercase().split(['+', ' ']).map(str::trim).filter(|part| !part.is_empty()).map(str::to_owned).collect();
    let whole = chord_matches(chord, &query.to_lowercase());
    let mods = [(chord.ctrl, "ctrl"), (chord.shift, "shift"), (chord.alt, "alt")];
    let mut out: Vec<bool> = mods.iter().filter(|(on, _)| *on).map(|(_, name)| whole && wanted.iter().any(|part| part == name)).collect();
    let key_names = [chord.key.name().to_lowercase(), chord.key.cap().to_lowercase()];
    out.push(whole && wanted.iter().any(|part| key_names.iter().any(|name| name == part || name.replace(' ', "") == *part || (part == "num" && matches!(chord.key, Key::NumPlus | Key::NumMinus)))));
    out
}
