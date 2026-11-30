use serde::{Deserialize, Serialize};

use crate::layout::PlacementId;
use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Token, Transition};
use crate::settings::MapSettings;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MapSurface {
    Page,
    Widget(PlacementId),
    PopOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraMode {
    Map,
    Fly,
    Walk,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Camera {
    pub mode: CameraMode,
    pub overlays: bool,
    pub aircraft: Option<String>,
}

impl Default for Camera {
    fn default() -> Self {
        Camera { mode: CameraMode::Map, overlays: false, aircraft: None }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapToggles {
    pub fog: Option<bool>,
    pub day_night: Option<bool>,
    pub allied_plans: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub fog: bool,
    pub day_night: bool,
    pub allied_plans: bool,
}

pub fn resolve(global: &MapSettings, campaign: Option<&MapToggles>, widget: Option<&MapToggles>) -> Shown {
    let pick = |own: fn(&MapToggles) -> Option<bool>, base: bool| widget.and_then(own).or_else(|| campaign.and_then(own)).unwrap_or(base);
    Shown { fog: pick(|t| t.fog, global.fog), day_night: pick(|t| t.day_night, global.day_night), allied_plans: pick(|t| t.allied_plans, global.allied_plans) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapView {
    Closed { camera: Camera },
    Creating { token: Token, camera: Camera },
    Ready { token: Token, camera: Camera },
    Failed { camera: Camera, why: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Map {
    state: MapView,
    mint: Mint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapEvent {
    Open,
    Close,
    Retry,
    Camera(Camera),
    NextMonitor,
    Created { token: Token },
    NotCreated { token: Token, why: String },
    Stopped { token: Token, why: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapEffect {
    Create { token: Token, camera: Camera },
    Configure { token: Token, camera: Camera },
    NextMonitor { token: Token },
    Destroy { token: Token },
}

impl Kind for MapEvent {
    fn kind(&self) -> &'static str {
        match self {
            MapEvent::Open => "open",
            MapEvent::Close => "close",
            MapEvent::Retry => "retry",
            MapEvent::Camera(_) => "camera",
            MapEvent::NextMonitor => "next-monitor",
            MapEvent::Created { .. } => "created",
            MapEvent::NotCreated { .. } => "not-created",
            MapEvent::Stopped { .. } => "stopped",
        }
    }
}

impl Event for MapEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            MapEvent::Created { token } | MapEvent::NotCreated { token, .. } | MapEvent::Stopped { token, .. } => Some(*token),
            _ => None,
        }
    }
}

impl Kind for MapEffect {
    fn kind(&self) -> &'static str {
        match self {
            MapEffect::Create { .. } => "create",
            MapEffect::Configure { .. } => "configure",
            MapEffect::NextMonitor { .. } => "next-monitor",
            MapEffect::Destroy { .. } => "destroy",
        }
    }
}

impl Default for Map {
    fn default() -> Self {
        Map { state: MapView::Closed { camera: Camera::default() }, mint: Mint::default() }
    }
}

impl Map {
    pub fn state(&self) -> &MapView {
        &self.state
    }

    pub fn camera(&self) -> &Camera {
        match &self.state {
            MapView::Closed { camera } | MapView::Creating { camera, .. } | MapView::Ready { camera, .. } | MapView::Failed { camera, .. } => camera,
        }
    }

    pub fn closed(&self) -> bool {
        matches!(self.state, MapView::Closed { .. })
    }

    fn create(&mut self) -> Outcome<MapEffect> {
        let (token, camera) = (self.mint.next(), self.camera().clone());
        self.state = MapView::Creating { token, camera: camera.clone() };
        Outcome::one(MapEffect::Create { token, camera })
    }
}

impl Machine for Map {
    type Event = MapEvent;
    type Effect = MapEffect;

    const TABLE: &'static [Transition] = table! {
        "closed", "open" => "creating" ["create"];
        "failed", "retry" => "creating" ["create"];
        "ready", "retry" => "creating" ["destroy", "create"];
        "creating", "created" => "ready" ["configure"];
        "creating", "not-created" => "failed";
        "ready", "stopped" => "failed";
        "creating", "close" => "closed" ["destroy"];
        "ready", "close" => "closed" ["destroy"];
        "failed", "close" => "closed";
        "closed", "camera" => "closed";
        "creating", "camera" => "creating";
        "ready", "camera" => "ready" ["configure"];
        "failed", "camera" => "failed";
        "ready", "next-monitor" => "ready" ["next-monitor"];
    };
    const RESTING: &'static [&'static str] = &["closed", "ready", "failed"];

    fn step(&mut self, event: MapEvent) -> Outcome<MapEffect> {
        if let Some(token) = event.reply() {
            if !self.awaiting().contains(&token) {
                return Outcome::Ignored(Ignored::Stale);
            }
        }
        match (&mut self.state, event) {
            (MapView::Closed { .. }, MapEvent::Open) | (MapView::Failed { .. }, MapEvent::Retry) => self.create(),
            (MapView::Ready { token, .. }, MapEvent::Retry) => {
                let destroy = MapEffect::Destroy { token: *token };
                let mut effects = vec![destroy];
                effects.extend(self.create().effects());
                Outcome::Applied(effects)
            }
            (MapView::Creating { camera, .. }, MapEvent::Created { token }) => {
                let camera = camera.clone();
                self.state = MapView::Ready { token, camera: camera.clone() };
                Outcome::one(MapEffect::Configure { token, camera })
            }
            (MapView::Creating { camera, .. }, MapEvent::NotCreated { why, .. }) | (MapView::Ready { camera, .. }, MapEvent::Stopped { why, .. }) => {
                let camera = camera.clone();
                self.state = MapView::Failed { camera, why };
                Outcome::none()
            }
            (MapView::Creating { token, camera } | MapView::Ready { token, camera }, MapEvent::Close) => {
                let (token, camera) = (*token, camera.clone());
                self.state = MapView::Closed { camera };
                Outcome::one(MapEffect::Destroy { token })
            }
            (MapView::Failed { camera, .. }, MapEvent::Close) => {
                let camera = camera.clone();
                self.state = MapView::Closed { camera };
                Outcome::none()
            }
            (state, MapEvent::Camera(next)) => {
                let (held, ready) = match state {
                    MapView::Closed { camera } | MapView::Creating { camera, .. } | MapView::Failed { camera, .. } => (camera, None),
                    MapView::Ready { token, camera } => (camera, Some(*token)),
                };
                if *held == next {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                *held = next.clone();
                match ready {
                    Some(token) => Outcome::one(MapEffect::Configure { token, camera: next }),
                    None => Outcome::none(),
                }
            }
            (MapView::Ready { token, .. }, MapEvent::NextMonitor) => Outcome::one(MapEffect::NextMonitor { token: *token }),
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn kind(&self) -> &'static str {
        match self.state {
            MapView::Closed { .. } => "closed",
            MapView::Creating { .. } => "creating",
            MapView::Ready { .. } => "ready",
            MapView::Failed { .. } => "failed",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        match &self.state {
            MapView::Creating { token, .. } | MapView::Ready { token, .. } => vec![*token],
            _ => Vec::new(),
        }
    }
}
