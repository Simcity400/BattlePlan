use app_state::map::CameraMode;

use crate::icons::Icon;

pub const CAMERA: &str = "Camera";
pub const CAMERA_OVERLAYS: &str = "Camera overlays";
pub const MAP: &str = "Map";
pub const FLY: &str = "Fly";
pub const WALK: &str = "Walk";
pub const OVERLAYS: &str = "Overlays";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeOption {
    pub mode: CameraMode,
    pub label: &'static str,
    pub icon: Icon,
}

pub const MODES: &[ModeOption] = &[
    ModeOption { mode: CameraMode::Map, label: MAP, icon: Icon::Map },
    ModeOption { mode: CameraMode::Fly, label: FLY, icon: Icon::Plane },
    ModeOption { mode: CameraMode::Walk, label: WALK, icon: Icon::Walk },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Yes,
    Partial,
    No,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewerRoute {
    pub id: &'static str,
    pub name: &'static str,
    pub in_code: Reach,
    pub pointer: Reach,
    pub keyboard_or_reader: Reach,
    pub notes: &'static str,
}

pub const VIEWER_ROUTES: &[ViewerRoute] = &[
    ViewerRoute {
        id: "land-combat",
        name: "Land combat window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking a land-combat bubble (MapHit::Combat -> Selection::Land); drawn as custom sprites with no AccessKit nodes; Escape closes once open.",
    },
    ViewerRoute {
        id: "naval-combat",
        name: "Naval combat window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking a live naval-combat bubble (MapHit::Combat -> Selection::Naval); drawn as custom sprites with no AccessKit nodes; Escape closes once open.",
    },
    ViewerRoute {
        id: "naval-result",
        name: "Naval battle result window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking a naval-result icon (MapHit::Combat -> Selection::NavalResult); drawn as custom sprites with no AccessKit nodes; Escape closes once open.",
    },
    ViewerRoute {
        id: "air-region",
        name: "Air combat region window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking an air region in Strategic Air mode or an air-mission open-region hit (Selection::AirRegion); custom sprites with no AccessKit nodes; Escape closes once open.",
    },
    ViewerRoute {
        id: "naval-region",
        name: "Naval region window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking a sea zone in Strategic Navy mode (Selection::NavalRegion); custom sprites with no AccessKit nodes; Escape closes once open.",
    },
    ViewerRoute {
        id: "state-window",
        name: "State window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking a land province in state-eligible map modes (Selection::State); custom sprites with no AccessKit nodes; Escape closes once open.",
    },
    ViewerRoute {
        id: "raid-targets",
        name: "Raid targets detail overlay",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking a raid offer bubble (MapHit::Raid -> Click::Raid); custom sprite overlay with no AccessKit nodes.",
    },
    ViewerRoute {
        id: "find-province",
        name: "Find province window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::Partial,
        notes: "Opened by pointer on the picker Find button or by keyboard F while map is focused and interface visible; Escape closes; custom sprite layer with no AccessKit nodes.",
    },
    ViewerRoute {
        id: "minimap",
        name: "Minimap",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::Partial,
        notes: "Toggled by pointer on the minimap handle or by the game's minimap shortcut while map is focused; custom sprite layer with no AccessKit nodes.",
    },
    ViewerRoute {
        id: "map-mode-picker",
        name: "Map mode picker",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::Partial,
        notes: "Operated by pointer on mode/toggle buttons or by the game's map-mode shortcuts while map is focused; custom sprite layer with no AccessKit nodes.",
    },
    ViewerRoute {
        id: "O19",
        name: "Strategic Navy fleet chooser",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::Partial,
        notes: "Opened by right-clicking the map in Strategic Navy mode (Shift multi-selects; shows loading/country reasons). Once open, its egui menu rows are grafted into AccessKit under the Map region, but opening the menu itself has no keyboard shortcut.",
    },
    ViewerRoute {
        id: "free-camera-hud",
        name: "Free-camera HUD and controls card",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::Partial,
        notes: "Shown in Fly and Walk; F12 cycles modes, Escape frees pointer and reveals controls, H toggles the card; painted directly on egui painter with no AccessKit nodes.",
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_list_covers_o19_and_every_viewer_window_with_unique_ids() {
        let mut ids = std::collections::BTreeSet::new();
        for route in VIEWER_ROUTES {
            assert!(ids.insert(route.id), "duplicate route id {}", route.id);
            assert!(!route.name.is_empty() && !route.notes.is_empty());
        }
        for required in ["land-combat", "naval-combat", "naval-result", "air-region", "naval-region", "state-window", "raid-targets", "O19"] {
            assert!(ids.contains(required), "route list must cover {required}");
        }
    }
}
