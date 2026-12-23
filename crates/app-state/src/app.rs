use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use playback_clock::Sample;

use serde::{Deserialize, Serialize};

use crate::country::{Followed, Header, HeaderEffect, HeaderEvent};
use crate::details::{Details, DetailsEffect, DetailsEvent, Origin};
use crate::document::{Document, Persisted, SaveEffect, SaveEvent, WriteStatus};
use crate::export::{Board, CameraSpec, Export, ExportEffect, ExportEvent, Exporting, Target};
use crate::files::{FileJobs, FilesEffect, FilesEvent, Job};
use crate::frame::{Frames, FramesEffect, FramesEvent};
use crate::input::{Input, InputEffect, InputEvent, Shortcut, Surface};
use crate::compare::Compare;
use crate::layout::{Catalogue, Change, GridMetrics, PagesDocument, PlacementId, Reads, TimeKind, TimeMode};
use crate::leaving::{Leave, Leaving, LeavingEffect, LeavingEvent, Prompt, Unsaved};
use crate::library::{Edits, EditsEffect, EditsEvent, Job as EditJob, Library, LibraryEffect, LibraryEvent, Task};
use crate::machine::{Ignored, Machine, Mint, Outcome, Refusal, Token};
use crate::map::{Borrow, Map, MapEffect, MapEvent, MapSetting, MapSurface, PopOut, PopOutEffect, PopOutEvent, Shows, Showing, ViewerChange, ViewerOptions};
use crate::notice::{restore, Notice, NoticeEvent, Notices, Restored};
use crate::pages::{Pages, PagesEffect, PagesEvent};
use crate::playback::{Playback, PlaybackEvent};
use crate::speeds::{Chosen, Scale, SpeedEvent, SurfaceSpeeds};
use crate::session::{Campaign, CampaignEffect, CampaignEvent, CampaignNotes, Campaigns, NoteEdit, RecordingId, Role, Slot};
use crate::settings::{Folders, PathSyntax, Settings, ThemeEditor, ThemeEffect, ThemeEvent};
use crate::simulator::{Shelf, Simulator, SimulatorEffect, SimulatorEvent};
use crate::update::{Update, UpdateEffect, UpdateEvent};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MapPage {
    #[default]
    Graphics,
    Layers,
    Sound,
    VisualMods,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Section {
    Folders,
    Appearance,
    Map(MapPage),
    Widgets,
    KeyBindings,
    About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Location {
    Map,
    Analytics,
    Simulator,
    Settings(Section),
}

pub struct Start {
    pub catalogue: Catalogue,
    pub pages: Restored<PagesDocument>,
    pub settings: Restored<Settings>,
    pub notes: Restored<CampaignNotes>,
    pub simulator: Restored<Shelf>,
    pub updates_off: Option<String>,
    pub content_ready: bool,
    pub launch: Option<Launch>,
    pub session: Folders,
    pub set_aside: Folders,
    pub paths: PathSyntax,
    pub grid: GridMetrics,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launch {
    pub recording: PathBuf,
    pub joins: crate::session::Joins,
    pub branch: Option<u64>,
    pub hour: Option<i32>,
    pub camera: Option<crate::map::Place>,
}

impl From<PathBuf> for Launch {
    fn from(recording: PathBuf) -> Self {
        Launch { recording, ..Launch::default() }
    }
}

pub(crate) fn no_launch_branch(branch: u64) -> String {
    format!("This recording holds no history {branch}, so --branch is not used.")
}

pub(crate) fn no_launch_hour(branch: u64, hour: i32) -> String {
    format!("History {branch} of this recording holds no hour {hour}, so --hour is not used.")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AppEvent {
    Go(Location),
    Load(PathBuf),
    Open(PathBuf),
    #[serde(skip)]
    Launch(Box<Launch>),
    Show(Role),
    Campaign(Role, CampaignEvent),
    ChooseJoin { role: Role, segment: String, parent: Option<String> },
    Header(Role, HeaderEvent),
    Map(MapSurface, MapEvent),
    PopOut(PopOutEvent),
    MapHere(PlacementId),
    Notice(NoticeEvent),
    Files(FilesEvent),
    Library(LibraryEvent),
    Edits(EditsEvent),
    Note(NoteEdit),
    NotesWrite(SaveEvent<CampaignNotes>),
    Playback(PlaybackEvent),
    Speeds(SpeedEvent),
    Pages(PagesEvent),
    LayoutsWrite(SaveEvent<PagesDocument>),
    Frames(FramesEvent),
    Expand(crate::frame::Expand),
    Assign(PlacementId, PathBuf),
    ResetWidget(PlacementId),
    ExportOf(Target),
    Export(ExportEvent),
    #[serde(skip)]
    ExportWidget(PlacementId, crate::layout::Change),
    ExportToPage(PlacementId),
    ExportPreset(PresetEvent),
    Update(UpdateEvent),
    Leave(Leave),
    Leaving(LeavingEvent),
    Settings(Settings),
    MapChoice(crate::map_settings::MapChange),
    FolderChecked { token: Token, folder: Option<PathBuf>, found: FolderFound },
    FoldersShared(Folders),
    FolderAside(PathBuf),
    SettingsWrite(SaveEvent<Settings>),
    Theme(ThemeEvent),
    Input(InputEvent),
    #[serde(skip)]
    GameKeys(crate::keys::GameKeys),
    RecordingKey(bool),
    Details(DetailsEvent),
    #[serde(skip)]
    MapBorrowed(Borrow),
    Visible(bool),
    Width(u32),
    Room([u32; 2]),
    #[serde(skip)]
    TimelineSpan(Option<playback_clock::Extent>),
    Tick(f64),
    RetryArt,
    Simulator(SimulatorEvent),
}

impl AppEvent {
    pub fn from_json(value: serde_json::Value) -> serde_json::Result<Self> {
        serde_json::from_value(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PresetEvent {
    Use(String),
    Save(String),
    Delete(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppEffect {
    Campaign(Role, CampaignEffect),
    Header(Role, HeaderEffect),
    Map(MapSurface, MapEffect),
    PopOut(PopOutEffect),
    Files(FilesEffect),
    Library(LibraryEffect),
    Edits(EditsEffect),
    Notes(SaveEffect<CampaignNotes>),
    Layouts(SaveEffect<PagesDocument>),
    Settings(SaveEffect<Settings>),
    CheckFolders { token: Token, folders: Folders },
    Export(ExportEffect),
    Update(UpdateEffect),
    Input(InputEffect),
    FollowInstall,
    RetryArt,
    Simulator(SimulatorEffect),
    Exit,
}

impl AppEvent {
    pub(crate) fn while_leaving(&self) -> bool {
        use crate::machine::Event;
        match self {
            AppEvent::Leave(_) | AppEvent::Leaving(_) | AppEvent::Input(_) | AppEvent::RecordingKey(_) | AppEvent::GameKeys(_) | AppEvent::Tick(_) | AppEvent::Width(_) | AppEvent::Room(_) | AppEvent::TimelineSpan(_) | AppEvent::Visible(_) | AppEvent::MapBorrowed(_) => true,
            AppEvent::FolderChecked { .. } | AppEvent::FoldersShared(_) | AppEvent::FolderAside(_) => true,
            AppEvent::Campaign(_, event) => event.reply().is_some(),
            AppEvent::Header(_, event) => event.reply().is_some(),
            AppEvent::Map(_, event) => event.reply().is_some(),
            AppEvent::PopOut(event) => event.reply().is_some(),
            AppEvent::Files(event) => event.reply().is_some(),
            AppEvent::Library(event) => event.reply().is_some() || matches!(event, LibraryEvent::Read { .. }),
            AppEvent::Edits(event) => event.reply().is_some(),
            AppEvent::NotesWrite(event) => event.reply().is_some(),
            AppEvent::LayoutsWrite(event) => event.reply().is_some(),
            AppEvent::SettingsWrite(event) => event.reply().is_some(),
            AppEvent::Export(event) => event.reply().is_some(),
            AppEvent::Update(event) => event.reply().is_some(),
            AppEvent::Simulator(event) => event.reply().is_some(),
            _ => false,
        }
    }

    pub fn area(&self) -> &'static str {
        match self {
            AppEvent::Go(_) => "navigation",
            AppEvent::Load(_) | AppEvent::Open(_) | AppEvent::Launch(_) | AppEvent::Show(_) | AppEvent::Campaign(..) | AppEvent::ChooseJoin { .. } => "campaign",
            AppEvent::Header(..) => "header country",
            AppEvent::Map(..) | AppEvent::PopOut(_) | AppEvent::MapHere(_) => "map",
            AppEvent::Notice(_) => "notices",
            AppEvent::Files(_) => "appearance files",
            AppEvent::Library(_) | AppEvent::Edits(_) => "library",
            AppEvent::Note(_) | AppEvent::NotesWrite(_) => "campaign notes",
            AppEvent::Playback(_) | AppEvent::Speeds(_) => "playback",
            AppEvent::Pages(_) | AppEvent::LayoutsWrite(_) => "pages",
            AppEvent::Frames(_) | AppEvent::Expand(_) | AppEvent::Assign(..) | AppEvent::ResetWidget(_) => "widget",
            AppEvent::ExportOf(_) | AppEvent::Export(_) | AppEvent::ExportWidget(..) | AppEvent::ExportToPage(_) | AppEvent::ExportPreset(_) => "export",
            AppEvent::Update(_) => "update",
            AppEvent::Leave(_) | AppEvent::Leaving(_) => "leaving",
            AppEvent::Settings(_) | AppEvent::MapChoice(..) | AppEvent::FolderChecked { .. } | AppEvent::FoldersShared(_) | AppEvent::SettingsWrite(_) | AppEvent::Theme(_) => "settings",
            AppEvent::FolderAside(_) => "folder set aside",
            AppEvent::Input(_) | AppEvent::RecordingKey(_) => "input",
            AppEvent::GameKeys(_) => "game keys",
            AppEvent::Details(_) | AppEvent::MapBorrowed(_) => "details",
            AppEvent::Visible(_) => "visibility",
            AppEvent::Width(_) => "width",
            AppEvent::Room(_) => "window",
            AppEvent::TimelineSpan(_) => "timeline-span",
            AppEvent::Tick(_) => "tick",
            AppEvent::RetryArt => "art",
            AppEvent::Simulator(_) => "simulator",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapWrite {
    pub status: WriteStatus,
    pub why: Option<String>,
    pub unsaved: Vec<crate::map_settings::Choice>,
}

pub(crate) const NOTHING_TO_EXPORT: &str = "Open a campaign to export it.";
pub(crate) const WAIT_FOR_IMPORT: &str = "A theme is being imported. Wait for it to open, or cancel it, before editing another.";
pub const FINISH_THEME: &str = "Finish the theme you are editing first.";
pub(crate) const OPEN_TO_CHOOSE_A_PLAY: &str = "Open that recording first: a play is chosen from the ones it lists.";
pub(crate) const NOTHING_TO_POP_OUT: &str = "Open a campaign to pop out its map.";

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    location: Location,
    campaigns: Campaigns,
    library: Library,
    edits: Edits,
    notes: Persisted<CampaignNotes>,
    notes_refused: bool,
    playback: Playback,
    speeds: SurfaceSpeeds,
    pages: Pages,
    layouts: Persisted<PagesDocument>,
    frames: Frames,
    export: Export,
    update: Update,
    leaving: Leaving,
    settings: Persisted<Settings>,
    session: Folders,
    theme: ThemeEditor,
    input: Input,
    game_keys: crate::keys::GameKeys,
    keys_from: crate::keys::Overrides,
    details: Details,
    width: u32,
    room: [u32; 2],
    timeline_span: Option<playback_clock::Extent>,
    headers: BTreeMap<Role, (Option<RecordingId>, Header)>,
    map: Map,
    popout: PopOut,
    chosen: BTreeMap<crate::layout::PageId, PlacementId>,
    expanded: BTreeMap<crate::layout::PageId, PlacementId>,
    expanded_for: Option<RecordingId>,
    place: Option<MapSurface>,
    borrowed: Borrow,
    notices: Notices,
    files: FileJobs,
    paths: PathSyntax,
    grid: GridMetrics,
    set_aside: Folders,
    asked: Option<(Token, Folders)>,
    back: Location,
    resume: Option<(Role, crate::session::Place)>,
    assigning: Vec<(Role, PlacementId)>,
    launch: Option<(Role, Launch)>,
    mint: Mint,
    changes: Changes,
    simulator: Simulator,
}

#[derive(Clone, Copy, Debug, Default)]
struct Changes {
    count: u64,
    beside_clock: bool,
}

impl PartialEq for Changes {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

pub const FOLDER_REFUSED: &str = "folder setting";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FolderFound {
    Waiting,
    Taken,
    Refused(String),
}

fn not_answered_yet(folder: &Path) -> String {
    format!("{} hasn’t answered yet. The earlier folder stays in use until it does.", folder.display())
}

fn put_aside(what: &str, folder: &Path) -> Notice {
    Notice::refusal("settings", format!("The saved {what} {} {SET_ASIDE} it was not changed.", folder.display()))
}

pub const SET_ASIDE: &str = "holds BattlePlan’s own data folder, so BattlePlan sets it aside for this session and uses nothing from it. Choose another folder in Settings:";

type Shown = Option<(RecordingId, String, u64)>;

impl App {
    pub fn new(start: Start) -> (App, Vec<AppEffect>) {
        Self::new_with_channel(start, None)
    }

    pub fn new_with_channel(start: Start, channel: Option<crate::settings::Channel>) -> (App, Vec<AppEffect>) {
        let mut notices = Vec::new();
        let mut settings: Settings = restore(start.settings, &mut notices).unwrap_or_default();
        if let Some(channel) = channel {
            settings.channel = channel;
        }
        let catalogue = crate::layout::Catalogue { widgets: settings.widgets.clone(), ..start.catalogue };
        let pages = Pages::new(catalogue, restore(start.pages, &mut notices));
        let (folders, mut dropped) = settings.folders.kept(start.paths);
        settings.folders = folders;
        let (session, refused) = start.session.kept(start.paths);
        dropped.extend(refused);
        if !dropped.is_empty() {
            notices.push(Notice::refusal("settings", dropped.join(" ")));
        }
        notices.extend(start.set_aside.named().into_iter().filter_map(|(what, path)| Some(put_aside(what, path?))));
        let notes = match start.notes {
            Restored::Missing => Some(CampaignNotes::default()),
            saved => restore(saved, &mut notices),
        };
        let simulator = restore(start.simulator, &mut notices).unwrap_or_default();
        let on = pages.place();
        let mut app = App {
            location: Location::Map,
            campaigns: Campaigns::default(),
            library: Library::default(),
            edits: Edits::default(),
            notes_refused: notes.is_none(),
            notes: Persisted::loaded(notes.unwrap_or_default()),
            playback: Playback::default(),
            speeds: SurfaceSpeeds::default(),
            layouts: Persisted::loaded(pages.document().clone()),
            pages,
            frames: Frames::new(on),
            export: Export::default(),
            update: Update::new(start.updates_off),
            leaving: Leaving::Staying,
            settings: Persisted::loaded(settings),
            session,
            theme: ThemeEditor::Closed,
            input: Input::default(),
            game_keys: crate::keys::GameKeys::default(),
            keys_from: crate::keys::Overrides::new(),
            details: Details::default(),
            width: 1280,
            room: [0, 0],
            timeline_span: None,
            headers: BTreeMap::new(),
            map: Map::default(),
            popout: PopOut::default(),
            chosen: BTreeMap::new(),
            expanded: BTreeMap::new(),
            expanded_for: None,
            place: None,
            borrowed: Borrow::None,
            notices: Notices::new(notices),
            files: FileJobs::default(),
            paths: start.paths,
            grid: start.grid,
            set_aside: start.set_aside,
            asked: None,
            back: Location::Map,
            resume: None,
            assigning: Vec::new(),
            launch: None,
            mint: Mint::default(),
            changes: Changes::default(),
            simulator: Simulator::new(simulator),
        };
        app.sync_keys(true);
        let mut effects = Vec::new();
        if let Some(folder) = app.folders().recordings {
            effects.extend(app.library.step(LibraryEvent::SetFolder(folder)).effects().into_iter().map(AppEffect::Library));
        }
        let last = app.notes.value().last.clone();
        if !start.content_ready && (start.launch.is_some() || last.is_some()) {
            app.location = Location::Analytics;
        }
        match (start.launch, last) {
            (Some(launch), _) => effects.extend(app.step(AppEvent::Launch(Box::new(launch))).effects()),
            (None, Some(last)) => {
                if start.content_ready && !matches!(last.location, Location::Settings(_)) {
                    app.location = last.location;
                }
                effects.extend(app.step(AppEvent::Load(last.path)).effects());
            }
            (None, None) => {}
        }
        (app, effects)
    }

    pub fn location(&self) -> Location {
        self.location
    }

    pub fn simulator(&self) -> &Simulator {
        &self.simulator
    }

    pub fn reviewing_folders(&self) -> bool {
        self.settings.value().review_folders && self.campaigns.shown().is_none() && !matches!(self.location, Location::Settings(_))
    }

    pub fn back(&self) -> Location {
        match self.location {
            Location::Settings(_) => self.back,
            here => here,
        }
    }

    pub fn page(&self) -> Location {
        self.back()
    }

    pub fn campaigns(&self) -> &Campaigns {
        &self.campaigns
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    pub fn edits(&self) -> &Edits {
        &self.edits
    }

    pub fn notes(&self) -> &Persisted<CampaignNotes> {
        &self.notes
    }

    pub fn playback(&self) -> &Playback {
        &self.playback
    }

    pub fn speed_surface(&self) -> crate::speeds::Surface {
        if self.page() == Location::Map || self.place == Some(MapSurface::PopOut) { crate::speeds::Surface::Map } else { crate::speeds::Surface::Pages }
    }

    pub fn speed_scale(&self) -> Scale {
        let levels = self.campaigns.shown().map(|(recording, _)| (*recording.map_levels).clone()).unwrap_or_default();
        Scale::of(self.speed_surface(), &levels)
    }

    pub fn chosen_speed(&self) -> Chosen {
        self.speeds.of(self.speed_surface())
    }


    fn speeds(&mut self, event: SpeedEvent) -> Outcome<AppEffect> {
        let (scale, chosen) = (self.speed_scale(), self.chosen_speed());
        let next = match event {
            SpeedEvent::Level(n) if (1..=crate::speeds::LEVELS as u8).contains(&n) => Some(Chosen::Level(n)),
            SpeedEvent::Level(_) => None,
            SpeedEvent::Up => scale.stepped(chosen, true),
            SpeedEvent::Down => scale.stepped(chosen, false),
        };
        match next {
            Some(next) if next != chosen => {
                self.speeds.set(scale.surface(), next);
                Outcome::none()
            }
            Some(_) => Outcome::Ignored(Ignored::Unchanged),
            None => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn follow_speed(&mut self) {
        let speed = self.speed_scale().speed(self.chosen_speed());
        if speed != self.playback.speed() {
            let _ = self.playback.step(PlaybackEvent::Speed(speed));
        }
    }

    pub fn sample(&self) -> Option<Sample> {
        self.playback.sample()
    }

    fn playhead(&self, extent: playback_clock::Extent) -> i32 {
        self.sample().map_or(extent.first, |sample| (sample.position.floor() as i32).clamp(extent.first, extent.last))
    }

    pub fn pages(&self) -> &Pages {
        &self.pages
    }

    pub fn set_grid(&mut self, grid: GridMetrics) {
        if self.grid != grid {
            self.grid = grid;
            self.changes.count += 1;
        }
    }

    pub fn set_recording_presets(&mut self, presets: Vec<crate::layout::PresetEntry>) {
        self.changes.count += u64::from(self.pages.set_recording_presets(presets));
    }

    pub fn layouts(&self) -> &Persisted<PagesDocument> {
        &self.layouts
    }

    pub fn frames(&self) -> &Frames {
        &self.frames
    }

    pub fn export(&self) -> &Export {
        &self.export
    }

    pub fn update(&self) -> &Update {
        &self.update
    }

    pub fn leaving(&self) -> &Leaving {
        &self.leaving
    }

    pub fn settings(&self) -> &Persisted<Settings> {
        &self.settings
    }

    pub fn session(&self) -> &Folders {
        &self.session
    }

    pub fn folders(&self) -> Folders {
        self.session.over(&self.in_use())
    }

    pub fn in_use(&self) -> Folders {
        self.settings.value().folders.without(&self.set_aside)
    }

    pub fn folders_asked(&self) -> Option<Token> {
        self.asked.as_ref().map(|(token, _)| *token)
    }

    pub fn asked_folders(&self) -> Option<&Folders> {
        self.asked.as_ref().map(|(_, folders)| folders)
    }

    pub fn theme(&self) -> &ThemeEditor {
        &self.theme
    }

    pub fn input(&self) -> &Input {
        &self.input
    }

    pub fn keymap(&self) -> &crate::keys::Keymap {
        self.input.keymap()
    }

    pub fn game_keys(&self) -> &crate::keys::GameDefaults {
        &self.game_keys.defaults
    }

    pub fn slot_mode(&self, slot: u8) -> Option<&str> {
        self.game_keys.modes.get(&slot).map(String::as_str)
    }

    fn sync_keys(&mut self, always: bool) {
        let overrides = &self.settings.value().keys;
        if always || *overrides != self.keys_from {
            self.keys_from = overrides.clone();
            self.input.set_keymap(crate::keys::Keymap::resolve(&self.keys_from, &self.game_keys.defaults));
        }
    }

    pub fn details(&self) -> &Details {
        &self.details
    }

    pub fn header(&self, role: Role) -> Option<&Header> {
        self.headers.get(&role).map(|(_, header)| header)
    }

    pub fn followed(&self, role: Role) -> Followed<'_> {
        self.header(role).map_or(Followed::Player, Header::followed)
    }

    pub fn header_choosing(&self, role: Role) -> bool {
        self.header(role).is_some_and(|header| matches!(header.state(), crate::country::HeaderCountry::Choosing { .. }))
    }

    pub fn header_resolving(&self) -> bool {
        self.headers.values().any(|(_, header)| {
            matches!(
                header.state(),
                crate::country::HeaderCountry::Choosing { .. }
                    | crate::country::HeaderCountry::Picked { check: crate::country::Check::Asking(_), .. }
                    | crate::country::HeaderCountry::Gone { check: crate::country::Check::Asking(_), .. }
            )
        })
    }

    pub fn role_for(&self, reads: Reads) -> Role {
        match reads {
            Reads::Shown => self.campaigns.shown_role().unwrap_or(Role(0)),
            Reads::Role(role) => role,
        }
    }

    pub fn resolve_country(&self, placement: &crate::layout::Placement, player: Option<&str>) -> Option<crate::layout::ResolvedCountry> {
        let role = self.role_for(placement.reads);
        self.pages.catalogue().resolve_country(placement, self.followed(role), player)
    }

    pub fn files(&self) -> &FileJobs {
        &self.files
    }

    pub fn notices(&self) -> &Notices {
        &self.notices
    }

    pub fn map(&self) -> &Map {
        &self.map
    }

    pub fn popout(&self) -> &PopOut {
        &self.popout
    }

    pub fn map_place(&self) -> Option<MapSurface> {
        self.place
    }

    pub fn map_shows(&self, surface: MapSurface) -> Shows {
        match self.place {
            Some(place) if place == surface => Shows::Live,
            Some(place) => Shows::Plate { at: place },
            None => Shows::Nothing,
        }
    }

    pub fn map_borrowed(&self) -> Borrow {
        self.borrowed
    }

    pub fn headers(&self) -> impl Iterator<Item = (Role, &Header)> {
        self.headers.iter().map(|(role, (_, header))| (*role, header))
    }

    pub fn timeline_span(&self) -> Option<playback_clock::Extent> {
        self.timeline_span
    }

    pub fn map_observer(&self) -> (Option<&str>, Option<u32>) {
        self.observer_for(self.campaigns.shown_role())
    }

    fn observer_for(&self, role: Option<Role>) -> (Option<&str>, Option<u32>) {
        let header = role.and_then(|role| self.header(role));
        match header.and_then(|header| header.asked().selection()) {
            Some((tag, slot)) => (Some(tag), Some(slot)),
            None => (None, role.and_then(|role| self.campaigns.slot(role)?.shown()?.1.player_slot)),
        }
    }

    pub fn map_options(&self) -> ViewerOptions {
        self.map_options_for(self.campaigns.shown_role())
    }

    fn map_options_for(&self, role: Option<Role>) -> ViewerOptions {
        let kept = self.map.kept().options.clone().unwrap_or_default();
        let (country, country_slot) = self.observer_for(role);
        let observed = self.map.feedback().observed.as_ref().map(|observed| observed.sequence);
        ViewerOptions { country: country.map(str::to_owned), country_slot, fog: self.settings.value().map.fog, observed, ..kept }
    }

    pub fn map_write(&self) -> MapWrite {
        use crate::document::Save;
        let why = match self.settings.state() {
            Save::Failed { why, .. } => Some(why.clone()),
            _ => None,
        };
        MapWrite { status: self.settings.status(), why, unsaved: self.settings.value().map.choices.differing(&self.settings.disk().map.choices) }
    }

    pub fn expanded(&self) -> Option<PlacementId> {
        let page = self.pages.shown();
        if matches!(self.pages.edit(page), crate::pages::Edit::Editing { .. }) {
            return None;
        }
        self.expanded.get(page).copied().filter(|id| self.pages.placement(*id).is_some())
    }

    fn expand(&mut self, event: crate::frame::Expand) -> Outcome<AppEffect> {
        use crate::frame::Expand;
        let page = self.pages.shown().clone();
        match event {
            Expand::Toggle(id) => {
                if self.pages.placement(id).is_none() {
                    return Outcome::refuse(crate::pages::NO_WIDGET);
                }
                if self.campaigns.shown().is_none() || matches!(self.pages.edit(&page), crate::pages::Edit::Editing { .. }) {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                if self.expanded.get(&page) == Some(&id) {
                    self.expanded.remove(&page);
                    return Outcome::none();
                }
                self.expanded.insert(page, id);
                Outcome::Applied(self.input.step(InputEvent::Focus(Surface::Widget(id))).effects().into_iter().map(AppEffect::Input).collect())
            }
            Expand::Restore => match self.expanded.remove(&page) {
                Some(_) => Outcome::none(),
                None => Outcome::Ignored(Ignored::Unchanged),
            },
        }
    }

    fn follow_expanded(&mut self) {
        let recording = self.campaigns.shown().map(|(recording, _)| recording.id.clone());
        if recording != self.expanded_for {
            self.expanded.clear();
            self.expanded_for = recording;
        }
        let pages = &self.pages;
        self.expanded.retain(|page, id| pages.placements_of(page).is_some_and(|placed| placed.iter().any(|placement| placement.id == *id)));
    }

    pub fn arrangement(&self) -> crate::layout::Arrangement {
        self.arranged(self.pages.placements())
    }

    pub fn arranged(&self, placements: &[crate::layout::Placement]) -> crate::layout::Arrangement {
        crate::layout::arranged(placements, self.width, self.grid, |placement| self.pages.catalogue().least_rows(&placement.view))
    }

    pub fn room(&self) -> [u32; 2] {
        self.room
    }

    pub fn page_room(&self) -> crate::layout::Room {
        crate::layout::Room::new(self.width as f32, self.grid)
    }

    pub fn interface_scale(&self) -> u16 {
        crate::settings::fitted_scale(self.settings.value().map.interface_scale, self.room)
    }

    pub fn stepped_interface_scale(&self, steps: i32) -> Option<u16> {
        let applied = self.interface_scale();
        let scales = crate::settings::INTERFACE_SCALES.into_iter().filter(|scale| crate::settings::interface_fits(*scale, self.room));
        let count = steps.unsigned_abs() as usize;
        if steps > 0 {
            scales.filter(|scale| *scale > applied).take(count).last()
        } else {
            scales.rev().filter(|scale| *scale < applied).take(count).last()
        }
    }

    pub fn unsaved(&self) -> Unsaved {
        use crate::leaving::{Item, Pending};
        let pending = |status: WriteStatus| match status {
            WriteStatus::Saved => None,
            WriteStatus::Saving => Some(Pending::InFlight),
            WriteStatus::Failed => Some(Pending::Failed),
        };
        let mut items: std::collections::BTreeSet<Item> = self.pages.unsaved().into_iter().map(|(page, label)| Item::Page { page, label }).collect();
        items.extend(self.theme.unsaved().map(|name| Item::Theme { name: name.to_owned() }));
        let settings = if self.asked.is_some() { WriteStatus::Saving } else { self.settings.status() };
        let writes = [(Settings::NAME, settings), (PagesDocument::NAME, self.layouts.status()), (CampaignNotes::NAME, self.notes.status()), (Shelf::NAME, self.simulator.shelf().status())];
        items.extend(writes.into_iter().filter_map(|(document, status)| pending(status).map(|state| Item::Write { document, state })));
        let file = match self.files.state() {
            crate::files::Files::Busy { job, .. } if self.files.saving() => Some((crate::files::job_name(job), Pending::InFlight)),
            crate::files::Files::Failed { job, .. } => Some((crate::files::job_name(job), Pending::Failed)),
            crate::files::Files::Busy { .. } | crate::files::Files::Idle => None,
        };
        let edit = match self.edits.task() {
            crate::library::Task::Running { job, .. } => Some((job.named(), Pending::InFlight)),
            crate::library::Task::Failed { job, .. } => Some((job.named(), Pending::Failed)),
            crate::library::Task::Idle | crate::library::Task::Warned { .. } => None,
        };
        items.extend(file.into_iter().chain(edit).map(|(job, state)| Item::File { job, state }));
        items.extend(match self.export.state() {
            Exporting::Running { .. } | Exporting::Saving { .. } => Some(Item::Export { failed: false }),
            Exporting::Failed { .. } => Some(Item::Export { failed: true }),
            _ => None,
        });
        Unsaved { items }
    }

    pub fn prompt(&self) -> Option<Prompt> {
        match &self.leaving {
            Leaving::Asking { kind, unsaved } => Some(unsaved.prompt(*kind)),
            Leaving::Finishing { kind, now, .. } => Some(now.finishing(*kind)),
            _ => None,
        }
    }

    fn shown(&self) -> Shown {
        self.campaigns.shown().map(|(recording, branch)| (recording.id.clone(), recording.revision.clone(), branch.id))
    }

    pub fn step(&mut self, event: AppEvent) -> Outcome<AppEffect> {
        let area = event.area();
        let clock_only = matches!(event, AppEvent::Tick(_) | AppEvent::Playback(PlaybackEvent::ScrubMove(_)));
        self.changes.beside_clock = !clock_only;
        let outcome = if self.leaving != Leaving::Staying && !event.while_leaving() { Outcome::refuse(crate::leaving::LEAVING_NOW) } else { self.apply(event) };
        self.pages.follow_widgets(&self.settings.value().widgets);
        self.sync_keys(false);
        let changed = if let Outcome::Refused(refusal) = &outcome {
            self.notices.step(NoticeEvent::Raise(Notice::refusal(area, refusal.0.clone())));
            true
        } else if outcome.applied() {
            self.notices.step(NoticeEvent::Applied(area.into())).applied() || self.changes.beside_clock
        } else {
            false
        };
        self.changes.count += u64::from(changed);
        outcome
    }

    pub fn changes(&self) -> u64 {
        self.changes.count
    }

    fn apply(&mut self, event: AppEvent) -> Outcome<AppEffect> {
        let shown = self.shown();
        let role = self.campaigns.shown_role();
        let mut at = self.sample().map(|sample| (sample.branch, sample.hour()));
        let settings = self.settings.value().clone();
        let from = self.location;
        let mut effects = match self.route(event).split() {
            Ok(effects) => effects,
            Err(outcome) => return outcome,
        };
        if matches!(self.location, Location::Settings(_)) && !matches!(from, Location::Settings(_)) {
            self.back = from;
        }
        if role != self.campaigns.shown_role() {
            at = None;
            if !self.details.windows().is_empty() {
                effects.extend(self.detailed(DetailsEvent::Shown(None)).effects());
            }
        }
        self.settle(shown, at, &settings, &mut effects);
        Outcome::Applied(effects)
    }

    fn settle(&mut self, shown: Shown, at: Option<(u64, i32)>, settings: &Settings, effects: &mut Vec<AppEffect>) {
        self.follow_settings(settings, effects);
        self.follow_shown(shown, effects);
        self.follow_details(effects);
        self.follow_header(at, effects);
        self.follow_maps(effects);
        self.follow_export(effects);
        loop {
            self.follow_layout_save(effects);
            self.follow_frames();
            if !self.follow_leaving(effects) {
                break;
            }
        }
        self.follow_expanded();
        self.follow_grab(effects);
        self.follow_speed();
        self.follow_simulator(effects);
    }

    fn follow_simulator(&mut self, effects: &mut Vec<AppEffect>) {
        if self.page() == Location::Simulator {
            let source = self.campaigns.shown().map(|(recording, _)| recording.id.clone());
            effects.extend(self.simulator.follow(source.as_ref()).into_iter().map(AppEffect::Simulator));
        }
    }

    fn follow_details(&mut self, effects: &mut Vec<AppEffect>) {
        let shown = self.shown().map(|(recording, revision, branch)| crate::details::Shown { recording, revision, branch });
        if self.details.shown() != shown.as_ref() {
            let done = self.details.step(DetailsEvent::Shown(shown)).effects();
            for effect in done {
                self.detail_effect(effect, effects);
            }
        }
    }

    fn detailed(&mut self, event: DetailsEvent) -> Outcome<AppEffect> {
        let done = match self.details.step(event).split() {
            Ok(done) => done,
            Err(outcome) => return outcome,
        };
        let mut out = Vec::new();
        for effect in done {
            self.detail_effect(effect, &mut out);
        }
        Outcome::Applied(out)
    }

    fn detail_effect(&mut self, effect: DetailsEffect, out: &mut Vec<AppEffect>) {
        let focus = |app: &mut App, to: Surface, out: &mut Vec<AppEffect>| out.extend(app.input.step(InputEvent::Focus(to)).effects().into_iter().map(AppEffect::Input));
        match effect {
            DetailsEffect::Focus(id) => focus(self, Surface::Detail(id), out),
            DetailsEffect::Closed { ids, back } => {
                if let Surface::Detail(at) = self.input.focus()
                    && ids.contains(&at)
                {
                    let to = self.returned(back);
                    focus(self, to, out);
                }
            }
            DetailsEffect::Pause => {
                let _ = self.playback.step(PlaybackEvent::Pause);
            }
            DetailsEffect::Resume => {
                let _ = self.playback.step(PlaybackEvent::Play);
            }
        }
    }

    fn returned(&self, back: Origin) -> Surface {
        match back {
            Origin::Widget { placement, .. } if self.pages.placement(placement).is_some() => Surface::Widget(placement),
            Origin::Widget { .. } if self.location == Location::Analytics => Surface::Dashboard,
            Origin::Detail { id, .. } if self.details.window(id).is_some_and(|window| window.seen) => Surface::Detail(id),
            Origin::Map if self.location == Location::Map => Surface::Map(0),
            Origin::Widget { .. } | Origin::Detail { .. } | Origin::Map | Origin::Chrome => Surface::Chrome,
        }
    }

    pub(crate) fn map_input(&self) -> Option<Surface> {
        if !matches!(self.map.state(), crate::map::MapView::Ready { .. }) {
            return None;
        }
        match self.place? {
            MapSurface::Page => Some(Surface::Map(0)),
            MapSurface::PopOut => Some(Surface::Map(1)),
            MapSurface::Widget(_) | MapSurface::Battle => None,
        }
    }

    fn follow_grab(&mut self, effects: &mut Vec<AppEffect>) {
        if self.input.grab().is_some() && self.input.grab() != self.map_input() {
            effects.extend(self.release_grab());
        }
    }

    fn release_grab(&mut self) -> Vec<AppEffect> {
        match self.input.grab() {
            Some(surface) => self.input.step(InputEvent::Grab { surface, on: false }).effects().into_iter().map(AppEffect::Input).collect(),
            None => Vec::new(),
        }
    }

    fn campaigned(&mut self, role: Role, event: CampaignEvent) -> Outcome<AppEffect> {
        let opened = matches!(event, CampaignEvent::Opened { .. }) && !self.campaigns.slot(role).is_some_and(|slot| matches!(slot.state(), Campaign::Open { following: Some(_), .. }));
        let chosen = match event {
            CampaignEvent::ChooseBranch(branch) => Some(branch),
            _ => None,
        };
        let lost = |app: &App| app.campaigns.slot(role).is_some_and(|slot| matches!(slot.state(), Campaign::Open { lost: true, .. }));
        let (refused, was_lost) = (match &event {
            CampaignEvent::NotRepointed { why, .. } => Some(why.clone()),
            _ => None,
        }, lost(self));
        let outcome = self.campaigns.step(role, event).map(|effect| AppEffect::Campaign(role, effect));
        if let Some((held, launch)) = &self.launch
            && *held == role
            && self.campaigns.slot(role).is_none_or(|slot| slot.path() != Some(&launch.recording) || matches!(slot.state(), Campaign::Failed { .. }))
        {
            self.launch = None;
        }
        let about = crate::notice::About::Fact(format!("moved {}", role.0));
        match (refused.filter(|_| outcome.applied()), was_lost, lost(self)) {
            (Some(why), false, true) => {
                self.notices.step(NoticeEvent::Raise(Notice { about, text: why, dismissal: crate::notice::Dismissal::ByUser }));
            }
            (_, true, false) => {
                self.notices.step(NoticeEvent::End(about));
            }
            _ => {}
        }
        if let (Some(branch), true) = (chosen, outcome.applied()) {
            let Some(id) = self.campaigns.slot(role).and_then(Slot::selection).map(|selection| selection.recording) else { return outcome };
            let next = self.notes.value().edited(NoteEdit::Branch(id, Some(branch)));
            let mut effects = outcome.effects();
            effects.extend(self.change_notes(next).effects());
            return Outcome::Applied(effects);
        }
        if !(opened && outcome.applied()) {
            return outcome;
        }
        let mut effects = outcome.effects();
        let restored = if self.launch.as_ref().is_some_and(|(held, launch)| *held == role && !launch.joins.is_empty()) {
            Vec::new()
        } else {
            self.restore(role)
        };
        if restored.is_empty() {
            effects.extend(self.launched(role));
        }
        effects.extend(restored);
        Outcome::Applied(effects)
    }

    fn route(&mut self, event: AppEvent) -> Outcome<AppEffect> {
        let leaves_shown = matches!(event, AppEvent::Load(_) | AppEvent::Open(_) | AppEvent::Launch(_) | AppEvent::Show(_) | AppEvent::Campaign(_, CampaignEvent::Close));
        let remembered = if leaves_shown && self.leaving == Leaving::Staying { self.remember(false) } else { Vec::new() };
        match self.routed(event) {
            Outcome::Applied(effects) => Outcome::Applied(remembered.into_iter().chain(effects).collect()),
            outcome if remembered.is_empty() => outcome,
            _ => Outcome::Applied(remembered),
        }
    }

    fn routed(&mut self, event: AppEvent) -> Outcome<AppEffect> {
        match event {
            AppEvent::Go(location) => {
                if self.location == location {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.location = location;
                Outcome::none()
            }
            AppEvent::Simulator(SimulatorEvent::Write(SaveEvent::Change(_))) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Simulator(event) => self.simulator.step(event).map(AppEffect::Simulator),
            AppEvent::Load(path) => {
                let (role, outcome) = self.campaigns.load(path);
                outcome.map(|effect| AppEffect::Campaign(role, effect))
            }
            AppEvent::Open(path) => {
                if self.location == Location::Map && self.campaigns.shown().is_none() {
                    let folders = self.folders();
                    if folders.game.is_none() || folders.user.is_none() {
                        self.location = Location::Analytics;
                    }
                }
                let (role, loaded) = self.campaigns.load(path);
                let shown = self.campaigns.show(role);
                match (loaded, shown) {
                    (Outcome::Refused(refusal), _) | (_, Outcome::Refused(refusal)) => Outcome::Refused(refusal),
                    (Outcome::Ignored(ignored), Outcome::Ignored(_)) => Outcome::Ignored(ignored),
                    (loaded, _) => Outcome::Applied(loaded.effects().into_iter().map(|effect| AppEffect::Campaign(role, effect)).collect()),
                }
            }
            AppEvent::Launch(launch) => {
                let (role, loaded) = self.campaigns.load(launch.recording.clone());
                let shown = self.campaigns.show(role);
                self.launch = Some((role, *launch));
                match (loaded, shown) {
                    (Outcome::Refused(refusal), _) | (_, Outcome::Refused(refusal)) => {
                        self.launch = None;
                        Outcome::Refused(refusal)
                    }
                    _ if self.campaigns.slot(role).and_then(Slot::shown).is_some() => Outcome::Applied(self.launched(role)),
                    (loaded, _) => Outcome::Applied(loaded.effects().into_iter().map(|effect| AppEffect::Campaign(role, effect)).collect()),
                }
            }
            AppEvent::Show(role) => self.campaigns.show(role).map(|effect| AppEffect::Campaign(role, effect)),
            AppEvent::Campaign(_, CampaignEvent::ChooseJoin { .. } | CampaignEvent::Rejoin(_)) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Campaign(role, CampaignEvent::Superseded { revision, .. }) => {
                let hour = self.sample().filter(|_| self.campaigns.shown_role() == Some(role)).map(|sample| sample.hour());
                self.campaigns.step(role, CampaignEvent::Superseded { revision, hour }).map(|effect| AppEffect::Campaign(role, effect))
            }
            AppEvent::Campaign(role, event) if crate::machine::Event::reply(&event).is_some() => {
                let outcome = self.campaigned(role, event);
                self.assigned(role, outcome)
            }
            AppEvent::Campaign(role, event) => self.campaigned(role, event),
            AppEvent::Assign(id, path) => self.assign(id, path),
            AppEvent::ChooseJoin { role, segment, parent } => {
                let Some((recording, _)) = self.campaigns.slot(role).and_then(Slot::shown) else { return Outcome::refuse(crate::session::NO_CAMPAIGN) };
                let next = self.notes.value().edited(NoteEdit::Join(recording.id.clone(), recording.join_key(&segment), parent.clone()));
                if let Err(refusal) = Document::check(&next) {
                    return Outcome::Refused(refusal);
                }
                let outcome = self.campaigns.step(role, CampaignEvent::ChooseJoin { segment, parent });
                let Outcome::Applied(effects) = outcome else { return outcome.map(|effect| AppEffect::Campaign(role, effect)) };
                let mut out: Vec<AppEffect> = effects.into_iter().map(|effect| AppEffect::Campaign(role, effect)).collect();
                out.extend(self.change_notes(next).effects());
                Outcome::Applied(out)
            }
            AppEvent::Header(_, HeaderEvent::At { .. } | HeaderEvent::Reset | HeaderEvent::Choose { .. }) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Header(role, HeaderEvent::Pick { tag, slot }) => {
                let at = self.sample().filter(|_| self.campaigns.shown_role() == Some(role)).map(|sample| (sample.branch, sample.hour()));
                match (self.headers.get_mut(&role), at) {
                    (Some((_, header)), Some((branch, hour))) => {
                        let outcome = header.step(HeaderEvent::Choose { tag, slot, branch, hour });
                        self.headed(role, outcome)
                    }
                    (Some(_), None) => Outcome::refuse(crate::country::NO_HOUR),
                    (None, _) => Outcome::refuse(crate::session::NO_CAMPAIGN),
                }
            }
            AppEvent::Header(role, event) => match self.headers.get_mut(&role) {
                Some((_, header)) => {
                    let outcome = header.step(event);
                    self.headed(role, outcome)
                }
                None if crate::machine::Event::reply(&event).is_some() => Outcome::Ignored(Ignored::Stale),
                None => Outcome::refuse(crate::session::NO_CAMPAIGN),
            },
            AppEvent::Map(_, MapEvent::Open | MapEvent::Close | MapEvent::Shows(_)) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::PopOut(PopOutEvent::Open) if self.showing().is_none() => Outcome::refuse(NOTHING_TO_POP_OUT),
            AppEvent::PopOut(event) => self.popout.step(event).map(AppEffect::PopOut),
            AppEvent::MapHere(id) => {
                let on_page = self.page() == Location::Analytics && self.map_tiles().any(|tile| tile == id);
                if !on_page || self.popout.open() || self.borrowed == Borrow::Show {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                let page = self.pages.shown().clone();
                if self.place == Some(MapSurface::Widget(id)) {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.chosen.insert(page, id);
                Outcome::none()
            }
            AppEvent::Map(_, event) => {
                let key = self.map_key();
                let mut map = self.map.clone();
                let notes = match (&event, self.campaigns.shown()) {
                    (MapEvent::Camera(camera), Some((recording, _))) if camera.aircraft != map.camera().aircraft => Some(self.notes.value().edited(NoteEdit::Aircraft(recording.id.clone(), camera.aircraft.clone()))),
                    _ => None,
                };
                let observed = match (&event, self.campaigns.shown_role()) {
                    (MapEvent::Changed { change: ViewerChange::Observe(country), .. }, Some(role)) if matches!(key, MapSurface::Page | MapSurface::PopOut) => Some((role, country.tag.clone(), country.slot)),
                    _ => None,
                };
                let fog = matches!(event, MapEvent::Changed { change: ViewerChange::Toggle(MapSetting::Fog), .. }).then(|| crate::map_settings::MapChange::Fog(!self.settings.value().map.fog));
                if let Some(Err(refusal)) = notes.as_ref().map(Document::check) {
                    return Outcome::Refused(refusal);
                }
                let outcome = map.step(event).map(|effect| AppEffect::Map(key, effect));
                if outcome.applied() {
                    self.map = map;
                }
                let outcome = match (outcome, notes) {
                    (Outcome::Applied(mut effects), Some(next)) => {
                        effects.extend(self.change_notes(next).effects());
                        Outcome::Applied(effects)
                    }
                    (outcome, _) => outcome,
                };
                let outcome = match (outcome, fog) {
                    (Outcome::Applied(mut effects), Some(fog)) => {
                        effects.extend(self.apply(AppEvent::MapChoice(fog)).effects());
                        Outcome::Applied(effects)
                    }
                    (outcome, _) => outcome,
                };
                match (outcome, observed) {
                    (Outcome::Applied(mut effects), Some((role, tag, slot))) => {
                        effects.extend(self.apply(AppEvent::Header(role, HeaderEvent::Pick { tag, slot })).effects());
                        Outcome::Applied(effects)
                    }
                    (outcome, _) => outcome,
                }
            }
            AppEvent::Files(FilesEvent::Start(Job::ImportTheme { .. })) if self.theme != ThemeEditor::Closed => Outcome::refuse(FINISH_THEME),
            AppEvent::Files(FilesEvent::Retry) if matches!(self.files.job(), Some(Job::ImportTheme { .. })) && self.theme != ThemeEditor::Closed => Outcome::refuse(FINISH_THEME),
            AppEvent::Files(FilesEvent::StartUnder(..)) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Files(FilesEvent::Start(job @ Job::StoreImage { .. })) => {
                let Job::StoreImage { use_for, .. } = &job else { unreachable!("matched above") };
                let under = self.settings.value().choice(use_for, self.theme.draft());
                self.files.step(FilesEvent::StartUnder(job, under)).map(AppEffect::Files)
            }
            AppEvent::Files(FilesEvent::Retry) if matches!(self.files.state(), crate::files::Files::Failed { job: Job::StoreImage { .. }, .. }) => {
                let Some(job) = self.files.job().cloned() else { unreachable!("matched above") };
                let Job::StoreImage { use_for, .. } = &job else { unreachable!("matched above") };
                let under = self.settings.value().choice(use_for, self.theme.draft());
                self.files.step(FilesEvent::StartUnder(job, under)).map(AppEffect::Files)
            }
            AppEvent::Files(FilesEvent::Stored { token, image }) if self.files.awaiting().contains(&token) => {
                let Some(Job::StoreImage { use_for, from }) = self.files.job().cloned() else { return self.files.step(FilesEvent::Stored { token, image }).map(AppEffect::Files) };
                let label = crate::files::label(&from);
                let backdrop = matches!(use_for, crate::files::ImageUse::Backdrop | crate::files::ImageUse::MainBackdrop);
                let moved = self.files.under().is_some_and(|under| *under != self.settings.value().choice(&use_for, self.theme.draft()));
                let next = if backdrop || !moved { self.settings.value().with_image(image.clone(), &label, &use_for) } else { self.settings.value().clone() };
                if let Err(refusal) = Document::check(&next) {
                    return self.files.step(FilesEvent::NotDone { token, why: refusal.0 }).map(AppEffect::Files);
                }
                let draft = self.theme.draft().cloned().filter(|_| backdrop && !moved).map(|mut draft| {
                    let chosen = crate::settings::Backdrop::Image(image.clone());
                    let same = crate::look::ground(&draft);
                    match use_for {
                        crate::files::ImageUse::MainBackdrop => draft.style.main.get_or_insert(same).backdrop = chosen,
                        _ => draft.style.backdrop = chosen,
                    }
                    draft
                });
                let unused = (moved || (backdrop && draft.is_none())).then(|| Notice { about: crate::notice::About::Fact(format!("kept image {image}")), text: crate::files::not_chosen(&label, backdrop), dismissal: crate::notice::Dismissal::ByUser });
                let mut out: Vec<AppEffect> = match self.files.step(FilesEvent::Stored { token, image }).split() {
                    Ok(effects) => effects.into_iter().map(AppEffect::Files).collect(),
                    Err(outcome) => return outcome,
                };
                if next != *self.settings.value() {
                    out.extend(self.settings.step(SaveEvent::Change(next)).effects().into_iter().map(AppEffect::Settings));
                }
                if let Some(draft) = draft {
                    out.extend(self.theme_step(ThemeEvent::Edit(draft)).unwrap_or_default());
                }
                if let Some(notice) = unused {
                    self.notices.step(NoticeEvent::Raise(notice));
                }
                Outcome::Applied(out)
            }
            AppEvent::Files(event) => {
                let imported = match &event {
                    FilesEvent::Imported { theme, .. } => Some(theme.clone()),
                    _ => None,
                };
                let effects = match self.files.step(event).split() {
                    Ok(effects) => effects,
                    Err(outcome) => return outcome,
                };
                match imported {
                    Some(theme) if self.theme == ThemeEditor::Closed => {
                        let half = crate::settings::Half::Dark;
                        self.theme.step(ThemeEvent::Begin { base: None, draft: theme, half });
                        self.location = self.back();
                    }
                    Some(theme) => {
                        let about = crate::notice::About::Fact(format!("imported theme {}", theme.id));
                        self.notices.step(NoticeEvent::Raise(Notice { about, text: crate::files::not_opened(&theme.name), dismissal: crate::notice::Dismissal::ByUser }));
                    }
                    None => {}
                }
                Outcome::Applied(effects.into_iter().map(AppEffect::Files).collect())
            }
            AppEvent::Notice(NoticeEvent::Raise(_) | NoticeEvent::Applied(_)) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Notice(event) => self.notices.step(event).map(|never| match never {}),
            AppEvent::Library(LibraryEvent::SetFolder(_) | LibraryEvent::Clear) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Library(event) => {
                let listed = matches!(event, LibraryEvent::Listed { .. } | LibraryEvent::Looked { .. });
                let outcome = self.library.step(event).map(AppEffect::Library);
                if listed && outcome.applied() {
                    let mut effects = outcome.effects();
                    effects.extend(self.relocate());
                    return Outcome::Applied(effects);
                }
                outcome
            }
            AppEvent::Edits(event) => {
                let rename = match (&event, self.edits.task()) {
                    (EditsEvent::Done { result, .. }, Task::Running { job: EditJob::Rename { recording, path, .. }, .. }) => Some((recording.clone(), path.clone(), result.as_ref().ok().and_then(|done| done.renamed.clone()))),
                    _ => None,
                };
                let outcome = self.edits.step(event).map(AppEffect::Edits);
                if let Some((recording, path, renamed)) = rename && outcome.applied() {
                    let mut effects = outcome.effects();
                    let moved = std::iter::once(path.clone()).chain(renamed.clone()).collect();
                    if let Some(renamed) = renamed && self.notes.value().pinned(&recording, &path) {
                        let next = self.notes.value().edited(NoteEdit::Pin(recording.clone(), path, false)).edited(NoteEdit::Pin(recording, renamed, true));
                        effects.extend(self.change_notes(next).effects());
                    }
                    if let Outcome::Applied(listed) = self.library.step(LibraryEvent::Moved(moved)).map(AppEffect::Library) {
                        effects.extend(listed);
                    }
                    return Outcome::Applied(effects);
                }
                outcome
            }
            AppEvent::Note(NoteEdit::Join(recording, segment, parent)) => {
                let open = self.campaigns.roles().find(|(_, slot)| slot.shown().is_some_and(|(held, _)| held.id == recording)).map(|(role, _)| role);
                match open {
                    Some(role) => self.route(AppEvent::ChooseJoin { role, segment, parent }),
                    None => Outcome::refuse(OPEN_TO_CHOOSE_A_PLAY),
                }
            }
            AppEvent::Note(NoteEdit::Branch(..) | NoteEdit::Place(..) | NoteEdit::Last(_)) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Note(edit) => {
                let next = self.notes.value().edited(edit);
                self.change_notes(next)
            }
            AppEvent::NotesWrite(SaveEvent::Change(_)) | AppEvent::LayoutsWrite(SaveEvent::Change(_)) | AppEvent::SettingsWrite(SaveEvent::Change(_)) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::NotesWrite(event) => self.notes.step(event).map(AppEffect::Notes),
            AppEvent::LayoutsWrite(event) => self.layouts.step(event).map(AppEffect::Layouts),
            AppEvent::SettingsWrite(event) => self.settings.step(event).map(AppEffect::Settings),
            AppEvent::Playback(PlaybackEvent::Open { .. } | PlaybackEvent::Close) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Speeds(event) => self.speeds(event),
            AppEvent::Playback(event) => {
                if let PlaybackEvent::Speed(speed) = event {
                    let scale = self.speed_scale();
                    self.speeds.set(scale.surface(), scale.choose(speed));
                }
                if matches!(event, PlaybackEvent::Play | PlaybackEvent::Pause | PlaybackEvent::Toggle) {
                    let _ = self.details.step(DetailsEvent::Transport);
                }
                self.playback.step(event).map(|never| match never {})
            }
            AppEvent::Details(DetailsEvent::Shown(_) | DetailsEvent::Transport) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Details(DetailsEvent::Seen { id, .. }) => {
                let playing = self.sample().is_some_and(|sample| sample.playing);
                self.detailed(DetailsEvent::Seen { id, playing })
            }
            AppEvent::Details(event) => self.detailed(event),
            AppEvent::Pages(PagesEvent::Change(..) | PagesEvent::CommitAll) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Pages(event) => {
                let restores = matches!(event, PagesEvent::Edit | PagesEvent::Picker | PagesEvent::Add(_) | PagesEvent::AddPreset(_) | PagesEvent::AddRooted { .. } | PagesEvent::AddDrawn(_));
                let page = self.pages.shown().clone();
                let outcome = self.paged(event);
                if restores && outcome.applied() {
                    self.expanded.remove(&page);
                }
                outcome
            }
            AppEvent::Expand(event) => self.expand(event),
            AppEvent::Frames(FramesEvent::Reset { .. } | FramesEvent::Gone(_) | FramesEvent::Chosen(..) | FramesEvent::Shown(_)) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Frames(FramesEvent::Set(id, change)) => {
                if let Err(refusal) = self.assignable(id, &change) {
                    return Outcome::Refused(refusal);
                }
                let single = self.pages.placement(id).is_some_and(|placement| self.pages.catalogue().single_choice(placement, &change));
                self.framed(if single { FramesEvent::Chosen(id, change) } else { FramesEvent::Set(id, change) })
            }
            AppEvent::Frames(event) => self.framed(event),
            AppEvent::ResetWidget(id) => {
                let Some(current) = self.pages.placement(id).cloned() else { return Outcome::refuse(crate::pages::NO_WIDGET) };
                let Some(default) = self.pages.catalogue().reset_target(&current) else {
                    return Outcome::Refused(Refusal(crate::layout::not_installed(&current.view.kind)));
                };
                self.framed(FramesEvent::Reset { current, default })
            }
            AppEvent::ExportOf(target) => {
                let Some((recording, branch)) = self.campaigns.shown() else { return Outcome::refuse(NOTHING_TO_EXPORT) };
                let hour = self.playhead(branch.extent);
                let board = match Board::opening(&target, &self.pages) {
                    Ok(board) => Box::new(board),
                    Err(why) => return Outcome::refuse(why),
                };
                let map = self.map_options();
                let camera = Box::new(CameraSpec { country: map.country.clone(), country_slot: map.country_slot, ..CameraSpec::default() });
                let framed = crate::export::Framed { reader: crate::export::ReaderBinding::shown(&self.campaigns), hour, place: self.map.kept().place, projection_scale: self.map.kept().projection_scale, map: Box::new(map), span: self.timeline_span, camera, board, ..crate::export::Framed::default() };
                let event = ExportEvent::Configure { recording: recording.id.clone(), branch: branch.id, extent: branch.extent, target, framed };
                let outcome = self.export.step(event).map(AppEffect::Export);
                if outcome.applied() {
                    let exports = &self.settings.value().exports;
                    self.export.wear(|job| exports.reopened(job), false);
                }
                outcome
            }
            AppEvent::ExportWidget(id, change) => self.export.change(self.pages.catalogue(), id, change).map(AppEffect::Export),
            AppEvent::ExportToPage(id) => {
                let Exporting::Configuring { job, .. } = self.export.state() else { return Outcome::Ignored(Ignored::NotNow) };
                let Some(tile) = job.framed.board.tile(id) else { return Outcome::refuse(crate::pages::NO_WIDGET) };
                let Some((page, from)) = tile.from.clone().filter(|(page, _)| page == self.pages.shown()) else { return Outcome::refuse(crate::pages::NO_PAGE) };
                let outcome = self.paged(PagesEvent::Change(from, crate::layout::Change::Settings(Box::new(tile.placement.clone()))));
                if outcome.applied() {
                    let saved = self.pages.placements_of(&page).and_then(|held| held.iter().find(|held| held.id == from)).cloned();
                    self.export.saved(id, saved);
                }
                outcome
            }
            AppEvent::ExportPreset(event) => {
                let exports = &self.settings.value().exports;
                let next = match (event, self.export.state()) {
                    (PresetEvent::Use(name), _) => return self.export.wear(|job| exports.wearing(job, &name), true).map(AppEffect::Export),
                    (PresetEvent::Delete(name), _) => exports.forgetting(&name),
                    (PresetEvent::Save(name), Exporting::Configuring { job, .. }) => match exports.named(job, &name) {
                        Ok(next) => next,
                        Err(refusal) => return Outcome::Refused(refusal),
                    },
                    _ => return Outcome::Ignored(Ignored::NotNow),
                };
                self.keep_exports(next)
            }
            AppEvent::Export(ExportEvent::Configure { .. } | ExportEvent::Moved { .. } | ExportEvent::Closed(_)) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Export(event) => {
                let leaving = matches!(event, ExportEvent::Dismiss | ExportEvent::Start);
                let kept = match self.export.state() {
                    Exporting::Configuring { job, .. } if leaving => Some(self.settings.value().exports.remembering(job)),
                    _ => None,
                };
                let outcome = self.export.step(event).map(AppEffect::Export);
                match kept.filter(|_| outcome.applied()) {
                    Some(kept) => {
                        let mut effects = outcome.effects();
                        effects.extend(self.keep_exports(kept).effects());
                        Outcome::Applied(effects)
                    }
                    None => outcome,
                }
            }
            AppEvent::Update(UpdateEvent::Install | UpdateEvent::ChannelChanged) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Update(event) => {
                let failed = matches!(event, UpdateEvent::NotInstalled { .. });
                let told = self.update.told(&event);
                let outcome = self.update.step(event).map(AppEffect::Update);
                if let Some(told) = told.filter(|_| outcome.applied()) {
                    self.notices.step(NoticeEvent::Raise(told.notice()));
                }
                if failed && outcome.applied() {
                    let mut effects = outcome.effects();
                    effects.extend(self.left(LeavingEvent::RestartFailed));
                    return Outcome::Applied(effects);
                }
                outcome
            }
            AppEvent::Leave(Leave::Restart) if self.update.install_refusal().is_some() => Outcome::refuse(self.update.install_refusal().unwrap_or_default().to_owned()),
            AppEvent::Leave(kind) => {
                let remembered = if self.leaving == Leaving::Staying { self.remember(true) } else { Vec::new() };
                let unsaved = self.unsaved();
                match self.leave(LeavingEvent::Request { kind, unsaved }) {
                    Outcome::Applied(effects) => Outcome::Applied(remembered.into_iter().chain(effects).collect()),
                    outcome if remembered.is_empty() => outcome,
                    _ => Outcome::Applied(remembered),
                }
            }
            AppEvent::Leaving(LeavingEvent::Save) if self.theme.unsaved().is_some() => match self.themed(ThemeEvent::Save) {
                Ok(_) => self.leave(LeavingEvent::Save),
                Err(outcome) => outcome,
            },
            AppEvent::Leaving(event @ (LeavingEvent::Stay | LeavingEvent::Discard | LeavingEvent::Save)) => self.leave(event),
            AppEvent::Leaving(_) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Settings(next) => {
                if let Err(refusal) = next.folders.check(self.paths) {
                    return Outcome::Refused(refusal);
                }
                if next.channel != self.settings.value().channel {
                    if let Some(locked) = self.update.channel_locked() {
                        return Outcome::refuse(locked);
                    }
                }
                if let Err(refusal) = self.not_built_in(&next) {
                    return Outcome::Refused(refusal);
                }
                let mut next = next;
                let saved = self.settings.value().folders.clone();
                let asked = (next.folders != saved).then(|| next.folders.changed_from(&saved, self.asked.as_ref().map_or(&saved, |(_, asked)| asked)));
                next.folders = saved;
                let outcome = self.settings.step(SaveEvent::Change(next)).map(AppEffect::Settings);
                match (asked, outcome) {
                    (Some(folders), outcome @ (Outcome::Applied(_) | Outcome::Ignored(Ignored::Unchanged))) => {
                        let mut effects = outcome.effects();
                        let token = self.mint.next();
                        self.asked = Some((token, folders.clone()));
                        self.notices.step(NoticeEvent::Dismiss(crate::notice::About::Fact(FOLDER_REFUSED.into())));
                        effects.push(AppEffect::CheckFolders { token, folders });
                        Outcome::Applied(effects)
                    }
                    (_, outcome) => outcome,
                }
            }
            AppEvent::MapChoice(change) => {
                let mut next = self.settings.value().clone();
                match &change {
                    crate::map_settings::MapChange::Fog(fog) => next.map.fog = *fog,
                    change => next.map.choices = next.map.choices.changed(change),
                }
                self.settings.step(SaveEvent::Change(next)).map(AppEffect::Settings)
            }
            AppEvent::FolderChecked { token, folder, found } => {
                let Some((_, mut asked)) = self.asked.take_if(|(asked, _)| *asked == token) else { return Outcome::Ignored(Ignored::Stale) };
                let about = crate::notice::About::Fact(FOLDER_REFUSED.into());
                let saved = self.settings.value().folders.clone();
                let mut next = self.settings.value().clone();
                let choices = [
                    (&mut asked.game, &saved.game, &mut next.folders.game, &mut self.set_aside.game),
                    (&mut asked.user, &saved.user, &mut next.folders.user, &mut self.set_aside.user),
                    (&mut asked.recordings, &saved.recordings, &mut next.folders.recordings, &mut self.set_aside.recordings),
                ];
                for (chosen, saved, next, aside) in choices {
                    if *chosen != folder || chosen == saved {
                        continue;
                    }
                    match found {
                        FolderFound::Waiting => {}
                        FolderFound::Taken => {
                            next.clone_from(chosen);
                            *aside = None;
                        }
                        FolderFound::Refused(_) => chosen.clone_from(saved),
                    }
                }
                if asked != next.folders {
                    self.asked = Some((token, asked));
                }
                let waiting = folder.as_deref().map(not_answered_yet);
                let said = match found {
                    FolderFound::Waiting => waiting,
                    FolderFound::Refused(why) => Some(why),
                    FolderFound::Taken => {
                        if self.notices.about(&about).is_some_and(|notice| Some(&notice.text) == waiting.as_ref()) {
                            self.notices.step(NoticeEvent::Dismiss(about.clone()));
                        }
                        None
                    }
                };
                if let Some(text) = said {
                    self.notices.step(NoticeEvent::Raise(Notice { about, text, dismissal: crate::notice::Dismissal::ByUser }));
                }
                match self.settings.step(SaveEvent::Change(next)).map(AppEffect::Settings) {
                    Outcome::Ignored(Ignored::Unchanged) => Outcome::none(),
                    outcome => outcome,
                }
            }
            AppEvent::FolderAside(folder) => {
                let previous = self.folders();
                let holds = |saved: &Option<PathBuf>| saved.clone().filter(|saved| *saved == folder);
                let saved = &self.settings.value().folders;
                let aside = Folders { game: holds(&saved.game), user: holds(&saved.user), recordings: holds(&saved.recordings) };
                for (what, path) in aside.named() {
                    if let Some(path) = path {
                        self.notices.step(NoticeEvent::Raise(put_aside(what, path)));
                    }
                }
                self.set_aside = aside.over(&self.set_aside);
                let mut effects = vec![AppEffect::FollowInstall];
                self.follow_folders(&previous, &mut effects);
                Outcome::Applied(effects)
            }
            AppEvent::FoldersShared(shared) => {
                let mut next = self.settings.value().clone();
                let (shared, _) = shared.kept(self.paths);
                next.folders.user = shared.user;
                next.folders.recordings = shared.recordings;
                match self.settings.step(SaveEvent::Change(next)).map(AppEffect::Settings) {
                    Outcome::Ignored(Ignored::Unchanged) => Outcome::none(),
                    outcome => outcome,
                }
            }
            AppEvent::Theme(ThemeEvent::Begin { .. }) if matches!(self.files.state(), crate::files::Files::Busy { job: Job::ImportTheme { .. }, .. }) => Outcome::refuse(WAIT_FOR_IMPORT),
            AppEvent::Theme(event) => match self.theme_step(event) {
                Ok(effects) => Outcome::Applied(effects),
                Err(outcome) => outcome,
            },
            AppEvent::GameKeys(game) => {
                if self.game_keys == game {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.game_keys = game;
                self.sync_keys(true);
                Outcome::none()
            }
            AppEvent::RecordingKey(on) => {
                self.input.set_recording(on);
                Outcome::none()
            }
            AppEvent::Input(InputEvent::Grab { on: true, surface }) if self.map_input() != Some(surface) => Outcome::Ignored(Ignored::NotNow),
            AppEvent::Input(event) => {
                let effects = match self.input.step(event).split() {
                    Ok(effects) => effects,
                    Err(outcome) => return outcome,
                };
                let mut out = Vec::new();
                for effect in effects {
                    if let (InputEffect::Shortcut(shortcut), Leaving::Staying) = (&effect, &self.leaving) {
                        let shortcut = *shortcut;
                        out.extend(self.shortcut(shortcut));
                    }
                    if let InputEffect::Released { pointers, .. } = &effect
                        && pointers.iter().any(|(owner, _, _)| matches!(owner, crate::input::Surface::Chrome | crate::input::Surface::Text(_)))
                    {
                        out.extend(self.playback.step(PlaybackEvent::ScrubEnd).map(|never| match never {}).effects());
                    }
                    out.push(AppEffect::Input(effect));
                }
                Outcome::Applied(out)
            }
            AppEvent::MapBorrowed(borrowed) => {
                if self.borrowed == borrowed {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.borrowed = borrowed;
                Outcome::none()
            }
            AppEvent::Width(width) => {
                if self.width == width {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.width = width;
                Outcome::none()
            }
            AppEvent::Room(room) => {
                if self.room == room {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.room = room;
                Outcome::none()
            }
            AppEvent::TimelineSpan(span) => {
                if self.timeline_span == span {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.timeline_span = span;
                Outcome::none()
            }
            AppEvent::RetryArt => Outcome::Applied(vec![AppEffect::RetryArt]),
            AppEvent::Visible(true) => Outcome::Ignored(Ignored::Unchanged),
            AppEvent::Visible(false) => match (self.playback.step(PlaybackEvent::Pause).map(|never| match never {}), self.release_grab()) {
                (paused, released) if released.is_empty() => paused,
                (_, released) => Outcome::Applied(released),
            },
            AppEvent::Tick(seconds) => {
                let update = self.update.kind();
                let outcomes = [
                    self.playback.step(PlaybackEvent::Tick(seconds)).map(|never| match never {}),
                    self.framed(FramesEvent::Tick(seconds)),
                    self.update.step(UpdateEvent::Tick(seconds)).map(AppEffect::Update),
                    self.leave(LeavingEvent::Tick(seconds)),
                ];
                if !outcomes.iter().any(Outcome::applied) {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                let effected = |outcome: &Outcome<AppEffect>| matches!(outcome, Outcome::Applied(effects) if !effects.is_empty());
                self.changes.beside_clock = outcomes[1].applied() || outcomes[3].applied() || (outcomes[2].applied() && (self.update.kind() != update || effected(&outcomes[2])));
                Outcome::Applied(outcomes.into_iter().flat_map(Outcome::effects).collect())
            }
        }
    }

    fn assignable(&self, id: PlacementId, change: &Change) -> Result<(), Refusal> {
        self.pages.check(id, change)?;
        match change {
            Change::Reads(Reads::Role(role)) => self.campaigns.assignable(*role),
            Change::Settings(placement) => match placement.reads {
                Reads::Role(role) => self.campaigns.assignable(role),
                Reads::Shown => Ok(()),
            },
            _ => Ok(()),
        }
    }

    fn compared_roles(&self) -> BTreeSet<Role> {
        self.pages.placements().iter().filter_map(|placement| match placement.reads {
            Reads::Role(role) => Some(role),
            Reads::Shown => None,
        }).collect()
    }

    pub fn compare(&self) -> Option<Compare> {
        self.comparing(self.compared_roles())
    }

    pub fn history_destination(&self, branch: &crate::session::Branch) -> Option<i32> {
        let hour = self.sample()?.hour();
        if (branch.extent.first..=branch.extent.last).contains(&hour) {
            return None;
        }
        let shown = self.campaigns.shown_role()?;
        let axis = self.compare_with(shown, branch, self.compared_roles()).axis();
        (!(axis.first..=axis.last).contains(&hour)).then_some(branch.extent.last)
    }

    pub fn read_by(&self, reads: Reads) -> Option<(&crate::session::Branch, Option<i32>)> {
        let role = self.role_for(reads);
        let (_, branch) = self.campaigns.slot(role).and_then(Slot::shown)?;
        let now = self.sample().and_then(|sample| self.comparing([role])?.hour(role, sample.position));
        Some((branch, now))
    }

    fn comparing(&self, roles: impl IntoIterator<Item = Role>) -> Option<Compare> {
        let (shown, (_, branch)) = (self.campaigns.shown_role()?, self.campaigns.shown()?);
        Some(self.compare_with(shown, branch, roles))
    }

    fn compare_with(&self, shown: Role, branch: &crate::session::Branch, roles: impl IntoIterator<Item = Role>) -> Compare {
        let alignment = self.pages.document().page(self.pages.shown()).map(|page| page.layout().alignment.clone()).unwrap_or_default();
        let compared: Vec<(Role, &crate::session::Branch)> = roles.into_iter().filter_map(|role| self.campaigns.slot(role).and_then(Slot::shown).map(|(_, branch)| (role, branch))).collect();
        Compare::new(&alignment, (shown, branch), compared)
    }

    fn carried(&self, id: PlacementId, change: Change) -> Change {
        let Some(current) = self.pages.placement(id) else { return change };
        let (reads, time) = match &change {
            Change::Reads(reads) => (*reads, current.time),
            Change::Settings(next) if next.time == current.time => (next.reads, next.time),
            _ => return change,
        };
        let (from, to) = (self.role_for(current.reads), self.role_for(reads));
        if from == to || matches!(time, TimeMode::Follow | TimeMode::Campaign) {
            return change;
        }
        let Some(compare) = self.comparing([from, to]) else { return change };
        let carried = compare.carry(from, to, time).unwrap_or_else(|| {
            let times = self.pages.catalogue().view(&current.view).map(|entry| entry.times.clone()).unwrap_or_default();
            if times.is_empty() || times.contains(&TimeKind::Follow) { TimeMode::Follow } else { TimeMode::Campaign }
        });
        let base = match change {
            Change::Settings(next) => *next,
            _ => current.clone(),
        };
        Change::Settings(Box::new(crate::layout::Placement { reads, time: carried, ..base }))
    }

    fn assign(&mut self, id: PlacementId, path: PathBuf) -> Outcome<AppEffect> {
        if self.pages.placement(id).is_none() {
            return Outcome::refuse(crate::pages::NO_WIDGET);
        }
        if let Some(role) = self.campaigns.holding(&path) {
            if let Err(refusal) = self.campaigns.assignable(role) {
                return Outcome::Refused(refusal);
            }
            self.assigning.retain(|(_, placement)| *placement != id);
            return self.route(AppEvent::Frames(FramesEvent::Set(id, Change::Reads(Reads::Role(role)))));
        }
        let (role, outcome) = self.campaigns.load(path);
        if outcome.applied() {
            self.assigning.retain(|(_, placement)| *placement != id);
            self.assigning.push((role, id));
        }
        outcome.map(|effect| AppEffect::Campaign(role, effect))
    }

    fn assigned(&mut self, role: Role, outcome: Outcome<AppEffect>) -> Outcome<AppEffect> {
        let state = self.campaigns.slot(role).map(Slot::state);
        if matches!(state, Some(Campaign::Opening { .. })) {
            return outcome;
        }
        let (now, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.assigning).into_iter().partition(|(waiting, _)| *waiting == role);
        self.assigning = kept;
        if !matches!(state, Some(Campaign::Open { .. })) || now.is_empty() {
            return outcome;
        }
        let Outcome::Applied(mut effects) = outcome else { return outcome };
        for (_, id) in now {
            effects.extend(self.route(AppEvent::Frames(FramesEvent::Set(id, Change::Reads(Reads::Role(role))))).effects());
        }
        Outcome::Applied(effects)
    }

    fn themed(&self, event: ThemeEvent) -> Result<(ThemeEditor, Settings), Outcome<AppEffect>> {
        let mut trial = self.theme.clone();
        let effects = trial.step(event).split()?;
        let next = effects.into_iter().fold(self.settings.value().clone(), |next, ThemeEffect::Save { theme, replacing }| next.with_theme(theme, replacing.as_deref()));
        Document::check(&next).map_err(Outcome::Refused)?;
        self.not_built_in(&next).map_err(Outcome::Refused)?;
        Ok((trial, next))
    }

    fn theme_step(&mut self, event: ThemeEvent) -> Result<Vec<AppEffect>, Outcome<AppEffect>> {
        let opening = matches!(event, ThemeEvent::Begin { .. });
        let (theme, next) = self.themed(event)?;
        let closing = theme == ThemeEditor::Closed && self.theme != ThemeEditor::Closed;
        self.theme = theme;
        if opening {
            self.location = self.back();
        } else if closing {
            self.back = self.back();
            self.location = Location::Settings(Section::Appearance);
        }
        Ok(self.settings.step(SaveEvent::Change(next)).effects().into_iter().map(AppEffect::Settings).collect())
    }

    fn not_built_in(&self, next: &Settings) -> Result<(), Refusal> {
        let built_in = |theme: &&crate::settings::Theme| crate::look::built_ins().any(|built| built.name.to_lowercase() == theme.name.trim().to_lowercase());
        match next.themes.iter().find(built_in) {
            Some(theme) => Err(Refusal(crate::settings::built_in(&theme.name))),
            None => Ok(()),
        }
    }

    fn framed(&mut self, event: FramesEvent) -> Outcome<AppEffect> {
        let mut frames = self.frames.clone();
        let effects = match frames.step(event).split() {
            Ok(effects) => effects,
            Err(outcome) => return outcome,
        };
        for FramesEffect::Change(id, change) in &effects {
            if let Err(refusal) = self.assignable(*id, change) {
                return Outcome::Refused(refusal);
            }
        }
        self.frames = frames;
        let mut out = Vec::new();
        for FramesEffect::Change(id, change) in effects {
            let change = self.carried(id, change);
            out.extend(self.paged(PagesEvent::Change(id, change)).effects());
        }
        Outcome::Applied(out)
    }

    fn paged(&mut self, event: PagesEvent) -> Outcome<AppEffect> {
        let effects = match self.pages.step_in(event, Some(self.page_room())).split() {
            Ok(effects) => effects,
            Err(outcome) => return outcome,
        };
        let mut out = Vec::new();
        for PagesEffect::Save(document) in effects {
            out.extend(self.layouts.step(SaveEvent::Change(document)).effects().into_iter().map(AppEffect::Layouts));
        }
        Outcome::Applied(out)
    }

    fn restore(&mut self, role: Role) -> Vec<AppEffect> {
        let Some(Campaign::Open { recording, branch, joins, .. }) = self.campaigns.slot(role).map(Slot::state) else { return Vec::new() };
        let Some(saved) = self.notes.value().of(&recording.id).cloned() else { return Vec::new() };
        let chosen = saved.branch.filter(|chosen| chosen != branch && recording.branch(*chosen).is_some());
        let (applicable, skipped) = saved.joins_for(recording);
        let rejoin = (applicable != *joins).then_some(applicable);
        if skipped {
            self.notices.step(NoticeEvent::Raise(Notice {
                about: crate::notice::About::Fact(format!("history choices {}", recording.origin)),
                text: format!("Some saved history choices don’t match {}. BattlePlan used the recorded history for those joins.", recording.name),
                dismissal: crate::notice::Dismissal::ByUser,
            }));
        }
        if let Some(chosen) = chosen {
            self.campaigns.step(role, CampaignEvent::ChooseBranch(chosen));
        }
        match rejoin {
            Some(joins) => self.campaigns.step(role, CampaignEvent::Rejoin(joins)).effects().into_iter().map(|effect| AppEffect::Campaign(role, effect)).collect(),
            None => {
                self.resume = saved.place.map(|place| (role, place));
                Vec::new()
            }
        }
    }

    fn launched(&mut self, role: Role) -> Vec<AppEffect> {
        let Some((_, launch)) = self.launch.as_mut().filter(|(held, _)| *held == role) else { return Vec::new() };
        if !launch.joins.is_empty() {
            if self.campaigns.slot(role).and_then(Slot::joins) != Some(&launch.joins) {
                let effects = self.campaigns.step(role, CampaignEvent::Rejoin(launch.joins.clone())).effects();
                return effects.into_iter().map(|effect| AppEffect::Campaign(role, effect)).collect();
            }
            launch.joins.clear();
        }
        let (branch, hour) = (launch.branch.take(), launch.hour.take());
        let raise = |notices: &mut Notices, about: &str, text: String| {
            notices.step(NoticeEvent::Raise(Notice { about: crate::notice::About::Fact(about.to_owned()), text, dismissal: crate::notice::Dismissal::ByUser }));
        };
        if let Some(branch) = branch {
            let held = self.campaigns.slot(role).and_then(Slot::shown).is_some_and(|(recording, _)| recording.branch(branch).is_some());
            if held {
                self.campaigns.step(role, CampaignEvent::ChooseBranch(branch));
            } else {
                raise(&mut self.notices, "launch branch", no_launch_branch(branch));
            }
        }
        let Some(hour) = hour else { return Vec::new() };
        let Some(shown) = self.campaigns.slot(role).and_then(Slot::shown).map(|(_, shown)| (shown.id, shown.extent)) else { return Vec::new() };
        if (shown.1.first..=shown.1.last).contains(&hour) {
            let header = self.resume.take().filter(|(held, _)| *held == role).and_then(|(_, place)| place.header);
            self.resume = Some((role, crate::session::Place { hour, header }));
        } else {
            raise(&mut self.notices, "launch hour", no_launch_hour(shown.0, hour));
        }
        Vec::new()
    }

    fn keep_exports(&mut self, exports: crate::export::Exports) -> Outcome<AppEffect> {
        let next = Settings { exports, ..self.settings.value().clone() };
        self.settings.step(SaveEvent::Change(next)).map(AppEffect::Settings)
    }

    fn change_notes(&mut self, next: CampaignNotes) -> Outcome<AppEffect> {
        let outcome = self.notes.step(SaveEvent::Change(next)).map(AppEffect::Notes);
        if outcome.applied() {
            self.notes_refused = false;
        }
        outcome
    }

    fn remember(&mut self, last: bool) -> Vec<AppEffect> {
        if self.notes_refused {
            return Vec::new();
        }
        let shown = self.campaigns.shown_role().and_then(|role| self.campaigns.slot(role).map(|slot| (role, slot)));
        let mut next = self.notes.value().clone();
        match shown.map(|(role, slot)| (role, slot.state())) {
            Some((role, Campaign::Open { recording, .. })) => {
                let header = match self.followed(role) {
                    Followed::Country { tag, slot } => Some(crate::session::Pick { tag: tag.to_owned(), slot }),
                    Followed::Player | Followed::Gone { .. } => None,
                };
                let place = self.sample().map(|sample| crate::session::Place { hour: sample.hour(), header });
                next = next.edited(NoteEdit::Place(recording.id.clone(), place));
                if last {
                    next = next.edited(NoteEdit::Last(Some(crate::session::Last { path: recording.path.clone(), recording: recording.id.clone(), location: self.back() })));
                }
            }
            Some((_, Campaign::Opening { .. } | Campaign::Failed { .. })) => {}
            Some((_, Campaign::Empty)) | None if last => next = next.edited(NoteEdit::Last(None)),
            Some((_, Campaign::Empty)) | None => {}
        }
        if next == *self.notes.value() {
            return Vec::new();
        }
        self.change_notes(next).effects()
    }

    fn relocate(&mut self) -> Vec<AppEffect> {
        let entries = self.library.entries();
        let campaigns = &self.campaigns;
        let moves: Vec<(Role, Vec<PathBuf>)> = campaigns
            .roles()
            .filter_map(|(role, slot)| match slot.state() {
                Campaign::Open { recording, .. } => {
                    let free = |path: &PathBuf| campaigns.holding(path).is_none_or(|holder| holder == role);
                    let others = entries.iter().filter(|entry| entry.id == recording.id && entry.path != recording.path && free(&entry.path)).map(|entry| entry.path.clone());
                    Some((role, Some(recording.path.clone()).filter(free).into_iter().chain(others).collect()))
                }
                _ => None,
            })
            .collect();
        moves.into_iter().flat_map(|(role, paths)| self.campaigns.step(role, CampaignEvent::Moved(paths)).effects().into_iter().map(move |effect| AppEffect::Campaign(role, effect))).collect()
    }

    fn shortcut(&mut self, shortcut: Shortcut) -> Vec<AppEffect> {
        use crate::keys::Action;
        let mut next = self.settings.value().clone();
        match shortcut {
            Action::Speed(n) => return self.speeds(SpeedEvent::Level(n)).effects(),
            Action::SpeedUp => return self.speeds(SpeedEvent::Up).effects(),
            Action::SpeedDown => return self.speeds(SpeedEvent::Down).effects(),
            Action::Play => {
                let _ = self.details.step(DetailsEvent::Transport);
                return self.playback.step(PlaybackEvent::Toggle).map(|never| match never {}).effects();
            }
            Action::PageNext => return self.turn_page(true),
            Action::PagePrevious => return self.turn_page(false),
            Action::Sidebar if !self.reviewing_folders() => next.sidebar.shown = !next.sidebar.shown,
            Action::Diagnostics => next.map.diagnostics = !next.map.diagnostics,
            Action::InterfaceLarger | Action::InterfaceSmaller => match self.stepped_interface_scale(if shortcut == Action::InterfaceLarger { 1 } else { -1 }) {
                Some(step) => next.map.interface_scale = step,
                None => return Vec::new(),
            },
            Action::InterfaceReset => next.map.interface_scale = crate::settings::DEFAULT_INTERFACE_SCALE,
            _ => return Vec::new(),
        }
        self.settings.step(SaveEvent::Change(next)).effects().into_iter().map(AppEffect::Settings).collect()
    }

    fn turn_page(&mut self, forward: bool) -> Vec<AppEffect> {
        let document = self.pages.document();
        let places = [Location::Map, Location::Simulator];
        let stops = places.len() + document.pages.len();
        let here = match self.location {
            Location::Map => 0,
            Location::Simulator => 1,
            Location::Analytics => document.pages.iter().position(|page| page.id == document.shown).map_or(0, |at| at + places.len()),
            Location::Settings(_) => return Vec::new(),
        };
        let to = if forward { (here + 1) % stops } else { (here + stops - 1) % stops };
        let Some(page) = to.checked_sub(places.len()).and_then(|at| document.pages.get(at)).map(|page| page.id.clone()) else {
            self.location = places.into_iter().nth(to).unwrap_or(Location::Map);
            return Vec::new();
        };
        self.location = Location::Analytics;
        self.paged(PagesEvent::Show(page)).effects()
    }

    fn leave(&mut self, event: LeavingEvent) -> Outcome<AppEffect> {
        match self.leaving.step(event).split() {
            Ok(effects) => Outcome::Applied(self.carry_out(effects)),
            Err(outcome) => outcome,
        }
    }

    fn left(&mut self, event: LeavingEvent) -> Vec<AppEffect> {
        self.leave(event).effects()
    }

    fn carry_out(&mut self, effects: Vec<LeavingEffect>) -> Vec<AppEffect> {
        let mut out = Vec::new();
        for effect in effects {
            match effect {
                LeavingEffect::Exit => out.push(AppEffect::Exit),
                LeavingEffect::NotRestarted(open) => {
                    let why = format!("{} {}. {}", crate::leaving::NOT_RESTARTED, open.unfinished(), crate::leaving::RESTART_LATER);
                    self.notices.step(NoticeEvent::Raise(Notice::refusal("leaving", why)));
                }
                LeavingEffect::CancelExport => out.extend(self.export.step(ExportEvent::Cancel).effects().into_iter().map(AppEffect::Export)),
                LeavingEffect::Restart => match self.update.step(UpdateEvent::Install) {
                    Outcome::Applied(effects) => out.extend(effects.into_iter().map(AppEffect::Update)),
                    outcome => {
                        if let Outcome::Refused(refusal) = outcome {
                            self.notices.step(NoticeEvent::Raise(Notice::refusal("update", refusal.0)));
                        }
                        out.extend(self.left(LeavingEvent::RestartFailed));
                    }
                },
                LeavingEffect::SaveAll => {
                    out.extend(self.paged(PagesEvent::CommitAll).effects());
                    if self.theme.unsaved().is_some() {
                        out.extend(self.theme_step(ThemeEvent::Save).unwrap_or_default());
                    }
                    out.extend(self.settings.step(SaveEvent::Retry).effects().into_iter().map(AppEffect::Settings));
                    out.extend(self.layouts.step(SaveEvent::Retry).effects().into_iter().map(AppEffect::Layouts));
                    out.extend(self.notes.step(SaveEvent::Retry).effects().into_iter().map(AppEffect::Notes));
                    out.extend(self.simulator.step(SimulatorEvent::Write(SaveEvent::Retry)).effects().into_iter().map(AppEffect::Simulator));
                }
            }
        }
        out
    }

    fn released(&mut self, role: Role) {
        self.assigning.retain(|(waiting, _)| *waiting != role);
        if let Some((held, header)) = self.headers.get_mut(&role) {
            header.step(HeaderEvent::Reset);
            *held = None;
        }
    }

    fn follow_export(&mut self, effects: &mut Vec<AppEffect>) {
        let open = |recording: &RecordingId| self.campaigns.roles().any(|(_, slot)| slot.shown().is_some_and(|(held, _)| held.id == *recording));
        let event = match (self.export.state(), self.campaigns.shown()) {
            (Exporting::Configuring { job, .. }, _) if !open(&job.recording) => ExportEvent::Closed(job.recording.clone()),
            (Exporting::Configuring { job, .. }, Some(_)) => {
                let Some(shown) = self.campaigns.shown_role() else { return };
                let role = job.source_role(shown).unwrap_or(shown);
                let Some((recording, branch)) = self.campaigns.slot(role).and_then(Slot::shown) else { return };
                if job.branch == branch.id && job.extent == branch.extent
                    && job.bound_recording(&self.campaigns).is_some_and(|(bound, _)| bound == role)
                    && (job.framed.map.country.as_deref(), job.framed.map.country_slot) == self.observer_for(Some(role))
                {
                    return;
                }
                let reader = crate::export::ReaderBinding::for_role(&self.campaigns, role);
                let offset = self.comparing([role]).and_then(|tracks| tracks.offset(role));
                let hour = self.sample().zip(offset).map_or(branch.extent.first, |(sample, shift)| sample.hour().saturating_add(shift));
                let span = self.timeline_span.zip(offset).map(|(span, shift)| playback_clock::Extent {
                    first: span.first.saturating_add(shift),
                    last: span.last.saturating_add(shift),
                });
                ExportEvent::Moved { recording: recording.id.clone(), branch: branch.id, extent: branch.extent, hour, span, reader, map: Box::new(self.map_options_for(Some(role))) }
            }
            (Exporting::Running { job, .. }, _) if !open(&job.recording) => ExportEvent::Cancel,
            _ => return,
        };
        effects.extend(self.export.step(event).effects().into_iter().map(AppEffect::Export));
    }

    fn follow_shown(&mut self, before: Shown, effects: &mut Vec<AppEffect>) {
        let released: Vec<Role> = effects
            .iter()
            .filter_map(|effect| match effect {
                AppEffect::Campaign(role, CampaignEffect::Release { .. }) => Some(*role),
                _ => None,
            })
            .collect();
        for role in released {
            self.released(role);
        }
        let axis = self.compare().map(|compare| compare.axis());
        let same = self.shown() == before;
        let resumed = self.resume.as_ref().filter(|(role, _)| self.campaigns.shown_role() == Some(*role)).map(|(_, place)| place.hour);
        if same && self.playback.extent() == axis {
            if let Some(hour) = resumed {
                self.playback.step(PlaybackEvent::Seek(hour));
            }
            return;
        }
        let followed = match (&before, self.campaigns.shown(), axis) {
            (Some((id, revision, held)), Some((recording, branch)), Some(axis))
                if *id == recording.id && *held == branch.id && self.playback.sample().is_some_and(|sample| sample.branch == branch.id) =>
            {
                Some(if *revision == recording.revision {
                    PlaybackEvent::Extend { branch: branch.id, extent: axis }
                } else {
                    PlaybackEvent::Follow { branch: branch.id, extent: axis }
                })
            }
            _ => None,
        };
        if let Some(follow) = followed
            && self.playback.step(follow).applied()
        {
            return;
        }
        let event = match (self.campaigns.shown(), axis) {
            (Some((_, branch)), Some(axis)) => {
                let within = |hour: &i32| (axis.first..=axis.last).contains(hour);
                let resumed = resumed.filter(within);
                let held = self.playback.sample().map(|sample| sample.hour()).filter(within);
                PlaybackEvent::Open { branch: branch.id, extent: axis, at: resumed.or(held).unwrap_or(branch.extent.last) }
            }
            _ => PlaybackEvent::Close,
        };
        let playing = same && self.playback.sample().is_some_and(|sample| sample.playing);
        self.playback.step(event);
        if playing {
            self.playback.step(PlaybackEvent::Play);
        }
    }

    fn headed(&mut self, role: Role, outcome: Outcome<HeaderEffect>) -> Outcome<AppEffect> {
        let effects = match outcome.split() {
            Ok(effects) => effects,
            Err(outcome) => return outcome,
        };
        let mut out = Vec::new();
        for effect in effects {
            match effect {
                HeaderEffect::Dropped { tag } => {
                    self.notices.step(NoticeEvent::Raise(Notice { about: crate::notice::About::Fact(format!("header country {}", role.0)), text: crate::country::not_chosen(&tag), dismissal: crate::notice::Dismissal::ByUser }));
                }
                effect => out.push(AppEffect::Header(role, effect)),
            }
        }
        Outcome::Applied(out)
    }

    fn follow_header(&mut self, before: Option<(u64, i32)>, effects: &mut Vec<AppEffect>) {

        let opened: Vec<(Role, RecordingId)> = self
            .campaigns
            .roles()
            .filter_map(|(role, slot)| match slot.state() {
                Campaign::Open { recording, .. } => Some((role, recording.id.clone())),
                _ => None,
            })
            .collect();
        for (role, recording) in opened {
            let (held, header) = self.headers.entry(role).or_default();
            if held.as_ref() != Some(&recording) {
                header.step(HeaderEvent::Reset);
                *held = Some(recording);
            }
        }
        let now = self.sample().map(|sample| (sample.branch, sample.hour()));
        let (Some(role), Some((branch, hour))) = (self.campaigns.shown_role(), now) else { return };
        if now == before && self.resume.is_none() {
            return;
        }
        if let Some((_, header)) = self.headers.get_mut(&role) {
            effects.extend(header.step(HeaderEvent::At { branch, hour }).effects().into_iter().map(|effect| AppEffect::Header(role, effect)));
        }
        let Some((resumed, place)) = self.resume.take() else { return };
        if let (true, Some(pick), Some((_, header))) = (resumed == role, place.header, self.headers.get_mut(&role)) {
            let outcome = header.step(HeaderEvent::Choose { tag: pick.tag, slot: pick.slot, branch, hour });
            effects.extend(self.headed(role, outcome).effects());
        }
    }

    fn map_tiles(&self) -> impl Iterator<Item = PlacementId> + '_ {
        let catalogue = self.pages.catalogue();
        let shown = self.campaigns.shown_role();
        self.pages
            .placements()
            .iter()
            .filter(move |placement| placement.reads.other_role(shown).is_none() && catalogue.view(&placement.view).is_some_and(|entry| entry.map))
            .map(|placement| placement.id)
    }

    fn placed(&self) -> Option<MapSurface> {
        self.campaigns.shown()?;
        if self.popout.open() {
            return Some(MapSurface::PopOut);
        }
        let place = match self.page() {
            Location::Map => Some(MapSurface::Page),
            Location::Simulator => None,
            Location::Analytics => self.chosen.get(self.pages.shown()).copied().or_else(|| self.map_tiles().next()).map(MapSurface::Widget),
            Location::Settings(_) => return None,
        };
        match self.borrowed {
            Borrow::None => place,
            Borrow::Read => place.or(Some(MapSurface::Battle)),
            Borrow::Show => Some(MapSurface::Battle),
        }
    }

    fn map_key(&self) -> MapSurface {
        self.place.unwrap_or(if self.popout.opening() { MapSurface::PopOut } else { MapSurface::Page })
    }

    fn follow_maps(&mut self, effects: &mut Vec<AppEffect>) {
        let showing = self.showing();
        if showing.is_none() && !self.popout.closed() {
            effects.extend(self.popout.step(PopOutEvent::Close).effects().into_iter().map(AppEffect::PopOut));
        }
        let page = self.pages.shown();
        if self.chosen.get(page).is_some_and(|id| !self.map_tiles().any(|tile| tile == *id)) {
            self.chosen.remove(page);
        }
        let left = self.map_key();
        let next = self.placed();
        if self.place.is_some() && next.is_some() && self.place != next && matches!(self.map.state(), crate::map::MapView::Ready { .. }) {
            effects.push(AppEffect::Map(left, MapEffect::PointerGone));
        }
        self.place = next;
        let wanted = showing.is_some() && (self.place.is_some() || self.popout.opening());
        if !wanted {
            effects.extend(self.map.step(MapEvent::Close).effects().into_iter().map(|effect| AppEffect::Map(left, effect)));
        }
        let Some(showing) = showing else {
            effects.extend(self.map.end_parked().map(|effect| AppEffect::Map(left, effect)));
            return;
        };
        let key = self.map_key();
        let aircraft = self.notes.value().of(&showing.recording).and_then(|notes| notes.aircraft.clone());
        if !self.map.same_history(&showing) {
            self.map.set_aircraft(aircraft.clone());
        }
        effects.extend(self.map.step(MapEvent::Shows(Some(showing))).effects().into_iter().map(|effect| AppEffect::Map(key, effect)));
        self.map.show_occupation(matches!(key, MapSurface::Widget(_)) && self.pages.shown().0 == "occupation");
        if let Some((_, launch)) = self.launch.take_if(|(role, _)| self.campaigns.shown_role() == Some(*role))
            && let Some(place) = launch.camera
        {
            self.map.keep_place(place);
        }
        if wanted {
            let camera = crate::map::Camera { aircraft, ..self.map.camera().clone() };
            effects.extend(self.map.step(MapEvent::Camera(camera)).effects().into_iter().map(|effect| AppEffect::Map(key, effect)));
            if self.map.closed() {
                effects.extend(self.map.step(MapEvent::Open).effects().into_iter().map(|effect| AppEffect::Map(key, effect)));
            }
        }
    }

    fn showing(&self) -> Option<Showing> {
        let role = self.campaigns.shown_role()?;
        let slot = self.campaigns.slot(role)?;
        let (selection, path) = (slot.selection()?, slot.path()?.clone());
        Some(Showing { recording: selection.recording, path, branch: selection.branch, revision: selection.revision, joins: selection.joins })
    }

    fn follow_settings(&mut self, before: &Settings, effects: &mut Vec<AppEffect>) {
        let now = self.settings.value().clone();
        self.follow_folders(&self.session.over(&before.folders.without(&self.set_aside)), effects);
        if now.channel != before.channel {
            effects.extend(self.update.step(UpdateEvent::ChannelChanged).effects().into_iter().map(AppEffect::Update));
        }
    }

    fn follow_folders(&mut self, previous: &Folders, effects: &mut Vec<AppEffect>) {
        let folders = self.folders();
        if folders.recordings != previous.recordings {
            let event = folders.recordings.map_or(LibraryEvent::Clear, LibraryEvent::SetFolder);
            effects.extend(self.library.step(event).effects().into_iter().map(AppEffect::Library));
        }
        if folders.game != previous.game || folders.user != previous.user {
            self.simulator.forget();
        }
        if (folders.game != previous.game || folders.user != previous.user)
            && matches!(self.map.state(), crate::map::MapView::Failed { .. })
        {
            let key = self.map_key();
            effects.extend(self.map.step(MapEvent::Retry).effects().into_iter().map(|effect| AppEffect::Map(key, effect)));
        }
    }

    fn follow_layout_save(&mut self, effects: &mut Vec<AppEffect>) {
        if self.layouts.value() != self.pages.document() {
            let current = self.pages.document().clone();
            effects.extend(self.layouts.step(SaveEvent::Change(current)).effects().into_iter().map(AppEffect::Layouts));
        }
    }

    fn follow_frames(&mut self) {
        if self.frames.step(FramesEvent::Shown(self.pages.place())).applied() {
            self.assigning.clear();
        }
        if let Some(id) = self.frames.about() {
            if self.pages.placement(id).is_none() {
                self.frames.step(FramesEvent::Gone(id));
            }
        }
    }

    fn follow_leaving(&mut self, effects: &mut Vec<AppEffect>) -> bool {
        if !matches!(self.leaving, Leaving::Asking { .. } | Leaving::Finishing { .. }) {
            return false;
        }
        let unsaved = self.unsaved();
        let Outcome::Applied(leaving) = self.leaving.step(LeavingEvent::Unsaved(unsaved)) else { return false };
        effects.extend(self.carry_out(leaving));
        true
    }
}
