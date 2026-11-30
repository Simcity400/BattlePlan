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

fn opened(recording: &str) -> Vec<Value> {
    vec![json!({ "load": recording }), json!("settle"), frames(1), json!({ "go": "analytics" }), frames(1), json!("settle"), frames(1), json!("settle"), frames(1)]
}

fn script(parts: impl IntoIterator<Item = Vec<Value>>) -> Value {
    Value::Array(parts.into_iter().flatten().collect())
}

fn extent(snapshot: &Value) -> (i64, i64) {
    let extent = &snapshot["playback"]["extent"];
    (extent["first"].as_i64().unwrap(), extent["last"].as_i64().unwrap())
}

fn labels(snapshot: &Value) -> Vec<String> {
    snapshot["accessibility"].as_array().unwrap().iter().filter_map(|node| node["label"].as_str().or(node["value"].as_str()).map(str::to_owned)).collect()
}

#[test]
fn an_opened_recording_shows_its_dashboard_page_with_every_widget_in_a_named_state() {
    let run = Run::new("open");
    let recording = run.recording("campaign");
    let baked = run.baked(&recording);
    let shot = run.path("dashboard.png");
    let end = run.play(script([opened(&recording), vec![json!({ "shot": shot })]]), &[]);
    assert_eq!(end["location"], "analytics");
    assert_eq!(end["campaigns"][0]["state"], "open", "{:#}", end["campaigns"]);
    assert_eq!(end["resources"]["readers"], 1);
    let placements = end["pages"]["placements"].as_array().unwrap();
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
        vec![json!({ "seek": at }), frames(1), json!({ "snapshot": run.path("seek.json") })],
        vec![json!({ "speed": 3 }), json!("play"), json!({ "frames": { "count": 32, "dt": 1.0 / 64.0 } }), json!({ "snapshot": run.path("played.json") })],
    ]);
    run.play(steps, &[]);
    let seek = run.snapshot("seek.json");
    assert_eq!(seek["playback"]["sample"]["hour"], at);
    assert_eq!(seek["playback"]["sample"]["playing"], false);
    let played = run.snapshot("played.json");
    let sample = &played["playback"]["sample"];
    let advanced = (sample["hoursPerSecond"].as_f64().unwrap() * 32.0 / 64.0) as i64;
    assert_eq!(sample["playing"], at + advanced < last);
    assert_eq!(sample["hour"].as_i64().unwrap(), (at + advanced).min(last), "{sample:#}");
}

#[test]
fn a_seek_outside_the_branch_is_refused_by_name_and_changes_nothing() {
    let run = Run::new("outside");
    let recording = run.recording("campaign");
    let steps = script([opened(&recording), vec![json!({ "snapshot": run.path("before.json") })]]);
    run.play(steps, &[]);
    let before = run.snapshot("before.json");
    let (_, last) = extent(&before);
    let end = run.play(script([opened(&recording), vec![json!({ "seek": last + 1000 }), frames(1)]]), &[]);
    assert_eq!(end["notices"], json!([app_state::playback::OUTSIDE_BRANCH]));
    assert_eq!(end["playback"]["sample"], before["playback"]["sample"]);
    assert_eq!(end["dashboard"]["generation"], before["dashboard"]["generation"], "a refusal does not rebuild the page");
}

#[test]
fn closing_a_recording_releases_its_reader() {
    let run = Run::new("close");
    let recording = run.recording("campaign");
    let end = run.play(script([opened(&recording), vec![json!({ "close": { "role": 0 } }), frames(2)]]), &[]);
    assert_eq!(end["campaigns"], json!([]));
    assert_eq!(end["resources"]["readers"], 0);
    assert_eq!(end["resources"]["readersReleased"], 1);
    assert_eq!(end["dashboard"]["widgets"], json!([]));
    assert_eq!(end["playback"]["sample"], Value::Null);
}

#[test]
fn a_second_open_while_one_is_opening_makes_the_first_reply_stale_and_drops_its_reader() {
    let run = Run::new("stale");
    let first = run.recording("first");
    let second = run.recording("second");
    let steps = script([vec![json!({ "load": first }), json!({ "open": { "role": 0, "path": second } }), json!("settle"), frames(1), json!("settle"), frames(1)]]);
    let end = run.play(steps, &[]);
    assert_eq!(end["resources"]["readersDroppedStale"], 1, "{:#}", end["resources"]);
    assert_eq!(end["resources"]["readersOpened"], 1);
    assert_eq!(end["resources"]["readers"], 1);
    assert_eq!(end["campaigns"][0]["path"].as_str().map(|p| p.replace('\\', "/")), Some(second.replace('\\', "/")));
}

#[test]
fn with_a_data_folder_given_nothing_is_written_outside_it() {
    let run = Run::new("folders");
    let recording = run.recording("campaign");
    let steps = script([opened(&recording), vec![json!({ "page": app_shell::catalogue::OVERVIEW }), json!({ "go": "map" }), frames(2), json!("settle"), frames(1)]]);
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
    let end = run.play(script([opened(&recording), vec![json!("export"), json!("export-start"), frames(1)]]), &[]);
    assert!(end["export"]["detail"].as_str().unwrap().contains(app_shell::shell::EXPORT_NOT_BUILT), "{:#}", end["export"]);
}

#[test]
fn a_widget_whose_family_is_not_built_shows_the_named_body() {
    use app_state::document::Stored;
    use app_state::layout::{Cell, PlacementId, ViewRef};
    let run = Run::new("unbuilt");
    let recording = run.recording("campaign");
    let catalogue = app_shell::catalogue::build();
    let mut document = catalogue.document();
    let mut placement = document.pages[0].layouts[0].placements[0].clone();
    placement.id = PlacementId(999);
    placement.view = ViewRef { kind: "time-chart".into(), view: "line".into() };
    placement.cell = Cell { x: 0, y: 99, w: 4, h: 6 };
    document.pages[0].layouts[0].placements.push(placement);
    let config = run.data().join(platform::Layout::CURRENT.app_folder());
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("pages.json"), serde_json::to_vec(&Stored(document)).unwrap()).unwrap();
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
        vec![json!({ "speed": 0 }), json!("play"), frames(1), json!({ "snapshot": run.path("shown.json") })],
        vec![json!("hide"), frames(5), json!({ "snapshot": run.path("hidden.json") })],
        vec![json!("unhide"), frames(2)],
    ]);
    let end = run.play(steps, &[]);
    let (shown, hidden) = (run.snapshot("shown.json"), run.snapshot("hidden.json"));
    assert_eq!(hidden["frames"]["drawn"], shown["frames"]["drawn"], "a hidden window draws nothing");
    assert_eq!(hidden["frames"]["hidden"], 5);
    assert_eq!(hidden["playback"]["sample"]["playing"], false, "no visible window pauses the clock");
    assert_eq!(end["frames"]["drawn"].as_u64().unwrap(), shown["frames"]["drawn"].as_u64().unwrap() + 2);
}

#[test]
fn a_device_lost_while_hidden_is_noticed_before_the_frame_is_skipped_and_the_window_is_rebuilt() {
    let run = Run::new("lost");
    let recording = run.recording("campaign");
    let steps = script([
        opened(&recording),
        vec![json!({ "go": "map" }), frames(1), json!("hide"), json!("device-lost"), frames(1), json!({ "snapshot": run.path("lost.json") })],
        vec![json!("unhide"), json!({ "go": "analytics" }), frames(1), json!("settle"), frames(2)],
    ]);
    let end = run.play(steps, &[]);
    let lost = run.snapshot("lost.json");
    assert_eq!(lost["frames"]["deviceLosses"], 1, "the loss is handled while the window is hidden");
    assert!(lost["notices"].as_array().unwrap().iter().any(|notice| notice.as_str().unwrap().contains("graphics device was lost")));
    assert_ne!(lost["map"]["page"]["state"], "ready", "the map made on the lost device is gone: {:#}", lost["map"]);
    assert!(end["frames"]["drawn"].as_u64().unwrap() > lost["frames"]["drawn"].as_u64().unwrap(), "frames are drawn again on the new device");
    assert!(!end["dashboard"]["widgets"].as_array().unwrap().is_empty());
}

#[test]
fn a_map_that_cannot_open_is_a_named_failure_with_a_retry_and_the_dashboard_carries_on() {
    let run = Run::new("map");
    let recording = run.recording("campaign");
    let steps = script([vec![json!({ "load": recording }), json!("settle"), json!({ "go": "map" }), frames(3), json!({ "snapshot": run.path("map.json") })], opened(&recording)]);
    let end = run.play(steps, &["--game", &run.path("no-game"), "--user", &run.path("no-user")]);
    let map = run.snapshot("map.json");
    assert_eq!(map["map"]["page"]["state"], "failed", "{:#}", map["map"]);
    assert!(labels(&map).iter().any(|label| label == app_shell::chrome::TRY_AGAIN));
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
}

fn find<'a>(snapshot: &'a Value, label: &str) -> Option<&'a Value> {
    snapshot["accessibility"].as_array().unwrap().iter().find(|node| node["label"].as_str() == Some(label) || node["value"].as_str() == Some(label))
}

fn config(run: &Run) -> PathBuf {
    let config = run.data().join(platform::Layout::CURRENT.app_folder());
    std::fs::create_dir_all(&config).unwrap();
    config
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
    assert_eq!(folders["location"], "settings/folders");
    for field in ["Game folder", "Paradox user folder", "Recordings folder", app_shell::settings_page::CHOOSE] {
        assert!(find(&folders, field).is_some(), "the folders page offers {field}");
    }
    assert_eq!(end["settings"]["folders"]["recordings"].as_str().map(|p| p.replace('\\', "/")), Some(typed.replace('\\', "/")));
    assert_eq!(end["library"]["state"], "listed", "{:#}", end["library"]);
    assert_eq!(end["library"]["entries"][0]["name"], "first");
    assert_eq!(end["settings"]["appearance"]["scheme"], "Light");
    assert_eq!(end["writes"]["settings"]["state"], "saved");
    let written: Value = serde_json::from_slice(&std::fs::read(config(&run).join("settings.json")).unwrap()).unwrap();
    assert_eq!(written["document"]["appearance"]["scheme"], "Light", "the change is in the file, written atomically");
    assert!(end["watching"].as_str().is_some_and(|watched| watched.replace('\\', "/") == typed.replace('\\', "/")), "the chosen folder is watched: {:#}", end["watching"]);
}

#[test]
fn a_failed_settings_write_shows_the_failure_and_its_retry() {
    let run = Run::new("unwritten");
    std::fs::create_dir_all(config(&run).join("settings.json")).unwrap();
    let steps = script([vec![frames(1), json!({ "settings-patch": { "appearance": { "scheme": "Light" } } }), frames(1), json!("settle"), frames(1), json!({ "press": "Settings" }), frames(2)]]);
    let end = run.play(steps, &[]);
    assert_eq!(end["writes"]["settings"]["state"], "failed", "{:#}", end["writes"]);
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
    assert_eq!(listed["library"]["entries"].as_array().unwrap().len(), 2);
    let clicked = run.snapshot("clicked.json");
    assert!(clicked["campaigns"][0]["path"].as_str().unwrap().ends_with("alpha.battleplan"), "{:#}", clicked["campaigns"]);
    assert!(end["libraryLists"].as_u64().unwrap() > listed["libraryLists"].as_u64().unwrap(), "the search box gaining focus asks for a fresh listing");
    let paths: Vec<&str> = end["campaigns"].as_array().unwrap().iter().map(|c| c["path"].as_str().unwrap()).collect();
    assert!(paths.iter().any(|p| p.ends_with("bravo.battleplan")), "Enter opens the only match: {paths:?}");
}

#[test]
fn start_up_notices_are_drawn_from_their_machine_and_dismissed_through_it() {
    let run = Run::new("notices");
    std::fs::write(config(&run).join("pages.json"), br#"{"version":99,"document":{}}"#).unwrap();
    let steps = script([vec![frames(2), json!({ "snapshot": run.path("shown.json") }), json!({ "press": "Dismiss" }), frames(2)]]);
    let end = run.play(steps, &[]);
    let shown = run.snapshot("shown.json");
    let text = shown["startNotices"][0].as_str().expect("the unreadable file is named").to_owned();
    assert!(text.contains("version 99"), "{text}");
    assert!(find(&shown, &text).is_some(), "the notice is on screen");
    assert_eq!(end["startNotices"], json!([]));
    assert_eq!(std::fs::read(config(&run).join("pages.json")).unwrap(), br#"{"version":99,"document":{}}"#, "the unreadable file is kept");
}

#[test]
fn closing_with_unsaved_writes_goes_through_the_leave_prompt() {
    let run = Run::new("leave");
    std::fs::create_dir_all(config(&run).join("settings.json")).unwrap();
    let failing = vec![frames(1), json!({ "settings-patch": { "appearance": { "scheme": "Light" } } }), frames(1), json!("settle"), frames(1), json!("leave"), frames(2)];
    run.play(script([failing.clone(), vec![json!({ "snapshot": run.path("asking.json") })]]), &[]);
    let asking = run.snapshot("asking.json");
    assert_eq!(asking["leaving"], "asking", "{:#}", asking["leaving"]);
    let prompt = &asking["prompt"];
    assert!(find(&asking, prompt["title"].as_str().unwrap()).is_some(), "the machine's prompt is on screen: {prompt:#}");
    let discard = prompt["discard"].as_str().unwrap().to_owned();
    let end = run.play(script([failing, vec![json!({ "press": discard }), frames(2)]]), &[]);
    assert_eq!(end["exit"], true, "discarding closes the app");
}

#[test]
fn a_settled_app_draws_nothing_and_an_event_draws_then_settles_again() {
    let run = Run::new("idle");
    let recording = run.recording("campaign");
    let steps = script([
        vec![json!({ "load": recording }), json!("settle"), frames(1), json!({ "go": "map" })],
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
    let steps = script([opened(&recording), vec![json!({ "snapshot": run.path("top.json") }), json!({ "click": { "x": 700.0, "y": 300.0 } }), json!({ "key": { "name": "PageDown" } }), frames(3)]]);
    let end = run.play(steps, &[]);
    let top = run.snapshot("top.json");
    let total = top["dashboard"]["widgets"].as_array().unwrap().len();
    assert_eq!(total, 12);
    assert!(top["visibleWidgets"].as_u64().unwrap() < 12, "only the widgets inside the area are shown: {}", top["visibleWidgets"]);
    let y = |snapshot: &Value| snapshot["dashboard"]["widgets"][0]["shown"][1].as_f64().unwrap();
    assert!(y(&end) < y(&top), "PageDown scrolls the grid up: {} then {}", y(&top), y(&end));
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
