use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use app_state::app::{App, AppEffect, AppEvent, Launch, Start};
use app_state::details::{DetailId, DetailsEvent};
use app_state::keys::{Action, Bound, Chord, GameKeys};
use app_state::layout::{Change, GridMetrics, Placement, PlacementId, PresetEntry};
use app_state::library::{EditsEvent, Entry, LibraryEvent, Read, Shelf, Stamp};
use app_state::machine::{Ignored, Outcome, Token};
use app_state::map::{Borrow, Place};
use app_state::notice::Restored;
use app_state::pages::PagesEvent;
use app_state::session::{CampaignEvent, Joins, Recording, RecordingId, Role};
use app_state::settings::{Channel, Folders, PathSyntax, Settings};
use app_state::speeds::MapLevels;
use playback_clock::Extent;
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct FoldersFile {
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
    pub recordings: Option<PathBuf>,
}

impl FoldersFile {
    fn folders(&self) -> Folders {
        Folders { game: self.game.clone(), user: self.user.clone(), recordings: self.recordings.clone() }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LaunchFile {
    pub recording: PathBuf,
    pub joins: Joins,
    pub branch: Option<u64>,
    pub hour: Option<i32>,
    pub camera: Option<Place>,
}

impl LaunchFile {
    fn launch(&self) -> Launch {
        Launch { recording: self.recording.clone(), joins: self.joins.clone(), branch: self.branch, hour: self.hour, camera: self.camera }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct StartFile {
    pub settings: Option<String>,
    pub pages: Option<String>,
    pub notes: Option<String>,
    pub updates_off: Option<String>,
    pub content_ready: bool,
    pub launch: Option<LaunchFile>,
    pub session: FoldersFile,
    pub set_aside: FoldersFile,
    pub grid: GridMetrics,
    pub channel: Option<Channel>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct KeysFile {
    pub defaults: BTreeMap<String, Option<Vec<Chord>>>,
    pub modes: BTreeMap<u8, String>,
}

pub fn start(file: &StartFile, catalogue: &app_state::layout::Catalogue) -> (App, Vec<AppEffect>) {
    fn held<T: app_state::document::Document>(text: Option<&String>) -> Restored<T> {
        text.map_or(Restored::Missing, |text| crate::documents::restored(text.as_bytes()))
    }
    let start = Start {
        catalogue: catalogue.clone(),
        pages: held(file.pages.as_ref()),
        settings: held(file.settings.as_ref()),
        notes: held(file.notes.as_ref()),
        updates_off: file.updates_off.clone(),
        content_ready: file.content_ready,
        launch: file.launch.as_ref().map(LaunchFile::launch),
        session: file.session.folders(),
        set_aside: file.set_aside.folders(),
        paths: PathSyntax::Windows,
        grid: file.grid,
    };
    App::new_with_channel(start, file.channel)
}

fn shared_extent(value: &serde_json::Value) -> Option<Extent> {
    Some(Extent { first: value.get("first")?.as_i64()? as i32, last: value.get("last")?.as_i64()? as i32 })
}

fn shelf(app: &App, entries: Vec<Entry>) -> std::sync::Arc<Shelf> {
    std::sync::Arc::new(Shelf::new(entries, app.library().folder().map_or(Path::new(""), PathBuf::as_path)))
}

pub fn step(app: &mut App, kind: &str, text: &str) -> Result<Outcome<AppEffect>, String> {
    fn read<T: serde::de::DeserializeOwned>(text: &str) -> T {
        serde_json::from_str(text).unwrap_or_else(|error| panic!("{error}: {text}"))
    }
    let event = match kind {
        "Event" => AppEvent::from_json(read(text)).map_err(|error| error.to_string())?,
        "Launch" => AppEvent::Launch(Box::new(read::<LaunchFile>(text).launch())),
        "ExportWidget" => {
            let (id, change) = read::<(PlacementId, Change)>(text);
            AppEvent::ExportWidget(id, change)
        }
        "MapBorrowed" => AppEvent::MapBorrowed(read::<Borrow>(text)),
        "TimelineSpan" => AppEvent::TimelineSpan(shared_extent(&read(text))),
        "GameKeys" => {
            let file = read::<KeysFile>(text);
            let defaults = file.defaults.into_iter().map(|(id, chords)| (Action::from_id(&id).unwrap(), chords.map_or_else(|| Bound::NotRead("not read".to_owned()), Bound::Keys))).collect();
            AppEvent::GameKeys(GameKeys { defaults, modes: file.modes })
        }
        "Superseded" => {
            let (role, revision) = read::<(Role, String)>(text);
            AppEvent::Campaign(role, CampaignEvent::Superseded { revision, hour: None })
        }
        "AnalyticsUpdated" => {
            let (role, (from_revision, recording)) = read::<(Role, (String, Recording))>(text);
            AppEvent::Campaign(role, CampaignEvent::AnalyticsUpdated { from_revision, recording })
        }
        "LevelsRead" => {
            let (role, (revision, levels)) = read::<(Role, (String, MapLevels))>(text);
            AppEvent::Campaign(role, CampaignEvent::LevelsRead { revision, levels: Box::new(levels) })
        }
        "Retarget" => {
            let (id, subject) = read::<(DetailId, String)>(text);
            AppEvent::Details(DetailsEvent::Retarget { id, subject })
        }
        "Seen" => {
            let (id, playing) = read::<(DetailId, bool)>(text);
            AppEvent::Details(DetailsEvent::Seen { id, playing })
        }
        "Late" => AppEvent::Details(DetailsEvent::Late(read(text))),
        "Moved" => AppEvent::Library(LibraryEvent::Moved(read(text))),
        "Named" => {
            let (token, entries) = read::<(Token, Vec<Entry>)>(text);
            AppEvent::Library(LibraryEvent::Reading { token, shelf: shelf(app, entries) })
        }
        "Listed" => {
            let (token, (entries, reading)) = read::<(Token, (Vec<Entry>, _))>(text);
            AppEvent::Library(LibraryEvent::Listed { token, shelf: shelf(app, entries), reading })
        }
        "Looked" => {
            let (token, (entries, reading)) = read::<(Token, (Option<Vec<Entry>>, _))>(text);
            let shelf = entries.map_or_else(|| app.library().shelf().cloned().unwrap_or_default(), |entries| shelf(app, entries));
            AppEvent::Library(LibraryEvent::Looked { token, shelf, reading })
        }
        "Read" => {
            let (folder, found) = read::<(PathBuf, Vec<(Entry, Option<Stamp>)>)>(text);
            AppEvent::Library(LibraryEvent::Read { folder, read: found.into_iter().map(|(entry, stamp)| Read { entry, stamp }).collect() })
        }
        "Folders" => AppEvent::Settings(Settings { folders: read::<FoldersFile>(text).folders(), ..app.settings().value().clone() }),
        "Shared" => AppEvent::FoldersShared(read::<FoldersFile>(text).folders()),
        "Playhead" => AppEvent::Details(DetailsEvent::Playhead(read(text))),
        "AddDrawn" => AppEvent::Pages(PagesEvent::AddDrawn(Box::new(read::<Placement>(text)))),
        "Flags" => AppEvent::Edits(EditsEvent::Loaded(read::<BTreeMap<RecordingId, String>>(text))),
        "Presets" => {
            app.set_recording_presets(read::<Vec<PresetEntry>>(text));
            return Ok(Outcome::none());
        }
        "Grid" => {
            app.set_grid(read::<GridMetrics>(text));
            return Ok(Outcome::none());
        }
        _ => panic!("{kind}"),
    };
    Ok(app.step(event))
}

fn effects(found: &[AppEffect]) -> String {
    found.iter().map(crate::tell::effect).collect::<Vec<_>>().join("\n")
}

pub fn events(folder: &Path, sheet: &mut crate::Sheet) {
    for (at, line) in std::fs::read_to_string(folder.join("events.txt")).unwrap().split('\n').enumerate() {
        let read = AppEvent::from_json(serde_json::from_str(line).unwrap());
        sheet.tell(&format!("event {at}"), &read.map_or_else(|error| error.to_string(), |event| format!("{} {} {}", event.area(), crate::tell::j(&event), line.len())));
    }
}

fn found(app: &App, query: &str, at: usize) -> String {
    let names: Vec<_> = app.campaigns().roles().map(|(role, slot)| (role, slot.path().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default(), slot.path().map(|path| path.as_path()))).collect();
    let open: Vec<_> = names.iter().map(|(role, name, path)| (*role, name.as_str(), *path)).collect();
    let shelf = app.library().shelf().cloned().unwrap_or_default();
    let offered = (at % 3 == 0).then(|| shelf.pinned(app.notes().value()));
    let found = app_state::library::find(query, &open, &shelf, offered, app.library().read_once());
    let sole = found.sole.as_ref().map_or_else(|| "-".to_owned(), app_state::library::Sole::spoken);
    format!("{} {} {} {sole}", found.searching, crate::tell::j(&found.open), crate::tell::j(&found.library))
}

pub fn answer(folder: &Path, sheet: &mut crate::Sheet) {
    let catalogue = app_base::catalogue::build();
    for path in crate::documents::files(folder, "script-") {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        let mut lines = text.lines();
        let (mut app, first) = start(&serde_json::from_str(lines.next().unwrap()).unwrap(), &catalogue);
        let mut tell = |at: usize, outcome: &str, app: &App| {
            sheet.tell(&format!("{name} {at} outcome"), outcome);
            sheet.tell(&format!("{name} {at} snapshot"), &crate::tell::j(&app.snapshot()));
            sheet.tell(&format!("{name} {at} view"), &crate::tell::view(app, at));
            sheet.tell(&format!("{name} {at} found"), &found(app, ["", "n1", "battleplan", "\u{dc}BUNG"][at / 8 % 4], at));
        };
        tell(0, &effects(&first), &app);
        for (at, line) in lines.enumerate() {
            let (kind, text) = line.split_once(' ').unwrap();
            let outcome = match step(&mut app, kind, text) {
                Err(why) => format!("unread {why}"),
                Ok(Outcome::Applied(found)) => format!("applied\n{}", effects(&found)),
                Ok(Outcome::Refused(refusal)) => format!("refused {}", refusal.0),
                Ok(Outcome::Ignored(Ignored::Stale)) => "stale".to_owned(),
                Ok(Outcome::Ignored(Ignored::NotNow)) => "not now".to_owned(),
                Ok(Outcome::Ignored(Ignored::Unchanged)) => "unchanged".to_owned(),
            };
            tell(at + 1, &outcome, &app);
        }
    }
}
