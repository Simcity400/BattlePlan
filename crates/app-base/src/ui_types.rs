use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use app_state::app::AppEvent;
use app_state::layout::{Cell, PlacementId, ViewRef};
use app_state::map::AircraftStatus;
use app_state::session::Role;
use content_reader_layers::content::visual::InstalledMod;
use aircraft_catalogue::{CatalogueIndex, OriginFilter};
use video_export::schedule::ScheduleSummary;

pub use app_kit::recorded::RecordedWith;
pub use chrome_controls::status::Tone;

pub fn app_name() -> &'static str {
    "BattlePlan"
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SaveUpgrade {
    pub progress: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Folder {
    Game,
    User,
    Recordings,
}

impl Folder {
    pub const ALL: &[Folder] = &[Folder::Game, Folder::User, Folder::Recordings];

    pub fn label(self) -> &'static str {
        match self {
            Folder::Game => "Game Folder",
            Folder::User => "Paradox User Folder",
            Folder::Recordings => "Recordings Folder",
        }
    }

    pub fn search_id(self) -> &'static str {
        match self {
            Folder::Game => "folders.game",
            Folder::User => "folders.user",
            Folder::Recordings => "folders.recordings",
        }
    }

    pub fn get(self, settings: &app_state::settings::Settings) -> Option<&PathBuf> {
        let folders = &settings.folders;
        match self {
            Folder::Game => folders.game.as_ref(),
            Folder::User => folders.user.as_ref(),
            Folder::Recordings => folders.recordings.as_ref(),
        }
    }

    pub fn with(self, settings: &app_state::settings::Settings, path: Option<PathBuf>) -> app_state::settings::Settings {
        let mut next = settings.clone();
        let folders = &mut next.folders;
        match self {
            Folder::Game => folders.game = path,
            Folder::User => folders.user = path,
            Folder::Recordings => folders.recordings = path,
        }
        next
    }
}

#[derive(Clone, Debug, Default)]
pub struct DraftRefused {
    pub dark: Option<String>,
    pub light: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct IconMenu {
    pub placement: PlacementId,
    pub anchor: egui::Pos2,
    pub title: String,
    pub view: ViewRef,
}

pub const MAP_DRAWING: &str = "Drawing The Map…";
pub const MAP_NO_STILL: &str = "No Map Picture";

#[derive(Clone, Debug, PartialEq)]
pub enum MapStill {
    Drawing,
    Shown { texture: egui::TextureId, size: [u32; 2] },
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub opacity: f32,
    pub placement: PlacementId,
    pub view: ViewRef,
    pub rect: egui::Rect,
    pub clip: egui::Rect,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub page: app_state::layout::Room,
    pub origin: egui::Pos2,
}

impl Grid {
    pub fn rect(&self, cell: Cell) -> egui::Rect {
        let r = self.page.rect(cell);
        egui::Rect::from_min_size(self.origin + egui::Vec2::new(r.x, r.y), egui::Vec2::new(r.w, r.h))
    }

    pub fn share_at(&self, x: f32) -> f32 {
        self.page.share_at(x - self.origin.x)
    }

    pub fn right_share_at(&self, x: f32) -> f32 {
        self.page.share_at(x - self.origin.x + self.page.metrics.gap)
    }

    pub fn row_at(&self, y: f32) -> u16 {
        self.page.row_at(y - self.origin.y + self.page.metrics.row / 2.0)
    }

    pub fn rows_in(&self, h: f32) -> u16 {
        self.page.rows_in(h)
    }

    pub fn content_origin(&self) -> egui::Pos2 {
        self.origin - egui::vec2(self.page.metrics.gap, 0.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lift {
    pub placement: PlacementId,
    pub cell: Cell,
}

pub type Listed = Result<Arc<[views::choices::Listed]>, String>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CountryChoices {
    pub list: Arc<[crate::header::Country]>,
    pub shown: Option<String>,
    pub pending: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowChoices {
    pub placement: PlacementId,
    pub options: BTreeMap<String, Listed>,
    pub groups: Option<crate::groups::Held>,
    pub countries: Option<CountryChoices>,
    pub hour: i32,
    pub within: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpotControls {
    pub menu: Option<egui::Rect>,
    pub country: Option<egui::Rect>,
    pub time: Option<egui::Rect>,
    pub view_menu: Option<egui::Rect>,
    pub measure: Option<egui::Rect>,
    pub expand: Option<egui::Rect>,
    pub icon: Option<egui::Rect>,
    pub country_label: Option<String>,
    pub country_shown: Option<String>,
    pub view_shown: Option<String>,
    pub time_label: Option<String>,
    pub view_label: Option<String>,
    pub measure_label: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Expansion {
    pub placement: PlacementId,
    pub grow: f32,
    pub others: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub placement: PlacementId,
    pub title: String,
    pub rect: egui::Rect,
    pub controls: SpotControls,
    pub table: Option<widget_models::table::Menu>,
    pub drilled: Option<(Vec<String>, String)>,
    pub held: Vec<widget_data::HeldOption>,
    pub drawn_view: Option<widget_data::ViewDrawn>,
    pub sibling: Option<app_state::layout::Placement>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AircraftAction {
    Toggle,
    Close,
    Query(String),
    Origin(Option<OriginFilter>),
    IncludeInstalled(bool),
    Retry,
    VisibleTags(Vec<String>),
}

pub struct AircraftView<'a> {
    pub open: bool,
    pub query: &'a str,
    pub origin: Option<&'a OriginFilter>,
    pub include_installed: bool,
    pub catalogue: Option<&'a CatalogueIndex>,
    pub loading: bool,
    pub failed: Option<&'a str>,
    pub status: Option<&'a AircraftStatus>,
    pub flags: &'a BTreeMap<String, Result<egui::TextureId, String>>,
    pub visible_tags: &'a [String],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModFolders {
    pub game: PathBuf,
    pub user: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Mods {
    #[default]
    Unread,
    Reading { folders: ModFolders, asked: u64 },
    Read { folders: ModFolders, mods: Vec<InstalledMod> },
    Failed { folders: ModFolders, why: String },
}

impl Mods {
    pub fn wants(&self, folders: &ModFolders) -> bool {
        match self {
            Mods::Unread => true,
            Mods::Reading { folders: held, .. } | Mods::Read { folders: held, .. } | Mods::Failed { folders: held, .. } => held != folders,
        }
    }

    pub fn ask(&mut self, folders: ModFolders, asked: u64) {
        *self = Mods::Reading { folders, asked };
    }

    pub fn take(&mut self, folders: ModFolders, asked: u64, result: Result<Vec<InstalledMod>, String>) {
        if !matches!(self, Mods::Reading { folders: held, asked: waiting } if *held == folders && *waiting == asked) {
            return;
        }
        *self = match result {
            Ok(mods) => Mods::Read { folders, mods },
            Err(why) => Mods::Failed { folders, why },
        };
    }

    pub fn installed(&self) -> &[InstalledMod] {
        match self {
            Mods::Read { mods, .. } => mods,
            _ => &[],
        }
    }
}

pub struct MapGearInputs<'a> {
    pub game: &'a crate::map_settings::GameSettings,
    pub countries: &'a [crate::header::Country],
    pub mods: &'a Mods,
    pub visual_notes: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct StagePlace {
    pub rect: scene_marks::Rect,
    pub seen: scene_marks::Rect,
    pub pointer: Option<egui::Pos2>,
    pub pressed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Setting,
    Failed(String),
    Shown { size: [f32; 2], said: String, tip: Option<String>, disengages: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportPreview {
    pub texture: egui::TextureId,
    pub size: [u32; 2],
    pub hour: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TileFacts {
    pub placement: PlacementId,
    pub table: Option<widget_models::table::Menu>,
    pub held: Vec<widget_data::HeldOption>,
    pub drawn_view: Option<widget_data::ViewDrawn>,
}

#[derive(Default)]
pub struct ExportShown<'a> {
    pub preview: Option<ExportPreview>,
    pub counts: Option<(u64, f64)>,
    pub encoder: Option<&'a str>,
    pub summary: Option<&'a ScheduleSummary>,
    pub units: Option<&'a [UnitChoice]>,
    pub bands: &'a [Band],
    pub need: Option<&'a Result<crate::export_plan::Need, String>>,
    pub countries: &'a [crate::header::Country],
    pub thumbs: &'a [(app_state::export::KeyFraming, egui::TextureId)],
    pub facts: Vec<&'a TileFacts>,
    pub choices: Option<&'a RowChoices>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnitChoice {
    pub unit: app_state::export::UnitRef,
    pub name: String,
    pub commander: Option<String>,
    pub group: bool,
    pub ended: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandKind {
    Front,
    Held,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Band {
    pub first: i32,
    pub last: i32,
    pub kind: BandKind,
    pub said: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailureDetail {
    pub tone: Tone,
    pub title: String,
    pub reason: Option<String>,
    pub detail: String,
}

impl FailureDetail {
    pub fn of(shown: &chrome_controls::status::Status<'_>) -> Option<Self> {
        shown.details.map(|detail| Self { tone: shown.tone, title: shown.title.to_owned(), reason: shown.reason.map(str::to_owned), detail: detail.to_owned() })
    }

    pub fn technical(tone: Tone, title: impl Into<String>, technical: impl Into<String>) -> Self {
        let detail = technical.into();
        let reason = chrome_controls::status::short_reason(&detail).filter(|reason| *reason != detail.trim()).map(str::to_owned);
        Self { tone, title: title.into(), reason, detail }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAsk {
    Minimise,
    Maximise,
    Restore,
    Drag,
    Resize(winit::window::ResizeDirection),
    FullScreen(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    App(Box<AppEvent>),
    AgentStop,
    RetryMap,
    RetryCountries,
    PickFolder(Folder),
    PickRecording { replace_failed: Option<Role> },
    UpdateAndReopen(Role),
    #[cfg(windows)]
    OpenRecorder,
    DetectFolders,
    PickTheme,
    PickImage(app_state::files::ImageUse),
    ForgetImage(String),
    PickExport(app_state::settings::Theme),
    ListFonts,
    PickEncoder,
    CopyDiagnostics,
    CopyText(String),
    RefreshVisualMods,
    ShowDetail(FailureDetail),
    CloseDetail,
    CloseIconMenu,
    PreviewClick(egui::Pos2),
    ActivateWidget { placement: PlacementId, key: scene_marks::Key, stamp: u64 },
    StaleActivation,
    FocusWidget { placement: PlacementId },
    KeysInto { into: app_state::input::Surface, back: bool },
    MapAccess(egui::accesskit::ActionRequest),
    ActivateDetail { id: app_state::details::DetailId, key: scene_marks::Key },
    StepDetail { id: app_state::details::DetailId, key: scene_marks::Key, by: i32 },
    FocusDetail { id: app_state::details::DetailId },
    Aircraft(AircraftAction),
    Lifted(Lift),
    Dragged { placement: PlacementId, travel: [f32; 2], resizing: bool },
    Announce(String),
    Window(WindowAsk),
}

impl Act {
    pub fn app(event: AppEvent) -> Act {
        Act::App(Box::new(event))
    }
}

#[derive(Clone, Debug)]
pub struct HeaderShown {
    pub role: Role,
    pub chosen: Option<crate::header::Country>,
    pub gone: bool,
    pub pending: bool,
    pub error: Option<String>,
    pub flag: Option<Result<egui::TextureId, String>>,
    pub campaign_flag: Option<egui::TextureId>,
    pub shield: Option<crate::shield_flag::Shield>,
    pub list: Arc<[crate::header::Country]>,
}

pub struct PopOutShown<'a> {
    pub app: &'a app_state::app::App,
    pub time: f64,
    pub map: Option<&'a app_state::map::MapView>,
    pub loading: Option<String>,
    pub pane_cut: Option<String>,
    pub access: Option<crate::access::MapTree<'a>>,
    pub ring: Option<egui::Rect>,
    pub map_inputs: MapGearInputs<'a>,
    pub flag: Option<widget_data::art::Art>,
    pub full_screen: bool,
    pub maximised: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct A11y {
    pub id: egui::accesskit::NodeId,
    pub depth: usize,
    pub role: String,
    pub label: Option<String>,
    pub value: Option<String>,
    pub bounds: Option<egui::Rect>,
    pub focused: bool,
    pub actions: Vec<String>,
}

pub struct Out {
    pub acts: Vec<Act>,
    pub scroll: f32,
    pub repaint: Option<f64>,
    pub central: egui::Rect,
    pub typing: Option<app_state::input::Field>,
    pub speed_keys: bool,
    pub platform: egui::PlatformOutput,
}
