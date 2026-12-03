use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::layout::PlacementId;
use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Token, Transition};
use crate::session::RecordingId;
use crate::map_settings::{MapChange, MapChoices};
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

impl Camera {
    pub fn with_mode(&self, mode: CameraMode) -> Self {
        Camera { mode, ..self.clone() }
    }

    pub fn with_overlays(&self, overlays: bool) -> Self {
        Camera { overlays, ..self.clone() }
    }

    pub fn with_aircraft(&self, aircraft: Option<String>) -> Self {
        Camera { aircraft, ..self.clone() }
    }

    pub fn active_aircraft(&self) -> Option<&str> {
        match self.mode {
            CameraMode::Fly => self.aircraft.as_deref(),
            CameraMode::Map | CameraMode::Walk => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapToggles {
    pub fog: Option<bool>,
    #[serde(default)]
    pub choices: Box<MapChoices>,
}

impl MapToggles {
    pub fn changed(&self, change: &MapChange) -> MapToggles {
        match change {
            MapChange::Fog(fog) => MapToggles { fog: *fog, ..self.clone() },
            change => MapToggles { choices: Box::new(self.choices.changed(change)), fog: self.fog },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub fog: bool,
}

pub fn resolve(global: &MapSettings, campaign: Option<&MapToggles>, widget: Option<&MapToggles>) -> Shown {
    Shown { fog: widget.and_then(|t| t.fog).or_else(|| campaign.and_then(|t| t.fog)).unwrap_or(global.fog) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapScopes<'a> {
    pub global: &'a MapChoices,
    pub campaign: Option<&'a MapChoices>,
    pub tile: Option<&'a MapChoices>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapSetting {
    DayNight,
    AlliedPlans,
    Fog,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapModeChoice {
    pub token: String,
    pub label: String,
    pub unavailable: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedCountry {
    pub slot: u32,
    pub tag: String,
    pub sequence: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewerOptions {
    pub country: Option<String>,
    pub country_slot: Option<u32>,
    pub country_pinned: bool,
    pub fog: bool,
    pub map_mode: Option<String>,
    pub map_mode_slots: Vec<String>,
    pub picker_hidden: bool,
    pub observed: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AircraftState {
    Loading,
    Ready,
    Refused(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AircraftStatus {
    pub aircraft: Option<String>,
    pub state: AircraftState,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub x: f32,
    pub z: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub place: Option<Place>,
    pub options: Option<ViewerOptions>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ViewerChange {
    Options(ViewerOptions),
    Place(Place),
    Toggle(MapSetting),
    Modes(Vec<MapModeChoice>),
    Observe(ObservedCountry),
    Aircraft(AircraftStatus),
    Camera { mode: CameraMode, overlays: bool },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewerFeedback {
    pub options: Option<ViewerOptions>,
    pub modes: Vec<MapModeChoice>,
    pub observed: Option<ObservedCountry>,
    pub last_toggle: Option<MapSetting>,
    pub toggles: u64,
    pub aircraft: Option<AircraftStatus>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    state: MapView,
    mint: Mint,
    generation: u64,
    feedback: ViewerFeedback,
    kept: Kept,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    Changed { token: Token, generation: u64, change: ViewerChange },
}

#[derive(Clone, Debug, PartialEq)]
pub enum MapEffect {
    Create { token: Token, generation: u64, camera: Camera, showing: Showing, kept: Box<Kept> },
    Configure { token: Token, generation: u64, camera: Camera },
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
            MapEvent::Changed { .. } => "changed",
        }
    }
}

impl Event for MapEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            MapEvent::Created { token } | MapEvent::NotCreated { token, .. } | MapEvent::Stopped { token, .. } | MapEvent::Changed { token, .. } => Some(*token),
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
        Map { state: MapView::Closed { camera: Camera::default(), showing: None }, mint: Mint::default(), generation: 0, feedback: ViewerFeedback::default(), kept: Kept::default() }
    }
}

impl Map {
    pub fn state(&self) -> &MapView {
        &self.state
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn feedback(&self) -> &ViewerFeedback {
        &self.feedback
    }

    pub fn kept(&self) -> &Kept {
        &self.kept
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

    pub(crate) fn same_history(&self, next: &Showing) -> bool {
        self.showing().is_some_and(|held| held.same_history(next))
    }

    pub(crate) fn set_aircraft(&mut self, aircraft: Option<String>) {
        let camera = match &mut self.state {
            MapView::Closed { camera, .. } | MapView::Creating { camera, .. } | MapView::Ready { camera, .. } | MapView::Failed { camera, .. } => camera,
        };
        if camera.aircraft != aircraft {
            let before = camera.active_aircraft().map(str::to_owned);
            camera.aircraft = aircraft;
            if before.as_deref() != camera.active_aircraft() {
                self.feedback.aircraft = None;
            }
        }
    }

    fn create(&mut self, showing: Showing, mut effects: Vec<MapEffect>) -> Outcome<MapEffect> {
        let (token, camera) = (self.mint.next(), self.camera().clone());
        self.generation += 1;
        self.feedback = ViewerFeedback::default();
        self.state = MapView::Creating { token, camera: camera.clone(), showing: showing.clone() };
        effects.push(MapEffect::Create { token, generation: self.generation, camera, showing, kept: Box::new(self.kept.clone()) });
        Outcome::Applied(effects)
    }

    fn shows(&mut self, next: Option<Showing>) -> Outcome<MapEffect> {
        if self.showing() == next.as_ref() {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        let camera = self.camera().clone();
        let live: Vec<MapEffect> = self.awaiting().into_iter().map(|token| MapEffect::Destroy { token }).collect();
        let same = self.showing().zip(next.as_ref()).is_some_and(|(held, next)| held.same_history(next));
        if !same {
            self.kept = Kept::default();
        }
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
                self.feedback = ViewerFeedback::default();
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
        "ready", "changed" => "ready";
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
                Outcome::one(MapEffect::Configure { token, generation: self.generation, camera })
            }
            (MapView::Creating { camera, showing, .. }, MapEvent::NotCreated { why, .. }) | (MapView::Ready { camera, showing, .. }, MapEvent::Stopped { why, .. }) => {
                let (camera, showing) = (camera.clone(), showing.clone());
                self.feedback = ViewerFeedback::default();
                self.state = MapView::Failed { camera, showing, why };
                Outcome::none()
            }
            (MapView::Ready { camera, .. }, MapEvent::Changed { generation, change, .. }) => {
                if generation != self.generation {
                    return Outcome::Ignored(Ignored::Stale);
                }
                match change {
                    ViewerChange::Options(options) => {
                        if self.feedback.options.as_ref() == Some(&options) {
                            return Outcome::Ignored(Ignored::Unchanged);
                        }
                        self.kept.options = Some(options.clone());
                        self.feedback.options = Some(options);
                        Outcome::none()
                    }
                    ViewerChange::Place(place) => {
                        if self.kept.place == Some(place) {
                            return Outcome::Ignored(Ignored::Unchanged);
                        }
                        self.kept.place = Some(place);
                        Outcome::none()
                    }
                    ViewerChange::Modes(modes) => {
                        if self.feedback.modes == modes {
                            return Outcome::Ignored(Ignored::Unchanged);
                        }
                        self.feedback.modes = modes;
                        Outcome::none()
                    }
                    ViewerChange::Observe(observed) => {
                        if let Some(previous) = &self.feedback.observed {
                            if *previous == observed {
                                return Outcome::Ignored(Ignored::Unchanged);
                            }
                            if observed.sequence < previous.sequence {
                                return Outcome::Ignored(Ignored::Stale);
                            }
                        }
                        let kept = self.kept.options.get_or_insert_with(ViewerOptions::default);
                        (kept.country, kept.country_slot) = (Some(observed.tag.clone()), Some(observed.slot));
                        self.feedback.observed = Some(observed);
                        Outcome::none()
                    }
                    ViewerChange::Toggle(setting) => {
                        self.feedback.toggles += 1;
                        self.feedback.last_toggle = Some(setting);
                        Outcome::none()
                    }
                    ViewerChange::Aircraft(status) => {
                        if self.feedback.aircraft.as_ref() == Some(&status) {
                            return Outcome::Ignored(Ignored::Unchanged);
                        }
                        self.feedback.aircraft = Some(status);
                        Outcome::none()
                    }
                    ViewerChange::Camera { mode, overlays } => {
                        if camera.mode == mode && camera.overlays == overlays {
                            return Outcome::Ignored(Ignored::Unchanged);
                        }
                        let before = camera.active_aircraft().map(str::to_owned);
                        camera.mode = mode;
                        camera.overlays = overlays;
                        if before.as_deref() != camera.active_aircraft() {
                            self.feedback.aircraft = None;
                        }
                        Outcome::none()
                    }
                }
            }
            (MapView::Creating { token, camera, showing } | MapView::Ready { token, camera, showing }, MapEvent::Close) => {
                let (token, camera, showing) = (*token, camera.clone(), Some(showing.clone()));
                self.feedback = ViewerFeedback::default();
                self.state = MapView::Closed { camera, showing };
                Outcome::one(MapEffect::Destroy { token })
            }
            (MapView::Failed { camera, showing, .. }, MapEvent::Close) => {
                let (camera, showing) = (camera.clone(), Some(showing.clone()));
                self.feedback = ViewerFeedback::default();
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
                if held.active_aircraft() != next.active_aircraft() {
                    self.feedback.aircraft = None;
                }
                *held = next.clone();
                self.generation += 1;
                match ready {
                    Some(token) => Outcome::one(MapEffect::Configure { token, generation: self.generation, camera: next }),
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
