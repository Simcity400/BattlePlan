use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::layout::PlacementId;
use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Token, Transition};
use crate::session::RecordingId;
use crate::settings::MapSettings;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum MapSurface {
    Page,
    Widget(PlacementId),
    PopOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraMode {
    Map,
    Fly,
    Walk,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Showing {
    pub recording: RecordingId,
    pub path: PathBuf,
    pub branch: u64,
    pub revision: String,
    pub joins: crate::session::Joins,
}

impl Showing {
    fn same_history(&self, other: &Showing) -> bool {
        (&self.recording, &self.revision, &self.joins) == (&other.recording, &other.revision, &other.joins)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapView {
    Closed { camera: Camera, showing: Option<Showing> },
    Creating { token: Token, camera: Camera, showing: Showing },
    Ready { token: Token, camera: Camera, showing: Showing },
    Failed { camera: Camera, showing: Showing, why: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Map {
    state: MapView,
    mint: Mint,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapEvent {
    Open,
    Close,
    Retry,
    Camera(Camera),
    NextMonitor,
    #[serde(skip)]
    Shows(Option<Showing>),
    Created { token: Token },
    NotCreated { token: Token, why: String },
    Stopped { token: Token, why: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapEffect {
    Create { token: Token, camera: Camera, showing: Showing },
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
            MapEvent::Shows(_) => "shows",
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
        Map { state: MapView::Closed { camera: Camera::default(), showing: None }, mint: Mint::default() }
    }
}

impl Map {
    pub fn state(&self) -> &MapView {
        &self.state
    }

    pub fn camera(&self) -> &Camera {
        match &self.state {
            MapView::Closed { camera, .. } | MapView::Creating { camera, .. } | MapView::Ready { camera, .. } | MapView::Failed { camera, .. } => camera,
        }
    }

    pub fn showing(&self) -> Option<&Showing> {
        match &self.state {
            MapView::Closed { showing, .. } => showing.as_ref(),
            MapView::Creating { showing, .. } | MapView::Ready { showing, .. } | MapView::Failed { showing, .. } => Some(showing),
        }
    }

    pub fn closed(&self) -> bool {
        matches!(self.state, MapView::Closed { .. })
    }

    fn create(&mut self, showing: Showing, mut effects: Vec<MapEffect>) -> Outcome<MapEffect> {
        let (token, camera) = (self.mint.next(), self.camera().clone());
        self.state = MapView::Creating { token, camera: camera.clone(), showing: showing.clone() };
        effects.push(MapEffect::Create { token, camera, showing });
        Outcome::Applied(effects)
    }

    fn shows(&mut self, next: Option<Showing>) -> Outcome<MapEffect> {
        if self.showing() == next.as_ref() {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        let camera = self.camera().clone();
        let live: Vec<MapEffect> = self.awaiting().into_iter().map(|token| MapEffect::Destroy { token }).collect();
        let same = self.showing().zip(next.as_ref()).is_some_and(|(held, next)| held.same_history(next));
        match (&mut self.state, next) {
            (MapView::Closed { showing, .. }, next) => {
                *showing = next;
                Outcome::none()
            }
            (MapView::Creating { showing, .. } | MapView::Ready { showing, .. } | MapView::Failed { showing, .. }, Some(next)) if same => {
                *showing = next;
                Outcome::none()
            }
            (_, Some(next)) => self.create(next, live),
            (_, None) => {
                self.state = MapView::Closed { camera, showing: None };
                Outcome::Applied(live)
            }
        }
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
        "closed", "shows" => "closed";
        "creating", "shows" => "creating";
        "creating", "shows" => "creating" ["destroy", "create"];
        "creating", "shows" => "closed" ["destroy"];
        "ready", "shows" => "ready";
        "ready", "shows" => "creating" ["destroy", "create"];
        "ready", "shows" => "closed" ["destroy"];
        "failed", "shows" => "failed";
        "failed", "shows" => "creating" ["create"];
        "failed", "shows" => "closed";
    };
    const RESTING: &'static [&'static str] = &["closed", "ready", "failed"];

    fn step(&mut self, event: MapEvent) -> Outcome<MapEffect> {
        if let Some(token) = event.reply() {
            if !self.awaiting().contains(&token) {
                return Outcome::Ignored(Ignored::Stale);
            }
        }
        match (&mut self.state, event) {
            (_, MapEvent::Shows(next)) => self.shows(next),
            (MapView::Closed { showing: Some(showing), .. }, MapEvent::Open) | (MapView::Failed { showing, .. }, MapEvent::Retry) => {
                let showing = showing.clone();
                self.create(showing, Vec::new())
            }
            (MapView::Ready { token, showing, .. }, MapEvent::Retry) => {
                let (destroy, showing) = (MapEffect::Destroy { token: *token }, showing.clone());
                self.create(showing, vec![destroy])
            }
            (MapView::Creating { camera, showing, .. }, MapEvent::Created { token }) => {
                let (camera, showing) = (camera.clone(), showing.clone());
                self.state = MapView::Ready { token, camera: camera.clone(), showing };
                Outcome::one(MapEffect::Configure { token, camera })
            }
            (MapView::Creating { camera, showing, .. }, MapEvent::NotCreated { why, .. }) | (MapView::Ready { camera, showing, .. }, MapEvent::Stopped { why, .. }) => {
                let (camera, showing) = (camera.clone(), showing.clone());
                self.state = MapView::Failed { camera, showing, why };
                Outcome::none()
            }
            (MapView::Creating { token, camera, showing } | MapView::Ready { token, camera, showing }, MapEvent::Close) => {
                let (token, camera, showing) = (*token, camera.clone(), Some(showing.clone()));
                self.state = MapView::Closed { camera, showing };
                Outcome::one(MapEffect::Destroy { token })
            }
            (MapView::Failed { camera, showing, .. }, MapEvent::Close) => {
                let (camera, showing) = (camera.clone(), Some(showing.clone()));
                self.state = MapView::Closed { camera, showing };
                Outcome::none()
            }
            (state, MapEvent::Camera(next)) => {
                let (held, ready) = match state {
                    MapView::Closed { camera, .. } | MapView::Creating { camera, .. } | MapView::Failed { camera, .. } => (camera, None),
                    MapView::Ready { token, camera, .. } => (camera, Some(*token)),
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
