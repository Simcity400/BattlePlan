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


