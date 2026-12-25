use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use app_state::app::{App, AppEvent};
use app_state::input::{InputEvent, PointerId, Surface};
use app_state::compare::Alignment;
use app_state::export::{Crop, ExportConfig, ExportEvent, Exporting, Sheet};
use app_state::frame::FramesEvent;
use app_state::keys::Action;
use app_state::library::{Entry, LibraryEffect, LibraryEvent, Shelf};
use app_state::layout::{Catalogue, Change, GridMetrics, PagesDocument, Reads, Room, Share};
use app_state::document::SaveEvent;
use app_state::machine::Machine;
use app_state::app::AppEffect;
use app_state::map::{MapEvent, MapSurface, Place, ViewerChange};
use app_state::map_settings::MapChange;
use app_state::pages::{PagesEvent, SaveAs};
use app_state::session::{CampaignNotes, NoteEdit, RecordingId, Role};
use app_state::settings::Settings;
use app_state::playback::PlaybackEvent;
use app_state::table::TableChoices;
use app_state::widget_defaults::Key;
use serde_json::{Value, json};

struct Counting;
static ALLOCS: AtomicU64 = AtomicU64::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        unsafe { System.dealloc(at, layout) }
    }
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.realloc(at, layout, size) }
    }
}
#[global_allocator]
static HEAP: Counting = Counting;

const TURNS: u64 = 30;

pub const SIZES: [&str; 3] = ["small", "middle", "large"];

fn pages(catalogue: &Catalogue, size: &str) -> Option<String> {
    let mut document = catalogue.document();
    let own = document.pages[0].layout_mut();
    match size {
        "small" => own.placements.truncate(3),
        "large" => {
            let widgets = own.placements.clone();
            for turn in 1..4_u32 {
                own.placements.extend(widgets.iter().cloned().map(|mut widget| {
                    widget.id.0 += turn * 100;
                    widget.cell.y += 200 * turn as u16;
                    widget.reads = Reads::Role(Role(turn as u16 - 1));
                    widget
                }));
            }
            own.alignment = Alignment::Anchors([(Role(0), 5), (Role(1), 700), (Role(2), 0)].into());
        }
        _ => return None,
    }
    Some(crate::documents::written(&document))
}

pub fn first_version(catalogue: &Catalogue) -> String {
    let mut document = serde_json::to_value(catalogue.document()).unwrap();
    let pages = document["pages"].as_array_mut().unwrap().iter_mut();
    let layouts = pages.flat_map(|page| page["layouts"].as_array_mut().unwrap());
    for widget in layouts.flat_map(|layout| layout["placements"].as_array_mut().unwrap()) {
        for (key, least) in [("x", 0), ("w", 1)] {
            let share: Share = serde_json::from_value(widget["cell"][key].clone()).unwrap();
            widget["cell"][key] = json!((share.numerator() * 12 / share.denominator()).max(least));
        }
    }
    format!("{{\n\"version\": 1,\n\"document\": {}\n}}", serde_json::to_string_pretty(&document).unwrap())
}

fn listed(size: &str) -> (usize, usize) {
    match size { "small" => (10, 1), "large" => (1000, 3), _ => (100, 3) }
}

const RECORDINGS: &str = "C:/Users/x/Documents/BattlePlan/Recordings";

fn listed_path(at: usize) -> PathBuf {
    format!("C:/Users/x/Documents/BattlePlan/Recordings/Folder {}/Campaign {at}.battleplan", at % 9).into()
}

fn listed_id(at: usize) -> RecordingId {
    RecordingId(format!("{:08x}-a1de-4239-976c-b1ea62fd4460", (at as u32).wrapping_mul(2_654_435_761)))
}

fn notes_with_pins(count: usize) -> CampaignNotes {
    let pinned = (0..count).step_by(3).flat_map(|at| [(at, at), (at, (at + 1) % count)]);
    pinned.fold(CampaignNotes::default(), |notes, (id, path)| notes.edited(NoteEdit::Pin(listed_id(id), listed_path(path), true)))
}

pub fn script(catalogue: &Catalogue, size: &str) -> String {
    let none = json!({ "game": null, "user": null, "recordings": null });
    let (count, _) = listed(size);
    let folder = json!({ "game": null, "user": null, "recordings": RECORDINGS });
    let entries: Vec<Value> = (0..count).map(|at| json!({ "id": listed_id(at), "path": listed_path(at), "name": format!("Campaign Of The Year {at}"), "unread": null })).collect();
    let notes = crate::documents::written(&notes_with_pins(count));
    let start = json!({ "settings": crate::documents::written(&Settings::default()), "pages": pages(catalogue, size), "notes": notes, "updates_off": null, "content_ready": false, "launch": null, "session": folder, "set_aside": none, "grid": { "row": 24.0, "gap": 12.0, "least": 260.0 }, "channel": null });
    let choices: Vec<Value> = (0..3).map(|at| json!({ "segment": format!("p{at}"), "extent": { "first": 0, "last": 5 } })).collect();
    let joins: Vec<Value> = (0..2).map(|at| json!({ "segment": format!("s{at}"), "at": 5, "evidence": "Confirmed", "parent": "p0", "choices": choices })).collect();
    let gaps: Vec<Value> = (0..10).map(|at| json!({ "first": 100 * at + 10, "last": 100 * at + 20 })).collect();
    let branches: Vec<Value> = (0..match size { "small" => 1, "large" => 60, _ => 6 }).map(|id| json!({ "id": id, "player_slot": 1, "extent": { "first": 0, "last": 60000 }, "gaps": gaps, "fork": null, "joins": joins, "main": id == 0 })).collect();
    let id = "a65471ca-a1de-4239-976c-b1ea62fd4460";
    let path = |at: usize| format!("C:/Users/x/Documents/Recordings/Campaign{at}.battleplan");
    let recording = |at: usize| json!({ "id": format!("{id}{at}"), "origin": id, "revision": "1720599f00000000000000000000000000000000000000000000000000000000", "path": path(at), "name": "Campaign", "branches": branches, "notices": [], "map_levels": { "Read": [2.0, 0.5, 0.2, 0.1, 0.0] } });
    let mut events = vec![json!({ "Go": "Analytics" }), json!({ "Width": 1920 }), json!({ "Room": [1920, 1080] })];
    for at in 0..if size == "large" { 3 } else { 1 } {
        events.extend([json!({ "Load": path(at) }), json!({ "Campaign": [at, { "Opened": { "token": 1, "recording": recording(at) } }] })]);
    }
    events.extend([
        json!({ "Header": [0, { "Pick": { "tag": "GER", "slot": 1 } }] }), json!({ "Header": [0, { "Resolved": { "token": 1, "holder": "GER" } }] }), json!({ "Playback": { "ScrubBegin": 99.0 } }),
    ]);
    let lines: Vec<String> = [start.to_string(), format!("Listed {}", json!([1, [entries, []]]))].into_iter().chain(events.iter().map(|event| format!("Event {event}"))).collect();
    lines.join("\n") + "\n"
}

fn once(name: &str, run: impl FnOnce() -> u64) {
    let (before, begin) = (ALLOCS.load(Ordering::Relaxed), Instant::now());
    let sum = run();
    println!("first {name}\t{}\t{}\t{sum}", ALLOCS.load(Ordering::Relaxed) - before, begin.elapsed().as_nanos());
}

fn measure(name: &str, count: u64, mut run: impl FnMut(u64) -> u64) {
    let (mut least, mut allocs, mut sum, mut at) = (u64::MAX, u64::MAX, 0_u64, 0);
    for _ in 0..TURNS {
        let (before, begin) = (ALLOCS.load(Ordering::Relaxed), Instant::now());
        sum = 0;
        for _ in 0..count {
            sum = sum.wrapping_add(run(at));
            at += 1;
        }
        least = least.min(begin.elapsed().as_nanos() as u64);
        allocs = allocs.min(ALLOCS.load(Ordering::Relaxed) - before);
    }
    println!("{name}\t{}\t{}\t{sum}", allocs / count, least / count);
}

fn drag(at: u64) -> AppEvent {
    AppEvent::Playback(PlaybackEvent::ScrubMove(100.0 + (at % 200_000) as f64 / 4.0))
}

fn options(app: &App) -> u64 {
    app.pages().placements().iter().map(|placement| black_box(app.pages().catalogue().effective_options(placement, app.followed(app.role_for(placement.reads)), Some("SOV"))).len() as u64).sum()
}

fn countries(app: &App) -> u64 {
    app.pages().placements().iter().filter(|placement| black_box(app.resolve_country(placement, Some("SOV"))).is_some()).count() as u64
}

fn titles(app: &App) -> u64 {
    app.pages().placements().iter().map(|placement| black_box(app.pages().title(placement)).len() as u64).sum()
}

fn states(app: &App) -> u64 {
    let catalogue = app.pages().catalogue();
    app.pages().placements().iter().map(|placement| u64::from(black_box(catalogue.unavailable(placement)).is_some()) + 2 * u64::from(black_box(catalogue.follows_header(placement)))).sum()
}

fn frame(app: &mut App, at: u64) -> u64 {
    let moved = u64::from(app.step(drag(at)).applied());
    let speed = black_box(app.speed_scale().speed(app.chosen_speed())).hours_per_second() as u64;
    let shown = u64::from(black_box(app.campaigns().shown()).is_some()) + u64::from(black_box(app.compare()).is_some());
    moved + speed + shown + black_box(app.arrangement()).widgets.len() as u64 + options(app) + countries(app) + titles(app) + states(app) + black_box(app.map_options()).fog as u64
}

fn list(size: &str) {
    let (count, opened) = listed(size);
    let paths: Vec<PathBuf> = (0..count).map(listed_path).collect();
    let names: Vec<String> = (0..count).map(|at| format!("Campaign Of The Year {at}")).collect();
    let open: Vec<(Role, &str, Option<&Path>)> = (0..opened).map(|at| (Role(at as u16), names[at * 20].as_str(), Some(paths[at * 20].as_path()))).collect();
    let entries: Vec<Entry> = (0..count).map(|at| Entry { id: listed_id(at), path: paths[at].clone(), name: names[at].clone(), unread: None }).collect();
    let shelf = Shelf::new(entries.clone(), Path::new(RECORDINGS));
    for (name, query) in [("list: nothing typed", ""), ("list: a word typed", "year 39"), ("list: a word that nothing holds", "barbarossa")] {
        measure(name, 10, |_| black_box(app_state::library::find(query, &open, &shelf, None, true)).library.len() as u64);
    }
    let alike: Vec<Entry> = (0..count).map(|at| Entry { path: format!("{RECORDINGS}/Folder {at}/Campaign.battleplan").into(), name: "Campaign".to_owned(), ..entries[at].clone() }).collect();
    let twins = Shelf::new(alike.clone(), Path::new(RECORDINGS));
    let held: Vec<(Role, &str, Option<&Path>)> = (0..opened).map(|at| (Role(at as u16), "Campaign", Some(alike[at * 20].path.as_path()))).collect();
    measure("list: files of one name", 10, |_| black_box(app_state::library::find("", &held, &twins, None, true)).library.len() as u64);
    let asked = PathBuf::from(format!("c:\\users\\x\\Documents\\BattlePlan\\Recordings\\Folder {}\\Campaign.battleplan", count - 1));
    measure("list: is it one of files of one name", 10, |_| alike.iter().filter(|entry| black_box(entry.path == asked)).count() as u64);
    measure("beside the frames: the rows of a listing", 2, |_| black_box(Shelf::new(entries.clone(), Path::new(RECORDINGS))).len() as u64);
    measure("beside the frames: the rows, files of one name", 2, |_| black_box(Shelf::new(alike.clone(), Path::new(RECORDINGS))).len() as u64);
    let notes = notes_with_pins(count);
    let text = crate::documents::written(&notes);
    measure("open: read the campaign notes", 10, |_| u64::from(matches!(black_box(crate::documents::restored::<CampaignNotes>(text.as_bytes())), app_state::notice::Restored::Read(_))));
    measure("save: write the campaign notes", 10, |_| black_box(crate::documents::written(&notes)).len() as u64);
    let text = crate::documents::written(&CampaignNotes::default());
    measure("open: read campaign notes without a word", 100, |_| u64::from(matches!(black_box(crate::documents::restored::<CampaignNotes>(text.as_bytes())), app_state::notice::Restored::Read(_))));
}

const METRICS: GridMetrics = GridMetrics { row: 24.0, gap: 12.0, least: 260.0 };

fn bar(app: &App) -> u64 {
    let keys = [Action::Search, Action::Play, Action::FullScreen].into_iter().filter(|action| black_box(app.keymap().first(*action)).is_some()).count();
    let read = black_box(app.read_by(Reads::Shown)).and_then(|(_, hour)| hour).unwrap_or_default();
    (keys + black_box(app.playback().speed().label()).len() + app.speed_surface().speed_name().len()) as u64 + read as u64
}

fn laid(app: &App) -> u64 {
    let Exporting::Configuring { job, .. } = app.export().state() else { return 0 };
    let catalogue = app.pages().catalogue();
    let sheet = Sheet { grid: METRICS, band: 60.0, least: &|placement| catalogue.least_rows(&placement.view) };
    black_box(job.framed.board.laid(job.at(), &sheet)).widgets.len() as u64
}

fn others(app: &mut App) {
    let step = |app: &mut App, event: Value| u64::from(app.step(AppEvent::from_json(event).unwrap()).applied());
    measure("step: pin a recording", 10, |at| u64::from(app.step(AppEvent::Note(NoteEdit::Pin(listed_id(7), listed_path(7), at % 2 == 0))).applied()));
    measure("step: pin a recording, and it is written", 10, |at| {
        let outcome = app.step(AppEvent::Note(NoteEdit::Pin(listed_id(7), listed_path(7), at % 2 == 0)));
        let applied = u64::from(outcome.applied());
        let token = app.notes().awaiting().first().copied();
        applied + u64::from(token.is_some_and(|token| app.step(AppEvent::NotesWrite(SaveEvent::Written(token))).applied()))
    });
    measure("step: a file is named and looked at", 10, |_| {
        let mut found = 0;
        for effect in app.step(AppEvent::Library(LibraryEvent::Moved([listed_path(7)].into()))).effects() {
            let AppEffect::Library(LibraryEffect::Look { token, shelf, .. }) = effect else { continue };
            found += shelf.len() as u64;
            found += u64::from(app.step(AppEvent::Library(LibraryEvent::Looked { token, shelf, reading: Default::default() })).applied());
        }
        found
    });
    measure("step: a copy for a trial", 5, |_| black_box(app.clone()).library().entries().len() as u64);
    let second = app.pages().document().pages[1].id.clone();
    let first = app.pages().shown().clone();
    measure("step: show another page", 10, |at| {
        let page = if at % 2 == 0 { second.clone() } else { first.clone() };
        u64::from(app.step(AppEvent::Pages(PagesEvent::Show(page))).applied())
    });
    let id = app.pages().placements()[0].id;
    measure("step: change the title of a widget", 10, |at| u64::from(app.step(AppEvent::Frames(FramesEvent::Set(id, Change::Title(Some(format!("Title {}", at % 7)))))).applied()));
    measure("step: change a setting", 10, |at| u64::from(app.step(AppEvent::MapChoice(MapChange::Fog(at % 2 == 1))).applied()));
    measure("step: press and release a key", 20, |_| {
        let down = InputEvent::KeyDown { code: 1, key: serde_json::from_value(json!({ "Char": "x" })).unwrap(), mods: Default::default(), repeat: false };
        u64::from(app.step(AppEvent::Input(down)).applied()) + u64::from(app.step(AppEvent::Input(InputEvent::KeyUp { code: 1 })).applied())
    });
    let page = json!(app.pages().shown());
    step(app, json!({ "Playback": "ScrubEnd" }));
    step(app, json!({ "ExportOf": { "Page": page } }));
    measure("step: seek in the export dialog", 20, |at| u64::from(app.step(AppEvent::Export(ExportEvent::Seek(100 + (at % 9000) as i32))).applied()));
    measure("step: move the crop in the export dialog", 20, |at| {
        let Exporting::Configuring { job, .. } = app.export().state() else { return 0 };
        let config = ExportConfig { crop: Crop { x: (at % 40) as f32 / 100.0, y: 0.1, width: 0.5, height: 0.5 }, ..job.config };
        u64::from(app.step(AppEvent::Export(ExportEvent::Edit(config))).applied())
    });
    measure("ask: where the widgets of an exported page lie", 20, |_| laid(app));
    step(app, json!({ "Export": "Dismiss" }));
    step(app, json!({ "Pages": "Edit" }));
    let id = app.pages().placements()[0].id;
    measure("step: drag a widget over its page", 10, |at| u64::from(app.step(AppEvent::Pages(PagesEvent::Move(id, Share::ZERO, (at % 5 * 12) as u16))).applied()));
    step(app, json!({ "Pages": "Discard" }));
    step(app, json!({ "Pages": "Confirm" }));
    measure("step: edit a page, move a widget, save", 5, |at| {
        let events = [PagesEvent::Edit, PagesEvent::Move(id, Share::ZERO, (at % 5 * 12) as u16), PagesEvent::Save(SaveAs::Update)];
        events.into_iter().map(|event| u64::from(app.step(AppEvent::Pages(event)).applied())).sum()
    });
    let table = TableChoices { rank: Some(true), ..Default::default() };
    measure("step: a widget's own choice, and back for all", 5, |_| {
        let own = app.step(AppEvent::Frames(FramesEvent::Set(id, Change::Table(table.clone())))).applied();
        u64::from(own) + 2 * u64::from(app.step(AppEvent::Pages(PagesEvent::ResetOverrides(Key::RankChanges))).applied())
    });
    step(app, json!({ "Go": "Map" }));
    step(app, json!({ "Map": ["Page", { "Created": { "token": 1 } }] }));
    measure("step: the map is panned", 50, |at| {
        let changed = MapEvent::Changed { token: serde_json::from_value(json!(1)).unwrap(), generation: app.map().generation(), change: ViewerChange::Place(Place { x: (at % 4000) as f32, z: 2.0, height: 300.0 }) };
        u64::from(app.step(AppEvent::Map(MapSurface::Page, changed)).applied())
    });
    println!("map\t0\t0\t{}", app.map().kind().len());
}

pub fn tell(folder: &std::path::Path, size: &str) {
    let catalogue: Catalogue = app_base::catalogue::build();
    let text = std::fs::read_to_string(folder.join(format!("cost-{size}.txt"))).unwrap();
    let mut lines = text.lines();
    let file: crate::answers::StartFile = serde_json::from_str(lines.next().unwrap()).unwrap();
    once("open: start the app", || crate::answers::start(&file, &catalogue).1.len() as u64);
    measure("open: start the app", 2, |_| black_box(crate::answers::start(&file, &catalogue)).1.len() as u64);
    let saved = file.pages.clone().unwrap_or_else(|| crate::documents::written(&catalogue.document()));
    measure("open: read the pages", 3, |_| u64::from(matches!(black_box(crate::documents::restored::<PagesDocument>(saved.as_bytes())), app_state::notice::Restored::Read(_))));
    let older = std::fs::read_to_string(folder.join("cost-old.txt")).unwrap();
    measure("open: read pages of the first version", 3, |_| u64::from(matches!(black_box(crate::documents::restored::<PagesDocument>(older.as_bytes())), app_state::notice::Restored::Read(_))));
    let app_state::notice::Restored::Read(pages) = crate::documents::restored::<PagesDocument>(saved.as_bytes()) else { panic!("{size}") };
    measure("save: write the pages", 3, |_| black_box(crate::documents::written(&pages)).len() as u64);
    let settings = Settings::default();
    let text_of_settings = crate::documents::written(&settings);
    measure("open: read the settings", 10, |_| u64::from(matches!(black_box(crate::documents::restored::<Settings>(text_of_settings.as_bytes())), app_state::notice::Restored::Read(_))));
    measure("save: write the settings", 10, |_| black_box(crate::documents::written(&settings)).len() as u64);
    let (mut app, _) = crate::answers::start(&file, &catalogue);
    for line in lines {
        let (kind, text) = line.split_once(' ').unwrap();
        assert!(crate::answers::step(&mut app, kind, text).unwrap().applied(), "{line}");
    }
    println!("widgets\t0\t0\t{}", app.pages().placements().len());
    let step = |app: &mut App, event: AppEvent| u64::from(app.step(event).applied());
    once("a frame: a drag step and all its questions", || frame(&mut app, 7));
    measure("step: drag the timeline", 100, |at| step(&mut app, drag(at)));
    measure("step: tick", 100, |_| step(&mut app, AppEvent::Tick(0.0001)));
    measure("step: pointer move", 100, |_| step(&mut app, AppEvent::Input(InputEvent::PointerMove { pointer: PointerId(0), over: Some(Surface::Dashboard) })));
    measure("step: same width", 100, |_| step(&mut app, AppEvent::Width(1920)));
    measure("a frame: a drag step and all its questions", 20, |at| frame(&mut app, at));
    let held = &mut app;
    let app = &*held;
    measure("ask: placements", 1000, |_| black_box(app.pages().placements()).len() as u64);
    measure("ask: shown campaign", 1000, |_| u64::from(black_box(app.campaigns().shown()).is_some()));
    measure("ask: compare", 1000, |_| u64::from(black_box(app.compare()).is_some()));
    measure("ask: arrangement", 200, |_| black_box(app.arrangement()).widgets.len() as u64);
    measure("ask: options of all widgets", 20, |_| options(app));
    measure("ask: countries of all widgets", 50, |_| countries(app));
    measure("ask: titles of all widgets", 50, |_| titles(app));
    measure("ask: what all widgets lack or follow", 20, |_| states(app));
    measure("ask: which options follow a default", 5, |_| {
        app.pages().catalogue().views.iter().flat_map(|entry| &entry.options).filter(|option| black_box(app_state::widget_defaults::bound(option)).is_some()).count() as u64
    });
    measure("ask: the bar", 100, |_| bar(app));
    measure("ask: which recordings are pinned", 10, |_| app.library().shelf().map_or(0, |shelf| black_box(shelf.pinned(app.notes().value())).len()) as u64);
    measure("ask: a page in a narrow window", 20, |_| black_box(app.pages().fitted(Room::new(700.0, METRICS))).len() as u64);
    measure("ask: snapshot", 10, |_| black_box(app.snapshot()).pages.len() as u64);
    others(held);
    list(size);
}
