use std::path::PathBuf;

use serde::Serialize;

use crate::app::{App, Location};
use crate::document::Persisted;
use crate::export::Exporting;
use crate::frame::{Frames, Popover};
use crate::input::Surface;
use crate::layout::{Cell, PageId, PlacementId, Rect};
use crate::library::{Entry, Listing};
use crate::machine::{Machine, Token};
use crate::map::{CameraMode, MapSurface, MapView, Window};
use crate::notice::Notice;
use crate::session::{Campaign, RecordingId, Role};
use crate::update::Updating;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Snapshot {
    pub location: Location,
    pub shown: Option<Shown>,
    pub campaigns: Vec<CampaignSlot>,
    pub library: Library,
    pub playback: Playback,
    pub header_countries: Vec<HeaderCountry>,
    pub page: Page,
    pub pages: Vec<PageEntry>,
    pub map: Option<MapState>,
    pub popout: PopOutState,
    pub notices: Vec<Notice>,
    pub settings: SettingsView,
    pub unsaved: Vec<crate::leaving::Item>,
    pub writes: Writes,
    pub export: Export,
    pub update: Update,
    pub leaving: Leaving,
    pub theme_editor: &'static str,
    pub files: &'static str,
    pub input: Input,
    pub awaiting: Vec<Awaited>,
}

impl Snapshot {
    pub fn json(&self) -> serde_json::Result<serde_json::Value> {
        serde_json::to_value(self)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SettingsView {
    pub folders: FoldersView,
    pub session: FoldersView,
    pub appearance: crate::settings::Appearance,
    pub map: crate::settings::MapSettings,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FoldersView {
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
    pub recordings: Option<PathBuf>,
}

impl From<&crate::settings::Folders> for FoldersView {
    fn from(folders: &crate::settings::Folders) -> Self {
        Self { game: folders.game.clone(), user: folders.user.clone(), recordings: folders.recordings.clone() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shown {
    pub role: Role,
    pub recording: RecordingId,
    pub name: String,
    pub path: PathBuf,
    pub branch: u64,
    pub first: i32,
    pub last: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BranchEntry {
    pub id: u64,
    pub first: i32,
    pub last: i32,
    pub main: bool,
    pub fork: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CampaignSlot {
    pub role: Role,
    pub state: &'static str,
    pub path: Option<PathBuf>,
    pub recording: Option<RecordingId>,
    pub name: Option<String>,
    pub branch: Option<u64>,
    pub branches: Vec<BranchEntry>,
    pub why: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Library {
    pub state: &'static str,
    pub folder: Option<PathBuf>,
    pub entries: Vec<Entry>,
    pub unread: Vec<Entry>,
    pub why: Option<String>,
    pub edit: Edit,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Edit {
    pub state: &'static str,
    pub why: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Playback {
    pub state: &'static str,
    pub branch: Option<u64>,
    pub position: Option<f64>,
    pub hour: Option<i32>,
    pub playing: bool,
    pub hours_per_second: Option<f64>,
    pub speed: String,
    pub first: Option<i32>,
    pub last: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HeaderCountry {
    pub role: Role,
    pub state: &'static str,
    pub tag: Option<String>,
    pub slot: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Widget {
    pub placement: PlacementId,
    pub kind: String,
    pub view: String,
    pub title: String,
    pub cell: Cell,
    pub rect: Rect,
    pub frame: &'static str,
    pub popover: Option<Popover>,
    pub undo_seconds: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Page {
    pub id: PageId,
    pub label: String,
    pub state: &'static str,
    pub layout: String,
    pub unsaved: bool,
    pub derived: bool,
    pub height: f32,
    pub widgets: Vec<Widget>,
    pub expanded: Option<PlacementId>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PageEntry {
    pub id: PageId,
    pub label: String,
    pub unsaved: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MapState {
    pub place: Option<MapSurface>,
    pub state: &'static str,
    pub recording: Option<RecordingId>,
    pub branch: Option<u64>,
    pub camera: CameraMode,
    pub why: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PopOutState {
    pub state: &'static str,
    pub why: Option<String>,
    pub refused: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Write {
    pub state: &'static str,
    pub why: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Writes {
    pub settings: Write,
    pub layouts: Write,
    pub notes: Write,
    pub simulator: Write,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Export {
    pub state: &'static str,
    pub recording: Option<RecordingId>,
    pub why: Option<String>,
    pub output: Option<std::path::PathBuf>,
    pub viewport: Option<[u32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Update {
    pub state: &'static str,
    pub version: Option<String>,
    pub why: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Prompt {
    pub title: &'static str,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Leaving {
    pub state: &'static str,
    pub prompt: Option<Prompt>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Input {
    pub state: &'static str,
    pub focus: Surface,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "for")]
pub enum Request {
    Campaign { role: Role },
    HeaderCountry { role: Role },
    Map,
    PopOut,
    Library,
    Edits,
    Layouts,
    Settings,
    Folders,
    Notes,
    Simulator,
    Export,
    Update,
    Files,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Awaited {
    #[serde(flatten)]
    pub request: Request,
    pub token: Token,
}

fn write<T: crate::document::Document>(persisted: &Persisted<T>) -> Write {
    let why = match persisted.state() {
        crate::document::Save::Failed { why, .. } => Some(why.clone()),
        _ => None,
    };
    Write { state: persisted.kind(), why }
}

fn each<M: Machine>(machine: &M, request: Request, out: &mut Vec<Awaited>) {
    out.extend(machine.awaiting().into_iter().map(|token| Awaited { request: request.clone(), token }));
}

impl App {
    fn edit(&self) -> Edit {
        let why = match self.edits().task() {
            crate::library::Task::Failed { why, .. } | crate::library::Task::Warned { why } => Some(why.clone()),
            crate::library::Task::Idle | crate::library::Task::Running { .. } => None,
        };
        Edit { state: self.edits().kind(), why }
    }

    pub fn awaiting(&self) -> Vec<Awaited> {
        let mut awaiting = Vec::new();
        for (role, slot) in self.campaigns().roles() {
            each(slot, Request::Campaign { role }, &mut awaiting);
        }
        for (role, header) in self.headers() {
            each(header, Request::HeaderCountry { role }, &mut awaiting);
        }
        each(self.map(), Request::Map, &mut awaiting);
        each(self.popout(), Request::PopOut, &mut awaiting);
        each(self.library(), Request::Library, &mut awaiting);
        each(self.edits(), Request::Edits, &mut awaiting);
        awaiting.extend(self.folders_asked().map(|token| Awaited { request: Request::Folders, token }));
        each(self.layouts(), Request::Layouts, &mut awaiting);
        each(self.settings(), Request::Settings, &mut awaiting);
        each(self.notes(), Request::Notes, &mut awaiting);
        each(self.simulator().shelf(), Request::Simulator, &mut awaiting);
        each(self.export(), Request::Export, &mut awaiting);
        each(self.update(), Request::Update, &mut awaiting);
        each(self.files(), Request::Files, &mut awaiting);
        awaiting
    }

    pub fn snapshot(&self) -> Snapshot {
        let notes = self.notes().value();
        let shown = self.campaigns().shown_role().zip(self.campaigns().shown()).map(|(role, (recording, branch))| Shown {
            role,
            recording: recording.id.clone(),
            name: notes.name(recording).to_owned(),
            path: recording.path.clone(),
            branch: branch.id,
            first: branch.extent.first,
            last: branch.extent.last,
        });
        let campaigns = self
            .campaigns()
            .roles()
            .map(|(role, slot)| {
                let mut entry = CampaignSlot { role, state: slot.kind(), path: slot.path().cloned(), recording: None, name: None, branch: None, branches: Vec::new(), why: None };
                match slot.state() {
                    Campaign::Open { recording, branch, .. } => {
                        entry.recording = Some(recording.id.clone());
                        entry.name = Some(notes.name(recording).to_owned());
                        entry.branch = Some(*branch);
                        entry.branches = recording.branches.iter().map(|b| BranchEntry { id: b.id, first: b.extent.first, last: b.extent.last, main: b.main, fork: b.fork }).collect();
                    }
                    Campaign::Failed { why, .. } => entry.why = Some(why.clone()),
                    Campaign::Empty | Campaign::Opening { .. } => {}
                }
                entry
            })
            .collect();
        let library = match self.library().state() {
            Listing::NoFolder => Library { state: self.library().kind(), folder: None, entries: Vec::new(), unread: Vec::new(), why: None, edit: self.edit() },
            Listing::Reading { folder, entries, .. } | Listing::Listed { folder, entries } => Library { state: self.library().kind(), folder: Some(folder.clone()), entries: entries.to_vec(), unread: self.library().unread().to_vec(), why: None, edit: self.edit() },
            Listing::Failed { folder, entries, why } => Library { state: self.library().kind(), folder: Some(folder.clone()), entries: entries.to_vec(), unread: self.library().unread().to_vec(), why: Some(why.clone()), edit: self.edit() },
        };
        let sample = self.sample();
        let extent = self.playback().extent();
        let playback = Playback {
            state: self.playback().kind(),
            branch: sample.map(|s| s.branch),
            position: sample.map(|s| s.position),
            hour: sample.map(|s| s.hour()),
            playing: sample.is_some_and(|s| s.playing),
            hours_per_second: sample.map(|s| s.hours_per_second),
            speed: self.playback().speed().label(),
            first: extent.map(|e| e.first),
            last: extent.map(|e| e.last),
        };
        let header_countries = self
            .headers()
            .map(|(role, header)| {
                let (tag, slot) = header.followed().selection().map(|(tag, slot)| (tag.to_owned(), slot)).unzip();
                HeaderCountry { role, state: header.kind(), tag, slot }
            })
            .collect();
        let pages = self.pages();
        let unsaved_pages: Vec<PageId> = pages.unsaved().into_iter().map(|(page, _)| page).collect();
        let document = pages.document();
        let current = document.pages.iter().find(|page| page.id == *pages.shown());
        let arrangement = self.arrangement();
        let widgets = arrangement
            .widgets
            .iter()
            .filter_map(|arranged| {
                let placement = pages.placement(arranged.id)?;
                let (frame, popover, undo_seconds) = match self.frames() {
                    Frames::Open { placement: open, popover, .. } if *open == arranged.id => ("open", Some(*popover), None),
                    Frames::Undoable { placement: undoable, left, .. } if *undoable == arranged.id => ("undoable", None, Some(*left)),
                    _ => ("resting", None, None),
                };
                Some(Widget { placement: arranged.id, kind: placement.view.kind.clone(), view: placement.view.view.clone(), title: pages.title(placement).into_owned(), cell: arranged.cell, rect: arranged.rect, frame, popover, undo_seconds })
            })
            .collect();
        let page = Page {
            id: pages.shown().clone(),
            label: current.map(|page| pages.label(page).to_owned()).unwrap_or_default(),
            state: pages.kind(),
            layout: current.and_then(|page| page.layouts.iter().find(|layout| layout.id == page.current)).map(|layout| layout.shown_name().to_owned()).unwrap_or_default(),
            unsaved: unsaved_pages.contains(pages.shown()),
            derived: arrangement.derived,
            height: arrangement.height,
            widgets,
            expanded: self.expanded(),
        };
        let page_list = document.pages.iter().map(|page| PageEntry { id: page.id.clone(), label: pages.label(page).to_owned(), unsaved: unsaved_pages.contains(&page.id) }).collect();
        let held = self.map();
        let map = (!held.closed()).then(|| MapState {
            place: self.map_place(),
            state: held.kind(),
            recording: held.showing().map(|showing| showing.recording.clone()),
            branch: held.showing().map(|showing| showing.branch),
            camera: held.camera().mode,
            why: match held.state() {
                MapView::Failed { why, .. } => Some(why.clone()),
                _ => None,
            },
        });
        let popout = PopOutState {
            state: self.popout().kind(),
            why: match self.popout().state() {
                Window::Failed { why } => Some(why.clone()),
                _ => None,
            },
            refused: self.popout().refused().map(str::to_owned),
        };
        let unsaved = self.unsaved().items.into_iter().collect();
        let export = match self.export().state() {
            Exporting::Idle => Export { state: self.export().kind(), recording: None, why: None, output: None, viewport: None },
            Exporting::Failed { job, why, .. } => Export { state: self.export().kind(), recording: Some(job.recording.clone()), why: Some(why.clone()), output: None, viewport: job.framed.viewport },
            Exporting::Done { job, output, .. } => Export { state: self.export().kind(), recording: Some(job.recording.clone()), why: None, output: Some(output.clone()), viewport: job.framed.viewport },
            Exporting::Configuring { job, .. } | Exporting::Running { job, .. } | Exporting::Saving { job, .. } | Exporting::Cancelled { job } => Export { state: self.export().kind(), recording: Some(job.recording.clone()), why: None, output: None, viewport: job.framed.viewport },
        };
        let (version, why) = match self.update().state() {
            Updating::Disabled { why } => (None, Some(why.clone())),
            Updating::Idle { .. } | Updating::Checking { .. } | Updating::NoStableRelease => (None, None),
            Updating::CheckFailed { why, .. } => (None, Some(why.clone())),
            Updating::UpToDate { version, .. } | Updating::Available { version, .. } | Updating::Downloading { version, .. } | Updating::Downloaded { version, .. } | Updating::Installing { version, .. } => (Some(version.clone()), None),
            Updating::DownloadFailed { version, why, .. } | Updating::Blocked { version, why, .. } | Updating::InstallFailed { version, why, .. } => (Some(version.clone()), Some(why.clone())),
        };
        let awaiting = self.awaiting();
        Snapshot {
            location: self.location(),
            shown,
            campaigns,
            library,
            playback,
            header_countries,
            page,
            pages: page_list,
            map,
            popout,
            notices: self.notices().shown().to_vec(),
            settings: SettingsView { folders: (&self.settings().value().folders).into(), session: self.session().into(), appearance: self.settings().value().appearance.clone(), map: self.settings().value().map.clone() },
            unsaved,
            writes: Writes { settings: write(self.settings()), layouts: write(self.layouts()), notes: write(self.notes()), simulator: write(self.simulator().shelf()) },
            export,
            update: Update { state: self.update().kind(), version, why },
            leaving: Leaving { state: self.leaving().kind(), prompt: self.prompt().map(|prompt| Prompt { title: prompt.title, detail: prompt.detail }) },
            theme_editor: self.theme().kind(),
            files: self.files().kind(),
            input: Input { state: self.input().kind(), focus: self.input().focus() },
            awaiting,
        }
    }
}
