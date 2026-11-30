use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

struct Run {
    dir: PathBuf,
}

impl Run {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("battleplan-shell-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
        Self { dir }
    }

    fn data(&self) -> PathBuf {
        self.dir.join("data")
    }

    fn path(&self, name: &str) -> String {
        self.dir.join(name).to_string_lossy().into_owned()
    }

    fn recording(&self, name: &str) -> String {
        let path = self.dir.join(format!("{name}.battleplan"));
        match std::env::var_os("BATTLEPLAN_SHELL_RECORDING") {
            Some(copy) => {
                std::fs::hard_link(&copy, &path).or_else(|_| std::fs::copy(&copy, &path).map(drop)).unwrap();
            }
            None => synthetic(&path),
        }
        path.to_string_lossy().into_owned()
    }

    fn baked(&self, recording: &str) -> bool {
        let Some(baker) = std::env::var_os("BATTLEPLAN_SHELL_BAKE") else { return false };
        let cache = self.data().join(platform::Layout::CURRENT.app_folder());
        let status = Command::new(baker).arg(recording).arg("--cache").arg(&cache).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().unwrap();
        assert!(status.success(), "the bake of {recording} failed: {status}");
        true
    }

    fn play(&self, steps: Value, extra: &[&str]) -> Value {
        let script = self.dir.join("script.json");
        std::fs::write(&script, serde_json::to_vec(&steps).unwrap()).unwrap();
        let end = self.dir.join("end.json");
        let elsewhere = self.dir.join("elsewhere");
        let mut command = Command::new(env!("CARGO_BIN_EXE_battleplan"));
        command.arg("--headless").arg("--data").arg(self.data()).arg("--script").arg(&script).arg("--snapshot").arg(&end).arg("--size").arg("1280x800");
        command.args(extra);
        for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
            command.env(name, &elsewhere);
        }
        let out = command.output().unwrap();
        assert!(out.status.success(), "the headless run failed: {}", String::from_utf8_lossy(&out.stderr));
        self.snapshot("end.json")
    }

    fn snapshot(&self, name: &str) -> Value {
        serde_json::from_slice(&std::fs::read(self.dir.join(name)).unwrap()).unwrap()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn synthetic(path: &Path) {
    use dashboard_core::test_fixtures::{CAMPAIGN, records, source};
    let frames = (0..48).map(|hour| source(1, hour, Some(1))).collect();
    let replay = replay::campaign::Replay::from_records(recorder_derive::writers(), CAMPAIGN.into(), &[records(1, frames)]).unwrap();
    std::fs::write(path, replay.bytes()).unwrap();
}

fn frames(count: u32) -> Value {
    json!({ "frames": { "count": count, "dt": 1.0 / 60.0 } })
}

fn app(event: Value) -> Value {
    json!({ "app": event })
}

fn opened(recording: &str) -> Vec<Value> {
    vec![app(json!({ "Load": recording })), json!("settle"), frames(1), app(json!({ "Go": "Analytics" })), frames(1), json!("settle"), frames(1), json!("settle"), frames(1)]
}

fn script(parts: impl IntoIterator<Item = Vec<Value>>) -> Value {
    Value::Array(parts.into_iter().flatten().collect())
}

fn extent(snapshot: &Value) -> (i64, i64) {
    let playback = &snapshot["app"]["playback"];
    (playback["first"].as_i64().unwrap(), playback["last"].as_i64().unwrap())
}

fn labels(snapshot: &Value) -> Vec<String> {
    snapshot["accessibility"].as_array().unwrap().iter().filter_map(|node| node["label"].as_str().or(node["value"].as_str()).map(str::to_owned)).collect()
}

fn find<'a>(snapshot: &'a Value, label: &str) -> Option<&'a Value> {
    snapshot["accessibility"].as_array().unwrap().iter().find(|node| node["label"].as_str() == Some(label) || node["value"].as_str() == Some(label))
}

fn notices(snapshot: &Value) -> Vec<String> {
    snapshot["app"]["notices"].as_array().unwrap().iter().map(|notice| notice["text"].as_str().unwrap().to_owned()).collect()
}

fn config(run: &Run) -> PathBuf {
    let config = run.data().join(platform::Layout::CURRENT.app_folder());
    std::fs::create_dir_all(&config).unwrap();
    config
}

fn light() -> Value {
    let mut settings = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    settings["appearance"]["scheme"] = json!("Light");
    app(json!({ "Settings": settings }))
}

#[test]
fn an_opened_recording_shows_its_dashboard_page_with_every_widget_in_a_named_state() {
    let run = Run::new("open");
    let recording = run.recording("campaign");
    let baked = run.baked(&recording);
    let shot = run.path("dashboard.png");
    let end = run.play(script([opened(&recording), vec![json!({ "shot": shot })]]), &[]);
    assert_eq!(end["app"]["location"], "Analytics");
    assert_eq!(end["app"]["campaigns"][0]["state"], "open", "{:#}", end["app"]["campaigns"]);
    assert_eq!(end["resources"]["readers"], 1);
    let placements = end["app"]["page"]["widgets"].as_array().unwrap();
    let widgets = end["dashboard"]["widgets"].as_array().unwrap();
    assert_eq!(widgets.len(), placements.len(), "every placement on the shown page is drawn");
    assert!(!widgets.is_empty());
    for widget in widgets {
        assert!(widget["body"].is_string(), "every widget names its body: {widget:#}");
        assert!(widget["faults"].is_null(), "no widget has scene faults: {widget:#}");
        if baked {
            assert!(["picture", "choose"].contains(&widget["body"].as_str().unwrap()), "baked data gives a picture or names its choice: {widget:#}");
        }
        if widget["body"] == "picture" {
            assert!(!widget["drawn"].as_array().unwrap().is_empty(), "a picture reports what it drew: {widget:#}");
        }
    }
    let labels = labels(&end);
    for wanted in [app_shell::chrome::TIMELINE, "Play", "Campaign map", app_shell::catalogue::OVERVIEW_LABEL] {
        assert!(labels.iter().any(|label| label == wanted), "the accessibility tree names {wanted}: {labels:?}");
    }
    assert!(std::fs::metadata(&shot).unwrap().len() > 0);
}

#[test]
fn a_seek_moves_the_sample_and_playing_advances_it_by_the_frames_given() {
    let run = Run::new("play");
    let recording = run.recording("campaign");
    run.play(script([opened(&recording), vec![json!({ "snapshot": run.path("open.json") })]]), &[]);
    let (first, last) = extent(&run.snapshot("open.json"));
    let at = first + (last - first) / 4;
    let steps = script([
        opened(&recording),
        vec![app(json!({ "Playback": { "Seek": at } })), frames(1), json!({ "snapshot": run.path("seek.json") })],
        vec![app(json!({ "Playback": { "Speed": 3 } })), app(json!({ "Playback": "Play" })), json!({ "frames": { "count": 32, "dt": 1.0 / 64.0 } }), json!({ "snapshot": run.path("played.json") })],
    ]);
    run.play(steps, &[]);
    let seek = run.snapshot("seek.json");
    assert_eq!(seek["app"]["playback"]["hour"], at);
    assert_eq!(seek["app"]["playback"]["playing"], false);
    let played = run.snapshot("played.json");
    let playback = &played["app"]["playback"];
    let advanced = (playback["hours_per_second"].as_f64().unwrap() * 32.0 / 64.0) as i64;
    assert_eq!(playback["playing"], at + advanced < last);
    assert_eq!(playback["hour"].as_i64().unwrap(), (at + advanced).min(last), "{playback:#}");
}

#[test]
fn a_seek_outside_the_branch_is_refused_by_name_and_changes_nothing() {
    let run = Run::new("outside");
    let recording = run.recording("campaign");
    run.play(script([opened(&recording), vec![json!({ "snapshot": run.path("before.json") })]]), &[]);
    let before = run.snapshot("before.json");
    let (_, last) = extent(&before);
    let end = run.play(script([opened(&recording), vec![app(json!({ "Playback": { "Seek": last + 1000 } })), frames(1)]]), &[]);
    assert!(notices(&end).iter().any(|text| text == app_state::playback::OUTSIDE_BRANCH), "{:#}", end["app"]["notices"]);
    assert_eq!(end["app"]["playback"], before["app"]["playback"]);
    assert_eq!(end["dashboard"]["generation"], before["dashboard"]["generation"], "a refusal does not rebuild the page");
}

#[test]
fn closing_a_recording_releases_its_reader() {
    let run = Run::new("close");
    let recording = run.recording("campaign");
    let end = run.play(script([opened(&recording), vec![app(json!({ "Campaign": [0, "Close"] })), frames(2)]]), &[]);
    assert_eq!(end["app"]["campaigns"], json!([]));
    assert_eq!(end["resources"]["readers"], 0);
    assert_eq!(end["resources"]["readersReleased"], 1);
    assert_eq!(end["dashboard"]["widgets"], json!([]));
    assert_eq!(end["app"]["playback"]["hour"], Value::Null);
}

#[test]
fn a_second_open_while_one_is_opening_makes_the_first_reply_stale_and_drops_its_reader() {
    let run = Run::new("stale");
    let first = run.recording("first");
    let second = run.recording("second");
    let steps = script([vec![app(json!({ "Load": first })), app(json!({ "Campaign": [0, { "Open": second }] })), json!("settle"), frames(1), json!("settle"), frames(1)]]);
    let end = run.play(steps, &[]);
    assert_eq!(end["resources"]["readersDroppedStale"], 1, "{:#}", end["resources"]);
    assert_eq!(end["resources"]["readersOpened"], 1);
    assert_eq!(end["resources"]["readers"], 1);
    assert_eq!(end["app"]["campaigns"][0]["path"].as_str().map(|p| p.replace('\\', "/")), Some(second.replace('\\', "/")));
}

#[test]
fn with_a_data_folder_given_nothing_is_written_outside_it() {
    let run = Run::new("folders");
    let recording = run.recording("campaign");
    let steps = script([opened(&recording), vec![app(json!({ "Pages": { "Show": app_shell::catalogue::OVERVIEW } })), app(json!({ "Go": "Map" })), frames(2), json!("settle"), frames(1)]]);
    run.play(steps, &[]);
    assert_eq!(std::fs::read_dir(run.dir.join("elsewhere")).unwrap().count(), 0, "the user's own folders are untouched");
    let mut outside: Vec<String> = std::fs::read_dir(&run.dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    outside.sort();
    assert_eq!(outside, ["campaign.battleplan", "data", "elsewhere", "end.json", "script.json"]);
    assert!(run.data().join(platform::Layout::CURRENT.app_folder()).is_dir());
}

#[test]
fn effects_this_slice_does_not_build_are_answered_with_a_named_refusal() {
    let run = Run::new("refused");
    let recording = run.recording("campaign");
    let end = run.play(script([opened(&recording), vec![app(json!({ "ExportOf": "Map" })), app(json!({ "Export": "Start" })), frames(1)]]), &[]);
    assert_eq!(end["app"]["export"]["why"], app_shell::shell::EXPORT_NOT_BUILT, "{:#}", end["app"]["export"]);
}

#[test]
fn a_widget_whose_family_is_not_built_shows_the_named_body() {
    use app_state::document::Stored;
    use app_state::layout::{Cell, PlacementId, ViewRef};
    let run = Run::new("unbuilt");
    let recording = run.recording("campaign");
    let mut document = app_shell::catalogue::build().document();
    let mut placement = document.pages[0].layouts[0].placements[0].clone();
    placement.id = PlacementId(999);
    placement.view = ViewRef { kind: "time-chart".into(), view: "line".into() };
    placement.cell = Cell { x: 0, y: 99, w: 4, h: 6 };
    document.pages[0].layouts[0].placements.push(placement);
    std::fs::write(config(&run).join("pages.json"), serde_json::to_vec(&Stored(document)).unwrap()).unwrap();
    let end = run.play(script([opened(&recording)]), &[]);
    let unbuilt = end["dashboard"]["widgets"].as_array().unwrap().iter().find(|widget| widget["placement"] == 999).cloned().expect("the unbuilt placement is drawn");
    assert_eq!(unbuilt["body"], "not-applicable");
    assert_eq!(unbuilt["reason"], app_shell::dashboard::NOT_BUILT);
}

#[test]
fn a_hidden_window_draws_nothing_pauses_and_resumes_on_its_own() {
    let run = Run::new("hidden");
    let recording = run.recording("campaign");
    let steps = script([
        opened(&recording),
        vec![app(json!({ "Playback": { "Speed": 0 } })), app(json!({ "Playback": "Play" })), frames(1), json!({ "snapshot": run.path("shown.json") })],
        vec![json!("hide"), frames(5), json!({ "snapshot": run.path("hidden.json") })],
        vec![json!("unhide"), frames(2)],
    ]);
    let end = run.play(steps, &[]);
    let (shown, hidden) = (run.snapshot("shown.json"), run.snapshot("hidden.json"));
    assert_eq!(hidden["frames"]["drawn"], shown["frames"]["drawn"], "a hidden window draws nothing");
    assert_eq!(hidden["frames"]["hidden"], 5);
    assert_eq!(hidden["app"]["playback"]["playing"], false, "no visible window pauses the clock");
    assert!(end["frames"]["drawn"].as_u64().unwrap() > shown["frames"]["drawn"].as_u64().unwrap(), "the window draws again once shown");
}

#[test]
fn a_device_lost_while_hidden_is_noticed_before_the_frame_is_skipped_and_the_window_is_rebuilt() {
    let run = Run::new("lost");
    let recording = run.recording("campaign");
    let steps = script([
        opened(&recording),
        vec![app(json!({ "Go": "Map" })), frames(1), json!("hide"), json!("device-lost"), frames(1), json!({ "snapshot": run.path("lost.json") })],
        vec![json!("unhide"), app(json!({ "Go": "Analytics" })), frames(1), json!("settle"), frames(2)],
    ]);
    let end = run.play(steps, &[]);
    let lost = run.snapshot("lost.json");
    assert_eq!(lost["frames"]["deviceLosses"], 1, "the loss is handled while the window is hidden");
    assert!(notices(&lost).iter().any(|text| text.contains("graphics device was lost")));
    assert_ne!(lost["app"]["maps"][0]["state"], "ready", "the map made on the lost device is gone: {:#}", lost["app"]["maps"]);
    assert!(end["frames"]["drawn"].as_u64().unwrap() > lost["frames"]["drawn"].as_u64().unwrap(), "frames are drawn again on the new device");
    assert!(!end["dashboard"]["widgets"].as_array().unwrap().is_empty());
}

#[test]
fn a_map_that_cannot_open_is_a_named_failure_with_a_retry_and_the_dashboard_carries_on() {
    let run = Run::new("map");
    let recording = run.recording("campaign");
    let steps = script([vec![app(json!({ "Load": recording })), json!("settle"), app(json!({ "Go": "Map" })), json!({ "until": { "label": app_shell::chrome::TRY_AGAIN, "frames": 6000 } }), json!({ "snapshot": run.path("map.json") }), json!({ "press": app_shell::chrome::TRY_AGAIN }), frames(3), json!({ "snapshot": run.path("retried.json") })], opened(&recording)]);
    let end = run.play(steps, &["--game", &run.path("no-game"), "--user", &run.path("no-user")]);
    let map = run.snapshot("map.json");
    assert_eq!(map["app"]["maps"][0]["state"], "failed", "{:#}", map["app"]["maps"]);
    assert!(labels(&map).iter().any(|label| label == app_shell::chrome::TRY_AGAIN));
    assert_eq!(run.snapshot("retried.json")["map"]["opened"], 2, "pressing Try again makes the map again");
    assert!(!end["dashboard"]["widgets"].as_array().unwrap().is_empty());
}

#[test]
fn missing_data_asks_for_the_bake_and_a_missing_baker_is_named() {
    let run = Run::new("bake");
    let recording = run.recording("campaign");
    let end = run.play(script([opened(&recording), vec![json!("settle"), frames(1)]]), &["--baker", &run.path("absent-baker.exe")]);
    let bakes = end["bakes"].as_array().unwrap();
    assert_eq!(bakes.len(), 1, "{:#}", end["bakes"]);
    assert_eq!(bakes[0]["bake"], json!({ "state": "refused", "why": app_shell::bake::NO_BAKER }));
    assert!(notices(&end).iter().any(|text| text == app_shell::bake::NO_BAKER), "the refusal is a notice of its own: {:#}", end["app"]["notices"]);
}

#[test]
fn the_settings_pages_are_views_of_the_settings_machine_and_a_chosen_folder_is_listed() {
    let run = Run::new("settings");
    let folder = run.dir.join("library");
    std::fs::create_dir_all(&folder).unwrap();
    synthetic(&folder.join("first.battleplan"));
    let typed = folder.to_string_lossy().into_owned();
    let steps = script([
        vec![frames(1), json!({ "press": "Settings" }), frames(2), json!({ "snapshot": run.path("folders.json") })],
        vec![json!({ "press": "Recordings folder" }), frames(1), json!({ "text": typed }), frames(1), json!({ "key": { "name": "Enter" } }), frames(2), json!("settle"), frames(2), json!("settle"), frames(2)],
        vec![json!({ "press": "Appearance" }), frames(2), json!({ "press": "Light" }), frames(2), json!("settle"), frames(1)],
    ]);
    let end = run.play(steps, &[]);
    let folders = run.snapshot("folders.json");
    assert_eq!(folders["app"]["location"], json!({ "Settings": "Folders" }));
    for field in ["Game folder", "Paradox user folder", "Recordings folder", app_shell::settings_page::CHOOSE] {
        assert!(find(&folders, field).is_some(), "the folders page offers {field}");
    }
    assert_eq!(end["settings"]["folders"]["recordings"].as_str().map(|p| p.replace('\\', "/")), Some(typed.replace('\\', "/")));
    assert_eq!(end["app"]["library"]["state"], "listed", "{:#}", end["app"]["library"]);
    assert_eq!(end["app"]["library"]["entries"][0]["name"], "first");
    assert_eq!(end["settings"]["appearance"]["scheme"], "Light");
    assert_eq!(end["app"]["writes"]["settings"]["state"], "saved");
    let written: Value = serde_json::from_slice(&std::fs::read(config(&run).join("settings.json")).unwrap()).unwrap();
    assert_eq!(written["document"]["appearance"]["scheme"], "Light", "the change is in the file, written atomically");
    assert!(end["library"]["watching"].as_str().is_some_and(|watched| watched.replace('\\', "/") == typed.replace('\\', "/")), "the chosen folder is watched: {:#}", end["library"]);
}

#[test]
fn a_typed_folder_that_is_not_a_full_path_is_refused_by_the_machine() {
    let run = Run::new("relative");
    let steps = script([vec![frames(1), json!({ "press": "Settings" }), frames(2), json!({ "press": "Recordings folder" }), frames(1), json!({ "text": "recordings" }), frames(1), json!({ "key": { "name": "Enter" } }), frames(2)]]);
    let end = run.play(steps, &[]);
    assert_eq!(end["settings"]["folders"]["recordings"], Value::Null, "nothing was kept: {:#}", end["settings"]["folders"]);
    assert!(notices(&end).iter().any(|text| text.contains("recordings")), "the refusal names the path: {:#}", end["app"]["notices"]);
}

#[test]
fn a_failed_settings_write_shows_the_failure_and_its_retry() {
    let run = Run::new("unwritten");
    std::fs::create_dir_all(config(&run).join("settings.json")).unwrap();
    let steps = script([vec![frames(1), light(), frames(1), json!("settle"), frames(1), json!({ "press": "Settings" }), frames(2)]]);
    let end = run.play(steps, &[]);
    assert_eq!(end["app"]["writes"]["settings"]["state"], "failed", "{:#}", end["app"]["writes"]);
    assert!(find(&end, app_shell::chrome::TRY_AGAIN).is_some(), "the failed write offers its retry");
    assert_eq!(end["settings"]["appearance"]["scheme"], "Light", "the change still applies for this session");
}

#[test]
fn the_library_opens_by_click_and_by_enter_and_refreshes_when_search_gains_focus() {
    let run = Run::new("library");
    let folder = run.dir.join("library");
    std::fs::create_dir_all(&folder).unwrap();
    synthetic(&folder.join("alpha.battleplan"));
    synthetic(&folder.join("bravo.battleplan"));
    let lib = folder.to_string_lossy().into_owned();
    let steps = script([
        vec![frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("listed.json") })],
        vec![json!({ "press": "alpha" }), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("clicked.json") })],
        vec![json!({ "press": app_shell::chrome::SEARCH }), frames(1), json!({ "text": "brav" }), frames(1), json!({ "key": { "name": "Enter" } }), frames(1), json!("settle"), frames(2)],
    ]);
    let end = run.play(steps, &["--library", &lib]);
    let listed = run.snapshot("listed.json");
    assert_eq!(listed["app"]["library"]["entries"].as_array().unwrap().len(), 2);
    let clicked = run.snapshot("clicked.json");
    assert!(clicked["app"]["campaigns"][0]["path"].as_str().unwrap().ends_with("alpha.battleplan"), "{:#}", clicked["app"]["campaigns"]);
    assert!(end["library"]["lists"].as_u64().unwrap() > listed["library"]["lists"].as_u64().unwrap(), "the search box gaining focus asks for a fresh listing");
    let paths: Vec<&str> = end["app"]["campaigns"].as_array().unwrap().iter().map(|c| c["path"].as_str().unwrap()).collect();
    assert!(paths.iter().any(|p| p.ends_with("bravo.battleplan")), "Enter opens the only match: {paths:?}");
}

#[test]
fn start_up_notices_are_drawn_from_their_machine_and_dismissed_through_it() {
    let run = Run::new("notices");
    std::fs::write(config(&run).join("pages.json"), br#"{"version":99,"document":{}}"#).unwrap();
    let steps = script([vec![frames(2), json!({ "snapshot": run.path("shown.json") }), json!({ "press": "Dismiss" }), frames(2)]]);
    let end = run.play(steps, &[]);
    let shown = run.snapshot("shown.json");
    let text = notices(&shown).into_iter().find(|text| text.contains("version 99")).expect("the unreadable file is named");
    assert!(find(&shown, &text).is_some(), "the notice is on screen");
    assert!(!notices(&end).iter().any(|other| *other == text), "dismissed through the machine");
    assert_eq!(std::fs::read(config(&run).join("pages.json")).unwrap(), br#"{"version":99,"document":{}}"#, "the unreadable file is kept");
}

#[test]
fn closing_with_unsaved_writes_goes_through_the_leave_prompt() {
    let run = Run::new("leave");
    std::fs::create_dir_all(config(&run).join("settings.json")).unwrap();
    let failing = vec![frames(1), light(), frames(1), json!("settle"), frames(1), app(json!({ "Leave": "Close" })), frames(2)];
    run.play(script([failing.clone(), vec![json!({ "snapshot": run.path("asking.json") })]]), &[]);
    let asking = run.snapshot("asking.json");
    let leaving = &asking["app"]["leaving"];
    assert_eq!(leaving["state"], "asking", "{leaving:#}");
    assert!(find(&asking, leaving["prompt"]["title"].as_str().unwrap()).is_some(), "the machine's prompt is on screen: {leaving:#}");
    let unsaved = app_state::leaving::Unsaved { items: [app_state::leaving::Item::Write { document: "settings", state: app_state::leaving::Pending::Failed }].into() };
    let discard = unsaved.prompt(app_state::leaving::Leave::Close).discard;
    let end = run.play(script([failing, vec![json!({ "press": discard }), frames(2)]]), &[]);
    assert_eq!(end["exit"], true, "discarding closes the app");
}

#[test]
fn a_settled_app_draws_nothing_and_an_event_draws_then_settles_again() {
    let run = Run::new("idle");
    let recording = run.recording("campaign");
    let steps = script([
        vec![app(json!({ "Load": recording })), json!("settle"), frames(1), app(json!({ "Go": "Map" }))],
        vec![frames(120), json!("settle"), frames(30), json!({ "snapshot": run.path("settled.json") }), frames(30), json!({ "snapshot": run.path("still.json") })],
        vec![json!({ "click": { "x": 5.0, "y": 300.0 } }), frames(1), json!({ "snapshot": run.path("clicked.json") }), frames(120), json!({ "snapshot": run.path("after.json") }), frames(30), json!({ "snapshot": run.path("again.json") })],
    ]);
    run.play(steps, &[]);
    let drawn = |name: &str| run.snapshot(name)["frames"]["drawn"].as_u64().unwrap();
    let idle = |name: &str| run.snapshot(name)["frames"]["idle"].as_u64().unwrap();
    assert_eq!(drawn("still.json"), drawn("settled.json"), "thirty turns after settling draw nothing");
    assert_eq!(idle("still.json"), idle("settled.json") + 30);
    assert!(drawn("clicked.json") > drawn("still.json"), "an event draws a frame");
    assert_eq!(drawn("again.json"), drawn("after.json"), "and the app settles again: {:#}", run.snapshot("again.json")["frames"]);
}

#[test]
fn a_tall_grid_scrolls_and_the_widgets_outside_the_area_are_not_shown() {
    use app_state::document::Stored;
    use app_state::layout::{Cell, PlacementId};
    let run = Run::new("scroll");
    let recording = run.recording("campaign");
    let mut document = app_shell::catalogue::build().document();
    let template = document.pages[0].layouts[0].placements[0].clone();
    document.pages[0].layouts[0].placements = (0..12u16).map(|at| app_state::layout::Placement { id: PlacementId(u32::from(at) + 1), cell: Cell { x: 0, y: at * 10, w: 12, h: 10 }, ..template.clone() }).collect();
    std::fs::write(config(&run).join("pages.json"), serde_json::to_vec(&Stored(document)).unwrap()).unwrap();
    let steps = script([opened(&recording), vec![json!({ "snapshot": run.path("top.json") }), json!({ "wheel": { "x": 700.0, "y": 300.0, "dy": -400.0 } }), frames(3)]]);
    let end = run.play(steps, &[]);
    let top = run.snapshot("top.json");
    assert_eq!(top["dashboard"]["widgets"].as_array().unwrap().len(), 12);
    assert!(top["dashboard"]["visible"].as_u64().unwrap() < 12, "only the widgets inside the area are shown: {}", top["dashboard"]["visible"]);
    let y = |snapshot: &Value| snapshot["dashboard"]["widgets"][0]["shown"][1].as_f64().unwrap();
    assert!(y(&end) < y(&top), "the wheel scrolls the grid up: {} then {}", y(&top), y(&end));
    assert_eq!(end["dashboard"]["generation"], top["dashboard"]["generation"], "scrolling never rebuilds the page");
}

#[test]
fn the_widgets_semantics_join_the_chrome_tree_under_their_frames_in_reading_order() {
    let run = Run::new("access");
    let recording = run.recording("campaign");
    let end = run.play(script([opened(&recording)]), &[]);
    let tree = end["accessibility"].as_array().unwrap();
    let region = tree.iter().position(|node| node["label"] == app_shell::access::DASHBOARD).expect("a dashboard region in the chrome's tree");
    let depth = tree[region]["depth"].as_u64().unwrap();
    let below: Vec<(usize, &Value)> = tree.iter().enumerate().skip(region + 1).take_while(|(_, node)| node["depth"].as_u64().unwrap() > depth).collect();
    let frames: Vec<(usize, &Value)> = below.iter().copied().filter(|(_, node)| node["depth"].as_u64().unwrap() == depth + 1).collect();
    let mut widgets: Vec<&Value> = end["dashboard"]["widgets"].as_array().unwrap().iter().collect();
    widgets.sort_by(|a, b| a["shown"][1].as_f64().unwrap().total_cmp(&b["shown"][1].as_f64().unwrap()).then(a["shown"][0].as_f64().unwrap().total_cmp(&b["shown"][0].as_f64().unwrap())));
    let titles: Vec<&str> = widgets.iter().map(|w| w["title"].as_str().unwrap()).collect();
    let labels: Vec<&str> = frames.iter().map(|(_, f)| f["label"].as_str().unwrap_or("")).collect();
    assert_eq!(labels, titles, "one frame node per widget, in reading order");
    for (widget, (start, frame)) in widgets.iter().zip(&frames) {
        assert_eq!(frame["role"], "Group");
        let names: Vec<&str> = widget["semantics"].as_array().unwrap().iter().filter_map(|n| n["name"].as_str()).filter(|n| !n.is_empty()).collect();
        if let Some(first) = names.first() {
            let inside: Vec<&Value> = tree[start + 1..].iter().take_while(|node| node["depth"].as_u64().unwrap() > depth + 1).collect();
            assert!(inside.iter().any(|node| node["label"].as_str() == Some(first)), "{first} sits under its widget's frame");
        }
    }
}

#[test]
fn file_jobs_run_one_at_a_time_per_destination_and_a_superseded_job_is_never_started() {
    let run = Run::new("lane");
    let to = run.path("theme.json");
    let theme = |name: &str| json!({ "id": name, "name": name, "dark": {}, "light": {} });
    let export = |name: &str| app(json!({ "Files": { "Start": { "ExportTheme": { "theme": theme(name), "to": to } } } }));
    let steps = script([vec![frames(1), json!("hold-files"), export("first"), frames(1), app(json!({ "Files": "Cancel" })), frames(1), export("second"), frames(1), json!({ "snapshot": run.path("held.json") }), json!("release-files"), frames(1), json!("settle"), frames(2)]]);
    let end = run.play(steps, &[]);
    let held = run.snapshot("held.json");
    assert_eq!(held["files"]["queued"], 2, "both jobs wait behind the held lane: {:#}", held["files"]);
    assert_eq!(held["files"]["started"], json!([]));
    let started = end["files"]["started"].as_array().unwrap();
    let skipped = end["files"]["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "the cancelled export is never started: {:#}", end["files"]);
    assert_eq!(started.len(), 1, "{:#}", end["files"]);
    assert!(notices(&end).iter().chain(std::iter::once(&end["app"]["files"].to_string())).any(|text| text.contains("aren’t built") || text.contains("failed")), "the started job is answered: {:#}", end["app"]);
    assert!(!Path::new(&to).exists(), "nothing was written by a job this slice does not build");
}

#[test]
fn a_recorded_scrub_position_replays_to_the_same_snapshot() {
    let run = Run::new("replay");
    let recording = run.recording("campaign");
    let position = 17.300000000000001_f64 + 1e-12;
    let steps = || script([opened(&recording), vec![app(json!({ "Playback": { "ScrubBegin": position } })), app(json!({ "Playback": { "ScrubMove": position } })), frames(1)]]);
    let first = run.play(steps(), &[]);
    let again = run.play(steps(), &[]);
    assert_eq!(first["app"]["playback"], again["app"]["playback"]);
    assert_eq!(first["app"]["playback"]["position"].as_f64(), Some(position), "the position survives the script exactly");
}

#[test]
fn a_resize_places_every_widget_again_and_keeps_its_reading() {
    let run = Run::new("resize");
    let recording = run.recording("campaign");
    let baked = run.baked(&recording);
    let steps = script([opened(&recording), vec![frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("before.json") }), json!({ "resize": [1600, 900] }), frames(2), json!("settle"), frames(1)]]);
    let end = run.play(steps, &[]);
    let before = run.snapshot("before.json");
    assert_eq!(end["dashboard"]["generation"], before["dashboard"]["generation"], "a resize keeps the page and every reading");
    assert!(end["dashboard"]["placed"].as_u64().unwrap() > before["dashboard"]["placed"].as_u64().unwrap(), "the widgets were placed again");
    let bodies = |snapshot: &Value| snapshot["dashboard"]["widgets"].as_array().unwrap().iter().map(|w| w["body"].clone()).collect::<Vec<_>>();
    assert_eq!(bodies(&end), bodies(&before));
    if baked {
        assert!(bodies(&end).iter().all(|body| body == "picture" || body == "choose"), "{:?}", bodies(&end));
    }
    let width = |snapshot: &Value| snapshot["dashboard"]["widgets"][0]["rect"][2].as_f64().unwrap() - snapshot["dashboard"]["widgets"][0]["rect"][0].as_f64().unwrap();
    assert!(width(&end) != width(&before), "the widget took its new size");
}

#[test]
fn pointer_and_keys_reach_the_widget_under_them_through_the_page() {
    let run = Run::new("input");
    let recording = run.recording("campaign");
    let steps = script([opened(&recording), vec![json!({ "click": { "x": 500.0, "y": 300.0 } }), frames(1), json!({ "key": { "name": "ArrowDown" } }), frames(1)]]);
    let end = run.play(steps, &[]);
    let hovered = end["hovered"].as_str().unwrap_or("");
    assert!(hovered.starts_with("Widget"), "the pointer is over a widget surface: {hovered}");
    assert!(end["app"]["input"]["focus"].to_string().contains("Widget"), "the press gave the widget the keyboard: {:#}", end["app"]["input"]);
}
