use eframe::egui;
use std::collections::{BTreeMap, BTreeSet};

pub const NUM_PLUS: egui::Key = egui::Key::F34;
pub const NUM_MINUS: egui::Key = egui::Key::F35;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: egui::Key,
    pub game: String,
}

pub fn logical(key: egui::Key, physical: Option<egui::Key>) -> egui::Key {
    match physical {
        Some(marked @ (NUM_PLUS | NUM_MINUS)) => marked,
        _ if key == egui::Key::Equals => egui::Key::Plus,
        _ => key,
    }
}

fn symbol(key: egui::Key) -> bool {
    let name = key.name();
    name.chars().count() == 1 && name.chars().all(|ch| !ch.is_ascii_alphanumeric())
}

impl Chord {
    pub fn key(key: egui::Key) -> Chord {
        Chord { ctrl: false, shift: false, alt: false, key, game: String::new() }
    }

    pub fn ctrl(key: egui::Key) -> Chord {
        Chord { ctrl: true, ..Chord::key(key) }
    }

    pub fn pressed_by(&self, event: &egui::Event) -> bool {
        match event {
            egui::Event::Key { key, physical_key, pressed: true, repeat: false, modifiers } => {
                let key = logical(*key, *physical_key);
                key == self.key && modifiers.ctrl == self.ctrl && modifiers.alt == self.alt && (symbol(key) || modifiers.shift == self.shift) && !modifiers.mac_cmd
            }
            _ => false,
        }
    }

    pub fn pressed_or_repeat_by(&self, event: &egui::Event) -> bool {
        match event {
            egui::Event::Key { key, physical_key, pressed: true, modifiers, .. } => {
                let key = logical(*key, *physical_key);
                key == self.key && modifiers.ctrl == self.ctrl && modifiers.alt == self.alt && (symbol(key) || modifiers.shift == self.shift) && !modifiers.mac_cmd
            }
            _ => false,
        }
    }

    pub fn names(&self) -> Vec<egui::Key> {
        if self.key == egui::Key::Plus { vec![egui::Key::Plus, egui::Key::Equals] } else { vec![self.key] }
    }

    pub fn held_in(&self, held: &BTreeSet<egui::Key>, modifiers: egui::Modifiers) -> bool {
        self.names().iter().any(|key| held.contains(key)) && (!self.ctrl || modifiers.ctrl) && (!self.alt || modifiers.alt) && (!self.shift || modifiers.shift)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    bound: BTreeMap<String, Vec<Chord>>,
}

pub const PAN_UP: &str = "map.pan-up";
pub const PAN_DOWN: &str = "map.pan-down";
pub const PAN_LEFT: &str = "map.pan-left";
pub const PAN_RIGHT: &str = "map.pan-right";
pub const ZOOM_IN: &str = "map.zoom-in";
pub const ZOOM_OUT: &str = "map.zoom-out";
pub const FIND: &str = "map.find";
pub const MINIMAP: &str = "map.minimap";
pub const ALL_MODES: &str = "map.all-modes";
pub const CAMERA_NEXT: &str = "camera.next";
pub const WALK_FORWARD: &str = "walk.forward";
pub const WALK_BACK: &str = "walk.back";
pub const WALK_LEFT: &str = "walk.left";
pub const WALK_RIGHT: &str = "walk.right";
pub const WALK_JUMP: &str = "walk.jump";
pub const WALK_GROW: &str = "walk.grow";
pub const WALK_SHRINK: &str = "walk.shrink";
pub const WALK_RESET_SIZE: &str = "walk.reset-size";
pub const WALK_PERSON: &str = "walk.person";
pub const FLY_THROTTLE_UP: &str = "fly.throttle-up";
pub const FLY_THROTTLE_DOWN: &str = "fly.throttle-down";
pub const FLY_TURN_LEFT: &str = "fly.turn-left";
pub const FLY_TURN_RIGHT: &str = "fly.turn-right";
pub const FLY_CLIMB: &str = "fly.climb";
pub const FLY_DIVE: &str = "fly.dive";
pub const FLY_FREE_LOOK: &str = "fly.free-look";
pub const FLY_VIEW: &str = "fly.view";

pub const TOGGLE_IDS: [(&str, &str); 6] = [
    ("day_night_toggle", "map.day-night"),
    ("player_counters_toggle", "map.player-counters"),
    ("button_counters_color_mode", "map.counter-colours"),
    ("button_allied_plans", "map.allied-plans"),
    ("button_fog", "map.fog"),
    ("button_radar", "map.radar"),
];

pub const SLOT_MODE: &str = ".mode";

pub fn slot_id(slot: usize) -> String {
    format!("map.slot-{}", slot + 1)
}

pub fn toggle_id(name: &str) -> Option<&'static str> {
    TOGGLE_IDS.iter().find(|(toggle, _)| *toggle == name).map(|(_, id)| *id)
}

fn ours(id: &str) -> Vec<Chord> {
    use egui::Key as K;
    let keys: &[K] = match id {
        PAN_UP => &[K::ArrowUp],
        PAN_DOWN => &[K::ArrowDown],
        PAN_LEFT => &[K::ArrowLeft],
        PAN_RIGHT => &[K::ArrowRight],
        ZOOM_IN => &[K::PageUp],
        ZOOM_OUT => &[K::PageDown],
        CAMERA_NEXT => &[K::F12],
        WALK_FORWARD => &[K::W],
        WALK_BACK => &[K::S],
        FLY_THROTTLE_UP => &[K::E],
        FLY_THROTTLE_DOWN => &[K::Q],
        WALK_LEFT => &[K::A],
        WALK_RIGHT => &[K::D],
        WALK_JUMP => &[K::Space],
        WALK_GROW => &[K::Q],
        WALK_SHRINK => &[K::E],
        WALK_RESET_SIZE => &[K::Num0],
        WALK_PERSON | FLY_VIEW => &[K::V],
        FLY_TURN_LEFT => &[K::A, K::ArrowLeft],
        FLY_TURN_RIGHT => &[K::D, K::ArrowRight],
        FLY_CLIMB => &[K::W, K::ArrowUp],
        FLY_DIVE => &[K::S, K::ArrowDown],
        FLY_FREE_LOOK => &[K::C],
        _ => &[],
    };
    keys.iter().map(|key| Chord::key(*key)).collect()
}

impl Keys {
    pub fn set(&mut self, id: &str, chords: Vec<Chord>) {
        self.bound.insert(id.to_owned(), chords);
    }

    pub fn given(&self, id: &str) -> Option<&[Chord]> {
        self.bound.get(id).map(Vec::as_slice)
    }

    pub fn chords(&self, id: &str) -> Vec<Chord> {
        self.given(id).map_or_else(|| ours(id), <[Chord]>::to_vec)
    }

    pub fn pressed(&self, id: &str, events: &[egui::Event]) -> bool {
        let chords = self.chords(id);
        events.iter().any(|event| chords.iter().any(|chord| chord.pressed_by(event)))
    }

    pub fn pressed_or_repeat(&self, id: &str, events: &[egui::Event]) -> bool {
        let chords = self.chords(id);
        events.iter().any(|event| chords.iter().any(|chord| chord.pressed_or_repeat_by(event)))
    }

    pub fn pressed_or_authored(&self, id: &str, authored: Option<&Chord>, event: &egui::Event) -> bool {
        match self.given(id) {
            Some(chords) => chords.iter().any(|chord| chord.pressed_by(event)),
            None => authored.is_some_and(|chord| chord.pressed_by(event)),
        }
    }

    pub fn held(&self, id: &str, held: &BTreeSet<egui::Key>, modifiers: egui::Modifiers) -> bool {
        self.chords(id).iter().any(|chord| chord.held_in(held, modifiers))
    }

    pub fn shortcut_text(&self, id: &str, authored: Option<String>) -> Option<String> {
        match self.given(id) {
            Some(chords) => chords.first().map(|chord| chord.game.clone()),
            None => authored,
        }
    }

    pub fn camera_keys(&self, ids: &[&str]) -> BTreeSet<egui::Key> {
        ids.iter().flat_map(|id| self.chords(id)).flat_map(|chord| chord.names()).collect()
    }
}

pub const WALK_IDS: [&str; 9] = [WALK_FORWARD, WALK_BACK, WALK_LEFT, WALK_RIGHT, WALK_JUMP, WALK_GROW, WALK_SHRINK, WALK_RESET_SIZE, WALK_PERSON];
pub const FLY_FREE_IDS: [&str; 8] = [WALK_FORWARD, WALK_BACK, WALK_LEFT, WALK_RIGHT, WALK_JUMP, FLY_THROTTLE_UP, FLY_THROTTLE_DOWN, WALK_RESET_SIZE];
pub const FLY_IDS: [&str; 8] = [FLY_THROTTLE_UP, FLY_THROTTLE_DOWN, FLY_TURN_LEFT, FLY_TURN_RIGHT, FLY_CLIMB, FLY_DIVE, FLY_FREE_LOOK, FLY_VIEW];

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: egui::Key, physical: Option<egui::Key>, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: physical, pressed: true, repeat: false, modifiers }
    }

    #[test]
    fn a_rebound_map_key_follows_the_host_and_an_unbound_one_keeps_battleplan_s_own() {
        let mut keys = Keys::default();
        assert!(keys.pressed(ZOOM_IN, &[press(egui::Key::PageUp, None, egui::Modifiers::NONE)]));
        assert!(keys.pressed(CAMERA_NEXT, &[press(egui::Key::F12, None, egui::Modifiers::NONE)]));
        keys.set(ZOOM_IN, vec![Chord::ctrl(egui::Key::Plus)]);
        keys.set(CAMERA_NEXT, Vec::new());
        assert!(!keys.pressed(ZOOM_IN, &[press(egui::Key::PageUp, None, egui::Modifiers::NONE)]));
        assert!(keys.pressed(ZOOM_IN, &[press(egui::Key::Equals, None, egui::Modifiers::CTRL)]), "= is the + key");
        assert!(!keys.pressed(CAMERA_NEXT, &[press(egui::Key::F12, None, egui::Modifiers::NONE)]), "a cleared action has no key");
        keys.set(PAN_UP, vec![Chord::key(egui::Key::Plus)]);
        assert!(!keys.pressed(PAN_UP, &[press(egui::Key::Plus, Some(NUM_PLUS), egui::Modifiers::NONE)]), "the keypad's + is a key of its own");
    }

    #[test]
    fn held_movement_keys_follow_their_bindings_whatever_else_is_held() {
        let mut keys = Keys::default();
        let held: BTreeSet<egui::Key> = [egui::Key::W].into();
        assert!(keys.held(WALK_FORWARD, &held, egui::Modifiers::SHIFT), "Shift descends while walking forward");
        keys.set(WALK_FORWARD, vec![Chord::key(egui::Key::ArrowUp)]);
        assert!(!keys.held(WALK_FORWARD, &held, egui::Modifiers::NONE));
        assert!(keys.camera_keys(&WALK_IDS).contains(&egui::Key::ArrowUp), "the camera takes the keys it is bound to over playback");
    }

    #[test]
    fn an_authored_shortcut_stands_until_the_host_rebinds_its_action() {
        let mut keys = Keys::default();
        let authored = Chord { game: "F2".into(), ..Chord::key(egui::Key::F2) };
        let event = press(egui::Key::F2, None, egui::Modifiers::NONE);
        assert!(keys.pressed_or_authored("map.slot-2", Some(&authored), &event));
        assert_eq!(keys.shortcut_text("map.slot-2", Some("F2".into())).as_deref(), Some("F2"));
        keys.set("map.slot-2", vec![Chord { shift: true, game: "shift+q".into(), ..Chord::key(egui::Key::Q) }]);
        assert!(!keys.pressed_or_authored("map.slot-2", Some(&authored), &event));
        assert_eq!(keys.shortcut_text("map.slot-2", Some("F2".into())).as_deref(), Some("shift+q"), "the tooltip prints the chord the slot answers to");
        keys.set("map.slot-2", Vec::new());
        assert_eq!(keys.shortcut_text("map.slot-2", Some("F2".into())), None, "no key, no shortcut");
    }
}
