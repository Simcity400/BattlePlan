use crate::common::{self, battleplan};

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

struct Run {
    dir: PathBuf,
    unscaled: bool,
}

impl Run {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("battleplan-shell-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
        Self { dir, unscaled: false }
    }

    fn data(&self) -> PathBuf {
        self.dir.join("data")
    }

    fn unscaled(name: &str) -> Self {
        let mut run = Self::new(name);
        run.unscaled = true;
        run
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

    fn attempt(&self, steps: Value, end: &Path, extra: &[&str]) -> std::process::Output {
        self.attempt_in(&self.data(), steps, end, extra)
    }

    fn attempt_in(&self, data: &Path, steps: Value, end: &Path, extra: &[&str]) -> std::process::Output {
        let mut steps = steps;
        if let Value::Array(list) = &mut steps {
            list.insert(0, json!({ "scratch": self.dir.to_string_lossy() }));
        }
        let script = self.dir.join("script.json");
        std::fs::write(&script, serde_json::to_vec(&steps).unwrap()).unwrap();
        let elsewhere = self.dir.join("elsewhere");
        let mut command = Command::new(battleplan());
        command.arg("--headless").arg("--data").arg(data).arg("--script").arg(&script).arg("--snapshot").arg(end).arg("--size").arg("1280x800");
        if self.unscaled {
            command.arg("--scale").arg(common::one_pixel_per_point());
        }
        command.args(extra);
        for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
            command.env(name, &elsewhere);
        }
        command.env_remove(recorder_forms::local_cache::FORM_CACHE_ENV);
        command.env("BATTLEPLAN_BUNDLED_FONTS", "1");
        command.env("BATTLEPLAN_TEST_SHADER_CACHE", std::env::temp_dir().join("battleplan-test-shaders"));
        command.env("BATTLEPLAN_HEADLESS_NO_DRAW", "1");
        command.output().unwrap()
    }

    fn play(&self, steps: Value, extra: &[&str]) -> Value {
        let out = self.attempt(steps, &self.dir.join("end.json"), extra);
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
    synthetic_of(path, dashboard_base::test_fixtures::CAMPAIGN);
}

fn synthetic_of(path: &Path, campaign: &[u8]) {
    synthetic_hours(path, campaign, 48);
}

fn synthetic_hours(path: &Path, campaign: &[u8], hours: i32) {
    common::cached_fixture_recording(path, campaign, hours);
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

fn past_first_run() -> Vec<Value> {
    vec![frames(1), app(json!({ "Go": "Map" })), frames(1)]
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

fn said(out: &std::process::Output) -> String {
    const STAGES: [&str; 3] = ["battleplan: headless run started", "battleplan: device ready", "battleplan: shell ready"];
    String::from_utf8_lossy(&out.stderr).lines().filter(|line| line.starts_with("battleplan: ") && !STAGES.contains(line)).collect::<Vec<_>>().join("\n")
}

fn config(run: &Run) -> PathBuf {
    let config = run.data().join(platform::Layout::CURRENT.app_folder());
    std::fs::create_dir_all(&config).unwrap();
    config
}

fn shared_folders(run: &Run) -> PathBuf {
    config(run).join(replay_settings::shared_folders::FILE)
}

fn share_folders(run: &Run, recordings: Option<&Path>, user: Option<&Path>) {
    let folders = replay_settings::shared_folders::SharedFolders { recordings: recordings.map(Path::to_path_buf), user: user.map(Path::to_path_buf), ..Default::default() };
    std::fs::write(shared_folders(run), serde_json::to_vec(&folders).unwrap()).unwrap();
}

fn shared(run: &Run) -> replay_settings::shared_folders::SharedFolders {
    serde_json::from_slice(&std::fs::read(shared_folders(run)).unwrap()).unwrap()
}

fn type_folder(field: &str, path: &str) -> Vec<Value> {
    vec![json!({ "press": field }), frames(1), json!({ "key": { "name": "A", "ctrl": true } }), json!({ "text": path }), frames(1), json!({ "key": { "name": "Enter" } })]
}

const LIGHT: &str = "Colour Scheme: Light";

fn named_theme(name: &str) -> Value {
    let theme = app_state::settings::Theme { id: name.into(), name: name.into(), ..app_state::look::built_in_theme(app_state::look::reference()) };
    serde_json::to_value(theme).unwrap()
}

fn light() -> Value {
    let mut settings = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    settings["appearance"]["scheme"] = json!("Light");
    app(json!({ "Settings": settings }))
}

#[test]
fn an_opened_recording_shows_its_dashboard_page_with_every_widget_in_a_named_state() {
    app_shell::install();
    let run = Run::new("open");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let shot = run.path("dashboard.png");
    let end = run.play(script([opened(&recording), vec![json!({ "shot": shot })]]), &[]);
    assert_eq!(end["app"]["location"], "Analytics");
    assert_eq!(end["app"]["campaigns"][0]["state"], "open", "{:#}", end["app"]["campaigns"]);
    assert_eq!(end["resources"]["readers"], 1);
    let placements = end["app"]["page"]["widgets"].as_array().unwrap();
    let widgets = end["dashboard"]["widgets"].as_array().unwrap();
    assert_eq!(end["app"]["page"]["id"], fixture::PAGE);
    assert_eq!(widgets.len(), placements.len(), "every placement on the shown page is drawn");
    assert_eq!(widgets.len(), fixture::VIEWS.len());
    let map = pixel_bounds(&end, find(&end, app_shell::chrome::CAMPAIGN_MAP).unwrap());
    assert_eq!(map[1].round(), widgets[0]["rect"][1].as_f64().unwrap(), "Campaign Map starts at the top of the first widget");
    for widget in widgets {
        assert!(widget["body"].is_string(), "every widget names its body: {widget:#}");
        assert!(widget["faults"].is_null(), "no widget has scene faults: {widget:#}");
        assert!(["picture", "choose"].contains(&widget["body"].as_str().unwrap()), "baked data gives a picture or names its choice: {widget:#}");
        if widget["body"] == "picture" {
            assert!(!widget["drawn"].as_array().unwrap().is_empty(), "a picture reports what it drew: {widget:#}");
        }
    }
    let labels = labels(&end);
    for wanted in [app_shell::chrome::TIMELINE, app_shell::chrome::REPLAY, "Campaign Map", fixture::LABEL] {
        assert!(labels.iter().any(|label| label == wanted), "the accessibility tree names {wanted}: {labels:?}");
    }
    assert!(std::fs::metadata(&shot).unwrap().len() > 0);
}

#[cfg(windows)]
mod memory {
    use super::*;

    #[test]
    fn opening_and_walking_a_recording_stays_under_one_gigabyte() {
        app_shell::install();
        let run = Run::new("memory");
        let recording = run.recording("campaign");
        let catalogue = fixture::every_view();
        pages_file(&run, &catalogue.document());
        let pictured = |name: &str| json!({ "until-pictured": { "name": name, "seconds": 60 } });
        let mut steps = vec![json!({ "draw": true }), app(json!({ "Go": "Analytics" }))];
        for page in &catalogue.pages {
            steps.push(app(json!({ "Pages": { "Show": page.id.0 } })));
            steps.push(pictured(&page.id.0));
        }
        let mut args = vec!["--recording", &recording];
        let game = std::env::var("BATTLEPLAN_SHELL_GAME");
        let user = std::env::var("BATTLEPLAN_SHELL_USER");
        if let (Some(_), Ok(game), Ok(user)) = (std::env::var_os("BATTLEPLAN_SHELL_RECORDING"), &game, &user) {
            args.extend(["--game", game.as_str(), "--user", user.as_str()]);
            steps.extend([
                app(json!({ "Go": "Map" })),
                pictured("campaign_map"),
                json!({ "play": { "name": "playing", "speeds": [5], "from": 0.5, "seconds": 2 } }),
                app(json!({ "Go": "Analytics" })),
                pictured("returned"),
            ]);
        }
        let out = run.attempt(Value::Array(steps), &run.dir.join("end.json"), &args);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let stdout = String::from_utf8(out.stdout).unwrap();
        let report: Value = serde_json::from_str(stdout.lines().rev().find(|line| line.starts_with('{')).unwrap()).unwrap();
        for (name, step) in report["steps"].as_object().unwrap() {
            if name == "playing" {
                assert!(step["runs"][0]["frames"].as_u64().is_some_and(|frames| frames > 0));
            } else {
                assert_eq!(step["done"], true, "{name}: {}", step["failed"]);
            }
            let bytes = step["memory"]["peakPrivateWorkingSetBytes"].as_u64().unwrap();
            assert!((1..1_000_000_000).contains(&bytes), "{name} used {bytes} bytes");
        }
    }
}

#[test]
fn a_storm_times_every_seeded_change_to_its_finished_picture() {
    app_shell::install();
    let run = Run::new("storm");
    let recording = run.recording("campaign");
    let catalogue = fixture::every_view();
    pages_file(&run, &catalogue.document());
    let pages: Vec<String> = catalogue.pages.iter().take(2).map(|page| page.id.0.clone()).collect();
    let steps = vec![
        json!({ "draw": true }),
        json!({ "measure": { "name": "opened" } }),
        app(json!({ "Go": "Analytics" })),
        app(json!({ "Pages": { "Show": pages[0] } })),
        json!({ "until-pictured": { "name": "pictured", "seconds": 60 } }),
        json!({ "lap": { "name": "opened" } }),
        json!({ "storm": { "name": "storm", "seed": 7, "transitions": 24, "pages": pages, "mix": { "seek-near": 2, "seek-far": 1, "page": 1 }, "seconds": 30 } }),
    ];
    let out = run.attempt(Value::Array(steps), &run.dir.join("end.json"), &["--recording", &recording]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let report: Value = serde_json::from_str(stdout.lines().rev().find(|line| line.starts_with('{')).unwrap()).unwrap();
    assert!(report["steps"]["opened"]["ms"].as_f64().is_some_and(|ms| ms > 0.0), "a lap is the time since its measure: {:#}", report["steps"]["opened"]);
    let storm = &report["steps"]["storm"];
    assert_eq!((storm["transitions"].as_u64(), storm["timedOut"].as_u64()), (Some(24), Some(0)), "every change reaches its finished picture: {:#}", storm["timedOutPending"]);
    assert!(storm["perSecond"].as_f64().is_some_and(|rate| rate > 0.0));
    let changes = storm["changes"].as_object().unwrap();
    assert_eq!(changes.keys().map(String::as_str).collect::<Vec<_>>(), ["page", "seek-far", "seek-near"], "the seed gives every kind in the mix");
    assert_eq!(changes.values().map(|change| change["transitions"].as_u64().unwrap()).sum::<u64>(), 24);
    for (kind, change) in changes {
        assert!(change["wallMs"]["p50"].as_f64().is_some_and(|ms| ms > 0.0), "{kind}: {change:#}");
        assert!(change["frames"]["max"].as_f64().is_some_and(|frames| frames >= 1.0), "{kind} drew its picture: {change:#}");
    }
    let end = run.snapshot("end.json");
    assert_eq!(end["app"]["location"], "Analytics");
    assert_eq!(end["app"]["playback"]["playing"], false);
}

#[test]
fn a_seek_moves_the_sample_and_playing_advances_it_by_the_frames_given() {
    app_shell::install();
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
    app_shell::install();
    let run = Run::new("outside");
    let recording = run.recording("campaign");
    let (_, last) = extent(&run.play(script([opened(&recording)]), &[]));
    let end = run.play(script([
        opened(&recording),
        vec![json!({ "snapshot": run.path("before.json") }), app(json!({ "Playback": { "Seek": last + 1000 } })), frames(1)],
    ]), &[]);
    let before = run.snapshot("before.json");
    assert!(notices(&end).iter().any(|text| text == app_state::playback::OUTSIDE_BRANCH), "{:#}", end["app"]["notices"]);
    assert_eq!(end["app"]["playback"], before["app"]["playback"]);
    assert_eq!(end["dashboard"]["generation"], before["dashboard"]["generation"], "a refusal does not rebuild the page");
}

#[test]
fn closing_a_recording_releases_its_reader() {
    app_shell::install();
    let run = Run::new("close");
    let recording = run.recording("campaign");
    let end = run.play(script([opened(&recording), vec![app(json!({ "Campaign": [0, "Close"] })), frames(2)]]), &[]);
    assert_eq!(end["app"]["campaigns"], json!([]));
    assert_eq!(end["resources"]["readers"], 0);
    assert_eq!(end["resources"]["readersReleased"], 1);
    assert_eq!(end["dashboard"]["widgets"], json!([]));
    assert_eq!(end["app"]["playback"]["hour"], Value::Null);
}

fn native_recording(run: &Run, name: &str) -> String {
    let path = run.dir.join(format!("{name}.battleplan"));
    synthetic(&path);
    path.to_string_lossy().into_owned()
}

fn shown_values(snapshot: &Value) -> Vec<(String, String, Vec<(String, String)>)> {
    let views: Vec<(String, String)> = snapshot["app"]["page"]["widgets"].as_array().unwrap().iter().map(|w| (w["kind"].as_str().unwrap_or("").to_owned(), w["view"].as_str().unwrap_or("").to_owned())).collect();
    snapshot["dashboard"]["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .zip(views)
        .map(|(widget, (kind, view))| {
            let body = widget["body"].as_str().unwrap_or("").to_owned();
            let values = widget["semantics"].as_array().unwrap().iter().filter_map(|node| Some((node["name"].as_str()?.to_owned(), node["value"].as_str()?.to_owned()))).collect();
            (format!("{kind}/{view}"), body, values)
        })
        .collect()
}

fn sorted(values: &[(String, String)]) -> Vec<(String, String)> {
    let mut values = values.to_vec();
    values.sort();
    values
}

#[test]
fn a_new_format_recording_opens_on_one_reader_shows_what_it_holds_and_releases_it_on_close() {
    app_shell::install();
    let run = Run::new("native-open");
    fixture::install(&run);
    let native = native_recording(&run, "native");
    let far = 0;
    let scrubbed = |name: &str| vec![app(json!({ "Playback": { "Seek": far } })), frames(1), json!("settle"), frames(1), json!("settle"), frames(1), json!({ "snapshot": run.path(name) })];
    let on_the_map = |name: &str| vec![app(json!({ "Go": "Map" })), frames(2), json!("settle"), frames(1), json!({ "snapshot": run.path(name) }), app(json!({ "Go": "Analytics" })), frames(1)];
    let mut opened_once = opened(&native);
    opened_once.insert(3, json!({ "until-snapshot": { "at": "/map/destroyed", "is": 1, "seconds": 60.0 } }));
    let steps = script([
        opened_once,
        vec![json!({ "snapshot": run.path("native.json") })],
        scrubbed("native-far.json"),
        on_the_map("native-map.json"),
        vec![app(json!({ "Campaign": [0, "Close"] })), frames(2), json!("settle"), frames(1), json!({ "snapshot": run.path("closed.json") })],
    ]);
    run.play(steps, &[]);
    let opened_native = run.snapshot("native.json");
    assert_eq!(opened_native["app"]["campaigns"][0]["state"], "open", "{:#}", opened_native["app"]["campaigns"]);
    assert_eq!(opened_native["resources"]["readers"], 1);
    assert_eq!(opened_native["resources"]["recordingReaders"], 1, "one reader is open for the recording, shared by every surface");
    let native_far = run.snapshot("native-far.json");
    assert_eq!(native_far["app"]["playback"]["hour"], far);
    for shot in [&opened_native, &native_far] {
        assert!(shown_values(shot).iter().any(|(view, body, values)| view.ends_with("/table") && body == "picture" && !values.is_empty()));
        assert!(shot["countries"]["list"].as_array().unwrap().iter().any(|country| country["name"] == "Zedland"));
    }
    let race = |shot: &Value| shown_values(shot).into_iter().find(|(view, ..)| view == "factories/race").map(|(_, _, values)| values);
    assert_ne!(race(&opened_native), race(&native_far), "the hour scrubbed to shows that hour's values, not the opening hour's");
    let map = run.snapshot("native-map.json");
    assert_eq!(map["map"]["opened"].as_u64().unwrap(), native_far["map"]["opened"].as_u64().unwrap() + 1, "the map page makes one map for its visit: {} then {}", native_far["map"], map["map"]);
    let hours = |shot: &Value| shot["map"]["given"]["pieces"].as_array().map(|pieces| pieces.iter().map(|piece| (piece[1].clone(), piece[2].clone())).collect::<Vec<_>>());
    assert!(hours(&map).is_some_and(|hours| !hours.is_empty()), "the map is given the history it shows: {:#}", map["map"]);
    let closed = run.snapshot("closed.json");
    assert_eq!(closed["resources"]["readers"], 0);
    assert_eq!(closed["resources"]["recordingReaders"], 0, "closing the recording leaves no reader alive");

}
#[test]
fn a_second_open_while_one_is_opening_makes_the_first_reply_stale_and_drops_its_reader() {
    app_shell::install();
    let run = Run::new("stale");
    let first = run.recording("first");
    let second = run.recording("second");
    let steps = script([vec![app(json!({ "Load": first })), app(json!({ "Campaign": [0, { "Open": second }] })), json!("settle"), frames(1), json!("settle"), frames(1)]]);
    let end = run.play(steps, &[]);
    assert!(end["resources"]["readersDroppedStale"].as_u64().is_some_and(|dropped| dropped <= 1), "the first open is cancelled before it builds a reader, or its reader is dropped as stale: {:#}", end["resources"]);
    assert_eq!(end["resources"]["readersOpened"], 1);
    assert_eq!(end["resources"]["readers"], 1);
    assert_eq!(end["app"]["campaigns"][0]["path"].as_str().map(|p| p.replace('\\', "/")), Some(second.replace('\\', "/")));
}

#[test]
fn with_a_data_folder_given_nothing_is_written_outside_it() {
    app_shell::install();
    let run = Run::new("folders");
    let recording = run.recording("campaign");
    let steps = script([opened(&recording), vec![app(json!({ "Pages": "AddPage" })), frames(1), app(json!({ "Pages": "Back" })), app(json!({ "Go": "Map" })), frames(2), json!("settle"), frames(1)]]);
    run.play(steps, &[]);
    assert_eq!(std::fs::read_dir(run.dir.join("elsewhere")).unwrap().count(), 0, "the user's own folders are untouched");
    let mut outside: Vec<String> = std::fs::read_dir(&run.dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    outside.sort();
    assert_eq!(outside, ["campaign.battleplan", "data", "elsewhere", "end.json", "script.json"]);
    assert!(run.data().join(platform::Layout::CURRENT.app_folder()).is_dir());
}

#[test]
fn a_map_export_reaches_the_job_and_without_the_game_s_folders_ends_with_the_map_s_own_refusal() {
    app_shell::install();
    let run = Run::new("map-export");
    let recording = native_recording(&run, "campaign");
    let out = run.path("map.png");
    let config = app_state::export::ExportConfig { output: app_state::export::Output::Picture, at: 20.0, width: 640, height: 360, ..app_state::export::ExportConfig::new(playback_clock::Extent { first: 0, last: 47 }) };
    let steps = script([opened(&recording), vec![app(json!({ "ExportOf": "Map" })), app(json!({ "Export": { "Edit": config } })), app(json!({ "Export": { "Destination": out } })), app(json!({ "Export": "Start" })), frames(1), json!("settle"), frames(1)]]);
    let end = run.play(steps, &[]);
    assert_eq!(end["app"]["export"]["state"], "failed", "{:#}", end["app"]["export"]);
    assert!(end["app"]["export"]["why"].as_str().is_some_and(|why| why.contains("game folder")), "the map's own refusal: {:#}", end["app"]["export"]);
    assert!(!std::path::Path::new(&out).exists(), "a refused export writes nothing");
}

#[test]
fn the_app_exports_the_chosen_page_as_a_verified_picture_through_the_one_job() {
    app_shell::install();
    let run = Run::new("export-picture");
    let backup = run.dir.join("backup.battleplan");
    synthetic_hours(&backup, dashboard_base::test_fixtures::CAMPAIGN, 12);
    let recording = native_recording(&run, "campaign");
    pages_file(&run, &fixture::of(&[("factories", "race"), ("army-size", "race")]));
    let out = run.path("page.png");
    std::fs::write(&out, b"the picture before").unwrap();
    let config = app_state::export::ExportConfig { output: app_state::export::Output::Picture, at: 20.0, width: 1280, height: 720, ..app_state::export::ExportConfig::new(playback_clock::Extent { first: 0, last: 47 }) };
    let steps = script([
        opened(backup.to_str().unwrap()),
        opened(&recording),
        vec![
            app(json!({ "Show": 1 })),
            app(json!({ "ExportOf": { "Page": fixture::PAGE } })),
            app(json!({ "Export": { "Edit": config } })),
            app(json!({ "Export": { "Destination": out } })),
            app(json!({ "Export": "Start" })),
            frames(1),
            json!("settle"),
            frames(2),
        ],
    ]);
    let end = run.play(steps, &[]);
    assert_eq!(end["resources"]["readers"], 2, "the same campaign is open from two paths");
    assert_eq!(end["app"]["export"]["state"], "done", "{:#}", end["app"]["export"]);
    assert_eq!(end["app"]["export"]["output"].as_str().map(|path| path.replace('\\', "/")), Some(out.replace('\\', "/")));
    let shot = app_capture::Shot::read_png(std::path::Path::new(&out)).expect("the published picture reads back");
    assert_eq!([shot.width, shot.height], [1280, 720], "the picture has the chosen size");
    let mut left: Vec<String> = std::fs::read_dir(&run.dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).filter(|name| name.contains("page")).collect();
    left.sort();
    assert_eq!(left, ["page.png"], "the stage was published over the confirmed file and nothing else was left");
}

fn text_size(panel: &Value, size: u32) -> Vec<Value> {
    let field = panel["accessibility"].as_array().unwrap().iter().find(|node| node["label"] == app_shell::popovers::TEXT_SIZE && node["role"] == "TextInput").and_then(rect).expect("the text size can be typed");
    let press = json!({ "click": { "x": (field[0] + field[2]) / 2.0, "y": (field[1] + field[3]) / 2.0 } });
    vec![press, frames(2), json!({ "key": { "name": "a", "ctrl": true } }), json!({ "text": size.to_string() }), json!({ "key": { "name": "Enter" } }), frames(10)]
}

#[test]
fn an_export_edits_its_own_copies_of_the_widgets_undoes_and_reopens_as_it_was_left() {
    app_shell::install();
    let run = Run::unscaled("export-editor");
    let recording = native_recording(&run, "campaign");
    pages_file(&run, &fixture::of(&[("factories", "race"), ("army-size", "race")]));
    let page = || app(json!({ "ExportOf": { "Page": fixture::PAGE } }));
    let snapshot = |name: &str| json!({ "snapshot": run.path(name) });
    let press = |label: &str| vec![json!({ "press": label }), frames(20)];
    let probe = run.play(script([opened(&recording), vec![seek(30), frames(2), page(), frames(20), snapshot("opened.json")], press("Factories Settings")]), &[]);
    let opened_at = run.snapshot("opened.json")["exportPreview"].clone();
    let ids = |export: &Value| export["widgets"].as_array().unwrap().iter().map(|widget| widget["id"].as_u64().unwrap()).collect::<Vec<_>>();
    assert_eq!(opened_at["previewHour"], 30, "the preview opens on the hour being watched, not the first recorded one");
    assert_eq!((ids(&opened_at), opened_at["size"].clone()), (vec![1, 2], json!([1920, 1080])), "a page small enough to read is exported whole");
    assert_eq!(probe["exportPreview"]["selected"], 1, "a row of the export's contents opens that widget's settings");
    let tile = |snapshot: &Value, title: &str| {
        let nodes = snapshot["accessibility"].as_array().unwrap();
        let node = nodes.iter().rfind(|node| node["label"].as_str() == Some(title) && node["role"] == "Button").unwrap_or_else(|| panic!("{title} is a tile of the preview"));
        rect(node).unwrap()
    };
    let at = tile(&probe, "Factories");
    let click = json!({ "click": { "x": (at[0] + at[2]) / 2.0, "y": (at[1] + at[3]) / 2.0 } });
    let end = run.play(
        script([
            vec![seek(30), frames(2), page(), frames(20)],
            press("Factories Settings"),
            text_size(&probe, 101),
            vec![snapshot("larger.json")],
            press("Back To Export Settings"),
            vec![snapshot("back.json"), click, frames(5), json!({ "key": { "name": "ArrowRight" } }), frames(5), snapshot("swapped.json"), json!({ "key": { "name": "z", "ctrl": true } }), frames(5), snapshot("undone.json"), json!({ "key": { "name": "y", "ctrl": true } }), frames(5)],
            vec![app(json!({ "Export": "Dismiss" })), frames(10), page(), frames(20), snapshot("reopened.json")],
            press("Loop"),
            vec![snapshot("loop.json")],
            press("Video"),
            vec![snapshot("video.json"), app(json!({ "Export": "Dismiss" })), frames(10)],
        ]),
        &["--recording", &recording],
    );
    let zoom = || written_pages(&run)["pages"][0]["layouts"][0]["placements"].as_array().unwrap().iter().find(|held| held["id"] == 1).unwrap()["zoom"].clone();
    assert_eq!(end["app"]["export"]["state"], "idle");
    assert_eq!(zoom(), 100, "the export's settings never reach the page by themselves");
    let export = |name: &str| run.snapshot(name)["exportPreview"].clone();
    assert_eq!(export("larger.json")["widgets"][0]["zoom"], 101, "the export's own copy changed");
    assert_eq!(export("back.json")["selected"], Value::Null, "the widget's panel goes back to the export's own settings");
    assert_eq!((ids(&export("swapped.json")), ids(&export("undone.json"))), (vec![2, 1], vec![1, 2]), "an arrow key swaps the widget with its neighbour and Ctrl+Z puts it back");
    let reopened = export("reopened.json");
    assert_eq!((ids(&reopened), reopened["widgets"][1]["zoom"].clone()), (vec![2, 1], json!(101)), "the export reopens with the order and settings it was left with");
    let sizes = ["loop.json", "video.json"].map(|name| export(name)["size"].clone());
    assert_eq!(sizes, [json!([640, 360]), json!([1920, 1080])], "a loop keeps the frame's shape, and a video made after one is full size again");
    run.play(script([vec![page(), frames(20), app(json!({ "ExportToPage": 1 })), frames(20), json!("settle"), frames(2)]]), &["--recording", &recording]);
    assert_eq!(zoom(), 101, "Save To Page takes the export's copy back to the page, and the app remembers it between starts");
}

#[test]
fn an_export_only_resized_reopens_that_way_and_a_preset_brings_back_its_widgets_settings() {
    app_shell::install();
    let run = Run::unscaled("export-kept");
    let recording = native_recording(&run, "campaign");
    pages_file(&run, &fixture::of(&[("factories", "race"), ("army-size", "race")]));
    let page = || app(json!({ "ExportOf": { "Page": fixture::PAGE } }));
    let snapshot = |name: &str| json!({ "snapshot": run.path(name) });
    let preset = |event: &str| app(json!({ "ExportPreset": { event: "Mine" } }));
    let tile = |shot: &Value| shot["accessibility"].as_array().unwrap().iter().rfind(|node| node["label"] == "Factories" && node["role"] == "Button").and_then(rect).expect("the widget is a tile of the preview");
    let panel = run.play(script([opened(&recording), vec![frames(2), page(), frames(20), snapshot("opened.json"), json!({ "press": "Factories Settings" }), frames(20)]]), &[]);
    let at = tile(&run.snapshot("opened.json"));
    run.play(
        script([
            vec![frames(2), page(), frames(20), json!({ "click": { "x": (at[0] + at[2]) / 2.0, "y": (at[1] + at[3]) / 2.0 } }), frames(10)],
            vec![json!({ "key": { "name": "ArrowRight", "shift": true } }), frames(20), snapshot("resized.json")],
            vec![app(json!({ "Export": "Dismiss" })), frames(10), page(), frames(20), snapshot("reopened.json"), json!({ "press": "Factories Settings" }), frames(20)],
            text_size(&panel, 101),
            vec![preset("Save"), frames(5)],
            text_size(&panel, 102),
            vec![snapshot("larger.json"), preset("Use"), frames(20), snapshot("preset.json")],
        ]),
        &["--recording", &recording],
    );
    let across = |name: &str| {
        let at = tile(&run.snapshot(name));
        at[2] - at[0]
    };
    let zoom = |name: &str| run.snapshot(name)["exportPreview"]["widgets"][0]["zoom"].clone();
    assert!((across("resized.json") - across("opened.json")).abs() > 1.0, "Shift and an arrow resizes the chosen widget");
    assert!((across("reopened.json") - across("resized.json")).abs() < 1.0, "an export that was only resized reopens as it was left");
    assert_eq!((zoom("larger.json"), zoom("preset.json")), (json!(102), json!(101)), "a preset brings back the widget as it was saved");
}

#[test]
fn the_export_timeline_zooms_in_to_single_hours_and_trims_at_the_date_it_shows() {
    app_shell::install();
    let run = Run::unscaled("export-timeline");
    let recording = native_recording(&run, "campaign");
    pages_file(&run, &fixture::of(&[("factories", "race")]));
    let page = || app(json!({ "ExportOf": { "Page": fixture::PAGE } }));
    let probe = run.play(script([opened(&recording), vec![frames(2), page(), frames(20)]]), &[]);
    let line = probe["accessibility"].as_array().unwrap().iter().find(|node| node["label"] == "Preview Date" && node["role"] == "Slider").and_then(rect).expect("the export has a timeline");
    let (across, y) = (line[2] - line[0], (line[1] + line[3]) / 2.0);
    let click = |share: f64, name: &str| vec![json!({ "click": { "x": line[0] + across * share, "y": y } }), frames(10), json!({ "snapshot": run.path(name) })];
    run.play(
        script([
            vec![frames(2), page(), frames(20)],
            click(0.4, "far-a.json"),
            click(0.6, "far-b.json"),
            vec![json!({ "wheel": { "x": line[0] + across * 0.5, "y": y, "dy": 4000.0 } }), frames(150)],
            click(0.4, "near-a.json"),
            click(0.6, "near-b.json"),
            vec![json!({ "key": { "name": "ArrowRight" } }), frames(10), json!({ "snapshot": run.path("stepped.json") }), json!({ "press": "End At This Date" }), frames(10), json!({ "snapshot": run.path("trimmed.json") })],
        ]),
        &["--recording", &recording],
    );
    let export = |name: &str| run.snapshot(name)["exportPreview"].clone();
    let hour = |name: &str| export(name)["previewHour"].as_i64().unwrap();
    let (far, near) = (hour("far-b.json") - hour("far-a.json"), hour("near-b.json") - hour("near-a.json"));
    assert!((1..far).contains(&near), "zoomed in, the same stretch of the line covers fewer hours: {far}, then {near}");
    assert_eq!(hour("stepped.json"), hour("near-b.json") + 1, "an arrow key moves the preview one hour");
    assert_eq!(export("trimmed.json")["to"], hour("stepped.json"), "the export ends on the hour the preview shows");
}

#[test]
fn the_command_line_renders_a_page_and_refuses_a_size_past_2160p_and_a_map_without_the_game_s_folders_by_name() {
    app_shell::install();
    let run = Run::new("export-command");
    let recording = native_recording(&run, "campaign");
    pages_file(&run, &fixture::of(&[("factories", "race"), ("army-size", "race")]));
    let out = run.path("page.png");
    let data = run.data().to_string_lossy().into_owned();
    let page = format!("page:{}", fixture::PAGE);
    let rendered = Command::new(battleplan()).args(["render", &recording, "--target", &page, "--hour", "20", "--size", "640x360", "--data", &data, "--out", &out]).output().unwrap();
    assert!(rendered.status.success(), "{}", String::from_utf8_lossy(&rendered.stdout));
    let reply: serde_json::Value = serde_json::from_slice(&rendered.stdout).expect("one JSON envelope");
    assert_eq!(reply["result"]["path"].as_str(), Some(out.as_str()), "the published path is in the reply");
    assert_eq!(reply["result"]["size"], serde_json::json!([640, 360]));
    let shot = app_capture::Shot::read_png(std::path::Path::new(&out)).expect("the rendered picture reads back");
    assert_eq!([shot.width, shot.height], [640, 360]);
    let uhd = Command::new(battleplan()).args(["export", &recording, "--target", &page, "--from", "10", "--to", "20", "--size", "4096x2160", "--data", &data, "--out", &run.path("uhd.mp4")]).output().unwrap();
    assert_eq!(uhd.status.code(), Some(2), "a size past 2160p is a refused argument");
    assert!(String::from_utf8_lossy(&uhd.stdout).contains(app_state::export::TOO_LARGE), "{}", String::from_utf8_lossy(&uhd.stdout));
    let empty = run.dir.join("no-game");
    std::fs::create_dir_all(&empty).unwrap();
    let mut settings = app_state::settings::Settings::default();
    (settings.folders.game, settings.folders.user) = (Some(empty.clone()), Some(empty));
    std::fs::write(config(&run).join("settings.json"), serde_json::to_vec(&app_state::document::Stored(settings)).unwrap()).unwrap();
    let map = Command::new(battleplan()).args(["render", &recording, "--target", "map", "--hour", "20", "--data", &data, "--out", &run.path("map.png")]).output().unwrap();
    assert_eq!(map.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&map.stdout).contains("game folder"), "without the game's folders the map refuses by its own name: {}", String::from_utf8_lossy(&map.stdout));
    assert!(!run.dir.join("uhd.mp4").exists() && !run.dir.join("map.png").exists(), "refused commands write nothing");
}

#[test]
fn a_widget_whose_family_is_not_built_shows_the_named_body() {
    app_shell::install();
    use app_state::layout::{Cell, ViewRef};
    let run = Run::new("unbuilt");
    let recording = run.recording("campaign");
    let mut document = fixture::document();
    let mut placement = fixture::placement(0, 999, Cell { x: app_state::layout::Share::ZERO, y: 99, w: app_state::layout::Share::new(1, 3), h: 6 });
    placement.view = ViewRef { kind: "time-chart".into(), view: "line".into() };
    document.pages[0].layouts[0].placements.push(placement);
    pages_file(&run, &document);
    let end = run.play(script([opened(&recording)]), &[]);
    let unbuilt = end["dashboard"]["widgets"].as_array().unwrap().iter().find(|widget| widget["placement"] == 999).cloned().expect("the unbuilt placement is drawn");
    assert_eq!(unbuilt["body"], "unavailable", "a family not built is a state the user acts on, never an empty or missing one");
    assert_eq!(unbuilt["reason"], app_shell::dashboard::NOT_BUILT);
    assert!(unbuilt["semantics"].as_array().unwrap().iter().any(|node| node["name"] == app_shell::dashboard::NOT_BUILT), "and it says so in plain words: {unbuilt:#}");
}

#[test]
fn a_hidden_window_draws_nothing_pauses_and_resumes_on_its_own() {
    app_shell::install();
    let run = Run::new("hidden");
    let recording = run.recording("campaign");
    let steps = script([
        opened(&recording),
        vec![json!({ "draw": true }), app(json!({ "Playback": { "Speed": 0 } })), app(json!({ "Playback": "Play" })), frames(1), json!({ "snapshot": run.path("shown.json") })],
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
fn a_graphics_driver_that_fails_while_a_picture_is_fetched_is_started_anew_and_only_twice_in_a_row_ends_the_window() {
    use app_capture::present::{Acquired, SurfaceAction, SurfaceState};
    use wgpu::CurrentSurfaceTexture::{Lost, Validation};
    let then = |failure, window: &mut SurfaceState, device_lost| app_shell::window::fetched(failure, window, device_lost).1;
    let mut window = SurfaceState::default();
    for (failure, device_lost, next) in [(Validation, true, SurfaceAction::Skip), (Lost, false, SurfaceAction::Recreate), (Validation, true, SurfaceAction::Skip)] {
        assert_eq!(then(failure, &mut window, device_lost), next, "the first failure since the last picture is recovered from");
        assert_eq!(window.after(Acquired::Frame, false), SurfaceAction::Draw, "and a picture that works makes it forgotten");
    }
    assert_eq!(then(Validation, &mut window, true), SurfaceAction::Skip);
    assert!(matches!(then(Validation, &mut window, true), SurfaceAction::End(_)), "a driver that fails again before any picture is not started anew for ever");
    assert!(matches!(then(Validation, &mut SurfaceState::default(), false), SurfaceAction::End(_)), "a mistake of our own is not taken for a failed driver");
}

#[test]
fn a_window_the_driver_refuses_is_tried_again_then_made_anew_and_given_up_only_after_a_while() {
    use app_capture::present::{Refused, SET_UP_WITHIN, SurfaceState};
    let mut window = SurfaceState::default();
    let first = std::time::Duration::ZERO;
    assert_eq!(window.refused(first), Refused::Again, "other work on the graphics card is no reason to give the picture up");
    assert_eq!(window.refused(first + SET_UP_WITHIN / 2), Refused::Anew);
    window.set_up();
    assert_eq!(window.refused(first + SET_UP_WITHIN), Refused::Again, "a window that was set up starts from the beginning");
    assert_eq!(window.refused(first + SET_UP_WITHIN * 2), Refused::End, "a window that is refused for good ends with its reason");
}

#[test]
fn the_graphics_device_after_a_loss_is_never_taken_for_the_lost_one() {
    let lost = app_shell::shell::Gpu::open_headless().unwrap();
    let next = app_shell::shell::Gpu::open_after(&lost).unwrap();
    assert!(next.device() != lost.device(), "what is kept for the lost device is not handed to the new one");
    let third = app_shell::shell::Gpu::open_after(&next).unwrap();
    assert!(third.device() != next.device());
}

#[test]
fn a_popped_out_map_stays_open_when_the_graphics_device_is_lost() {
    const LOSSES: u64 = 5;
    app_shell::install();
    let drivers: &[Option<&str>] = if cfg!(windows) { &[None, Some("dx12")] } else { &[None] };
    for driver in drivers {
        let run = Run::new(&format!("popped-lost-{}", driver.unwrap_or("usual")));
        let recording = run.recording("campaign");
        let script_path = run.dir.join("popped.json");
        let steps = script([vec![
            json!({ "scratch": run.dir.to_string_lossy() }), frames(2), app(json!({ "Open": recording })), json!({ "until": { "label": app_shell::chrome::REPLAY, "frames": 600 } }),
            app(json!({ "Go": "Map" })), frames(10), app(json!({ "PopOut": "Open" })), frames(120), json!({ "snapshot": run.path("before.json") }), app(json!({ "Playback": "Toggle" })),
        ], (0..LOSSES).flat_map(|_| [frames(6), json!("device-lost")]).collect(), vec![
            frames(60), json!({ "snapshot": run.path("after.json") }), app(json!({ "Leave": "Close" })), frames(2),
        ]]);
        std::fs::write(&script_path, serde_json::to_vec(&steps).unwrap()).unwrap();
        let elsewhere = run.dir.join("elsewhere");
        let mut command = Command::new(battleplan());
        command.arg("--data").arg(run.data()).arg("--script").arg(&script_path).arg("--size").arg("640x400");
        command.envs(driver.map(|driver| ("WGPU_BACKEND", driver)));
        for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
            command.env(name, &elsewhere);
        }
        let out = command.output().unwrap();
        assert!(out.status.success(), "BattlePlan goes on with a new device and closes normally ({driver:?}): {}", said(&out));
        let losses = ["before.json", "after.json"].map(|name| {
            let seen = run.snapshot(name);
            assert_eq!(seen["app"]["popout"]["state"], "open", "{driver:?}, {name}: {:#}", seen["app"]["popout"]);
            seen["frames"]["deviceLosses"].as_u64().unwrap()
        });
        assert_eq!(losses[1], losses[0] + LOSSES, "{driver:?}: the device really was lost each time while the map was popped out");
    }
}

#[test]
fn a_device_lost_while_hidden_is_noticed_before_the_frame_is_skipped_and_the_window_is_rebuilt() {
    app_shell::install();
    let run = Run::new("lost");
    let recording = run.recording("campaign");
    let steps = script([
        opened(&recording),
        vec![app(json!({ "Go": "Map" })), frames(1), json!("hide"), json!("device-lost"), frames(1), json!({ "snapshot": run.path("lost.json") })],
        vec![json!("unhide"), json!({ "draw": true }), app(json!({ "Go": "Analytics" })), frames(1), json!("settle"), frames(2)],
    ]);
    let end = run.play(steps, &[]);
    let lost = run.snapshot("lost.json");
    assert_eq!(lost["frames"]["deviceLosses"], 1, "the loss is handled while the window is hidden");
    assert!(notices(&lost).iter().any(|text| text.contains("graphics device was lost")));
    assert_ne!(lost["app"]["map"]["state"], "ready", "the map made on the lost device is gone: {:#}", lost["app"]["map"]);
    assert!(end["frames"]["drawn"].as_u64().unwrap() > lost["frames"]["drawn"].as_u64().unwrap(), "frames are drawn again on the new device");
    assert!(!end["dashboard"]["widgets"].as_array().unwrap().is_empty());
}

#[test]
fn a_map_without_a_paradox_user_folder_does_not_ask_for_the_game_folder() {
    app_shell::install();
    let run = Run::new("map-without-user");
    let (recording, game) = (run.recording("campaign"), run.dir.join("game"));
    std::fs::create_dir_all(&game).unwrap();
    std::fs::write(game.join("hoi4.exe"), b"").unwrap();
    let failed = json!({ "until-snapshot": { "at": "/app/map/state", "is": "failed", "seconds": 60.0 } });
    let end = run.play(script([vec![app(json!({ "Load": recording })), json!("settle"), app(json!({ "Go": "Map" })), failed, frames(2)]]), &["--game", game.to_str().unwrap()]);
    assert_eq!(end["app"]["map"]["why"], dashboard_core::config::MISSING_USER, "the map names the folder that is missing: {:#}", end["app"]["map"]);
}

#[test]
fn a_map_refused_for_its_game_folder_is_a_named_failure_that_offers_the_folder_settings_and_the_dashboard_carries_on() {
    app_shell::install();
    let run = Run::new("map");
    let recording = run.recording("campaign");
    let steps = script([vec![app(json!({ "Load": recording })), json!("settle"), app(json!({ "Go": "Map" })), json!({ "until": { "label": app_shell::chrome::SET_UP_MAP, "frames": 6000 } }), json!({ "snapshot": run.path("map.json") }), json!({ "press": app_shell::chrome::SET_UP_MAP }), frames(3), json!({ "snapshot": run.path("pressed.json") })], opened(&recording)]);
    let end = run.play(steps, &["--game", &run.path("no-game"), "--user", &run.path("no-user")]);
    let map = run.snapshot("map.json");
    assert_eq!(map["app"]["map"]["state"], "failed", "{:#}", map["app"]["map"]);
    assert!(!labels(&map).iter().any(|label| label == app_shell::chrome::TRY_AGAIN), "a wrong game folder is not offered Try Again");
    assert_eq!(run.snapshot("pressed.json")["app"]["location"], json!({ "Settings": "Folders" }), "its recovery opens the folder settings");
    assert!(!end["dashboard"]["widgets"].as_array().unwrap().is_empty());
}

#[cfg(windows)]
#[test]
fn in_full_screen_the_map_window_s_frame_holds_only_the_map_while_the_controls_plate_and_a_map_panel_are_shown() {
    app_shell::install();
    let run = Run::new("full-screen-frame");
    let recording = run.recording("campaign");
    let (hidden, shown) = (run.path("hidden.png"), run.path("shown.png"));
    let steps = script([vec![
        app(json!({ "Load": recording })),
        json!("settle"),
        app(json!({ "Go": "Map" })),
        json!({ "until": { "label": app_shell::map::COULD_NOT_OPEN, "frames": 6000 } }),
        json!({ "full-screen": true }),
        frames(3),
        json!("settle"),
        json!({ "shot": hidden }),
        json!({ "move": { "x": 640.0, "y": 1.0 } }),
        frames(10),
        json!("settle"),
        json!({ "snapshot": run.path("shown.json") }),
        json!({ "shot": shown }),
        json!({ "press": app_shell::map_gear::MAP_SETTINGS }),
        frames(3),
        json!({ "press": app_shell::map_gear::ALL_MAP_SETTINGS }),
        frames(3),
        json!({ "snapshot": run.path("settings.json") }),
        json!({ "key": { "name": "Escape" } }),
        frames(3),
        json!({ "snapshot": run.path("settings-closed.json") }),
        json!({ "press": app_shell::map_gear::MAP_SETTINGS }),
        frames(3),
        json!({ "snapshot": run.path("gear.json") }),
        json!({ "key": { "name": "Escape" } }),
        frames(3),
        json!({ "snapshot": run.path("closed.json") }),
        json!({ "key": { "name": "Escape" } }),
        frames(3),
        json!({ "snapshot": run.path("escaped.json") }),
    ]]);
    run.play(steps, &["--game", &run.path("no-game"), "--user", &run.path("no-user")]);
    assert!(labels(&run.snapshot("shown.json")).iter().any(|label| label == app_shell::frame::input::EXIT_FULL_SCREEN), "the plate is shown when the second frame is taken");
    assert_eq!(run.snapshot("shown.json")["map"]["fullScreen"], "Main");
    assert_ne!(run.snapshot("settings.json")["app"]["location"], "Map", "All Map Settings opens Settings over the full-screen map");
    let closed = run.snapshot("settings-closed.json");
    assert_eq!((closed["app"]["location"].as_str(), closed["map"]["fullScreen"].as_str()), (Some("Map"), Some("Main")), "Escape closes Settings and stays in full screen");
    let popover = |name: &str| labels(&run.snapshot(name)).iter().any(|label| label == app_shell::map_gear::ALL_MAP_SETTINGS);
    assert!(popover("gear.json"), "Map Settings opens from the plate");
    let closed = run.snapshot("closed.json");
    assert!(!popover("closed.json") && closed["map"]["fullScreen"] == "Main", "the first Escape closes the plate's popover and stays in full screen");
    let escaped = run.snapshot("escaped.json");
    assert_eq!(escaped["map"]["fullScreen"], serde_json::Value::Null, "the next Escape leaves full screen: Escape went to {} with focus {}", escaped["keysGiven"], escaped["focus"]);
    let read = |path: &str| app_capture::Shot::read_png(std::path::Path::new(path)).expect("the frame reads back");
    let (before, after) = (read(&hidden), read(&shown));
    assert!(before == after, "the controls plate never reaches the map window's frame, so a capture of it is pixel-equal with and without the plate");
    let canvas = &before.rgba[..4];
    assert!(before.rgba.chunks_exact(4).all(|pixel| pixel == canvas), "with no map picture the frame is the canvas alone: the map's failure panel, like the loading state, is drawn in the capture-excluded window");
}

fn a_window(known: &Value) -> Value {
    let campaign = &known["app"]["campaigns"][0];
    app(json!({ "Details": { "Open": {
        "endpoint": app_shell::details::reader::FACTION,
        "subject": "faction#1",
        "title": "Faction",
        "from": "Chrome",
        "source": null,
        "size": [700.0, 160.0],
        "fit": "Centred",
        "shown": { "recording": campaign["recording"], "revision": known["map"]["given"]["revision"], "branch": campaign["branch"] },
        "hour": extent(known).0,
        "stamp": 0,
        "parent": null,
        "pauses": false,
    } } }))
}

pub(crate) fn a_battle(known: &Value) -> Value {
    let mut open = a_window(known);
    let window = &mut open["app"]["Details"]["Open"];
    (window["endpoint"], window["subject"]) = (json!(app_shell::details::battle::LAND), json!("land:1:1@1.1"));
    open
}

fn pixels(run: &Run, name: &str, [x0, y0, x1, y1]: [usize; 4]) -> Vec<[u8; 4]> {
    let shot = app_capture::Shot::read_png(&run.dir.join(format!("{name}.png"))).unwrap();
    let inside = 6;
    (y0 + inside..y1 - inside).flat_map(|y| (x0 + inside..x1 - inside).map(move |x| (y, x))).map(|(y, x)| shot.rgba[(y * shot.width as usize + x) * 4..][..4].try_into().unwrap()).collect()
}

#[test]
fn a_header_menu_lies_over_a_detail_window_and_takes_the_press_and_escape_before_it() {
    use app_shell::map::BRING_BACK;
    use app_shell::map_gear::{ALL_MAP_SETTINGS, MAP_SETTINGS};
    app_shell::install();
    let run = Run::new("menu-over-window");
    let recording = run.recording("campaign");
    let (game, user) = (run.path("no-game"), run.path("no-user"));
    let folders = ["--game", game.as_str(), "--user", user.as_str()];
    let rest = || vec![frames(2), json!("settle"), frames(60)];
    let seen = |name: &str| vec![json!({ "snapshot": run.path(&format!("{name}.json")) }), json!({ "shot": run.path(&format!("{name}.png")) })];
    let menu = || [vec![json!({ "press": MAP_SETTINGS })], rest()].concat();
    let escape = || [vec![json!({ "key": { "name": "Escape" } })], rest()].concat();
    let known = run.play(script([opened(&recording), vec![app(json!({ "Go": "Map" }))], rest(), menu(), seen("plain"), escape(), vec![app(json!({ "PopOut": "Open" }))], rest()]), &folders);
    let place = |snapshot: &Value, label: &str| {
        let lowest = snapshot["accessibility"].as_array().unwrap().iter().filter(|node| node["label"] == label).filter_map(rect).max_by(|a, b| a[1].total_cmp(&b[1]));
        lowest.unwrap_or_else(|| panic!("{label} is on screen"))
    };
    let (row, button) = (place(&run.snapshot("plain.json"), ALL_MAP_SETTINGS), place(&known, BRING_BACK));
    let middle = |[x0, y0, x1, y1]: [f64; 4]| [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
    let over = |window: u64, at: [f64; 4]| [vec![app(json!({ "Details": { "Resize": { "id": window, "rect": { "x": at[0] - 200.0, "y": at[1] - 60.0, "w": 700.0, "h": 160.0 } } } }))], rest()].concat();
    let press = |at: [f64; 4]| [vec![json!({ "click": { "x": middle(at)[0], "y": middle(at)[1] } })], rest()].concat();
    let steps = script([
        [opened(&recording), vec![app(json!({ "Go": "Map" })), a_battle(&known)], rest(), over(1, row), seen("window")].concat(),
        [menu(), seen("menu"), escape(), seen("escaped"), menu(), press(row), seen("pressed"), escape()].concat(),
        [vec![app(json!({ "PopOut": "Open" }))], rest(), over(1, button), menu(), seen("covering"), press(button), seen("beside")].concat(),
    ]);
    run.play(steps, &folders);
    let on = |name: &str, label: &str| find(&run.snapshot(name), label).is_some();
    let window = |name: &str| {
        let snapshot = run.snapshot(name);
        rect(snapshot["accessibility"].as_array().unwrap().iter().find(|node| node["role"] == "Dialog" && node["label"] != MAP_SETTINGS).unwrap_or_else(|| panic!("the detail window is open in {name}"))).unwrap()
    };
    let covers = |outer: [f64; 4], inner: [f64; 4]| outer[0] < inner[0] && outer[1] < inner[1] && outer[2] > inner[2] && outer[3] > inner[3];
    assert!(covers(window("menu.json"), row), "the window lies under the menu's last row: {:?} and {row:?}", window("menu.json"));
    let snapshot = run.snapshot("menu.json");
    let bounds = pixel_bounds(&snapshot, find(&snapshot, ALL_MAP_SETTINGS).unwrap()).map(|side| side.round() as usize);
    assert!(pixels(&run, "menu", bounds) != pixels(&run, "window", bounds), "the menu's row is seen over the window");
    assert!(!on("escaped.json", ALL_MAP_SETTINGS), "Escape closes the menu");
    window("escaped.json");
    assert!(run.snapshot("pressed.json")["app"]["location"]["Settings"]["Map"].is_string(), "a press where the row and the window lie is the row's");
    let button = place(&run.snapshot("covering.json"), BRING_BACK);
    assert!(covers(window("covering.json"), button), "the window covers the button of the empty map's card: {:?} and {button:?}", window("covering.json"));
    assert!(!on("beside.json", ALL_MAP_SETTINGS), "a press on the window beside the menu closes the menu");
    window("beside.json");
    assert!(on("beside.json", BRING_BACK), "and does not reach the button under the window");
}

#[test]
fn a_window_that_is_still_being_read_is_named_takes_no_key_and_is_shown_when_the_read_does_not_answer() {
    use app_shell::details::{battle, game, leaders, projects, reader};
    app_shell::install();
    let run = Run::new("window-waits");
    let recording = run.recording("campaign");
    let folders = ["--game", &run.path("no-game"), "--user", &run.path("no-user")];
    let known = run.play(script([opened(&recording), vec![app(json!({ "Go": "Map" }))], vec![frames(2), json!("settle"), frames(2)]]), &folders);
    let kinds = [battle::LAND, battle::NAVAL, battle::SINKING, leaders::DETAIL, reader::FACTION, projects::PROJECT, game::DESIGNER, game::ORGANISATION, game::EVENT, game::DIVISION];
    let title = |kind: usize| battle::title_for(kinds[kind]).or_else(|| game::title(kinds[kind])).or_else(|| reader::title(kinds[kind])).unwrap_or(leaders::TITLE);
    let seen = |kind: usize, name: &str| json!({ "snapshot": run.path(&format!("{name}-{kind}.json")) });
    let escape = || vec![json!({ "key": { "name": "Escape" } }), frames(2)];
    let late = (app_state::details::PATIENCE * 1000.0) as u64 + 200;
    let each = (0..kinds.len()).flat_map(|kind| {
        let mut open = a_window(&known);
        let window = &mut open["app"]["Details"]["Open"];
        (window["endpoint"], window["subject"], window["title"]) = (json!(kinds[kind]), json!("1"), json!(title(kind)));
        [
            vec![seen(kind, "before"), open.clone(), json!({ "frames": { "count": 1, "dt": 60.0 } }), frames(2), seen(kind, "waiting")],
            escape(),
            vec![seen(kind, "ended"), open.clone(), frames(3), json!({ "click": { "x": 640.0, "y": 60.0 } }), frames(2), seen(kind, "left")],
            vec![open, json!({ "wait": late }), frames(3), seen(kind, "late")],
            escape(),
            vec![seen(kind, "closed")],
        ]
    });
    run.play(script([opened(&recording), vec![app(json!({ "Go": "Map" })), frames(2), json!("settle"), frames(2), json!("hold-pool")]].into_iter().chain(each).chain([vec![json!("release-pool")]])), &folders);
    for kind in 0..kinds.len() {
        let state = |name: &str| {
            let snapshot = run.snapshot(&format!("{name}-{kind}.json"));
            let dialogs = snapshot["accessibility"].as_array().unwrap().iter().filter(|node| node["role"] == "Dialog").count();
            (find(&snapshot, &format!("Opening {}", title(kind))).is_some(), dialogs, snapshot["focus"].as_str().unwrap().starts_with("Detail"))
        };
        let of = title(kind);
        assert_eq!(state("before"), (false, 0, false), "{of}");
        assert_eq!(state("waiting"), (true, 0, false), "{of} is named while nothing is seen of it, and the keyboard stays where it was, however long the app had slept before the press");
        assert_eq!(state("ended"), (false, 0, false), "Escape ends the waiting for {of}");
        assert_eq!(state("left"), (false, 0, false), "and so does a press elsewhere");
        assert_eq!(state("late"), (false, 1, true), "a read that does not answer leaves nobody without {of}, and it has the keyboard");
        assert_eq!(state("closed"), (false, 0, false), "{of} is closed by Escape");
    }
}

#[test]
fn a_press_held_while_a_window_appears_still_does_what_it_says_and_the_window_takes_the_keyboard_after_it() {
    use app_state::layout::{Cell, OptionValue, Share};
    use replay_data::rows::{DivisionTemplateIconRow, DivisionTemplateRow, FactionMemberRow, FactionRow, Recorded, TableId, TableRows, TemplateSettings};
    use replay_frame::frame::TableView;
    app_shell::install();
    let run = Run::unscaled("held-press");
    let recording = run.dir.join("templates.battleplan");
    const NAMES: [&str; 2] = ["Walkers", "Riders"];
    const FACTION: &str = "Zenith Accord";
    dashboard_base::test_fixtures::fixture_loads_with(&recording, dashboard_base::test_fixtures::CAMPAIGN, &[(0..24, 0)], &|_, frame| {
        let templates = || (0u32..).zip(NAMES).map(|(at, name)| (at, u64::from(at) + 7, name));
        let named = templates().map(|(_, template, name)| DivisionTemplateRow { template, owner: 701, name: name.as_bytes().to_vec(), ..Default::default() }).collect();
        let set = templates().map(|(at, template, _)| DivisionTemplateIconRow { template, settings: Recorded::Value(Some(std::sync::Arc::new(TemplateSettings { roster_ordinal: at, ..Default::default() }))), ..Default::default() }).collect();
        let factions = vec![FactionRow { id: 1, name: FACTION.as_bytes().to_vec(), ..Default::default() }];
        let members = vec![FactionMemberRow { country: 701, faction: 1, ordinal: 0 }];
        for (table, rows) in [(TableId::DivisionTemplates, TableRows::DivisionTemplates(named)), (TableId::DivisionTemplateIcons, TableRows::DivisionTemplateIcons(set)), (TableId::Factions, TableRows::Factions(factions)), (TableId::FactionMembers, TableRows::FactionMembers(members))] {
            frame.tables[table.index()] = TableView::Complete(rows).into();
        }
    });
    let recording = recording.to_string_lossy().into_owned();
    let mut table = place_view("division-template", "default", 1, Cell { x: Share::ZERO, y: 0, w: Share::new(2, 3), h: 10 });
    table.options.insert("country".into(), OptionValue::Country(Some("ZZA".into())));
    let timeline = place_view("factions", "default", 2, Cell { x: Share::new(2, 3), y: 0, w: Share::new(1, 3), h: 10 });
    pages_file(&run, &custom_page(vec![table, timeline]));
    let folders = ["--game", &run.path("no-game"), "--user", &run.path("no-user")];
    let rest = || vec![frames(2), json!("settle"), frames(2), json!("settle"), frames(2)];
    let probe = run.play(script([opened(&recording), rest()]), &folders);
    let place = |placement: u64, role: &str, name: &str| -> [f64; 4] {
        let nodes = widget(&probe, placement)["semantics"].clone();
        let node = nodes.as_array().unwrap().iter().find(|node| node["role"] == role && node["name"].as_str().is_some_and(|said| said.contains(name))).unwrap_or_else(|| panic!("{name} is a {role} on the page: {nodes:#}"));
        serde_json::from_value(node["shown"].clone()).unwrap()
    };
    let rows = NAMES.map(|name| place(1, "Row", name));
    let at = |[x0, y0, x1, y1]: [f64; 4]| json!({ "x": f64::midpoint(x0, x1), "y": f64::midpoint(y0, y1) });
    let seen = |name: &str| vec![json!({ "snapshot": run.path(&format!("{name}.json")) }), json!({ "shot": run.path(&format!("{name}.png")) })];
    let title = app_shell::details::game::title(app_shell::details::game::DIVISION).unwrap();
    let steps = script([
        opened(&recording),
        rest(),
        seen("rest"),
        vec![json!("hold-pool"), json!({ "click": at(rows[1]) }), frames(3), json!({ "click": at(place(2, "ListItem", FACTION)) }), frames(3)],
        seen("replaced"),
        vec![json!({ "key": { "name": "Escape" } }), frames(2)],
        seen("given-up"),
        vec![json!({ "click": at(rows[1]) }), json!({ "click": at(rows[1]) }), frames(3)],
        seen("doubled"),
        vec![json!({ "key": { "name": "Escape" } }), frames(2)],
        vec![json!({ "click": at(rows[0]) }), frames(20)],
        seen("waiting"),
        vec![json!({ "down": at(rows[1]) }), frames(2), json!("release-pool"), json!({ "rest-until": { "label": title, "seconds": 60 } }), frames(3)],
        seen("held"),
        vec![json!("hold-pool"), json!({ "up": at(rows[1]) }), frames(3)],
        seen("released"),
        vec![json!({ "key": { "name": "Escape" } }), frames(2)],
        seen("escaped"),
        vec![json!("release-pool")],
    ]);
    run.play(steps, &folders);
    let opening = |name: &str| labels(&run.snapshot(&format!("{name}.json"))).into_iter().find(|label| label.starts_with("Opening "));
    let faction = app_shell::details::reader::title(app_shell::details::reader::FACTION).unwrap();
    assert_eq!(opening("replaced"), Some(format!("Opening {faction}")), "the window asked for last is the one that is on its way");
    assert_eq!(opening("given-up"), None, "and the one asked for before does not wait behind it");
    assert_eq!(opening("doubled"), Some(format!("Opening {title}")), "a double click asks for the same window twice and does not cancel it");
    let looks = |name: &str| rows.map(|row| pixels(&run, name, row.map(|side| side.round() as usize)));
    let (before, waiting) = (looks("rest"), looks("waiting"));
    assert_eq!([waiting[0] != before[0], waiting[1] != before[1]], [true, false], "the row under the pointer stays lit after the click, and only that one");
    let state = |name: &str| {
        let snapshot = run.snapshot(&format!("{name}.json"));
        let dialogs = snapshot["accessibility"].as_array().unwrap().iter().filter(|node| node["role"] == "Dialog").count();
        (find(&snapshot, &format!("Opening {title}")).is_some(), dialogs, snapshot["focus"].as_str().unwrap().starts_with("Detail"))
    };
    assert_eq!(state("waiting"), (true, 0, false));
    assert_eq!(state("held"), (false, 1, false), "the window appears under the held button and leaves the keyboard where it is");
    assert_eq!(state("released"), (true, 1, true), "the press opens the second row's window, and the first one has the keyboard now");
    assert_eq!(state("escaped"), (false, 1, true), "Escape ends the waiting and leaves the first window");
}

#[test]
fn a_detail_window_covers_the_card_that_stands_where_the_map_is_missing() {
    app_shell::install();
    let run = Run::new("card-below-window");
    let recording = run.recording("campaign");
    let (game, user) = (run.path("no-game"), run.path("no-user"));
    let folders = ["--game", game.as_str(), "--user", user.as_str()];
    let rest = || vec![frames(2), json!("settle"), frames(60)];
    let known = run.play(script([opened(&recording), vec![app(json!({ "Go": "Map" }))], rest()]), &folders);
    let open = a_window(&known);
    const ASIDE: f64 = 200.0;
    const DITHER: u8 = 2;
    let seen = |name: &str| vec![json!({ "snapshot": run.path(&format!("{name}.json")) }), json!({ "shot": run.path(&format!("{name}.png")) })];
    let card = |name: &str, window: u64| {
        script([
            rest(),
            seen(name),
            vec![open.clone()],
            rest(),
            seen(&format!("{name}-over")),
            vec![app(json!({ "Details": { "Drag": { "id": window, "dx": 0.0, "dy": ASIDE } } }))],
            rest(),
            seen(&format!("{name}-aside")),
            vec![app(json!({ "Details": "Escape" }))],
        ])
        .as_array()
        .unwrap()
        .clone()
    };
    run.play(script([opened(&recording), vec![app(json!({ "Go": "Map" }))], card("failed", 1), vec![app(json!({ "PopOut": "Open" }))], card("popped", 2)]), &folders);
    let window = |name: &str, down: f64| {
        let snapshot = run.snapshot(&format!("{name}.json"));
        let mut dialog = snapshot["accessibility"].as_array().unwrap().iter().find(|node| node["role"] == "Dialog").unwrap_or_else(|| panic!("a detail window is open in {name}")).clone();
        for side in [1, 3] {
            dialog["bounds"][side] = json!(dialog["bounds"][side].as_f64().unwrap() + down);
        }
        pixel_bounds(&snapshot, &dialog).map(|side| side.round() as usize)
    };
    let picture = |name: &str, bounds| pixels(&run, name, bounds);
    for card in ["failed", "popped"] {
        let name = format!("{card}-over");
        let (over, aside) = (window(&name, 0.0), window(&name, ASIDE));
        let under = picture(card, over);
        assert!(under.iter().any(|pixel| *pixel != under[0]), "a part of the card lies where the window opens");
        let (over, aside) = (picture(&name, over), picture(&format!("{card}-aside"), aside));
        let furthest = over.iter().flatten().zip(aside.iter().flatten()).map(|(over, aside)| over.abs_diff(*aside)).max();
        assert!(over.len() == aside.len() && furthest <= Some(DITHER), "the window looks the same over the {card} map's card and beside it, not {furthest:?} apart");
    }
}

#[test]
fn the_one_map_moves_into_the_pop_out_and_a_map_tile_and_every_other_place_reads_as_a_plate_with_one_control() {
    app_shell::install();
    use app_shell::map::{BRING_BACK, IN_POPOUT, IN_TILE, SHOW_HERE};
    let run = Run::new("popout");
    let recording = run.recording("campaign");
    let tile = || vec![app(json!({ "Pages": "Edit" })), app(json!({ "Pages": "Picker" })), app(json!({ "Pages": { "Add": { "kind": "map", "view": "default" } } })), app(json!({ "Pages": "Back" })), app(json!({ "Pages": "Done" })), app(json!({ "Pages": { "Save": "Update" } })), frames(3)];
    let steps = script([
        opened(&recording),
        vec![app(json!({ "Go": "Map" })), frames(2), json!({ "draw": true }), app(json!({ "PopOut": "Open" })), frames(3), json!({ "snapshot": run.path("popped.json") }), json!({ "draw": false })],
        vec![app(json!({ "Go": "Analytics" })), app(json!({ "Pages": "AddPage" })), frames(1), app(json!({ "Pages": "Back" })), frames(1)],
        tile(),
        vec![json!({ "snapshot": run.path("tile.json") }), json!({ "a11y-click": BRING_BACK }), frames(3), json!({ "snapshot": run.path("back.json") })],
        tile(),
        vec![json!({ "snapshot": run.path("two.json") }), app(json!({ "PopOut": "Open" })), frames(3), json!("popout-lost"), frames(3), json!({ "press": app_shell::chrome::NOTICES }), frames(2), json!({ "snapshot": run.path("lost.json") })],
    ]);
    let end = run.play(steps, &["--game", &run.path("no-game"), "--user", &run.path("no-user")]);
    let popped = run.snapshot("popped.json");
    assert_eq!((popped["app"]["popout"]["state"].as_str(), popped["map"]["place"].as_str()), (Some("open"), Some("PopOut")), "{:#}", popped["app"]["popout"]);
    assert!(popped["map"]["popoutDrawn"].as_u64().unwrap() > 0, "the pop-out window is drawn on the app's one device");
    let page = labels(&popped);
    assert!(page.iter().any(|label| label == IN_POPOUT) && page.iter().any(|label| label == BRING_BACK), "the Map page reads where the map is and offers one control: {page:?}");
    let tiled = run.snapshot("tile.json");
    assert_eq!(tiled["map"]["place"].as_str(), Some("PopOut"), "a tile does not take the map from the pop-out");
    let read = labels(&tiled);
    assert!(read.iter().any(|label| label == IN_POPOUT) && read.iter().any(|label| label == BRING_BACK), "the tile's plate reads where the map is, with its one control: {read:?}");
    let back = run.snapshot("back.json");
    assert_eq!(back["app"]["popout"]["state"].as_str(), Some("closed"), "Bring map back, pressed through the accessibility tree, closes the pop-out");
    assert!(back["map"]["place"].as_str().is_some_and(|place| place.starts_with("Widget")), "{:#}", back["map"]);
    let two = labels(&run.snapshot("two.json"));
    assert!(two.iter().any(|label| label == IN_TILE) && two.iter().any(|label| label == SHOW_HERE), "a second map tile shows the plate, never refused: {two:?}");
    let lost = run.snapshot("lost.json");
    assert_eq!(lost["app"]["popout"]["state"].as_str(), Some("failed"));
    assert!(lost["map"]["place"].as_str().is_some_and(|place| place.starts_with("Widget")), "a lost pop-out gives the map back: {:#}", lost["map"]);
    assert!(labels(&lost).iter().any(|label| label == app_shell::chrome::POPOUT_STOPPED), "the lost window is named with a retry");
    assert_eq!(end["map"]["opened"], popped["map"]["opened"], "no move after the map reached the Map page opened another map: {:#}", end["map"]);
    assert_eq!((end["resources"]["readers"].as_u64(), end["resources"]["readersOpened"].as_u64()), (Some(1), Some(1)), "and the one reader: {:#}", end["resources"]);
}

#[test]
fn the_settings_pages_are_views_of_the_settings_machine_and_a_chosen_folder_is_listed() {
    app_shell::install();
    let run = Run::new("settings");
    let folder = run.dir.join("library");
    std::fs::create_dir_all(&folder).unwrap();
    synthetic(&folder.join("first.battleplan"));
    let typed = folder.to_string_lossy().into_owned();
    let steps = script([
        vec![frames(1), json!({ "press": "Settings" }), frames(2), json!({ "press": app_shell::settings_page::CLOSE_SETTINGS }), frames(2), json!({ "snapshot": run.path("closed.json") })],
        vec![json!({ "press": "Settings" }), frames(2), json!({ "snapshot": run.path("folders.json") })],
        vec![json!({ "key": { "name": "Slash" } }), json!({ "text": "/" }), frames(2), json!({ "snapshot": run.path("slash.json") })],
        type_folder("Recordings Folder", &typed),
        vec![frames(2), json!("settle"), frames(2), json!("settle"), frames(2)],
        vec![json!({ "press": "Appearance" }), frames(2), json!({ "press": LIGHT }), frames(2), json!("settle"), frames(1)],
    ]);
    let end = run.play(steps, &[]);
    assert_eq!(run.snapshot("closed.json")["app"]["location"], "Map", "Close Settings returns to the empty workspace");
    let folders = run.snapshot("folders.json");
    assert_eq!(folders["app"]["location"], json!({ "Settings": "Folders" }), "the sidebar's Settings opens Settings again");
    let slash = run.snapshot("slash.json");
    let focused = slash["accessibility"].as_array().unwrap().iter().find(|n| n["focused"] == true).cloned();
    assert_eq!(focused.as_ref().and_then(|n| n["label"].as_str()), Some(app_shell::settings_page::SEARCH_SETTINGS_LABEL), "/ moves the keyboard to the search of Settings, not the sidebar's under it: {focused:?}");
    assert_eq!(focused.as_ref().and_then(|n| n["value"].as_str()), Some(""), "and the slash is not typed into it");
    assert_eq!(slash["app"]["location"], json!({ "Settings": "Folders" }));
    for field in ["Game Folder", "Paradox User Folder", "Recordings Folder", app_shell::settings_page::CHOOSE] {
        assert!(find(&folders, field).is_some(), "the folders page offers {field}");
    }
    assert_eq!(end["app"]["settings"]["folders"]["recordings"].as_str().map(|p| p.replace('\\', "/")), Some(typed.replace('\\', "/")));
    assert_eq!(shared(&run).recordings, Some(folder), "the chosen folder is written to the shared folders");
    assert_eq!(end["app"]["library"]["state"], "listed", "{:#}", end["app"]["library"]);
    assert_eq!(end["app"]["library"]["entries"][0]["name"], "first");
    assert_eq!(end["app"]["settings"]["appearance"]["scheme"], "Light");
    assert_eq!(end["app"]["writes"]["settings"]["state"], "saved");
    let written: Value = serde_json::from_slice(&std::fs::read(config(&run).join("settings.json")).unwrap()).unwrap();
    assert_eq!(written["document"]["appearance"]["scheme"], "Light", "the change is in the file, written atomically");
    assert!(end["library"]["watching"].as_str().is_some_and(|watched| watched.replace('\\', "/") == typed.replace('\\', "/")), "the chosen folder is watched: {:#}", end["library"]);
}

#[test]
fn a_typed_folder_that_is_not_a_full_path_is_refused_by_the_machine() {
    app_shell::install();
    let run = Run::new("relative");
    let steps = script([past_first_run(), vec![json!({ "press": "Settings" }), frames(2)], type_folder("Recordings Folder", "recordings"), vec![frames(2)]]);
    let end = run.play(steps, &[]);
    let captures = config(&run).join("captures");
    assert_eq!(end["app"]["settings"]["folders"]["recordings"], json!(captures), "nothing was kept, so the default captures folder stands: {:#}", end["app"]["settings"]["folders"]);
    assert!(notices(&end).iter().any(|text| text.contains("recordings")), "the refusal names the path: {:#}", end["app"]["notices"]);
}

#[test]
fn a_failed_settings_write_shows_the_failure_and_its_retry() {
    app_shell::install();
    let run = Run::new("unwritten");
    std::fs::create_dir_all(config(&run).join("settings.json")).unwrap();
    let steps = script([past_first_run(), vec![frames(1), light(), frames(1), json!("settle"), frames(1), json!({ "press": "Settings" }), frames(2)]]);
    let end = play_failing_save(&run, steps, &[]);
    assert_eq!(end["app"]["writes"]["settings"]["state"], "failed", "{:#}", end["app"]["writes"]);
    assert!(find(&end, app_shell::chrome::TRY_AGAIN).is_some(), "the failed write offers its retry");
    assert_eq!(end["app"]["settings"]["appearance"]["scheme"], "Light", "the change still applies for this session");
}

#[test]
fn the_library_opens_by_click_and_by_enter_and_refreshes_when_search_gains_focus() {
    app_shell::install();
    let run = Run::new("library");
    let folder = run.dir.join("library");
    std::fs::create_dir_all(&folder).unwrap();
    synthetic_of(&folder.join("alpha.battleplan"), b"campaign-alpha");
    synthetic_of(&folder.join("bravo.battleplan"), b"campaign-bravo");
    let lib = folder.to_string_lossy().into_owned();
    let steps = script([
        vec![app(json!({ "Go": "Map" })), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("listed.json") })],
        vec![json!({ "press": "alpha" }), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("clicked.json") })],
        vec![json!({ "press": app_shell::chrome::LIBRARY }), frames(2), json!({ "text": "br" }), frames(1), json!("device-lost"), frames(2), json!({ "text": "av" }), frames(1), json!({ "key": { "name": "Enter" } }), frames(1), json!("settle"), frames(2)],
    ]);
    let end = run.play(steps, &["--library", &lib]);
    let listed = run.snapshot("listed.json");
    assert_eq!(listed["app"]["library"]["entries"].as_array().unwrap().len(), 2);
    let clicked = run.snapshot("clicked.json");
    assert!(clicked["app"]["campaigns"][0]["path"].as_str().unwrap().ends_with("alpha.battleplan"), "{:#}", clicked["app"]["campaigns"]);
    assert!(end["library"]["lists"].as_u64().unwrap() > listed["library"]["lists"].as_u64().unwrap(), "the search box gaining focus asks for a fresh listing");
    let paths: Vec<&str> = end["app"]["campaigns"].as_array().unwrap().iter().map(|c| c["path"].as_str().unwrap()).collect();
    assert!(paths.iter().any(|p| p.ends_with("bravo.battleplan")), "Enter opens the only match of the text typed before and after the graphics device was rebuilt: {paths:?}");
    assert_eq!(end["frames"]["deviceLosses"], 1, "the device was lost while the search was being typed");
}

#[test]
fn a_recording_opened_from_outside_the_library_opens_where_it_is_and_is_never_copied_or_written() {
    app_shell::install();
    let run = Run::new("open-in-place");
    let folder = run.dir.join("library");
    std::fs::create_dir_all(&folder).unwrap();
    synthetic_of(&folder.join("alpha.battleplan"), b"campaign-alpha");
    let outside = run.dir.join("elsewhere").join("outside.battleplan");
    synthetic_of(&outside, b"campaign-outside");
    let (bytes, modified) = (std::fs::read(&outside).unwrap(), std::fs::metadata(&outside).unwrap().modified().unwrap());
    let lib = folder.to_string_lossy().into_owned();
    let steps = script([vec![app(json!({ "Go": "Map" })), frames(1), json!("settle"), app(json!({ "Open": outside })), frames(1), json!("settle"), frames(2), json!("settle"), frames(2)]]);
    let end = run.play(steps, &["--library", &lib]);
    assert_eq!(end["app"]["shown"]["path"].as_str().map(Path::new), Some(outside.as_path()), "the recording opens from where it is: {:#}", end["app"]["shown"]);
    assert_eq!((std::fs::read(&outside).unwrap(), std::fs::metadata(&outside).unwrap().modified().unwrap()), (bytes, modified), "and is never written");
    let listed: Vec<String> = std::fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(listed, ["alpha.battleplan"], "nothing is copied into the library");
    let mut folders = vec![run.data()];
    while let Some(at) = folders.pop() {
        for entry in std::fs::read_dir(&at).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                assert!(!replay_files::recording_files::is_recording(&path), "nothing is imported into the data folder: {}", path.display());
            }
        }
    }
}

#[test]
fn start_up_notices_are_drawn_from_their_machine_and_dismissed_through_it() {
    app_shell::install();
    let run = Run::new("notices");
    std::fs::write(config(&run).join("pages.json"), br#"{"version":99,"document":{}}"#).unwrap();
    let steps = script([past_first_run(), vec![frames(2), json!({ "press": app_shell::chrome::NOTICES }), frames(2), json!({ "snapshot": run.path("shown.json") }), json!({ "press": "Dismiss" }), frames(2)]]);
    let end = run.play(steps, &[]);
    let shown = run.snapshot("shown.json");
    let text = notices(&shown).into_iter().find(|text| text.contains("version 99")).expect("the unreadable file is named");
    assert!(find(&shown, app_base::notices::PAGES_NOT_RESTORED).is_some(), "the notice is on screen by what was not restored");
    assert!(!notices(&end).contains(&text), "dismissed through the machine");
    assert_eq!(std::fs::read(config(&run).join("pages.json")).unwrap(), br#"{"version":99,"document":{}}"#, "the unreadable file is kept");
}

#[test]
fn closing_with_unsaved_writes_goes_through_the_leave_prompt() {
    app_shell::install();
    let run = Run::new("leave");
    std::fs::create_dir_all(config(&run).join("settings.json")).unwrap();
    let failing = vec![frames(1), light(), frames(1), json!("settle"), frames(1), app(json!({ "Leave": "Close" })), frames(2)];
    play_failing_save(&run, script([failing.clone(), vec![json!({ "snapshot": run.path("asking.json") })]]), &[]);
    let asking = run.snapshot("asking.json");
    let leaving = &asking["app"]["leaving"];
    assert_eq!(leaving["state"], "asking", "{leaving:#}");
    assert!(find(&asking, leaving["prompt"]["title"].as_str().unwrap()).is_some(), "the machine's prompt is on screen: {leaving:#}");
    let unsaved = app_state::leaving::Unsaved { items: [app_state::leaving::Item::Write { document: "settings", state: app_state::leaving::Pending::Failed }].into() };
    let discard = unsaved.prompt(app_state::leaving::Leave::Close).discard;
    let end = play_failing_save(&run, script([failing, vec![json!({ "press": discard }), frames(2)]]), &[]);
    assert_eq!(end["exit"], true, "discarding closes the app");
}

#[test]
fn a_settled_app_draws_nothing_and_an_event_draws_then_settles_again() {
    app_shell::install();
    let run = Run::new("idle");
    let recording = run.recording("campaign");
    let steps = script([
        vec![app(json!({ "Load": recording })), json!("settle"), frames(1), app(json!({ "Go": "Map" }))],
        vec![json!({ "until": { "label": app_shell::map::COULD_NOT_OPEN, "frames": 6000 } }), frames(120), json!("settle"), json!({ "draw": true }), frames(5), json!({ "snapshot": run.path("settled.json") }), frames(30), json!({ "snapshot": run.path("still.json") })],
        vec![json!({ "click": { "x": 640.0, "y": 2.0 } }), frames(1), json!({ "snapshot": run.path("clicked.json") }), json!({ "draw": false }), frames(120), json!({ "draw": true }), frames(5), json!({ "snapshot": run.path("after.json") }), frames(30), json!({ "snapshot": run.path("again.json") })],
    ]);
    run.play(steps, &[]);
    let drawn = |name: &str| run.snapshot(name)["frames"]["drawn"].as_u64().unwrap();
    let idle = |name: &str| run.snapshot(name)["frames"]["idle"].as_u64().unwrap();
    assert_eq!(drawn("still.json"), drawn("settled.json"), "thirty turns after settling draw nothing");
    assert_eq!(idle("still.json"), idle("settled.json") + 30);
    assert!(drawn("clicked.json") > drawn("still.json"), "an event draws a frame");
    assert_eq!(run.snapshot("again.json")["app"]["location"], "Map", "the click stayed on the Map page");
    assert_eq!(drawn("again.json"), drawn("after.json"), "and the app settles again: {:#}", run.snapshot("again.json")["frames"]);
}

#[test]
fn a_tall_grid_scrolls_and_the_widgets_outside_the_area_are_not_shown() {
    app_shell::install();
    use app_state::layout::Cell;
    let run = Run::unscaled("scroll");
    let recording = run.recording("campaign");
    let mut document = fixture::document();
    document.pages[0].layouts[0].placements = (0..12u16).map(|at| fixture::placement(0, u32::from(at) + 1, Cell { x: app_state::layout::Share::ZERO, y: at * 10, w: app_state::layout::Share::WHOLE, h: 10 })).collect();
    pages_file(&run, &document);
    let probe = opened_dashboard(&run, &recording);
    let r: Vec<f64> = probe["dashboard"]["widgets"][0]["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let header = json!({ "wheel": { "x": (r[0] + r[2]) / 2.0, "y": r[1] + 4.0, "dy": -400.0 } });
    let rail = f64::midpoint(r[2], probe["dashboard"]["area"][2].as_f64().unwrap());
    let grab = json!({ "x": rail, "y": r[1] + 96.0 });
    let drag = json!({ "x": rail, "y": r[1] + 270.0 });
    let steps = script([
        opened(&recording),
        vec![json!("settle"), frames(2), json!({ "snapshot": run.path("top.json") }), header, frames(3), json!({ "snapshot": run.path("wheel.json") })],
        vec![json!({ "down": grab }), frames(1), json!({ "move": drag }), frames(1), json!({ "up": drag }), frames(1)],
    ]);
    let end = run.play(steps, &[]);
    let top = run.snapshot("top.json");
    assert_eq!(top["dashboard"]["widgets"].as_array().unwrap().len(), 12);
    assert!(top["dashboard"]["visible"].as_u64().unwrap() < 12, "only the widgets inside the area are shown: {}", top["dashboard"]["visible"]);
    let y = |snapshot: &Value| snapshot["dashboard"]["widgets"][0]["shown"][1].as_f64().unwrap();
    let wheel = run.snapshot("wheel.json");
    assert!(y(&wheel) < y(&top), "the wheel scrolls the grid up: {} then {}", y(&top), y(&wheel));
    assert!(y(&end) < y(&wheel), "dragging the right gutter scrolls the grid further: {} then {}", y(&wheel), y(&end));
    assert_eq!(end["dashboard"]["generation"], top["dashboard"]["generation"], "scrolling never rebuilds the page");
}

#[test]
fn a_dialog_dims_a_page_under_a_detail_window_once_and_the_wheel_over_the_window_leaves_the_page_alone() {
    app_shell::install();
    use app_state::layout::Cell;
    let run = Run::unscaled("page-under-window");
    let recording = run.recording("campaign");
    let mut document = fixture::document();
    document.pages[0].layouts[0].placements = (0..12u16).map(|at| fixture::placement(0, u32::from(at) + 1, Cell { x: app_state::layout::Share::ZERO, y: at * 10, w: app_state::layout::Share::WHOLE, h: 10 })).collect();
    pages_file(&run, &document);
    let (game, user) = (run.path("no-game"), run.path("no-user"));
    let folders = ["--game", game.as_str(), "--user", user.as_str()];
    let rest = || vec![frames(2), json!("settle"), frames(60)];
    let seen = |name: &str| vec![json!({ "snapshot": run.path(&format!("{name}.json")) }), json!({ "shot": run.path(&format!("{name}.png")) })];
    let large = || vec![json!({ "resize": [1920, 1080] }), frames(1)];
    let known = run.play(script([large(), opened(&recording), rest(), seen("layout"), vec![app(json!({ "Go": "Map" }))], rest()]), &folders);
    let layout = run.snapshot("layout.json");
    let side = |snapshot: &Value, at: usize| snapshot["dashboard"]["widgets"][0]["shown"][at].as_f64().unwrap();
    let (x, y) = (side(&layout, 0) + 40.0, side(&layout, 1) + 60.0);
    let settings = || [vec![json!({ "press": "Settings" })], rest()].concat();
    let escape = || [vec![json!({ "key": { "name": "Escape" } })], rest()].concat();
    let wheel = || [vec![json!({ "wheel": { "x": x + 100.0, "y": y + 20.0, "dy": -400.0 } })], rest()].concat();
    run.play(script([
        [large(), opened(&recording), rest(), seen("page"), vec![a_battle(&known)], rest(), seen("battle"), settings(), vec![app(json!({ "Details": { "Close": 1 } })), frames(1)], seen("fading-dialog"), rest(), seen("dialog"), escape()].concat(),
        [vec![a_window(&known)], rest(), vec![app(json!({ "Details": { "Resize": { "id": 2, "rect": { "x": x, "y": y, "w": 700.0, "h": 160.0 } } } }))], rest(), seen("window"), settings(), seen("window-dialog"), escape()].concat(),
        [vec![json!({ "press": "Go To Date" })], rest(), seen("menu"), wheel(), seen("menu-wheel"), escape()].concat(),
        [vec![json!({ "press": app_shell::arrange::EDIT })], rest(), seen("editing"), wheel(), seen("editing-wheel")].concat(),
    ]), &folders);
    let gutter = |name: &str| -> Vec<u8> {
        let shot = app_capture::Shot::read_png(&run.dir.join(format!("{name}.png"))).unwrap();
        let (left, right) = (side(&layout, 2).ceil() as usize, layout["dashboard"]["area"][2].as_f64().unwrap() as usize);
        (side(&layout, 1).ceil() as usize..shot.height as usize - 1).flat_map(|y| shot.rgba[(y * shot.width as usize + left) * 4..(y * shot.width as usize + right) * 4].to_vec()).collect()
    };
    let furthest = |a: &str, b: &str| gutter(a).iter().zip(gutter(b)).map(|(a, b)| a.abs_diff(b)).max().unwrap();
    let dialogs = |name: &str| run.snapshot(name)["accessibility"].as_array().unwrap().iter().filter(|node| node["role"] == "Dialog").map(|node| (node["label"].clone(), rect(node))).collect::<Vec<_>>();
    let covers = |name: &str| dialogs(name).iter().filter_map(|(_, rect)| *rect).any(|[x0, y0, x1, y1]| (x0..x1).contains(&(x + 100.0)) && (y0..y1).contains(&(y + 20.0)));
    for name in ["window.json", "menu.json", "editing.json"] {
        assert!(covers(name), "the detail window lies where the wheel turns, at {} {}: {name} has {:?}", x + 100.0, y + 20.0, dialogs(name));
    }
    assert_eq!(dialogs("window-dialog.json").len(), dialogs("dialog.json").len() + 1, "{:?}", dialogs("window-dialog.json"));
    const DITHER: u8 = 2;
    assert!(furthest("dialog", "page") > DITHER, "a dialog dims the page's scroll bar");
    assert!(furthest("battle", "page") <= DITHER, "the battle window leaves the scroll bar free: {:?}", dialogs("battle.json"));
    assert_eq!(dialogs("battle.json").len(), 1);
    for name in ["window-dialog", "fading-dialog"] {
        assert!(furthest("dialog", name) <= DITHER, "and as much with a detail window on the page or a battle window fading out: {name} is {} apart", furthest("dialog", name));
    }
    for (before, after) in [("menu.json", "menu-wheel.json"), ("editing.json", "editing-wheel.json")] {
        assert_eq!(side(&run.snapshot(before), 1), side(&run.snapshot(after), 1), "the wheel over a detail window does not scroll the page under it: {after}");
    }
}

#[test]
fn the_widgets_semantics_join_the_chrome_tree_under_their_frames_in_reading_order() {
    app_shell::install();
    let run = Run::new("access");
    let recording = run.recording("campaign");
    fixture::install(&run);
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
    app_shell::install();
    let run = Run::new("lane");
    let to = run.path("theme.json");
    let export = |name: &str| app(json!({ "Files": { "Start": { "ExportTheme": { "theme": named_theme(name), "to": to } } } }));
    let steps = script([vec![frames(1), json!("hold-files"), export("first"), frames(1), app(json!({ "Files": "Cancel" })), frames(1), export("second"), frames(1), json!({ "snapshot": run.path("held.json") }), json!("release-files"), frames(1), json!("settle"), frames(2)]]);
    let end = run.play(steps, &[]);
    let held = run.snapshot("held.json");
    assert_eq!(held["files"]["queued"], 2, "both jobs wait behind the held lane: {:#}", held["files"]);
    assert_eq!(held["files"]["started"], json!([]));
    let started = end["files"]["started"].as_array().unwrap();
    let skipped = end["files"]["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "the cancelled export is never started: {:#}", end["files"]);
    assert_eq!(started.len(), 1, "{:#}", end["files"]);
    let written: Value = serde_json::from_slice(&std::fs::read(&to).unwrap()).unwrap();
    assert_eq!(written["name"], "second", "only the job that was not cancelled wrote its theme");
}

#[test]
fn a_recorded_scrub_position_replays_to_the_same_snapshot() {
    app_shell::install();
    let run = Run::new("replay");
    let recording = run.recording("campaign");
    let (first, _) = extent(&run.play(script([opened(&recording)]), &[]));
    let position = first as f64 + 17.300000000000001_f64 + 1e-6;
    let steps = || script([opened(&recording), vec![app(json!({ "Playback": { "ScrubBegin": position } })), app(json!({ "Playback": { "ScrubMove": position } })), frames(1)]]);
    let first = run.play(steps(), &[]);
    let again = run.play(steps(), &[]);
    assert_eq!(first["app"]["playback"], again["app"]["playback"]);
    assert_eq!(first["app"]["playback"]["position"].as_f64(), Some(position), "the position survives the script exactly");
}

#[test]
fn a_widget_read_live_shows_the_hour_under_the_pointer_in_the_frame_the_pointer_moved() {
    app_shell::install();
    let run = Run::new("same-frame");
    let recording = run.recording("campaign");
    pages_file(&run, &fixture::of(&[("factories", "race")]));
    let steps = script([vec![json!({ "answer-wait": 60_000 })], opened(&recording), vec![json!("settle"), frames(1), json!({ "drag": { "name": "drag", "sweeps": [24], "seconds": 30 } })]]);
    let out = run.attempt(steps, &run.dir.join("end.json"), &[]);
    assert!(out.status.success(), "the headless run failed: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let measured: Value = serde_json::from_str(stdout.lines().rev().find(|line| line.starts_with("{\"")).expect("the drag is measured")).unwrap();
    let drag = &measured["steps"]["drag"];
    assert_eq!(drag["widgetFrames"], 48, "one widget in each of 24 frames, forward and back: {drag:#}");
    for sweep in drag["sweeps"].as_array().unwrap() {
        assert_eq!(sweep["exact"], sweep["widgetFrames"], "every frame shows the hour the pointer moved to in that frame, never the one before: {sweep:#}");
    }
    let end = run.snapshot("end.json");
    assert_eq!(widget(&end, 1)["body"], "picture", "the widget shows a reading, not a refusal: {:#}", widget(&end, 1));
}

#[test]
fn a_resize_places_every_widget_again_and_keeps_its_reading() {
    app_shell::install();
    let run = Run::new("resize");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let steps = script([opened(&recording), vec![frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("before.json") }), json!({ "resize": [1600, 900] }), frames(2), json!("settle"), frames(1)]]);
    let end = run.play(steps, &[]);
    let before = run.snapshot("before.json");
    assert_eq!(end["dashboard"]["generation"], before["dashboard"]["generation"], "a resize keeps the page and every reading");
    assert!(end["dashboard"]["placed"].as_u64().unwrap() > before["dashboard"]["placed"].as_u64().unwrap(), "the widgets were placed again");
    let bodies = |snapshot: &Value| snapshot["dashboard"]["widgets"].as_array().unwrap().iter().map(|w| w["body"].clone()).collect::<Vec<_>>();
    let seen = usize::try_from(before["dashboard"]["visible"].as_u64().unwrap()).unwrap();
    assert_eq!(bodies(&end)[..seen], bodies(&before)[..seen], "every widget seen before the resize keeps its reading");
    assert!(bodies(&end).iter().all(|body| body == "picture" || body == "choose"), "{:?}", bodies(&end));
    let width = |snapshot: &Value| snapshot["dashboard"]["widgets"][0]["rect"][2].as_f64().unwrap() - snapshot["dashboard"]["widgets"][0]["rect"][0].as_f64().unwrap();
    assert!(width(&end) != width(&before), "the widget took its new size");
}

#[test]
fn pointer_and_keys_reach_the_widget_under_them_through_the_page() {
    app_shell::install();
    let run = Run::new("input");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let (_, x, y) = widget_centres(&run, &recording)[0];
    let steps = script([opened(&recording), vec![frames(2), json!("settle"), frames(2), json!({ "click": { "x": x, "y": y } }), frames(1), json!({ "key": { "name": "ArrowDown" } }), frames(1)]]);
    let end = run.play(steps, &[]);
    let hovered = end["hovered"].as_str().unwrap_or("");
    assert!(hovered.starts_with("Widget"), "the pointer is over a widget surface: {hovered}");
    assert!(end["app"]["input"]["focus"].to_string().contains("Widget"), "the press gave the widget the keyboard: {:#}", end["app"]["input"]);
    let said = end["accessibility"].as_array().unwrap().iter().find(|node| node["role"] == "Status").and_then(|node| node["label"].as_str()).unwrap_or_default();
    assert!(!said.is_empty(), "the key on the baked line was announced: {:#}", end["accessibility"]);
}

#[test]
fn a_widget_expanded_by_ctrl_enter_or_a_header_double_click_fills_the_area_alone_and_esc_closes_its_menu_before_restoring() {
    app_shell::install();
    let run = Run::unscaled("expand");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = opened_dashboard(&run, &recording);
    let rect = |snapshot: &Value, placement: u64| -> Vec<f64> { widget(snapshot, placement)["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect() };
    let tile = rect(&probe, 1);
    let title = widget(&probe, 1)["title"].as_str().unwrap().to_owned();
    let header = json!({ "click": { "x": tile[0] + 44.0, "y": tile[1] + 14.0 } });
    let ctrl_enter = json!({ "key": { "name": "Enter", "ctrl": true } });
    let escape = json!({ "key": { "name": "Escape" } });
    let export = app(json!({ "ExportOf": { "Widget": [fixture::PAGE, 1] } }));
    let steps = script([
        opened(&recording),
        vec![frames(2), json!("settle"), frames(2), header.clone(), frames(1), export.clone(), frames(3), json!({ "snapshot": run.path("tile-export.json") }), app(json!({ "Export": "Dismiss" })), frames(2)],
        vec![frames(30), header.clone(), frames(1), ctrl_enter.clone(), frames(30), json!("settle"), frames(2), json!({ "snapshot": run.path("expanded.json") })],
        vec![export, frames(3), json!({ "snapshot": run.path("expanded-export.json") }), app(json!({ "Export": "Dismiss" })), frames(2)],
        vec![json!({ "press": format!("Configure {title}") }), frames(10), json!({ "snapshot": run.path("menu.json") }), escape.clone(), frames(10), json!({ "snapshot": run.path("menu-closed.json") })],
        vec![escape, frames(30), json!("settle"), frames(2), json!({ "snapshot": run.path("restored.json") })],
        vec![header.clone(), header.clone(), frames(30), json!("settle"), frames(2), json!({ "snapshot": run.path("double.json") })],
        vec![ctrl_enter.clone(), frames(30), json!("settle"), frames(2), json!({ "snapshot": run.path("toggled.json") })],
        vec![header.clone(), frames(1), ctrl_enter.clone(), frames(5), app(json!({ "Pages": "Edit" })), frames(30), json!("settle"), frames(2), ctrl_enter, header.clone(), header, frames(30)],
    ]);
    let end = run.play(steps, &[]);
    let expanded = run.snapshot("expanded.json");
    let area: Vec<f64> = expanded["dashboard"]["area"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let gap = tile[0] - area[0];
    assert!(gap > 0.0 && (tile[1] - area[1]).abs() < 0.5, "the first tile starts at the top of the grid with space beside it: {tile:?} in {area:?}");
    assert_eq!(expanded["app"]["page"]["expanded"], 1, "Ctrl+Enter on the focused widget expands it");
    assert_eq!(rect(&expanded, 1), vec![area[0] + gap, area[1], area[2] - gap, area[3]], "the expanded widget fills the grid between its two side gutters");
    let others: Vec<&Value> = expanded["dashboard"]["widgets"].as_array().unwrap().iter().filter(|w| w["placement"] != 1).collect();
    assert!(!others.is_empty() && others.iter().all(|w| w["excluded"] == true && w["hidden"] == true), "no other widget is laid out or drawn, and the expanded widget lends no other view a pane: {others:?}");
    assert!(expanded["focus"].as_str().unwrap().contains("Widget(PlacementId(1))"), "the keys go to the expanded widget: {}", expanded["focus"]);
    let named = |snapshot: &Value, prefix: &str| labels(snapshot).into_iter().filter(|label| label.starts_with(prefix)).collect::<Vec<_>>();
    assert_eq!(named(&expanded, "Configure "), [format!("Configure {title}")], "only the expanded widget's controls are in the accessibility tree");
    assert_eq!((named(&expanded, "Restore "), named(&expanded, "Expand ")), (vec![format!("Restore {title}")], Vec::new()), "and its button offers Restore");
    let viewport = |name: &str| run.snapshot(name)["app"]["export"]["viewport"].as_array().map(|size| size.iter().map(|v| v.as_f64().unwrap()).collect::<Vec<_>>());
    assert_eq!(viewport("tile-export.json"), Some(vec![tile[2] - tile[0], tile[3] - tile[1]]), "a restored widget's Match The View is its tile");
    let full = rect(&expanded, 1);
    assert_eq!(viewport("expanded-export.json"), Some(vec![full[2] - full[0], full[3] - full[1]]), "an expanded widget's Match The View is the area it fills");
    let menu = run.snapshot("menu.json");
    assert_eq!((menu["popover"].as_u64(), menu["app"]["page"]["expanded"].as_u64()), (Some(1), Some(1)), "the gear opens over the expanded widget");
    let closed = run.snapshot("menu-closed.json");
    assert_eq!((closed["popover"].as_u64(), closed["app"]["page"]["expanded"].as_u64()), (None, Some(1)), "Esc closes the open menu first and the widget stays expanded");
    let restored = run.snapshot("restored.json");
    assert_eq!(restored["app"]["page"]["expanded"], Value::Null, "the next Esc restores it");
    assert_eq!(rect(&restored, 1), tile, "back on its own tile");
    assert!(restored["dashboard"]["widgets"].as_array().unwrap().iter().all(|w| w["excluded"] == false), "and every widget is laid out again");
    assert_eq!(named(&restored, "Expand ").len(), restored["dashboard"]["widgets"].as_array().unwrap().iter().filter(|w| w["hidden"] == false).count(), "every widget shown offers Expand");
    assert_eq!(run.snapshot("double.json")["app"]["page"]["expanded"], 1, "a double-click on the header expands it");
    assert_eq!(run.snapshot("toggled.json")["app"]["page"]["expanded"], Value::Null, "Ctrl+Enter restores it");
    assert_eq!((end["app"]["page"]["expanded"].clone(), end["app"]["page"]["state"].as_str()), (Value::Null, Some("editing")), "Edit restores first, and in edit mode neither Ctrl+Enter nor a double-click expands");
    assert!(named(&end, "Expand ").is_empty(), "edit mode lays no Expand button");
}

fn pages_file(run: &Run, document: &app_state::layout::PagesDocument) {
    std::fs::write(config(run).join("pages.json"), serde_json::to_vec(&app_state::document::Stored(document.clone())).unwrap()).unwrap();
}

fn written_pages(run: &Run) -> Value {
    serde_json::from_slice::<Value>(&std::fs::read(config(run).join("pages.json")).unwrap()).unwrap()["document"].clone()
}

fn widget(snapshot: &Value, placement: u64) -> &Value {
    snapshot["dashboard"]["widgets"].as_array().unwrap().iter().find(|w| w["placement"] == placement).unwrap_or_else(|| panic!("placement {placement} is drawn: {:#}", snapshot["dashboard"]["widgets"]))
}

fn cell_of(cell: &Value) -> app_state::layout::Cell {
    serde_json::from_value(cell.clone()).unwrap_or_else(|why| panic!("{cell} is a cell: {why}"))
}

fn entry(snapshot: &Value, placement: u64) -> Value {
    snapshot["app"]["page"]["widgets"].as_array().unwrap().iter().find(|w| w["placement"] == placement).cloned().unwrap_or(Value::Null)
}

mod fixture {
    use app_state::layout::{Catalogue, Cell, PageId, PagesDocument, Placement, PlacementId, ViewEntry, ViewRef};

    pub const PAGE: &str = "fixture";
    pub const LABEL: &str = "Fixture";
    pub const VIEWS: [(&str, &str, &str); 8] = [
        ("army-size", "lines", "Army"),
        ("army-size", "mix", "Army"),
        ("army-size", "race", "Army"),
        ("army-size", "table", "Army"),
        ("factories", "country", "Economy"),
        ("factories", "lines", "Economy"),
        ("factories", "mix", "Economy"),
        ("factories", "race", "Economy"),
    ];
    const ACROSS: u16 = 3;
    const WIDE: u32 = 4;
    const TALL: u16 = 8;

    pub fn view(at: usize) -> ViewRef {
        ViewRef { kind: VIEWS[at].0.to_owned(), view: VIEWS[at].1.to_owned() }
    }

    pub fn entry(catalogue: &Catalogue, at: usize) -> &ViewEntry {
        let (kind, view, group) = VIEWS[at];
        let entry = catalogue.view(&self::view(at)).unwrap_or_else(|| panic!("the fixture's view {kind}/{view} is in the catalogue"));
        assert_eq!(entry.category, group, "the fixture's view {kind}/{view} is in the group {group}");
        entry
    }

    pub fn placement(at: usize, id: u32, cell: Cell) -> Placement {
        let catalogue = app_shell::catalogue::build();
        catalogue.placement(&entry(&catalogue, at).view, PlacementId(id), Some(cell)).unwrap()
    }

    pub fn cell(at: usize) -> Cell {
        let at = u16::try_from(at).unwrap();
        Cell { x: app_state::layout::Share::new(u32::from(at % ACROSS) * WIDE, 12), y: at / ACROSS * TALL, w: app_state::layout::Share::new(WIDE, 12), h: TALL }
    }

    fn page(placements: impl Iterator<Item = Placement>) -> PagesDocument {
        let mut document = Catalogue::default().document();
        let page = &mut document.pages[0];
        page.id = PageId(PAGE.to_owned());
        page.label = Some(LABEL.to_owned());
        page.layouts[0].placements = placements.collect();
        document.shown = page.id.clone();
        document
    }

    pub fn document() -> PagesDocument {
        page((0..VIEWS.len()).map(|at| placement(at, u32::try_from(at).unwrap() + 1, cell(at))))
    }

    pub fn every_view() -> Catalogue {
        let mut catalogue = app_shell::catalogue::build();
        let mut pages = std::mem::take(&mut catalogue.pages);
        pages.retain(|page| catalogue.views.iter().any(|entry| entry.category == page.label));
        for page in &mut pages {
            let entries = catalogue.views.iter().filter(|entry| !entry.map && entry.category == page.label);
            page.placements = entries.enumerate().map(|(at, entry)| {
                let cell = Cell { h: entry.size.h, ..cell(at) };
                catalogue.placement(&entry.view, PlacementId(at as u32 + 1), Some(cell)).unwrap()
            }).collect();
        }
        catalogue.pages = pages;
        catalogue
    }

    pub fn stacked() -> PagesDocument {
        page((0..VIEWS.len()).map(|at| {
            let row = u16::try_from(at).unwrap();
            placement(at, u32::from(row) + 1, Cell { x: app_state::layout::Share::ZERO, y: row * TALL, w: app_state::layout::Share::new(u32::from(ACROSS) * WIDE, 12), h: TALL })
        }))
    }

    pub fn install(run: &super::Run) {
        super::pages_file(run, &document());
    }

    pub fn of(views: &[(&str, &str)]) -> PagesDocument {
        let catalogue = app_shell::catalogue::build();
        page(views.iter().zip(0u16..).map(|(&(kind, view), at)| {
            let entry = catalogue.view(&ViewRef { kind: kind.to_owned(), view: view.to_owned() }).unwrap_or_else(|| panic!("{kind}/{view} is in the catalogue"));
            catalogue.placement(&entry.view, PlacementId(u32::from(at) + 1), Some(cell(usize::from(at)))).unwrap()
        }))
    }
}

#[test]
fn a_failed_layouts_write_shows_the_failure_and_its_retry() {
    app_shell::install();
    let run = Run::new("layouts-unwritten");
    std::fs::create_dir_all(config(&run).join("pages.json")).unwrap();
    let steps = script([past_first_run(), vec![
        frames(1),
        app(json!({ "Pages": "AddPage" })),
        frames(1),
        app(json!({ "Pages": "Back" })),
        frames(1),
        json!("settle"),
        frames(2),
        json!({ "press": app_shell::chrome::NOTICES }),
        frames(2),
        json!({ "snapshot": run.path("failed.json") }),
        json!({ "press": app_shell::chrome::TRY_AGAIN }),
        frames(1),
        json!("settle"),
        frames(2),
    ]]);
    let end = play_failing_save(&run, steps, &[]);
    let failed = run.snapshot("failed.json");
    assert_eq!(failed["app"]["writes"]["layouts"]["state"], "failed", "{:#}", failed["app"]["writes"]);
    assert!(find(&failed, app_shell::chrome::PAGES_NOT_SAVED).is_some(), "the failure is drawn by what wasn't saved");
    let why = failed["app"]["writes"]["layouts"]["why"].as_str().unwrap();
    assert!(labels(&failed).iter().all(|label| !label.contains(why)), "and its cause stays behind Details");
    let started = |snapshot: &Value| snapshot["files"]["started"].as_array().unwrap().len();
    assert!(started(&end) > started(&failed), "Try again writes the document again: {:#}", end["files"]);
    assert_eq!(end["app"]["writes"]["layouts"]["state"], "failed", "the folder is still in the way, and it says so");
}

#[test]
fn a_page_switch_arranges_by_placement_and_a_shared_source_keeps_its_readings() {
    app_shell::install();
    use app_state::layout::{Cell, PageId};
    let run = Run::new("switch");
    let recording = run.recording("campaign");
    let mut document = fixture::document();
    let first = document.pages[0].clone();
    let mut second = first.clone();
    second.id = PageId("second".into());
    second.label = Some("Second".into());
    let shared = first.layouts[0].placements[0].clone();
    let other = fixture::placement(fixture::VIEWS.len() - 1, 90, Cell { x: app_state::layout::Share::new(1, 2), y: 0, w: app_state::layout::Share::new(1, 2), h: 10 });
    let reused = first.layouts[0].placements[1].clone();
    let renamed = fixture::placement(fixture::VIEWS.len() - 2, reused.id.0, Cell { x: app_state::layout::Share::ZERO, y: 10, w: app_state::layout::Share::new(1, 2), h: 10 });
    assert_ne!(renamed.view, reused.view, "the second page gives one of the first page's ids to another view");
    second.layouts[0].placements = vec![shared.clone(), other, renamed];
    document.pages = vec![first, second];
    pages_file(&run, &document);
    let mut moving = app_state::settings::Settings::default();
    moving.appearance.motion = app_state::settings::Motion::Full;
    std::fs::write(config(&run).join("settings.json"), serde_json::to_vec(&app_state::document::Stored(moving)).unwrap()).unwrap();
    let steps = script([opened(&recording), vec![frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("before.json") }), app(json!({ "Pages": { "Show": "second" } })), frames(2), json!({ "snapshot": run.path("turning.json") }), json!("settle"), frames(12)]]);
    let end = run.play(steps, &[]);
    let before = run.snapshot("before.json");
    assert_eq!(end["app"]["page"]["id"], "second");
    let first_only = before["dashboard"]["widgets"].as_array().unwrap().len() - 1;
    assert_eq!(run.snapshot("turning.json")["dashboard"]["turning"], json!([first_only, 2]), "the first page's own widgets fade out while the second's fade in, an id reused for another view among them; the shared one stays");
    assert_eq!(end["dashboard"]["turning"], json!([0, 0]), "and the cross-fade ends with the old widgets gone");
    assert_eq!(end["dashboard"]["generation"], before["dashboard"]["generation"], "a page switch keeps the page: it is arranged, never built anew");
    assert!(end["dashboard"]["arranged"].as_u64().unwrap() > before["dashboard"]["arranged"].as_u64().unwrap());
    let id = u64::from(shared.id.0);
    assert_eq!(widget(&end, id)["source"], widget(&before, id)["source"], "the shared widget keeps its source");
    assert_eq!(widget(&end, id)["body"], widget(&before, id)["body"], "and its reading");
    assert_eq!(widget(&end, id)["requests"], widget(&before, id)["requests"], "nothing was asked again for the shared source");
    assert!(widget(&end, 90)["body"].is_string());
}

#[test]
fn a_recording_without_the_game_s_speed_levels_marks_the_map_s_speed_steps_with_an_amber_dot() {
    app_shell::install();
    let run = Run::new("no-levels");
    let recording = run.recording("campaign");
    let steps = script([
        opened(&recording),
        vec![frames(3), json!({ "snapshot": run.path("page.json") }), json!({ "shot": run.path("page.png") })],
        vec![app(json!({ "Go": "Map" })), frames(3), json!("settle"), frames(3), json!({ "snapshot": run.path("map.json") }), json!({ "shot": run.path("map.png") })],
    ]);
    run.play(steps, &[]);
    let dot = |surface: &str| {
        let snapshot = run.snapshot(&format!("{surface}.json"));
        let speed = find(&snapshot, "Speed").unwrap_or_else(|| panic!("the speed steps are named on the {surface}"));
        let [_, y0, x1, _] = pixel_bounds(&snapshot, speed);
        let shot = app_capture::Shot::read_png(&run.dir.join(format!("{surface}.png"))).unwrap();
        let at = ((y0 + 3.0) as u32 * shot.width + (x1 - 3.0) as u32) as usize * 4;
        let [r, g, b] = [0, 1, 2].map(|k| i32::from(shot.rgba[at + k]));
        (speed["value"].as_str().unwrap().to_owned(), r > g && g > b && r - b > 80)
    };
    assert_eq!(dot("map"), ("Map Speed 3, 1 week/s".to_owned(), true), "the map plays its level 3 at the page level 3 rate and its steps carry the amber dot at their top right");
    assert_eq!(dot("page"), ("Page Speed 1, 1 day/s".to_owned(), false), "the pages have their own levels, so no dot there");
}

#[test]
fn a_widget_outside_the_area_is_hidden_and_makes_no_request_and_no_patch() {
    app_shell::install();
    let run = Run::unscaled("offscreen");
    let recording = run.recording("campaign");
    let grid_top = opened_dashboard(&run, &recording)["dashboard"]["widgets"][0]["shown"][1].as_f64().unwrap();
    pages_file(&run, &fixture::stacked());
    let header = json!({ "wheel": { "x": 700.0, "y": grid_top + 4.0, "dy": -100000.0 } });
    let steps = script([opened(&recording), vec![frames(3), json!("settle"), frames(3), json!({ "snapshot": run.path("top.json") }), header, frames(3), json!("settle"), frames(3), app(json!({ "Playback": "Toggle" })), frames(30)]]);
    let end = run.play(steps, &[]);
    let top = run.snapshot("top.json");
    let widgets = top["dashboard"]["widgets"].as_array().unwrap();
    let shown: Vec<&Value> = widgets.iter().filter(|w| w["hidden"] == false).map(|w| &w["source"]).collect();
    let alone: Vec<&Value> = widgets.iter().filter(|w| w["hidden"] == true && !shown.contains(&&w["source"])).collect();
    assert!(!alone.is_empty(), "some widget below the fold reads a source no shown widget reads: {widgets:#?}");
    for widget in &alone {
        assert_eq!(widget["requests"], 0, "a hidden widget makes no request: {widget:#}");
        assert_eq!(widget["patches"], 0, "a hidden widget makes no patch: {widget:#}");
    }
    let last = alone.last().unwrap()["placement"].as_u64().unwrap();
    let revealed = widget(&end, last);
    assert_eq!(revealed["hidden"], false, "scrolled into the area, it is shown, and stays shown while playing: {revealed:#}");
    assert!(revealed["requests"].as_u64().unwrap() > 0 || revealed["patches"].as_u64().unwrap() > 0, "and asks and draws: {revealed:#}");
}

#[test]
fn hovering_a_widget_draws_its_tooltip_from_the_data() {
    app_shell::install();
    let run = Run::unscaled("tooltip");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording), vec![frames(3), json!("settle"), frames(3)]]), &[]);
    let mut points = Vec::new();
    for widget in probe["dashboard"]["widgets"].as_array().unwrap() {
        let rect: Vec<f64> = widget["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        points.push(((rect[0] + rect[2]) / 2.0, rect[1] + (rect[3] - rect[1]) * 0.3));
    }
    let mut moves = vec![opened(&recording), vec![frames(3), json!("settle"), frames(3)]];
    for (at, (x, y)) in points.iter().enumerate() {
        moves.push(vec![json!({ "wheel": { "x": x, "y": y, "dy": 0.0 } }), frames(2), json!({ "snapshot": run.path(&format!("point{at}.json")) })]);
    }
    run.play(script(moves), &[]);
    let found = (0..points.len()).map(|at| run.snapshot(&format!("point{at}.json"))).find_map(|end| end["tooltips"].as_array().unwrap().first().cloned().map(|tip| (end.clone(), tip)));
    let (end, tip) = found.expect("pointing into a widget with rows shows a tooltip");
    let title = tip["title"].as_str().unwrap();
    assert!(find(&end, title).is_some(), "the chrome draws the tooltip's title: {title}");
    assert!(!tip["rows"].as_array().unwrap().is_empty(), "with its rows: {tip:#}");
}

#[test]
fn clicking_a_compact_legend_hides_and_restores_the_selected_line_or_bar_segment() {
    use app_state::layout::{Cell, OptionValue, Share};

    app_shell::install();
    let run = Run::unscaled("legend-toggle");
    let recording = run.dir.join("score.battleplan");
    common::rich::recording(&recording, b"legend-toggle");
    let recording = recording.to_str().unwrap();
    let shares = |id, cell, position: &str| {
        let mut chart = place_view("factories", "sources", id, cell);
        chart.options.insert("showAs".into(), OptionValue::Choice("share".into()));
        chart.options.insert("legend".into(), OptionValue::Choice(position.into()));
        chart
    };
    let side = shares(4, Cell { h: 22, w: Share::new(2, 3), ..fixture::cell(3) }, "side");
    pages_file(&run, &custom_page(vec![
        place_view("game-score", "lines", 1, fixture::cell(0)),
        place_view("factories", "country", 2, fixture::cell(1)),
        shares(3, Cell { h: 22, ..fixture::cell(2) }, "bottom"),
        side,
    ]));

    fn nodes(snapshot: &Value, placement: u64) -> &[Value] {
        widget(snapshot, placement)["semantics"].as_array().unwrap()
    }

    fn series(snapshot: &Value) -> Vec<&str> {
        nodes(snapshot, 1).iter().filter(|node| node["role"] == "Series").map(|node| node["name"].as_str().unwrap()).collect()
    }

    fn legends(snapshot: &Value, placement: u64) -> Vec<&Value> {
        nodes(snapshot, placement).iter().filter(|node| node["role"] == "Button" && matches!(node["value"].as_str(), Some("Shown" | "Hidden"))).collect()
    }

    fn click(entry: &Value) -> Vec<Value> {
        let [left, top, right, _]: [f64; 4] = serde_json::from_value(entry["shown"].clone()).unwrap();
        vec![json!({ "click": { "x": left.midpoint(right), "y": top + 1.0 } }), json!("settle"), frames(5)]
    }

    let hover = |entry: &Value, file: &str| {
        let [left, top, right, bottom]: [f64; 4] = serde_json::from_value(entry["shown"].clone()).unwrap();
        vec![json!({ "move": { "x": left.midpoint(right), "y": top.midpoint(bottom) } }), frames(8), json!({ "snapshot": run.path(file) })]
    };
    let start = || [opened(recording), vec![json!({ "resize": [1280, 1200] }), frames(3), json!("settle"), frames(3)]];
    let probe = run.play(script(start()), &[]);
    assert_eq!(series(&probe), ["Zedland", "Bexmark"]);
    let entries = legends(&probe, 1);
    let parts = legends(&probe, 2);
    assert_eq!(parts.len(), 2);
    assert_eq!(entries.len(), 2);
    let bounds = |node: &Value| serde_json::from_value::<[f64; 4]>(node["shown"].clone()).unwrap();
    for id in [1, 2] {
        let [_, top, _, bottom] = serde_json::from_value::<[f64; 4]>(widget(&probe, id)["rect"].clone()).unwrap();
        assert!(legends(&probe, id).iter().all(|key| bounds(key)[3] < top.midpoint(bottom)), "top legend on widget {id}");
    }
    for id in [3, 4] {
        let plots: Vec<_> = nodes(&probe, id).iter().filter(|node| node["role"] == "Chart").map(bounds).collect();
        assert_eq!(plots.len(), 2, "shares and counts on widget {id}");
        assert_eq!([plots[0][0], plots[0][2]], [plots[1][0], plots[1][2]], "the two time axes align");
        let keys = legends(&probe, id);
        assert!(!keys.is_empty());
        for key in keys {
            let [left, top, _, _] = bounds(key);
            if id == 3 {
                assert!(top >= plots[1][3], "the shared key sits below both plots");
            } else {
                assert!(left >= plots[0][2], "the shared key sits beside both plots");
            }
        }
    }
    let steps = script(start().into_iter().chain([
        hover(entries[0], "flag-hover.json"),
        hover(parts[0], "label-hover.json"),
        click(entries[0]),
        click(parts[0]),
        vec![json!({ "snapshot": run.path("hidden.json") })],
        click(entries[1]),
        vec![json!({ "snapshot": run.path("all-hidden.json") })],
        click(entries[1]),
        click(entries[0]),
        click(parts[0]),
    ]));
    let restored = run.play(steps, &[]);
    let flag = run.snapshot("flag-hover.json");
    assert_eq!(flag["tooltips"][0]["title"], "Zedland");
    assert_eq!(flag["tooltips"][0]["rows"], json!([]), "only the country name is missing from the flag and value");
    let label = run.snapshot("label-hover.json");
    assert_eq!(label["tooltips"], json!([]), "a visible legend needs no tooltip");
    assert!(!label["accessibility"].as_array().unwrap().iter().any(|node| node["value"].as_str().is_some_and(|text| text.contains("Hide Series"))));
    let hidden = run.snapshot("hidden.json");
    let all_hidden = run.snapshot("all-hidden.json");
    assert_eq!(series(&hidden), ["Bexmark"]);
    assert!(series(&all_hidden).is_empty());
    assert_eq!(legends(&hidden, 2)[0]["value"], "Hidden");
    assert_eq!(legends(&hidden, 2)[1]["value"], "Shown");
    assert_eq!(legends(&all_hidden, 1).len(), entries.len());
    for (entry, original) in legends(&all_hidden, 1).iter().zip(entries) {
        assert_eq!(entry["value"], "Hidden");
        assert_eq!(entry["name"], original["name"]);
        assert_eq!(entry["shown"], original["shown"]);
    }
    assert_eq!(series(&restored), series(&probe));
    assert_eq!(legends(&restored, 1), legends(&probe, 1));
    assert_eq!(legends(&restored, 2), parts);
}

#[test]
fn a_line_charts_hover_keeps_one_row_order_wherever_the_pointer_is() {
    use replay_data::rows::{CountryFactoriesRow, TableId, TableRows};
    use replay_frame::frame::TableView;
    app_shell::install();
    let run = Run::unscaled("tooltip-order");
    let recording = run.dir.join("crossing.battleplan");
    let factories = |count: i32| i64::from(count.max(1)) * 100_000;
    dashboard_base::test_fixtures::fixture_loads_with(&recording, dashboard_base::test_fixtures::CAMPAIGN, &[(0..40, 0)], &|hour, frame| {
        let rows = vec![
            CountryFactoriesRow { country: 701, civilian_total_raw: factories(30 - hour), ..Default::default() },
            CountryFactoriesRow { country: 801, civilian_total_raw: factories(10 + hour), ..Default::default() },
        ];
        frame.tables[TableId::CountryFactories.index()] = TableView::Complete(TableRows::CountryFactories(rows)).into();
    });
    let recording = recording.to_string_lossy().into_owned();
    pages_file(&run, &fixture::of(&[("factories", "lines")]));
    let probe = run.play(script([opened(&recording), vec![frames(3), json!("settle"), frames(3)]]), &[]);
    let rect: Vec<f64> = widget(&probe, 1)["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let y = rect[1] + (rect[3] - rect[1]) * 0.6;
    let shares = [0.12, 0.3, 0.55];
    let mut moves = vec![opened(&recording), vec![frames(3), json!("settle"), frames(3)]];
    for (at, share) in shares.into_iter().enumerate() {
        let x = rect[0] + (rect[2] - rect[0]) * share;
        moves.push(vec![json!({ "move": { "x": x, "y": y } }), frames(3), json!("settle"), json!({ "snapshot": run.path(&format!("at{at}.json")) })]);
    }
    run.play(script(moves), &[]);
    let rows = |at: usize| -> Vec<(String, u64)> {
        let end = run.snapshot(&format!("at{at}.json"));
        let tip = end["tooltips"].as_array().unwrap().first().cloned().unwrap_or_else(|| panic!("hovering the chart at point {at} shows a tooltip"));
        let figure = |value: &str| value.chars().filter(char::is_ascii_digit).collect::<String>().parse::<u64>().unwrap_or(0);
        tip["rows"].as_array().unwrap().iter().filter_map(|row| Some((row["label"].as_str()?.to_owned(), figure(row["value"].as_str()?)))).collect()
    };
    let (early, late) = (rows(0), rows(shares.len() - 1));
    assert_eq!(early.len(), 2, "the tooltip lists both countries: {early:?}");
    assert!((early[0].1 > early[1].1) != (late[0].1 > late[1].1), "the fixture's lines cross between the first and last point: {early:?} then {late:?}");
    let order = |rows: &[(String, u64)]| rows.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
    for at in 1..shares.len() {
        assert_eq!(order(&rows(at)), order(&early), "moving along the chart keeps the rows in one order, whatever the values under the pointer");
    }
}

#[test]
fn transparency_off_draws_every_glass_surface_solid_and_on_draws_it_frosted() {
    app_shell::install();
    use app_state::settings::{Settings, Transparency};
    let run = Run::new("transparency");
    let recording = run.recording("campaign");
    let drawn = |transparency: Transparency| {
        let mut settings = Settings::default();
        settings.appearance.transparency = transparency;
        std::fs::write(config(&run).join("settings.json"), serde_json::to_vec(&app_state::document::Stored(settings)).unwrap()).unwrap();
        let end = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2)]]), &[]);
        end["appearanceInUse"]["glassDrawn"].as_bool().expect("the snapshot says whether glass is drawn")
    };
    assert!(drawn(Transparency::On), "Transparency On draws the frosted glass");
    assert!(!drawn(Transparency::Off), "Transparency Off draws every glass surface solid");
}

#[test]
fn hovering_directly_on_a_cut_line_brings_that_country_into_the_card_in_its_place() {
    use replay_data::rows::{CountryFactoriesRow, TableId, TableRows};
    use replay_frame::frame::TableView;
    app_shell::install();
    let run = Run::unscaled("tooltip-on-line");
    let recording = run.dir.join("many.battleplan");
    const TAGS: [&str; 15] = ["TAA", "TAB", "TAC", "TAD", "TAE", "TAF", "TAG", "TAH", "TAI", "TAJ", "TAK", "TAL", "TAM", "TAN", "TAO"];
    let ids: Vec<u32> = (0..15).map(|at| 900 + at).collect();
    let countries: Vec<dashboard_base::test_fixtures::NamedCountry> = ids.iter().zip(TAGS).enumerate().map(|(at, (&id, tag))| dashboard_base::test_fixtures::NamedCountry { slot: id, id, tag, name_tag: "", colour: [0.2 + 0.05 * at as f32, 0.4, 0.6], group: "calm", military: 1 }).collect();
    dashboard_base::test_fixtures::fixture_loads_with(&recording, dashboard_base::test_fixtures::CAMPAIGN, &[(0..24, 0)], &|hour, frame| {
        let named = dashboard_base::test_fixtures::named_frame(hour, &countries);
        for table in [TableId::Countries, TableId::CountryLinks, TableId::CountryAppearance] {
            frame.tables[table.index()] = named.tables[table.index()].clone();
        }
        let rows: Vec<CountryFactoriesRow> = ids.iter().enumerate().map(|(at, &id)| CountryFactoriesRow { country: id, civilian_total_raw: i64::from(60 - 3 * i32::try_from(at).unwrap()) * 100_000, ..Default::default() }).collect();
        frame.tables[TableId::CountryFactories.index()] = TableView::Complete(TableRows::CountryFactories(rows)).into();
    });
    let recording = recording.to_string_lossy().into_owned();
    let mut document = fixture::of(&[("factories", "lines")]);
    document.pages[0].layout_mut().placements[0].options.insert("top".into(), app_state::layout::OptionValue::Count(Some(15)));
    pages_file(&run, &document);
    let most = usize::try_from(scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::ONE).styles().chrome.tooltip_rows_count).unwrap();
    let probe = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2)]]), &[]);
    let rect: Vec<f64> = widget(&probe, 1)["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let x = rect[0] + (rect[2] - rect[0]) * 0.4;
    let ys: Vec<f64> = (0..).map(|step| rect[1] + (rect[3] - rect[1]) * 0.25 + 4.0 * f64::from(step)).take_while(|y| *y < rect[1] + (rect[3] - rect[1]) * 0.9).collect();
    let mut steps = vec![opened(&recording), vec![frames(2), json!("settle"), frames(2)]];
    for (at, y) in ys.iter().enumerate() {
        steps.push(vec![json!({ "move": { "x": x, "y": y } }), frames(2), json!("settle"), json!({ "snapshot": run.path(&format!("line{at}.json")) })]);
    }
    run.play(script(steps), &[]);
    let figure = |value: &str| value.starts_with("Figure").then(|| value.chars().filter(char::is_ascii_digit).collect::<String>().parse::<u64>().ok()).flatten();
    let seen: Vec<Vec<u64>> = (0..ys.len())
        .filter_map(|at| {
            let end = run.snapshot(&format!("line{at}.json"));
            let tip = end["tooltips"].as_array().unwrap().first().cloned()?;
            Some(tip["rows"].as_array().unwrap().iter().filter_map(|row| figure(row["value"].as_str()?)).collect())
        })
        .collect();
    let base = seen.first().cloned().expect("hovering the chart shows a tooltip");
    assert!(base.windows(2).all(|pair| pair[0] >= pair[1]), "away from the lower lines the card is in value order: {base:?}");
    let mut brought = std::collections::BTreeSet::new();
    for values in &seen {
        if *values == base {
            continue;
        }
        let pulled = values[most - 2];
        let was = base.iter().position(|v| *v == pulled).unwrap();
        assert!(was >= most - 1, "only a line under the more row is ever moved, into the last shown row: {values:?}");
        let others: Vec<u64> = values.iter().copied().filter(|v| *v != pulled).collect();
        let kept: Vec<u64> = base.iter().copied().filter(|v| *v != pulled).collect();
        assert_eq!(others, kept, "every other row keeps its place: {values:?}");
        brought.insert(pulled);
    }
    assert!(!brought.is_empty(), "the sweep crossed lines that sit under the more row");
    assert!(seen.iter().filter(|values| **values == base).count() > brought.len(), "and open space between lines leaves the card as it was");
}

#[test]
fn sidebar_pages_add_rename_and_delete_a_page_through_the_pages_machine() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::new("tabs");
    let recording = run.recording("campaign");
    let select_all = json!({ "key": { "name": "A", "ctrl": true } });
    let steps = script([
        opened(&recording),
        vec![json!({ "press": ADD_PAGE }), frames(2), select_all, json!({ "text": "Logistics" }), frames(1), json!({ "key": { "name": "Enter" } }), frames(2), json!({ "snapshot": run.path("added.json") })],
        vec![json!({ "press": "Logistics" }), frames(2), json!({ "key": { "name": "F10", "shift": true } }), frames(2), json!({ "press": DELETE_PAGE }), frames(2), json!({ "snapshot": run.path("asking.json") }), json!({ "press": DELETE_PAGE }), frames(2), json!("settle"), frames(1)],
    ]);
    let end = run.play(steps, &[]);
    let defaults: Vec<String> = app_shell::catalogue::build().pages.iter().map(|page| page.label.clone()).collect();
    let labels = |pages: &Value| pages.as_array().unwrap().iter().map(|p| p["label"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let added = run.snapshot("added.json");
    let mut expected = defaults.clone();
    expected.push("Logistics".to_owned());
    assert_eq!(labels(&added["app"]["pages"]), expected, "the new page joins the default pages");
    assert!(find(&added, "Logistics").is_some(), "the new tab is drawn");
    let asking = run.snapshot("asking.json");
    assert!(find(&asking, "Delete “Logistics”?").is_some(), "deleting asks first");
    assert_eq!(labels(&end["app"]["pages"]), defaults, "only the new page is deleted");
    let written = written_pages(&run);
    let ids: Vec<&str> = written["pages"].as_array().unwrap().iter().map(|page| page["id"].as_str().unwrap()).collect();
    assert_eq!(ids, app_shell::catalogue::build().pages.iter().map(|page| page.id.0.as_str()).collect::<Vec<_>>(), "the deletion is saved");
    assert!(written["pages"].as_array().unwrap().iter().all(|page| page.get("label").is_none()), "a built-in page name is not saved as the user's: {written:#}");
}

#[test]
fn edit_mode_moves_and_resizes_a_widget_and_saves_it_as_a_new_page_then_switches_back() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::new("edit");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording)]), &[]);
    let moved_widget = probe["dashboard"]["widgets"].as_array().unwrap().iter().filter(|w| {
        let cell = &entry(&probe, w["placement"].as_u64().unwrap())["cell"];
        !cell_of(cell).x.is_zero() && cell_of(cell).y == 0
    })
    .next_back()
    .unwrap()
    .clone();
    let placement = moved_widget["placement"].as_u64().unwrap();
    let title = moved_widget["name"].as_str().unwrap().to_owned();
    let select_all = json!({ "key": { "name": "A", "ctrl": true } });
    let steps = script([
        opened(&recording),
        vec![json!({ "press": EDIT }), frames(2), json!({ "snapshot": run.path("editing.json") }), json!({ "shot": run.path("editing.png") })],
        vec![json!({ "press": format!("{MOVE_OR_RESIZE} “{title}”") }), frames(2), json!({ "key": { "name": "ArrowLeft" } }), frames(2), json!({ "key": { "name": "ArrowDown", "shift": true } }), frames(2), json!({ "snapshot": run.path("moved.json") })],
        vec![json!({ "press": app_shell::frame::input::SAVE_OPTIONS }), frames(2), json!({ "press": SAVE_AS_PAGE }), frames(2), select_all, json!({ "text": "Tall" }), frames(1), json!({ "key": { "name": "Enter" } }), frames(2), json!("settle"), frames(1), json!({ "snapshot": run.path("saved.json") })],
        vec![json!({ "press": probe["app"]["page"]["label"].as_str().unwrap() }), frames(2), json!("settle"), frames(1)],
    ]);
    let end = run.play(steps, &[]);
    let editing = run.snapshot("editing.json");
    assert_eq!(editing["app"]["page"]["state"], "editing");
    let moved = run.snapshot("moved.json");
    let cell = |snapshot: &Value| entry(snapshot, placement)["cell"].clone();
    assert!(cell_of(&cell(&moved)).x < cell_of(&cell(&probe)).x, "moved one stop left: {} then {}", cell(&probe), cell(&moved));
    assert_eq!(cell_of(&cell(&moved)).h, cell_of(&cell(&probe)).h + 1, "one row taller");
    let saved = run.snapshot("saved.json");
    assert_eq!(saved["app"]["page"]["state"], "viewing");
    assert_eq!(saved["app"]["page"]["label"], "Tall");
    assert_eq!(cell(&saved), cell(&moved), "the new page holds the moved widget");
    let written = written_pages(&run);
    let labels: Vec<&str> = written["pages"].as_array().unwrap().iter().map(|page| page["label"].as_str().unwrap()).collect();
    assert_eq!(&labels[..2], [probe["app"]["page"]["label"].as_str().unwrap(), "Tall"], "the new page is saved right after the page it came from");
    assert_eq!(end["app"]["page"]["label"], probe["app"]["page"]["label"], "the sidebar switches back");
    assert_eq!(cell(&end), cell(&probe), "the page it came from keeps its saved layout");
}

#[test]
fn discarding_and_resetting_an_edited_layout_ask_first() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::new("discard");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording)]), &[]);
    let title = probe["dashboard"]["widgets"].as_array().unwrap().first().unwrap()["name"].as_str().unwrap().to_owned();
    let steps = script([
        opened(&recording),
        vec![json!({ "press": EDIT }), frames(2), json!({ "press": format!("{MOVE_OR_RESIZE} “{title}”") }), frames(2), json!({ "key": { "name": "ArrowDown", "shift": true } }), frames(2), json!({ "press": DISCARD }), frames(2), json!({ "snapshot": run.path("asking.json") }), json!({ "press": CONFIRM_DISCARD }), frames(2), json!({ "snapshot": run.path("discarded.json") })],
        vec![json!({ "press": EDIT }), frames(2), json!({ "press": format!("{MOVE_OR_RESIZE} “{title}”") }), frames(2), json!({ "key": { "name": "ArrowDown", "shift": true } }), frames(2), json!({ "press": CONFIRM_RESET }), frames(2), json!({ "snapshot": run.path("reset.json") }), json!({ "press": CONFIRM_RESET }), frames(2), json!({ "press": DISCARD }), frames(2), json!({ "press": CONFIRM_DISCARD }), frames(2)],
        vec![json!({ "press": EDIT }), frames(2), json!({ "press": CONFIRM_RESET }), frames(2), json!({ "snapshot": run.path("reset-clean.json") }), json!({ "press": DISCARD }), frames(2), json!({ "press": CONFIRM_DISCARD }), frames(2)],
    ]);
    let end = run.play(steps, &[]);
    assert_eq!(run.snapshot("asking.json")["app"]["page"]["state"], "confirming-discard");
    let discarded = run.snapshot("discarded.json");
    assert_eq!(discarded["app"]["page"]["state"], "viewing");
    assert_eq!(discarded["app"]["page"]["widgets"], probe["app"]["page"]["widgets"], "nothing moved");
    let clean = run.snapshot("reset-clean.json");
    assert_eq!((&clean["app"]["page"]["state"], &clean["app"]["page"]["unsaved"]), (&json!("editing"), &json!(true)), "with nothing unsaved a reset happens without asking");
    assert_eq!(run.snapshot("reset.json")["app"]["page"]["state"], "confirming-reset");
    assert_ne!(end["app"]["page"]["state"], "editing", "{:#}", end["app"]["page"]["state"]);
}

#[test]
fn the_frame_popover_changes_the_title_and_a_reset_offers_its_undo() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::new("popover");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let placement = 1;
    let open = app(json!({ "Frames": { "Open": [placement, "Settings"] } }));
    let probe = run.play(script([opened(&recording), vec![open.clone(), frames(2)]]), &[]);
    let title = widget(&probe, placement)["name"].as_str().unwrap().to_owned();
    let field = find(&probe, TITLE).and_then(rect).unwrap();
    let export = find(&probe, app_shell::export::dialog::EXPORT_WIDGET).and_then(rect).unwrap();
    let pencil = json!({ "click": { "x": (field[2] + export[0]) / 2.0, "y": (field[1] + field[3]) / 2.0 } });
    let steps = script([
        opened(&recording),
        vec![open, frames(2), json!({ "snapshot": run.path("open.json") }), json!({ "shot": run.path("popover.png") })],
        vec![pencil, frames(1), json!({ "text": "Mine" }), json!({ "key": { "name": "Enter" } }), frames(2), json!("settle"), frames(1), json!({ "snapshot": run.path("titled.json") })],
        vec![json!({ "press": RESET_WIDGET }), frames(2), json!({ "snapshot": run.path("reset.json") }), json!({ "press": UNDO }), frames(2), json!("settle"), frames(1)],
    ]);
    let end = run.play(steps, &[]);
    let open = run.snapshot("open.json");
    assert_eq!(entry(&open, placement)["popover"], "Settings");
    assert!(find(&open, &format!("{title} · {}", app_shell::shell::WIDGET_SETTINGS)).is_some(), "the popover is drawn");
    assert!(find(&open, RESET_WIDGET).is_none(), "a new widget has nothing to reset");
    let titled = run.snapshot("titled.json");
    assert_eq!(entry(&titled, placement)["title"], "Mine");
    assert!(find(&titled, RESET_WIDGET).is_some(), "a custom title can be reset");
    let reset = run.snapshot("reset.json");
    assert!(entry(&reset, placement)["undo_seconds"].as_f64().unwrap() > 5.0, "{:#}", entry(&reset, placement));
    assert_eq!(entry(&reset, placement)["title"], entry(&probe, placement)["title"], "the reset took the default title");
    assert!(find(&reset, UNDO).is_some(), "the toast offers its undo");
    assert_eq!(entry(&end, placement)["title"], "Mine", "Undo restored it");
}

#[test]
fn a_view_changes_through_the_popover() {
    app_shell::install();
    let run = Run::new("view");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let catalogue = app_shell::catalogue::build();
    let (current, other) = (fixture::entry(&catalogue, 0), fixture::entry(&catalogue, 1));
    assert_eq!(current.view.kind, other.view.kind, "the fixture's first two views are views of one widget");
    let label = app_shell::catalogue::view_label(app_shell::catalogue::find(&other.view).unwrap());
    let shown = app_shell::catalogue::view_label(app_shell::catalogue::find(&current.view).unwrap());
    let placement = 1;
    let probe = run.play(script([opened(&recording)]), &[]);
    assert_eq!(entry(&probe, placement)["view"], current.view.view.as_str(), "{:#}", entry(&probe, placement));
    let steps = script([opened(&recording), vec![app(json!({ "Frames": { "Open": [placement, "View"] } })), frames(2), json!({ "press": label }), frames(2), json!({ "press": shown }), frames(2), json!("settle"), frames(2)]]);
    let end = run.play(steps, &[]);
    assert_eq!(entry(&end, placement)["view"], other.view.view.as_str(), "ticking the other view and unticking the shown one changes the widget's view: {:#}", entry(&end, placement));
}

#[test]
fn faction_strength_factory_count_switches_in_place_and_keeps_the_choice() {
    app_shell::install();
    let run = Run::new("factory-count");
    let recording = run.recording("campaign");
    pages_file(&run, &fixture::of(&[("faction-strength", "race")]));
    let end = run.play(script([opened(&recording), vec![
        json!({ "press": "Configure Faction Strength" }), frames(3),
        json!({ "press": "Built" }), frames(3), json!("settle"),
    ]]), &[]);
    let nodes = end["accessibility"].as_array().unwrap();
    let option = |label: &str| nodes.iter().find(|node| node["label"] == label && node["role"] == "RadioButton").unwrap();
    let available = rect(option("Available")).unwrap();
    let built = rect(option("Built")).unwrap();
    assert_eq!(available[1], built[1]);
    assert!(available[2] <= built[0]);
    assert_eq!(written_pages(&run)["pages"][0]["layouts"][0]["placements"][0]["options"]["count"], json!({ "Choice": "built" }));
}

#[test]
fn a_flip_away_and_back_through_the_popover_keeps_the_first_views_own_option() {
    app_shell::install();
    let run = Run::new("view-kept");
    let recording = run.recording("campaign");
    let (race, lines, placement) = (2, 0, 3);
    let mut document = fixture::document();
    document.pages[0].layouts[0].placements[race].options.insert("byType".into(), app_state::layout::OptionValue::Toggle(true));
    pages_file(&run, &document);
    let catalogue = app_shell::catalogue::build();
    let label = |at: usize| app_shell::catalogue::view_label(app_shell::catalogue::find(&fixture::entry(&catalogue, at).view).unwrap());
    assert!(fixture::entry(&catalogue, lines).options.iter().all(|option| option.name != "byType"), "the other view does not offer the option");
    let flip = |to: usize, from: usize| vec![app(json!({ "Frames": { "Open": [placement, "View"] } })), frames(2), json!({ "press": label(to) }), frames(2), json!({ "press": label(from) }), frames(2), json!("settle"), frames(2)];
    let end = run.play(script([opened(&recording), flip(lines, race), flip(race, lines)]), &[]);
    assert_eq!(entry(&end, placement as u64)["view"], "race", "{:#}", entry(&end, placement as u64));
    let saved = written_pages(&run)["pages"][0]["layouts"][0]["placements"].as_array().unwrap().iter().find(|held| held["id"] == placement).cloned().unwrap();
    assert_eq!(saved["options"]["byType"], json!({ "Toggle": true }), "the race view's own option came back after the flip: {saved:#}");
}

#[test]
fn the_catalogue_lists_one_card_per_widget_grouped_and_searchable_and_adds_the_chosen_view() {
    app_shell::install();
    use app_shell::add_widgets::{ALL_WIDGETS, NOT_IN_RECORDING, ON_THIS_PAGE, cards, view_label};
    use app_shell::arrange::*;
    let run = Run::new("picker");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let catalogue = app_shell::catalogue::build();
    let every = cards(&catalogue);
    let pick = fixture::entry(&catalogue, fixture::VIEWS.len() - 1);
    let card = every.iter().find(|card| card.kind == pick.view.kind).expect("the picked view has a card");
    let mut choose = vec![json!({ "press": card.title }), frames(1)];
    if card.views.len() > 1 {
        choose.extend([json!({ "press": view_label(pick) }), frames(1)]);
    }
    let steps = script([
        opened(&recording),
        vec![json!({ "resize": [1920, 1080] }), frames(2), json!({ "press": EDIT }), frames(2), json!({ "press": ADD_WIDGET }), frames(2), json!({ "snapshot": run.path("all.json") }), json!({ "shot": run.path("picker.png") })],
        vec![json!({ "resize": [860, 650] }), frames(2), json!({ "press": FIND_VIEW }), frames(1), json!({ "text": card.title }), frames(4), json!({ "snapshot": run.path("found.json") })],
        vec![json!({ "press": "Category" }), frames(3), json!({ "key": { "name": "ArrowDown" } }), frames(2), json!({ "snapshot": run.path("category.json") })],
        vec![json!({ "key": { "name": "Escape" } }), frames(2), json!({ "snapshot": run.path("dismissed.json") })],
        vec![json!({ "press": "Category" }), frames(2), json!({ "resize": [1360, 830] }), frames(2), json!({ "resize": [860, 650] }), frames(3), json!({ "snapshot": run.path("narrow.json") })],
        choose,
        vec![json!({ "press": ADD_WIDGET }), frames(2), json!({ "snapshot": run.path("added.json") })],
        vec![json!({ "press": app_shell::menu::build::CLEAR_SEARCH }), frames(1), json!({ "press": app_shell::add_widgets::GALLERY }), frames(2)],
        vec![json!({ "key": { "name": "Slash" } }), json!({ "text": "/" }), frames(1), json!({ "text": card.title }), frames(2), json!({ "snapshot": run.path("slashed.json") })],
        vec![json!({ "key": { "name": "Escape" } }), frames(2), json!({ "snapshot": run.path("cleared.json") }), json!({ "press": CLOSE_PICKER }), frames(2)],
    ]);
    let end = run.play(steps, &[]);
    let slashed = run.snapshot("slashed.json");
    let listed_query = |snapshot: &Value| snapshot["accessibility"].as_array().unwrap().iter().find(|n| n["label"] == FIND_VIEW && n["role"] == "TextInput").and_then(|n| n["value"].as_str()).unwrap_or("").to_owned();
    let focused =|snapshot: &Value| snapshot["accessibility"].as_array().unwrap().iter().find(|n| n["focused"] == true).map(|n| n["label"].as_str().unwrap_or("").to_owned());
    let category = run.snapshot("category.json");
    assert!(matches!(focused(&category).as_deref(), Some(ALL_WIDGETS | ON_THIS_PAGE)), "Down navigates the open category menu");
    let dismissed = run.snapshot("dismissed.json");
    assert!(find(&dismissed, ON_THIS_PAGE).is_none() && listed_query(&dismissed) == card.title, "Escape closes Category and keeps the search");
    assert!(find(&run.snapshot("narrow.json"), ON_THIS_PAGE).is_none(), "switching to the rail closes the category menu");
    assert_eq!(focused(&slashed).as_deref(), Some(FIND_VIEW), "/ in the gallery moves the keyboard to the search: {:#}", slashed["app"]["input"]);
    assert!(listed_query(&slashed) == card.title, "and what follows is the search, without the slash: {:?}", listed_query(&slashed));
    let cleared = run.snapshot("cleared.json");
    assert!(listed_query(&cleared).is_empty() && find(&cleared, CLOSE_PICKER).is_some(), "the first Esc clears the search and keeps the catalogue open");
    let all = run.snapshot("all.json");
    let unavailable = app_shell::catalogue::unavailable();
    let groups: std::collections::BTreeSet<&str> = catalogue.views.iter().map(|e| e.category.as_str()).collect();
    for group in groups {
        assert!(find(&all, group).is_some(), "the catalogue shows the group {group}");
    }
    let listed = |snapshot: &Value| every.iter().filter(|card| find(snapshot, card.title).is_some() || find(snapshot, &format!("{} · {NOT_IN_RECORDING}", card.title)).is_some()).count();
    assert!(listed(&all) > 0);
    for card in every.iter().filter(|card| !card.available(&unavailable)) {
        assert!(find(&all, &format!("{} · {NOT_IN_RECORDING}", card.title)).is_some(), "{} is listed as not in this recording", card.title);
    }
    let found = run.snapshot("found.json");
    assert!(listed(&found) < listed(&all), "the search narrows the list");
    let row = found["accessibility"].as_array().unwrap().iter().find(|n| n["role"] == "Button" && n["label"] == card.title).and_then(rect).expect("the matching widget row");
    let search = find(&found, FIND_VIEW).and_then(rect).expect("search field above the widget list");
    assert!(row[0] <= search[0] && search[2] <= row[2], "search stays within the widget list column: {search:?}, {row:?}");
    assert!(find(&found, view_label(pick)).is_some(), "the preview offers view choices beside the list before a card is pressed");
    let added = run.snapshot("added.json");
    assert!(find(&added, CLOSE_PICKER).is_some(), "adding keeps the catalogue open");
    let before = all["app"]["page"]["widgets"].as_array().unwrap().len();
    assert_eq!(end["app"]["page"]["widgets"].as_array().unwrap().len(), before + 1, "the chosen view was added");
    let picked = |snapshot: &Value| snapshot["app"]["page"]["widgets"].as_array().unwrap().iter().filter(|w| w["kind"] == pick.view.kind.as_str() && w["view"] == pick.view.view.as_str()).count();
    assert_eq!(picked(&end), picked(&all) + 1, "the chosen view is the one added");
}

#[test]
fn add_widgets_keeps_a_preview_drill_and_adds_a_gallery_view_independently() {
    app_shell::install();
    use app_shell::add_widgets::{ADD_DRILL, GALLERY};
    use app_shell::arrange::CLOSE_PICKER;
    let run = Run::new("picker-drill");
    let recording = run.recording("campaign");
    pages_file(&run, &fixture::of(&[]));
    let picker = || script([opened(&recording), vec![
        json!({ "resize": [1600, 1000] }), frames(2),
        app(json!({ "Pages": "Picker" })), app(json!({ "Pages": { "Query": "Factories" } })),
        frames(3), json!("settle"), frames(4),
    ]]);
    let start = run.play(picker(), &[]);
    let bounds = find(&start, "Factories preview").and_then(rect).expect("the picker exposes a live preview");
    let mut steps = picker();
    steps.as_array_mut().unwrap().extend([
        json!({ "click": { "x": bounds[0] + 115.0, "y": bounds[1] + 61.0 } }),
        frames(3), json!("settle"), frames(4), json!({ "snapshot": run.path("detail.json") }),
        json!({ "press": ADD_DRILL }), frames(3),
        json!({ "click": { "x": bounds[0] + 115.0, "y": bounds[1] + 125.0 } }),
        frames(3), json!("settle"), frames(4),
        json!({ "press": ADD_DRILL }), frames(3),
        json!({ "press": GALLERY }), frames(4),
        app(json!({ "Pages": { "Query": "Factories One Country" } })), frames(3),
        json!({ "press": "Add Factories · One Country" }), frames(3),
        json!({ "press": CLOSE_PICKER }), frames(3), app(json!({ "Pages": "Done" })), frames(3), json!("settle"), frames(2),
    ]);
    let end = run.play(steps, &[]);
    assert!(run.snapshot("detail.json")["app"]["page"]["widgets"].as_array().unwrap().is_empty());
    assert_eq!(end["app"]["page"]["widgets"].as_array().unwrap().len(), 3);
    let saved: app_state::document::Stored<app_state::layout::PagesDocument> = serde_json::from_slice(&std::fs::read(config(&run).join("pages.json")).unwrap()).unwrap();
    let placed = &saved.0.shown().layout().placements;
    assert_eq!(placed[0].view.kind, "factories");
    assert!(!placed[0].root.is_empty(), "the selected country survives saving the drill-down");
    assert_eq!(placed[1].view.view, "sources");
    assert_eq!(placed[1].options["group"], app_state::layout::OptionValue::Choice("civilian".into()));
    assert_eq!(placed[1].options["side"], app_state::layout::OptionValue::Choice("From".into()));
    assert!(matches!(&placed[1].options["country"], app_state::layout::OptionValue::Country(Some(tag)) if placed[0].root.contains(&format!("t:{tag}"))));
    assert_eq!(placed[2].view.view, "country");
    assert!(placed[2].root.is_empty(), "the separate gallery choice follows the header");
}

fn view_chip(snapshot: &Value, placement: u64) -> Option<String> {
    let prefix = format!("{} view: ", widget(snapshot, placement)["title"].as_str()?);
    widget(snapshot, placement)["semantics"].as_array()?.iter().filter(|node| node["role"] == "Button").find_map(|node| node["name"].as_str()?.strip_prefix(&prefix).map(str::to_owned))
}

#[test]
fn a_view_added_by_its_own_picker_entry_names_its_view_on_the_chip_and_flips_with_it() {
    app_shell::install();
    use app_shell::arrange::*;
    let mut document = fixture::document();
    document.pages[0].layouts[0].placements.truncate(1);
    let fresh_run = |name: &str| {
        let run = Run::new(name);
        let recording = run.recording("campaign");
        pages_file(&run, &document);
        (run, recording)
    };
    let (run, recording) = fresh_run("view-switch");
    let catalogue = app_shell::catalogue::build();
    let unavailable = app_shell::catalogue::unavailable();
    let usable = |entry: &&app_state::layout::ViewEntry| !unavailable.contains_key(&entry.view);
    let segmented = catalogue.views.iter().filter(usable).find(|entry| (2..=3).contains(&app_shell::catalogue::kin(&entry.view.kind).len()) && app_shell::catalogue::kin(&entry.view.kind).iter().all(|view| !unavailable.contains_key(&app_shell::catalogue::view_ref(view)))).expect("a widget with two or three views the dashboard can host");
    let single = catalogue.views.iter().filter(usable).find(|entry| app_shell::catalogue::kin(&entry.view.kind).len() == 1).expect("a widget with one view the dashboard can host");
    let before = [1];
    let views: Vec<String> = app_shell::arrange::own_views(&segmented.view.kind).into_iter().map(|(_, label, _)| label).collect();
    let current = app_shell::catalogue::view_label(app_shell::catalogue::find(&segmented.view).unwrap());
    let other = views.iter().find(|label| *label != current).unwrap().clone();
    let select_all = json!({ "key": { "name": "A", "ctrl": true } });
    let add = |entry: &app_state::layout::ViewEntry| {
        let mut steps = vec![json!({ "press": FIND_VIEW }), frames(1), select_all.clone(), json!({ "text": entry.title }), frames(2), json!({ "press": entry.title }), frames(1)];
        if app_shell::catalogue::kin(&entry.view.kind).len() > 1 {
            steps.extend([json!({ "press": app_shell::add_widgets::view_label(entry) }), frames(1)]);
        }
        steps.extend([json!({ "press": app_shell::arrange::ADD_WIDGET }), frames(2)]);
        steps
    };
    let steps = |recording: &str| vec![
        opened(recording),
        vec![json!({ "resize": [1920, 1080] }), frames(2), json!({ "press": EDIT }), frames(2), json!({ "press": ADD_WIDGET }), frames(2)],
        add(segmented),
        add(single),
        vec![json!({ "press": CLOSE_PICKER }), frames(2), json!({ "press": DONE }), frames(2), json!("settle"), frames(2), json!("settle"), frames(2)],
    ];
    let added = run.play(script(steps(&recording)), &[]);
    assert_eq!(added["app"]["page"]["state"], "viewing", "the layout was saved: {:?}", notices(&added));
    let fresh: Vec<u64> = added["app"]["page"]["widgets"].as_array().unwrap().iter().map(|w| w["placement"].as_u64().unwrap()).filter(|id| !before.contains(id)).collect();
    assert_eq!(fresh.len(), 2, "both views were added: {:#}", added["app"]["page"]["widgets"]);
    let on = |id: &&u64, wanted: &app_state::layout::ViewEntry| entry(&added, **id)["kind"] == wanted.view.kind.as_str() && entry(&added, **id)["view"] == wanted.view.view.as_str();
    let tile = *fresh.iter().find(|id| on(id, segmented)).expect("the tile sits on the view its entry named");
    let lone = *fresh.iter().find(|id| on(id, single)).expect("the single-view tile was added");
    let title = widget(&added, tile)["title"].as_str().unwrap().to_owned();
    assert_eq!(view_chip(&added, tile).as_deref(), Some(current), "the view chip names the added view: {:#}", widget(&added, tile)["semantics"]);
    let lone_title = widget(&added, lone)["title"].as_str().unwrap().to_owned();
    assert!(widget(&added, lone)["semantics"].as_array().unwrap().iter().all(|node| !node["name"].as_str().unwrap_or("").starts_with(&format!("{lone_title} view"))), "a single-view tile draws no view chip: {:#}", widget(&added, lone)["semantics"]);
    assert!(view_chip(&added, 1).is_some(), "a widget with four views shows one chip named for its current view: {:#}", widget(&added, 1)["semantics"]);
    let (again, recording) = fresh_run("view-switch-again");
    let mut flip = steps(&recording);
    flip.push(vec![json!({ "press": format!("{title} view: {current}") }), frames(2), json!({ "snapshot": again.path("menu.json") }), json!({ "press": other }), frames(2), json!({ "press": current }), frames(2), json!("settle"), frames(2), json!("settle"), frames(2)]);
    let flipped = again.play(script(flip), &[]);
    let shown = labels(&again.snapshot("menu.json"));
    assert_eq!(shown[shown.len() - views.len()..], views[..], "the chip's menu offers each of the widget's views by its own label: {shown:?}");
    let other_view = app_shell::arrange::own_views(&segmented.view.kind).into_iter().find(|(_, label, _)| *label == other).unwrap().0;
    assert_eq!(entry(&flipped, tile)["view"], other_view.view.as_str(), "ticking the other view in the chip's menu and unticking the shown one changed the tile's view: {:#}", entry(&flipped, tile));
    assert_eq!(view_chip(&flipped, tile).as_deref(), Some(other.as_str()), "and the chip names the other view");
}

#[test]
fn the_chrome_is_keyboard_operable_with_every_control_named_and_focus_visible() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::new("keyboard");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let tabs = 40;
    let key = |name: &str| json!({ "key": { "name": name } });
    let to_bar = || vec![key("Tab"), frames(1), json!({ "snapshot": run.path("first.json") }), key("F6"), frames(1), key("F6"), frames(1)];
    let mut steps = vec![opened(&recording), to_bar()];
    for at in 0..tabs {
        steps.push(vec![json!({ "key": { "name": "Tab" } }), frames(1), json!({ "snapshot": run.path(&format!("tab{at}.json")) })]);
    }
    let end = run.play(script(steps), &[]);
    for node in end["accessibility"].as_array().unwrap() {
        if ["Button", "TextInput", "CheckBox", "Slider", "ComboBox", "Tab"].contains(&node["role"].as_str().unwrap()) {
            assert!(node["label"].as_str().is_some_and(|l| !l.is_empty()) || node["value"].as_str().is_some_and(|v| !v.is_empty()), "every control has a name: {node:#}");
        }
    }
    let focus_of = |name: &str| run.snapshot(name)["accessibility"].as_array().unwrap().iter().find(|n| n["focused"] == true).and_then(|n| n["label"].as_str().map(str::to_owned));
    let first = focus_of("first.json");
    assert!(first.as_deref().is_some_and(|label| label.contains(" · ")), "the first Tab after the page opens lands on its first widget: {first:?}");
    let focused: Vec<Option<String>> = (0..tabs).map(|at| focus_of(&format!("tab{at}.json"))).collect();
    assert!(focused.iter().filter(|l| l.is_some()).count() > tabs / 2, "Tab moves the focus through named controls: {focused:?}");
    let at = focused.iter().position(|l| l.as_deref() == Some(EDIT)).unwrap_or_else(|| panic!("Tab reaches {EDIT}: {focused:?}"));
    let mut steps = vec![opened(&recording), to_bar()];
    steps.extend((0..=at).map(|_| vec![json!({ "key": { "name": "Tab" } }), frames(1)]));
    steps.push(vec![json!({ "shot": run.path("focus.png") }), json!({ "key": { "name": "Space" } }), frames(2)]);
    let end = run.play(script(steps), &[]);
    assert_eq!(end["app"]["page"]["state"], "editing", "Space on the focused {EDIT} enters edit mode");
}

#[test]
fn without_a_game_folder_every_flag_is_a_named_placeholder_the_renderer_knows() {
    app_shell::install();
    let run = Run::new("flags");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let end = run.play(script([opened(&recording), vec![frames(10), json!("settle"), frames(10), json!("settle"), frames(5)]]), &[]);
    let flags = &end["flags"];
    assert!(flags["placeholders"].as_u64().unwrap() > 0, "rows carry flags: {flags:#}");
    assert_eq!(flags["loaded"], 0, "{flags:#}");
    let shielded = format!("{}: {}", app_shell::shield_flag::SHIELD, app_shell::art::NO_GAME_FOLDER);
    assert!(flags["reasons"].as_object().unwrap().keys().all(|reason| *reason == app_shell::art::NO_GAME_FOLDER || *reason == shielded), "{flags:#}");
    let shield = &flags["headerShield"];
    match shield["state"].as_str() {
        Some("refused") => assert_eq!(shield["reason"], shielded.as_str(), "the header names why it shows the plain flag: {flags:#}"),
        state => assert_eq!(state, Some("none"), "without a game folder the header never draws a shield: {flags:#}"),
    }
    assert!(!notices(&end).iter().any(|text| text.contains("Art")), "the renderer refused no art: {:?}", notices(&end));
    assert!(end["dashboard"]["widgets"].as_array().unwrap().iter().all(|w| w["faults"].is_null()));
}

#[test]
fn snapshot_output_preserves_the_input_recording() {
    app_shell::install();
    let run = Run::new("preserve");
    let recording = run.recording("campaign");
    let before = std::fs::read(&recording).unwrap();
    let cases: Vec<(Value, PathBuf)> = vec![
        (script([opened(&recording)]), PathBuf::from(&recording)),
        (script([opened(&recording), vec![json!({ "snapshot": recording })]]), run.dir.join("end.json")),
        (script([opened(&recording), vec![json!({ "shot": recording })]]), run.dir.join("end.json")),
    ];
    for (steps, end) in cases {
        let out = run.attempt(steps, &end, &[]);
        let said = said(&out);
        assert!(!out.status.success(), "writing over the open recording is refused");
        assert!(said.contains(app_shell::io::RECORDING_DESTINATION), "and the refusal is named: {said}");
        assert_eq!(std::fs::read(&recording).unwrap(), before, "the recording is untouched");
    }
    let library = run.dir.join("library");
    std::fs::create_dir_all(&library).unwrap();
    let other = library.join("other.battleplan");
    let out = run.attempt(script([vec![frames(1)]]), &other, &["--library", library.to_str().unwrap()]);
    assert!(!out.status.success() && !other.exists(), "nothing named .battleplan is written in the recordings folder");
}

#[test]
fn script_end_persists_the_last_settings_change() {
    app_shell::install();
    let run = Run::new("persist");
    let mut first = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    first["appearance"]["scheme"] = json!("Light");
    let mut last = first.clone();
    last["appearance"]["motion"] = json!("Reduced");
    let end = run.play(script([vec![frames(1), app(json!({ "Settings": first })), app(json!({ "Settings": last }))]]), &[]);
    let written: Value = serde_json::from_slice(&std::fs::read(config(&run).join("settings.json")).unwrap()).unwrap();
    assert_eq!(written["document"]["appearance"]["motion"], "Reduced", "the last change reached the disk");
    assert_eq!(written["document"]["appearance"]["scheme"], end["app"]["settings"]["appearance"]["scheme"], "the file equals the app's settings");
    assert_eq!(end["app"]["settings"]["appearance"]["motion"], "Reduced");
    assert_eq!(end["app"]["awaiting"], json!([]), "nothing is awaited at the end");
}

#[test]
fn equal_size_and_mtime_keep_campaign_notes_separate() {
    app_shell::install();
    let run = Run::new("identity");
    let (first, second) = (run.dir.join("first.battleplan"), run.dir.join("second.battleplan"));
    let length = |path: &Path| std::fs::metadata(path).unwrap().len();
    let mut by_length: std::collections::BTreeMap<u64, PathBuf> = std::collections::BTreeMap::new();
    let pair = (0..64).map(|n| run.dir.join(format!("campaign-{n:05}.battleplan"))).find_map(|candidate| {
        synthetic_of(&candidate, candidate.file_stem().unwrap().as_encoded_bytes());
        by_length.insert(length(&candidate), candidate.clone()).map(|other| (other, candidate))
    });
    let (alpha, bravo) = pair.unwrap_or_else(|| panic!("two campaign ids give recordings of the same length: {by_length:?}"));
    std::fs::rename(alpha, &first).unwrap();
    std::fs::rename(bravo, &second).unwrap();
    let when = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    for path in [&first, &second] {
        std::fs::OpenOptions::new().write(true).open(path).unwrap().set_modified(when).unwrap();
    }
    assert_eq!(std::fs::metadata(&first).unwrap().len(), std::fs::metadata(&second).unwrap().len(), "the case needs equal lengths");
    let (first, second) = (first.to_string_lossy().into_owned(), second.to_string_lossy().into_owned());
    let id = |path: &str| run.play(script([vec![app(json!({ "Load": path })), json!("settle"), frames(1)]]), &[])["app"]["campaigns"][0]["recording"].clone();
    let (a, b) = (id(&first), id(&second));
    assert_ne!(a, b, "two recordings of different campaigns are different recordings");
    let end = run.play(script([vec![app(json!({ "Load": first })), json!("settle"), frames(1), app(json!({ "Note": { "Rename": [a, "Alpha notes"] } })), frames(1), app(json!({ "Load": second })), json!("settle"), frames(2)]]), &[]);
    let names: Vec<(&str, &str)> = end["app"]["campaigns"].as_array().unwrap().iter().map(|c| (c["path"].as_str().unwrap(), c["name"].as_str().unwrap())).collect();
    assert!(names.iter().any(|(path, name)| path.ends_with("first.battleplan") && *name == "Alpha notes"), "{names:?}");
    assert!(names.iter().any(|(path, name)| path.ends_with("second.battleplan") && *name != "Alpha notes"), "renaming one leaves the other: {names:?}");
}

#[test]
fn assigned_widget_reads_its_own_campaign() {
    app_shell::install();
    let run = Run::new("assigned");
    let recording = run.recording("campaign");
    let mut document = fixture::document();
    let assigned = &mut document.pages[0].layouts[0].placements[0];
    assigned.reads = app_state::layout::Reads::Role(app_state::session::Role(1));
    let id = u64::from(assigned.id.0);
    pages_file(&run, &document);
    let steps = script([opened(&recording), vec![frames(2), json!("settle"), frames(2), app(json!({ "Frames": { "Open": [id, "Settings"] } })), frames(3)]]);
    let end = run.play(steps, &[]);
    let shown = widget(&end, id);
    assert_eq!(shown["body"], "unavailable", "a widget assigned to another campaign never shows the shown campaign's figures: {shown:#}");
    assert_eq!(shown["reason"], app_shell::dashboard::ASSIGNED, "and says why: {shown:#}");
    assert!(shown["semantics"].as_array().unwrap().iter().any(|node| node["name"] == app_shell::dashboard::ASSIGNED), "in plain words on the tile: {shown:#}");
    assert_eq!(shown["requests"], Value::Null, "it asks nothing of the shown campaign");
    assert!(find(&end, &app_shell::popovers::campaign_control(&format!("Campaign 1 {}", app_shell::popovers::NOT_LOADED))).is_some(), "the widget's campaign chooser names the campaign it reads, which is not loaded");
}

fn native_sessions(run: &Run, name: &str, campaign: &[u8], sessions: &[(std::ops::Range<i32>, i64)]) -> String {
    let path = run.dir.join(format!("{name}.battleplan"));
    dashboard_base::test_fixtures::fixture_loads(&path, campaign, sessions);
    path.to_string_lossy().into_owned()
}

fn settled(name: String) -> Vec<Value> {
    vec![frames(1), json!("settle"), frames(1), json!("settle"), frames(1), json!({ "snapshot": name })]
}

fn pictured(name: String) -> Vec<Value> {
    vec![frames(1), json!("settle"), json!({ "until-pictured": { "name": name, "seconds": 10 } }), json!({ "snapshot": name })]
}

fn seek(hour: i64) -> Value {
    app(json!({ "Playback": { "Seek": hour } }))
}

fn values(snapshot: &Value, placement: u64) -> Vec<(String, String)> {
    sorted(&widget(snapshot, placement)["semantics"].as_array().unwrap().iter().filter_map(|node| Some((node["name"].as_str()?.to_owned(), node["value"].as_str()?.to_owned()))).collect::<Vec<_>>())
}

const COMPARED: u64 = 8;
const SECOND: &[u8] = b"compared-campaign";

fn compared_document(alignment: app_state::compare::Alignment) -> app_state::layout::PagesDocument {
    use app_state::layout::{PageId, Reads};
    use app_state::session::Role;
    let mut document = fixture::document();
    document.pages[0].layouts[0].placements[7].reads = Reads::Role(Role(1));
    document.pages[0].layouts[0].alignment = alignment;
    let mut other = document.pages[0].clone();
    other.id = PageId("second".into());
    other.label = Some("Second".into());
    let mut beside = fixture::placement(7, 1, fixture::cell(0));
    beside.reads = Reads::Role(Role(1));
    other.layouts[0].placements = vec![beside];
    document.pages.push(other);
    document
}

fn alone(run: &Run, recording: &str, hours: &[i64]) -> Vec<Value> {
    fixture::install(run);
    let mut steps = vec![opened(recording)];
    for hour in hours {
        steps.push(vec![seek(*hour)]);
        steps.push(pictured(run.path(&format!("alone-{hour}.json"))));
    }
    run.play(script(steps), &[]);
    hours.iter().map(|hour| run.snapshot(&format!("alone-{hour}.json"))).collect()
}

#[test]
fn a_comparison_widget_exports_the_same_picture_as_its_own_campaign_and_a_mixed_page_explains_the_limit() {
    app_shell::install();
    let run = Run::new("compared-export");
    let first = native_recording(&run, "first");
    let second = native_sessions(&run, "second", SECOND, &[(24..60, 0)]);
    pages_file(&run, &compared_document(app_state::compare::Alignment::Calendar));
    let picture = |target: Value, name: &str| {
        let config = app_state::export::ExportConfig {
            output: app_state::export::Output::Picture,
            at: 30.0,
            width: 640,
            height: 360,
            ..app_state::export::ExportConfig::new(playback_clock::Extent { first: 24, last: 47 })
        };
        vec![
            app(json!({ "ExportOf": target })),
            app(json!({ "Export": { "Edit": config } })),
            app(json!({ "Export": { "Destination": run.path(&format!("{name}.png")) } })),
            app(json!({ "Export": "Start" })),
            frames(1), json!("settle"), frames(2),
            json!({ "snapshot": run.path(&format!("{name}.json")) }),
            app(json!({ "Export": "Dismiss" })),
        ]
    };
    let tile = json!({ "Widget": [fixture::PAGE, COMPARED] });
    run.play(script([
        opened(&first),
        vec![app(json!({ "Load": second })), frames(1), json!("settle"), seek(30)],
        pictured(run.path("shown.json")),
        picture(tile.clone(), "other"),
        picture(json!({ "Page": fixture::PAGE }), "mixed"),
        vec![app(json!({ "Show": 1 })), seek(30)],
        picture(tile, "own"),
    ]), &[]);
    assert_eq!(widget(&run.snapshot("shown.json"), COMPARED)["body"], "picture");
    for name in ["other", "own"] {
        let snapshot = run.snapshot(&format!("{name}.json"));
        assert_eq!(snapshot["app"]["export"]["state"], "done", "{:#}", snapshot["app"]["export"]);
    }
    let other = app_capture::Shot::read_png(&run.dir.join("other.png")).unwrap();
    let own = app_capture::Shot::read_png(&run.dir.join("own.png")).unwrap();
    let row = own.width as usize * 4;
    let differing: Vec<usize> = (0..own.height as usize).filter(|y| other.rgba[y * row..(y + 1) * row] != own.rgba[y * row..(y + 1) * row]).collect();
    let line = differing.first().zip(differing.last()).map(|(first, last)| last - first + 1);
    assert!(
        line.is_some_and(|tall| tall < 12),
        "the assigned campaign supplies the figures even when another campaign is shown, and the pictures differ only in the one line of the foot that names the campaign, right under the content: rows {differing:?}"
    );
    let mixed = run.snapshot("mixed.json");
    assert!(mixed["app"]["export"]["why"].as_str().is_some_and(|why| why.contains("one campaign")), "{:#}", mixed["app"]["export"]);
    assert!(!run.dir.join("mixed.png").exists());
}

#[test]
fn a_widget_reads_a_second_campaign_at_the_same_date_on_one_clock_and_each_recording_keeps_one_reader() {
    app_shell::install();
    let run = Run::new("compared");
    let first = native_recording(&run, "first");
    let second = native_sessions(&run, "second", SECOND, &[(24..60, 0), (70..96, 1)]);
    let reference = alone(&run, &second, &[30, 65, 80]);
    pages_file(&run, &compared_document(app_state::compare::Alignment::Calendar));
    let steps = script([
        opened(&first),
        vec![app(json!({ "Load": second })), seek(0)],
        settled(run.path("start.json")),
        vec![seek(30)],
        pictured(run.path("thirty.json")),
        vec![seek(65)],
        settled(run.path("gap.json")),
        vec![seek(80)],
        pictured(run.path("eighty.json")),
        vec![app(json!({ "Pages": { "Show": "second" } }))],
        settled(run.path("page.json")),
        vec![app(json!({ "Pages": { "Show": "fixture" } })), app(json!({ "Campaign": [1, "Close"] }))],
        settled(run.path("closed.json")),
        vec![app(json!({ "Load": second }))],
        settled(run.path("again.json")),
    ]);
    run.play(steps, &[]);
    let start = run.snapshot("start.json");
    assert_eq!(start["app"]["campaigns"].as_array().unwrap().len(), 2);
    assert_eq!(start["app"]["shown"]["role"], 0, "loading the second campaign leaves the first one shown: {:#}", start["app"]["shown"]);
    assert_eq!(extent(&start), (0, 95), "the clock spans the shown campaign and the campaign the page reads");
    let at_start = widget(&start, COMPARED);
    assert_eq!((at_start["campaign"].as_u64(), at_start["body"].as_str(), at_start["reason"].as_str()), (Some(1), Some("unavailable"), Some(widget_core::missing::BLANK_VALUE)), "before the second recording began its widget shows a dash: {at_start:#}");
    assert_eq!(at_start["requests"], 0, "and asks nothing: {at_start:#}");
    for shot in [&start, &run.snapshot("thirty.json"), &run.snapshot("eighty.json"), &run.snapshot("page.json")] {
        assert_eq!(shot["resources"]["readers"], 2);
        assert_eq!(shot["resources"]["recordingReaders"], 2, "one reader per recording, however many widgets and pages read it");
    }
    let thirty = run.snapshot("thirty.json");
    let read = widget(&thirty, COMPARED);
    assert_eq!(read["body"], "picture", "{read:#}");
    assert!(read["requests"].as_u64().unwrap() > 0);
    assert_eq!(values(&thirty, COMPARED), values(&reference[0], COMPARED), "the compared widget shows the second recording's values at the same date, as it shows when that campaign is the shown one");
    assert_eq!(widget(&thirty, 4)["body"], "picture", "the shown campaign's widgets read their own recording at that date");
    let gap = run.snapshot("gap.json");
    let named = |shot: &Value| widget(shot, COMPARED)["semantics"].as_array().unwrap().iter().filter_map(|node| node["name"].as_str().map(str::to_owned)).collect::<Vec<_>>();
    assert_eq!(named(&gap), named(&reference[1]), "inside the second recording's gap its widget reads what that recording reads there when shown");
    assert!(widget(&thirty, COMPARED)["body"] != widget(&gap, COMPARED)["body"] || values(&thirty, COMPARED) != values(&gap, COMPARED), "the gap hour is not drawn as the recorded hour before it");
    assert_eq!(widget(&gap, COMPARED)["body"], widget(&reference[1], COMPARED)["body"], "inside the second recording's gap the compared widget shows what that recording shows there: {:#}", widget(&gap, COMPARED));
    assert_eq!(values(&gap, COMPARED), values(&reference[1], COMPARED));
    let eighty = run.snapshot("eighty.json");
    assert_eq!(values(&eighty, COMPARED), values(&reference[2], COMPARED));
    let beyond = widget(&eighty, 4);
    assert_eq!((beyond["body"].as_str(), beyond["reason"].as_str()), (Some("unavailable"), Some(widget_core::missing::BLANK_VALUE)), "after the shown recording ended its own widgets show a dash: {beyond:#}");
    let held: Vec<&Value> = thirty["resources"]["recordingMemory"].as_array().unwrap().iter().filter(|memory| memory["role"] == 1).collect();
    let [memory] = held[..] else { panic!("the second recording's reader reports what it holds: {:#}", thirty["resources"]["recordingMemory"]) };
    let n = |key: &str| memory[key].as_u64().unwrap();
    let assigned = recording::Limits::ASSIGNED;
    assert_eq!((n("cacheCap"), n("materialisedCap")), (assigned.epoch_cache, assigned.materialised), "the second reader is held to the assigned caps");
    assert!(n("cache") <= n("cacheCap") && n("materialised") <= n("materialisedCap"), "{memory:#}");
    let bound = n("directory") + n("cacheCap") + n("materialisedCap") + n("lexicons") + n("facts") + n("marks");
    assert!(bound <= 132_000_000, "a second campaign holds at most about 132 MB: {bound} ({memory:#})");
    let page = run.snapshot("page.json");
    assert_eq!(page["resources"]["dashboardParts"], json!([{ "role": 1, "sources": 2 }]), "the second page's widget reads the second campaign through its own part: the race and the holders beside it");
    assert_eq!(widget(&page, 1)["campaign"], 1);
    let closed = run.snapshot("closed.json");
    let gone = widget(&closed, COMPARED);
    assert_eq!((gone["body"].as_str(), gone["reason"].as_str()), (Some("unavailable"), Some(app_shell::dashboard::ASSIGNED)), "an unloaded campaign's widget shows the existing assigned state: {gone:#}");
    assert_eq!(closed["resources"]["recordingReaders"], 1);
    assert_eq!(extent(&closed), (0, 47), "and leaves the clock");
    let again = run.snapshot("again.json");
    assert_eq!(widget(&again, COMPARED)["campaign"], 1, "loaded again, the widget reads it again");
    assert_eq!(again["resources"]["recordingReaders"], 2);
}

#[test]
fn compared_widgets_follow_their_campaign_and_player_slot() {
    use app_state::layout::{Reads, TimeMode};
    use app_state::session::Role;

    app_shell::install();
    let run = Run::unscaled("compared-countries");
    let first = run.dir.join("first.battleplan");
    let late = run.dir.join("late.battleplan");
    let origin = i64::from(common::player_campaign(&first, dashboard_base::test_fixtures::CAMPAIGN, "1936.1.1", 701));
    let start = common::player_campaign(&late, SECOND, "1939.4.14", 801);
    let card = ("factories", "country");
    let losses = ("naval-losses", "race");
    let mut document = fixture::of(&[card, card, card, losses, losses, ("casualties", "race")]);
    let layout = &mut document.pages[0].layouts[0];
    layout.alignment = app_state::compare::Alignment::Anchors([(Role(0), 0), (Role(1), 0)].into());
    for (placement, role) in layout.placements.iter_mut().zip([0, 1, 1, 0, 1, 1]) {
        placement.reads = Reads::Role(Role(role));
    }
    layout.placements[2].time = TimeMode::Pin(start);
    layout.placements[5].options.insert("countries".into(), app_state::layout::OptionValue::Countries(vec!["ZZA".into(), "ZZB".into()]));
    pages_file(&run, &document);
    run.play(script([
        opened(&first.to_string_lossy()),
        vec![app(json!({ "Load": late })), seek(origin)],
        settled(run.path("players.json")),
        vec![app(json!({ "Show": 1 })), seek(i64::from(start)), frames(1), app(json!({ "Header": [1, { "Pick": { "tag": "ZZA", "slot": 7 } }] }))],
        settled(run.path("reversed.json")),
        vec![app(json!({ "Show": 0 })), seek(origin + 1)],
        settled(run.path("picked.json")),
        vec![seek(origin + 2)],
        settled(run.path("changed.json")),
        vec![app(json!({ "Frames": { "Open": [2, "Countries"] } }))],
        settled(run.path("chooser.json")),
        vec![app(json!({ "Frames": "Close" })), app(json!({ "Frames": { "Open": [3, "Countries"] } }))],
        settled(run.path("pinned.json")),
    ]), &[]);
    let players = run.snapshot("players.json");
    assert_eq!(widget(&players, 1)["resolved"]["country"], json!({"Country": "ZZA"}));
    assert_eq!(widget(&players, 1)["country"], "Zedland");
    assert_eq!(widget(&players, 2)["resolved"]["country"], json!({"Country": "ZZB"}));
    assert_eq!(widget(&players, 2)["country"], "Bravo");
    assert_eq!(widget(&run.snapshot("picked.json"), 2)["country"], "Alpha");
    let changed = run.snapshot("changed.json");
    assert_eq!(widget(&changed, 2)["resolved"]["country"], json!({"Country": "ZZC"}));
    assert_eq!(widget(&changed, 2)["country"], "Charlie");
    assert_eq!(widget(&changed, 3)["country"], "Alpha", "the pin stays on the previous holder");
    assert!(find(&run.snapshot("chooser.json"), "Charlie (ZZC)").is_some());
    assert!(find(&run.snapshot("pinned.json"), "Alpha (ZZA)").is_some());
    let chip = widget(&players, 6)["semantics"].as_array().unwrap().iter().find(|node| node["name"].as_str().is_some_and(|name| name.ends_with(": choose countries"))).expect("the comparison's country chip");
    let rect = &chip["shown"];
    let x = (rect[0].as_f64().unwrap() + rect[2].as_f64().unwrap()) / 2.0;
    let y = (rect[1].as_f64().unwrap() + rect[3].as_f64().unwrap()) / 2.0;
    let hover = run.play(script([
        opened(&first.to_string_lossy()),
        vec![app(json!({ "Load": late })), json!("settle"), app(json!({ "Show": 0 })), seek(origin)],
        settled(run.path("before-hover.json")),
        vec![json!({ "move": { "x": x, "y": y } }), frames(15)],
    ]), &[]);
    assert!(find(&hover, "Alpha, Bravo").is_some(), "the closed chooser's tooltip uses the assigned campaign's names: {:?}", labels(&hover));
    for snapshot in [players, run.snapshot("reversed.json")] {
        assert!(widget(&snapshot, 4)["counted"].is_null());
        assert!(widget(&snapshot, 5)["counted"].is_null(), "a ledger counted from the first read says nothing about when counting began");
        assert!(widget(&snapshot, 6)["counted"].is_null(), "the game supplies cumulative casualties");
    }
}

#[test]
fn a_stored_layout_with_anchors_aligns_the_second_campaign_at_its_anchor() {
    app_shell::install();
    use std::collections::BTreeMap;
    use app_state::session::Role;
    let run = Run::new("anchored");
    let first = native_recording(&run, "first");
    let second = native_sessions(&run, "second", SECOND, &[(24..96, 0)]);
    let reference = alone(&run, &second, &[24, 30]);
    pages_file(&run, &compared_document(app_state::compare::Alignment::Anchors(BTreeMap::from([(Role(0), 0), (Role(1), 0)]))));
    let steps = script([opened(&first), vec![app(json!({ "Load": second })), seek(0)], pictured(run.path("anchored.json")), vec![seek(6)], pictured(run.path("six.json"))]);
    run.play(steps, &[]);
    let anchored = run.snapshot("anchored.json");
    assert_eq!(extent(&anchored), (0, 71), "the second campaign sits on the clock from its anchor");
    assert_eq!(widget(&anchored, COMPARED)["body"], "picture");
    assert_eq!(values(&anchored, COMPARED), values(&reference[0], COMPARED), "at the first campaign's start the second is read at its own start");
    assert_eq!(values(&run.snapshot("six.json"), COMPARED), values(&reference[1], COMPARED), "six hours later both have moved six hours");
}

#[test]
fn the_campaign_chooser_assigns_an_open_campaign_and_opens_a_library_recording_without_showing_it() {
    app_shell::install();
    use app_shell::popovers::{THIS_CAMPAIGN, campaign_control};
    let run = Run::new("chooser");
    let folder = run.dir.join("library");
    std::fs::create_dir_all(&folder).unwrap();
    let first = folder.join("first.battleplan");
    synthetic(&first);
    dashboard_base::test_fixtures::fixture_loads(&folder.join("second.battleplan"), SECOND, &[(0..96, 0)]);
    fixture::install(&run);
    let lib = folder.to_string_lossy().into_owned();
    let steps = script([
        opened(&first.to_string_lossy()),
        vec![
            app(json!({ "Frames": { "Open": [COMPARED, "Settings"] } })),
            frames(2),
            json!({ "press": campaign_control(THIS_CAMPAIGN) }),
            frames(2),
            json!({ "snapshot": run.path("library-menu.json") }),
            json!({ "press": "second" }),
        ],
        vec![frames(1), json!("settle"), json!({ "until-pictured": { "name": "library", "seconds": 10 } }), json!("settle"), json!({ "snapshot": run.path("library.json") })],
    ]);
    run.play(steps, &["--library", &lib]);
    let menu = run.snapshot("library-menu.json");
    assert!(find(&menu, THIS_CAMPAIGN).is_some(), "the chooser lists this campaign: {:?}", labels(&menu));
    assert!(find(&menu, "second").is_some(), "and the library's recordings that are not open");
    let chosen = run.snapshot("library.json");
    assert_eq!(chosen["app"]["campaigns"].as_array().unwrap().len(), 2, "choosing a library recording opens it");
    assert_eq!(chosen["app"]["shown"]["role"], 0, "without showing it");
    let factories = widget(&chosen, COMPARED);
    assert_eq!(factories["campaign"], 1, "and the widget reads it: {factories:#}");
    assert_eq!(factories["body"], "picture", "the assigned recording supplies the chart: {factories:#}");
    assert_eq!(chosen["resources"]["recordingReaders"], 2, "with nothing left to derive, each open campaign has one reader");
}

#[test]
fn a_run_whose_last_turns_have_no_surface_ends_cleanly() {
    app_shell::install();
    let run = Run::new("undrawn-end");
    let out = run.attempt(script([past_first_run(), vec![frames(1), json!({ "draw": false }), json!({ "press": "Settings" }), frames(3)]]), &run.dir.join("end.json"), &[]);
    assert!(out.status.success(), "a shell that ends after turns it could not draw still exits cleanly: {}", String::from_utf8_lossy(&out.stderr));
    assert!(run.snapshot("end.json")["app"]["location"].to_string().contains("Settings"), "and the undrawn turns still took the press");
}

#[test]
fn surface_timeout_preserves_scrub_release() {
    app_shell::install();
    let run = Run::new("timeout");
    let recording = run.recording("campaign");
    let probe = run.play(script([opened(&recording)]), &[]);
    let slider = probe["accessibility"].as_array().unwrap().iter().find(|n| n["role"] == "Slider" && n["label"] == app_shell::chrome::TIMELINE).expect("the timeline slider")["bounds"].clone();
    let b: Vec<f64> = slider.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let (from, to, y) = (b[0] + (b[2] - b[0]) * 0.2, b[0] + (b[2] - b[0]) * 0.6, (b[1] + b[3]) / 2.0);
    let steps = script([opened(&recording), vec![
        json!({ "down": { "x": from, "y": y } }), frames(1),
        json!({ "move": { "x": to, "y": y } }), frames(1),
        json!({ "snapshot": run.path("scrubbing.json") }),
        json!({ "timeout": 1 }), json!({ "up": { "x": to, "y": y } }), frames(1),
        frames(2),
    ]]);
    let end = run.play(steps, &[]);
    assert_eq!(run.snapshot("scrubbing.json")["app"]["playback"]["state"], "scrubbing", "the drag scrubs");
    assert_ne!(end["app"]["playback"]["state"], "scrubbing", "a release on a turn with no surface still ends the scrub: {:#}", end["app"]["playback"]);
}

#[test]
fn an_occluded_or_lost_device_release_ends_the_actual_timeline_scrub() {
    app_shell::install();
    let run = Run::new("scrub-hidden-release");
    let recording = run.recording("campaign");
    let probe = run.play(script([opened(&recording)]), &[]);
    let slider = probe["accessibility"].as_array().unwrap().iter().find(|n| n["role"] == "Slider" && n["label"] == app_shell::chrome::TIMELINE).expect("the timeline slider")["bounds"].clone();
    let b: Vec<f64> = slider.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let (from, to, y) = (b[0] + (b[2] - b[0]) * 0.2, b[0] + (b[2] - b[0]) * 0.6, (b[1] + b[3]) / 2.0);
    for (name, losing) in [("hidden", vec![json!("hide"), json!({ "up": { "x": to, "y": y } }), frames(1), json!("unhide")]), ("lost", vec![json!("device-lost"), json!({ "up": { "x": to, "y": y } }), frames(1)])] {
        let steps = script([opened(&recording), vec![json!({ "down": { "x": from, "y": y } }), frames(1), json!({ "move": { "x": to, "y": y } }), frames(1), json!({ "snapshot": run.path("scrubbing.json") })], losing, vec![frames(3)]]);
        let end = run.play(steps, &[]);
        assert_eq!(run.snapshot("scrubbing.json")["app"]["playback"]["state"], "scrubbing", "{name}: the drag scrubs");
        assert_ne!(end["app"]["playback"]["state"], "scrubbing", "{name}: the release on that turn ends the scrub: {:#}", end["app"]["playback"]);
        assert_eq!(end["app"]["input"]["state"], "idle", "{name}: nothing holds the pointer: {:#}", end["app"]["input"]);
    }
}

#[test]
fn a_gutter_press_cannot_release_onto_a_widget() {
    app_shell::install();
    let run = Run::unscaled("gutter-press");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording)]), &[]);
    let widgets = probe["dashboard"]["widgets"].as_array().unwrap();
    let rect = |w: &Value| -> Vec<f64> { w["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect() };
    let (a, b) = (rect(&widgets[0]), rect(&widgets[1]));
    let (gap, y) = (a[2] + 1.0, (a[1] + a[3]) / 2.0);
    let (bx, by) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let steps = script([opened(&recording), vec![json!({ "down": { "x": gap, "y": y } }), frames(1), json!({ "move": { "x": bx, "y": by } }), frames(1), json!({ "up": { "x": bx, "y": by } }), frames(1)]]);
    let end = run.play(steps, &[]);
    assert_eq!(end["presses"], json!([]), "the gutter press reached no widget: {:#}", end["presses"]);
    assert_eq!(end["releases"], json!([]), "and neither did its release over another widget: {:#}", end["releases"]);
}

#[test]
fn widget_release_reaches_the_placement_that_received_the_press() {
    app_shell::install();
    let run = Run::unscaled("capture");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording)]), &[]);
    let widgets = probe["dashboard"]["widgets"].as_array().unwrap();
    let centre = |w: &Value| {
        let r: Vec<f64> = w["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0, r[2])
    };
    let (ax, ay, aright) = centre(&widgets[0]);
    let (bx, by, _) = centre(&widgets[1]);
    let gap = aright + 1.0;
    let steps = script([opened(&recording), vec![
        json!({ "down": { "x": ax, "y": ay } }), frames(1), json!({ "down": { "x": bx, "y": by } }), frames(1), json!({ "up": { "x": bx, "y": by } }), frames(1),
        json!({ "down": { "x": ax, "y": ay } }), frames(1), json!({ "up": { "x": gap, "y": ay } }), frames(1),
    ]]);
    let end = run.play(steps, &[]);
    let a = widgets[0]["placement"].clone();
    assert_eq!(end["releases"], json!([a, a]), "both releases reach the widget that took the press, never the one under the pointer or nowhere");
}

#[test]
fn dashboard_delivery_while_in_settings_returns_to_idle() {
    app_shell::install();
    let run = Run::new("settings-idle");
    let recording = run.recording("campaign");
    let (first, _) = extent(&run.play(script([opened(&recording)]), &[]));
    let steps = script([opened(&recording), vec![
        app(json!({ "Playback": { "Seek": first + 30 } })), frames(1),
        app(json!({ "Go": { "Settings": "Folders" } })), frames(1), json!("settle"), frames(60),
        json!({ "draw": true }), frames(3),
        json!({ "snapshot": run.path("settled.json") }), frames(15),
    ]]);
    let end = run.play(steps, &[]);
    let settled = run.snapshot("settled.json");
    assert_eq!(end["frames"]["drawn"], settled["frames"]["drawn"], "the settings page settles once the seek's motion on the dashboard behind it ends: {:#}", end["frames"]);
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn user_sequence(seed: u64, recordings: &[String], files: &Path, length: usize) -> Vec<Value> {
    let mut random = Lcg(seed);
    let mut steps = vec![frames(1)];
    for _ in 0..length {
        let events: Vec<Value> = match random.below(19) {
            0 => vec![app(json!({ "Load": recordings[random.below(recordings.len() as u64) as usize] }))],
            1 => vec![app(json!({ "Campaign": [random.below(2), "Close"] }))],
            2 => vec![app(json!({ "Go": "Analytics" }))],
            3 => vec![app(json!({ "Go": { "Settings": "Appearance" } }))],
            4 => vec![app(json!({ "Pages": "AddPage" }))],
            5 => vec![app(json!({ "Pages": "Back" }))],
            6 => vec![app(json!({ "Pages": "Edit" }))],
            7 => vec![app(json!({ "Pages": if random.below(2) == 0 { "Done" } else { "Discard" } }))],
            8 => {
                let mut settings = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
                settings["appearance"]["scheme"] = json!(["Light", "Dark", "System"][random.below(3) as usize]);
                settings["appearance"]["contrast"] = json!(50 + random.below(51));
                vec![app(json!({ "Settings": settings }))]
            }
            9 => vec![app(json!({ "Playback": "Toggle" }))],
            10 => vec![app(json!({ "Playback": { "Seek": random.below(48) } }))],
            11 => vec![json!({ "resize": [(900 + random.below(800)) / 2, (600 + random.below(400)) / 2] })],
            12 => vec![json!({ "fail-jobs": 1 + random.below(2) })],
            13 => vec![json!({ "scramble": random.next() })],
            14 => vec![app(json!({ "Files": { "Start": { "ImportTheme": { "from": files.join("missing-theme.json") } } } }))],
            15 => {
                let (x, y) = (200 + random.below(900), 150 + random.below(500));
                vec![json!({ "down": { "x": x, "y": y } }), frames(1), json!({ "down": { "x": x + 40, "y": y, "button": "secondary" } }), frames(1), json!({ "up": { "x": x + 40, "y": y, "button": "secondary" } }), json!({ "up": { "x": x + 80, "y": y } })]
            }
            16 => if random.below(2) == 0 { vec![json!("device-lost")] } else { vec![json!("hide"), frames(2), json!("unhide")] },
            17 => vec![json!("hold-saves"), app(json!({ "Files": { "Start": { "ExportTheme": { "theme": named_theme("theme-p"), "to": files.join("export.json") } } } })), frames(1), app(json!({ "Files": "Cancel" })), json!("release-saves")],
            _ => {
                let mut settings = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
                settings["appearance"]["scheme"] = json!("Light");
                let mut moved = settings.clone();
                moved["folders"]["game"] = json!(format!("{}.game", recordings[0]));
                vec![json!("hold-files"), app(json!({ "Settings": settings })), frames(1), app(json!({ "Settings": moved })), frames(1), json!("release-files")]
            }
        };
        steps.extend(events);
        steps.push(frames(1 + random.below(3) as u32));
    }
    steps.push(app(json!({ "Campaign": [0, "Close"] })));
    steps.push(app(json!({ "Campaign": [1, "Close"] })));
    steps.push(json!("settle"));
    steps.push(frames(2));
    steps.push(json!("settle"));
    steps.push(frames(2));
    steps
}

#[test]
fn random_user_sequences_end_settled_with_every_document_as_the_app_holds_it() {
    app_shell::install();
    let run = Run::new("property");
    fixture::install(&run);
    let folder = run.dir.join("library");
    std::fs::create_dir_all(&folder).unwrap();
    let (a, b) = (folder.join("a.battleplan"), folder.join("b.battleplan"));
    synthetic_of(&a, b"campaign-alpha");
    synthetic_of(&b, b"campaign-bravo");
    let recordings = [a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned()];
    for seed in [3_u64, 17, 2024, 77_777] {
        let mut steps = user_sequence(seed, &recordings, &run.dir, 40);
        steps.push(frames(10));
        steps.push(json!("settle"));
        steps.push(json!({ "draw": true }));
        steps.push(frames(3));
        steps.push(json!("settle"));
        steps.push(frames(3));
        steps.push(json!({ "snapshot": run.path("settled.json") }));
        steps.push(frames(10));
        let out = run.attempt(Value::Array(steps), &run.dir.join("end.json"), &["--library", folder.to_str().unwrap(), "--size", "640x400", "--scale", "0.5"]);
        let said = said(&out);
        assert!(out.status.success() || said.trim_start_matches("battleplan: ").starts_with(app_shell::shell::NOT_SAVED), "seed {seed}: the run fails only by naming a last save that failed: {said}");
        let end = run.snapshot("end.json");
        assert!(run.dir.join("settled.json").exists(), "seed {seed}: the script ran to its end: exit {} leaving {:#} notices {:?}", end["exit"], end["app"]["leaving"], notices(&end));
        let settled = run.snapshot("settled.json");
        assert_eq!(end["app"]["awaiting"], json!([]), "seed {seed}: nothing is awaited: {:#}", end["app"]["awaiting"]);
        assert_eq!(end["resources"]["readers"], 0, "seed {seed}: no reader is alive");
        assert_eq!(settled["resources"]["inFlight"], 0, "seed {seed}: no job is in flight once settled");
        assert_eq!(end["resources"]["inFlight"], 0, "seed {seed}: no job is in flight");
        assert_eq!(end["files"]["queued"], 0, "seed {seed}: the lane is idle: {:#}", end["files"]);
        assert_eq!(end["frames"]["drawn"], settled["frames"]["drawn"], "seed {seed}: the app wants no frame once settled: {:#} bakes {:#} location {} notices {:?} page {} frames {:#}", end["frames"]["lastDrawnBecause"], end["dueFor"], end["app"]["location"], notices(&end), end["app"]["page"]["state"], end["app"]["page"]["widgets"].as_array().map(|w| w.iter().map(|w| w["undo_seconds"].clone()).collect::<Vec<_>>()).unwrap_or_default().len());
        let disk = |name: &str| std::fs::read(config(&run).join(name)).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()).map(|stored| stored["document"].clone());
        if let Some(written) = disk("settings.json") {
            let written: app_state::settings::Settings = serde_json::from_value(written).unwrap();
            let held: app_state::settings::Settings = serde_json::from_value(end["documents"]["settings"].clone()).unwrap();
            assert_eq!(written.folders.recordings, None, "seed {seed}: a folder given for the session is never saved");
            let failed = end["app"]["writes"]["settings"]["state"] == "failed";
            assert!(written == held || failed, "seed {seed}: the settings on disk are the app's, or the failed write says so: disk {:?} app {:?} write {:#}", written.folders, held.folders, end["app"]["writes"]["settings"]);
        }
        if let Some(written) = disk("pages.json") {
            let written: app_state::layout::PagesDocument = serde_json::from_value(written).unwrap();
            let held: app_state::layout::PagesDocument = serde_json::from_value(end["documents"]["layouts"].clone()).unwrap();
            let failed = end["app"]["writes"]["layouts"]["state"] == "failed";
            assert!(written == held || failed, "seed {seed}: the pages on disk are the app's, or the failed write says so: {:#}", end["app"]["writes"]);
        }
    }
}

#[test]
fn in_edit_mode_the_wheel_over_a_widget_scrolls_the_page() {
    app_shell::install();
    let run = Run::unscaled("edit-wheel");
    let recording = run.recording("campaign");
    pages_file(&run, &fixture::stacked());
    let edit = vec![opened(&recording), vec![json!({ "press": app_shell::arrange::EDIT }), frames(3)]];
    let before = run.play(script(edit.clone()), &[]);
    let top = |snapshot: &Value| widget(snapshot, 1)["shown"][1].as_f64().unwrap();
    let shown: Vec<f64> = widget(&before, 1)["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let (x, y) = ((shown[0] + shown[2]) / 2.0, (shown[1] + shown[3]) / 2.0);
    let after = run.play(script(edit.into_iter().chain([vec![json!({ "move": { "x": x, "y": y } }), frames(1), json!({ "wheel": { "x": x, "y": y, "dy": -240 } }), frames(10)]])), &[]);
    assert!(top(&after) < top(&before), "the wheel over a card scrolls the page in edit mode: {} then {}", top(&before), top(&after));
}

#[test]
fn a_widget_held_at_the_bottom_edge_scrolls_the_page_and_stays_under_the_pointer() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::unscaled("drag-edge");
    let recording = run.recording("campaign");
    pages_file(&run, &fixture::stacked());
    let edit = vec![opened(&recording), vec![json!({ "press": EDIT }), frames(3)]];
    let probe = run.play(script(edit.clone()), &[]);
    let first = &probe["dashboard"]["widgets"].as_array().unwrap()[0];
    let placement = first["placement"].as_u64().unwrap();
    let grip: Vec<f64> = find(&probe, &format!("{MOVE} “{}”", first["name"].as_str().unwrap())).expect("the grip is on screen")["bounds"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let (gx, gy) = ((grip[0] + grip[2]) / 2.0, (grip[1] + grip[3]) / 2.0);
    let bottom = 800.0 - 8.0;
    let mut steps = vec![json!({ "down": { "x": gx, "y": gy } }), frames(1)];
    for part in 1..=6 {
        steps.extend([json!({ "move": { "x": gx, "y": gy + (bottom - gy) * f64::from(part) / 6.0 } }), frames(1)]);
    }
    steps.extend([json!({ "snapshot": run.path("arrived.json") }), frames(40), json!({ "snapshot": run.path("held.json") })]);
    run.play(script(edit.into_iter().chain([steps])), &[]);
    let top = |snapshot: &Value, at: u64| widget(snapshot, at)["shown"][1].as_f64().unwrap();
    let other = probe["dashboard"]["widgets"].as_array().unwrap()[1]["placement"].as_u64().unwrap();
    let (arrived, held) = (run.snapshot("arrived.json"), run.snapshot("held.json"));
    assert!(top(&held, other) < top(&arrived, other) - 50.0, "holding a widget at the bottom edge scrolls the page: {} then {}", top(&arrived, other), top(&held, other));
    assert!((top(&held, placement) - top(&arrived, placement)).abs() <= 1.0, "and the held widget stays under the pointer: {} then {}", top(&arrived, placement), top(&held, placement));
}

#[test]
fn a_widget_drags_to_a_cell_and_resizes_by_its_corner_with_one_change_each_and_escape_cancels() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::unscaled("drag");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording), vec![json!({ "press": EDIT }), frames(3)]]), &[]);
    let first = &probe["dashboard"]["widgets"].as_array().unwrap()[0];
    let placement = first["placement"].as_u64().unwrap();
    let title = first["name"].as_str().unwrap().to_owned();
    let bounds = |label: &str| -> Vec<f64> { find(&probe, label).unwrap_or_else(|| panic!("{label} is on screen"))["bounds"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect() };
    let body = bounds(&format!("{MOVE_OR_RESIZE} “{title}”"));
    let grip = bounds(&format!("{MOVE} “{title}”"));
    let corner = bounds(&format!("{RESIZE} “{title}”"));
    let (bx, by) = ((grip[0] + grip[2]) / 2.0, (grip[1] + grip[3]) / 2.0);
    let (cx, cy) = ((corner[0] + corner[2]) / 2.0, (corner[1] + corner[3]) / 2.0);
    let across = body[2] - body[0];
    let drag = |from: (f64, f64), to: (f64, f64), cancel: bool| {
        let mut steps = vec![json!({ "down": { "x": from.0, "y": from.1 } }), frames(1)];
        for part in 1..=4 {
            let t = f64::from(part) / 4.0;
            steps.extend([json!({ "move": { "x": from.0 + (to.0 - from.0) * t, "y": from.1 + (to.1 - from.1) * t } }), frames(1)]);
        }
        if cancel {
            steps.extend([json!({ "key": { "name": "Escape" } }), frames(1)]);
        } else {
            steps.extend([frames(30), json!({ "snapshot": run.path("held.json") })]);
        }
        steps.extend([json!({ "up": { "x": to.0, "y": to.1 } }), frames(30), json!({ "snapshot": run.path("settled.json") }), frames(10)]);
        steps
    };
    let cell = |snapshot: &Value| entry(snapshot, placement)["cell"].clone();
    let sent = |snapshot: &Value| snapshot["pagesSent"].as_array().unwrap().iter().filter(|e| e.as_str().unwrap().starts_with("Move") || e.as_str().unwrap().starts_with("Resize")).count();
    let edit = vec![opened(&recording), vec![json!({ "press": EDIT }), frames(3)]];
    let cancelled = run.play(script(edit.clone().into_iter().chain([drag((bx, by), (bx + across, by), true)])), &[]);
    assert_eq!(sent(&cancelled), 0, "Escape cancels the drag and nothing is sent: {:#}", cancelled["pagesSent"]);
    assert_eq!(cell(&cancelled), cell(&probe));
    let moved = run.play(script(edit.clone().into_iter().chain([drag((bx, by), (bx + across, by), false), vec![json!({ "shot": run.path("dropped.png") })]])), &[]);
    let rect = |snapshot: &Value| -> Vec<f64> { widget(snapshot, placement)["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect() };
    let (start, held) = (rect(&probe), rect(&run.snapshot("held.json")));
    assert!((held[0] - (start[0] + across)).abs() <= 1.0 && (held[1] - start[1]).abs() <= 1.0, "the held widget follows the pointer, not the grid: from {start:?} it is at {held:?}");
    assert_eq!(rect(&run.snapshot("settled.json")), rect(&moved), "after the drop the widget glides into its cell and stays there");
    assert_eq!(sent(&moved), 1, "a drop sends one change, not one per cell crossed: {:#}", moved["pagesSent"]);
    assert!(cell_of(&cell(&moved)).x > cell_of(&cell(&probe)).x, "the widget moved right: {} then {}", cell(&probe), cell(&moved));
    let resized = run.play(script(edit.into_iter().chain([drag((cx, cy), (cx + across / 2.0, cy + across / 2.0), false)])), &[]);
    let held = rect(&run.snapshot("held.json"));
    assert!((held[2] - (start[2] + across / 2.0)).abs() <= 1.0 && (held[3] - (start[3] + across / 2.0)).abs() <= 1.0, "the resizing widget's corner follows the pointer: from {start:?} it is {held:?}");
    assert_eq!(rect(&run.snapshot("settled.json")), rect(&resized), "after the drop the widget settles on the size that is saved");
    assert_eq!(sent(&resized), 1, "{:#}", resized["pagesSent"]);
    let (before, after) = (cell(&probe), cell(&resized));
    assert!(cell_of(&after).w > cell_of(&before).w && cell_of(&after).h > cell_of(&before).h, "the corner made it wider and taller: {before} then {after}");
}

#[test]
fn dragging_by_the_title_swaps_matching_widgets_and_undo_restores_the_row() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::unscaled("edit-swap");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let edit = vec![opened(&recording), vec![json!({ "press": EDIT }), frames(18)]];
    let probe = run.play(script(edit.clone()), &[]);
    let bounds = |id| {
        let name = widget(&probe, id)["name"].as_str().unwrap();
        rect(find(&probe, &format!("{MOVE_OR_RESIZE} “{name}”")).unwrap()).unwrap()
    };
    let [left, top, ..] = bounds(1);
    let x = left + 90.0;
    let y = top + 22.0;
    let pitch = bounds(2)[0] - left;
    let half = (pitch / 2.0).floor();
    let moved = run.play(script(edit.into_iter().chain([vec![
        json!({ "down": { "x": x, "y": y } }), frames(1),
        json!({ "move": { "x": x + half, "y": y } }), frames(18),
        json!({ "move": { "x": x + half + 1.0, "y": y } }), frames(18), json!({ "snapshot": run.path("threshold.json") }),
        json!({ "move": { "x": x + pitch, "y": y } }), frames(18),
        json!({ "up": { "x": x + pitch, "y": y } }), frames(18), json!({ "snapshot": run.path("swap.json") }),
        json!({ "key": { "name": "Z", "ctrl": true } }), frames(18), json!({ "snapshot": run.path("undo.json") }),
        json!({ "key": { "name": "Z", "ctrl": true, "shift": true } }), frames(18),
    ]])), &[]);
    let threshold = run.snapshot("threshold.json");
    assert_eq!(widget(&threshold, 2)["shown"], widget(&probe, 2)["shown"], "one pixel at the midpoint does not change slots");
    assert_eq!(entry(&moved, 1)["cell"], entry(&probe, 2)["cell"]);
    assert_eq!(entry(&moved, 2)["cell"], entry(&probe, 1)["cell"]);
    assert_eq!(entry(&moved, 4)["cell"], entry(&probe, 4)["cell"], "the row below stays put");
    assert_eq!(run.snapshot("swap.json")["app"]["page"], moved["app"]["page"]);
    assert_eq!(run.snapshot("undo.json")["app"]["page"], probe["app"]["page"]);
}

#[test]
fn the_entire_widget_header_drags_and_its_buttons_still_take_clicks() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::unscaled("edit-header");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let edit = vec![opened(&recording), vec![json!({ "press": EDIT }), frames(18)]];
    let probe = run.play(script(edit.clone()), &[]);
    let title = widget(&probe, 1)["name"].as_str().unwrap();
    let (x, y) = centre(&probe, &format!("Configure {title}"));
    let [left, top, right, _] = rect(find(&probe, &format!("{MOVE_OR_RESIZE} “{title}”")).unwrap()).unwrap();
    let pitch = entry(&probe, 2)["rect"]["x"].as_f64().unwrap() - entry(&probe, 1)["rect"]["x"].as_f64().unwrap();
    let drag = |x: f64, y: f64, dx: f64| vec![
        json!({ "down": { "x": x, "y": y } }), frames(1),
        json!({ "move": { "x": x + dx, "y": y } }), frames(2),
        json!({ "up": { "x": x + dx, "y": y } }), frames(18),
    ];
    let clicked = run.play(script(edit.into_iter().chain([
        drag(x, y, pitch), vec![json!({ "snapshot": run.path("from-button.json") })],
        drag(right + pitch - 3.0, top + 3.0, -pitch), vec![json!({ "snapshot": run.path("from-edge.json") })],
        drag(left + 30.0, top + 80.0, pitch), vec![json!({ "click": { "x": x, "y": y } }), frames(18)],
    ])), &[]);
    let moved = run.snapshot("from-button.json");
    assert_eq!(entry(&moved, 1)["cell"], entry(&probe, 2)["cell"]);
    assert!(moved["popover"].is_null());
    assert_eq!(entry(&run.snapshot("from-edge.json"), 1)["cell"], entry(&probe, 1)["cell"]);
    assert_eq!(entry(&clicked, 1)["cell"], entry(&probe, 1)["cell"], "dragging the body leaves the widget in place");
    assert_eq!(entry(&clicked, 1)["popover"], "Settings");
}

#[test]
fn editing_a_wrapped_page_keeps_the_visible_grid_and_respects_the_resize_minimum() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::unscaled("edit-wrapped");
    let recording = run.recording("campaign");
    let mut doc = fixture::document();
    let widgets = &mut doc.pages[0].layout_mut().placements;
    widgets.truncate(5);
    widgets[3].cell.w = app_state::layout::Share::new(2, 3);
    widgets[4].cell = fixture::cell(5);
    pages_file(&run, &doc);
    let probe = run.play(script([opened(&recording), vec![json!({ "snapshot": run.path("wide.json") }), json!({ "resize": [820, 680] }), frames(20)]]), &[]);
    let wide = run.snapshot("wide.json");
    let name = widget(&probe, 1)["name"].as_str().unwrap();
    let pitch = entry(&probe, 2)["rect"]["x"].as_f64().unwrap() - entry(&probe, 1)["rect"]["x"].as_f64().unwrap();
    let end = run.play(script([opened(&recording), vec![
        json!({ "resize": [820, 1200] }), frames(20), json!({ "press": EDIT }), frames(20),
        app(json!({ "Pages": { "Move": [2, "1/2", 8] } })), frames(18),
        json!({ "snapshot": run.path("edit.json") }),
        json!({ "down-on": format!("{RESIZE} “{name}”") }), frames(1),
        json!({ "move-by": { "dx": 0, "dy": 32 } }), frames(18), json!({ "snapshot": run.path("preview.json") }),
        json!("up-here"), frames(18), json!({ "snapshot": run.path("resized.json") }),
        json!({ "key": { "name": "Z", "ctrl": true } }), frames(18),
        json!({ "down-on": format!("{MOVE} “{name}”") }), frames(1),
        json!({ "move-by": { "dx": pitch, "dy": 0 } }), frames(15), json!("up-here"), frames(18),
        json!({ "press": DONE }), frames(18), json!("settle"), json!({ "snapshot": run.path("swapped.json") }),
        json!({ "resize": [1280, 800] }), frames(20), json!({ "snapshot": run.path("restored.json") }),
        json!({ "resize": [820, 680] }), frames(20), json!({ "press": EDIT }), frames(20),
        json!({ "down-on": format!("{RESIZE} “{name}”") }), frames(1),
        json!({ "move-by": { "dx": -300, "dy": -180 } }), frames(15), json!({ "snapshot": run.path("held.json") }),
        json!("up-here"), frames(18), json!({ "snapshot": run.path("dropped.json") }),
        json!({ "press": DONE }), frames(18), json!("settle"),
    ]]), &[]);
    let edit = run.snapshot("edit.json");
    let dropped = run.snapshot("dropped.json");
    assert_eq!(edit["app"]["page"]["widgets"], probe["app"]["page"]["widgets"]);
    assert_eq!(edit["app"]["page"]["unsaved"], false, "a drop compacted back to its original slot leaves the desktop grid clean");
    let preview = run.snapshot("preview.json");
    let resized = run.snapshot("resized.json");
    assert_eq!(entry(&resized, 1)["cell"]["h"], 9);
    for id in 1..=5 {
        assert_eq!(widget(&preview, id)["shown"], widget(&resized, id)["shown"], "widget {id} stays at its preview position on release");
    }
    let swapped = run.snapshot("swapped.json");
    let restored = run.snapshot("restored.json");
    for (id, slot) in [(1, 2), (2, 1), (3, 3), (4, 4)] {
        assert_eq!(entry(&swapped, id)["cell"], entry(&probe, slot)["cell"]);
        assert_eq!(entry(&restored, id)["cell"], entry(&wide, slot)["cell"], "a swap in a narrow window preserves the desktop grid");
    }
    assert_eq!(widget(&run.snapshot("held.json"), 1)["shown"], widget(&dropped, 1)["shown"], "the live minimum is a valid drop size");
    assert_eq!(dropped["app"]["page"]["widgets"], end["app"]["page"]["widgets"]);
}

#[test]
fn the_first_widget_and_its_settings_actions_have_a_complete_focus_ring() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::new("widget-focus-ring");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording)]), &[]);
    let name = widget(&probe, 1)["name"].as_str().unwrap();
    let label = format!("{MOVE_OR_RESIZE} “{name}”");
    let settings = run.play(script([opened(&recording), vec![
        json!({ "press": EDIT }), frames(16), json!({ "press": label }), frames(3),
        json!({ "snapshot": run.path("focused.json") }), json!({ "shot": run.path("card.png") }),
        json!({ "key": { "name": "Delete" } }), frames(20), json!({ "shot": run.path("action.png") }),
    ]]), &[]);
    let check_top = |picture: &str, snapshot: &Value, label: &str| {
        let [left, top, right, _] = pixel_bounds(snapshot, find(snapshot, label).unwrap());
        let shot = app_capture::Shot::read_png(&run.dir.join(picture)).unwrap();
        let x = left.midpoint(right) as u32;
        let accent = (top as u32 - 6..top as u32).any(|y| {
            let i = ((y * shot.width + x) * 4) as usize;
            shot.rgba[i + 2].saturating_sub(shot.rgba[i]) > 80
        });
        assert!(accent, "the top of the focus ring is visible above {label}");
    };
    check_top("card.png", &run.snapshot("focused.json"), &label);
    check_top("action.png", &settings, REMOVE);
}

#[test]
fn a_title_typed_in_the_popover_over_several_frames_takes() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::new("title-frames");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording)]), &[]);
    let placement = probe["app"]["page"]["widgets"][0]["placement"].as_u64().unwrap();
    let steps = script([opened(&recording), vec![
        app(json!({ "Frames": { "Open": [placement, "Settings"] } })), frames(2),
        json!({ "press": TITLE }), frames(2), json!({ "text": "My " }), frames(3), json!({ "text": "armies" }), frames(3), json!({ "key": { "name": "Enter" } }), frames(2),
    ]]);
    let end = run.play(steps, &[]);
    assert_eq!(entry(&end, placement)["title"], "My armies", "{:#}", entry(&end, placement));
}

#[test]
fn settings_presses_during_edit_mode_reach_the_settings_page() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::new("edit-nav");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording)]), &[]);
    let title = probe["dashboard"]["widgets"][0]["name"].as_str().unwrap().to_owned();
    let cancel = vec![json!({ "down-on": format!("{MOVE} “{title}”") }), frames(1), json!({ "move-by": { "dx": 120.0, "dy": 40.0 } }), frames(1), json!({ "move-by": { "dx": 120.0, "dy": 40.0 } }), frames(1), json!({ "key": { "name": "Escape" } }), frames(1), json!("up-here"), frames(2)];
    let steps = script([opened(&recording), vec![json!({ "press": EDIT }), frames(3)], cancel, vec![json!({ "press": "Settings" }), frames(2), json!({ "press": "Appearance" }), frames(2), json!({ "press": LIGHT }), frames(2)]]);
    let end = run.play(steps, &[]);
    assert_eq!(end["app"]["location"], json!({ "Settings": "Appearance" }), "{:?}", notices(&end));
    assert_eq!(end["app"]["settings"]["appearance"]["scheme"], "Light");
}

fn rect(node: &Value) -> Option<[f64; 4]> {
    let b = node["bounds"].as_array()?;
    Some([b[0].as_f64()?, b[1].as_f64()?, b[2].as_f64()?, b[3].as_f64()?])
}

fn pixel_bounds(snapshot: &Value, node: &Value) -> [f64; 4] {
    let percent = snapshot["app"]["settings"]["map"]["interface_scale"].as_u64().unwrap();
    let scale = f64::from(app_state::settings::interface_zoom(u16::try_from(percent).unwrap()));
    rect(node).unwrap().map(|point| point * scale)
}

fn overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

#[test]
fn notices_wait_behind_a_top_bar_icon_and_list_in_its_popover() {
    app_shell::install();
    let run = Run::new("notices-place");
    let recording = run.recording("campaign");
    std::fs::write(config(&run).join("pages.json"), br#"{"version":99,"document":{}}"#).unwrap();
    std::fs::create_dir_all(config(&run).join("settings.json")).unwrap();
    let steps = script([
        vec![frames(1), light(), frames(1), json!("settle"), frames(1)],
        opened(&recording),
        vec![frames(5), json!({ "snapshot": run.path("closed.json") }), json!({ "press": app_shell::chrome::NOTICES }), frames(5)],
    ]);
    let end = play_failing_save(&run, steps, &[]);
    let closed = run.snapshot("closed.json");
    let texts = notices(&end);
    assert!(texts.len() + usize::from(end["app"]["writes"]["settings"]["state"] == "failed") >= 3, "three notices are shown: {texts:?}");
    let titles = [app_base::notices::SETTINGS_NOT_RESTORED, app_base::notices::PAGES_NOT_RESTORED, app_shell::chrome::SETTINGS_NOT_SAVED];
    let named = |snapshot: &Value, among: &[&str]| snapshot["accessibility"].as_array().unwrap().iter().filter(|n| n["label"].as_str().is_some_and(|l| among.contains(&l))).count();
    let shown = |snapshot: &Value| named(snapshot, &titles);
    assert_eq!(named(&closed, &titles[..2]), 0, "closed, no notice is drawn over the page");
    let failed = usize::from(closed["app"]["writes"]["settings"]["state"] == "failed");
    assert_eq!(named(&closed, &titles[2..]), failed, "a failed save alone stays in view, on its card, while the save stands failed");
    let icon = pixel_bounds(&closed, find(&closed, app_shell::chrome::NOTICES).expect("the notices icon is in the top bar"));
    let frames: Vec<[f64; 4]> = closed["dashboard"]["widgets"].as_array().unwrap().iter().filter(|w| w["hidden"] == false).map(|w| {
        let r: Vec<f64> = w["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        [r[0], r[1], r[2], r[3]]
    }).collect();
    assert!(!frames.is_empty());
    for frame in &frames {
        assert!(!overlap(icon, *frame) && icon[3] <= frame[1], "the icon {icon:?} sits in the bar above every widget {frame:?}");
    }
    assert!(shown(&end) >= 3, "opened, the popover lists every notice: {texts:?}");
}

#[test]
fn in_edit_mode_a_card_is_one_named_node_with_a_grip_in_its_header_and_a_corner_and_nothing_covers_its_rows() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::unscaled("edit-chrome");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let end = run.play(script([opened(&recording), vec![json!({ "press": EDIT }), frames(3), json!({ "shot": run.path("edit.png") })]]), &[]);
    let tree = end["accessibility"].as_array().unwrap();
    assert!(!tree.iter().any(|n| n["label"].as_str().is_some_and(|l| l.starts_with(REMOVE))), "no Remove button covers a widget; removing is in the settings popover");
    let shown: Vec<&Value> = end["dashboard"]["widgets"].as_array().unwrap().iter().filter(|w| w["hidden"] == false).collect();
    assert!(!shown.is_empty());
    let header_height = f64::from(scene_style::FamilyStyles::at(scene_style::Scale::ONE).frame.header_height);
    for widget in shown {
        let r: Vec<f64> = widget["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        let name = widget["name"].as_str().unwrap();
        let named = |label: String| tree.iter().find(|n| n["label"].as_str() == Some(&label)).unwrap_or_else(|| panic!("{label} is in the tree"));
        let cell = &entry(&end, widget["placement"].as_u64().unwrap())["cell"];
        let card = named(format!("{MOVE_OR_RESIZE} “{name}”"));
        let value = placed_at(cell_of(cell));
        assert_eq!((card["role"].as_str(), card["value"].as_str()), (Some("Button"), Some(value.as_str())), "{name}");
        let grip = rect(named(format!("{MOVE} “{name}”"))).unwrap();
        assert_eq!(grip, [r[0], r[1], r[2], r[1] + header_height], "the whole header moves {name}");
        let corner = named(format!("{RESIZE} “{name}”"));
        let c = rect(corner).unwrap();
        assert!(c[2] >= r[2] - 1.0 && c[3] >= r[3] - 1.0, "the resize corner sits at {name}'s bottom right: {c:?} in {r:?}");
        for handle in [named(format!("{MOVE} “{name}”")), corner] {
            let actions: Vec<&str> = handle["actions"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
            assert!(actions.contains(&"Increment") && actions.contains(&"Decrement"), "{actions:?}");
        }
        for control in tree.iter().filter(|n| n["role"] == "Button" && !n["label"].as_str().is_some_and(|l| l.starts_with(MOVE_OR_RESIZE) || l.starts_with(RESIZE))).filter_map(rect) {
            let inside_body = control[1] > r[1] + header_height && control[3] < r[3] - 16.0 && control[0] > r[0] && control[2] < r[2];
            assert!(!inside_body, "no control sits over {name}'s rows: {control:?}");
        }
    }
}

#[test]
fn a_focused_card_moves_by_arrow_resizes_by_shift_arrow_and_says_each_change_and_each_refusal() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::new("edit-keys");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording)]), &[]);
    let widget = probe["dashboard"]["widgets"].as_array().unwrap().iter().find(|w| !cell_of(&entry(&probe, w["placement"].as_u64().unwrap())["cell"]).x.is_zero()).unwrap().clone();
    let placement = widget["placement"].as_u64().unwrap();
    let title = widget["name"].as_str().unwrap().to_owned();
    let key = |name: &str, shift: bool| json!({ "key": { "name": name, "shift": shift } });
    let steps = script([
        opened(&recording),
        vec![json!({ "press": EDIT }), frames(2), json!({ "press": format!("{MOVE_OR_RESIZE} “{title}”") }), frames(2)],
        vec![key("ArrowLeft", false), frames(2), json!({ "snapshot": run.path("left.json") })],
        vec![key("ArrowDown", true), frames(2), json!({ "snapshot": run.path("taller.json") })],
        vec![key("Home", false), frames(2), key("Home", false), frames(2), json!({ "snapshot": run.path("edge.json") })],
    ]);
    run.play(steps, &[]);
    let cell = |snapshot: &Value| cell_of(&entry(snapshot, placement)["cell"]);
    let said = |snapshot: &Value| snapshot["accessibility"].as_array().unwrap().iter().filter(|n| n["role"] == "Status").filter_map(|n| n["label"].as_str().map(str::to_owned)).collect::<Vec<_>>();
    let (left, taller, edge) = (run.snapshot("left.json"), run.snapshot("taller.json"), run.snapshot("edge.json"));
    assert!(cell(&left).x < cell(&probe).x, "Arrow moves to the next stop left: {:?} then {:?}", cell(&probe), cell(&left));
    assert!(said(&left).contains(&moved_to(cell(&left))), "the move is said: {:?}", said(&left));
    assert_eq!(cell(&taller).h, cell(&left).h + 1, "Shift+Arrow resizes one row");
    assert!(said(&taller).contains(&now_sized(cell(&taller))), "the new size is said: {:?}", said(&taller));
    assert_eq!(cell(&edge).x, app_state::layout::Share::ZERO, "Home moves to the left edge");
    assert!(said(&edge).contains(&format!("“{title}” is at the left edge")), "a refused step is said, not silent: {:?}", said(&edge));
}

const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn theme_file(name: &str, dark_canvas: &str) -> Value {
    json!({ "name": name, "themeInputs": {
        "dark": { "mode": "dark", "canvas": dark_canvas, "accent": "#346bf1", "glow": "#346bf1" },
        "light": { "mode": "light", "canvas": "#fcfcfc", "accent": "#1b4ed8", "glow": "#1b4ed8" },
    } })
}

fn start(job: Value) -> Value {
    app(json!({ "Files": { "Start": job } }))
}

#[test]
fn themes_import_export_and_images_store_with_every_failure_named() {
    app_shell::install();
    let run = Run::new("themes");
    let good = run.dir.join("dusk.json");
    std::fs::write(&good, serde_json::to_vec(&theme_file("Dusk", "#08090b")).unwrap()).unwrap();
    let wrong = run.dir.join("wrong.json");
    std::fs::write(&wrong, br#"{"colours": []}"#).unwrap();
    let image = run.dir.join("backdrop.png");
    std::fs::write(&image, PNG_1X1).unwrap();
    let not_image = run.dir.join("not.png");
    std::fs::write(&not_image, b"not a picture").unwrap();
    let library = run.dir.join("library");
    std::fs::create_dir_all(&library).unwrap();
    let refused = library.join("export.battleplan");
    let exported = run.dir.join("out.json");
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let step = |job: Value, name: &str| vec![frames(1), start(job), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path(name) }), app(json!({ "Files": "Dismiss" })), frames(1)];
    let end = run.play(script([
        step(json!({ "ImportTheme": { "from": path(&run.dir.join("missing.json")) } }), "missing.json"),
        step(json!({ "ImportTheme": { "from": path(&wrong) } }), "wrong.json"),
        step(json!({ "ImportTheme": { "from": path(&good) } }), "imported.json"),
        vec![app(json!({ "Theme": "Save" })), frames(1), json!("settle"), frames(1)],
        step(json!({ "StoreImage": { "from": path(&not_image), "use_for": "Backdrop" } }), "not-image.json"),
        step(json!({ "StoreImage": { "from": path(&image), "use_for": "Backdrop" } }), "stored.json"),
    ]), &["--library", library.to_str().unwrap()]);
    let failed = |name: &str| run.snapshot(name)["fileFailure"].as_str().unwrap_or("").to_owned();
    assert!(failed("missing.json").contains("Couldn’t read"), "{}", failed("missing.json"));
    assert!(failed("wrong.json").contains(app_shell::theme_file::NOT_A_THEME), "{}", failed("wrong.json"));
    assert!(failed("not-image.json").contains(app_shell::theme_file::NOT_A_PNG), "{}", failed("not-image.json"));
    let themes = end["documents"]["settings"]["themes"].as_array().unwrap().clone();
    let imported = run.snapshot("imported.json");
    let theme = themes.iter().find(|t| t["name"] == "Dusk").unwrap_or_else(|| panic!("the imported theme is the user's: editor {} files {} failure {} notices {:?} themes {themes:?}", imported["app"]["theme_editor"], imported["app"]["files"], imported["fileFailure"], notices(&end))).clone();
    assert_eq!(theme["dark"]["canvas"], "#08090b");
    assert_eq!(failed("stored.json"), "", "an image chosen with no theme open is stored");
    let kept = &end["documents"]["settings"]["backdrops"];
    assert_eq!(kept[0]["label"], image.file_stem().unwrap().to_string_lossy().as_ref(), "and kept in the backdrop images, unused: {kept}");
    let export = |to: &Path, name: &str| step(json!({ "ExportTheme": { "theme": theme, "to": path(to) } }), name);
    run.play(script([export(&refused, "refused.json"), export(&exported, "exported.json")]), &["--library", library.to_str().unwrap()]);
    assert!(failed("refused.json").contains(app_shell::io::RECORDING_DESTINATION), "{}", failed("refused.json"));
    assert!(!refused.exists());
    let back: Value = serde_json::from_slice(&std::fs::read(&exported).unwrap()).unwrap();
    assert_eq!((back["format"].as_str(), back["dark"]["canvas"].as_str()), (Some(app_shell::theme_file::FORMAT), Some("#08090b")), "the export is a versioned theme file: {back:#}");
}

#[test]
fn an_unreadable_theme_imports_previews_and_saves_as_it_was_set() {
    app_shell::install();
    use app_shell::theme_editor::{ACCENT, COLOUR_BLIND_SAFE_LABEL, CREATE_THEME, HEX, INSPECT};
    let run = Run::new("theme-unreadable");
    let glaring = run.dir.join("glaring.json");
    std::fs::write(&glaring, serde_json::to_vec(&theme_file("Glaring", "#ffffff")).unwrap()).unwrap();
    let mut draft = serde_json::to_value(app_state::look::built_in_theme(app_state::look::reference())).unwrap();
    draft["id"] = json!("theme-9");
    draft["name"] = json!("Draft");
    draft["dark"]["series"] = json!({ "0": "#101820", "1": "#101820" });
    draft["dark"]["colours"] = json!({ "text-primary": draft["dark"]["canvas"], "accent": "rgba(16,24,32,0.25)", "table-hover": "#445566" });
    let create = || vec![json!({ "press": CREATE_THEME }), frames(2), json!("settle"), frames(2)];
    let end = run.play(script([
        vec![frames(1), start(json!({ "ImportTheme": { "from": glaring.to_string_lossy() } })), frames(1), json!("settle"), json!({ "until": { "label": INSPECT, "frames": 120 } }), frames(2), json!({ "snapshot": run.path("glaring.json.seen") })],
        create(),
        vec![app(json!({ "Go": { "Settings": "Appearance" } })), app(json!({ "Theme": { "Begin": { "base": null, "draft": draft, "half": "Dark" } } })), json!({ "until": { "label": INSPECT, "frames": 120 } }), frames(2), json!({ "snapshot": run.path("draft.json") })],
        vec![json!({ "press": format!("{ACCENT} {HEX}") }), frames(2), json!({ "key": { "name": "A", "ctrl": true } }), json!({ "text": "rgba(17,34,51,0.25)" }), json!({ "key": { "name": "Enter" } }), frames(2), json!("settle"), frames(2)],
        create(),
    ]), &[]);
    let (glaring, draft) = (run.snapshot("glaring.json.seen"), run.snapshot("draft.json"));
    assert_eq!(glaring["fileFailure"].as_str().unwrap_or(""), "", "a dark theme on a white canvas is imported");
    assert_eq!(draft["themeInUse"]["id"], "theme-9", "the page behind the editor uses the draft, though it names a colour older versions drew");
    for seen in [&glaring, &draft, &end] {
        assert_eq!(notices(seen), Vec::<String>::new(), "nothing is said against it");
    }
    let ticked = |seen: &Value| seen["accessibility"].as_array().unwrap().iter().any(|n| [&n["value"], &n["label"]].iter().any(|t| t.as_str() == Some(COLOUR_BLIND_SAFE_LABEL)));
    assert!(ticked(&glaring) && !ticked(&draft), "the tick shows only while neighbouring chart colours are apart");
    let themes = end["documents"]["settings"]["themes"].as_array().unwrap();
    let saved = |name: &str| themes.iter().find(|theme| theme["name"] == name).unwrap_or_else(|| panic!("{name} is saved: {themes:?}"));
    assert_eq!(saved("Glaring")["dark"]["canvas"], "#ffffff");
    assert_eq!((&saved("Draft")["dark"]["accent"], &saved("Draft")["dark"]["series"]["1"]), (&json!("#112233"), &json!("#101820")), "the accent has no opacity to keep");
}

#[test]
fn every_theme_a_user_can_set_is_drawn_in_its_own_colours_glass_and_opacity() {
    app_shell::install();
    use app_state::settings::{ChartMotion, Half};
    use scene_style::{ColourRole, FloatingSurface, Mode};
    let sheer = |hex: &str| app_state::look::colour_text(scene_style::Colour::new(scene_style::Srgb8::from_hex(hex).unwrap(), 0.125));
    let greys = ["#000000", "#ffffff", "#777777", "#767676", "#ff0000", "#00ff00"];
    for (mode, half) in [(Mode::Dark, Half::Dark), (Mode::Light, Half::Light)] {
        for (at, canvas) in greys.into_iter().enumerate() {
            for accent in greys {
                for contrast in [*app_state::look::CONTRAST.start(), *app_state::look::CONTRAST.end()] {
                    let mut theme = app_state::look::built_in_theme(app_state::look::reference());
                    theme.style.glass = *app_state::look::GLASS.start();
                    theme.style.opacity = FloatingSurface::ALL.into_iter().fold(theme.style.opacity, |opacity, kind| opacity.with(kind, *scene_style::Appearance::OPACITY.start()));
                    let values = theme.half_mut(half).unwrap();
                    (values.canvas, values.accent, values.glow, values.contrast) = (canvas.into(), accent.into(), accent.into(), contrast);
                    if at % 2 == 1 {
                        values.series = (0..4).map(|slot| (slot, canvas.to_owned())).collect();
                        values.colours = [("text-primary", canvas.to_owned()), ("accent", sheer(accent)), ("surface-canvas", sheer(canvas))].map(|(name, colour)| (name.to_owned(), colour)).into();
                    }
                    let what = format!("{mode:?} canvas {canvas} accent {accent} contrast {contrast}");
                    let drawn = app_state::look::derive(&theme, mode, ChartMotion::Smooth).unwrap_or_else(|why| panic!("{what}: {why}"));
                    let styled = app_shell::style::styled(&drawn, 1.0).unwrap_or_else(|why| panic!("{what}: {why}"));
                    let shown = |role: ColourRole| app_state::look::colour_text(styled.tokens.colour(role));
                    assert_eq!(shown(ColourRole::SurfaceCanvas), canvas, "{what}");
                    if at % 2 == 1 {
                        assert_eq!((shown(ColourRole::TextPrimary), shown(ColourRole::Accent)), (canvas.to_owned(), sheer(accent)), "{what}");
                    }
                    assert_eq!(drawn.appearance().glass, f32::from(theme.style.glass), "{what}");
                    for kind in FloatingSurface::ALL {
                        assert_eq!(styled.tokens.floating_material(kind).tint.alpha, f32::from(theme.style.opacity.get(kind)) / 100.0, "{what} {kind:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_header_country_is_picked_from_the_recordings_countries_with_its_name() {
    app_shell::install();
    use app_shell::header::*;
    let run = Run::new("header");
    let recording = run.recording("campaign");
    let first = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2), json!("settle"), frames(30), json!({ "snapshot": run.path("settled.json") }), json!("settle"), frames(30)]]), &[]);
    assert!(find(&first, &format!("{HEADER}: {CHOOSE_COUNTRY}")).is_some(), "with no recorded player, the header invites a country choice");
    let settled = run.snapshot("settled.json")["countriesAsked"].as_u64().unwrap_or(0);
    assert!(settled >= 1, "the header asks for the recording's countries");
    assert_eq!(first["countriesAsked"], settled, "once the recording has finished updating, the countries of one hour are not asked for again, whatever the answer; a reader replaced while its answer was on the way is asked once more before that");
    let Some(country) = first["countries"]["list"].as_array().and_then(|list| list.first()).cloned() else {
        assert!(notices(&first).iter().any(|n| n.starts_with("Couldn’t reopen the recording")), "a recording whose countries can't be read says so by name: {:?}", notices(&first));
        return;
    };
    let pick = app(json!({ "Header": [0, { "Pick": { "tag": country["tag"], "slot": country["slot"] } }] }));
    let end = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2), pick, frames(2), json!("settle"), frames(2), json!({ "shot": run.path("header.png") })]]), &[]);
    let label = match country["name"].as_str() {
        Some(name) => format!("{HEADER}: {name} ({})", country["tag"].as_str().unwrap()),
        None => format!("{HEADER}: {}", country["tag"].as_str().unwrap()),
    };
    assert!(find(&end, &label).is_some(), "the header shows the picked country by its recorded name: {label} {:#}", end["app"]["header_countries"]);
}

#[test]
fn diagnostics_shows_what_the_app_knows_and_copies_the_snapshot() {
    app_shell::install();
    use app_shell::settings_page::{COPY_REPORT as COPY, DIAGNOSTICS, SHOW_REPORT};
    let about = app_shell::settings_page::section_label(app_state::app::Section::About);
    let run = Run::new("diagnostics");
    let recording = run.recording("campaign");
    let steps = script([opened(&recording), vec![json!({ "press": "Settings" }), frames(2), json!({ "press": about }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("closed.json") }), json!({ "a11y-click": SHOW_REPORT }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("shown.json") }), json!({ "a11y-click": COPY }), frames(2)]]);
    let end = run.play(steps, &[]);
    let report_text = |snapshot: &Value| snapshot["accessibility"].as_array().unwrap().iter().filter_map(|n| n["value"].as_str().or(n["label"].as_str())).find(|v| v.contains("\"versions\"")).map(str::to_owned);
    assert!(report_text(&run.snapshot("closed.json")).is_none(), "the report is closed until Show Report");
    let shown = run.snapshot("shown.json");
    let text = report_text(&shown).expect("the diagnostics text is on the page");
    let report: Value = serde_json::from_str(&text).unwrap();
    assert!(report["cache"]["bytes"].as_u64().is_some(), "the cache size was measured: {report:#}");
    assert_eq!(report["recordings"][0]["identity"], shown["app"]["campaigns"][0]["recording"]);
    assert!(find(&shown, DIAGNOSTICS).is_some());
    let copied: Value = serde_json::from_str(end["copied"].as_str().expect("Copy put text on the clipboard")).unwrap();
    assert_eq!(copied, report, "Copy copies the Diagnostics report shown on screen");
    assert!(copied.get("app").is_none() && copied.get("keysGiven").is_none(), "Copy Diagnostics omits snapshot-only trace fields");
}

#[test]
fn construction_log_gaps_are_only_in_shown_and_copied_diagnostics() {
    use app_shell::settings_page::{COPY_REPORT, SHOW_REPORT};
    use app_state::layout::{Cell, OptionValue, Share};
    use dashboard_base::test_fixtures::{CAMPAIGN, fixture_loads_with_files};
    use replay_data::rows::{CountryFactoriesRow, RailwayConstructionRow, TableId, TableRows, sample_extended_table};
    use replay_frame::frame::TableView;

    app_shell::install();
    let run = Run::new("project-diagnostics");
    let recording = run.path("projects.battleplan");
    let files = [("common/defines/zz_factories.lua", "NDefines = { NProduction = { BASE_FACTORY_SPEED = 3, POWERED_FACTORY_SPEED = 7 } }")];
    fixture_loads_with_files(Path::new(&recording), CAMPAIGN, &[(0..25, 0)], &files, &|hour, frame| {
        let factories = CountryFactoriesRow { country: 701, civilian_unavailable: 2, consumer_goods: 2, ..Default::default() };
        frame.tables[TableId::CountryFactories.index()] = TableView::Complete(TableRows::CountryFactories(vec![factories])).into();
        let table = TableId::CountryProductionModifiers;
        let Some(TableRows::CountryProductionModifiers(mut rows)) = sample_extended_table(table, 0) else { unreachable!() };
        rows.truncate(1);
        rows[0].country = 701;
        frame.tables[table.index()] = TableView::Complete(TableRows::CountryProductionModifiers(rows)).into();
        for read in [table, TableId::RailwayConstruction] {
            if replay_data::cadence::is_refresh(read, hour) {
                frame.metrics.table_ns[read.index()] = 1;
            }
        }
        let railway = RailwayConstructionRow { country: 701, id: 1, amount: 1, route: vec![1, 2], ..Default::default() };
        frame.tables[TableId::RailwayConstruction.index()] = TableView::Complete(TableRows::RailwayConstruction(vec![railway])).into();
    });
    let mut ring = place_view("construction-spending", "ring", 1, Cell { x: Share::ZERO, y: 0, w: Share::new(1, 1), h: 10 });
    ring.options.insert("country".into(), OptionValue::Country(Some("ZZA".into())));
    pages_file(&run, &custom_page(vec![ring]));
    let end = run.play(script([opened(&recording), vec![
        seek(12), frames(2), json!("settle"), frames(2), json!("settle"), frames(2),
        json!({ "snapshot": run.path("ring.json") }),
        json!({ "press": app_shell::chrome::RECORDING_DETAILS }), frames(2), json!({ "snapshot": run.path("details.json") }),
        json!({ "key": { "name": "Escape" } }), frames(2),
        app(json!({ "Go": { "Settings": "About" } })), frames(2), json!("settle"), frames(2),
        json!({ "press": SHOW_REPORT }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("shown.json") }),
        json!({ "press": COPY_REPORT }), frames(2),
    ]]), &[]);
    let reason = "Construction projects are not known at this hour";
    let shown = diagnostics_report(&run.snapshot("shown.json"));
    let copied: Value = serde_json::from_str(end["copied"].as_str().unwrap()).unwrap();
    assert_eq!(shown, copied);
    let ring = run.snapshot("ring.json");
    assert_eq!(widget(&ring, 1)["body"], "picture", "{}", widget(&ring, 1));
    let record = &shown["recordings"][0];
    assert_eq!(record["widgetDiagnostics"], json!([{
        "branch": record["branch"], "dataset": "production.construction-log", "firstHour": 12, "reason": reason,
    }]), "{shown:#} {}", widget(&ring, 1));
    let details = run.snapshot("details.json");
    assert!(find(&details, app_shell::chrome::RECORDED_WITH).is_some(), "{:?}", labels(&details));
    for snapshot in [ring, details] {
        assert!(!snapshot.to_string().contains(reason));
    }
}

#[test]
fn a_key_after_a_click_goes_to_the_surface_clicked_and_escape_in_a_popover_stops_there() {
    app_shell::install();
    let run = Run::unscaled("key-focus");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let first = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2)]]), &[]);
    let widget = first["dashboard"]["widgets"].as_array().unwrap().iter().find(|w| w["hidden"] == false).expect("a widget is shown");
    let r: Vec<f64> = widget["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let (x, y) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    let chrome = json!({ "click": { "x": 640.0, "y": 2.0 } });
    let on_widget = json!({ "click": { "x": x, "y": y } });
    let key = |name: &str| json!({ "key": { "name": name } });
    let steps = script([opened(&recording), vec![
        frames(2), json!("settle"), frames(2),
        on_widget.clone(), frames(1), key("ArrowDown"), frames(1),
        chrome, frames(1), key("ArrowDown"), frames(1),
        on_widget, frames(1), json!({ "key": { "name": "F10", "shift": true } }), frames(2),
        json!({ "snapshot": run.path("open.json") }),
        key("Escape"), frames(2), key("ArrowDown"), frames(1),
    ]]);
    let end = run.play(steps, &[]);
    let open = run.snapshot("open.json");
    assert!(open["popover"].is_number(), "Shift+F10 on the clicked widget opened its popover: {:#}", open["keysGiven"]);
    let given: Vec<&str> = end["keysGiven"].as_array().unwrap().iter().map(|k| k.as_str().unwrap()).collect();
    assert_eq!(given, ["widget Down", "chrome Down", "widget F10", "chrome Escape", "widget Down"], "each key went to the surface clicked, Escape only to the popover, and the widget has its keys back");
    assert!(end["popover"].is_null(), "Escape closed the popover");
    let (Some(_), Some(game), Some(user)) = (std::env::var_os("BATTLEPLAN_SHELL_RECORDING"), std::env::var("BATTLEPLAN_SHELL_GAME").ok(), std::env::var("BATTLEPLAN_SHELL_USER").ok()) else {
        return;
    };
    let walk = app(json!({ "Map": ["Page", { "Camera": { "mode": "Walk", "overlays": false, "aircraft": null } }] }));
    let map = script([opened(&recording), vec![
        app(json!({ "Go": "Map" })), json!({ "draw": true }), frames(2), json!({ "until-pictured": { "name": "map", "seconds": 120 } }), frames(30), json!({ "snapshot": run.path("pictured.json") }),
        json!({ "click": { "x": 640.0, "y": 500.0 } }), frames(1), key("ArrowLeft"), frames(1), json!({ "snapshot": run.path("map.json") }),
        key("Escape"), frames(2), json!({ "full-screen": true }), frames(2), walk, frames(5), json!({ "snapshot": run.path("choosing.json") }),
        key("Escape"), frames(3), json!({ "snapshot": run.path("cancelled.json") }),
        key("Escape"), frames(3), json!({ "snapshot": run.path("left.json") }),
    ]]);
    run.play(map, &["--game", &game, "--user", &user]);
    let end = run.snapshot("map.json");
    assert!(end["map"]["showing"].is_object(), "the map opened: {:#} {:?}", end["map"], notices(&end));
    assert!(find(&run.snapshot("pictured.json"), app_shell::map::LOADING_MAP).is_none(), "the loading plate, which takes clicks over the map's middle, has faded before the click");
    let given: Vec<&str> = end["keysGiven"].as_array().unwrap().iter().map(|k| k.as_str().unwrap()).collect();
    assert_eq!(given, ["map Left"], "a key after a click on the map goes to the map");
    let choosing = run.snapshot("choosing.json");
    assert_eq!((choosing["map"]["fullScreen"].as_str(), choosing["app"]["map"]["camera"].as_str()), (Some("Main"), Some("Walk")), "full screen, choosing where to start walking: {:#}", choosing["app"]["map"]);
    let cancelled = run.snapshot("cancelled.json");
    assert_eq!((cancelled["map"]["fullScreen"].as_str(), cancelled["app"]["map"]["camera"].as_str()), (Some("Main"), Some("Map")), "the map takes the first Escape to cancel the start, and full screen stays: {}", cancelled["keysGiven"]);
    let left = run.snapshot("left.json");
    assert_eq!(left["map"]["fullScreen"], Value::Null, "with nothing left for the map, the next Escape leaves full screen: {}", left["keysGiven"]);
}

#[test]
fn a_theme_s_glass_and_corners_and_the_chart_motion_restyle_the_app_in_those_values_and_nothing_else() {
    app_shell::install();
    use app_state::settings::{ChartMotion, Settings};
    use scene_style::{ColourRole, GlassSurface, GlassTier, Mode, RadiusRole, Scale, Theme, Tokens};
    let resolved = |settings: &Settings| app_shell::style::styled(&app_shell::style::theme(settings, Mode::Dark).unwrap(), 1.0).unwrap().tokens;
    let defaults = Settings::default();
    let plain = resolved(&defaults);
    assert_eq!(plain, Tokens::resolve(&Theme::dark().clone().with_saturation(defaults.appearance.saturation()), Scale::ONE), "the default settings resolve today's tokens at the default colour saturation");

    let mut glassy = app_state::look::built_in_theme(app_state::look::reference());
    glassy.id = "theme-1".into();
    glassy.name = "Glassy".into();
    glassy.style.glass = 92;
    glassy.style.corners.scale = 150;
    let run = Run::new("appearance");
    let mut changed = defaults.with_theme(glassy, None);
    changed.appearance.theme = "theme-1".into();
    changed.appearance.chart_motion = ChartMotion::Cinematic;
    let end = run.play(script([vec![frames(1), app(json!({ "Settings": changed })), frames(2)]]), &[]);
    let settings: Settings = serde_json::from_value(end["documents"]["settings"].clone()).unwrap();
    assert_eq!(settings, changed);
    assert_ne!(app_shell::style::Look::of(&settings, (true, false), 1.0), app_shell::style::Look::of(&defaults, (true, false), 1.0), "the change restyles the window");

    let styled = resolved(&settings);
    let (panel, was) = (styled.glass(GlassTier::Full, GlassSurface::Panel), plain.glass(GlassTier::Full, GlassSurface::Panel));
    assert!(panel.tint.alpha > was.tint.alpha && panel.blur < was.blur, "widget glass is stronger: {panel:?} against {was:?}");
    let (chrome, was) = (styled.glass(GlassTier::Full, GlassSurface::Chrome), plain.glass(GlassTier::Full, GlassSurface::Chrome));
    assert!(chrome.tint.alpha >= was.tint.alpha, "the chrome glass follows the theme's glass: {chrome:?} against {was:?}");
    assert_eq!(styled.radius.get(RadiusRole::Panel), plain.radius.get(RadiusRole::Panel) * 1.5);
    assert_eq!(styled.radius.get(RadiusRole::Round), plain.radius.get(RadiusRole::Round), "a round corner stays round");
    assert!(styled.motion.enter.duration_ms > plain.motion.enter.duration_ms && styled.motion.hover == plain.motion.hover);
    assert_eq!(styled.motion.control, plain.motion.control, "chart speed leaves interface controls at their own pace");
    let tints = [ColourRole::GlassPanel, ColourRole::GlassPanelFlat, ColourRole::GlassOverlay, ColourRole::GlassOverlayFlat, ColourRole::GlassChrome, ColourRole::GlassChromeFlat];
    for role in ColourRole::ALL.into_iter().filter(|role| !tints.contains(role)) {
        assert_eq!(styled.colour(role), plain.colour(role), "{} is not a glass tint and does not change", role.name());
    }
    let only = Tokens {
        colour: plain.colour,
        blur: plain.blur,
        radius: plain.radius,
        focus_ring: plain.focus_ring,
        motion: plain.motion,
        followers: plain.followers,
        appearance: plain.appearance,
        materials: plain.materials,
        floating_materials: plain.floating_materials,
        marks: plain.marks,
        ..styled
    };
    assert_eq!(only, plain, "nothing else in the resolved style moves");
}

#[test]
fn a_damaged_custom_theme_falls_back_to_the_built_in_one_and_names_why() {
    app_shell::install();
    use app_state::settings::Settings;
    let run = Run::new("damaged-keeps-appearance");
    let mut damaged = app_state::look::built_in_theme(app_state::look::reference());
    damaged.id = "damaged".into();
    damaged.name = "Damaged".into();
    damaged.dark.as_deref_mut().unwrap().canvas = "#10182".into();
    let mut changed = Settings::default().with_theme(damaged, None);
    changed.appearance.theme = "damaged".into();
    let end = run.play(script([vec![frames(1), app(json!({ "Settings": changed })), frames(3)]]), &[]);
    assert!(notices(&end).iter().any(|text| text.contains("Damaged") && text.contains("#10182")), "the theme that cannot be read is named: {:?}", notices(&end));
}

#[test]
fn a_press_on_a_control_outside_the_window_or_under_a_dialog_fails_by_name() {
    app_shell::install();
    let run = Run::new("press-outside");
    let recording = run.recording("campaign");
    pages_file(&run, &fixture::stacked());
    let probe = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2)]]), &[]);
    let below = probe["dashboard"]["widgets"].as_array().unwrap().iter().find(|w| w["shown"][1].as_f64().unwrap() > 800.0 - 20.0).expect("at the default size a widget of the stacked page starts below the window");
    let label = format!("{} “{}”", app_shell::arrange::RESIZE, below["name"].as_str().unwrap());
    let steps = script([opened(&recording), vec![frames(2), json!("settle"), frames(2), json!({ "press": app_shell::arrange::EDIT }), frames(3), json!({ "press": label })]]);
    let out = run.attempt(steps, &run.dir.join("end.json"), &[]);
    let outside = said(&out);
    assert!(!out.status.success() && outside.contains(&format!("“{label}” is not on screen")), "the press fails by name, never presses nothing: {outside}");
    let covered = run.attempt(script([opened(&recording), vec![frames(2), json!({ "press": "Settings" }), frames(3), json!({ "press": app_shell::arrange::EDIT })]]), &run.dir.join("covered.json"), &[]);
    let under = said(&covered);
    let refusal = format!("“{}” is covered by {}", app_shell::arrange::EDIT, app_shell::chrome::COVERED_BY_DIALOG);
    assert!(!covered.status.success() && under.contains(&refusal), "a press under an open dialog fails by name, never presses the dialog's backdrop: {under}");
}

macro_rules! every_widget_on {
    ($($test:ident => $page:literal),* $(,)?) => {
        const EVERY_WIDGET_PAGES: &[&str] = &[$($page),*];
        $(
            #[test]
            fn $test() {
                every_widget_on_the_page_hovers_presses_and_opens_its_popover_whatever_its_family($page);
            }
        )*
    };
}

every_widget_on! {
    every_widget_on_overview => "overview",
    every_widget_on_politics => "politics",
    every_widget_on_diplomacy => "diplomacy",
    every_widget_on_economy => "economy",
    every_widget_on_research => "research",
    every_widget_on_army => "army",
    every_widget_on_air => "air",
    every_widget_on_navy => "navy",
    every_widget_on_occupation => "occupation",
    every_widget_on_intelligence => "intelligence",
}

#[test]
fn every_category_has_a_widget_test_and_the_saved_layout_exercises_all_views() {
    app_shell::install();
    let catalogue = fixture::every_view();
    let pages: Vec<&str> = catalogue.pages.iter().map(|page| page.id.0.as_str()).collect();
    assert_eq!(pages, EVERY_WIDGET_PAGES, "each widget category has its own `every_widget_on!` test, in the catalogue's order");
    let missing: Vec<String> = catalogue.views.iter().filter(|entry| !entry.map && !catalogue.pages.iter().any(|page| page.placements.iter().any(|p| p.view == entry.view))).map(|entry| format!("{}/{}", entry.view.kind, entry.view.view)).collect();
    assert!(missing.is_empty(), "the saved layouts exercise every view except the campaign map tile: {missing:?} missing");
    let maps: Vec<String> = catalogue.views.iter().filter(|entry| entry.map).map(|entry| format!("{}/{}", entry.view.kind, entry.view.view)).collect();
    assert_eq!(maps, ["map/default"], "the campaign map tile is exercised separately from the widget sweep");
}

#[test]
fn a_fresh_profile_lands_on_the_campaign_overview_with_country_overview_next() {
    app_shell::install();
    let catalogue = app_shell::catalogue::build();
    let (overview, others) = catalogue.pages.split_first().expect("the catalogue has default pages");
    assert_eq!((overview.id.0.as_str(), overview.label.as_str()), ("overview", "Campaign Overview"));
    let views: Vec<_> = overview.placements.iter().map(|p| (p.view.kind.as_str(), p.view.view.as_str())).collect();
    assert_eq!(views, [
        ("scoreboard", "default"), ("factories", "race"), ("campaign-clock", "default"), ("clock-changes", "default"),
        ("equipment-produced", "mix"), ("trade-flows", "flow"), ("ships-produced", "mix"),
        ("army-size", "race"), ("air-force-size", "lines"), ("navy-size", "lines"),
        ("casualties", "butterfly"), ("air-kills-losses", "butterfly"), ("naval-battles", "default"),
        ("territory", "lines"), ("casualties-between", "matrix"), ("game-score", "lines"),
        ("peace-deals", "default"), ("territory-transfers", "default"), ("lend-lease-balance", "default"),
        ("eapm", "players"), ("world-tension", "tension"), ("faction-strength", "lines"),
    ]);
    use app_state::layout::{Cell, OptionValue, PlacementId, Share, TimeMode};
    let placements = catalogue.defaults(&overview.id);
    let by_kind = |kind: &str| placements.iter().find(|p| p.view.kind == kind).unwrap();
    let clock = by_kind("campaign-clock");
    let changes = by_kind("clock-changes");
    assert_eq!(clock.cell, Cell { x: Share::new(2, 3), y: 0, w: Share::new(1, 3), h: 5 });
    assert_eq!(changes.cell, Cell { y: clock.cell.h, h: 7, ..clock.cell });
    assert_eq!((clock.time, changes.time), (TimeMode::Follow, TimeMode::Follow));
    assert_eq!(by_kind("naval-battles").options["country"], OptionValue::NoCountry);
    for (column, kind) in ["scoreboard", "factories"].into_iter().enumerate() {
        assert_eq!(by_kind(kind).cell, Cell { x: Share::new(column as u32, 3), y: 0, w: clock.cell.w, h: clock.cell.h + changes.cell.h });
    }
    let choice = |kind: &str, name: &str, expected: &str| {
        assert_eq!(by_kind(kind).options[name], OptionValue::Choice(expected.to_owned()), "{kind} {name}");
    };
    choice("territory", "measure", "states");
    choice("faction-strength", "measure", "territory");
    choice("faction-strength", "territoryMeasure", "states");
    choice("lend-lease-balance", "measure", "industry");
    choice("air-force-size", "measure", "planes");
    choice("trade-flows", "measure", "ic");
    for kind in ["equipment-produced", "ships-produced"] {
        choice(kind, "count", "ic");
        choice(kind, "period", "total");
    }
    let trade = by_kind("trade-flows");
    assert_eq!(trade.time, TimeMode::Campaign);
    assert_eq!(trade.options["top"], OptionValue::Count(Some(5)));
    let separate = catalogue.placement(&trade.view, PlacementId(1), None).unwrap();
    assert_eq!(separate.time, TimeMode::Follow);
    assert_eq!(separate.options["measure"], OptionValue::Choice("units".into()), "the overview only configures its own copy");
    let country = &others[0];
    assert_eq!((country.id.0.as_str(), country.label.as_str()), ("country-overview", "Country Overview"));
    let diplomacy = others.iter().find(|page| page.id.0 == "diplomacy").unwrap();
    let flows = &diplomacy.placements[6];
    assert_eq!(flows.view.kind, "trade-flows");
    assert_eq!(flows.time, TimeMode::Campaign);
    assert_eq!(flows.options["measure"], OptionValue::Choice("ic".into()));
    assert_eq!(diplomacy.placements[14].view.kind, "war-goals");
    let economy = others.iter().find(|page| page.id.0 == "economy").unwrap();
    let views = [1, 2, 4, 6].map(|index| {
        let view = &economy.placements[index].view;
        (view.kind.as_str(), view.view.as_str())
    });
    assert_eq!(views, [("equipment-produced", "country"), ("construction-spending", "ring"), ("equipment-stockpile", "time"), ("production-lines", "default")]);
    let research = others.iter().find(|page| page.id.0 == "research").unwrap();
    assert_eq!(research.placements.len(), 12);
    assert_eq!(research.placements[1].view.view, "technologies");
    assert_eq!(research.placements[9].view.kind, "special-projects");
    assert!(!research.placements.iter().any(|p| matches!(p.view.kind.as_str(), "nuclear-arsenal" | "decryption" | "faction-pooled-strength")));
    let cards = app_shell::add_widgets::cards(&catalogue);
    let history = cards.iter().find(|card| card.kind == "research").unwrap();
    assert_eq!(history.views[0].view, research.placements[1].view);
    let timeline = history.views.iter().find(|view| view.view.view == "default").unwrap();
    assert_eq!(catalogue.placement(&timeline.view, PlacementId(1), None).unwrap().options["byCategory"], OptionValue::Toggle(false));
    let intelligence = &others.iter().find(|page| page.id.0 == "intelligence").unwrap().placements;
    let kinds: Vec<_> = intelligence.iter().map(|tile| tile.view.kind.as_str()).collect();
    assert_eq!(kinds, [
        "agency-upgrades", "operatives-roster", "espionage-log",
        "agency-comparison", "intel-network-coverage", "decryption",
        "who-spies-on-whom", "occupation-trend", "occupied-states",
        "diplomatic-relations", "diplomatic-pacts", "war-goals",
        "raid-tally", "raid-log", "governments-in-exile",
    ]);
    assert!(intelligence.iter().all(|tile| tile.cell.h == 11));
    assert_eq!(intelligence[2].options["role"], OptionValue::Choice("either".into()));
    assert_eq!(intelligence[5].view.view, "ciphers");
    assert_eq!(intelligence[6].view.view, "pairs");
    assert!(catalogue.follows_header(&intelligence[8]));
    assert_eq!(intelligence[13].options["country"], OptionValue::NoCountry);
    let navy = others.iter().find(|page| page.id.0 == "navy").unwrap();
    let naval_losses = navy.placements.iter().find(|tile| tile.view.kind == "naval-losses").unwrap();
    assert_eq!(catalogue.title(naval_losses), "Ships Sunk By Country");
    let changed = catalogue.changed(naval_losses, app_state::layout::Change::Option("attribution".into(), OptionValue::Choice("lost".into()))).unwrap();
    assert_ne!(catalogue.title(&changed), "Ships Sunk By Country");
    let mut missing: std::collections::BTreeSet<_> = catalogue.views.iter().map(|entry| entry.view.kind.as_str()).collect();
    for page in &catalogue.pages {
        let defaults = catalogue.defaults(&page.id);
        let mut kinds = std::collections::BTreeSet::new();
        assert!(!defaults.is_empty(), "{} has no defaults", page.label);
        assert_eq!(defaults, page.placements, "{} changed during layout", page.label);
        for tile in &defaults {
            assert!(kinds.insert(&tile.view.kind), "{} appears twice on {}", tile.view.kind, page.label);
            missing.remove(tile.view.kind.as_str());
            assert_eq!(catalogue.unavailable(tile), None, "{} on {}", tile.view.kind, page.label);
        }
        let rows = if page.id == overview.id { &defaults[4..] } else { &defaults[..] };
        assert_eq!(rows.len() % 3, 0, "{} has an incomplete row", page.label);
        for row in rows.chunks(3) {
            for (column, tile) in row.iter().enumerate() {
                assert_eq!(tile.cell.x, Share::new(column as u32, 3));
                assert_eq!(tile.cell.w, Share::new(1, 3));
                assert_eq!((tile.cell.y, tile.cell.h), (row[0].cell.y, row[0].cell.h));
            }
        }
    }
    assert_eq!(missing, ["national-spirits", "political-power-spending"].into_iter().collect(), "only these widgets are exclusive to Add Widgets");
    let army = catalogue.pages.iter().find(|page| page.id.0 == "army").unwrap();
    let first_rows: Vec<_> = army.placements[..12].iter().map(|p| p.view.kind.as_str()).collect();
    assert_eq!(first_rows, [
        "army-size", "land-battles", "generals",
        "army-losses-by-month", "army-casualties", "equipment-produced",
        "supply-health", "general-career", "command-power-spending",
        "division-equipment", "equipment-losses", "casualties-breakdown",
    ]);
    let last_row: Vec<_> = army.placements[18..].iter().map(|p| (p.view.kind.as_str(), p.view.view.as_str())).collect();
    assert_eq!(last_row, [("nuclear-arsenal", "lines"), ("experience", "default"), ("raid-log", "default")]);
    assert_eq!(catalogue.view(&army.placements[18].view).unwrap().category, army.label);
    let spending = &army.placements[8];
    assert_eq!(catalogue.view(&spending.view).unwrap().category, army.label);
    assert!(catalogue.follows_header(spending));
    let run = Run::new("campaign-overview");
    let recording = run.recording("campaign");
    let end = run.play(script([opened(&recording), vec![json!({ "resize": [1280, 3200] }), frames(2), json!("settle"), frames(2), json!("settle"), frames(2)]]), &[]);
    assert_eq!(end["app"]["page"]["id"], "overview", "an opened recording lands on the Campaign Overview");
    let mut placed: Vec<(String, String)> = end["app"]["page"]["widgets"].as_array().unwrap().iter().map(|w| (w["kind"].as_str().unwrap().to_owned(), w["view"].as_str().unwrap().to_owned())).collect();
    let mut defaults: Vec<(String, String)> = overview.placements.iter().map(|p| (p.view.kind.clone(), p.view.view.clone())).collect();
    placed.sort();
    defaults.sort();
    assert_eq!(placed, defaults, "the Campaign Overview places its default widgets");
    let drawn = end["dashboard"]["widgets"].as_array().unwrap();
    let honest = |w: &Value| w["body"] == "picture" || w["body"] == "choose" || (w["body"] == "not-recorded" && w["reason"].as_str().is_some_and(|why| !why.trim().is_empty()));
    assert!(drawn.len() == defaults.len() && drawn.iter().all(|w| w["hidden"] == false && honest(w)), "every overview widget is shown and draws a picture or says why not: {drawn:#?}");
}

#[test]
fn country_overview_follows_the_header_and_compares_equipment_losses_in_ic() {
    app_shell::install();
    use app_shell::header::{CHOOSE_COUNTRY, HEADER};
    use app_state::layout::OptionValue;
    let catalogue = app_shell::catalogue::build();
    let country = &catalogue.pages[1];
    let views: Vec<_> = country.placements.iter().map(|p| (p.view.kind.as_str(), p.view.view.as_str())).collect();
    assert_eq!(views, [
        ("factories", "sources"), ("military-factory-spending", "ring"), ("construction-spending", "ring"),
        ("political-power-spending-breakdown", "ring"), ("national-focus", "default"), ("dockyard-spending", "ring"),
        ("event-feed", "cards"), ("research", "technologies"), ("doctrine-mastery", "default"),
        ("army-losses-by-month", "default"), ("equipment-produced", "country"), ("casualties-between", "opponents"),
        ("ships-produced", "country"), ("spirit-history", "default"), ("resource-balance", "time"),
        ("idea-timeline", "default"), ("equipment-stockpile", "bars"), ("ruling-party", "default"),
        ("equipment-losses", "ring"), ("fuel-branches", "time"), ("bombing-damage-breakdown", "ring"),
    ]);
    let by_kind = |kind: &str| country.placements.iter().find(|p| p.view.kind == kind).unwrap();
    assert_eq!(by_kind("army-losses-by-month").options["columns"], OptionValue::Choice("month".into()));
    let feed = by_kind("event-feed");
    let view = app_shell::catalogue::find(&feed.view).unwrap();
    let filter = |placement| {
        let header = app_state::country::Followed::Country { tag: "ZZA#7", slot: 7 };
        let options = catalogue.effective_options(placement, header, None);
        let options = app_shell::catalogue::options(view, &options).unwrap();
        (view.program.log().unwrap().filter)(&options)
    };
    assert_eq!(filter(feed).unwrap().values(), &[7]);
    let diplomacy = catalogue.pages.iter().find(|page| page.id.0 == "diplomacy").unwrap();
    assert_eq!(filter(diplomacy.placements.iter().find(|tile| tile.view == feed.view).unwrap()), None);
    for losses in catalogue.pages.iter().flat_map(|page| &page.placements).filter(|p| p.view.kind == "equipment-losses") {
        assert_eq!(losses.options["count"], OptionValue::Choice("ic".into()));
    }

    let run = Run::new("country-overview");
    let recording = run.recording("campaign");
    let end = run.play(script([
        opened(&recording),
        vec![
            json!({ "resize": [1680, 3100] }), seek(24), frames(2),
            json!({ "press": "Country Overview" }), frames(2), json!("settle"), frames(2),
            json!({ "press": format!("{HEADER}: {CHOOSE_COUNTRY}") }), frames(2),
            json!({ "press": "Zedland (ZZA)" }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("zedland.json") }),
            json!({ "press": format!("{HEADER}: Zedland (ZZA)") }), frames(2),
            json!({ "press": "Bexmark (ZZB)" }), frames(2), json!("settle"), frames(2),
        ],
    ]), &[]);
    for (snapshot, tag) in [(run.snapshot("zedland.json"), "ZZA"), (end, "ZZB")] {
        assert_eq!(snapshot["app"]["page"]["id"], "country-overview");
        for tile in &country.placements {
            let drawn = widget(&snapshot, u64::from(tile.id.0));
            assert_eq!(drawn["resolved"]["country"], json!({ "Country": tag }), "{}", tile.view.kind);
        }
    }
}

fn previous_politics() -> Vec<app_state::layout::Placement> {
    use app_state::layout::{Cell, Share};
    let old = [
        "national-focus", "stability", "ruling-party",
        "idea-timeline", "national-spirits", "spirit-history",
        "political-power", "political-power-spending", "decisions",
        "event-choices", "world-tension", "next-elections",
        "command-power", "command-power-spending", "balance-of-power",
        "civil-wars", "subjects", "autonomy",
    ];
    old.iter().enumerate().map(|(i, &kind)| {
        let view = match kind {
            "world-tension" => "events",
            "autonomy" => "meters",
            _ => "default",
        };
        let cell = Cell { x: Share::new(i as u32 % 3, 3), y: i as u16 / 3 * 11, w: Share::new(1, 3), h: 11 };
        place_view(kind, view, i as u32 + 1, cell)
    }).collect()
}

#[test]
fn politics_upgrades_only_the_original_layout_and_tracks_the_selected_country() {
    use app_shell::header::HEADER;
    use app_state::layout::{Countries, Group, PlacementId};
    app_shell::install();
    let catalogue = app_shell::catalogue::build();
    let defaults = catalogue.document();
    let politics = &defaults.pages[2];
    assert_eq!(politics.id.0, "politics");
    let views: Vec<_> = politics.layout().placements.iter().map(|p| (p.view.kind.as_str(), p.view.view.as_str())).collect();
    assert_eq!(views, [
        ("stability", "default"), ("national-focus", "default"), ("ruling-party", "default"),
        ("idea-timeline", "default"), ("political-power-spending-breakdown", "ring"), ("spirit-history", "default"),
        ("decisions", "default"), ("political-power", "country"), ("event-choices", "default"),
        ("command-power", "default"), ("next-elections", "default"), ("autonomy", "meters"),
        ("civil-wars", "default"), ("subjects", "default"), ("balance-of-power", "default"),
    ]);
    let mut saved = serde_json::to_value(&defaults).unwrap();
    saved["defaults_version"] = json!(10);
    let mut previous: app_state::layout::PagesDocument = serde_json::from_value(saved).unwrap();
    previous.pages[2].layout_mut().placements = previous_politics();
    let mut lines = previous.pages[2].layout().placements[6].clone();
    lines.countries = Countries::Group(Group::Humans);
    let single = &politics.layout().placements[7].view;
    let pane = app_shell::catalogue::stacked(&catalogue, &lines, single, PlacementId(20)).unwrap();
    assert!(catalogue.follows_header(&pane));
    assert!(catalogue.unavailable(&pane).is_none());
    let run = Run::new("politics-layout");
    let recording = run.dir.join("politics.battleplan");
    common::rich::recording(&recording, b"politics-layout");
    let recording = recording.to_str().unwrap();
    pages_file(&run, &previous);
    let end = run.play(script([
        opened(recording),
        vec![
            json!({ "resize": [1920, 1080] }), seek(24), frames(2),
            json!({ "press": "Politics" }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("zedland.json") }),
            json!({ "press": format!("{HEADER}: Zedland (ZZA)") }), frames(2),
            json!({ "press": "Bexmark (ZZB)" }), frames(2), json!("settle"), frames(2),
        ],
    ]), &[]);
    assert_eq!(written_pages(&run)["pages"][2], serde_json::to_value(politics).unwrap());
    for (snapshot, tag, name) in [(run.snapshot("zedland.json"), "ZZA", "Zedland"), (end, "ZZB", "Bexmark")] {
        let power = widget(&snapshot, 8);
        assert_eq!(power["resolved"]["country"], json!({ "Country": tag }));
        let series: Vec<_> = power["semantics"].as_array().unwrap().iter().filter(|node| node["role"] == "Series").map(|node| &node["name"]).collect();
        assert_eq!(series, [name]);
    }
    previous.pages[2].layout_mut().placements[0].zoom = 125;
    pages_file(&run, &previous);
    run.play(script([opened(recording), vec![json!({ "press": "Politics" }), frames(2), json!("settle")]]), &[]);
    assert_eq!(written_pages(&run)["pages"][2], serde_json::to_value(&previous.pages[2]).unwrap());

    let mut saved = serde_json::to_value(&defaults).unwrap();
    saved["defaults_version"] = json!(12);
    let mut previous: app_state::layout::PagesDocument = serde_json::from_value(saved).unwrap();
    let tiles = &mut previous.pages[2].layout_mut().placements;
    tiles[11] = place_view("balance-of-power", "default", 12, tiles[11].cell);
    tiles[14] = place_view("autonomy", "meters", 15, tiles[14].cell);
    pages_file(&run, &previous);
    run.play(script([opened(recording), vec![json!({ "press": "Politics" }), frames(2), json!("settle")]]), &[]);
    assert_eq!(written_pages(&run)["pages"][2], serde_json::to_value(politics).unwrap());
}

fn restore_category_timeline(slot: &mut app_state::layout::Placement) {
    use app_state::layout::OptionValue;
    *slot = place_view("research", "default", slot.id.0, slot.cell);
    slot.options.insert("byCategory".into(), OptionValue::Toggle(true));
}

fn restore_tile_order(slots: &mut [app_state::layout::Placement], previous: &[&str]) {
    assert_eq!(slots.len(), previous.len());
    let tiles = slots.to_vec();
    for (slot, &kind) in slots.iter_mut().zip(previous) {
        let tile = tiles.iter().find(|tile| tile.view.kind == kind).unwrap();
        *slot = app_state::layout::Placement { id: slot.id, cell: slot.cell, ..tile.clone() };
    }
}

#[test]
fn diplomacy_moves_trade_flows_for_both_original_event_feed_layouts() {
    use app_state::layout::PagesDocument;
    app_shell::install();
    let defaults = app_shell::catalogue::build().document();
    let index = defaults.pages.iter().position(|page| page.id.0 == "diplomacy").unwrap();
    let mut saved = serde_json::to_value(&defaults).unwrap();
    saved["defaults_version"] = json!(13);
    let mut previous: PagesDocument = serde_json::from_value(saved).unwrap();
    restore_tile_order(&mut previous.pages[index].layout_mut().placements[6..15], &[
        "war-goals", "war-contribution", "diplomatic-pacts",
        "peace-deals", "territory-transfers", "who-spies-on-whom",
        "volunteers", "lend-lease-balance", "trade-flows",
    ]);
    let run = Run::new("diplomacy-layout");
    let recording = run.recording("campaign");
    for has_filter in [true, false] {
        if !has_filter {
            let feed = &mut previous.pages[index].layout_mut().placements[5];
            feed.options.remove("oneCountry");
            feed.options.remove("country");
        }
        pages_file(&run, &previous);
        run.play(script([opened(&recording), vec![json!({ "press": "Diplomacy" }), frames(2), json!("settle")]]), &[]);
        assert_eq!(written_pages(&run)["pages"][index], serde_json::to_value(&defaults.pages[index]).unwrap());
    }
}

fn restore_air_order(document: &mut app_state::layout::PagesDocument, version: u32) {
    let air = document.pages.iter_mut().find(|page| page.id.0 == "air").unwrap();
    let production = &mut air.layout_mut().placements[4];
    *production = place_view("equipment-produced", "country", production.id.0, production.cell);
    production.options.insert("scope".into(), app_state::layout::OptionValue::Choice("air".into()));
    if version == 20 {
        return;
    }
    restore_tile_order(&mut air.layout_mut().placements[2..10], &[
        "bombing-damage",
        "air-superiority", "air-statistics", "air-missions",
        "equipment-produced", "military-factory-spending", "air-equipment-losses",
        "aces",
    ]);
}

#[test]
fn air_reorders_only_the_original_layout_and_keeps_air_filters() {
    use app_state::layout::{OptionValue, PagesDocument};
    app_shell::install();
    let defaults = app_shell::catalogue::build().document();
    let index = defaults.pages.iter().position(|page| page.id.0 == "air").unwrap();
    let air = &defaults.pages[index];
    let tiles = &air.layout().placements;
    let kinds: Vec<_> = tiles[..10].iter().map(|tile| tile.view.kind.as_str()).collect();
    assert_eq!(kinds, [
        "air-force-size", "air-kills-losses", "air-statistics",
        "military-factory-spending", "equipment-produced", "air-equipment-losses",
        "bombing-damage", "air-superiority", "aces",
        "air-missions",
    ]);
    for tile in &tiles[3..5] {
        assert_eq!(tile.options["scope"], OptionValue::Choice("air".into()));
    }
    assert_eq!(tiles[4].view.view, "ring");
    let run = Run::new("air-layout");
    let recording = run.recording("campaign");
    for version in [19, 20] {
        let mut saved = serde_json::to_value(&defaults).unwrap();
        saved["defaults_version"] = json!(version);
        let mut previous: PagesDocument = serde_json::from_value(saved).unwrap();
        restore_air_order(&mut previous, version);
        for edited in [false, true] {
            if edited {
                let production = previous.pages[index].layout_mut().placements.iter_mut().find(|tile| tile.view.kind == "equipment-produced").unwrap();
                production.options.insert("scope".into(), OptionValue::Choice("land".into()));
            }
            pages_file(&run, &previous);
            run.play(script([opened(&recording), vec![json!({ "press": "Air" }), frames(2), json!("settle")]]), &[]);
            let expected = if edited { &previous.pages[index] } else { air };
            assert_eq!(written_pages(&run)["pages"][index], serde_json::to_value(expected).unwrap());
        }
    }
}

fn restore_navy_order(document: &mut app_state::layout::PagesDocument) {
    let navy = document.pages.iter_mut().find(|page| page.id.0 == "navy").unwrap();
    restore_tile_order(&mut navy.layout_mut().placements, &[
        "navy-size", "naval-losses", "naval-supremacy",
        "ships-produced", "dockyard-spending", "ship-designs",
        "naval-battles", "generals", "ships-sunk",
        "dockyards-and-repairs", "naval-equipment-losses", "refits",
        "minefields", "convoy-health", "fuel-branches",
    ]);
}

#[test]
fn navy_reorders_only_the_original_layout() {
    app_shell::install();
    let defaults = app_shell::catalogue::build().document();
    let index = defaults.pages.iter().position(|page| page.id.0 == "navy").unwrap();
    let navy = &defaults.pages[index];
    let kinds: Vec<_> = navy.layout().placements.iter().map(|tile| tile.view.kind.as_str()).collect();
    assert_eq!(kinds, [
        "navy-size", "naval-losses", "naval-battles",
        "ships-produced", "dockyard-spending", "ship-designs",
        "naval-equipment-losses", "ships-sunk", "naval-supremacy",
        "generals", "convoy-health", "fuel-branches",
        "dockyards-and-repairs", "refits", "minefields",
    ]);
    let mut saved = serde_json::to_value(&defaults).unwrap();
    saved["defaults_version"] = json!(21);
    let mut previous = serde_json::from_value(saved).unwrap();
    restore_navy_order(&mut previous);
    let run = Run::new("navy-layout");
    let recording = run.recording("campaign");
    for edited in [false, true] {
        if edited {
            previous.pages[index].layout_mut().placements[6].zoom = 125;
        }
        pages_file(&run, &previous);
        run.play(script([opened(&recording), vec![json!({ "press": "Navy" }), frames(2), json!("settle")]]), &[]);
        let expected = if edited { &previous.pages[index] } else { navy };
        assert_eq!(written_pages(&run)["pages"][index], serde_json::to_value(expected).unwrap());
    }
}

fn restore_occupation_layout(document: &mut app_state::layout::PagesDocument) {
    let page = document.pages.iter_mut().find(|page| page.id.0 == "occupation").unwrap();
    let tiles = &mut page.layout_mut().placements;
    restore_tile_order(tiles, &[
        "occupied-states", "occupation-trend", "territory",
        "map", "faction-strength", "territory-transfers",
        "occupation-reserve-manpower", "equipment-losses", "espionage-log",
        "subjects", "autonomy", "governments-in-exile",
        "civil-wars", "wars", "peace-deals",
    ]);
    tiles[0].options.remove("oneCountry");
    tiles[0].options.remove("country");
    tiles[0].title = None;
    tiles[0].table.columns.clear();
    for at in [1, 4, 8] {
        tiles[at].preset = None;
    }
    tiles[7].title = None;
    tiles[7].root.clear();
}

#[test]
fn occupation_upgrades_untouched_layouts_and_follows_the_selected_country() {
    use app_shell::header::HEADER;
    app_shell::install();
    let catalogue = app_shell::catalogue::build();
    let defaults = catalogue.document();
    let index = defaults.pages.iter().position(|page| page.id.0 == "occupation").unwrap();
    let page = &defaults.pages[index];
    let tiles = &page.layout().placements;
    let kinds: Vec<_> = tiles.iter().map(|tile| tile.view.kind.as_str()).collect();
    assert_eq!(kinds, [
        "occupied-states", "occupation-trend", "equipment-losses",
        "territory", "peace-deals", "territory-transfers",
        "subjects", "autonomy", "espionage-log",
        "wars", "faction-strength", "map",
        "civil-wars", "governments-in-exile", "occupation-reserve-manpower",
    ]);
    assert_eq!(tiles[2].root[0], "r:destruction-garrison");
    assert_eq!(catalogue.title(&tiles[8]), "Incoming Operations");
    let mut saved = serde_json::to_value(&defaults).unwrap();
    saved["defaults_version"] = json!(22);
    let mut previous = serde_json::from_value(saved).unwrap();
    restore_occupation_layout(&mut previous);
    let run = Run::new("occupation-layout");
    let recording = run.dir.join("occupation.battleplan");
    common::rich::recording(&recording, b"occupation-layout");
    let recording = recording.to_str().unwrap();
    pages_file(&run, &previous);
    let end = run.play(script([
        opened(recording),
        vec![
            json!({ "resize": [1920, 1080] }), seek(24), frames(2),
            json!({ "press": "Occupation" }), frames(2), json!("settle"),
            json!({ "snapshot": run.path("zedland.json") }),
            json!({ "press": format!("{HEADER}: Zedland (ZZA)") }), frames(2),
            json!({ "press": "Bexmark (ZZB)" }), frames(2), json!("settle"),
        ],
    ]), &[]);
    assert_eq!(written_pages(&run)["pages"][index], serde_json::to_value(page).unwrap());
    for (state, tag) in [(run.snapshot("zedland.json"), "ZZA"), (end, "ZZB")] {
        for id in 1..=3 {
            assert_eq!(widget(&state, id)["resolved"]["country"], json!({ "Country": tag }));
        }
    }
    previous.pages[index].layout_mut().placements[3].zoom = 125;
    pages_file(&run, &previous);
    run.play(script([opened(recording), vec![json!({ "press": "Occupation" }), frames(2), json!("settle")]]), &[]);
    assert_eq!(written_pages(&run)["pages"][index], serde_json::to_value(&previous.pages[index]).unwrap());
}

#[test]
fn intelligence_upgrades_only_untouched_layouts_with_or_without_the_state_filter() {
    use app_state::layout::PagesDocument;
    app_shell::install();
    let defaults = app_shell::catalogue::build().document();
    let index = defaults.pages.iter().position(|page| page.id.0 == "intelligence").unwrap();
    let mut saved = serde_json::to_value(&defaults).unwrap();
    saved["defaults_version"] = json!(23);
    let mut previous: PagesDocument = serde_json::from_value(saved).unwrap();
    let tiles = &mut previous.pages[index].layout_mut().placements;
    restore_tile_order(tiles, &[
        "agency-comparison", "who-spies-on-whom", "intel-network-coverage",
        "agency-upgrades", "decryption", "operatives-roster",
        "espionage-log", "raid-tally", "raid-log",
        "diplomatic-relations", "diplomatic-pacts", "war-goals",
        "occupied-states", "occupation-trend", "governments-in-exile",
    ]);
    let mut y = 0;
    for (row, h) in tiles.chunks_mut(3).zip([13, 13, 11, 13, 11]) {
        for tile in row {
            tile.cell.y = y;
            tile.cell.h = h;
        }
        y += h;
    }
    for at in [1, 4, 6, 8, 12] {
        let tile = &mut tiles[at];
        let view = if matches!(at, 1 | 4) { "matrix" } else { "default" };
        *tile = place_view(&tile.view.kind, view, tile.id.0, tile.cell);
    }
    tiles[6].preset = Some(app_state::layout::PresetId("espionage-log:role=owner".into()));
    tiles[13].preset = None;
    let run = Run::new("intelligence-layout");
    let recording = run.recording("campaign");
    for filtered in [true, false] {
        if !filtered {
            let states = &mut previous.pages[index].layout_mut().placements[12];
            states.options.remove("oneCountry");
            states.options.remove("country");
        }
        for edited in [false, true] {
            let mut profile = previous.clone();
            if edited {
                profile.pages[index].layout_mut().placements[4].zoom = 125;
            }
            pages_file(&run, &profile);
            run.play(script([opened(&recording), vec![json!({ "press": "Intelligence" }), frames(2), json!("settle")]]), &[]);
            let expected = if edited { &profile } else { &defaults };
            assert_eq!(written_pages(&run)["pages"][index], serde_json::to_value(&expected.pages[index]).unwrap());
        }
    }
}

fn previous_army_defaults(defaults: &app_state::layout::PagesDocument, version: u32) -> app_state::layout::PagesDocument {
    let mut saved = serde_json::to_value(defaults).unwrap();
    saved["defaults_version"] = json!(version);
    let mut previous: app_state::layout::PagesDocument = serde_json::from_value(saved).unwrap();
    let army = previous.pages.iter_mut().find(|page| page.id.0 == "army").unwrap();
    for (index, kind) in [(2, "supply-health"), (6, "generals")] {
        let slot = &mut army.layout_mut().placements[index];
        *slot = place_view(kind, "default", slot.id.0, slot.cell);
    }
    if version == 18 {
        return previous;
    }
    let opponent = &mut army.layout_mut().placements[4];
    opponent.view = app_state::layout::ViewRef { kind: "casualties-between".into(), view: "opponents".into() };
    if version == 17 {
        return previous;
    }
    restore_tile_order(&mut army.layout_mut().placements[5..12], &[
        "casualties-breakdown", "equipment-produced", "equipment-losses", "division-equipment",
        "generals", "general-career", "command-power-spending",
    ]);
    if version < 16 {
        army.layout_mut().placements.truncate(18);
        restore_category_timeline(&mut previous.pages[1].layout_mut().placements[7]);
    }
    previous
}

#[test]
fn research_moves_only_on_untouched_pages() {
    app_shell::install();
    let defaults = app_shell::catalogue::build().document();
    let mut previous = previous_army_defaults(&defaults, 15);
    let research = previous.pages.iter_mut().find(|page| page.id.0 == "research").unwrap();
    let tiles = &mut research.layout_mut().placements;
    restore_category_timeline(&mut tiles[1]);
    tiles[9] = place_view("faction-pooled-strength", "research", 10, tiles[9].cell);
    for (index, (kind, view)) in [("special-projects", "history"), ("decryption", "ciphers"), ("nuclear-arsenal", "lines")].into_iter().enumerate() {
        let above = tiles[9 + index].cell;
        let cell = app_state::layout::Cell { y: above.y + above.h, ..above };
        tiles.push(place_view(kind, view, 13 + index as u32, cell));
    }
    let run = Run::new("research-layout");
    let recording = run.recording("campaign");
    for mut previous in [previous, previous_army_defaults(&defaults, 16), previous_army_defaults(&defaults, 17), previous_army_defaults(&defaults, 18)] {
        pages_file(&run, &previous);
        run.play(script([opened(&recording), vec![json!({ "press": "Army" }), frames(2), json!("settle")]]), &[]);
        assert_eq!(written_pages(&run)["pages"], serde_json::to_value(&defaults.pages).unwrap());

        for page in &mut previous.pages {
            if matches!(page.id.0.as_str(), "research" | "army" | "country-overview") {
                page.layout_mut().placements[0].zoom = 125;
            }
        }
        pages_file(&run, &previous);
        run.play(script([opened(&recording), vec![json!({ "press": "Research" }), frames(2), json!("settle")]]), &[]);
        assert_eq!(written_pages(&run)["pages"], serde_json::to_value(&previous.pages).unwrap());
    }
}

fn previous_loss_defaults(defaults: &app_state::layout::PagesDocument, version: u32) -> app_state::layout::PagesDocument {
    use app_state::layout::OptionValue;
    let mut previous = previous_army_defaults(defaults, version);
    let army = previous.pages.iter_mut().find(|page| page.id.0 == "army").unwrap();
    let spending = &mut army.layout_mut().placements[11];
    *spending = place_view("experience", "default", spending.id.0, spending.cell);
    let current = &defaults.pages[1].layout().placements;
    let country = &mut previous.pages[1].layout_mut().placements;
    let mut restore = |index: usize, kind: &str| {
        let tile = current.iter().find(|p| p.view.kind == kind).unwrap();
        let slot = &mut country[index];
        *slot = app_state::layout::Placement { id: slot.id, cell: slot.cell, ..tile.clone() };
    };
    restore(3, "construction-spending");
    restore(5, "equipment-stockpile");
    restore(6, "spirit-history");
    restore(13, "dockyard-spending");
    restore(16, "political-power-spending-breakdown");
    if version == 9 {
        restore(2, "event-feed");
        return previous;
    }
    restore(2, "equipment-produced");
    restore(10, "equipment-losses");
    restore(14, "fuel-branches");
    restore(18, "event-feed");
    restore(19, "resource-balance");
    if version == 8 {
        return previous;
    }
    restore_occupation_layout(&mut previous);
    for page in &mut previous.pages {
        let country = page.id.0 == "country-overview";
        for tile in &mut page.layout_mut().placements {
            match tile.view.kind.as_str() {
                "equipment-losses" => {
                    tile.options.insert("count".into(), OptionValue::Choice("units".into()));
                }
                "army-losses-by-month" if country => {
                    *tile = place_view("army-losses-by-month", "equipment", tile.id.0, tile.cell);
                    tile.options.insert("columns".into(), OptionValue::Choice("month".into()));
                }
                "event-feed" if country && version < 7 => *tile = place_view("event-choices", "default", tile.id.0, tile.cell),
                _ => {}
            }
        }
    }
    previous
}

#[test]
fn country_event_cards_and_loss_measures_upgrade_only_untouched_pages() {
    app_shell::install();
    let defaults = app_shell::catalogue::build().document();
    let run = Run::new("country-event-cards");
    let recording = run.recording("campaign");
    for version in [6, 7, 8, 9] {
        let mut previous = previous_loss_defaults(&defaults, version);
        for edited in [false, true] {
            if edited {
                for tile in previous.pages.iter_mut().flat_map(|page| &mut page.layout_mut().placements).filter(|p| p.view.kind == "equipment-losses") {
                    tile.zoom = 125;
                }
            }
            pages_file(&run, &previous);
            run.play(script([opened(&recording), vec![json!({ "press": "Country Overview" }), frames(2), json!("settle")]]), &[]);
            let expected = if edited { &previous } else { &defaults };
            assert_eq!(written_pages(&run)["pages"], serde_json::to_value(&expected.pages).unwrap());
        }
    }
}

#[test]
fn rings_default_to_direct_labels_and_keep_custom_legends() {
    use app_state::layout::{OptionValue, PlacementId};
    app_shell::install();
    let catalogue = app_shell::catalogue::build();
    for entry in catalogue.views.iter().filter(|entry| entry.view.view == "ring") {
        let ring = catalogue.placement(&entry.view, PlacementId(1), None).unwrap();
        let options = catalogue.resolved(&ring);
        assert_eq!(options["showLegend"], OptionValue::Toggle(false), "{}", entry.view.kind);
        assert_eq!(options["labels"], OptionValue::Toggle(true), "{}", entry.view.kind);
    }

    let defaults = catalogue.document();
    let mut previous = previous_loss_defaults(&defaults, 5);
    restore_air_order(&mut previous, 5);
    restore_navy_order(&mut previous);
    previous.pages[2].layout_mut().placements = previous_politics();
    let economy = previous.pages.iter_mut().find(|page| page.id.0 == "economy").unwrap();
    for (index, kind, view) in [
        (1, "production-lines", "default"), (2, "equipment-stockpile", "time"),
        (4, "construction-spending", "ring"), (6, "equipment-produced", "country"),
    ] {
        let slot = &mut economy.layout_mut().placements[index];
        *slot = place_view(kind, view, slot.id.0, slot.cell);
    }
    for page in &mut previous.pages {
        let country = page.id.0 == "country-overview";
        for ring in page.layout_mut().placements.iter_mut().filter(|p| p.view.view == "ring") {
            assert_eq!(ring.options["showLegend"], OptionValue::Toggle(false), "{}", ring.view.kind);
            let direct = country && matches!(ring.view.kind.as_str(), "military-factory-spending" | "dockyard-spending");
            ring.options.insert("showLegend".into(), OptionValue::Toggle(!direct));
        }
    }
    let run = Run::new("ring-legends");
    let recording = run.recording("campaign");
    for edited in [false, true] {
        if edited {
            let rings = &mut previous.pages[1].layout_mut().placements;
            let military = rings.iter_mut().find(|p| p.view.kind == "military-factory-spending").unwrap();
            military.options.insert("showLegend".into(), OptionValue::Toggle(true));
        }
        pages_file(&run, &previous);
        run.play(script([opened(&recording), vec![json!({ "press": "Country Overview" }), frames(2), json!("settle")]]), &[]);
        let written = written_pages(&run);
        for (i, page) in defaults.pages.iter().enumerate() {
            let expected = if edited && page.id.0 == "country-overview" { &previous.pages[i] } else { page };
            assert_eq!(written["pages"][i], serde_json::to_value(expected).unwrap(), "{}", page.id.0);
        }
    }
}

#[test]
fn only_an_untouched_country_overview_adopts_the_new_production_rows() {
    use app_state::layout::OptionValue;
    app_shell::install();
    let defaults = app_shell::catalogue::build().document();
    let mut previous = previous_loss_defaults(&defaults, 4);
    previous.pages[0].layout_mut().placements.clear();
    let old_order = [
        "equipment-produced", "military-factory-spending", "equipment-stockpile",
        "factories", "construction-spending", "resource-balance",
        "ships-produced", "dockyard-spending", "fuel-branches",
        "army-losses-by-month", "equipment-losses", "casualties-between",
        "national-focus", "political-power-spending-breakdown", "ruling-party",
        "research", "doctrine-mastery", "idea-timeline",
        "event-choices", "spirit-history", "bombing-damage-breakdown",
    ];
    let current = previous.pages[1].layout().placements.clone();
    for (slot, kind) in previous.pages[1].layout_mut().placements.iter_mut().zip(old_order) {
        let tile = current.iter().find(|p| p.view.kind == kind).unwrap();
        *slot = app_state::layout::Placement { id: slot.id, cell: slot.cell, ..tile.clone() };
        if slot.view.view == "ring" {
            slot.options.insert("showLegend".into(), OptionValue::Toggle(true));
        }
        if kind == "research" {
            slot.options.insert("byCategory".into(), OptionValue::Toggle(false));
        }
        if kind == "army-losses-by-month" {
            slot.options.insert("columns".into(), OptionValue::Choice("year".into()));
        }
    }
    let run = Run::new("country-upgrade");
    let recording = run.recording("campaign");
    for edited in [false, true] {
        if edited {
            previous.pages[1].layout_mut().placements[1].options.insert("showLegend".into(), OptionValue::Toggle(false));
        }
        pages_file(&run, &previous);
        run.play(script([opened(&recording), vec![json!({ "press": "Country Overview" }), frames(2), json!("settle")]]), &[]);
        let written = written_pages(&run);
        let expected = if edited { &previous.pages[1] } else { &defaults.pages[1] };
        assert_eq!(written["pages"][1], serde_json::to_value(expected).unwrap());
        assert_eq!(written["pages"][0], serde_json::to_value(&previous.pages[0]).unwrap());
    }
}

#[test]
fn an_existing_profile_keeps_its_campaign_edits_and_can_remove_country_overview() {
    app_shell::install();
    use app_shell::arrange::DELETE_PAGE;
    let run = Run::new("overview-upgrade");
    let recording = run.recording("campaign");
    let mut document = app_shell::catalogue::build().document();
    document.pages.retain(|page| page.id.0 != "country-overview");
    let campaign = &mut document.pages[0].layouts[0].placements;
    campaign.truncate(1);
    campaign[0].title = Some("Our standings".into());
    for page in &mut document.pages[1..] {
        page.layout_mut().placements.clear();
    }
    document.pages[2].label = Some("My empty page".into());
    let mut old = serde_json::to_value(document).unwrap();
    old.as_object_mut().unwrap().remove("defaults_version");
    std::fs::write(config(&run).join("pages.json"), format!(r#"{{"version":3,"document":{old}}}"#)).unwrap();
    run.play(script([
        opened(&recording),
        vec![
            json!({ "snapshot": run.path("upgraded.json") }),
            json!({ "press": "Country Overview" }), frames(2),
            json!({ "key": { "name": "F10", "shift": true } }), frames(2),
            json!({ "press": DELETE_PAGE }), frames(2), json!({ "press": DELETE_PAGE }),
            frames(2), json!("settle"), frames(2),
        ],
    ]), &[]);
    let upgraded = run.snapshot("upgraded.json");
    assert_eq!(upgraded["app"]["pages"][1]["label"], "Country Overview");
    let saved = written_pages(&run);
    assert_eq!(saved["pages"][0], old["pages"][0]);
    assert_eq!(saved["pages"][1]["layouts"][0]["placements"].as_array().unwrap().len(), app_shell::catalogue::build().pages[2].placements.len());
    assert_eq!(saved["pages"][2], old["pages"][2]);
    let reopened = run.play(script([opened(&recording)]), &[]);
    assert!(reopened["app"]["pages"].as_array().unwrap().iter().all(|page| page["label"] != "Country Overview"));
}

#[test]
fn upgrading_the_three_column_layout_replaces_only_unedited_defaults() {
    use app_state::layout::{Cell, Placement, PlacementId, Share};
    app_shell::install();
    let defaults = app_shell::catalogue::build().document();
    let previous_order = [
        "scoreboard", "world-tension", "faction-strength",
        "territory", "factories", "army-size",
        "equipment-produced", "ships-produced", "trade-flows",
        "air-force-size", "navy-size", "lend-lease-balance",
        "casualties", "air-kills-losses", "casualties-between",
        "peace-deals", "territory-transfers", "game-score",
        "campaign-clock", "clock-changes", "eapm",
    ];
    let mut previous = defaults.clone();
    let tiles = &mut previous.pages[0].layout_mut().placements;
    tiles.clear();
    let mut y = 0;
    for (row, h) in previous_order.chunks(3).zip([11, 11, 11, 11, 13, 11, 11]) {
        for (column, &kind) in row.iter().enumerate() {
            let widget = defaults.pages[0].layout().placements.iter().find(|p| p.view.kind == kind).unwrap();
            let cell = Cell { x: Share::new(column as u32, 3), y, w: Share::new(1, 3), h };
            let mut previous = Placement { id: PlacementId(tiles.len() as u32 + 1), cell, ..widget.clone() };
            if kind == "trade-flows" {
                previous.options.remove("top");
            }
            tiles.push(previous);
        }
        y += h;
    }
    previous.pages[1].layout_mut().placements.clear();
    let run = Run::new("three-column-upgrade");
    let recording = run.recording("campaign");
    for version in [2, 3] {
        let mut document = serde_json::to_value(&previous).unwrap();
        document["defaults_version"] = json!(version);
        let mut profile: app_state::layout::PagesDocument = serde_json::from_value(document).unwrap();
        if version == 2 {
            let tiles = &mut profile.pages[0].layout_mut().placements;
            tiles.truncate(18);
            tiles[17] = place_view("eapm", "players", 18, tiles[17].cell);
        }
        for edited in [false, true] {
            if edited {
                profile.pages[0].layout_mut().placements[0].zoom = 125;
            }
            pages_file(&run, &profile);
            run.play(script([opened(&recording), vec![json!({ "press": "Politics" }), frames(2), json!("settle")]]), &[]);
            let saved = written_pages(&run);
            let expected = if edited { &profile.pages[0] } else { &defaults.pages[0] };
            assert_eq!(saved["pages"][0], serde_json::to_value(expected).unwrap(), "a zoom change counts as a custom layout in version {version}");
            assert_eq!(saved["pages"][1], serde_json::to_value(&profile.pages[1]).unwrap(), "an intentionally cleared page stays empty");
        }
    }
}

#[test]
fn a_campaign_first_opens_at_its_end_and_reopens_where_it_was_left() {
    app_shell::install();
    let run = Run::new("open-at-end");
    let recording = run.recording("campaign");
    let first = run.play(script([opened(&recording)]), &[]);
    let (start, end) = extent(&first);
    assert!(start < end, "the fixture spans more than one hour");
    assert_eq!(first["app"]["playback"]["hour"].as_i64(), Some(end), "a campaign never opened before lands on its last hour: {:#}", first["app"]["playback"]);
    let left = start + (end - start) / 2;
    let closed = vec![app(json!({ "Playback": { "Seek": left } })), frames(2), json!("settle"), frames(2), app(json!({ "Campaign": [0, "Close"] })), frames(2), json!("settle"), frames(1)];
    let again = run.play(script([opened(&recording), closed, opened(&recording)]), &[]);
    assert_eq!(again["app"]["playback"]["hour"].as_i64(), Some(left), "reopening the campaign lands where it was left: {:#}", again["app"]["playback"]);
}

#[test]
fn play_at_the_end_of_a_campaign_starts_it_over() {
    app_shell::install();
    let run = Run::new("replay-from-end");
    let recording = run.recording("campaign");
    let press = vec![json!({ "snapshot": run.path("waiting.json") }), json!({ "press": app_shell::chrome::REPLAY }), frames(1), json!({ "snapshot": run.path("replayed.json") })];
    run.play(script([opened(&recording), press]), &[]);
    let (ended, replayed) = (run.snapshot("waiting.json"), run.snapshot("replayed.json"));
    let (start, end) = extent(&ended);
    assert_eq!(ended["app"]["playback"]["hour"].as_i64(), Some(end), "the campaign waits on its last hour");
    assert!(find(&ended, app_shell::chrome::PLAY).is_none(), "Play says it starts over: {:#}", ended["app"]["playback"]);
    let hour = replayed["app"]["playback"]["hour"].as_i64().expect("a playhead");
    assert!(hour < end && hour - start < (end - start) / 2, "playing from the end starts over: hour {hour} of {start} to {end}");
}

#[test]
fn the_page_shortcuts_walk_the_map_and_every_page_and_wrap() {
    app_shell::install();
    let run = Run::new("page-shortcuts");
    let recording = run.recording("campaign");
    let turn = |key: &str, name: &str| vec![json!({ "key": { "name": key, "ctrl": true } }), frames(2), json!({ "snapshot": run.path(name) })];
    let steps = script([opened(&recording), vec![app(json!({ "Go": "Map" })), frames(2)], turn("PageDown", "first.json"), turn("PageUp", "map.json"), turn("PageUp", "last.json"), turn("PageDown", "wrapped.json")]);
    run.play(steps, &[]);
    let at = |name: &str| { let app = run.snapshot(name)["app"].clone(); (app["location"].as_str().unwrap_or_default().to_owned(), app["page"]["id"].as_str().unwrap_or_default().to_owned()) };
    let pages = app_shell::catalogue::build().pages;
    let (first, last) = (pages.first().unwrap().id.0.clone(), pages.last().unwrap().id.0.clone());
    assert_eq!(at("first.json"), ("Analytics".to_owned(), first));
    assert_eq!(at("map.json").0, "Map");
    assert_eq!(at("last.json"), ("Analytics".to_owned(), last));
    assert_eq!(at("wrapped.json").0, "Map");
}

fn opened_dashboard(run: &Run, recording: &str) -> Value {
    let end = run.play(script([opened(recording), vec![frames(2), json!("settle"), frames(2)]]), &[]);
    end
}

fn every_widget_on_the_page_hovers_presses_and_opens_its_popover_whatever_its_family(id: &str) {
    let catalogue = fixture::every_view();
    let page = catalogue.pages.iter().find(|page| page.id.0 == id).unwrap_or_else(|| panic!("the catalogue has the default page “{id}”"));
    let run = Run::unscaled(&format!("every-family-{id}"));
    let recording = run.recording("campaign");
    pages_file(&run, &catalogue.document());
    let initial = 3200u32;
    let landing = run.play(script([opened(&recording), vec![json!({ "resize": [1280, initial] }), frames(2), json!("settle"), frames(2)]]), &[]);
    assert_eq!(landing["app"]["page"]["id"], catalogue.pages[0].id.0.as_str(), "an opened recording lands on the first default page");
    let tab = |label: &str| landing["accessibility"].as_array().unwrap().iter().take_while(|node| node["label"].as_str() != Some(app_shell::access::DASHBOARD)).find(|node| node["role"] == "Button" && node["label"].as_str() == Some(label) && node["bounds"].is_array()).cloned();
    let centre = |node: &Value| {
        let b: Vec<f64> = node["bounds"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0)
    };
    let to_tab = match tab(&page.label) {
        Some(node) => {
            let (x, y) = centre(&node);
            vec![json!({ "click": { "x": x, "y": y } })]
        }
        None => {
            let first = tab(&catalogue.pages[0].label).unwrap_or_else(|| panic!("sidebar lists the first page “{}”", catalogue.pages[0].label));
            let (x, y) = centre(&first);
            vec![json!({ "wheel": { "x": x, "y": y, "dy": -400.0 } }), frames(2), json!({ "press": page.label })]
        }
    };
    let visit = || [to_tab.clone(), vec![frames(2), json!("settle"), frames(1), json!("settle"), frames(1), json!("settle"), frames(1), json!("settle"), frames(2)]].concat();
    let probe = |height: u32, name: &str| -> Value {
        let steps = vec![opened(&recording), vec![json!({ "resize": [1280, height] }), frames(2), json!("settle"), frames(2)], visit(), vec![json!({ "snapshot": run.path(&format!("{name}.json")) })]];
        run.play(script(steps), &[]);
        run.snapshot(&format!("{name}.json"))
    };
    let measured = if id == catalogue.pages[0].id.0.as_str() { landing.clone() } else { probe(initial, "measure") };
    let bottom = measured["dashboard"]["widgets"].as_array().unwrap().iter().map(|w| w["rect"][3].as_f64().unwrap()).fold(0.0, f64::max);
    let tall = initial.max(bottom.ceil() as u32 + 200);
    let probed = if tall > initial { probe(tall, "page") } else { measured };
    assert_eq!(probed["app"]["page"]["id"], page.id.0.as_str(), "pressing “{}” shows its page", page.label);
    let drawn = probed["dashboard"]["widgets"].as_array().unwrap();
    assert!(drawn.len() == page.placements.len() && drawn.iter().all(|w| w["hidden"] == false), "every placed widget of {} is shown in a window {tall} tall: {drawn:#?}", page.label);
    let mut placed: Vec<(String, String)> = probed["app"]["page"]["widgets"].as_array().unwrap().iter().map(|w| (w["kind"].as_str().unwrap().to_owned(), w["view"].as_str().unwrap().to_owned())).collect();
    let mut defaults: Vec<(String, String)> = page.placements.iter().map(|p| (p.view.kind.clone(), p.view.view.clone())).collect();
    placed.sort();
    defaults.sort();
    assert_eq!(placed, defaults, "{} restores every saved view, including alternates of the same widget", page.label);
    let widgets: Vec<(u64, String, f64, f64)> = drawn
        .iter()
        .map(|w| {
            let r: Vec<f64> = w["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
            (w["placement"].as_u64().unwrap(), w["name"].as_str().unwrap().to_owned(), (r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0)
        })
        .collect();
    let mut steps = vec![opened(&recording), vec![json!({ "resize": [1280, tall] }), frames(2), json!("settle"), frames(2)], visit()];
    for (placement, _, x, y) in &widgets {
        steps.push(vec![
            json!({ "move": { "x": x, "y": y } }), frames(2),
            json!({ "click": { "x": x, "y": y } }), frames(1),
            json!({ "key": { "name": "F10", "shift": true } }), frames(2), json!({ "snapshot": run.path(&format!("open-{placement}.json")) }),
            json!({ "key": { "name": "Escape" } }), frames(2),
        ]);
    }
    steps.push(vec![json!({ "draw": true }), frames(1), json!({ "snapshot": run.path("done.json") })]);
    let end = run.play(script(steps), &[]);
    let released: Vec<u64> = end["releases"].as_array().unwrap().iter().filter_map(Value::as_u64).collect();
    let honest = |w: &Value| {
        w["body"] == "picture"
            || w["body"] == "choose"
            || (w["body"] == "not-recorded" && w["reason"].as_str().is_some_and(|why| !why.trim().is_empty()))
    };
    for (placement, name, ..) in &widgets {
        let open = run.snapshot(&format!("open-{placement}.json"));
        assert_eq!(open["popover"].as_u64(), Some(*placement), "{name} on {} opened its own popover", page.label);
        assert!(find(&open, &format!("{name} · {}", app_shell::arrange::popover_name(app_state::frame::Popover::Settings))).is_some(), "and the popover names it: {name}");
        assert!(released.contains(placement), "the press on {name} reached its widget: {released:?}");
    }
    let done = run.snapshot("done.json");
    assert!(done["popover"].is_null(), "Escape closed the last popover on {}", page.label);
    let drawn = done["dashboard"]["widgets"].as_array().unwrap();
    assert!(drawn.iter().all(honest), "every widget of {} drew its data or honestly named why it was not recorded: {drawn:#?}", page.label);
    assert!(drawn.iter().all(|w| w["faults"].as_array().is_none_or(Vec::is_empty)), "no widget of {} faulted: {drawn:#?}", page.label);
}

fn own_copy(run: &Run, recording: &str) -> PathBuf {
    let own = run.dir.join("own.battleplan");
    std::fs::copy(recording, &own).unwrap();
    own
}

fn listing(folder: &Path) -> Vec<PathBuf> {
    let mut out = walk(folder);
    out.sort();
    out
}

fn walk(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                let mut inner = walk(&path);
                inner.push(path);
                inner
            } else {
                vec![path]
            }
        })
        .collect()
}

fn export_theme(to: &Path) -> Value {
    start(json!({ "ExportTheme": { "theme": { "id": "theme-x", "name": "X", "dark": { "canvas": "#0f1114", "accent": "#9aaef0", "glow": "#9aaef0" }, "light": { "canvas": "#fcfcfc", "accent": "#3a55b8", "glow": "#3a55b8" } }, "to": to.to_string_lossy() } }))
}

#[test]
fn opening_a_recording_leaves_a_protected_cache_tree_untouched() {
    app_shell::install();
    let run = Run::new("protected-cache");
    let recording = run.recording("campaign");
    let (game, user) = (run.dir.join("game"), run.dir.join("user"));
    std::fs::create_dir_all(game.join("data")).unwrap();
    std::fs::create_dir_all(&user).unwrap();
    std::fs::write(game.join("hoi4.exe"), b"").unwrap();
    let before = listing(&game);
    let out = run.attempt_in(&game.join("data"), script([opened(&recording)]), &run.dir.join("end.json"), &["--game", game.to_str().unwrap(), "--user", user.to_str().unwrap()]);
    let said = said(&out);
    assert!(!out.status.success() && said.contains(app_shell::publish::DATA_INSIDE), "the start is refused by name: {said}");
    assert_eq!(listing(&game), before, "nothing was created or removed in the game install");

    let end = run.play(script([past_first_run(), vec![json!({ "press": "Settings" }), frames(2)], type_folder("Paradox User Folder", &run.dir.to_string_lossy()), vec![frames(2), json!("settle"), frames(1)]]), &[]);
    assert!(end["app"]["settings"]["folders"]["user"].is_null(), "a folder setting that holds the data folder is refused: {:#}", end["app"]["settings"]["folders"]);
    assert_eq!(shared(&run).user, None, "and is not shared");
    assert!(notices(&end).iter().any(|text| text.contains(app_shell::publish::DATA_INSIDE)), "by name: {:?}", notices(&end));
}

#[test]
fn a_folder_committed_in_the_text_field_cannot_make_its_profile_unopenable() {
    app_shell::install();
    let run = Run::new("typed-folder");
    let typed = run.dir.to_string_lossy().into_owned();
    let steps = script([past_first_run(), vec![json!({ "press": "Settings" }), frames(2)], type_folder("Recordings Folder", &typed), vec![frames(2), json!("settle"), frames(2)]]);
    let end = run.play(steps, &[]);
    assert_ne!(end["app"]["settings"]["folders"]["recordings"], json!(run.dir), "a typed folder that holds the data folder is not taken: {:#}", end["app"]["settings"]["folders"]);
    assert!(!shared_folders(&run).exists() || shared(&run).recordings.is_none(), "nor saved: {:?}", shared(&run));
    assert!(notices(&end).iter().any(|text| text.contains(app_shell::publish::DATA_INSIDE)), "it is refused by name: {:?}", notices(&end));
    let again = run.attempt(script([vec![frames(1)]]), &run.dir.join("again.json"), &[]);
    assert!(again.status.success(), "the profile still opens: {}", String::from_utf8_lossy(&again.stderr));
}

#[test]
fn a_profile_whose_saved_folder_holds_its_data_still_opens_and_says_so() {
    app_shell::install();
    let run = Run::new("set-aside");
    share_folders(&run, Some(&run.dir), None);
    let end = run.play(script([vec![frames(2), json!("settle"), frames(1)]]), &[]);
    let set_aside: Vec<String> = notices(&end).into_iter().filter(|text| text.contains(app_state::app::SET_ASIDE)).collect();
    assert!(set_aside.len() == 1 && set_aside[0].contains("recordings folder") && set_aside[0].contains(&*run.dir.to_string_lossy()), "the notice says which saved folder was set aside: {:?}", notices(&end));
    assert!(end["library"]["watching"].is_null(), "nothing is read from the set-aside folder: {:#}", end["library"]);
    assert_eq!(shared(&run).recordings, Some(run.dir.clone()), "the saved setting itself is left as it was");
}

#[test]
fn a_folder_that_cannot_be_shared_is_not_called_saved_and_is_not_lost_when_the_app_closes() {
    app_shell::install();
    let run = Run::new("unshared-folder");
    let chosen = run.dir.join("elsewhere");
    std::fs::create_dir_all(shared_folders(&run)).unwrap();
    let steps = script([
        past_first_run(),
        vec![json!({ "press": "Settings" }), frames(2)],
        type_folder("Paradox User Folder", &chosen.to_string_lossy()),
        vec![frames(2), json!({ "until-snapshot": { "at": "/app/writes/settings/state", "is": "failed", "seconds": 60.0 } })],
        vec![app(json!({ "Leave": "Close" })), frames(2), json!({ "snapshot": run.path("asked.json") })],
        vec![json!({ "rename": [shared_folders(&run), run.dir.join("in the way")] }), app(json!({ "Leaving": "Save" })), frames(60)],
    ]);
    let end = run.play(steps, &[]);
    let asked = run.snapshot("asked.json");
    assert_eq!(asked["app"]["leaving"]["state"], "asking", "closing names it instead of losing it: {:#}", asked["app"]["leaving"]);
    assert_eq!(end["app"]["leaving"]["state"], "going", "{:#}", end["app"]["leaving"]);
    assert_eq!(shared(&run).user, Some(chosen), "saving again keeps the folder");
}

#[cfg(windows)]
#[test]
fn a_folder_reached_over_the_network_that_holds_the_data_is_refused_when_chosen_and_set_aside_when_saved() {
    use std::path::{Component, Prefix};
    app_shell::install();
    let run = Run::new("network-alias");
    let mut parts = run.dir.components();
    let Some(Component::Prefix(prefix)) = parts.next() else { panic!("a test folder on a drive: {}", run.dir.display()) };
    let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else { panic!("a test folder on a drive: {}", run.dir.display()) };
    let alias = Path::new(&format!(r"\\localhost\{}$\", char::from(drive))).join(parts.filter(|part| matches!(part, Component::Normal(_))).collect::<PathBuf>());
    if !alias.is_dir() {
        eprintln!("this computer does not share its own drives, so {} cannot be asked", alias.display());
        return;
    }
    let answered = |at: &str, is: Value| vec![frames(2), json!({ "until-snapshot": { "at": at, "is": is, "seconds": 60.0 } }), json!("settle"), frames(2)];
    let end = run.play(script([past_first_run(), vec![json!({ "press": "Settings" }), frames(2)], type_folder("Recordings Folder", &alias.to_string_lossy()), answered("/app/awaiting", json!([]))]), &[]);
    assert_ne!(end["app"]["settings"]["folders"]["recordings"], json!(alias), "the folder is not taken: {:#}", end["app"]["settings"]["folders"]);
    assert!(notices(&end).iter().any(|text| text.contains(app_shell::publish::DATA_INSIDE)), "it is refused by name: {:?}", notices(&end));

    share_folders(&run, Some(&alias), None);
    let end = run.play(script([answered("/app/library/state", json!("no-folder"))]), &[]);
    assert!(notices(&end).iter().any(|text| text.contains(app_state::app::SET_ASIDE)), "the same folder, saved earlier, is set aside: {:?}", notices(&end));
    assert_eq!((&end["app"]["library"]["state"], &end["library"]["watching"]), (&json!("no-folder"), &Value::Null), "and nothing is read from it");
    assert_eq!(shared(&run).recordings, Some(alias), "the saved setting itself is left as it was");
}

#[test]
fn a_saved_folder_found_to_hold_the_data_after_the_start_is_set_aside_then() {
    app_shell::install();
    let run = Run::new("set-aside-later");
    let library = run.dir.join("library");
    std::fs::create_dir_all(&library).unwrap();
    share_folders(&run, Some(&library), None);
    let rest = || vec![frames(2), json!("settle"), frames(1)];
    let end = run.play(script([rest(), vec![json!({ "snapshot": run.path("used.json") }), app(json!({ "FolderAside": library }))], rest()]), &[]);
    let used = run.snapshot("used.json");
    assert_eq!((&used["app"]["library"]["state"], &used["library"]["watching"]), (&json!("listed"), &json!(library)), "the folder is used until its check answers");
    let set_aside: Vec<String> = notices(&end).into_iter().filter(|text| text.contains(app_state::app::SET_ASIDE)).collect();
    assert!(set_aside.len() == 1 && set_aside[0].contains("recordings folder") && set_aside[0].contains(&*library.to_string_lossy()), "the notice says which saved folder was set aside: {:?}", notices(&end));
    assert_eq!((&end["app"]["library"]["state"], &end["library"]["watching"]), (&json!("no-folder"), &Value::Null), "nothing more is read from it");
    assert_eq!(shared(&run).recordings, Some(library), "the saved setting itself is left as it was");
}

#[test]
fn a_chosen_folder_that_is_refused_does_not_take_another_one_with_it() {
    app_shell::install();
    let run = Run::new("two-folders");
    let library = run.dir.join("library");
    std::fs::create_dir_all(&library).unwrap();
    let end = run.play(script([
        past_first_run(),
        vec![json!({ "press": "Settings" }), frames(2), json!("hold-saves")],
        type_folder("Paradox User Folder", &run.dir.to_string_lossy()),
        type_folder("Recordings Folder", &library.to_string_lossy()),
        vec![frames(2), json!("release-saves"), frames(1), json!("settle"), frames(2)],
    ]), &[]);
    let folders = &end["app"]["settings"]["folders"];
    assert_eq!((&folders["user"], &folders["recordings"]), (&Value::Null, &json!(library)), "only the folder that holds the data is refused: {:?}", notices(&end));
    assert!(notices(&end).iter().any(|text| text.starts_with(&*run.dir.to_string_lossy()) && text.contains(app_shell::publish::DATA_INSIDE)), "and the notice names it: {:?}", notices(&end));
}

#[test]
fn a_blocked_folder_identity_check_does_not_stop_the_next_input_turn() {
    app_shell::install();
    let run = Run::new("blocked-folder");
    let chosen = run.dir.join("elsewhere");
    let steps = script([
        past_first_run(),
        vec![json!({ "press": "Settings" }), frames(2), json!("hold-saves")],
        type_folder("Paradox User Folder", &chosen.to_string_lossy()),
        vec![frames(2), json!({ "press": "Appearance" }), frames(2), json!({ "snapshot": run.path("held.json") }), json!("release-saves"), frames(1), json!("settle"), frames(2)],
    ]);
    let end = run.play(steps, &[]);
    let held = run.snapshot("held.json");
    assert_eq!(held["app"]["location"], json!({ "Settings": "Appearance" }), "the press after the folder change was taken while its check was held");
    assert!(held["app"]["awaiting"].as_array().unwrap().iter().any(|awaited| awaited["for"] == "Folders"), "the check waits on a worker: {:#}", held["app"]["awaiting"]);
    assert!(held["app"]["settings"]["folders"]["user"].is_null(), "the folder is not taken before its check answers");
    assert_eq!(end["app"]["settings"]["folders"]["user"], json!(chosen), "and is taken once it does: {:?}", notices(&end));
}

#[test]
fn a_change_to_the_shared_folders_is_noticed_while_idle_and_a_stuck_check_does_not_stop_the_frames() {
    app_shell::install();
    let run = Run::new("stuck-check");
    let (changed, chosen) = (config(&run).join("changed.json"), run.dir.join("elsewhere"));
    let folders = replay_settings::shared_folders::SharedFolders { user: Some(chosen.clone()), ..Default::default() };
    std::fs::write(&changed, serde_json::to_vec(&folders).unwrap()).unwrap();
    let go = |section: &str| app(json!({ "Go": { "Settings": section } }));
    let steps = script([
        past_first_run(),
        vec![json!("settle"), json!("hold-pool"), json!({ "rename": [changed, shared_folders(&run)] }), json!({ "wait": 2500 })],
        vec![go("Folders"), frames(2), json!({ "snapshot": run.path("held.json") }), json!("release-pool"), json!({ "rest-until": { "label": chosen, "seconds": 60 } })],
    ]);
    let end = run.play(steps, &[]);
    let held = run.snapshot("held.json");
    assert_eq!(held["app"]["location"], json!({ "Settings": "Folders" }), "the frames went on while the workers were held");
    assert_ne!(held["app"]["settings"]["folders"]["user"], json!(chosen), "a worker looks at the file, not the frame");
    assert_eq!(end["app"]["settings"]["folders"]["user"], json!(chosen), "the change is taken once the check answers: {:?}", notices(&end));
    assert_eq!(end["filesTouchedOnFrame"], 0, "no file was touched on the frame thread");
}

#[test]
fn the_key_bindings_page_shows_another_folder_s_keys_as_soon_as_they_are_read() {
    app_shell::install();
    let run = Run::new("keys-of-another-folder");
    let game = run.dir.join("game");
    std::fs::create_dir_all(game.join("keybinds")).unwrap();
    std::fs::write(game.join("keybinds/00_keybinds.txt"), "camera_pan_up = {\n\tprimary = \"w\"\n}\n").unwrap();
    let user = |key: &str| {
        let folder = run.dir.join(format!("user-{key}"));
        std::fs::create_dir_all(folder.join("keybind_profiles")).unwrap();
        std::fs::write(folder.join("settings.txt"), "keybind_profile=\"own\"\n").unwrap();
        std::fs::write(folder.join("keybind_profiles/own.txt"), format!("camera_pan_up = {{\n\tprimary = \"{key}\"\n}}\n")).unwrap();
        type_folder("Paradox User Folder", folder.to_str().unwrap())
    };
    let bound = |key: &str| format!("Change {}, {key}", app_state::keys::Action::PanUp.label());
    let go = |section: &str| vec![frames(2), app(json!({ "Go": { "Settings": section } })), frames(2)];
    let shown = |key: &str| vec![json!({ "rest-until": { "label": bound(key), "seconds": 60 } })];
    let steps = script([past_first_run(), go("Folders"), user("i"), go("KeyBindings"), shown("I"), go("Folders"), user("k"), go("KeyBindings"), shown("K")]);
    let end = run.play(steps, &["--game", game.to_str().unwrap()]);
    assert!(!labels(&end).contains(&bound("I")), "the first folder's key is no longer shown");
}

#[test]
fn output_aliases_preserve_the_open_recording_and_protected_folders() {
    app_shell::install();
    let run = Run::new("aliases");
    let recording = run.recording("campaign");
    let own = own_copy(&run, &recording);
    let original = std::fs::read(&own).unwrap();
    let alias = run.dir.join("alias.json");
    std::fs::hard_link(&own, &alias).unwrap();
    let out = run.attempt(script([opened(own.to_str().unwrap()), vec![json!({ "snapshot": alias.to_string_lossy() })]]), &run.dir.join("end.json"), &[]);
    let said = said(&out);
    assert!(!out.status.success() && said.contains(app_shell::io::RECORDING_DESTINATION), "a hard link to the open recording is the recording: {said}");
    assert_eq!(std::fs::read(&own).unwrap(), original, "the open recording is intact");

    let (user, library) = (run.dir.join("user"), run.dir.join("library"));
    std::fs::create_dir_all(&user).unwrap();
    std::fs::create_dir_all(&library).unwrap();
    let link = run.dir.join("through");
    link_folder(&link, &user);
    let export = |to: &Path, name: &str| vec![frames(1), export_theme(to), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path(name) }), app(json!({ "Files": "Dismiss" })), frames(1)];
    let through = link.join("new").join("out.json");
    let upper = library.join("Copy.BATTLEPLAN");
    run.play(script([export(&through, "through.json"), export(&upper, "upper.json")]), &["--game", run.dir.join("game").to_str().unwrap(), "--user", user.to_str().unwrap(), "--library", library.to_str().unwrap()]);
    for name in ["through.json", "upper.json"] {
        let failed = run.snapshot(name)["fileFailure"].as_str().unwrap_or("").to_owned();
        assert!(failed.contains(app_shell::io::RECORDING_DESTINATION), "{name}: {failed}");
    }
    assert!(listing(&user).is_empty(), "nothing was created inside the protected folder through the link: {:?}", listing(&user));
    assert!(!upper.exists());
}

#[cfg(windows)]
pub fn link_folder(link: &Path, target: &Path) {
    let status = Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(link).arg(target).stdout(std::process::Stdio::null()).status().unwrap();
    assert!(status.success());
}

#[cfg(not(windows))]
pub fn link_folder(link: &Path, target: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[test]
fn pending_exports_respect_saved_and_newly_selected_protected_folders() {
    app_shell::install();
    let run = Run::new("pending-protection");
    let (saved_game, session_game, picked) = (run.dir.join("saved-game"), run.dir.join("session-game"), run.dir.join("picked"));
    for folder in [&saved_game, &session_game, &picked] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let mut saved = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    saved["folders"]["game"] = json!(saved_game.to_string_lossy());
    let steps = script([
        vec![
            frames(1), app(json!({ "Settings": saved })), frames(1), json!("settle"), frames(1),
            export_theme(&saved_game.join("out.json")), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("saved.json") }), app(json!({ "Files": "Dismiss" })), frames(1),
            app(json!({ "Go": "Map" })), frames(1), json!({ "press": "Settings" }), frames(2),
            json!("hold-files"), export_theme(&picked.join("out.json")), frames(1),
        ],
        type_folder("Paradox User Folder", &picked.to_string_lossy()),
        vec![frames(1), json!("release-files"), frames(1), json!("settle"), frames(2)],
    ]);
    let end = run.play(steps, &["--game", session_game.to_str().unwrap(), "--user", run.dir.join("session-user").to_str().unwrap()]);
    let failed = |snapshot: &Value| snapshot["fileFailure"].as_str().unwrap_or("").to_owned();
    assert!(failed(&run.snapshot("saved.json")).contains(app_shell::io::RECORDING_DESTINATION), "the saved game folder stays protected under a session override: {}", failed(&run.snapshot("saved.json")));
    assert!(failed(&end).contains(app_shell::io::RECORDING_DESTINATION), "a folder chosen while the export waited protects it: {}", failed(&end));
    assert!(!saved_game.join("out.json").exists() && !picked.join("out.json").exists());
}

#[test]
fn a_failed_theme_export_preserves_the_previous_file() {
    app_shell::install();
    let run = Run::new("failed-export");
    let to = run.dir.join("theme.json");
    std::fs::write(&to, b"previous").unwrap();
    let before: Vec<PathBuf> = listing(&run.dir);
    let end = run.play(script([vec![frames(1), json!({ "fail-writes": 1 }), export_theme(&to), frames(1), json!("settle"), frames(2)]]), &[]);
    assert!(!end["fileFailure"].as_str().unwrap_or("").is_empty(), "the failure is named");
    assert_eq!(std::fs::read(&to).unwrap(), b"previous", "the previous export is untouched");
    let beside: Vec<PathBuf> = listing(&run.dir).into_iter().filter(|path| path.parent() == Some(run.dir.as_path()) && !before.contains(path) && path.is_file() && !path.ends_with("end.json") && !path.ends_with("script.json")).collect();
    assert!(beside.is_empty(), "no staged file is left beside it: {beside:?}");
}

#[test]
fn stopping_a_dispatched_export_before_it_runs_preserves_the_destination() {
    app_shell::install();
    let run = Run::new("stopped-export");
    let to = run.dir.join("theme.json");
    std::fs::write(&to, b"previous").unwrap();
    let steps = script([vec![frames(1), json!("hold-saves"), export_theme(&to), frames(2), json!({ "snapshot": run.path("dispatched.json") }), app(json!({ "Files": "Cancel" })), frames(1), json!("release-saves"), frames(1), json!("settle"), frames(2)]]);
    let end = run.play(steps, &[]);
    assert!(run.snapshot("dispatched.json")["files"]["queued"] == 0, "the lane had dispatched the export: {:#}", run.snapshot("dispatched.json")["files"]);
    assert_eq!(std::fs::read(&to).unwrap(), b"previous", "a stopped export publishes nothing");
    assert_eq!(end["app"]["files"], "idle");
}

#[test]
fn a_second_instance_on_a_data_folder_in_use_is_refused_by_name() {
    app_shell::install();
    use std::io::{BufRead, Write};
    let run = Run::new("second-instance");
    let script_path = run.dir.join("first.json");
    std::fs::write(&script_path, serde_json::to_vec(&script([vec![frames(1), json!({ "say": "ready" }), json!("wait-input"), frames(1)]])).unwrap()).unwrap();
    let elsewhere = run.dir.join("elsewhere");
    let mut command = Command::new(battleplan());
    command.arg("--headless").arg("--data").arg(run.data()).arg("--script").arg(&script_path).arg("--size").arg("640x400");
    for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
        command.env(name, &elsewhere);
    }
    let mut first = command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    let mut said = String::new();
    std::io::BufReader::new(first.stdout.as_mut().unwrap()).read_line(&mut said).unwrap();
    if said.trim() != "ready" {
        let ended = first.wait_with_output().unwrap();
        panic!("the first instance is running: {said:?} {}", String::from_utf8_lossy(&ended.stderr));
    }
    let second = run.attempt(script([vec![frames(1)]]), &run.dir.join("second.json"), &[]);
    first.stdin.as_mut().unwrap().write_all(b"go\n").unwrap();
    let done = first.wait_with_output().unwrap();
    assert!(done.status.success(), "the first instance ends normally: {}", String::from_utf8_lossy(&done.stderr));
    let refused = self::said(&second);
    assert!(!second.status.success() && refused.contains(app_shell::io::IN_USE), "the second is refused by name: {refused}");
    assert!(run.attempt(script([vec![frames(1)]]), &run.dir.join("third.json"), &[]).status.success(), "once the first has ended, the folder is free again");
}

#[test]
fn the_whole_playback_pill_is_centred_in_the_header_with_or_without_the_sidebar() {
    app_shell::install();
    let run = Run::new("playback-centre");
    let recording = run.recording("campaign");
    let width = 1500_u32;
    let collapsed = run.play(script([opened(&recording), vec![
        json!({ "resize": [width, 850] }), frames(2), json!("settle"),
        json!({ "snapshot": run.path("docked.json") }),
        json!({ "press": app_shell::chrome::HIDE_SIDEBAR }), frames(30), json!("settle"),
    ]]), &[]);
    let docked = run.snapshot("docked.json");
    let sidebar = rect(find(&docked, app_shell::chrome::RESIZE_SIDEBAR).unwrap()).unwrap();
    assert!(find(&collapsed, app_shell::chrome::RESIZE_SIDEBAR).is_none());
    for (snapshot, left) in [(&docked, sidebar[2]), (&collapsed, 0.0)] {
        let bounds = |label| find(snapshot, label).and_then(rect).unwrap_or_else(|| panic!("missing {label}"));
        let play = bounds(app_shell::chrome::REPLAY);
        let steps = bounds(app_shell::frame::input::SPEED_LEVELS);
        let speed = bounds(app_state::speeds::Surface::Pages.speed_name());
        let right = bounds(app_shell::frame::input::CLOSE_WINDOW)[2];
        assert!((play[0].midpoint(speed[2]) - left.midpoint(right)).abs() <= 0.5);
        assert!(play[2] <= steps[0] && steps[2] <= speed[0]);
        assert!(speed[2] < bounds(app_shell::frame::input::EXPORT_PAGE)[0]);
    }
}

#[test]
fn the_ready_map_keeps_the_playback_pill_centred_and_every_tool_reachable() {
    use app_shell::frame::{self, Ctl, Tool};
    use scene_style::{FamilyStyles, Scale, Theme, Tokens};

    app_shell::install();
    let text = scene_text::TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let kit = app_shell::components::Kit::new(&tokens, &styles, false);
    let sidebar = f32::from(app_state::settings::Settings::default().sidebar.width);
    let tools = frame::Tools { restart: false, popout: Some(false), full_screen: true, camera: Some((0, false)), overlays: false, export: true, muted: Some(false), pane_cut: None };
    let list = tools.list();
    let transport = frame::Transport {
        playing: false, can_play: true, replays: false, open: true, speed: "2 h/s".into(), speed_name: app_state::speeds::Surface::Map.speed_name(),
        speed_open: false, paused_by: 0.0, speed_was: None, steps: Default::default(),
    };
    let model = frame::Model {
        location: app_state::app::Location::Map, narrow: false, maximised: false, full_screen: false, brand: None, timeline: None,
        side: Some(frame::Side {
            width: sidebar, range: app_shell::chrome::sidebar_widths(1.0), shown: 1.0, float: frame::Float::Docked, campaign: None, tint_at: None,
            map_current: true, analytics_open: false, pages: Vec::new(), archive: false, library: Default::default(), sole: None, settings_current: false, icons: Default::default(),
        }),
        bar: frame::Bar {
            sidebar_shown: true, breadcrumb: None, country: None, transport: Some(transport), history: None, page_actions: frame::PageActions::None,
            aircraft: None, note: None, exporting: None, agent: None, tools: Some(tools), notices: None, actions_shown: 1.0, actions_was: None,
        },
    };
    for width in [1000.0, 1200.0, 1700.0] {
        let layout = frame::lay_out(&model, (width, 850.0), &kit, &text, &frame::Scroll::default(), false);
        let play = layout.rect_of(Ctl::Play).unwrap();
        let speed = layout.rect_of(Ctl::Speed).unwrap();
        assert!((play.x0.midpoint(speed.x1) - sidebar.midpoint(width)).abs() <= 0.5, "{width}: {play:?} {speed:?}");
        assert!(speed.x1 < layout.rect_of(Ctl::Tool(Tool::Settings)).unwrap().x0);
        assert_eq!(layout.rect_of(Ctl::More).is_some(), !layout.folded.is_empty());
        assert_eq!(layout.folded.is_empty(), width == 1700.0);
        for &tool in &list {
            assert_ne!(layout.rect_of(Ctl::Tool(tool)).is_some(), layout.folded.contains(&tool));
        }
    }
}

#[test]
fn a_narrow_window_draws_the_transport_without_a_panic() {
    app_shell::install();
    let run = Run::new("narrow");
    let recording = run.recording("campaign");
    run.play(script([opened(&recording), vec![json!({ "resize": [320, 200] }), frames(2), json!("settle"), frames(2)]]), &[]);
}

#[test]
fn close_finishes_with_a_named_error_when_a_save_never_replies() {
    app_shell::install();
    let run = Run::new("stuck-save");
    let mut changed = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    changed["appearance"]["scheme"] = json!("Light");
    let out = run.attempt(script([vec![frames(1), json!({ "finish-budget": 0 }), json!("hold-saves"), app(json!({ "Settings": changed })), frames(1)]]), &run.dir.join("end.json"), &[]);
    let said = said(&out);
    assert!(!out.status.success(), "ending with a save that never replies is a failure: {said}");
    assert!(said.contains(app_shell::shell::NOT_SETTLED) && said.contains(app_shell::shell::HELD_BY_SCRIPT) && said.contains("Settings"), "named, with what was still being saved: {said}");
}

#[test]
fn a_folder_chosen_right_before_closing_is_checked_and_saved_before_the_app_ends() {
    app_shell::install();
    let run = Run::new("folder-then-close");
    let chosen = run.dir.join("chosen game");
    let mut changed = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    changed["folders"]["game"] = json!(chosen);
    let stuck = run.attempt(script([vec![frames(1), json!({ "finish-budget": 0 }), json!("hold-saves"), app(json!({ "Settings": changed.clone() })), frames(1)]]), &run.dir.join("stuck.json"), &[]);
    let said = said(&stuck);
    assert!(!stuck.status.success() && said.contains(app_shell::shell::NOT_SETTLED) && said.contains("Folders"), "a check that never replies is named, for the folder is not saved without it: {said}");
    let closed = run.play(script([vec![frames(1), app(json!({ "Settings": changed })), app(json!({ "Leave": "Close" })), frames(60)]]), &[]);
    assert_eq!(closed["app"]["settings"]["folders"]["game"], json!(chosen), "the folder is taken while the app closes: {:?} {:#}", notices(&closed), closed["app"]["awaiting"]);
    let saved: Value = serde_json::from_slice(&std::fs::read(config(&run).join("settings.json")).unwrap()).unwrap();
    assert_eq!(saved["document"]["folders"]["game"], json!(chosen), "and saved before it ends");
}

#[test]
fn a_read_that_never_replies_neither_holds_up_closing_nor_makes_it_a_failure() {
    app_shell::install();
    let run = Run::new("stuck-read");
    let recording = run.recording("campaign");
    let mut changed = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    changed["appearance"]["scheme"] = json!("Light");
    let steps = script([vec![frames(1), json!("hold-pool"), app(json!({ "Load": recording })), app(json!({ "Settings": changed })), frames(1), app(json!({ "Files": { "Start": { "ImportTheme": { "from": run.dir.join("theme.json") } } } })), frames(1), app(json!({ "Leave": "Close" })), frames(60)]]);
    let out = run.attempt(steps, &run.dir.join("end.json"), &[]);
    let said = said(&out);
    assert!(out.status.success(), "closing waits for no read, however long it would take: {said}");
    assert!(!said.contains(app_shell::shell::NOT_SETTLED), "and says nothing when nothing is left to save: {said}");
    let end = run.snapshot("end.json");
    assert_eq!(end["app"]["leaving"]["state"], "going", "{:#}", end["app"]["leaving"]);
    assert_eq!(end["app"]["campaigns"][0]["state"], "opening", "the campaign was still being read: {:#}", end["app"]["campaigns"]);
    assert_ne!(end["app"]["files"], "idle", "and so was the theme to import");
    let saved: Value = serde_json::from_slice(&std::fs::read(config(&run).join("settings.json")).unwrap()).unwrap();
    assert_eq!(saved["document"]["appearance"]["scheme"], "Light", "the change made behind the stuck read was saved");
}

#[test]
fn native_close_reaches_its_deadline_for_a_locked_save_or_unanswered_spawn() {
    app_shell::install();
    let run = Run::new("closing-deadline");
    let mut changed = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    changed["appearance"]["scheme"] = json!("Light");
    let hidden_seconds = 11;
    let steps = script([vec![frames(1), json!({ "finish-budget": 0 }), json!("hold-saves"), app(json!({ "Settings": changed })), frames(1), app(json!({ "Leave": "Close" })), frames(1), json!("hide"), json!({ "frames": { "count": hidden_seconds * 60, "dt": 1.0 / 60.0 } })]]);
    let out = run.attempt(steps, &run.dir.join("end.json"), &[]);
    let said = said(&out);
    let end = run.snapshot("end.json");
    assert_eq!(end["app"]["leaving"]["state"], "going", "the closing deadline ran while the window was hidden: {:#}", end["app"]["leaving"]);
    assert!(!out.status.success() && said.contains(app_shell::shell::UNFINISHED) && said.contains("the save of the settings"), "the save still outstanding at the deadline is named: {said}");
}

#[test]
fn driver_failure_preserves_the_latest_edit_in_both_modes() {
    app_shell::install();
    let mut first = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    first["appearance"]["scheme"] = json!("Light");
    let mut latest = first.clone();
    latest["sidebar"]["shown"] = json!(false);
    let edits = || vec![frames(1), json!("hold-files"), app(json!({ "Settings": first.clone() })), frames(1), app(json!({ "Settings": latest.clone() }))];
    let saved = |run: &Run| -> Value { serde_json::from_slice::<Value>(&std::fs::read(config(run).join("settings.json")).unwrap_or_else(|error| panic!("the settings were not saved: {error}"))).unwrap()["document"].clone() };

    let run = Run::new("driver-failure-headless");
    let out = run.attempt(script([edits(), vec![json!({ "snapshot": run.dir.join("elsewhere").to_string_lossy() })]]), &run.dir.join("end.json"), &[]);
    assert!(!out.status.success(), "the failing step is reported");
    assert_eq!(saved(&run)["sidebar"]["shown"], json!(false), "headless: the edit queued just before the failing step was applied and saved");

    let run = Run::new("driver-failure-windowed");
    let script_path = run.dir.join("failing.json");
    std::fs::write(&script_path, serde_json::to_vec(&script([vec![json!({ "scratch": run.dir.to_string_lossy() })], edits(), vec![frames(1), json!({ "until": { "label": "Nothing is called this", "frames": 3 } })]])).unwrap()).unwrap();
    let elsewhere = run.dir.join("elsewhere");
    let mut command = Command::new(battleplan());
    command.arg("--data").arg(run.data()).arg("--script").arg(&script_path).arg("--size").arg("640x400");
    for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
        command.env(name, &elsewhere);
    }
    let out = command.output().unwrap();
    assert!(!out.status.success() && said(&out).contains("did not appear within 3 frames"), "the windowed failure is reported: {}", said(&out));
    assert_eq!(saved(&run)["sidebar"]["shown"], json!(false), "windowed: the second edit, waiting behind the first save, was still saved");
}

#[test]
fn an_unconfirmed_document_save_is_reported() {
    app_shell::install();
    let run = Run::new("unconfirmed-save");
    let steps = script([vec![frames(1), json!({ "press": "Settings" }), frames(2), json!({ "press": "Appearance" }), frames(2), json!({ "unconfirm-writes": 1 }), json!({ "press": LIGHT }), frames(1), json!("settle"), frames(1), json!({ "snapshot": run.path("saved.json") })]]);
    let out = run.attempt(steps, &run.dir.join("end.json"), &[]);
    let notices = notices(&run.snapshot("saved.json"));
    assert!(notices.iter().any(|text| text.contains(app_shell::shell::UNCONFIRMED) && text.contains("settings") && text.contains(app_shell::shell::UNCONFIRMED_BY_SCRIPT)), "the app says the save was made but not confirmed: {notices:?}");
    let said = said(&out);
    assert!(!out.status.success() && said.contains(app_shell::shell::UNCONFIRMED) && said.contains("settings"), "and the run's end names it: {said}");
}

#[test]
fn script_exit_reports_the_final_save_failure_and_drains_after_output_errors() {
    app_shell::install();
    let run = Run::new("final-save");
    std::fs::create_dir_all(config(&run).join("settings.json")).unwrap();
    let mut changed = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    changed["appearance"]["scheme"] = json!("Light");
    let out = run.attempt(script([vec![frames(1), app(json!({ "Settings": changed.clone() })), frames(1)]]), &run.dir.join("end.json"), &[]);
    let said = said(&out);
    assert!(!out.status.success() && said.contains(app_shell::shell::NOT_SAVED) && said.contains("settings"), "the failed last save is named: {said}");

    let run = Run::new("after-output-error");
    let out = run.attempt(script([vec![frames(1), json!("hold-files"), app(json!({ "Settings": changed })), frames(1), json!({ "snapshot": run.dir.join("elsewhere").to_string_lossy() }), frames(1)]]), &run.dir.join("end.json"), &[]);
    assert!(!out.status.success(), "the output error is reported");
    let saved: Value = serde_json::from_slice(&std::fs::read(config(&run).join("settings.json")).unwrap()).unwrap();
    assert_eq!(saved["document"]["appearance"]["scheme"], "Light", "the change queued before the error was still saved: {saved:#}");
}

#[test]
fn windowed_until_reports_a_missing_label_at_its_frame_limit() {
    app_shell::install();
    let run = Run::new("windowed-until");
    let script_path = run.dir.join("until.json");
    std::fs::write(&script_path, serde_json::to_vec(&script([vec![frames(1), json!({ "until": { "label": "Nothing is called this", "frames": 5 } })]])).unwrap()).unwrap();
    let elsewhere = run.dir.join("elsewhere");
    let mut command = Command::new(battleplan());
    command.arg("--data").arg(run.data()).arg("--script").arg(&script_path).arg("--size").arg("640x400");
    for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
        command.env(name, &elsewhere);
    }
    let out = command.output().unwrap();
    let said = said(&out);
    assert!(!out.status.success() && said.contains("did not appear within 5 frames"), "the windowed until stops at its limit by name: {said}");
}

#[test]
fn windowed_until_does_not_spend_its_frame_budget_on_idle_iterations() {
    app_shell::install();
    let run = Run::new("windowed-until-drawn");
    let script_path = run.dir.join("until.json");
    std::fs::write(&script_path, serde_json::to_vec(&script([vec![frames(1), json!({ "until": { "label": "Nothing is called this", "frames": 20 } })]])).unwrap()).unwrap();
    let elsewhere = run.dir.join("elsewhere");
    let mut command = Command::new(battleplan());
    command.arg("--data").arg(run.data()).arg("--script").arg(&script_path).arg("--size").arg("640x400");
    for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
        command.env(name, &elsewhere);
    }
    let said = said(&command.output().unwrap());
    let drawn: u64 = said.split("waited through ").nth(1).and_then(|rest| rest.split(' ').next()).and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("the failure says how many frames were drawn: {said}"));
    assert!(drawn >= 20, "every frame of the budget was a drawn frame: {said}");
}

#[test]
fn a_hidden_expired_deadline_returns_to_idle() {
    app_shell::install();
    let run = Run::new("idle-hidden");
    let recording = run.recording("campaign");
    let steps = script([opened(&recording), vec![frames(1), json!("hide"), frames(240), json!({ "snapshot": run.path("hidden.json") })]]);
    run.play(steps, &[]);
    let hidden = run.snapshot("hidden.json");
    assert!(hidden["nextDue"].as_f64().is_none_or(|due| due > 0.0), "a hidden window has no deadline already due: {} {}", hidden["nextDue"], hidden["dueFor"]);
}

fn diagnostics_report(snapshot: &Value) -> Value {
    let text = snapshot["accessibility"].as_array().unwrap().iter().filter_map(|n| n["value"].as_str()).find(|v| v.contains("\"versions\"")).expect("the diagnostics text is on the page").to_owned();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn copying_diagnostics_twice_does_not_embed_the_first_copy() {
    app_shell::install();
    use app_shell::settings_page::COPY_REPORT as COPY;
    let run = Run::new("copy-twice");
    let end = run.play(script([vec![frames(1), app(json!({ "Go": { "Settings": "About" } })), frames(2), json!({ "press": COPY }), frames(2), json!({ "press": COPY }), frames(2)]]), &[]);
    let copied: Value = serde_json::from_str(end["copied"].as_str().unwrap()).unwrap();
    assert!(copied["versions"].is_object() && copied["failures"].is_array(), "a Diagnostics report was copied");
    assert!(copied.get("app").is_none() && copied.get("copied").is_none_or(Value::is_null), "the copy does not carry snapshot state or the previous copy: {copied}");
}

#[test]
fn diagnostics_distinguishes_an_unreadable_cache_from_an_empty_one_and_refreshes_it() {
    app_shell::install();
    let run = Run::new("cache-size");
    let open = || vec![app(json!({ "Go": { "Settings": "About" } })), frames(2), json!("settle"), frames(2)];
    let leave = || vec![app(json!({ "Go": { "Settings": "Folders" } })), frames(2)];
    let show = || vec![json!({ "press": app_shell::settings_page::SHOW_REPORT }), frames(2)];
    let probe_and_measure = 2;
    let steps = script([vec![frames(1), json!({ "fail-jobs": probe_and_measure })], open(), show(), vec![json!({ "snapshot": run.path("failed.json") })], leave(), open(), vec![json!({ "snapshot": run.path("first.json") })], leave()]);
    run.play(steps, &[]);
    let failed = diagnostics_report(&run.snapshot("failed.json"));
    assert!(failed["cache"]["bytes"].is_null() && failed["cache"]["failed"].is_string(), "a measure that failed is not a size: {:#}", failed["cache"]);
    let first = diagnostics_report(&run.snapshot("first.json"));
    let before = first["cache"]["bytes"].as_u64().expect("measured again on entering");
    std::fs::write(config(&run).join("grown.bin"), vec![0u8; 1 << 20]).unwrap();
    let again = run.play(script([open(), show(), vec![json!({ "snapshot": run.path("again.json") })]]), &[]);
    drop(again);
    let after = diagnostics_report(&run.snapshot("again.json"))["cache"]["bytes"].as_u64().unwrap();
    assert!(after >= before + (1 << 20), "the size is measured again, not kept: {before} then {after}");
}

#[test]
fn the_appearance_page_offers_no_control_whose_value_nothing_reads() {
    app_shell::install();
    use app_state::settings::Settings;
    let run = Run::new("appearance-controls");
    let end = run.play(script([vec![frames(1), app(json!({ "Go": { "Settings": "Appearance" } })), frames(3)]]), &[]);
    let offered = appearance_controls(end["accessibility"].as_array().unwrap());
    let listed: Vec<&str> = APPEARANCE_CONTROLS.iter().map(|(label, ..)| *label).collect();
    assert_eq!(offered, listed, "every control the Appearance page offers is listed with what it drives");

    let mut base = Settings::default();
    base.themes = vec![probe_theme()];
    for (label, change, drives, read) in APPEARANCE_CONTROLS {
        let mut changed = base.clone();
        change(&mut changed);
        assert_ne!(changed, base, "{label}: the change is a change");
        match read {
            Driven::By(read) => {
                let (was, now) = (read(&base), read(&changed));
                assert!(was.is_some() && now.is_some(), "{label}: both settings resolve");
                assert_ne!(was, now, "{label} drives {drives}, and changing it changes that");
            }
            Driven::Source(source, read) => assert!(source.contains(read), "{label} drives {drives}"),
        }
    }
}

#[test]
fn appearance_control_coverage_detects_an_unread_checkbox_and_inert_chart_motion() {
    app_shell::install();
    use app_state::settings::{ChartMotion, Settings};
    let node = |depth: u64, role: &str, label: Option<&str>, value: Option<&str>| json!({ "depth": depth, "role": role, "label": label, "value": value });
    let tree = vec![
        node(1, "Dialog", Some("Settings"), None),
        node(2, "Button", Some(app_shell::settings_page::CLOSE_SETTINGS), None),
        node(2, "Label", None, Some("Themes")),
        node(3, "TextRun", None, Some("Themes")),
        node(2, "Slider", Some("Glass"), None),
        node(2, "SpinButton", None, Some("78.0")),
        node(2, "CheckBox", Some("Large header flag"), None),
        node(2, "Button", Some("Something new"), None),
    ];
    assert_eq!(appearance_controls(&tree), ["Glass", "Large header flag", "Something new"], "a checkbox and a stray button are controls the table must name");

    let tokens = |settings: &Settings| app_shell::style::styled(&app_shell::style::theme(settings, scene_style::Mode::Dark).unwrap(), 1.0).unwrap().tokens;
    let plain = tokens(&Settings::default());
    let mut cinematic = Settings::default();
    cinematic.appearance.chart_motion = ChartMotion::Cinematic;
    let scaled = tokens(&cinematic);
    let inert = scene_style::Tokens { appearance: scaled.appearance, ..plain.clone() };
    assert_ne!(chart_motion_drives(&scaled), chart_motion_drives(&plain), "chart motion drives the chart durations and followers");
    assert_eq!(chart_motion_drives(&inert), chart_motion_drives(&plain), "a choice that only echoes itself in the tokens drives nothing");
}

enum Driven {
    By(fn(&app_state::settings::Settings) -> Option<String>),
    Source(&'static str, &'static str),
}

fn probe_theme() -> app_state::settings::Theme {
    let mut probe = app_state::settings::Theme { id: "probe".into(), name: "Probe".into(), ..app_state::look::built_in_theme(app_state::look::reference()) };
    probe.dark.as_deref_mut().unwrap().glow = "#ff8800".into();
    probe.light.as_deref_mut().unwrap().glow = "#ff8800".into();
    probe
}

fn tokens_of(settings: &app_state::settings::Settings, mode: scene_style::Mode) -> Option<scene_style::Tokens> {
    app_shell::style::theme(settings, mode).and_then(|theme| app_shell::style::styled(&theme, 1.0)).ok().map(|styled| styled.typed(app_shell::style::Look::of(settings, (true, false), 1.0).typography).tokens)
}

fn chart_motion_drives(tokens: &scene_style::Tokens) -> String {
    format!("{:?} {:?}", tokens.motion, tokens.followers)
}

const APPEARANCE_CONTROLS: [(&str, fn(&mut app_state::settings::Settings), &str, Driven); 10] = {
    use app_state::settings::{ChartMotion, FrameRate, Motion, Scheme, Transparency};
    use scene_style::Mode;
    [
        ("Colour Scheme", |s| s.appearance.scheme = Scheme::Light, "the mode drawn", Driven::By(|s| Some(format!("{:?}", app_shell::style::theme_mode(s, true))))),
        ("Theme", |s| s.appearance.theme = "atlas".into(), "the theme built, or its refusal by name", Driven::By(|s| Some(format!("{:?}", app_shell::style::theme(s, Mode::Dark).map(|t| *t.inputs()))))),
        ("Motion", |s| s.appearance.motion = Motion::Reduced, "whether motion is cut", Driven::By(|s| Some(app_shell::style::reduced(s, false).to_string()))),
        ("Transparency", |s| s.appearance.transparency = Transparency::Off, "whether glass is drawn", Driven::By(|s| Some(app_shell::style::glass(s, true).to_string()))),
        ("Chart Motion", |s| s.appearance.chart_motion = ChartMotion::Cinematic, "the chart durations and followers", Driven::By(|s| tokens_of(s, Mode::Dark).map(|t| chart_motion_drives(&t)))),
        ("Smooth Number Transitions", |s| s.appearance.smooth_numbers = false, "the digit fade during playback", Driven::By(|s| tokens_of(s, Mode::Dark).map(|t| format!("{:?}", t.number_transition())))),
        ("Playback Frame Rate", |s| s.appearance.frame_rate = FrameRate::Uncapped, "the dashboard clock's frame rate (shell::frame_rate)", Driven::Source(include_str!("../../../app-runtime/src/shell.rs"), "settings.appearance.frame_rate")),
        ("Font Size", |s| s.typography.size = 20, "the type sizes", Driven::By(|s| tokens_of(s, Mode::Dark).map(|t| format!("{:?}", t.type_scale.body)))),
        ("Interface Scale", |s| s.map.interface_scale = 125, "the whole interface's zoom, held to what the window fits (App::interface_scale)", Driven::By(|s| Some(app_state::settings::fitted_scale(s.map.interface_scale, [1920, 1080]).to_string()))),
        ("Word Wrapping", |s| s.typography.word_wrap = false, "the technical reports' layout (settings_page::report)", Driven::Source(include_str!("../../../app-ui/src/settings_page.rs"), "typography.word_wrap")),
    ]
};

const VALUE_ROLES: [&str; 7] = ["Slider", "CheckBox", "ComboBox", "TextInput", "MultilineTextInput", "RadioButton", "Switch"];

fn appearance_controls(tree: &[Value]) -> Vec<String> {
    use app_shell::settings_page::{CLOSE_SETTINGS, IMPORT_THEME, NEW_THEME, RESET_PAGES};
    use app_shell::theme_library::{COPY_JSON, DELETE, DUPLICATE, EDIT, EXPORT};
    let role = |at: usize| tree.get(at).and_then(|node| node["role"].as_str()).unwrap_or("");
    let depth = |at: usize| tree.get(at).and_then(|node| node["depth"].as_u64()).unwrap_or(0);
    let name = |at: usize| tree[at]["label"].as_str().or(tree[at]["value"].as_str()).unwrap_or("").to_owned();
    let action = |label: &str| [NEW_THEME, IMPORT_THEME, RESET_PAGES].contains(&label) || [DUPLICATE, EDIT, COPY_JSON, EXPORT, DELETE].iter().any(|verb| label.starts_with(&format!("{verb}: ")));
    let close = tree.iter().position(|node| node["label"].as_str() == Some(CLOSE_SETTINGS)).expect("the settings dialog has its close button before the page");
    let mut offered: Vec<String> = Vec::new();
    let mut offer = |control: String| {
        if offered.last() != Some(&control) {
            offered.push(control);
        }
    };
    let mut row: Option<String> = None;
    let mut group: Option<u64> = None;
    for at in (close + 1..tree.len()).take_while(|&at| depth(at) >= depth(close)) {
        if group.is_some_and(|within| depth(at) <= within) {
            group = None;
        }
        match role(at) {
            "TextRun" => continue,
            "RadioGroup" => {
                offer(name(at));
                group = Some(depth(at));
                continue;
            }
            "RadioButton" if group.is_some() => continue,
            "Label" => {
                row = Some(name(at));
                continue;
            }
            "Button" if action(&name(at)) => continue,
            "Button" => offer(row.clone().unwrap_or_else(|| name(at))),
            "RadioButton" => offer(name(at).split_once(": ").map_or_else(|| name(at), |(group, _)| group.to_owned())),
            "SpinButton" if role(at - 1) == "Slider" => {}
            r if r == "SpinButton" || VALUE_ROLES.contains(&r) => offer(name(at)),
            _ => {}
        }
        if role(at) != "Button" {
            row = None;
        }
    }
    offered
}


fn composite(top: scene_style::Colour, under: [f64; 3]) -> [f64; 3] {
    let a = f64::from(scene_style::pack_alpha(top.alpha)) / 255.0;
    let c = [top.srgb.r, top.srgb.g, top.srgb.b].map(|v| f64::from(v) / 255.0);
    [0, 1, 2].map(|i| c[i] * a + under[i] * (1.0 - a))
}

fn ratio(a: [f64; 3], b: [f64; 3]) -> f64 {
    let lum = |c: [f64; 3]| {
        let lin = |v: f64| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

fn worst_over_backdrop(tokens: &scene_style::Tokens, bands: &[scene_style::Colour], ink: scene_style::Colour) -> f64 {
    let backdrop = tokens.backdrop();
    let canvas = composite(backdrop.canvas, [0.0; 3]);
    let lights = backdrop.lights.len();
    (0..1usize << lights)
        .map(|lit| {
            let ground = backdrop.lights.iter().enumerate().fold(canvas, |acc, (i, &light)| if lit >> i & 1 == 1 { composite(light, acc) } else { acc });
            let under = bands.iter().fold(ground, |acc, &band| composite(band, acc));
            ratio(composite(ink, under), under)
        })
        .fold(f64::MAX, f64::min)
}

fn reported(theme: &scene_style::Theme, name: &str) -> f64 {
    f64::from(theme.gate_report().expect("a theme that reads").text.iter().find(|ink| ink.name == name).unwrap_or_else(|| panic!("{name} is reported")).worst)
}

#[test]
fn default_surfaces_rise_from_the_page_and_choice_labels_read_on_every_preset() {
    app_shell::install();
    use app_state::settings::Settings;
    use scene_style::{GlassSurface, Mode};
    let mut settings = Settings::default();
    let light_of = |mode: Mode| {
        let theme = app_shell::style::theme(&settings, mode).unwrap();
        let tokens = app_shell::style::styled(&theme, 1.0).unwrap().tokens;
        assert!(tokens.backdrop().lights.iter().all(|light| light.alpha == 0.0), "{mode:?}");
        let page = composite(tokens.backdrop().canvas, [0.0; 3]);
        let over = |surface: GlassSurface| composite(tokens.material(surface).tint, page);
        [page, over(GlassSurface::Chrome), over(GlassSurface::Panel), over(GlassSurface::Overlay)].map(|c| c.iter().sum::<f64>())
    };
    let dark = light_of(Mode::Dark);
    assert!(dark.is_sorted_by(|below, above| below < above), "page, chrome, panel, floating: {dark:?}");
    let light = light_of(Mode::Light);
    assert!(light.is_sorted(), "page, chrome, panel, floating: {light:?}");
    for preset in app_state::look::built_ins() {
        settings.appearance.theme = preset.id.to_owned();
        for mode in [Mode::Light, Mode::Dark] {
            let theme = app_shell::style::theme(&settings, mode).unwrap_or_else(|reason| panic!("{} {mode:?}: {reason}", preset.name));
            theme.gate_report().unwrap_or_else(|reason| panic!("{} {mode:?} does not read: {reason}", preset.name));
            assert!(theme.series().colour_blind_safe(), "{} {mode:?}", preset.name);
            for role in ["chrome.tabInk", "chrome.tabSelectedInk"] {
                let contrast = reported(&theme, role);
                assert!(contrast >= 4.5, "{} {mode:?} {role} contrast {contrast}", preset.name);
            }
        }
    }
}

#[test]
fn light_analytics_selected_tab_clears_the_floor_over_the_ambient_backdrop() {
    app_shell::install();
    use app_state::settings::{Scheme, Settings};
    use scene_style::Mode;
    let mut low = app_state::look::built_in_theme(app_state::look::reference());
    low.id = "theme-1".into();
    low.name = "Low".into();
    low.style.backdrop = app_state::settings::Backdrop::Ambient;
    low.light.as_deref_mut().unwrap().contrast = *app_state::look::CONTRAST.start();
    let mut settings = Settings::default().with_theme(low, None);
    settings.appearance.theme = "theme-1".into();
    settings.appearance.scheme = Scheme::Light;
    let theme = app_shell::style::theme(&settings, Mode::Light).unwrap();
    let styled = app_shell::style::styled(&theme, 1.0).unwrap();
    let (tokens, c) = (&styled.tokens, &styled.styles.chrome);
    let measured = worst_over_backdrop(tokens, &[tokens.colour(c.tab_track_band), tokens.colour(c.tab_selected_band)], tokens.colour(c.tab_selected_ink));
    assert!(measured >= 4.5, "the selected tab over the bare backdrop measures {measured}");
    assert!(reported(&theme, "chrome.tabSelectedInk") <= measured + 0.005, "the gate reports {} where the tab measures {measured}", reported(&theme, "chrome.tabSelectedInk"));
}

#[test]
fn chrome_ink_reports_include_the_theme_editor_plate_and_notice_ground() {
    app_shell::install();
    use app_state::settings::Settings;
    use scene_style::Mode;
    let _ = Settings::default();
    let settings = app_state::settings::Settings { appearance: app_state::settings::Appearance { theme: "theme-1".into(), ..app_state::settings::Settings::default().appearance }, ..app_state::settings::Settings::default().with_theme(app_state::settings::Theme { id: "theme-1".into(), name: "Glass".into(), style: Box::new(app_state::settings::ThemeStyle { glass: 100, ..app_state::settings::ThemeStyle::default() }), ..app_state::look::built_in_theme(app_state::look::reference()) }, None) };
    let theme = app_shell::style::theme(&settings, Mode::Dark).unwrap();
    let styled = app_shell::style::styled(&theme, 1.0).unwrap();
    let (tokens, c) = (&styled.tokens, &styled.styles.chrome);
    let on_plate = worst_over_backdrop(tokens, &[tokens.colour(c.overlay_ground), tokens.colour(c.overlay_plate)], tokens.colour(c.group_ink));
    assert!(reported(&theme, "chrome.groupInk") <= on_plate + 0.005, "the group heading measures {on_plate} on the editor's plate; the gate reports {}", reported(&theme, "chrome.groupInk"));
    let ground = composite(tokens.colour(c.overlay_ground), [0.0; 3]);
    let band = tokens.colour(c.notice_band);
    let under = composite(band.with_alpha(band.alpha * c.notice_opacity), ground);
    let notice = ratio(composite(tokens.colour(c.notice_ink), under), under);
    assert!(reported(&theme, "chrome.noticeInk") <= notice + 0.005, "a warning measures {notice} on its opaque ground; the gate reports {}", reported(&theme, "chrome.noticeInk"));
}

#[test]
fn sidebar_fill_follows_the_configured_chrome_material() {
    app_shell::install();
    use app_state::settings::Settings;
    use scene_style::{GlassSurface, GlassTier, Mode};
    for (mode, chrome_glass) in [(Mode::Dark, 40_u8), (Mode::Dark, 100), (Mode::Light, 40)] {
        let _ = Settings::default();
        let settings = app_state::settings::Settings { appearance: app_state::settings::Appearance { theme: "theme-1".into(), ..app_state::settings::Settings::default().appearance }, ..app_state::settings::Settings::default().with_theme(app_state::settings::Theme { id: "theme-1".into(), name: "Glass".into(), style: Box::new(app_state::settings::ThemeStyle { glass: chrome_glass, ..app_state::settings::ThemeStyle::default() }), ..app_state::look::built_in_theme(app_state::look::reference()) }, None) };
        let styled = app_shell::style::styled(&app_shell::style::theme(&settings, mode).unwrap(), 1.0).unwrap();
        let tier = if styled.tokens.material(GlassSurface::Chrome).solid { GlassTier::Solid } else { GlassTier::Flat };
        let recipe = styled.tokens.glass(tier, GlassSurface::Chrome).tint;
        let drawn = egui::Color32::from_rgba_unmultiplied(recipe.srgb.r, recipe.srgb.g, recipe.srgb.b, scene_style::pack_alpha(recipe.alpha));
        let style = app_shell::style::egui_style(&styled.tokens, &styled.styles, false);
        assert_eq!((style.visuals.panel_fill, style.visuals.widgets.noninteractive.bg_fill), (drawn, drawn), "{mode:?} at chrome glass {chrome_glass}");
    }
    let source = include_str!("../../../app-base/src/style.rs");
    let named: Vec<&str> = scene_style::ColourRole::ALL.iter().map(|role| role.name()).filter(|name| name.starts_with("glass-")).collect();
    for role in scene_style::ColourRole::ALL.into_iter().filter(|role| named.contains(&role.name())) {
        assert!(!source.contains(&format!("ColourRole::{role:?}")), "style.rs reads {role:?} directly instead of the glass recipe");
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn png_claiming(width: u32, height: u32) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = b"IHDR".to_vec();
    chunk.extend(width.to_be_bytes());
    chunk.extend(height.to_be_bytes());
    chunk.extend([8, 6, 0, 0, 0]);
    out.extend(13u32.to_be_bytes());
    out.extend(&chunk);
    out.extend(crc32(&chunk).to_be_bytes());
    out
}

#[test]
fn oversized_imports_fail_without_buffering_the_whole_file() {
    app_shell::install();
    let run = Run::new("oversized");
    let big = run.dir.join("big.json");
    let mut text = vec![b' '; 8 << 20];
    text.extend(br#"{"themeInputs":{}}"#);
    std::fs::write(&big, text).unwrap();
    let huge = run.dir.join("huge.png");
    std::fs::write(&huge, png_claiming(1 << 20, 1 << 20)).unwrap();
    let step = |job: Value, name: &str| vec![frames(1), start(job), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path(name) }), app(json!({ "Files": "Dismiss" })), frames(1)];
    run.play(script([step(json!({ "ImportTheme": { "from": big.to_string_lossy() } }), "big.json"), step(json!({ "StoreImage": { "from": huge.to_string_lossy(), "use_for": "Backdrop" } }), "huge.json")]), &[]);
    let failed = |name: &str| run.snapshot(name)["fileFailure"].as_str().unwrap_or("").to_owned();
    assert!(failed("big.json").contains(app_shell::theme_file::TOO_LARGE), "{}", failed("big.json"));
    assert!(failed("huge.json").contains(app_shell::theme_file::NOT_DRAWABLE), "{}", failed("huge.json"));
}

#[test]
fn damaged_image_data_and_missing_restored_backdrops_are_reported() {
    app_shell::install();
    let run = Run::new("damaged-image");
    let damaged = run.dir.join("damaged.png");
    let mut bytes = PNG_1X1.to_vec();
    let data = bytes.windows(4).position(|window| window == b"IDAT").unwrap() + 6;
    bytes[data] ^= 0xFF;
    std::fs::write(&damaged, bytes).unwrap();
    let end = run.play(script([vec![frames(1), start(json!({ "StoreImage": { "from": damaged.to_string_lossy(), "use_for": "Backdrop" } })), frames(1), json!("settle"), frames(2)]]), &[]);
    assert!(end["fileFailure"].as_str().unwrap_or("").contains(app_shell::theme_file::NOT_A_PNG), "damaged pixel data is refused: {}", end["fileFailure"]);

    let run = Run::new("restored-backdrop");
    let mut restored = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    let mut pictured = named_theme("theme-pictured");
    pictured["style"]["backdrop"] = json!({ "Image": "gone.png" });
    restored["themes"] = json!([pictured]);
    restored["appearance"]["theme"] = json!("theme-pictured");
    run.play(script([vec![frames(1), app(json!({ "Settings": restored })), frames(1), json!("settle"), frames(1)]]), &[]);
    let start_again = run.play(script([vec![frames(2), json!("settle"), frames(2)]]), &[]);
    assert!(notices(&start_again).iter().any(|text| text.contains("gone.png")), "a restored backdrop whose image is gone is reported at start: {:?}", notices(&start_again));
}

#[test]
fn reimporting_a_saved_theme_has_a_resolvable_duplicate_outcome() {
    app_shell::install();
    let run = Run::new("reimport");
    let dusk = run.dir.join("dusk.json");
    std::fs::write(&dusk, serde_json::to_vec(&theme_file("Dusk", "#08090b")).unwrap()).unwrap();
    let import = || vec![frames(1), start(json!({ "ImportTheme": { "from": dusk.to_string_lossy() } })), frames(1), json!("settle"), frames(2)];
    let end = run.play(script([import(), vec![app(json!({ "Theme": "Save" })), frames(1), json!("settle"), frames(1)], import(), vec![json!({ "snapshot": run.path("again.json") })]]), &[]);
    let again = run.snapshot("again.json");
    assert!(again["fileFailure"].as_str().unwrap_or("").contains(app_shell::theme_file::ALREADY_SAVED), "the second import says the theme is already saved: {} editor {}", again["fileFailure"], again["app"]["theme_editor"]);
    assert_eq!(end["documents"]["settings"]["themes"].as_array().unwrap().len(), 1, "and no duplicate is made");
}

#[test]
fn a_widget_with_selected_country_tags_excludes_other_countries() {
    app_shell::install();
    let run = Run::new("country-filter");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2)]]), &[]);
    let placements: Vec<u64> = probe["app"]["page"]["widgets"].as_array().unwrap().iter().map(|w| w["placement"].as_u64().unwrap()).collect();
    let mut steps = vec![opened(&recording)];
    for placement in &placements {
        steps.push(vec![app(json!({ "Frames": { "Open": [placement, "Countries"] } })), frames(2), json!({ "snapshot": run.path(&format!("countries{placement}.json")) }), app(json!({ "Frames": "Close" })), frames(1)]);
    }
    run.play(script(steps), &[]);
    for placement in &placements {
        let shown = run.snapshot(&format!("countries{placement}.json"));
        for unread in ["Follow the map", "All Countries", "Players", "Chosen countries (tags)"] {
            assert!(find(&shown, unread).is_none(), "widget {placement} offers “{unread}”, a country choice the figures never read");
        }
    }
}

#[test]
fn the_playback_frame_rate_offers_every_rate_the_app_applies_including_uncapped() {
    app_shell::install();
    let run = Run::new("frame-rates");
    let mut saved = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    saved["appearance"]["frame_rate"] = json!("Uncapped");
    let end = run.play(script([vec![frames(1), app(json!({ "Settings": saved })), app(json!({ "Go": { "Settings": "Appearance" } })), frames(3)]]), &[]);
    assert!(find(&end, app_shell::settings_page::UNCAPPED).is_some(), "Uncapped is offered, because the dashboard clock paces by the display's rate (shell::frame_rate)");
    assert!(include_str!("../../../app-runtime/src/shell.rs").contains("FrameRate::Uncapped => display"), "and Uncapped is the display's rate, not 60");
    for rate in ["30", "60", "120"] {
        assert!(find(&end, rate).is_some(), "{rate} is offered");
    }
}

#[test]
fn reusing_a_role_and_hour_cannot_reuse_the_previous_campaigns_countries_or_flag() {
    app_shell::install();
    let run = Run::new("header-scope");
    let recording = run.recording("campaign");
    let settle = || vec![frames(2), json!("settle"), frames(2), json!("settle"), frames(2)];
    let closed = vec![json!({ "snapshot": run.path("first.json") }), app(json!({ "Campaign": [0, "Close"] })), frames(2)];
    let end = run.play(script([opened(&recording), settle(), closed, opened(&recording), settle()]), &[]);
    let [first, again] = [&run.snapshot("first.json"), &end].map(|shown| shown["countriesAsked"].as_u64().unwrap_or(0));
    assert!(first > 0, "the campaign asks for its countries");
    assert!(again > first, "a campaign opened again in the same role and hour asks for its own countries: {first} before, {again} after");
}

#[test]
fn renaming_an_open_recording_repoints_subsequent_disk_reads() {
    app_shell::install();
    use std::io::{BufRead, Write};
    let run = Run::new("repoint");
    let recording = run.recording("campaign");
    let own = own_copy(&run, &recording);
    let moved = run.dir.join("moved.battleplan");
    let steps = script([vec![json!({ "scratch": run.dir.to_string_lossy() })], opened(own.to_str().unwrap()), vec![json!({ "say": "ready" }), json!("wait-input"), app(json!({ "Campaign": [0, { "Moved": [moved.to_string_lossy()] }] })), frames(1), json!("settle"), frames(1), app(json!({ "Go": { "Settings": "About" } })), frames(2), json!("settle"), frames(2), json!({ "press": app_shell::settings_page::SHOW_REPORT }), frames(2), json!({ "snapshot": run.path("moved.json") })]]);
    let script_path = run.dir.join("repoint.json");
    std::fs::write(&script_path, serde_json::to_vec(&steps).unwrap()).unwrap();
    let elsewhere = run.dir.join("elsewhere");
    let mut command = Command::new(battleplan());
    command.arg("--headless").arg("--data").arg(run.data()).arg("--script").arg(&script_path).arg("--size").arg("1280x800");
    for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
        command.env(name, &elsewhere);
    }
    let mut child = command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    let mut said = String::new();
    std::io::BufReader::new(child.stdout.as_mut().unwrap()).read_line(&mut said).unwrap();
    assert_eq!(said.trim(), "ready");
    std::fs::rename(&own, &moved).unwrap();
    child.stdin.as_mut().unwrap().write_all(b"go
").unwrap();
    let done = child.wait_with_output().unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    let end = run.snapshot("moved.json");
    let paths: Vec<String> = diagnostics_report(&end)["recordings"].as_array().unwrap().iter().map(|r| r["path"].as_str().unwrap().replace('\\', "/")).collect();
    assert_eq!(paths, [moved.to_string_lossy().replace('\\', "/")], "later disk reads use the moved file: {paths:?} {:?}", notices(&end));
}

#[test]
fn replacing_a_recording_during_open_cannot_mix_two_campaigns() {
    app_shell::install();
    let run = Run::new("replaced-on-open");
    let recording = run.recording("campaign");
    let own = own_copy(&run, &recording);
    let other = run.dir.join("other.bin");
    std::fs::write(&other, vec![7u8; 4096]).unwrap();
    let end = run.play(script([vec![json!({ "replace-on-open": other.to_string_lossy() })], opened(own.to_str().unwrap())]), &[]);
    assert!(end["app"]["campaigns"][0]["state"] != "open", "a file replaced while it opened is not opened: {:#}", end["app"]["campaigns"][0]);
    assert!(end["app"]["campaigns"][0]["why"].as_str().unwrap_or("").contains(app_shell::io::CHANGED_WHILE_OPENING), "and says why: {:#}", end["app"]["campaigns"][0]);
}

fn widget_centres(run: &Run, recording: &str) -> Vec<(u64, f64, f64)> {
    let probe = run.play(script([opened(recording), vec![frames(2), json!("settle"), frames(2)]]), &[]);
    probe["dashboard"]["widgets"].as_array().unwrap().iter().filter(|w| w["hidden"] == false && w["shown"][3].as_f64().unwrap() < 780.0).map(|w| {
        let [left, top, right, bottom] = rect(find(&probe, w["name"].as_str().unwrap()).unwrap()).unwrap();
        (w["placement"].as_u64().unwrap(), left.midpoint(right), top.midpoint(bottom))
    }).collect()
}

#[test]
fn losing_the_surface_or_leaving_the_window_finishes_pointer_capture() {
    app_shell::install();
    let run = Run::new("capture-lost");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let widgets = widget_centres(&run, &recording);
    let (a, x, y) = widgets[0];
    let down = json!({ "down": { "x": x, "y": y } });
    let up = json!({ "up": { "x": x, "y": y } });
    for (name, between) in [("hidden", vec![json!("hide"), frames(1), up.clone(), frames(2), json!("unhide"), frames(2)]), ("lost", vec![json!("device-lost"), up, frames(3)]), ("left", vec![json!("leave"), frames(2)])] {
        let mut steps = vec![opened(&recording), vec![frames(2), json!("settle"), frames(2), down.clone(), frames(1)]];
        steps.push(between);
        let end = run.play(script(steps), &[]);
        let released: Vec<u64> = end["releases"].as_array().unwrap().iter().filter_map(Value::as_u64).collect();
        assert!(released.contains(&a), "{name}: the captured widget got its release: {released:?}");
        assert!(end["app"]["input"]["pointers"].as_array().is_none_or(Vec::is_empty) || end["app"]["input"]["pointers"].as_object().is_none_or(serde_json::Map::is_empty), "{name}: no pointer is left captured: {:#}", end["app"]["input"]);
    }
}

#[test]
fn all_buttons_in_a_captured_widget_gesture_keep_the_same_owner() {
    app_shell::install();
    let run = Run::new("capture-buttons");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let widgets = widget_centres(&run, &recording);
    let ((a, ax, ay), (_, bx, by)) = (widgets[0], widgets[1]);
    let end = run.play(script([opened(&recording), vec![
        frames(2), json!("settle"), frames(2),
        json!({ "down": { "x": ax, "y": ay } }), frames(1),
        json!({ "move": { "x": bx, "y": by } }), frames(1),
        json!({ "down": { "x": bx, "y": by, "button": "secondary" } }), frames(1),
        json!({ "up": { "x": bx, "y": by, "button": "secondary" } }), frames(1),
        json!({ "up": { "x": bx, "y": by } }), frames(2),
    ]]), &[]);
    let pressed: Vec<u64> = end["presses"].as_array().unwrap().iter().filter_map(Value::as_u64).collect();
    let released: Vec<u64> = end["releases"].as_array().unwrap().iter().filter_map(Value::as_u64).collect();
    assert_eq!(pressed, [a, a], "every press of the gesture went to its owner");
    assert_eq!(released, [a, a], "and every release");
}

#[test]
fn typing_a_slash_in_a_folder_or_popover_field_keeps_keyboard_focus() {
    app_shell::install();
    let run = Run::new("slash-field");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let focused = |snapshot: &Value| snapshot["accessibility"].as_array().unwrap().iter().find(|n| n["focused"] == true).map(|n| n["label"].as_str().unwrap_or("").to_owned());
    let end = run.play(script([past_first_run(), vec![json!({ "press": "Settings" }), frames(2), json!({ "press": "Recordings Folder" }), frames(2), json!({ "text": "/" }), json!({ "key": { "name": "Slash" } }), frames(2)]]), &[]);
    assert_eq!(focused(&end).as_deref(), Some("Recordings Folder"), "the slash stays in the folder field: {:#}", end["app"]["input"]);
    let probe = run.play(script([opened(&recording)]), &[]);
    let placement = probe["app"]["page"]["widgets"][0]["placement"].as_u64().unwrap();
    let end = run.play(script([opened(&recording), vec![app(json!({ "Frames": { "Open": [placement, "Settings"] } })), frames(2), json!({ "press": app_shell::arrange::TITLE }), frames(2), json!({ "text": "/" }), json!({ "key": { "name": "Slash" } }), frames(2)]]), &[]);
    assert_eq!(focused(&end).as_deref(), Some(app_shell::arrange::TITLE), "and in a popover field: {:#}", end["app"]["input"]);
}

#[test]
fn shortcuts_follow_the_actual_text_field_after_a_caret_click_or_button_focus() {
    app_shell::install();
    let run = Run::new("caret-click");
    let focused = |snapshot: &Value| snapshot["accessibility"].as_array().unwrap().iter().find(|n| n["focused"] == true).map(|n| n["label"].as_str().unwrap_or("").to_owned());
    let end = run.play(script([past_first_run(), vec![json!({ "press": "Settings" }), frames(2), json!({ "press": "Recordings Folder" }), frames(2), json!({ "press": "Recordings Folder" }), frames(2), json!({ "text": "/" }), json!({ "key": { "name": "Slash" } }), frames(2)]]), &[]);
    assert_eq!(focused(&end).as_deref(), Some("Recordings Folder"), "a caret click inside the focused field keeps the slash in it: {:#}", end["app"]["input"]);
    let end = run.play(script([past_first_run(), vec![json!({ "key": { "name": "Tab" } }), frames(2), json!({ "snapshot": run.path("button.json") }), json!({ "key": { "name": "Slash" } }), frames(2)]]), &[]);
    let button = run.snapshot("button.json");
    let on = button["accessibility"].as_array().unwrap().iter().find(|n| n["focused"] == true).map(|n| n["role"].as_str().unwrap_or("").to_owned());
    assert_eq!(on.as_deref(), Some("Button"), "the keyboard focus is on a button: {:#}", button["accessibility"]);
    assert_eq!(end["app"]["input"]["focus"], json!({ "Text": "Search" }), "a focused button does not hold back the find shortcut: {:#}", end["app"]["input"]);
}

#[test]
fn motion_after_button_up_in_one_batch_cannot_move_the_dropped_widget() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::new("drop-then-move");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording), vec![json!({ "press": EDIT }), frames(3)]]), &[]);
    let title = probe["dashboard"]["widgets"][0]["name"].as_str().unwrap().to_owned();
    let node = |label: String| -> Vec<f64> { probe["accessibility"].as_array().unwrap().iter().find(|n| n["label"] == label).unwrap()["bounds"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect() };
    let (b, g) = (node(format!("{MOVE_OR_RESIZE} “{title}”")), node(format!("{MOVE} “{title}”")));
    let (x, y, across) = ((g[0] + g[2]) / 2.0, (g[1] + g[3]) / 2.0, b[2] - b[0]);
    let drop = |after: bool| {
        let mut steps = vec![json!({ "down": { "x": x, "y": y } }), frames(1), json!({ "move": { "x": x + 12.0, "y": y } }), frames(1), json!({ "up": { "x": x + across, "y": y } })];
        if after {
            steps.push(json!({ "move": { "x": x + 2.0 * across, "y": y } }));
        }
        steps.push(frames(2));
        let end = run.play(script([opened(&recording), vec![json!({ "press": EDIT }), frames(3)], steps]), &[]);
        end["app"]["page"]["widgets"][0]["cell"].clone()
    };
    assert_eq!(drop(true), drop(false), "motion after the release in the same batch does not move the drop");
}

#[test]
fn a_widget_drop_uses_the_position_of_the_release_event() {
    app_shell::install();
    use app_shell::arrange::*;
    let run = Run::new("drop-position");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording), vec![json!({ "press": EDIT }), frames(3)]]), &[]);
    let title = probe["dashboard"]["widgets"][0]["name"].as_str().unwrap().to_owned();
    let node = |label: String| -> Vec<f64> { probe["accessibility"].as_array().unwrap().iter().find(|n| n["label"] == label).unwrap()["bounds"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect() };
    let (b, g) = (node(format!("{MOVE_OR_RESIZE} “{title}”")), node(format!("{MOVE} “{title}”")));
    let (x, y, across) = ((g[0] + g[2]) / 2.0, (g[1] + g[3]) / 2.0, b[2] - b[0]);
    let drop = |together: bool| {
        let mut steps = vec![json!({ "down": { "x": x, "y": y } }), frames(1), json!({ "move": { "x": x + 12.0, "y": y } }), frames(1)];
        if together {
            steps.push(json!({ "up": { "x": x + across, "y": y } }));
        } else {
            steps.extend([json!({ "move": { "x": x + across, "y": y } }), frames(1), json!({ "up": { "x": x + across, "y": y } })]);
        }
        steps.push(frames(2));
        let end = run.play(script([opened(&recording), vec![json!({ "press": EDIT }), frames(3)], steps]), &[]);
        end["app"]["page"]["widgets"][0]["cell"].clone()
    };
    assert_eq!(drop(true), drop(false), "a final motion delivered with the release drops where the release is");
}

fn centre(snapshot: &Value, label: &str) -> (f64, f64) {
    let b: Vec<f64> = find(snapshot, label).unwrap_or_else(|| panic!("{label} is on screen"))["bounds"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0)
}

#[test]
fn a_click_counts_where_it_happened_when_the_pointer_moves_on_in_the_same_batch() {
    app_shell::install();
    let run = Run::new("click-then-move");
    let recording = run.recording("campaign");
    let probe = run.play(script([opened(&recording), vec![app(json!({ "Go": "Map" })), frames(2)]]), &[]);
    let (settings, map) = (centre(&probe, "Settings"), centre(&probe, "Campaign Map"));
    let end = run.play(script([opened(&recording), vec![app(json!({ "Go": "Map" })), frames(2), json!({ "click": { "x": settings.0, "y": settings.1 } }), json!({ "move": { "x": map.0, "y": map.1 } }), frames(2)]]), &[]);
    assert!(end["app"]["location"].to_string().contains("Settings"), "the click on Settings opens Settings although the pointer moved on to Campaign map in the same batch: {}", end["app"]["location"]);
}

#[test]
fn a_press_dragged_off_a_control_and_released_on_another_in_one_batch_clicks_neither() {
    app_shell::install();
    let run = Run::new("press-drag-release");
    let recording = run.recording("campaign");
    let probe = run.play(script([opened(&recording), vec![app(json!({ "Go": "Map" })), frames(2)]]), &[]);
    let (settings, map) = (centre(&probe, "Settings"), centre(&probe, "Campaign Map"));
    let end = run.play(script([opened(&recording), vec![app(json!({ "Go": "Map" })), frames(2), json!({ "down": { "x": map.0, "y": map.1 } }), json!({ "up": { "x": settings.0, "y": settings.1 } }), frames(2)]]), &[]);
    assert_eq!(end["app"]["location"], json!("Map"), "a press on Campaign map released on Settings does not open Settings");
}

fn play_failing_save(run: &Run, steps: Value, extra: &[&str]) -> Value {
    let out = run.attempt(steps, &run.dir.join("end.json"), extra);
    let said = said(&out);
    assert!(!out.status.success() && said.starts_with(&format!("battleplan: {}", app_shell::shell::NOT_SAVED)), "the script runs whole and the run ends by naming the save that failed: {said}");
    run.snapshot("end.json")
}

#[test]
fn native_clicks_hit_the_drawn_control_at_a_larger_interface_scale() {
    app_shell::install();
    for scale in [125, 150] {
        let run = Run::new(&format!("native-scale-{scale}"));
        let mut scaled = app_state::settings::Settings::default();
        scaled.map.interface_scale = scale;
        scaled.appearance.motion = app_state::settings::Motion::Reduced;
        let script_path = run.dir.join("native.json");
        let steps = script([vec![json!({ "scratch": run.dir.to_string_lossy() }), app(json!({ "Go": "Map" })), frames(2), app(json!({ "Settings": scaled })), frames(10), json!({ "os-click": "Settings" }), frames(10), json!({ "snapshot": run.path("clicked.json") }), app(json!({ "Leave": "Close" })), frames(2)]]);
        std::fs::write(&script_path, serde_json::to_vec(&steps).unwrap()).unwrap();
        let elsewhere = run.dir.join("elsewhere");
        let mut command = Command::new(battleplan());
        command.arg("--data").arg(run.data()).arg("--script").arg(&script_path).arg("--size").arg("1920x1080");
        for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
            command.env(name, &elsewhere);
        }
        let out = command.output().unwrap();
        assert!(out.status.success(), "{scale}%: the windowed run ended normally: {}", String::from_utf8_lossy(&out.stderr));
        let clicked = run.snapshot("clicked.json");
        assert!(clicked["app"]["location"].to_string().contains("Settings"), "{scale}%: a native click at the drawn Settings control opens Settings: {}
{}", clicked["app"]["location"], String::from_utf8_lossy(&out.stdout));
    }
}

#[test]
fn appearance_controls_include_a_checkbox_before_the_themes_heading() {
    app_shell::install();
    let node = |depth: u64, role: &str, label: Option<&str>, value: Option<&str>| json!({ "depth": depth, "role": role, "label": label, "value": value });
    let tree = vec![
        node(1, "Dialog", Some("Settings"), None),
        node(2, "Button", Some("Settings sidebar row"), None),
        node(2, "Button", Some(app_shell::settings_page::CLOSE_SETTINGS), None),
        node(2, "CheckBox", Some("Before the themes"), None),
        node(2, "Label", None, Some("Themes")),
        node(3, "TextRun", None, Some("Themes")),
        node(2, "Slider", Some("Glass"), None),
        node(1, "CheckBox", Some("Outside the page"), None),
    ];
    assert_eq!(appearance_controls(&tree), ["Before the themes", "Glass"], "the whole page is enumerated, and nothing outside it");
}

#[test]
fn a_previous_diagnostics_visit_cannot_overwrite_the_current_cache_measurement() {
    app_shell::install();
    for seed in [1u64, 2, 3, 4] {
        let run = Run::new(&format!("diagnostics-visits-{seed}"));
        let go = |section: &str| app(json!({ "Go": { "Settings": section } }));
        let steps = script([vec![frames(1), json!("hold-pool"), go("About"), frames(1), go("Folders"), frames(1), go("About"), frames(1), json!("release-pool"), json!({ "scramble": seed }), frames(2), json!("settle"), frames(2), json!({ "press": app_shell::settings_page::SHOW_REPORT }), frames(2)]]);
        let end = run.play(steps, &[]);
        let cache = &diagnostics_report(&end)["cache"];
        assert_eq!(cache["visit"], 2, "seed {seed}: the shown measurement is the current visit's: {cache:#}");
    }
}

#[test]
fn shipping_script_steps_preserve_recordings_and_protected_sources_and_destinations() {
    app_shell::install();
    use app_shell::script::CONFINED;
    let run = Run::new("confined-steps");
    let recording = run.recording("campaign");
    let own = own_copy(&run, &recording);
    let original = std::fs::read(&own).unwrap();
    let outside = std::env::temp_dir().join(format!("battleplan-shell-outside-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&outside);
    std::fs::create_dir_all(&outside).unwrap();
    let far = outside.join("far.txt");
    std::fs::write(&far, b"far").unwrap();
    let near = run.dir.join("near.txt");
    std::fs::write(&near, b"near").unwrap();
    let garbage = run.dir.join("garbage.bin");
    std::fs::write(&garbage, vec![1u8; 64]).unwrap();
    let outside_recording = outside.join("original.battleplan");
    std::fs::copy(&own, &outside_recording).unwrap();
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let refused = |steps: Vec<Value>, what: &str| {
        let out = run.attempt(script([steps]), &run.dir.join("end.json"), &[]);
        let said = said(&out);
        assert!(!out.status.success() && (said.contains(CONFINED) || said.contains(app_shell::io::RECORDING_DESTINATION)), "{what} is refused by name: {said}");
    };
    refused(vec![json!({ "rename": [path(&far), path(&run.dir.join("moved.txt"))] })], "a source outside the run");
    refused(vec![json!({ "rename": [path(&near), path(&outside.join("moved.txt"))] })], "a destination outside the run");
    refused([opened(own.to_str().unwrap()), vec![json!({ "rename": [path(&own), path(&run.dir.join("moved.bin"))] })]].concat(), "the open recording as a source");
    refused(vec![json!({ "replace-on-open": path(&far) })], "a replacement from outside the run");
    let end = run.play(script([vec![json!({ "replace-on-open": path(&garbage) })], opened(outside_recording.to_str().unwrap())]), &[]);
    assert!(end["app"]["campaigns"][0]["why"].as_str().unwrap_or("").contains(CONFINED), "a recording outside the run is not replaced: {:#}", end["app"]["campaigns"][0]);
    assert!(far.exists() && near.exists(), "neither file moved");
    assert_eq!(std::fs::read(&own).unwrap(), original);
    assert_eq!(std::fs::read(&outside_recording).unwrap(), original, "the original outside the run is intact");
    std::fs::remove_dir_all(&outside).unwrap();
}

#[test]
fn shared_config_with_separate_caches_excludes_a_second_document_writer() {
    app_shell::install();
    use std::io::{BufRead, Write};
    let run = Run::new("shared-config");
    let (config_root, first_local, second_local) = (run.dir.join("config"), run.dir.join("local-a"), run.dir.join("local-b"));
    let launch = |local: &Path, steps: Value, piped: bool| {
        let script_path = run.dir.join(format!("{}.json", local.file_name().unwrap().to_string_lossy()));
        std::fs::write(&script_path, serde_json::to_vec(&steps).unwrap()).unwrap();
        let mut command = Command::new(battleplan());
        command.arg("--headless").arg("--script").arg(&script_path).arg("--size").arg("640x400");
        for (name, value) in platform::redirect(&config_root, local) {
            command.env(name, value);
        }
        if piped {
            command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        }
        command
    };
    let mut first = launch(&first_local, script([vec![frames(1), json!({ "say": "ready" }), json!("wait-input"), frames(1)]]), true).spawn().unwrap();
    let mut said = String::new();
    std::io::BufReader::new(first.stdout.as_mut().unwrap()).read_line(&mut said).unwrap();
    assert_eq!(said.trim(), "ready");
    let second = launch(&second_local, script([vec![frames(1)]]), false).output().unwrap();
    first.stdin.as_mut().unwrap().write_all(b"go\n").unwrap();
    let first = first.wait_with_output().unwrap();
    assert!(first.status.success(), "the first instance ran to its end: {}, said {}, second said {}", first.status, String::from_utf8_lossy(&first.stderr), String::from_utf8_lossy(&second.stderr));
    let refused = self::said(&second);
    assert!(!second.status.success() && refused.contains(app_shell::io::IN_USE), "a second instance on the same documents is refused: {refused}");
}

#[test]
fn publishing_output_cannot_replace_the_active_instance_lock() {
    app_shell::install();
    let run = Run::new("lock-output");
    let folder = config(&run);
    for name in ["instance.lock", "settings.lock"] {
        let out = run.attempt(script([vec![frames(1), json!({ "snapshot": folder.join(name).to_string_lossy() })]]), &run.dir.join("end.json"), &[]);
        assert!(!out.status.success() && said(&out).contains(app_shell::publish::COORDINATION), "{name} is not a destination: {}", said(&out));
    }
}

#[test]
fn retrying_the_recreated_library_root_restores_recursive_notifications() {
    app_shell::install();
    use std::io::{BufRead, Write};
    let run = Run::new("recreated-root");
    let recording = run.recording("campaign");
    let library = run.dir.join("library");
    std::fs::create_dir_all(&library).unwrap();
    let steps = script([vec![
        json!({ "scratch": run.dir.to_string_lossy() }), frames(2), json!("settle"), frames(2), json!({ "say": "watching" }), json!("wait-input"),
        frames(2), json!("settle"), frames(2), app(json!({ "Library": "Refresh" })), frames(2), json!("settle"), frames(2), json!("settle"), frames(2), json!({ "say": "listed" }), json!("wait-input"),
        json!({ "until": { "label": "later", "frames": 600 } }), json!({ "snapshot": run.path("end.json") }),
    ]]);
    let script_path = run.dir.join("recreated.json");
    std::fs::write(&script_path, serde_json::to_vec(&steps).unwrap()).unwrap();
    let elsewhere = run.dir.join("elsewhere");
    let mut command = Command::new(battleplan());
    command.arg("--headless").arg("--data").arg(run.data()).arg("--library").arg(&library).arg("--game").arg(run.path("no-game")).arg("--user").arg(run.path("no-user")).arg("--script").arg(&script_path).arg("--size").arg("1280x800");
    for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
        command.env(name, &elsewhere);
    }
    let mut child = command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "watching");
    std::fs::remove_dir_all(&library).unwrap();
    std::fs::create_dir_all(&library).unwrap();
    child.stdin.as_mut().unwrap().write_all(b"go\n").unwrap();
    line.clear();
    out.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "listed");
    std::fs::copy(&recording, library.join("later.battleplan")).unwrap();
    child.stdin.as_mut().unwrap().write_all(b"go\n").unwrap();
    let done = child.wait_with_output().unwrap();
    assert!(done.status.success(), "a recording added to the recreated root appears without another manual refresh: {}", String::from_utf8_lossy(&done.stderr));
}

struct OutsideChanges {
    child: std::process::Child,
    out: std::io::BufReader<std::process::ChildStdout>,
}

impl OutsideChanges {
    fn start(run: &Run, library: &Path, name: &str, steps: Value) -> Self {
        let (script_path, elsewhere) = (run.dir.join(name), run.dir.join("elsewhere"));
        std::fs::write(&script_path, serde_json::to_vec(&steps).unwrap()).unwrap();
        let mut command = Command::new(battleplan());
        command.arg("--headless").arg("--data").arg(run.data()).arg("--library").arg(library).arg("--game").arg(run.path("no-game")).arg("--user").arg(run.path("no-user")).arg("--script").arg(&script_path).arg("--size").arg("1280x800");
        for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
            command.env(name, &elsewhere);
        }
        let mut child = command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
        let out = std::io::BufReader::new(child.stdout.take().unwrap());
        Self { child, out }
    }

    fn at(&mut self, stage: &str, change: impl FnOnce()) {
        use std::io::{BufRead, Write};
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        assert_eq!(line.trim(), stage);
        change();
        self.child.stdin.as_mut().unwrap().write_all(b"go\n").unwrap();
    }

    fn end(self) {
        let done = self.child.wait_with_output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    }
}

fn outside(stage: &str) -> Vec<Value> {
    vec![json!({ "say": stage }), json!("wait-input")]
}

fn appears(label: &str) -> Value {
    json!({ "rest-until": { "label": label, "seconds": 60.0 } })
}

fn becomes(at: &str, is: Value) -> Value {
    json!({ "until-snapshot": { "at": at, "is": is, "seconds": 60.0 } })
}

fn campaign_hex(campaign: &str) -> String {
    campaign.bytes().map(|byte| format!("{byte:02x}")).collect()
}

fn row_at(snapshot: &Value, label: &str) -> [f64; 4] {
    rect(find(snapshot, label).unwrap_or_else(|| panic!("{label} is on screen: {:?}", labels(snapshot)))).unwrap()
}

fn point_at(row: [f64; 4]) -> Value {
    json!({ "move": { "x": row[0].midpoint(row[2]), "y": row[1].midpoint(row[3]) } })
}

#[test]
fn a_change_in_the_recordings_folder_is_followed_without_listing_the_folder_again() {
    app_shell::install();
    const QUIET: usize = 12;
    let run = Run::new("folder-changes");
    let library = run.dir.join("library");
    let file = |name: &str| library.join(format!("{name}.battleplan"));
    let id = campaign_hex;
    std::fs::create_dir_all(library.join("older")).unwrap();
    let quiet: Vec<String> = (0..QUIET).map(|at| format!("quiet {at:02}")).collect();
    for name in ["alpha", "bravo", "older/charlie"].into_iter().chain(quiet.iter().map(String::as_str)) {
        synthetic_of(&file(name), format!("campaign-{name}").as_bytes());
    }
    let settled = || vec![frames(2), json!("settle"), frames(2)];
    let started = || [vec![json!({ "scratch": run.dir.to_string_lossy() }), app(json!({ "Go": "Map" }))], settled(), settled()].concat();
    let shot = |name: &str| json!({ "snapshot": run.path(name) });

    OutsideChanges::start(&run, &library, "probe.script.json", script([started(), vec![shot("probe.json")]])).end();
    let first = run.snapshot("probe.json");
    let third = row_at(&first, "charlie");

    let rename = json!({ "Edits": { "Do": { "Rename": { "recording": id("campaign-bravo"), "path": file("bravo"), "name": "renamed" } } } });
    let mut app_running = OutsideChanges::start(&run, &library, "changes.script.json", script([
        started(),
        vec![shot("before.json")],
        outside("written"),
        vec![appears("echo"), becomes("/app/library/entries/1/id", json!(id("campaign-other")))],
        settled(),
        vec![app(rename)],
        settled(),
        vec![shot("written.json"), app(json!({ "Edits": "Dismiss" }))],
        outside("changed"),
        vec![appears("delta"), becomes("/app/library/entries/2/id", json!(id("campaign-second")))],
        settled(),
        vec![point_at(third), frames(3), shot("changed.json")],
        outside("gone"),
        vec![appears(app_shell::chrome::NO_LONGER_HERE)],
        settled(),
        vec![shot("held.json")],
        outside("back"),
        vec![appears("alpha")],
        settled(),
        vec![shot("back.json")],
        outside("gone again"),
        vec![appears(app_shell::chrome::NO_LONGER_HERE)],
        settled(),
        vec![json!({ "move": { "x": 640.0, "y": 1.0 } }), frames(3), shot("let-go.json")],
    ]));
    let mut recorder = None;
    app_running.at("written", || {
        use std::io::Write;
        let mut writing = std::fs::File::options().append(true).open(file("alpha")).unwrap();
        writing.write_all(&[0; 4096]).unwrap();
        recorder = Some(writing);
        synthetic_of(&file("bravo"), b"campaign-other");
        synthetic_of(&file("echo"), b"campaign-echo");
    });
    app_running.at("changed", || {
        drop(recorder.take());
        std::fs::rename(library.join("older"), library.join("newer")).unwrap();
        synthetic_of(&file("quiet 00"), b"campaign-quiet 00");
        std::fs::rename(file("quiet 00"), file("Quiet 00")).unwrap();
        synthetic_of(&file("echo"), b"campaign-second");
        std::fs::remove_file(file("bravo")).unwrap();
        synthetic_of(&file("delta"), b"campaign-delta");
    });
    app_running.at("gone", || std::fs::remove_file(file("alpha")).unwrap());
    app_running.at("back", || synthetic_of(&file("alpha"), b"campaign-alpha"));
    app_running.at("gone again", || std::fs::remove_file(file("alpha")).unwrap());
    app_running.end();

    let [before, written, changed, held, back, let_go] = ["before.json", "written.json", "changed.json", "held.json", "back.json", "let-go.json"].map(|name| run.snapshot(name));
    let entries = |end: &Value| -> Vec<(String, String)> {
        let named = |entry: &Value| Path::new(entry["path"].as_str().unwrap()).strip_prefix(&library).unwrap().with_extension("").to_string_lossy().replace('\\', "/");
        end["app"]["library"]["entries"].as_array().unwrap().iter().map(|entry| (named(entry), entry["id"].as_str().unwrap().to_owned())).collect()
    };
    let with_quiet = |first: &[(&str, &str)]| -> Vec<(String, String)> { first.iter().map(|(name, campaign)| ((*name).to_owned(), id(campaign))).chain(quiet.iter().map(|name| (name.clone(), id(&format!("campaign-{name}"))))).collect() };
    let opened = |end: &Value| end["library"]["opened"].as_u64().unwrap();
    let cost = |start: &Value| (start["library"]["lists"].as_u64().unwrap(), opened(start));
    assert_eq!((cost(&first), cost(&before)), ((1, QUIET as u64 + 3), (1, 0)), "a start lists the folder once, and opens a recording only if it has not seen it before");
    assert_eq!(entries(&before), with_quiet(&[("alpha", "campaign-alpha"), ("bravo", "campaign-bravo"), ("older/charlie", "campaign-older/charlie")]));
    assert_eq!(entries(&written), with_quiet(&[("alpha", "campaign-alpha"), ("bravo", "campaign-other"), ("echo", "campaign-echo"), ("older/charlie", "campaign-older/charlie")]), "a recording that is being written keeps its campaign, one that was replaced has the new one");
    assert!(opened(&written) - opened(&before) < entries(&before).len() as u64, "and only what was written is opened: {} and {}", opened(&before), opened(&written));
    assert_eq!(written["app"]["library"]["edit"]["why"], json!(app_base::library_ops::OTHER_CAMPAIGN), "a rename meant for the campaign that was there before is refused");

    let mut moved = with_quiet(&[("alpha", "campaign-alpha"), ("delta", "campaign-delta"), ("echo", "campaign-second"), ("newer/charlie", "campaign-older/charlie")]);
    moved[4].0 = "Quiet 00".into();
    assert_eq!(entries(&changed), moved, "a new recording, a renamed folder, a changed spelling and a deleted file are followed, and a file written just before its spelling changed stands there once");
    assert!([&written, &changed, &held, &back, &let_go].iter().all(|end| end["library"]["lists"] == before["library"]["lists"]), "without listing the folder again");

    let echo = row_at(&changed, "echo");
    assert_eq!((row_at(&held, "echo"), row_at(&back, "echo")), (echo, echo), "a row stays where it is while the pointer is on the list");
    assert!(find(&held, "alpha").is_none(), "but the recording that is gone can no longer be used");
    assert_eq!(row_at(&back, "alpha"), row_at(&changed, "alpha"), "and has its old place when it is back");
    assert!(row_at(&let_go, "echo")[1] < echo[1] && find(&let_go, app_shell::chrome::NO_LONGER_HERE).is_none(), "the gap closes when the pointer leaves");
}

#[test]
fn a_recording_that_appears_after_the_watch_begins_and_before_the_listing_is_there_once() {
    app_shell::install();
    let run = Run::new("watched-first");
    let (library, staged) = (run.dir.join("library"), run.dir.join("arrives.battleplan"));
    std::fs::create_dir_all(&library).unwrap();
    synthetic_of(&library.join("there.battleplan"), b"campaign-there");
    synthetic_of(&staged, b"campaign-arrives");
    let rest = || vec![frames(2), json!("settle"), frames(2)];
    let end = run.play(script([
        vec![json!({ "scratch": run.dir.to_string_lossy() })],
        past_first_run(),
        rest(),
        vec![json!({ "press": "Settings" }), frames(2), json!("hold-pool")],
        type_folder("Recordings Folder", &library.to_string_lossy()),
        vec![becomes("/library/watching", json!(library)), json!({ "rename": [staged, library.join("arrives.battleplan")] }), frames(3), json!({ "snapshot": run.path("held.json") }), json!("release-pool")],
        rest(),
        rest(),
    ]), &[]);
    let held = run.snapshot("held.json");
    assert_eq!((&held["app"]["library"]["state"], &held["app"]["library"]["entries"]), (&json!("reading"), &json!([])), "the folder is watched before it is read");
    let names: Vec<&str> = end["app"]["library"]["entries"].as_array().unwrap().iter().map(|entry| entry["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["arrives", "there"], "what appears in between is neither missed nor shown twice");
    assert_eq!(end["library"]["lists"], held["library"]["lists"], "and one listing is enough");
}

#[test]
fn a_pinned_recording_that_turns_up_does_not_push_the_rows_under_the_pointer_away() {
    app_shell::install();
    let run = Run::new("pins-arrive");
    let library = run.dir.join("library");
    let file = |name: &str| library.join(format!("{name}.battleplan"));
    std::fs::create_dir_all(&library).unwrap();
    for name in ["open", "middle"] {
        synthetic_of(&file(name), format!("campaign-{name}").as_bytes());
    }
    let pin = |name: &str| app(json!({ "Note": { "Pin": [campaign_hex(&format!("campaign-{name}")), file(name), true] } }));
    let settled = || vec![frames(2), json!("settle"), frames(2)];
    let started = || [vec![json!({ "scratch": run.dir.to_string_lossy() }), app(json!({ "Load": file("open") })), json!("settle"), frames(1), pin("middle"), pin("early")], settled(), settled()].concat();
    let shot = |name: &str| json!({ "snapshot": run.path(name) });

    OutsideChanges::start(&run, &library, "probe.script.json", script([started(), vec![shot("probe.json")]])).end();
    let middle = row_at(&run.snapshot("probe.json"), "middle");

    let mut app_running = OutsideChanges::start(&run, &library, "pins.script.json", script([
        started(),
        vec![point_at(middle), frames(3), shot("before.json")],
        outside("arrives"),
        vec![becomes("/app/library/entries/0/id", json!(campaign_hex("campaign-early")))],
        settled(),
        vec![shot("held.json"), json!({ "move": { "x": 640.0, "y": 1.0 } }), frames(3), shot("let-go.json")],
    ]));
    app_running.at("arrives", || synthetic_of(&file("early"), b"campaign-early"));
    app_running.end();

    let [before, held, let_go] = ["before.json", "held.json", "let-go.json"].map(|name| run.snapshot(name));
    assert_eq!(row_at(&before, "middle"), middle);
    assert_eq!((row_at(&held, "middle"), find(&held, "early").is_none()), (middle, true), "the row under the pointer stays where it is");
    assert!(row_at(&let_go, "early")[1] < row_at(&let_go, "middle")[1], "and the pinned recording takes its place above it when the pointer leaves");
}

#[test]
fn replace_on_open_preserves_an_unopened_capture_in_the_default_profile() {
    app_shell::install();
    let run = Run::new("default-capture-replace");
    let recording = run.recording("campaign");
    let profile = run.dir.join("profile");
    let default_folders = platform::Folders::under(&profile, &profile);
    let captures = default_folders.captures().unwrap();
    std::fs::create_dir_all(&captures).unwrap();
    let capture = captures.join("real.battleplan");
    std::fs::copy(&recording, &capture).unwrap();
    let original = std::fs::read(&capture).unwrap();
    let garbage = default_folders.data().unwrap().join("garbage.bin");
    std::fs::write(&garbage, vec![9u8; 64]).unwrap();

    let script_path = run.dir.join("default-profile.json");
    let steps = script([vec![json!({ "replace-on-open": garbage.to_string_lossy() })], opened(capture.to_str().unwrap())]);
    std::fs::write(&script_path, serde_json::to_vec(&steps).unwrap()).unwrap();
    let mut command = Command::new(battleplan());
    command.arg("--headless").arg("--script").arg(&script_path).arg("--size").arg("640x400");
    for (name, value) in platform::redirect(&profile, &profile) {
        command.env(name, value);
    }
    let out = command.output().unwrap();
    let said_default = said(&out);
    assert!(!out.status.success() && said_default.contains(app_shell::script::NEEDS_DATA) && said_default.contains("replace-on-open"), "replace-on-open without --data is refused by name: {said_default}");
    assert_eq!(std::fs::read(&capture).unwrap(), original, "an unopened capture in the default profile is untouched");

    let mut same = Command::new(battleplan());
    same.arg("--headless").arg("--data").arg(&profile).arg("--script").arg(&script_path).arg("--size").arg("640x400");
    for (name, value) in platform::redirect(&profile, &profile) {
        same.env(name, value);
    }
    let out_same = same.output().unwrap();
    let said_same = said(&out_same);
    assert!(!out_same.status.success() && said_same.contains(app_shell::script::NEEDS_DATA) && said_same.contains("replace-on-open"), "replace-on-open with --data pointing at the default profile is refused by name: {said_same}");
    assert_eq!(std::fs::read(&capture).unwrap(), original, "an unopened capture is untouched when --data matches the default profile");

    let (game, user) = (run.dir.join("game"), run.dir.join("user"));
    std::fs::create_dir_all(&game).unwrap();
    std::fs::create_dir_all(&user).unwrap();
    let in_user = user.join("saved.battleplan");
    std::fs::copy(&recording, &in_user).unwrap();
    let in_run_garbage = run.dir.join("garbage.bin");
    std::fs::write(&in_run_garbage, vec![7u8; 64]).unwrap();
    let end = run.play(
        script([vec![json!({ "replace-on-open": in_run_garbage.to_string_lossy() })], opened(in_user.to_str().unwrap())]),
        &["--game", game.to_str().unwrap(), "--user", user.to_str().unwrap()],
    );
    assert!(end["app"]["campaigns"][0]["why"].as_str().unwrap_or("").contains(app_shell::io::RECORDING_DESTINATION), "a target inside a configured user folder is refused: {:#}", end["app"]["campaigns"][0]);
    assert_eq!(std::fs::read(&in_user).unwrap(), original, "the file inside the configured user folder is intact");
}

#[test]
fn idle_time_before_close_does_not_expire_a_new_save_deadline() {
    app_shell::install();
    let run = Run::new("idle-before-close");
    let mut changed = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    changed["appearance"]["scheme"] = json!("Light");
    let idle = json!({ "frames": { "count": 1, "dt": app_state::leaving::FINISH_SECONDS + 1.0 } });
    let closing = run.dir.join("closing.json");
    let steps = script([vec![frames(1), json!("hold-saves"), app(json!({ "Settings": changed })), frames(5), idle, app(json!({ "Leave": "Close" })), frames(1), json!({ "snapshot": closing.to_string_lossy() }), json!("release-saves"), frames(60)]]);
    let out = run.attempt(steps, &run.dir.join("end.json"), &[]);
    assert!(closing.exists(), "the app did not leave on the turn of the request, before the save could drain: {}", said(&out));
    let at_close = run.snapshot("closing.json");
    assert_eq!(at_close["app"]["leaving"]["state"], "finishing", "the idle seconds before the request are not charged to the drain: {:#}", at_close["app"]["leaving"]);
    assert!(out.status.success(), "the save finished within its deadline once the writer was released: {}", said(&out));
    let written: Value = serde_json::from_slice(&std::fs::read(config(&run).join("settings.json")).unwrap()).unwrap();
    assert_eq!(written["document"]["appearance"]["scheme"], "Light", "the change reached the disk");
}

fn twenty_armies(run: &Run) -> String {
    use dashboard_base::test_fixtures::Army;
    const NAMES: [&str; 20] = [
        "Aldenmark", "Bramwell", "Corvinal", "Dornakia", "Elsworth",
        "Falcoria", "Grimhold", "Halcyona", "Ivernian", "Jorviken",
        "Kestrela", "Loriend", "Mordaina", "Norheima", "Oakhaven",
        "Prydaina", "Quellona", "Rivenora", "Solvanga", "Tarnhelm",
    ];
    const TAGS: [&str; 20] = ["Q01", "Q02", "Q03", "Q04", "Q05", "Q06", "Q07", "Q08", "Q09", "Q10", "Q11", "Q12", "Q13", "Q14", "Q15", "Q16", "Q17", "Q18", "Q19", "Q20"];
    let armies: Vec<Army> = NAMES.iter().zip(TAGS).zip((1..=20u32).rev()).map(|((name, tag), divisions)| Army { tag, name, divisions }).collect();
    let path = run.dir.join("twenty-armies.battleplan");
    dashboard_base::test_fixtures::fixture_army_recording(&path, dashboard_base::test_fixtures::CAMPAIGN, 48, &armies);
    path.to_string_lossy().into_owned()
}
fn custom_page(placements: Vec<app_state::layout::Placement>) -> app_state::layout::PagesDocument {
    use app_state::layout::{Catalogue, PageId};
    let mut document = Catalogue::default().document();
    let page = &mut document.pages[0];
    page.id = PageId("custom".into());
    page.label = Some("Custom".into());
    page.layouts[0].placements = placements;
    document.shown = page.id.clone();
    document
}

fn place_view(kind: &str, view: &str, id: u32, cell: app_state::layout::Cell) -> app_state::layout::Placement {
    let catalogue = app_shell::catalogue::build();
    catalogue.placement(&app_state::layout::ViewRef { kind: kind.into(), view: view.into() }, app_state::layout::PlacementId(id), Some(cell)).unwrap()
}

#[test]
fn choosing_a_country_from_the_prompt_draws_the_tile_and_unknown_countries_say_so_by_name() {
    app_shell::install();
    use app_state::layout::Cell;
    use app_shell::header::FIND_COUNTRY;
    let run = Run::unscaled("choose-country-prompt");
    let recording = run.recording("campaign");
    pages_file(&run, &custom_page(vec![place_view("factories", "country", 1, Cell { x: app_state::layout::Share::ZERO, y: 0, w: app_state::layout::Share::new(1, 2), h: 10 })]));

    let probe = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2)]]), &[]);
    assert_eq!(widget(&probe, 1)["body"], "choose", "unpinned card starts in Choose: {:#}", widget(&probe, 1));
    let a11y_choose = probe["accessibility"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["role"] == "Button" && n["label"] == "Choose Country")
        .expect("Choose country button in accessibility tree");
    let actions: Vec<&str> = a11y_choose["actions"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(actions.contains(&"Click"), "Choose country exposes Click action in AccessKit: {actions:?}");
    let a11y_bounds = rect(a11y_choose).expect("Choose country has its own bounds");
    let widget_bounds: Vec<f64> = widget(&probe, 1)["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    assert!(a11y_bounds[2] - a11y_bounds[0] < widget_bounds[2] - widget_bounds[0], "Choose country has button bounds smaller than the tile: {a11y_bounds:?} vs {widget_bounds:?}");

    let choose = widget(&probe, 1)["semantics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["role"] == "Button" && n["name"] == "Choose Country")
        .expect("Choose country button in widget semantics");
    let b: Vec<f64> = choose["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);

    let select_all = json!({ "key": { "name": "A", "ctrl": true } });
    let steps = script([
        opened(&recording),
        vec![
            frames(2), json!("settle"), frames(2),
            json!({ "a11y-click": "Choose Country" }), frames(2),
            json!({ "snapshot": run.path("a11y_opened.json") }),
            json!({ "key": { "name": "Escape" } }), frames(2),
            json!({ "click": { "x": widget_bounds[0] + 16.0, "y": widget_bounds[1] + 80.0 } }), frames(1),
            json!({ "key": { "name": "Enter" } }), frames(2),
            json!({ "snapshot": run.path("key_opened.json") }),
            json!({ "key": { "name": "Escape" } }), frames(2),
            json!({ "click": { "x": cx, "y": cy } }), frames(2),
            json!({ "snapshot": run.path("opened.json") }),
            json!({ "press": FIND_COUNTRY }), frames(1),
            json!({ "text": "Narnia" }), frames(2),
            json!({ "snapshot": run.path("unknown.json") }),
            json!({ "press": FIND_COUNTRY }), frames(1),
            select_all, json!({ "text": "Zedland" }), frames(2),
            json!({ "press": "Zedland (ZZA)" }), frames(2), json!("settle"), frames(2), json!("settle"), frames(2),
        ],
    ]);
    let end = run.play(steps, &[]);
    assert_eq!(run.snapshot("a11y_opened.json")["popover"].as_u64(), Some(1), "AccessKit activation on Choose country opens the Countries popover");
    assert_eq!(run.snapshot("key_opened.json")["popover"].as_u64(), Some(1), "keyboard Enter on Choose state opens the Countries popover");
    let opened_snap = run.snapshot("opened.json");
    assert_eq!(opened_snap["popover"].as_u64(), Some(1), "clicking Choose country opens the Countries popover: {:#}", opened_snap["intents"]);
    assert!(find(&opened_snap, FIND_COUNTRY).is_some(), "the Countries popover offers a country search field");

    let unknown_snap = run.snapshot("unknown.json");
    assert!(
        unknown_snap["accessibility"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| [n["label"].as_str(), n["value"].as_str()].into_iter().flatten().any(|text| text == app_shell::components::picker::NO_MATCHING_COUNTRIES)),
        "searching an unknown country says no country matches, without repeating the search"
    );

    assert!(end["popover"].is_null(), "picking a country closes the popover");
    assert_eq!(widget(&end, 1)["body"], "picture", "the tile now draws its data: {:#}", widget(&end, 1));
    let sem_names: Vec<&str> = widget(&end, 1)["semantics"].as_array().unwrap().iter().flat_map(|n| [n["name"].as_str(), n["value"].as_str()]).flatten().collect();
    assert!(sem_names.iter().any(|n| n.contains("Zedland")), "the drawn tile names Zedland: {sem_names:?}");
}

#[test]
fn the_scoreboard_lists_every_measure_once_and_a_switch_adds_or_removes_its_column() {
    app_shell::install();
    let run = Run::unscaled("scoreboard-measures");
    let recording = run.recording("campaign");
    pages_file(&run, &fixture::of(&[("scoreboard", "default")]));
    let press = |label: &str| vec![json!({ "press": label }), frames(3), json!("settle"), frames(3)];
    let end = run.play(script([
        opened(&recording),
        vec![frames(3), json!("settle"), frames(3)],
        press("Configure Scoreboard"),
        press("Columns"),
        vec![json!({ "snapshot": run.path("listed.json") })],
        press("Show Nukes"),
        press("Show Stability"),
        vec![json!({ "snapshot": run.path("added.json") })],
        press("Hide Nukes"),
        press("Hide Stability"),
    ]), &[]);
    let off = |snapshot: &Value| ["Show Nukes", "Show Stability"].iter().all(|label| find(snapshot, label).is_some());
    let listed = run.snapshot("listed.json");
    assert!(find(&listed, "Measures").is_none(), "one list holds the measures and the columns");
    assert!(find(&listed, "Hide Factories").is_some() && off(&listed));
    let added = run.snapshot("added.json");
    assert!(["Hide Nukes", "Hide Stability"].iter().all(|label| find(&added, label).is_some()), "a measure that is on can always be turned off, recorded or not");
    assert!(off(&end), "and its switch goes back");
}

#[test]
fn the_header_country_reaches_unpinned_cards_while_pinned_cards_and_multi_country_views_stay_put() {
    app_shell::install();
    use app_state::layout::{Cell, OptionValue};
    use app_shell::header::{CHOOSE_COUNTRY, HEADER};
    let run = Run::unscaled("header-reaches-cards");
    let recording = run.recording("campaign");
    let table = place_view("army-size", "table", 1, Cell { x: app_state::layout::Share::ZERO, y: 0, w: app_state::layout::Share::new(1, 2), h: 10 });
    let following = place_view("factories", "country", 2, Cell { x: app_state::layout::Share::new(1, 2), y: 0, w: app_state::layout::Share::new(1, 2), h: 10 });
    let mut pinned = place_view("factories", "country", 3, Cell { x: app_state::layout::Share::ZERO, y: 10, w: app_state::layout::Share::new(1, 2), h: 10 });
    pinned.options.insert("country".into(), OptionValue::Country(Some("ZZB".into())));
    let multi = place_view("factories", "race", 4, Cell { x: app_state::layout::Share::new(1, 2), y: 10, w: app_state::layout::Share::new(1, 2), h: 10 });
    pages_file(&run, &custom_page(vec![table, following, pinned, multi]));

    let show = || vec![json!({ "resize": [1280, 1200] }), seek(24), frames(2), json!("settle"), frames(2), json!("settle"), frames(2)];
    let probe = run.play(script([opened(&recording), show()]), &[]);
    assert_eq!(widget(&probe, 2)["body"], "choose", "unpinned card starts unbound before a header country is picked");
    assert_eq!(widget(&probe, 3)["body"], "picture", "pinned card draws Bexmark immediately");
    assert_eq!(widget(&probe, 4)["body"], "picture", "multi-country bars draw immediately");

    let zed_row = widget(&probe, 1)["semantics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| {
            matches!(n["role"].as_str(), Some("Row" | "Cell"))
                && (n["name"].as_str().is_some_and(|name| name.contains("Zedland") || name.contains("ZZA"))
                    || n["value"].as_str().is_some_and(|v| v.contains("Zedland") || v.contains("ZZA")))
        })
        .unwrap_or_else(|| panic!("Zedland row in army-size/table: {:#}", widget(&probe, 1)["semantics"]));
    let r: Vec<f64> = zed_row["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let (rx, ry) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);

    let choose = format!("{HEADER}: {CHOOSE_COUNTRY}");
    let steps = script([
        opened(&recording),
        show(),
        vec![json!({ "click": { "x": rx, "y": ry } })],
        settled(run.path("clicked.json")),
        vec![
            json!({ "press": choose }), frames(2),
            json!({ "press": "Zedland (ZZA)" }), frames(2), json!("settle"), frames(2), json!("settle"), frames(2),
        ],
    ]);
    let end = run.play(steps, &[]);
    let clicked = run.snapshot("clicked.json");
    assert!(find(&clicked, &choose).is_some(), "clicking a table row leaves the header country unset");
    assert_eq!(clicked["app"]["playback"]["hour"], 24, "clicking a table row keeps the playback hour");
    assert_eq!(widget(&clicked, 2)["body"], "choose", "the unpinned card still awaits a header choice");
    assert!(find(&end, &format!("{HEADER}: Zedland (ZZA)")).is_some(), "choosing Zedland in the header sets the country");
    assert_eq!(widget(&end, 2)["body"], "picture", "the unpinned card receives Zedland from the header: {:#}", widget(&end, 2));
    let following_names: Vec<&str> = widget(&end, 2)["semantics"].as_array().unwrap().iter().flat_map(|n| [n["name"].as_str(), n["value"].as_str()]).flatten().collect();
    assert!(following_names.iter().any(|n| n.contains("Zedland")), "unpinned card draws Zedland: {following_names:?}");
    let pinned_names: Vec<&str> = widget(&end, 3)["semantics"].as_array().unwrap().iter().flat_map(|n| [n["name"].as_str(), n["value"].as_str()]).flatten().collect();
    assert!(pinned_names.iter().any(|n| n.contains("Bexmark") && n.contains("Pinned")), "pinned card stays on Bexmark: {pinned_names:?}");
    let multi_text: Vec<&str> = widget(&end, 4)["semantics"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|n| [n["name"].as_str(), n["value"].as_str()].into_iter().flatten())
        .collect();
    assert!(
        multi_text.iter().any(|t| t.contains("Zedland") || t.contains("ZZA")) && multi_text.iter().any(|t| t.contains("Bexmark") || t.contains("ZZB")),
        "multi-country bars keep every country: {multi_text:?}"
    );
}

#[test]
fn a_tiles_custom_title_and_zoom_change_the_drawn_frame_and_body_scale() {
    app_shell::install();
    use app_state::layout::Cell;
    use app_shell::arrange::{TITLE, ZOOM};
    let run = Run::unscaled("title-and-zoom");
    let recording = run.recording("campaign");
    pages_file(&run, &custom_page(vec![place_view("factories", "race", 1, Cell { x: app_state::layout::Share::ZERO, y: 0, w: app_state::layout::Share::new(2, 3), h: 10 })]));

    let probe = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2), json!("settle"), frames(2)]]), &[]);
    let row_height = |snap: &Value| -> f64 {
        let item = widget(snap, 1)["semantics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["role"] == "ListItem")
            .expect("drawn bar row");
        let b: Vec<f64> = item["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        b[3] - b[1]
    };
    let base_row = row_height(&probe);
    let menu = widget(&probe, 1)["semantics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["role"] == "Button" && n["name"].as_str().is_some_and(|name| name.starts_with("Configure ")))
        .expect("widget menu button");
    let mb: Vec<f64> = menu["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let (mx, my) = ((mb[0] + mb[2]) / 2.0, (mb[1] + mb[3]) / 2.0);

    let open_snap = run.play(
        script([opened(&recording), vec![frames(2), json!("settle"), frames(2), json!({ "click": { "x": mx, "y": my } }), frames(2)]]),
        &[],
    );
    let zoom_slider = open_snap["accessibility"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["role"] == "Slider" && n["label"] == ZOOM)
        .expect("Zoom % slider in settings popover");
    let zb = rect(zoom_slider).expect("Zoom slider bounds");
    let (z_from, z_to, zy) = (zb[0] + (zb[2] - zb[0]) * 0.5, zb[0] + (zb[2] - zb[0]) * 0.9, (zb[1] + zb[3]) / 2.0);

    let steps = script([
        opened(&recording),
        vec![
            frames(2), json!("settle"), frames(2), json!("settle"), frames(2),
            json!({ "click": { "x": mx, "y": my } }), frames(2),
            json!({ "down": { "x": z_from, "y": zy } }), frames(1),
            json!({ "move": { "x": z_to, "y": zy } }), frames(1),
            json!({ "up": { "x": z_to, "y": zy } }), frames(2),
            json!({ "press": TITLE }), frames(1),
            json!({ "text": "Heavy Industry" }), json!({ "key": { "name": "Enter" } }), frames(2),
            json!({ "key": { "name": "Escape" } }), frames(2),
        ],
    ]);
    let end = run.play(steps, &[]);
    let saved_zoom = end["documents"]["layouts"]["pages"][0]["layouts"][0]["placements"][0]["zoom"].as_u64().expect("saved zoom");
    assert!(saved_zoom > 125, "dragging the Zoom slider raised placement zoom: {saved_zoom}");
    let region = widget(&end, 1)["semantics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["role"] == "Region")
        .expect("frame region node");
    assert_eq!(region["name"], "Heavy Industry", "custom title is drawn in the widget frame: {:#}", widget(&end, 1)["semantics"]);
    assert!(
        widget(&end, 1)["semantics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["role"] == "Button" && n["name"] == "Heavy Industry view: Race"),
        "view switch keeps view labels under the custom title: {:#}",
        widget(&end, 1)["semantics"]
    );
    let zoomed_row = row_height(&end);
    assert!(zoomed_row > base_row * 1.25, "zoom scaled the drawn body rows: {zoomed_row} vs {base_row}");
}

#[test]
fn a_saved_90_percent_interface_opens_at_the_same_size_as_the_new_100_percent() {
    app_shell::install();
    let run = Run::new("interface-baseline");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let fresh = opened_dashboard(&run, &recording);
    let mut old = app_state::settings::Settings::default();
    old.map.interface_scale = 90;
    old.map.map_scale = Some(125);
    let document = serde_json::to_string(&old).unwrap();
    std::fs::write(config(&run).join("settings.json"), format!(r#"{{"version":1,"document":{document}}}"#)).unwrap();
    let restored = opened_dashboard(&run, &recording);
    assert_eq!(restored["app"]["settings"]["map"]["map_scale"], 125);
    for snapshot in [&fresh, &restored] {
        assert_eq!(snapshot["app"]["settings"]["map"]["interface_scale"], 100);
        let close = find(snapshot, app_shell::frame::input::CLOSE_WINDOW).unwrap();
        assert!((rect(close).unwrap()[2] * 0.9 - 1280.0).abs() <= 1.0);
    }
    assert_eq!(fresh["dashboard"]["area"], restored["dashboard"]["area"]);
}

#[test]
fn ctrl_wheel_zooms_the_hovered_widget_or_the_interface_and_keeps_both() {
    app_shell::install();
    let run = Run::new("ctrl-wheel-zoom");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let before = opened_dashboard(&run, &recording);
    let first = widget(&before, 1)["name"].as_str().unwrap();
    let [left, top, right, bottom] = rect(find(&before, first).unwrap()).unwrap();
    let x = left.midpoint(right);
    let body = top.midpoint(bottom);
    let wheel = |x: f64, y: f64, dy: f64| json!({ "wheel": { "x": x, "y": y, "dy": dy, "unit": "line", "ctrl": true } });
    let scale = app_state::settings::interface_zoom(app_state::settings::DEFAULT_INTERFACE_SCALE);
    let half = json!({ "wheel": { "x": x, "y": body, "dy": app_state::export::WHEEL_PIXELS_PER_LINE / scale / 2.0, "ctrl": true } });
    let end = run.play(script([
        opened(&recording),
        vec![frames(2), wheel(x, body, 2.0), frames(3), json!({ "snapshot": run.path("body.json") })],
        vec![wheel(x, top + 10.0, -1.0), frames(3), json!({ "snapshot": run.path("header.json") })],
        vec![app(json!({ "Pages": "Edit" })), frames(3), half.clone(), frames(1), half, frames(2), app(json!({ "Pages": "Done" })), frames(3), json!({ "snapshot": run.path("saved.json") })],
        vec![wheel(40.0, 80.0, 1.0), frames(3), json!({ "snapshot": run.path("sidebar.json") })],
        vec![wheel(40.0, 80.0, -2.0), frames(3), json!("settle")],
    ]), &[]);
    let zooms = |state: &Value| {
        let placements = &state["documents"]["layouts"]["pages"][0]["layouts"][0]["placements"];
        json!([placements[0]["zoom"], placements[1]["zoom"], state["app"]["settings"]["map"]["interface_scale"]])
    };
    assert_eq!(zooms(&before), json!([100, 100, 100]));
    assert_eq!(zooms(&run.snapshot("body.json")), json!([110, 100, 100]));
    assert_eq!(zooms(&run.snapshot("header.json")), json!([105, 100, 100]));
    assert_eq!(zooms(&run.snapshot("saved.json")), json!([110, 100, 100]), "two half steps zoom the draft under the edit controls");
    assert_eq!(zooms(&run.snapshot("sidebar.json")), json!([110, 100, 110]));
    assert_eq!(zooms(&end), json!([110, 100, 90]));
    assert_eq!(zooms(&opened_dashboard(&run, &recording)), zooms(&end), "both zoom levels survive reopening the app");
    let reset = run.play(script([opened(&recording), vec![json!({ "key": { "name": "0", "ctrl": true } }), frames(3), json!("settle")]]), &[]);
    assert_eq!(zooms(&reset), json!([110, 100, 100]), "Ctrl+0 restores the default interface scale and preserves widget zoom");
}

#[test]
fn tables_scroll_down_with_the_wheel_take_typeahead_letters_and_copy_on_ctrl_c() {
    app_shell::install();
    use app_state::layout::{Cell, OptionValue};
    let run = Run::unscaled("table-wheel-keys");
    let recording = twenty_armies(&run);
    let mut table = place_view("army-size", "table", 1, Cell { x: app_state::layout::Share::ZERO, y: 0, w: app_state::layout::Share::new(1, 2), h: 7 });
    table.options.insert("top".into(), OptionValue::Count(None));
    pages_file(&run, &custom_page(vec![table]));

    let probe = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2), json!("settle"), frames(2)]]), &[]);
    assert_eq!(widget(&probe, 1)["body"], "picture", "table draws its 20 countries: {:#}", widget(&probe, 1));
    let visible_rows = |snap: &Value| -> Vec<(String, f64, f64)> {
        widget(snap, 1)["semantics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["role"] == "Row")
            .filter_map(|n| {
                let b = n["shown"].as_array()?;
                Some((n["name"].as_str()?.to_owned(), b[1].as_f64()?, b[3].as_f64()?))
            })
            .collect()
    };
    let top_rows = visible_rows(&probe);
    let first_in_view = |snap: &Value| -> Option<String> {
        visible_rows(snap).into_iter().find(|(_, y0, y1)| *y1 - *y0 > 1.0).map(|(name, _, _)| name)
    };
    assert_eq!(first_in_view(&probe).as_deref(), Some("Aldenmark"), "starts at Aldenmark: {top_rows:?}");
    let r: Vec<f64> = widget(&probe, 1)["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let (wx, wy) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    let name_x = r[0] + (r[2] - r[0]) * 0.15;

    let steps = script([
        opened(&recording),
        vec![
            frames(2), json!("settle"), frames(2), json!("settle"), frames(2),
            json!({ "wheel": { "x": wx, "y": wy, "dy": -120.0 } }), frames(2),
            json!({ "snapshot": run.path("scrolled.json") }),
            json!({ "wheel": { "x": wx, "y": wy, "dy": -2.0, "unit": "line" } }), frames(60),
            json!({ "snapshot": run.path("scrolled_lines.json") }),
            json!({ "click": { "x": name_x, "y": wy } }), frames(1), json!("settle"), frames(1),
            json!({ "key": { "name": "Home" } }), frames(1),
            json!({ "key": { "name": "J" } }), frames(60),
        ],
        settled(run.path("keyed.json")),
        vec![
            json!({ "frames": { "count": 1, "dt": 1.5 } }),
            json!({ "text": "t" }), frames(60),
        ],
        settled(run.path("typed.json")),
        vec![
            json!({ "key": { "name": "C", "ctrl": true } }), frames(2),
        ],
    ]);
    let end = run.play(steps, &[]);
    let scrolled = run.snapshot("scrolled.json");
    let first_after_px = first_in_view(&scrolled);
    assert_ne!(first_after_px.as_deref(), Some("Aldenmark"), "wheel-down scrolls the first visible row past Aldenmark: {:?}", visible_rows(&scrolled));
    assert_eq!(widget(&scrolled, 1)["shown"][1], widget(&probe, 1)["shown"][1], "scrolling inside the table does not scroll the outer page");
    let scrolled_lines = run.snapshot("scrolled_lines.json");
    let first_after_lines = first_in_view(&scrolled_lines);
    assert_ne!(first_after_lines, first_after_px, "line-unit wheel-down scrolls further down: {first_after_lines:?} vs {first_after_px:?}");
    assert_eq!(widget(&scrolled_lines, 1)["shown"][1], widget(&probe, 1)["shown"][1], "line-unit table scroll does not scroll the outer page");

    let keyed = run.snapshot("keyed.json");
    let keyed_rows = visible_rows(&keyed);
    assert!(keyed_rows.iter().any(|(r, y0, y1)| y1 - y0 > 1.0 && r.contains("Jorviken")), "pressing Key::J jumps typeahead to Jorviken: {keyed_rows:?}");
    let typed = run.snapshot("typed.json");
    let typed_rows = visible_rows(&typed);
    assert!(typed_rows.iter().any(|(r, y0, y1)| y1 - y0 > 1.0 && r.contains("Tarnhelm")), "typing 't' jumps typeahead to Tarnhelm: {typed_rows:?}");
    let copied = end["copied"].as_str().expect("Ctrl+C copies the focused table row");
    assert!(copied.contains("Tarnhelm"), "copied row is Tarnhelm: {copied}");
}

#[test]
fn copy_diagnostics_copies_the_shown_report_without_typed_keys_or_frame_samples() {
    app_shell::install();
    use app_shell::chrome::LIBRARY;
    use app_shell::settings_page::{COPY_REPORT as COPY, SHOW_REPORT};
    let about = app_shell::settings_page::section_label(app_state::app::Section::About);
    let run = Run::new("copy-diagnostics-clean");
    let recording = run.recording("campaign");
    let steps = script([
        opened(&recording),
        vec![
            json!({ "press": LIBRARY }), frames(2),
            json!({ "text": "secret-campaign-query" }), frames(2),
            json!({ "press": "Settings" }), frames(2),
            json!({ "press": about }), frames(2), json!("settle"), frames(2),
            json!({ "a11y-click": SHOW_REPORT }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("shown.json") }),
            json!({ "a11y-click": COPY }), frames(2),
        ],
    ]);
    let end = run.play(steps, &[]);
    let shown = run.snapshot("shown.json");
    let shown_text = shown["accessibility"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["value"].as_str())
        .find(|v| v.contains("\"versions\""))
        .expect("diagnostics text on screen")
        .to_owned();
    let copied_text = end["copied"].as_str().expect("Copy put text on the clipboard");
    let shown_json: Value = serde_json::from_str(&shown_text).unwrap();
    let copied_json: Value = serde_json::from_str(copied_text).unwrap();
    assert_eq!(copied_json, shown_json, "Copy copies the Diagnostics report shown on screen");
    for forbidden in ["secret-campaign-query", "keysGiven", "heldWhilePlaying", "\"app\""] {
        assert!(!copied_text.contains(forbidden), "Copy Diagnostics must not leak {forbidden}");
    }
}

fn forked(path: &Path) {
    dashboard_base::test_fixtures::fixture_forked_recording(path, b"campaign-forked", 48, 24, 10);
}

fn shown_branch(snapshot: &Value) -> Option<u64> {
    snapshot["app"]["shown"]["branch"].as_u64()
}

fn branches(snapshot: &Value) -> Vec<Value> {
    snapshot["app"]["campaigns"][0]["branches"].as_array().cloned().unwrap_or_default()
}

fn labelled<'a>(snapshot: &'a Value, starts: &str) -> Vec<&'a str> {
    snapshot["accessibility"].as_array().unwrap().iter().filter_map(|node| node["label"].as_str()).filter(|label| label.starts_with(starts)).collect()
}

#[test]
fn a_fork_s_chosen_history_is_the_one_the_map_and_the_dashboard_show_and_reopening_restores_it() {
    app_shell::install();
    let run = Run::new("fork");
    let path = run.dir.join("forked.battleplan");
    forked(&path);
    let recording = path.to_string_lossy().into_owned();
    fixture::install(&run);
    let probe = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2)]]), &[]);
    let held = branches(&probe);
    assert_eq!(held.len(), 2, "a reload to an earlier hour forks the recording: {held:#?}");
    let main = held.iter().find(|branch| branch["main"] == true).expect("one history is the main one");
    let left = held.iter().find(|branch| branch["main"] == false).expect("and one was left behind");
    let (main_id, left_id) = (main["id"].as_u64().unwrap(), left["id"].as_u64().unwrap());
    assert_eq!(shown_branch(&probe), Some(main_id), "the main history is shown first");
    let title = labelled(&probe, app_shell::chrome::BRANCHES).first().map(|label| (*label).to_owned()).expect("the transport offers the recording's branches");
    let fork = held.iter().find_map(|branch| branch["fork"].as_i64()).map(|hour| i32::try_from(hour).unwrap()).expect("the left history records where it forked");
    assert!(labels(&probe).contains(&app_shell::chrome::loaded_a_save(fork)), "the fork is marked on the timeline at its date: {:?}", labels(&probe));

    let hours = |branch: &Value, key: &str| i32::try_from(branch[key].as_i64().unwrap()).unwrap();
    let listed: Vec<app_state::session::Branch> = held.iter().map(|branch| app_state::session::Branch { id: branch["id"].as_u64().unwrap(), player_slot: None, extent: playback_clock::Extent { first: hours(branch, "first"), last: hours(branch, "last") }, gaps: Vec::new(), fork: branch["fork"].as_i64().map(|hour| i32::try_from(hour).unwrap()), joins: Vec::new(), main: branch["main"] == true }).collect();
    let rows = app_shell::chrome::history_labels(&listed);
    let left_row = rows[&left_id].clone();
    let hour_30 = vec![app(json!({ "Playback": { "Seek": 30 } })), frames(2), json!("settle"), frames(2)];
    let choose = vec![
        json!({ "press": title }), frames(2), json!({ "press": left_row }), frames(2), json!("settle"), frames(2),
        json!({ "press": title }), frames(2), json!({ "press": "Jump To Divergence" }), frames(2), json!({ "snapshot": run.path("fork.json") }),
    ];
    let bakes = vec![json!("settle"), frames(2), json!("settle"), frames(2)];
    let steps = script([opened(&recording), hour_30.clone(), bakes.clone(), vec![json!({ "snapshot": run.path("main.json") })], choose, hour_30, bakes.clone(), vec![json!({ "snapshot": run.path("chosen.json") }), app(json!({ "Go": "Map" })), frames(2), json!({ "snapshot": run.path("chosen-map.json") }), app(json!({ "Go": "Analytics" })), frames(2), app(json!({ "Leave": "Close" })), frames(2), json!("settle"), frames(2)]]);
    let extra: Vec<&str> = Vec::new();
    run.play(steps, &extra);
    let chosen = run.snapshot("chosen.json");
    assert_eq!(run.snapshot("fork.json")["app"]["playback"]["hour"], fork);
    assert_eq!(shown_branch(&chosen), Some(left_id), "the history chosen in the transport is shown: {:#}", chosen["app"]["shown"]);
    assert_eq!(chosen["app"]["playback"]["branch"].as_u64(), Some(left_id), "the one clock plays it");
    assert_eq!(chosen["map"]["opened"], run.snapshot("main.json")["map"]["opened"], "no map is made while none is on screen: {:#}", chosen["map"]);
    let chosen_map = run.snapshot("chosen-map.json");
    let given = &chosen_map["map"]["given"];
    assert_eq!(given["branch"].as_u64(), Some(left_id), "the map is given the same selection: {given:#}");
    assert_eq!(given["pieces"], json!([[0, 0, 47]]), "and the history it holds is the one left behind, hour 30 from the first play: {given:#}");
    {
        assert_eq!(military_at(&run.snapshot("main.json"), "Zedland", 30), Some(16), "before the choice the dashboard reads the main history, reloaded at hour 24");
        assert_eq!(military_at(&chosen, "Zedland", 30), Some(6), "the dashboard reads the value unique to the left-behind history at hour 30: {:#}", chosen["dashboard"]["widgets"]);
    }

    let again_map = run.play(script([vec![frames(2), json!("settle"), frames(2), json!("settle"), frames(2)], bakes, vec![json!({ "snapshot": run.path("again.json") }), app(json!({ "Go": "Map" })), frames(2)]]), &extra);
    let again = run.snapshot("again.json");
    assert_eq!(shown_branch(&again), Some(left_id), "reopening the app resumes the history chosen: {:#}", again["app"]["shown"]);
    assert_eq!(again["app"]["playback"]["hour"].as_i64(), Some(30), "at the hour it was left at");
    assert_eq!(again["app"]["playback"]["playing"], false, "paused");
    assert_eq!(again_map["map"]["given"]["pieces"], json!([[0, 0, 47]]), "and the map holds that history again");
    {
        assert_eq!(military_at(&again, "Zedland", 30), Some(6), "and the dashboard reads it again");
    }
}

#[test]
fn one_click_in_the_library_shows_the_campaign_clicked() {
    app_shell::install();
    let run = Run::new("one-click");
    let folder = run.dir.join("library");
    std::fs::create_dir_all(&folder).unwrap();
    synthetic_of(&folder.join("alpha.battleplan"), b"campaign-alpha");
    synthetic_of(&folder.join("bravo.battleplan"), b"campaign-bravo");
    let lib = folder.to_string_lossy().into_owned();
    let steps = script([
        vec![app(json!({ "Go": "Map" })), frames(1), json!("settle"), frames(2), json!({ "press": "alpha" }), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("alpha.json") })],
        vec![json!({ "press": app_shell::chrome::LIBRARY }), frames(2), json!({ "press": "bravo" }), frames(1), json!("settle"), frames(2)],
    ]);
    let end = run.play(steps, &["--library", &lib]);
    let first = run.snapshot("alpha.json");
    assert!(first["app"]["shown"]["path"].as_str().unwrap().ends_with("alpha.battleplan"));
    assert!(end["app"]["shown"]["path"].as_str().is_some_and(|path| path.ends_with("bravo.battleplan")), "one click shows the campaign clicked: {:#}", end["app"]["shown"]);
    assert_ne!(end["app"]["shown"]["name"], first["app"]["shown"]["name"], "its name changes with it");
    assert!(find(&end, &app_shell::chrome::show_campaign("alpha")).is_some() && find(&end, "alpha").is_none(), "the campaign still open but not shown is listed under Campaigns and no longer in the library: {:?}", labels(&end));
    assert!(find(&end, &app_shell::chrome::shown_campaign("bravo")).is_some(), "the shown one is its own row");
}

#[test]
fn a_bad_file_cannot_hide_good_ones_and_every_listing_state_is_its_own() {
    app_shell::install();
    let run = Run::new("bad-file");
    let folder = run.dir.join("library");
    std::fs::create_dir_all(folder.join("older")).unwrap();
    synthetic_of(&folder.join("north.battleplan"), b"campaign-north");
    synthetic_of(&folder.join("older").join("north.battleplan"), b"campaign-older");
    let bytes = std::fs::read(folder.join("north.battleplan")).unwrap();
    std::fs::write(folder.join("truncated.battleplan"), &bytes[..64]).unwrap();
    let lib = folder.to_string_lossy().into_owned();
    let twin = format!("north · {}", Path::new("older").display());
    let steps = script([
        vec![app(json!({ "Go": "Map" })), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("listed.json") })],
        vec![json!({ "press": twin }), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("opened.json") })],
        vec![json!({ "press": app_shell::chrome::LIBRARY }), frames(2), json!({ "text": "zz-none" }), frames(2), json!({ "snapshot": run.path("nomatch.json") })],
    ]);
    run.play(steps, &["--library", &lib, "--game", &run.path("no-game"), "--user", &run.path("no-user")]);
    let listed = run.snapshot("listed.json");
    let readable: Vec<&str> = listed["app"]["library"]["entries"].as_array().unwrap().iter().map(|entry| entry["name"].as_str().unwrap()).collect();
    assert_eq!(readable, ["north", "north"], "both healthy recordings are listed beside the bad file: {:#}", listed["app"]["library"]);
    assert!(labels(&listed).iter().any(|label| *label == app_shell::chrome::unreadable_count(1)), "the bad file is counted: {:?}", labels(&listed));
    assert!(labels(&listed).iter().all(|label| !label.contains("truncated.battleplan")), "and named only behind Details: {:?}", labels(&listed));
    assert!(find(&listed, app_shell::chrome::READ_AGAIN).is_some(), "and the folder can be read again");
    let names: Vec<String> = labels(&listed).into_iter().filter(|label| label.starts_with("north")).collect();
    assert!(names.contains(&twin) && names.len() >= 2 && names.iter().collect::<std::collections::BTreeSet<_>>().len() == names.len(), "two recordings of one name are told apart: {names:?}");
    assert!(run.snapshot("opened.json")["app"]["shown"]["path"].as_str().is_some_and(|path| path.replace('\\', "/").ends_with("older/north.battleplan")), "the one chosen opens");
    assert!(find(&run.snapshot("nomatch.json"), app_shell::chrome::NO_MATCHING_RECORDINGS).is_some(), "a search with no matches says so");

    let empty = run.dir.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let rescan = vec![app(json!({ "Go": "Map" })), frames(1), json!("settle"), json!({ "press": app_shell::chrome::LIBRARY }), json!({ "until": { "label": app_shell::chrome::EMPTY_FOLDER, "frames": 6000 } }), json!({ "snapshot": run.path("blank.json") }), json!("hold-pool"), app(json!({ "Library": "Refresh" })), frames(2), json!({ "snapshot": run.path("held.json") }), json!("release-pool"), frames(1), json!("settle"), frames(1)];
    run.play(script([rescan]), &["--library", &empty.to_string_lossy()]);
    let blank = run.snapshot("blank.json");
    assert!(find(&blank, app_shell::chrome::EMPTY_FOLDER).is_some(), "an empty folder says so: {:?}", labels(&blank));
    let held = run.snapshot("held.json");
    assert!(find(&held, app_shell::chrome::SCANNING).is_some(), "a scan in progress says so: {:?}", labels(&held));
    let gone = run.play(script([vec![app(json!({ "Go": "Map" })), frames(1), json!("settle"), frames(2)]]), &["--library", &run.path("no-such-folder")]);
    assert_eq!(gone["app"]["library"]["state"], "failed");
    assert!(find(&gone, app_shell::chrome::TRY_AGAIN).is_some(), "a failed scan names its reason and offers to try again");
}

#[test]
fn closing_settings_returns_to_the_page_it_was_opened_over() {
    app_shell::install();
    let run = Run::new("back");
    let recording = run.recording("campaign");
    let end = run.play(script([opened(&recording), vec![json!({ "press": "Settings" }), frames(2), json!({ "press": "Appearance" }), frames(2), json!({ "press": app_shell::settings_page::CLOSE_SETTINGS }), frames(2)]]), &[]);
    assert_eq!(end["app"]["location"], "Analytics", "closing Settings returns to the dashboard under it");
    let esc = run.play(script([opened(&recording), vec![json!({ "press": "Settings" }), frames(2), json!({ "key": { "name": "Escape" } }), frames(2)]]), &[]);
    assert_eq!(esc["app"]["location"], "Analytics", "Esc closes Settings too");
}

fn military_at(snapshot: &Value, country: &str, hour: i64) -> Option<i64> {
    snapshot["dashboard"]["widgets"].as_array()?.iter().flat_map(|widget| widget["semantics"].as_array().into_iter().flatten()).find_map(|node| {
        let spoken = node["value"].as_str().filter(|_| node["name"] == country && node["hour"] == hour)?;
        spoken.split(", ").find_map(|part| part.strip_prefix("Arms Works "))?.split(' ').next()?.parse().ok()
    })
}

#[test]
fn a_faction_chosen_from_the_recording_draws_its_goals_is_named_when_gone_by_the_hour_and_is_kept_across_a_restart() {
    app_shell::install();
    use app_state::layout::Cell;
    let run = Run::new("faction-choice");
    let recording = run.dir.join("factions.battleplan");
    dashboard_base::test_fixtures::fixture_faction_recording(&recording, b"campaign-factions", 48, 30);
    let recording = recording.to_string_lossy().into_owned();
    pages_file(&run, &custom_page(vec![place_view("faction-goals", "default", 1, Cell { x: app_state::layout::Share::ZERO, y: 0, w: app_state::layout::Share::new(2, 3), h: 10 })]));
    let at = |hour: i32| vec![app(json!({ "Playback": { "Seek": hour } })), frames(2), json!("settle"), frames(2), json!("settle"), frames(2)];
    let rows = |snapshot: &Value| -> Vec<(String, String, String)> {
        widget(snapshot, 1)["semantics"].as_array().unwrap().iter().map(|node| (node["role"].as_str().unwrap_or_default().to_owned(), node["name"].as_str().unwrap_or_default().to_owned(), node["value"].as_str().unwrap_or_default().to_owned())).collect()
    };
    let (roads, ports) = ("40%", "65%");
    let shows = |snapshot: &Value, progress: &str| {
        let nodes = rows(snapshot);
        nodes.iter().any(|(role, name, _)| role == "Row" && name == app_shell::missing::BLANK_VALUE) && nodes.iter().any(|(role, name, value)| role == "Cell" && name == "Progress" && value == progress)
    };

    let steps = script([
        opened(&recording),
        at(10),
        vec![json!({ "snapshot": run.path("unchosen.json") })],
        vec![app(json!({ "Header": [0, { "Pick": { "tag": "ZZA", "slot": 7 } }] })), json!({ "until-snapshot": { "at": "/dashboard/widgets/0/body", "is": "picture", "seconds": 60.0 } }), json!({ "snapshot": run.path("following.json") })],
        vec![app(json!({ "Header": [0, "Follow"] })), frames(2), json!("settle"), frames(2)],
        vec![json!({ "a11y-click": "Faction Goals: measure, Choose A Faction" }), frames(2), json!({ "snapshot": run.path("opened.json") })],
        vec![json!({ "press": "Find A Faction" }), frames(1), json!({ "text": "bex" }), frames(2), json!({ "snapshot": run.path("searched.json") })],
        vec![json!({ "press": "Bexmark Compact" }), frames(2), json!("settle"), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("chosen.json") })],
        at(40),
    ]);
    let gone = run.play(steps, &[]);
    let unchosen = run.snapshot("unchosen.json");
    assert_eq!(widget(&unchosen, 1)["body"], "choose", "with no header country and no faction the tile asks for a country: {:#}", widget(&unchosen, 1));
    let following = run.snapshot("following.json");
    assert_eq!(widget(&following, 1)["body"], "picture", "unset, the faction follows the header country's: {:#}", widget(&following, 1));
    assert!(shows(&following, roads) && !shows(&following, ports), "Zedland's faction's goal and only it, its unnamed goal said as missing data: {:?}", rows(&following));

    let opened_snap = run.snapshot("opened.json");
    assert_eq!(opened_snap["popover"].as_u64(), Some(1), "the faction dropdown beside the title opens its chooser: {:#}", opened_snap["intents"]);
    assert!(find(&opened_snap, "Find A Faction").is_some(), "the chooser offers the faction search");
    assert!(find(&opened_snap, "Zenith Accord").is_some() && find(&opened_snap, "Bexmark Compact").is_some(), "every faction of the hour is listed by its recorded name: {:?}", labels(&opened_snap));
    let follow = find(&opened_snap, "Follow Header Country’s Faction").expect("unset, the faction row that follows the header is offered");
    assert!(follow["actions"].as_array().unwrap().iter().any(|action| action == "Click"), "and is a control the accessibility tree can press: {follow:#}");
    let searched = run.snapshot("searched.json");
    assert!(find(&searched, "Bexmark Compact").is_some() && find(&searched, "Zenith Accord").is_none(), "a search keeps only the factions whose names match: {:?}", labels(&searched));

    let chosen = run.snapshot("chosen.json");
    assert!(chosen["popover"].is_null(), "choosing one faction closes the chooser");
    assert_eq!(widget(&chosen, 1)["body"], "picture", "the chosen faction draws without a country: {:#}", widget(&chosen, 1));
    assert!(shows(&chosen, ports) && !shows(&chosen, roads), "the chosen faction's goals, not the header's faction's: {:?}", rows(&chosen));
    assert_eq!(written_pages(&run)["pages"][0]["layouts"][0]["placements"][0]["options"]["faction"], json!({ "Row": "faction#2" }), "the saved choice is the faction's key");

    assert_eq!(widget(&gone, 1)["body"], "gone", "a faction dissolved by the hour is a named state: {:#}", widget(&gone, 1));
    assert!(widget(&gone, 1)["reason"].is_null(), "the gone state gives no reason, and never draws another faction");
    assert!(!shows(&gone, roads), "no other faction's goals stand in");

    let restarted = run.play(script([opened(&recording), at(10)]), &[]);
    assert_eq!(widget(&restarted, 1)["body"], "picture", "after a restart the choice is kept: {:#}", widget(&restarted, 1));
    assert!(shows(&restarted, ports), "and draws the chosen faction's goals: {:?}", rows(&restarted));
    assert!(find(&restarted, "Faction Goals: measure, Bexmark Compact").is_some(), "the dropdown beside the title names the kept faction: {:?}", labels(&restarted));
}

#[test]
fn the_header_country_picker_searches_navigates_with_keyboard_and_picks_a_country() {
    app_shell::install();
    use app_shell::header::{FIND_COUNTRY, HEADER};
    let run = Run::new("header-country-picker");
    let recording = run.dir.join("campaign.battleplan");
    let first = i64::from(common::player_campaign(&recording, dashboard_base::test_fixtures::CAMPAIGN, "1936.1.1", 801));
    pages_file(&run, &fixture::of(&[("factories", "country")]));
    let steps = script([
        opened(&recording.to_string_lossy()),
        vec![
            seek(first + 4), frames(2), json!("settle"), frames(2),
            json!({ "press": format!("{HEADER}: {}", app_shell::header::CHOOSE_COUNTRY) }), frames(2),
            json!({ "snapshot": run.path("vacant.json") }), json!({ "key": { "name": "Escape" } }), frames(2),
            seek(first + 3), frames(2), json!("settle"), frames(2),
            json!({ "press": format!("{HEADER}: Bravo (ZZB#8)") }), frames(2),
            json!({ "snapshot": run.path("shared.json") }),
            json!({ "text": "ZZB#7" }), frames(2),
            json!({ "key": { "name": "Enter" } }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("other.json") }),
            seek(first + 2), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("earlier.json") }),
            app(json!({ "Header": [0, "Follow"] })),
            seek(first), frames(2), json!("settle"), frames(2),
            json!({ "press": format!("{HEADER}: Bravo (ZZB)") }), frames(2),
            json!({ "snapshot": run.path("opened.json") }),
            json!({ "text": "Al" }), frames(2),
            json!({ "snapshot": run.path("searched.json") }),
            json!({ "key": { "name": "ArrowDown" } }), frames(2),
            json!({ "key": { "name": "Enter" } }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("picked.json") }),
            json!({ "press": format!("{HEADER}: Alpha (ZZA)") }), frames(2),
            json!({ "key": { "name": "Escape" } }), frames(2),
        ],
    ]);
    let end = run.play(steps, &[]);
    let vacant = run.snapshot("vacant.json");
    assert!(find(&vacant, "Charlie (ZZC)").is_some() && find(&vacant, "Bravo (ZZB)").is_none());
    let shared = run.snapshot("shared.json");
    assert!(find(&shared, "Alpha (ZZB#7)").is_some() && find(&shared, "Bravo (ZZB#8)").is_some());
    assert_eq!(widget(&shared, 1)["resolved"]["country"], json!({"Country":"ZZB#8"}));
    let other = run.snapshot("other.json");
    assert!(find(&other, &format!("{HEADER}: Alpha (ZZB#7)")).is_some());
    assert_eq!(widget(&other, 1)["resolved"]["country"], json!({"Country":"ZZB#7"}));
    let earlier = run.snapshot("earlier.json");
    assert!(find(&earlier, &format!("{HEADER}: Charlie (ZZC)")).is_some());
    assert_eq!(widget(&earlier, 1)["resolved"]["country"], json!({"Country":"ZZC"}));
    let opened_snap = run.snapshot("opened.json");
    assert!(find(&opened_snap, FIND_COUNTRY).is_some(), "opening header country focuses its search field");
    assert!(!labels(&opened_snap).iter().any(|label| label == "Follow The Player"));
    assert!(find(&opened_snap, "Alpha (ZZA)").is_some() && find(&opened_snap, "Bravo (ZZB)").is_some(), "countries with unknown state ownership are listed");

    let searched = run.snapshot("searched.json");
    assert!(find(&searched, "Alpha (ZZA)").is_some() && find(&searched, "Bravo (ZZB)").is_none(), "search filters by country name");

    let picked = run.snapshot("picked.json");
    assert!(find(&picked, &format!("{HEADER}: Alpha (ZZA)")).is_some(), "ArrowDown + Enter chooses Alpha in the header");
    assert!(find(&picked, FIND_COUNTRY).is_none(), "choosing closes the header country popover");

    assert!(find(&end, &format!("{HEADER}: Alpha (ZZA)")).is_some(), "Escape keeps the picked country");
    assert!(find(&end, FIND_COUNTRY).is_none(), "Escape closes the header country popover");

    let run = Run::new("header-country-ownership");
    let recording = run.dir.join("ownership.battleplan");
    common::one_hour_owner_campaign(&recording, SECOND);
    pages_file(&run, &fixture::of(&[("factories", "country")]));
    let picker_at = |hour| vec![
        seek(hour), frames(2), json!("settle"), frames(2),
        json!({ "press": format!("{HEADER}: Zedland (ZZA)") }),
    ];
    let close = || vec![json!({ "key": { "name": "Escape" } }), frames(2)];
    run.play(script([
        opened(&recording.to_string_lossy()),
        picker_at(0), settled(run.path("before.json")), close(),
        picker_at(2), settled(run.path("after.json")), close(),
        vec![app(json!({ "Frames": { "Open": [1, "Countries"] } }))],
        settled(run.path("dashboard.json")),
    ]), &[]);
    for (name, hour) in [("before.json", 0), ("after.json", 2), ("dashboard.json", 2)] {
        let picker = run.snapshot(name);
        assert_eq!(picker["app"]["playback"]["hour"], hour);
        assert!(find(&picker, FIND_COUNTRY).is_some(), "{name}: the country list is open");
        assert!(find(&picker, "Zedland (ZZA)").is_some(), "{name}: owning a state for one hour qualifies throughout the campaign");
        assert!(find(&picker, "Bexmark (ZZB)").is_none(), "{name}: controlling a state without ever owning one does not qualify");
    }
}

#[test]
fn adding_regions_keeps_the_list_stable_and_clearing_restores_search_focus() {
    use replay_data::rows::{TableId, TableRows, WeatherRegionRow};
    use replay_frame::frame::TableView;

    app_shell::install();
    let run = Run::new("add-regions");
    let path = run.dir.join("regions.battleplan");
    dashboard_base::test_fixtures::fixture_loads_with(&path, dashboard_base::test_fixtures::CAMPAIGN, &[(0..3, 0)], &|_, frame| {
        let regions = (1..=3).map(|id| WeatherRegionRow { id, ..Default::default() }).collect();
        frame.tables[TableId::WeatherRegions.index()] = TableView::Complete(TableRows::WeatherRegions(regions)).into();
    });
    pages_file(&run, &fixture::of(&[("weather-by-region", "default")]));
    let end = run.play(script([
        opened(&path.to_string_lossy()),
        vec![
            app(json!({ "Frames": { "Open": [1, "Settings"] } })), frames(2),
            json!({ "press": "Add Region" }), frames(20),
        ],
        settled(run.path("initial.json")),
        vec![json!({ "press": "Region 2" })],
        settled(run.path("selected.json")),
        vec![
            json!({ "press": "Clear Selection" }), frames(2),
            json!({ "text": "#3" }), frames(2),
            json!({ "key": { "name": "Enter" } }),
        ],
        settled(run.path("filtered.json")),
    ]), &[]);
    let second = |snapshot: &Value| {
        let row = snapshot["accessibility"].as_array().unwrap().iter().find(|node| node["role"] == "Button" && node["label"] == "Region 2").unwrap();
        row["bounds"].clone()
    };
    let selected = run.snapshot("selected.json");
    assert_eq!(second(&run.snapshot("initial.json")), second(&selected), "selecting a region keeps its click target in place");
    assert!(find(&selected, "1 Chosen").is_some());
    assert!(find(&end, "1 Result").is_some() && find(&end, "1 Chosen").is_some());
    assert!(find(&end, "Region 3").is_some() && find(&end, "Region 2").is_none(), "Clear Selection returns focus to the region search");
}

#[test]
fn a_multi_country_widget_picker_shows_chosen_list_and_a_count_chip_and_stays_open() {
    app_shell::install();
    use app_state::layout::{Cell, OptionValue, Share};
    let run = Run::new("multi-country-picker");
    let recording = run.recording("campaign");
    let upper = Cell { x: Share::ZERO, y: 0, w: Share::new(2, 3), h: 10 };
    let mut saved = place_view("factories", "lines", 2, upper);
    saved.options.insert("countries".into(), OptionValue::Countries(vec!["ZZX".into()]));
    let lower = place_view("factories", "lines", 1, Cell { y: upper.h, ..upper });
    pages_file(&run, &custom_page(vec![saved, lower]));

    let chip_value = |snap: &Value| -> Option<String> {
        widget(snap, 1)["semantics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["role"] == "Button" && n["name"].as_str().is_some_and(|name| name.ends_with(": choose countries")))
            .and_then(|n| n["value"].as_str().map(str::to_owned))
    };

    let steps = script([
        opened(&recording),
        vec![
            json!({ "resize": [1280, 600] }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("initial.json") }),
            app(json!({ "Frames": { "Open": [1, "Countries"] } })), frames(2),
            json!({ "snapshot": run.path("opened.json") }),
            json!({ "press": "Choose" }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("choose.json") }),
            json!({ "press": "Add Country" }), frames(2), json!("settle"), frames(2),
            json!({ "text": "ZZA Zed" }), frames(2),
            json!({ "snapshot": run.path("filtered.json") }),
            json!({ "press": "Clear Search" }), frames(20),
            json!({ "snapshot": run.path("results.json") }),
            json!({ "press": "Zedland (ZZA)" }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("one.json") }),
            json!({ "press": "Bexmark (ZZB)" }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("two.json") }),
            json!({ "press": "Remove Zedland" }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("removed.json") }),
            json!({ "press": "Top" }), frames(2), json!("settle"), frames(2),
            app(json!({ "Frames": "Close" })), frames(2),
            app(json!({ "Frames": { "Open": [2, "Countries"] } })), frames(2),
            json!({ "press": "Add Country" }), frames(20), json!("settle"), frames(2),
            json!({ "snapshot": run.path("unavailable.json") }),
            json!({ "press": "Remove ZZX" }), frames(20),
            json!({ "snapshot": run.path("available.json") }),
            json!({ "press": "Groups" }), frames(20), json!("settle"), frames(2),
            json!({ "snapshot": run.path("groups.json") }),
            json!({ "press": "Human Players" }), frames(20), json!("settle"), frames(2),
        ],
    ]);
    let end = run.play(steps, &[]);
    assert_eq!(chip_value(&run.snapshot("initial.json")).as_deref(), Some("Top 10"));

    let opened_snap = run.snapshot("opened.json");
    assert_eq!(opened_snap["popover"].as_u64(), Some(1));
    assert!(find(&opened_snap, "Choose").is_some() && find(&opened_snap, "Top").is_some() && find(&opened_snap, "Groups").is_some(), "the countries menu offers Top, Choose and Groups");
    assert!(find(&opened_snap, "Zedland (ZZA)").is_none(), "a widget showing its Top 10 opens the menu on Top, not on every country");
    let choose = run.snapshot("choose.json");
    assert!(find(&choose, "Add Country").is_some() && find(&choose, "Zedland (ZZA)").is_none(), "Choose with nothing chosen offers Add Country rather than every country");
    let filtered = run.snapshot("filtered.json");
    assert!(find(&filtered, "Zedland (ZZA)").is_some() && find(&filtered, "Bexmark (ZZB)").is_none(), "typing immediately after Add Country filters by tag and name");

    let one = run.snapshot("one.json");
    assert_eq!(one["popover"].as_u64(), Some(1), "multi-country popover stays open after picking one country");
    assert!(find(&one, "Remove Zedland").is_some(), "chosen country appears in the chosen list with a remove button");
    assert_eq!(chip_value(&one).as_deref(), Some("Zedland"));

    let two = run.snapshot("two.json");
    assert_eq!(two["popover"].as_u64(), Some(1), "multi-country popover stays open after picking a second country");
    assert!(find(&two, "Remove Zedland").is_some() && find(&two, "Remove Bexmark").is_some());
    assert_eq!(chip_value(&two).as_deref(), Some("2 Countries"), "several countries show the globe and their count, as the signed-off line chart header does");

    let removed = run.snapshot("removed.json");
    assert!(find(&removed, "Remove Zedland").is_none() && find(&removed, "Remove Bexmark").is_some());
    assert_eq!(chip_value(&removed).as_deref(), Some("Bexmark"));

    assert_eq!(chip_value(&end).as_deref(), Some("Top 10"), "switching to Top clears the chosen countries");
    let results = run.snapshot("results.json");
    let bounds = |snap: &Value, name: &str| find(snap, name).unwrap()["bounds"].clone();
    let row = bounds(&results, "Bexmark (ZZB)");
    assert!(row[1].as_f64().unwrap() < widget(&results, 1)["rect"][1].as_f64().unwrap(), "the lower widget opens the picker above its header");
    for snapshot in [&one, &two, &removed] {
        assert_eq!(bounds(snapshot, "Bexmark (ZZB)"), row, "adding or removing a country keeps the results under the pointer");
    }
    let unavailable = run.snapshot("unavailable.json");
    assert_eq!(find(&unavailable, "Not At This Date, 1 Chosen").unwrap()["role"], "Status", "a saved country missing at this date is announced");
    let available = run.snapshot("available.json");
    assert!(find(&available, "Not At This Date, 1 Chosen").is_none());
    assert_eq!(bounds(&available, "Bexmark (ZZB)"), bounds(&unavailable, "Bexmark (ZZB)"), "dismissing a missing selection keeps results in place");
    assert_eq!(bounds(&end, "Human Players"), bounds(&run.snapshot("groups.json"), "Human Players"), "showing member options keeps group targets in place");
}

#[test]
fn the_time_menu_sets_every_mode_persists_range_and_refuses_outside_dates() {
    app_shell::install();
    use app_shell::popovers::{DATE_RANGE, FIXED, LIVE, UP_TO_A_DATE, WHOLE_CAMPAIGN};
    let run = Run::new("time-menu-modes");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let steps = script([
        opened(&recording),
        vec![app(json!({ "Frames": { "Open": [1, "Time"] } })), frames(2), json!({ "snapshot": run.path("open-live.json") })],
        vec![json!({ "press": UP_TO_A_DATE }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("pinned.json") })],
        vec![json!({ "press": DATE_RANGE }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("range.json") })],
        vec![
            app(json!({ "Frames": { "Set": [1, { "Time": { "Range": { "from": 4, "to": 24 } } }] } })),
            frames(2),
            json!("settle"),
            frames(2),
            json!({ "snapshot": run.path("range-set.json") }),
        ],
        vec![json!({ "press": WHOLE_CAMPAIGN }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("campaign.json") })],
        vec![app(json!({ "Frames": { "Open": [1, "Time"] } })), frames(2), json!({ "press": "From Campaign Start" }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("back-live.json") })],
        vec![
            app(json!({ "Frames": { "Set": [1, { "Time": { "Pin": 9999 } }] } })),
            frames(2),
            json!("settle"),
            frames(2),
            json!({ "snapshot": run.path("outside-pin.json") }),
        ],
        vec![
            app(json!({ "Frames": { "Set": [1, { "Time": { "Range": { "from": 4, "to": 24 } } }] } })),
            frames(2),
            json!("settle"),
            frames(2),
            app(json!({ "Frames": { "Set": [1, { "Time": { "Range": { "from": 30, "to": 10 } } }] } })),
            frames(2),
            json!("settle"),
            frames(2),
        ],
    ]);
    let end = run.play(steps, &[]);
    let open_live = run.snapshot("open-live.json");
    assert_eq!(open_live["popover"].as_u64(), Some(1));
    let offered: Vec<String> = labels(&open_live).into_iter().skip_while(|label| label != LIVE).collect();
    assert_eq!(offered, [LIVE, "From Campaign Start", "Last Year", "Last 3 Months", "Last Month", FIXED, WHOLE_CAMPAIGN, UP_TO_A_DATE, DATE_RANGE], "a Lines view offers its live windows and then its fixed modes");

    let pinned = run.snapshot("pinned.json");
    assert_eq!(pinned["popover"].as_u64(), Some(1), "choosing Up To A Date keeps the time popover open");
    assert!(find(&pinned, "Pin To Now").is_some(), "{:?}", labels(&pinned));

    let range = run.snapshot("range.json");
    assert_eq!(range["popover"].as_u64(), Some(1), "choosing Date Range keeps the time popover open");
    assert!(labels(&range).iter().any(|l| l.starts_with("From:")), "{:?}", labels(&range));
    assert!(labels(&range).iter().any(|l| l.starts_with("To:")), "{:?}", labels(&range));

    let range_set = run.snapshot("range-set.json");
    assert_eq!(widget(&range_set, 1)["body"], "picture");

    let campaign = run.snapshot("campaign.json");
    assert!(campaign["popover"].is_null(), "choosing Whole Campaign closes the time popover");

    let back_live = run.snapshot("back-live.json");
    assert!(back_live["popover"].is_null(), "choosing a live window closes the time popover");

    let outside_pin = run.snapshot("outside-pin.json");
    assert_eq!(widget(&outside_pin, 1)["body"], "not-recorded");
    assert_eq!(widget(&outside_pin, 1)["reason"], dashboard_engine::PINNED_OUTSIDE);

    assert_eq!(written_pages(&run)["pages"][0]["layouts"][0]["placements"][0]["time"], json!({ "Range": { "from": 4, "to": 24 } }));
    assert_eq!(widget(&end, 1)["body"], "picture");
}

#[test]
fn first_run_keeps_the_workspace_and_opens_replays_in_analytics_without_game_folders() {
    app_shell::install();
    use app_shell::chrome::{GAME_FOLDER_UNSET, NOTICES, OPEN_FOLDER_SETTINGS};
    use app_shell::frame::input::{MAXIMISE, MINIMISE, OPEN_SIDEBAR};
    use app_shell::settings_page::DETECT_FOLDERS;
    let run = Run::new("first-run-folders");
    let recording = run.recording("campaign");
    let first = app_state::document::Stored(app_state::settings::Settings { review_folders: true, ..Default::default() });
    std::fs::write(config(&run).join("settings.json"), serde_json::to_vec(&first).unwrap()).unwrap();
    use app_shell::welcome::{BROWSE, CHANGE, FIND_GAME, GET_STARTED, PITCH};
    let steps = script([
        vec![frames(3), json!("settle"), frames(3), json!({ "snapshot": run.path("welcome.json") })],
        vec![json!({ "press": OPEN_SIDEBAR }), frames(30), json!({ "snapshot": run.path("sidebar.json") }), json!({ "key": { "name": "Escape" } }), frames(30)],
        vec![json!({ "key": { "name": "B", "ctrl": true } }), frames(30), json!({ "snapshot": run.path("shortcut.json") }), json!({ "key": { "name": "Escape" } }), frames(30)],
        vec![json!({ "resize": [500, 620] }), frames(4), json!({ "press": GET_STARTED }), json!("settle"), frames(40), json!({ "snapshot": run.path("narrow.json") })],
        vec![json!({ "resize": [1280, 800] }), frames(40), json!({ "snapshot": run.path("start.json") })],
        vec![app(json!({ "Open": recording })), json!("settle"), frames(2)],
        vec![json!({ "snapshot": run.path("dashboard.json") }), json!({ "press": NOTICES }), frames(3), json!({ "snapshot": run.path("notices.json") }), json!({ "press": OPEN_FOLDER_SETTINGS }), frames(2)],
    ]);
    let end = run.play(steps, &[]);
    let welcome = run.snapshot("welcome.json");
    for shown in [app_shell::chrome::NO_CAMPAIGN, PITCH, FIND_GAME, BROWSE, CHANGE, GET_STARTED, OPEN_SIDEBAR, MINIMISE, MAXIMISE] {
        assert!(find(&welcome, shown).is_some(), "the first view is a welcome with the folder checklist; missing {shown}: {:?}", labels(&welcome));
    }
    let actions: Vec<f64> = [FIND_GAME, BROWSE, CHANGE].iter().map(|name| rect(find(&welcome, name).unwrap()).map(|at| at[2] - at[0]).unwrap()).collect();
    assert!(actions.iter().all(|width| (width - actions[0]).abs() < 0.6), "the three folder buttons are one width: {actions:?}");
    let sidebar = run.snapshot("sidebar.json");
    let shortcut = run.snapshot("shortcut.json");
    for item in [app_shell::chrome::CAMPAIGN_MAP, app_shell::chrome::ANALYTICS, app_shell::chrome::LIBRARY] {
        assert!(find(&welcome, item).is_none(), "the sidebar starts closed during setup");
        assert!(find(&sidebar, item).is_some(), "the top bar opens the sidebar during setup; missing {item}");
        assert!(find(&shortcut, item).is_some(), "Ctrl+B opens the same sidebar during setup; missing {item}");
    }
    let narrow = run.snapshot("narrow.json");
    assert!(find(&narrow, OPEN_SIDEBAR).is_some(), "the sidebar stays accessible after Get started in a narrow window");
    let start = run.snapshot("start.json");
    for shown in [app_shell::chrome::CAMPAIGN_MAP, app_shell::chrome::ANALYTICS, app_shell::chrome::LIBRARY] {
        assert!(find(&start, shown).is_some(), "Get started brings in the app and its sidebar; missing {shown}: {:?}", labels(&start));
    }
    assert!(find(&start, FIND_GAME).is_none() && find(&start, GET_STARTED).is_none(), "and the folder checklist goes");
    assert_eq!(start["app"]["location"], "Map");
    assert!(find(&start, app_shell::chrome::OPEN_REPLAY).is_some());
    assert!(find(&start, app_shell::chrome::TIMELINE).is_none());
    assert!(find(&start, app_shell::chrome::PLAY).is_none());
    #[cfg(windows)]
    assert!(find(&start, app_shell::chrome::RECORD_CAMPAIGN).is_some());
    assert!(find(&start, DETECT_FOLDERS).is_none());
    assert!(find(&end, DETECT_FOLDERS).is_some(), "folder detection is available on request");

    let dashboard = run.snapshot("dashboard.json");
    assert_eq!(dashboard["app"]["location"], json!("Analytics"));
    assert!(find(&dashboard, FIND_GAME).is_none(), "the folder checklist goes once a campaign opens");
    assert!(find(&dashboard, app_shell::chrome::TIMELINE).is_some());
    assert!(find(&dashboard, app_shell::chrome::REPLAY).is_some());
    assert!(find(&dashboard, NOTICES).is_some(), "the bar shows the notice icon while the game folder is unset");
    let notices = run.snapshot("notices.json");
    assert_eq!(labels(&notices).iter().filter(|l| *l == GAME_FOLDER_UNSET).count(), 1, "the notices popover shows one clear game folder notice: {:?}", labels(&notices));
    assert!(find(&notices, OPEN_FOLDER_SETTINGS).is_some(), "the notice offers a button to open folder settings");
    assert_eq!(end["app"]["location"], json!({ "Settings": "Folders" }), "clicking Open folder settings opens Folders settings");

    let ready_game = run.dir.join("game");
    let ready_user = run.dir.join("user");
    std::fs::create_dir_all(&ready_game).unwrap();
    std::fs::create_dir_all(&ready_user).unwrap();
    let ready = run.play(script([vec![frames(2)]]), &["--game", &ready_game.to_string_lossy(), "--user", &ready_user.to_string_lossy()]);
    assert_eq!(ready["app"]["location"], json!("Map"), "when game and user folders are set, startup lands on the map");
    assert!(find(&ready, CHANGE).is_none() && find(&ready, FIND_GAME).is_none(), "the folder checklist stays gone after relaunch");
    assert!(find(&ready, app_shell::chrome::NO_CAMPAIGN).is_some(), "the welcome still greets an empty workspace");
}

#[test]
fn first_run_opening_a_replay_directly_dismisses_the_checklist() {
    use app_state::document::Stored;
    use app_state::settings::Settings;

    app_shell::install();
    let run = Run::new("first-run-open");
    let recording = run.recording("campaign");
    let path = config(&run).join("settings.json");
    let first = Stored(Settings { review_folders: true, ..Default::default() });
    std::fs::write(&path, serde_json::to_vec(&first).unwrap()).unwrap();
    let dashboard = run.play(script([vec![frames(3), app(json!({ "Open": recording })), json!("settle"), frames(3), json!("settle")]]), &[]);
    assert!(find(&dashboard, app_shell::chrome::TIMELINE).is_some());
    let Stored(saved): Stored<Settings> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert!(!saved.review_folders, "opening a replay skips setup permanently");
}

#[test]
fn the_shared_update_channel_wins_over_local_settings_and_changes_only_when_chosen() {
    use app_state::document::Stored;
    use app_state::settings::{Channel, Settings};

    app_shell::install();
    let run = Run::new("shared-update-channel");
    let profile = config(&run);
    let shared = app_update::path_in(&profile);
    let local = profile.join("settings.json");
    std::fs::write(&local, serde_json::to_vec(&Stored(Settings::default())).unwrap()).unwrap();
    let nightly = br#"{"channel":"nightly"}"#;
    std::fs::write(&shared, nightly).unwrap();
    let end = run.play(json!([app(json!({ "MapChoice": { "Fog": false } })), frames(1), "settle", frames(1)]), &[]);
    assert_eq!(end["documents"]["settings"]["channel"], "Nightly");
    assert_eq!(end["documents"]["settings"]["map"]["fog"], false);
    assert_eq!(std::fs::read(&shared).unwrap(), nightly, "an unrelated settings save leaves the shared file alone");

    let shown: Settings = serde_json::from_value(end["documents"]["settings"].clone()).unwrap();
    let choose = |channel| app(json!({ "Settings": Settings { channel, ..shown.clone() } }));
    run.play(json!([choose(Channel::Stable), choose(Channel::Nightly), frames(1), "settle", frames(1)]), &[]);
    assert_eq!(app_update::load_in(&profile).unwrap(), Some(app_update::Channel::Nightly));
    run.play(json!([choose(Channel::Stable), frames(1), "settle", frames(1)]), &[]);
    assert_eq!(app_update::load_in(&profile).unwrap(), Some(app_update::Channel::Stable));
}

#[test]
fn settings_navigation_lists_the_four_pages_and_search_jumps_to_matching_section() {
    app_shell::install();
    use app_shell::settings_page::{SECTIONS, SEARCH_SETTINGS};
    let run = Run::new("settings-nav-search");
    let steps = script([
        vec![frames(2), json!({ "press": "Settings" }), frames(2), json!({ "snapshot": run.path("nav.json") })],
        vec![json!({ "press": "About & Data" }), frames(2), json!({ "snapshot": run.path("updates.json") })],
        vec![
            json!({ "press": app_shell::settings_page::SEARCH_SETTINGS_LABEL }),
            frames(1),
            json!({ "text": "f" }),
            frames(1),
            json!({ "text": "o" }),
            frames(1),
            json!({ "text": "g" }),
            frames(2),
            json!({ "snapshot": run.path("typed.json") }),
            json!({ "key": { "name": "Enter" } }),
            frames(2),
        ],
    ]);
    let end = run.play(steps, &[]);
    let typed = run.snapshot("typed.json");
    let focused = typed["accessibility"].as_array().unwrap().iter().find(|node| node["focused"] == true).unwrap_or_else(|| panic!("something has the keyboard: {:?}", labels(&typed)));
    assert_eq!((focused["label"].as_str(), focused["value"].as_str()), (Some("Search Settings"), Some("fog")), "the search field keeps the keyboard and the query while results replace the sections: {focused:#}");
    assert!(labels(&typed).iter().any(|l| l == "Fog Of War · Layers"), "the matching setting is listed with its page: {:?}", labels(&typed));
    let nav = run.snapshot("nav.json");
    for (_, section) in SECTIONS {
        assert!(find(&nav, section).is_some(), "the settings sidebar lists {section}: {:?}", labels(&nav));
    }
    let _ = SEARCH_SETTINGS;
    let about = run.snapshot("updates.json");
    assert_eq!(about["app"]["location"], json!({ "Settings": "About" }));
    assert_eq!(end["app"]["location"], json!({ "Settings": { "Map": "Layers" } }), "search Enter jumps to the matching Map page");
}

#[test]
fn settings_search_ranks_titles_first_and_opens_the_row_that_holds_a_part() {
    app_shell::install();
    use app_shell::settings_page::{NO_SETTINGS_MATCH, SEARCH_SETTINGS_LABEL};
    let run = Run::new("settings-search-order");
    let find_all = |query: &str| vec![json!({ "press": SEARCH_SETTINGS_LABEL }), frames(1), json!({ "text": query }), frames(3), json!({ "snapshot": run.path(&format!("{query}.json")) }), json!({ "key": { "name": "Escape" } }), frames(2)];
    let end = run.play(script([
        vec![frames(2), json!({ "press": "Settings" }), frames(2)],
        find_all("country"),
        find_all("rivers"),
        find_all("graphics"),
        find_all("zzzz"),
        vec![json!({ "press": SEARCH_SETTINGS_LABEL }), frames(1), json!({ "text": "supply trains" }), frames(3), json!({ "key": { "name": "Enter" } }), frames(30), json!("settle"), frames(4)],
    ]), &[]);
    let results = |query: &str| labels(&run.snapshot(&format!("{query}.json"))).into_iter().filter(|label| label.contains(" \u{b7} ") && !label.starts_with("Map \u{b7} ")).collect::<Vec<_>>();
    let country = results("country");
    assert_eq!(country[..2], ["Country Names \u{b7} Widgets", "Country Colours \u{b7} Widgets"], "titles that start with the words come first: {country:?}");
    assert!(country.contains(&"Country Names \u{b7} Layers".to_owned()), "the map's own switch is found too: {country:?}");
    assert_eq!(results("rivers"), ["Rivers \u{b7} Layers"], "a map layer is found by its own name");
    assert!(results("graphics").len() > 5, "a page's name lists what the page holds");
    assert!(results("zzzz").is_empty() && labels(&run.snapshot("zzzz.json")).iter().any(|label| label == NO_SETTINGS_MATCH));
    assert_eq!(end["app"]["location"], json!({ "Settings": { "Map": "Layers" } }));
    assert!(find(&end, "Supply Trains").is_some(), "the row that holds the part opens: {:?}", labels(&end));
}

#[test]
fn the_theme_editor_shows_every_opacity_whole_and_lines_its_swatches_up() {
    app_shell::install();
    let run = Run::new("theme-editor-fields");
    let recording = run.recording("campaign");
    let mut draft = serde_json::to_value(app_state::look::built_in_theme(app_state::look::reference())).unwrap();
    draft["id"] = json!("theme-9");
    let end = run.play(script([
        opened(&recording),
        vec![app(json!({ "Theme": { "Begin": { "base": null, "draft": draft, "half": "Dark" } } })), app(json!({ "Go": "Analytics" })), json!({ "until": { "label": app_shell::theme_editor::INSPECT, "frames": 120 } }), frames(2)],
        vec![json!({ "press": app_shell::theme_editor::ADVANCED }), frames(20), json!("settle"), frames(4)],
    ]), &[]);
    let nodes = end["accessibility"].as_array().unwrap();
    let placed = |wanted: &dyn Fn(&str) -> bool| nodes.iter().filter(|node| node["label"].as_str().is_some_and(wanted)).filter_map(rect).collect::<Vec<_>>();
    let swatches = placed(&|label| label.starts_with(app_shell::theme_editor::CHOOSE_A_COLOUR));
    assert!(swatches.len() > 5 && swatches.iter().all(|at| (at[0] - swatches[0][0]).abs() < 0.6), "every swatch starts at one line: {swatches:?}");
    let (hexes, opacities) = (placed(&|label| label.ends_with(" HEX")), placed(&|label| label.ends_with(" Opacity")));
    assert!(!opacities.is_empty() && opacities.iter().all(|at| at[2] - at[0] > (hexes[1][2] - hexes[1][0]) * 0.4), "an opacity has room for 100%: {opacities:?} beside {hexes:?}");
}

#[test]
fn settings_map_layers_open_parts_in_place_and_the_editor_spotlights_a_colours_probed_uses() {
    app_shell::install();
    use app_shell::theme_editor::{ACCENT, INSPECT};
    let run = Run::new("settings-layers-spotlight");
    let recording = run.recording("campaign");
    let layers = vec![json!({ "press": "Settings" }), frames(2), app(json!({ "Go": { "Settings": { "Map": "Graphics" } } })), frames(2), json!("settle"), frames(2), json!({ "press": "Layers" }), frames(2), json!("settle"), frames(2)];
    let first = run.play(script([opened(&recording), layers.clone(), vec![json!({ "snapshot": run.path("layers.json") })]]), &[]);
    assert_eq!(first["app"]["location"], json!({ "Settings": { "Map": "Layers" } }), "Map opens Graphics and Layers is its own page");
    let borders = labels(&run.snapshot("layers.json")).into_iter().find(|label| label.starts_with("Borders · ")).unwrap_or_else(|| panic!("Borders shows its part count: {:?}", labels(&run.snapshot("layers.json"))));
    let mut draft = serde_json::to_value(app_state::look::built_in_theme(app_state::look::reference())).unwrap();
    draft["id"] = json!("theme-9");
    let steps = script([
        opened(&recording),
        layers,
        vec![json!({ "press": borders }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("open.json") })],
        vec![json!({ "press": "Borders" }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("off.json") })],
        vec![app(json!({ "Theme": { "Begin": { "base": null, "draft": draft, "half": "Dark" } } })), app(json!({ "Go": "Analytics" })), json!({ "until": { "label": INSPECT, "frames": 120 } }), frames(2), json!("settle"), frames(2)],
        vec![json!({ "press": ACCENT }), frames(30), json!("settle"), frames(30), json!({ "snapshot": run.path("spotlit.json") })],
        vec![json!({ "press": INSPECT }), frames(20), json!("settle"), frames(4), json!({ "snapshot": run.path("inspecting.json") })],
        vec![json!({ "key": { "name": "Escape" } }), frames(20), json!("settle"), frames(4)],
    ]);
    let end = run.play(steps, &[]);
    let open = run.snapshot("open.json");
    for part in ["Land Borders", "Sea Borders", "Demilitarised Zones", "Strait Crossings"] {
        assert!(find(&open, part).is_some(), "Borders' parts open in place under it: {part} in {:?}", labels(&open));
    }
    let off = run.snapshot("off.json");
    let held = find(&off, "Land Borders").expect("the parts stay listed while Borders is off");
    assert!(!held["actions"].as_array().unwrap().iter().any(|action| action == "Click"), "with Borders off its parts are held: {held:#}");
    let spotlit = run.snapshot("spotlit.json");
    let uses = spotlit["colourUsage"]["uses"].as_u64().expect("the probe counted Accent's uses");
    let header = format!("{ACCENT} · {}", if uses == 1 { "1 Use".to_owned() } else { format!("{uses} Uses") });
    assert!(labels(&spotlit).iter().any(|label| label.ends_with(&header)), "the editor's header reports the probe's count, {header}: {:?}", labels(&spotlit).into_iter().filter(|label| label.contains(ACCENT)).collect::<Vec<_>>());
    assert!(uses > 0 && spotlit["colourUsage"]["spotlight"] == true, "the spotlight is drawn over the uses: {:#}", spotlit["colourUsage"]);
    assert_eq!(run.snapshot("inspecting.json")["colourUsage"]["spotlight"], false, "arming Inspect suspends the spotlight");
    assert!(end["colourUsage"]["asked"].is_null() && !labels(&end).iter().any(|label| label.contains(&format!("{ACCENT} · "))), "Escape disarms Inspect and clears the selection: {:#}", end["colourUsage"]);
}

#[test]
fn empty_analytics_page_shows_empty_state_and_opens_widget_picker() {
    app_shell::install();
    use app_shell::arrange::{ADD_PAGE, CLOSE_PICKER};
    use app_shell::arrange::ADD_WIDGET;
    use app_shell::chrome::EMPTY_PAGE;
    let run = Run::new("empty-analytics-page");
    let recording = run.recording("campaign");
    let steps = script([
        opened(&recording),
        vec![json!({ "press": ADD_PAGE }), frames(2), json!({ "key": { "name": "Enter" } }), frames(3), json!({ "snapshot": run.path("empty.json") })],
        vec![json!("hold-previews"), json!({ "press": ADD_WIDGET }), frames(3)],
    ]);
    let end = run.play(steps, &[]);
    let empty = run.snapshot("empty.json");
    assert!(labels(&empty).iter().any(|l| l == EMPTY_PAGE), "empty page shows the empty state title: {:?}", labels(&empty));
    assert!(find(&empty, ADD_WIDGET).is_some(), "empty page offers Add Widget");
    assert!(find(&end, CLOSE_PICKER).is_some(), "Add widgets enters edit mode and opens the widget picker: {:?}", labels(&end));
}

struct CommandLine(PathBuf);

impl CommandLine {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("battleplan-command-line-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
        Self(dir)
    }

    fn command(&self) -> Command {
        let mut command = Command::new(battleplan());
        let elsewhere = self.0.join("elsewhere");
        for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
            command.env(name, &elsewhere);
        }
        command.stdin(std::process::Stdio::null());
        command
    }

    fn config(&self) -> PathBuf {
        let data = self.0.join("data");
        platform::Folders::under(&data, &data).config().unwrap()
    }
}

impl Drop for CommandLine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn spoken(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(windows)]
#[test]
fn the_program_is_a_gui_subsystem_binary() {
    app_shell::install();
    let image = std::fs::read(battleplan()).unwrap();
    let header = u32::from_le_bytes(image[0x3c..0x40].try_into().unwrap()) as usize;
    assert_eq!(&image[header..header + 4], b"PE\0\0");
    let subsystem = u16::from_le_bytes(image[header + 24 + 68..header + 24 + 70].try_into().unwrap());
    assert_eq!(subsystem, 2, "IMAGE_SUBSYSTEM_WINDOWS_GUI: Windows gives the program no console window of its own");
}

#[test]
fn help_and_a_bad_argument_reach_a_pipe_with_their_exit_status() {
    app_shell::install();
    let run = CommandLine::new("pipe");
    let help = run.command().arg("--help").output().unwrap();
    assert!(help.status.success(), "{:?}: {}", help.status, spoken(&help.stderr));
    assert_eq!(spoken(&help.stdout).trim_end(), app_shell::args::USAGE, "the usage goes to stdout, whole");
    assert!(help.stderr.is_empty(), "{}", spoken(&help.stderr));
    let bad = run.command().arg("--no-such-flag").output().unwrap();
    assert_eq!(bad.status.code(), Some(2));
    assert!(spoken(&bad.stderr).starts_with("battleplan: unknown argument --no-such-flag"), "{}", spoken(&bad.stderr));
    assert!(bad.stdout.is_empty(), "{}", spoken(&bad.stdout));
}

#[cfg(windows)]
const CONSOLE_PARENT: &str = "battleplan-console-parent-stand-in";

#[cfg(windows)]
const CONSOLE_CASES: [&[&str]; 3] = [&["--help"], &["--no-such-flag"], &["data", "datasets", "--json"]];

#[cfg(windows)]
fn spawned_with_no_handles(program: &str, args: &[&str]) -> u32 {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{CreateProcessW, GetExitCodeProcess, INFINITE, PROCESS_INFORMATION, STARTUPINFOW, WaitForSingleObject};
    let mut line: Vec<u16> = format!("\"{program}\" {}", args.join(" ")).encode_utf16().chain([0]).collect();
    // SAFETY: zeroed STARTUPINFOW and PROCESS_INFORMATION are valid; the command line is a writable NUL-terminated buffer; both returned handles are waited on and closed.
    unsafe {
        let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..std::mem::zeroed() };
        let mut info: PROCESS_INFORMATION = std::mem::zeroed();
        assert_ne!(CreateProcessW(std::ptr::null(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, 0, std::ptr::null(), std::ptr::null(), &raw const startup, &raw mut info), 0, "{}", std::io::Error::last_os_error());
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0;
        GetExitCodeProcess(info.hProcess, &raw mut code);
        CloseHandle(info.hThread);
        CloseHandle(info.hProcess);
        code
    }
}

#[cfg(windows)]
#[test]
fn console_parent_stand_in() {
    app_shell::install();
    use std::io::Write;
    use std::os::windows::io::IntoRawHandle;
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Console::{GetConsoleProcessList, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};
    use windows_sys::Win32::System::Threading::DETACHED_PROCESS;
    const REDIRECTED: &str = "battleplan-console-redirected";
    if std::env::args().any(|arg| arg == REDIRECTED) {
        app_shell::console::attach();
        let mut process = 0;
        // SAFETY: the single process slot is writable, and the return value counts everyone attached.
        assert!(unsafe { GetConsoleProcessList(&raw mut process, 1) } >= 2, "the redirected command still shares its parent's console for Ctrl+C");
        println!("redirected output");
        eprintln!("redirected error");
        return;
    }
    if !std::env::args().any(|arg| arg == CONSOLE_PARENT) {
        return;
    }
    for (stream, name) in [(STD_INPUT_HANDLE, "CONIN$"), (STD_OUTPUT_HANDLE, "CONOUT$"), (STD_ERROR_HANDLE, "CONOUT$")] {
        let console = std::fs::OpenOptions::new().read(true).write(true).open(name).unwrap();
        // SAFETY: the handle is a freshly opened handle to this process's own console, given to its standard handle table for the rest of the stand-in.
        unsafe { SetStdHandle(stream, console.into_raw_handle()) };
    }
    for args in CONSOLE_CASES {
        for inherited in [true, false] {
            println!("<<case {inherited} {}>>", args.join(" "));
            std::io::stdout().flush().unwrap();
            let code = if inherited { Command::new(battleplan()).args(args).status().unwrap().code().unwrap() as u32 } else { spawned_with_no_handles(&battleplan(), args) };
            println!("<<exit {code}>>");
            std::io::stdout().flush().unwrap();
        }
    }
    let child = Command::new(std::env::current_exe().unwrap())
        .creation_flags(DETACHED_PROCESS)
        .args(["--exact", "acceptance::console_parent_stand_in", "--nocapture", "--", REDIRECTED])
        .output().unwrap();
    assert!(child.status.success(), "{}", spoken(&child.stderr));
    assert!(spoken(&child.stdout).contains("redirected output"));
    assert!(spoken(&child.stderr).contains("redirected error"));
    println!("<<redirected command attached>>");
}

#[cfg(windows)]
fn in_a_pseudo_console(args: &[&str]) -> String {
    use std::io::Read;
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON};
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, INFINITE, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject};
    let program = std::env::current_exe().unwrap();
    let mut line: Vec<u16> = std::iter::once(format!("\"{}\"", program.display())).chain(args.iter().map(|arg| (*arg).to_owned())).collect::<Vec<_>>().join(" ").encode_utf16().chain([0]).collect();
    // SAFETY: every handle made here is closed here, the attribute list outlives the process creation that reads it, and the output is drained on its own thread until the pseudo console closes.
    unsafe {
        let (mut input_read, mut input_write, mut output_read, mut output_write): (HANDLE, HANDLE, HANDLE, HANDLE) = Default::default();
        assert_ne!(CreatePipe(&raw mut input_read, &raw mut input_write, std::ptr::null(), 0), 0);
        assert_ne!(CreatePipe(&raw mut output_read, &raw mut output_write, std::ptr::null(), 0), 0);
        let mut console: HPCON = 0;
        assert_eq!(CreatePseudoConsole(COORD { X: 1000, Y: 3000 }, input_read, output_write, 0, &raw mut console), 0);
        CloseHandle(input_read);
        CloseHandle(output_write);
        let mut output = std::fs::File::from_raw_handle(output_read);
        let reading = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = output.read_to_end(&mut bytes);
            bytes
        });
        let mut size = 0;
        InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &raw mut size);
        let mut list = vec![0_u64; size.div_ceil(8)];
        let attributes: LPPROC_THREAD_ATTRIBUTE_LIST = list.as_mut_ptr().cast();
        assert_ne!(InitializeProcThreadAttributeList(attributes, 1, 0, &raw mut size), 0);
        assert_ne!(UpdateProcThreadAttribute(attributes, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, console as *const std::ffi::c_void, size_of::<HPCON>(), std::ptr::null_mut(), std::ptr::null()), 0);
        let mut startup: STARTUPINFOEXW = std::mem::zeroed();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.lpAttributeList = attributes;
        let mut info: PROCESS_INFORMATION = std::mem::zeroed();
        assert_ne!(CreateProcessW(std::ptr::null(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, EXTENDED_STARTUPINFO_PRESENT, std::ptr::null(), std::ptr::null(), &raw const startup.StartupInfo, &raw mut info), 0, "{}", std::io::Error::last_os_error());
        WaitForSingleObject(info.hProcess, INFINITE);
        CloseHandle(info.hThread);
        CloseHandle(info.hProcess);
        ClosePseudoConsole(console);
        DeleteProcThreadAttributeList(attributes);
        CloseHandle(input_write);
        spoken(&reading.join().unwrap())
    }
}

#[cfg(windows)]
fn plain(screen: &str) -> String {
    let mut out = String::new();
    let mut chars = screen.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || c == '\u{1b}' && chars.next_if_eq(&'\\').is_some() {
                            break;
                        }
                    }
                }
                _ => {}
            },
            c if c.is_whitespace() || c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(windows)]
#[test]
fn help_a_bad_argument_and_data_reach_the_console_they_were_started_from() {
    app_shell::install();
    let screen = plain(&in_a_pseudo_console(&["--exact", "acceptance::console_parent_stand_in", "--nocapture", "--test-threads=1", "--", CONSOLE_PARENT]));
    assert!(screen.contains("<<redirectedcommandattached>>"), "{screen}");
    let compact = |text: &str| text.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    for inherited in [true, false] {
        let case = |args: &[&str]| -> (String, String) {
            let marker = compact(&format!("<<case {inherited} {}>>", args.join(" ")));
            let after = screen.split_once(&marker).unwrap_or_else(|| panic!("the stand-in ran {marker}: {screen}")).1;
            let (body, rest) = after.split_once("<<exit").unwrap_or_else(|| panic!("{marker} ended: {after}"));
            (body.to_owned(), rest.split_once(">>").unwrap().0.to_owned())
        };
        let how = if inherited { "with the console's handles inherited" } else { "with no standard handles, as cmd.exe starts a GUI program" };
        let (body, code) = case(CONSOLE_CASES[0]);
        assert_eq!(code, "0", "{how}");
        assert!(body.contains(&compact(app_shell::args::USAGE.lines().next().unwrap())), "--help reaches the console {how}: {body}");
        let (body, code) = case(CONSOLE_CASES[1]);
        assert_eq!(code, "2", "{how}");
        assert!(body.contains("battleplan:unknownargument--no-such-flag"), "a bad argument reaches the console {how}: {body}");
        let (body, code) = case(CONSOLE_CASES[2]);
        assert_eq!(code, "0", "{how}");
        assert!(body.contains("\"world.factories\""), "data output reaches the console {how}: {body}");
    }
}

#[cfg(windows)]
fn not_unicode(text: &str) -> std::ffi::OsString {
    use std::os::windows::ffi::OsStringExt;
    std::ffi::OsString::from_wide(&text.encode_utf16().chain([0xD800]).collect::<Vec<_>>())
}

#[cfg(unix)]
fn not_unicode(text: &str) -> std::ffi::OsString {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(text.bytes().chain([0xFF]).collect())
}

#[test]
fn a_data_argument_that_is_not_unicode_is_refused_by_name() {
    app_shell::install();
    let run = CommandLine::new("data-unicode");
    let refused = run.command().arg("data").arg("read").arg(run.0.join(not_unicode("campaign "))).arg("world.factories").output().unwrap();
    assert_eq!(refused.status.code(), Some(2), "{}", spoken(&refused.stdout));
    assert!(spoken(&refused.stdout).contains("must be Unicode text"), "the refusal is the reply's error: {}", spoken(&refused.stdout));
}

#[test]
fn data_output_into_a_closed_pipe_ends_without_a_panic() {
    app_shell::install();
    let run = CommandLine::new("data-closed");
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let ended = run.command().args(["data", "datasets", "--json"]).stdout(writer).stderr(std::process::Stdio::piped()).output().unwrap();
    assert!(!spoken(&ended.stderr).contains("panicked"), "{}", spoken(&ended.stderr));
    assert!(matches!(ended.status.code(), Some(0 | 1)), "a closed reader ends the listing by its own status: {:?} {}", ended.status, spoken(&ended.stderr));
}

fn primary(config: &Path) -> app_shell::instance::Arrivals {
    match app_shell::instance::claim(config) {
        Ok(app_shell::instance::Claimed::Owner(owner)) => owner.serve(),
        Ok(app_shell::instance::Claimed::Running(_)) => panic!("nothing else holds {}", config.display()),
        Err(why) => panic!("{why}"),
    }
}

fn asking(second: &mut Command, arrivals: &app_shell::instance::Arrivals, takes: impl Fn(usize) -> bool) -> (Vec<app_shell::instance::Arrival>, std::process::Output) {
    let (ended, hears) = std::sync::mpsc::channel();
    let woken = ended.clone();
    arrivals.wake_with(move || drop(woken.send(None)));
    let second = second.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    std::thread::spawn(move || ended.send(Some(second.wait_with_output().unwrap())));
    let mut asked = Vec::new();
    loop {
        if let Some(output) = hears.recv().unwrap() {
            return (asked, output);
        }
        for one in arrivals.take() {
            asked.push(one.arrival.clone());
            one.answer(takes(asked.len()));
        }
    }
}

#[test]
fn a_second_battleplan_hands_its_recording_to_the_running_one_and_exits() {
    app_shell::install();
    use app_shell::instance::Arrival;
    let run = CommandLine::new("second");
    let data = run.0.join("data");
    let arrivals = primary(&run.config());
    let here = run.0.join("戦役 Ünïcødé with spaces");
    std::fs::create_dir_all(&here).unwrap();
    let relative = Path::new("the campaign ü.battleplan");
    let (asked, second) = asking(run.command().arg("--data").arg(&data).arg("--recording").arg(relative).current_dir(&here), &arrivals, |_| true);
    assert!(second.status.success(), "the second launch hands over and exits: {:?} {}", second.status, spoken(&second.stderr));
    assert_eq!(asked, [Arrival::Open(here.join(relative))], "the running one receives the path resolved where the second was started");

    let long = (0..3).fold(run.0.clone(), |folder, depth| folder.join(format!("{depth} {} 戦役", "a folder with spaces ".repeat(5)))).join("campaign.battleplan");
    assert!(long.as_os_str().len() > 260);
    let (asked, positional) = asking(run.command().arg("--data").arg(&data).arg(&long), &arrivals, |_| true);
    assert!(positional.status.success(), "{}", spoken(&positional.stderr));
    assert_eq!(asked, [Arrival::Open(long)], "a file manager's positional path arrives unchanged");

    let (asked, bare) = asking(run.command().arg("--data").arg(&data), &arrivals, |_| true);
    assert!(bare.status.success(), "{}", spoken(&bare.stderr));
    assert_eq!(asked, [Arrival::Activate], "a second launch without a recording raises the first");

}

#[test]
fn a_launch_while_the_running_one_closes_asks_again_until_it_is_taken() {
    app_shell::install();
    use app_shell::instance::Arrival;
    let run = CommandLine::new("closing");
    let data = run.0.join("data");
    let arrivals = primary(&run.config());
    let recording = run.0.join("campaign.battleplan");
    let opened = asking(run.command().arg("--data").arg(&data).arg("--recording").arg(&recording), &arrivals, |time| time > 3);
    let raised = asking(run.command().arg("--data").arg(&data), &arrivals, |time| time > 3);
    for ((asked, second), wanted) in [(opened, Arrival::Open(recording)), (raised, Arrival::Activate)] {
        assert!(second.status.success(), "the second launch outlasts the closing one: {:?} {}", second.status, spoken(&second.stderr));
        assert_eq!(asked, vec![wanted; 4], "it is asked again after each no, and never after the yes");
    }
}

#[test]
fn a_recording_asked_for_during_the_closing_question_opens_whatever_the_answer_is() {
    app_shell::install();
    use std::io::{BufRead, Write};
    let short = std::env::temp_dir().join(format!("bp-{}", std::process::id()));
    std::fs::create_dir_all(&short).unwrap();
    for (answer, stays) in [("Stay", true), ("Discard", false)] {
        let run = Run::new(&format!("closing-question-{answer}"));
        let recording = run.recording("asked");
        let (asked, by_first, by_second) = (run.path("asked.json"), run.path("first-end.json"), run.path("second-end.json"));
        let write = |name: &str, steps: Vec<Value>| {
            let path = run.dir.join(name);
            let steps: Vec<Value> = std::iter::once(json!({ "scratch": run.dir.to_string_lossy() })).chain(steps).collect();
            std::fs::write(&path, serde_json::to_vec(&steps).unwrap()).unwrap();
            path
        };
        let closing = || [app(json!({ "Leave": "Close" })), frames(2)];
        let first = write("first.json", [
            vec![frames(2), app(json!({ "Theme": { "Begin": { "base": null, "draft": named_theme("unsaved"), "half": "Dark" } } })), frames(2)],
            closing().to_vec(),
            vec![json!({ "say": "asking" }), json!("wait-input"), json!({ "snapshot": asked }), app(json!({ "Leaving": answer })), frames(2), json!("wait-input"), json!({ "snapshot": by_first })],
            closing().to_vec(),
            vec![app(json!({ "Leaving": "Discard" })), frames(2)],
        ].concat());
        let second = write("second.json", [vec![frames(2), json!({ "snapshot": by_second })], closing().to_vec()].concat());
        let elsewhere = run.dir.join("elsewhere");
        let start = |script: &Path, recording: Option<&str>| {
            let mut command = Command::new(battleplan());
            command.arg("--data").arg(run.data()).arg("--script").arg(script).arg("--size").arg("640x400");
            command.args(recording.into_iter().flat_map(|path| ["--recording", path]));
            for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
                command.env(name, &elsewhere);
            }
            if std::env::var_os("XDG_RUNTIME_DIR").is_none() {
                command.env("XDG_RUNTIME_DIR", &short);
            }
            command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap()
        };
        let mut first = start(&first, None);
        let (mut told, mut said) = (first.stdin.take().unwrap(), std::io::BufReader::new(first.stdout.take().unwrap()).lines().map_while(Result::ok));
        assert!(said.any(|line| line == "asking"), "{answer}: the first asks before it closes");
        let mut second = start(&second, Some(&recording));
        let mut heard = std::io::BufReader::new(second.stderr.take().unwrap()).lines().map_while(Result::ok);
        assert!(heard.any(|line| line.ends_with(app_shell::entry::WAITING)), "{answer}: the second is told no while the question is open, and asks again");
        writeln!(told).unwrap();
        let second = second.wait().unwrap();
        let _ = writeln!(told);
        let first = first.wait_with_output().unwrap();
        assert!(first.status.success(), "{answer}: the first ends normally: {}", spoken(&first.stderr));
        assert!(second.success(), "{answer}: the second launch succeeds: {second} {:?}", heard.collect::<Vec<_>>());
        let question = run.snapshot("asked.json");
        assert_eq!(question["app"]["leaving"]["state"], "asking", "{answer}: {:#}", question["app"]["leaving"]);
        assert!(question["app"]["campaigns"].as_array().is_none_or(Vec::is_empty), "{answer}: nothing opens behind the question");
        let opened = |end: &str| Path::new(end).exists().then(|| run.snapshot(end)["app"]["campaigns"][0]["path"].as_str().map(|path| path.replace('\\', "/")));
        let open = Some(Some(recording.replace('\\', "/")));
        let wanted = if stays { [open, None] } else { [None, open] };
        assert_eq!([opened(&by_first), opened(&by_second)], wanted, "{answer}: the recording is open in {} alone", if stays { "the first" } else { "a window of its own" });
    }
    let _ = std::fs::remove_dir_all(short);
}

#[test]
fn the_tree_a_new_reader_is_given_is_whole_after_a_pass_that_left_out_what_had_not_changed() {
    use egui::accesskit::{Node, NodeId, Role, Tree, TreeId, TreeUpdate};
    let [root, region, widget, button, gone] = [1, 2, 3, 4, 5].map(NodeId);
    let node = |children: &[NodeId]| {
        let mut node = Node::new(Role::GenericContainer);
        node.set_children(children.to_vec());
        node
    };
    let update = |nodes, focus| TreeUpdate { nodes, tree: Some(Tree::new(root)), tree_id: TreeId::ROOT, focus };
    let mut mirror = app_shell::kept::Mirror::default();
    assert!(mirror.whole().is_none(), "nothing is given before the first frame");
    mirror.apply(&mut update(vec![(root, node(&[region])), (region, node(&[widget])), (widget, node(&[button])), (button, node(&[]))], button));
    mirror.apply(&mut update(vec![(root, node(&[region])), (region, node(&[widget]))], gone));
    let whole = mirror.whole().unwrap();
    let given: Vec<NodeId> = whole.nodes.iter().map(|(id, _)| *id).collect();
    assert_eq!(given, [root, region, widget, button], "everything on screen is given, once");
    assert_eq!((whole.tree.map(|tree| tree.root), whole.focus), (Some(root), root), "with its root, and a focus that is part of it");
}

#[cfg(windows)]
fn read_like_a_screen_reader(process: u32) -> usize {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible, SMTO_BLOCK, SendMessageTimeoutW, WM_GETOBJECT};
    struct Reading {
        process: u32,
        answered: usize,
    }
    unsafe extern "system" fn each(window: HWND, reading: LPARAM) -> i32 {
        const WHOLE_WINDOW: LPARAM = -25;
        // SAFETY: the parameter is the Reading that outlives EnumWindows, no other thread touches it, and the calls only read the window.
        unsafe {
            let reading = &mut *(reading as *mut Reading);
            let mut owner = 0;
            GetWindowThreadProcessId(window, &raw mut owner);
            if owner == reading.process && IsWindowVisible(window) != 0 {
                let mut answer = 0;
                SendMessageTimeoutW(window, WM_GETOBJECT, 0, WHOLE_WINDOW, SMTO_BLOCK, 10_000, &raw mut answer);
                reading.answered += usize::from(answer != 0);
            }
        }
        1
    }
    let mut reading = Reading { process, answered: 0 };
    // SAFETY: the callback matches the signature, and the Reading lives until EnumWindows returns.
    unsafe { EnumWindows(Some(each), (&raw mut reading) as LPARAM) };
    reading.answered
}

#[cfg(windows)]
#[test]
fn a_program_that_starts_reading_the_window_during_playback_does_not_end_battleplan() {
    app_shell::install();
    use std::io::{BufRead, Write};
    let run = Run::new("window-reader");
    let recording = run.recording("campaign");
    let script_path = run.dir.join("reading.json");
    let steps = script([vec![
        json!({ "scratch": run.dir.to_string_lossy() }), frames(2), app(json!({ "Open": recording })), json!({ "until": { "label": app_shell::chrome::REPLAY, "frames": 600 } }),
        app(json!({ "Go": "Analytics" })), app(json!({ "Playback": "Toggle" })), frames(4), json!({ "say": "playing" }), json!("wait-input"), frames(30), app(json!({ "Leave": "Close" })), frames(2),
    ]]);
    std::fs::write(&script_path, serde_json::to_vec(&steps).unwrap()).unwrap();
    let elsewhere = run.dir.join("elsewhere");
    let mut command = Command::new(battleplan());
    command.arg("--data").arg(run.data()).arg("--script").arg(&script_path).arg("--size").arg("1280x800");
    for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
        command.env(name, &elsewhere);
    }
    let mut window = command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    let mut said = std::io::BufReader::new(window.stdout.take().unwrap()).lines().map_while(Result::ok);
    assert!(said.any(|line| line == "playing"), "the campaign plays");
    let answered = read_like_a_screen_reader(window.id());
    writeln!(window.stdin.take().unwrap()).unwrap();
    let ended = window.wait_with_output().unwrap();
    assert_eq!(answered, 1, "the window answers a program that reads it");
    assert!(ended.status.success(), "BattlePlan goes on and closes normally: {:?} {}", ended.status, spoken(&ended.stderr));
}

#[test]
fn a_profile_held_without_an_endpoint_refuses_by_name() {
    app_shell::install();
    let run = CommandLine::new("held");
    let config = run.config();
    let _held = app_shell::io::lock_profile(&config).unwrap().expect("the test holds the profile, as a headless run does");
    let refused = run.command().arg("--data").arg(run.0.join("data")).arg("--recording").arg(run.0.join("campaign.battleplan")).output().unwrap();
    assert_eq!(refused.status.code(), Some(1), "{}", spoken(&refused.stderr));
    assert!(spoken(&refused.stderr).contains(app_shell::io::IN_USE), "{}", spoken(&refused.stderr));
}

fn resolved_widgets(snapshot: &Value, key: &str) -> Vec<(u64, Value)> {
    snapshot["dashboard"]["widgets"].as_array().unwrap().iter().filter(|w| !w["resolved"][key].is_null()).map(|w| (w["placement"].as_u64().unwrap(), w["resolved"][key].clone())).collect()
}

#[test]
fn highlight_off_in_settings_reaches_every_following_widget_and_an_override_counts_on_the_widgets_page_until_reset() {
    app_shell::install();
    let run = Run::new("widget-highlight");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let mut saved = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    saved["widgets"] = json!({ "highlight": false });
    let settle = || vec![frames(2), json!("settle"), frames(2)];
    let first = run.play(script([vec![frames(1), app(json!({ "Settings": saved.clone() }))], opened(&recording), settle()]), &[]);
    let following = resolved_widgets(&first, "highlight");
    assert!(!following.is_empty(), "the shown page holds a widget with a followed row");
    assert!(following.iter().all(|(_, on)| *on == json!({ "Toggle": false })), "every following widget draws Settings › Widgets: {following:?}");
    let chosen = following[0].0;
    let steps = script([
        vec![frames(1), app(json!({ "Settings": saved }))],
        opened(&recording),
        settle(),
        vec![app(json!({ "Frames": { "Set": [chosen, { "Option": ["highlight", { "Toggle": true }] }] } })), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("overridden.json") })],
        vec![app(json!({ "Go": { "Settings": "Widgets" } })), frames(3), json!({ "snapshot": run.path("page.json") })],
        vec![app(json!({ "Pages": { "ResetOverrides": "Highlight" } })), frames(2), json!("settle"), frames(2)],
    ]);
    let end = run.play(steps, &[]);
    let overridden = run.snapshot("overridden.json");
    assert!(resolved_widgets(&overridden, "highlight").contains(&(chosen, json!({ "Toggle": true }))), "the gear's change is the widget's own value");
    let layouts = serde_json::to_string(&overridden["documents"]["layouts"]).unwrap();
    assert!(layouts.contains("\"highlight\":{\"Toggle\":true}"), "the override is saved with the widget");
    assert!(find(&run.snapshot("page.json"), "1 Widget").is_some(), "the Widgets page counts the override in its pill");
    assert!(find(&end, "1 Widget").is_none(), "Reset Overrides leaves no pill");
    assert!(resolved_widgets(&end, "highlight").iter().all(|(_, on)| *on == json!({ "Toggle": false })), "after the reset the widget follows the global again");
}

#[test]
fn countries_shown_in_settings_reaches_following_widgets_and_a_widgets_own_count_is_kept() {
    app_shell::install();
    let run = Run::new("widget-top");
    let recording = run.recording("campaign");
    pages_file(&run, &fixture::of(&[("army-size", "race"), ("factories", "race"), ("world-tension", "tension")]));
    let mut saved = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    saved["widgets"] = json!({ "top": "Fifteen" });
    let settle = || vec![frames(2), json!("settle"), frames(2)];
    let steps = script([
        vec![frames(1), app(json!({ "Settings": saved }))],
        opened(&recording),
        settled(run.path("following.json")),
        vec![app(json!({ "Frames": { "Set": [1, { "Option": ["top", { "Count": 5 }] }] } }))],
        settle(),
    ]);
    let end = run.play(steps, &[]);
    let counts = |shot: &Value| [1, 2, 3].map(|id| widget(shot, id)["resolved"]["top"]["Count"].as_u64().unwrap());
    assert_eq!(counts(&run.snapshot("following.json")), [15, 15, 9], "both races follow Countries Shown and World Tension keeps its own default");
    assert_eq!(counts(&end), [5, 15, 9], "only Army Size takes the widget override");
    let reopened = run.play(script([opened(&recording), settle()]), &[]);
    assert_eq!(counts(&reopened), [5, 15, 9], "the override, global setting and World Tension default survive reopening");
}

#[test]
fn a_widget_showing_two_views_stacks_them_in_its_tile_by_weight_under_one_header() {
    app_shell::install();
    use app_state::layout::{Cell, PlacementId, Share, Stacked};
    let run = Run::new("stacked-views");
    let recording = run.recording("campaign");
    let mut stacked = place_view("faction-strength", "race", 1, Cell { x: Share::ZERO, y: 0, w: Share::new(1, 2), h: 16 });
    stacked.stack = vec![Stacked { view: "race".into(), weight: 3000 }, Stacked { view: "lines".into(), weight: 1000 }];
    pages_file(&run, &custom_page(vec![stacked]));
    let probe = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2)]]), &[]);
    let at = |w: &Value| -> [f64; 4] { std::array::from_fn(|i| w["rect"][i].as_f64().unwrap()) };
    let top = at(widget(&probe, 1));
    let lines = at(widget(&probe, u64::from(app_runtime::dashboard::stacked(PlacementId(1), 1).0)));
    assert_eq!((lines[0], lines[2], lines[3]), (top[0], top[2], top[3]), "the stacked view lies across its widget's width and ends at its foot: {lines:?} in {top:?}");
    let least = f64::from(scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::ONE).styles().chrome.stack_least_height);
    let height = top[3] - top[1];
    let share = (lines[1] - top[1]) / height;
    let weighed = (least + (height - least - least) * 0.75) / height;
    assert!((share - weighed).abs() < 0.02, "each view keeps its least height and the race takes three quarters of the rest, by their weights: {share}, not {weighed}");
    let headers = labels(&probe).into_iter().filter(|label| label.starts_with("Configure ")).count();
    assert_eq!(headers, 1, "one header carries the widget's controls; the stacked view has none of its own");
}

#[test]
fn a_widget_that_waits_counts_from_the_choice_and_not_from_the_rest_before_it() {
    app_shell::install();
    use app_state::layout::{Cell, Share};
    let run = Run::new("waits-from-the-choice");
    let recording = run.recording("campaign");
    pages_file(&run, &custom_page(vec![place_view("factories", "race", 1, Cell { x: Share::ZERO, y: 0, w: Share::new(2, 3), h: 10 })]));
    let opened_page = || [opened(&recording), vec![frames(2), json!("settle"), frames(2), json!("settle")]].concat();
    let probe = run.play(script([opened_page()]), &[]);
    let ((first, last), now) = (extent(&probe), probe["app"]["playback"]["hour"].as_i64().unwrap());
    let other = if now == first { last } else { first };
    let answered = run.play(
        script([
            opened_page(),
            vec![json!({ "frames": { "count": 3, "dt": 1.0 } }), json!("hold-pool"), app(json!({ "Frames": { "Set": [1, { "Time": { "Pin": other } }] } }))],
            vec![frames(18), json!({ "snapshot": run.path("asked.json") }), frames(30), json!({ "snapshot": run.path("waited.json") }), json!("release-pool"), frames(2), json!("settle"), frames(2)],
        ]),
        &[],
    );
    let state = |snapshot: &Value| {
        let widget = widget(snapshot, 1);
        let reads = widget["semantics"].as_array().unwrap().iter().any(|node| node["name"].as_str().is_some_and(|name| name.contains(": time, ") && name.ends_with(", reading")));
        (widget["answered"].as_bool().unwrap(), reads)
    };
    assert_eq!(widget(&probe, 1)["body"], "picture");
    assert_eq!(state(&run.snapshot("asked.json")), (false, false), "0.3 s after the choice nothing says yet that the widget reads, though the app had rested for three seconds before it");
    assert_eq!(state(&run.snapshot("waited.json")), (false, true), "0.8 s after the choice the old picture says so");
    assert_eq!(state(&answered), (true, false));
}

#[test]
fn a_widget_that_shows_one_country_s_rows_asks_its_dataset_for_those_rows_only_and_asks_again_when_the_country_changes() {
    app_shell::install();
    let run = Run::new("rows-asked");
    let recording = run.recording("campaign");
    let asked = |snapshot: &Value| -> Vec<Value> {
        let mut rows: Vec<Value> = snapshot["dashboard"]["sources"].as_array().unwrap().iter().filter(|source| source["instance"] == "production.lines").map(|source| source["rows"].clone()).collect();
        rows.dedup();
        rows
    };
    let shown = vec![
        app(json!({ "Pages": { "Show": "economy" } })),
        app(json!({ "Pages": "Edit" })),
        app(json!({ "Pages": "Picker" })),
        app(json!({ "Pages": { "Add": { "kind": "production-lines", "view": "default" } } })),
        app(json!({ "Pages": { "Add": { "kind": "military-factory-spending", "view": "parts" } } })),
        app(json!({ "Pages": "Back" })),
        app(json!({ "Pages": "Done" })),
        frames(2),
        json!("settle"),
        frames(2),
    ];
    let first = run.play(script([opened(&recording), shown.clone(), vec![json!("settle"), frames(30)]]), &[]);
    let countries: Vec<Value> = first["countries"]["list"].as_array().cloned().unwrap_or_default();
    assert!(countries.len() >= 2, "the recording names two countries to follow: {countries:?}");
    let pick = |country: &Value| app(json!({ "Header": [0, { "Pick": { "tag": country["tag"], "slot": country["slot"] } }] }));
    let rows = |country: &Value| json!(format!("{}#", country["tag"].as_str().unwrap()));
    let end = run.play(
        script([opened(&recording), shown, vec![json!("settle"), frames(30), pick(&countries[0]), frames(2), json!("settle"), frames(30), json!({ "snapshot": run.path("one.json") }), pick(&countries[1]), frames(2), json!("settle"), frames(30)]]),
        &[],
    );
    assert_eq!(asked(&run.snapshot("one.json")), [rows(&countries[0])], "every view of production lines on the page asks for the rows of the country it follows, and none for the whole table");
    assert_eq!(asked(&end), [rows(&countries[1])], "and for the other country's rows once that one is followed");
}

const ORDINARY_EVENT: &str = "Grain Arrives";
const ACE_EVENT: &str = "Sky Hawk Honoured";
const HIDDEN_EVENT: &str = "Quiet Reckoning";
const HIDDEN_TOKEN: &str = "zz_quiet.1";
const FED_HOURS: i32 = 48;

fn fed_recording(path: &Path) {
    use replay_data::rows::{TableId, TableRows};
    use replay_frame::frame::TableView;
    let titles = format!("\u{feff}l_english:\n zz_feed.1.t:0 \"{ORDINARY_EVENT}\"\n zz_feed.2.t:0 \"{ACE_EVENT}\"\n zz_quiet.1.t:0 \"{HIDDEN_EVENT}\"\n");
    let files = [
        ("localisation/english/zz_feed_l_english.yml", titles.as_str()),
        ("events/zz_feed.txt", "add_namespace = zz_feed\ncountry_event = {\n\tid = zz_feed.1\n\ttitle = zz_feed.1.t\n\tis_triggered_only = yes\n}\ncountry_event = {\n\tid = zz_feed.2\n\ttitle = zz_feed.2.t\n\tis_triggered_only = yes\n}\n"),
        ("events/zz_quiet.txt", "add_namespace = zz_quiet\ncountry_event = {\n\tid = zz_quiet.1\n\ttitle = zz_quiet.1.t\n\thidden = yes\n\tis_triggered_only = yes\n\timmediate = {\n\t\tai_message = { amount = 3 }\n\t}\n}\n"),
        ("common/on_actions/zz_aces.txt", "on_actions = {\n\ton_ace_promoted = {\n\t\trandom_events = {\n\t\t\t100 = zz_feed.2\n\t\t}\n\t}\n}\n"),
    ];
    dashboard_base::test_fixtures::fixture_loads_with_files(path, b"event-feed", &[(0..FED_HOURS, 0)], &files, &|hour, frame| {
        if hour == FED_HOURS - 1 {
            let fired = common::recorder::fired(hour, &["zz_feed.1", "zz_feed.2", "zz_quiet.1"]);
            frame.tables[TableId::EventFeedHistory.index()] = TableView::Complete(TableRows::EventFeedHistory(vec![fired])).into();
            frame.metrics.table_ns[TableId::EventFeedHistory.index()] = 1;
        }
    });
}

#[test]
fn the_event_feed_files_ace_events_apart_and_lists_no_hidden_event_whoever_reads_it_first() {
    app_shell::install();
    let catalogue = app_shell::catalogue::build();
    let feed = catalogue.pages.iter().find(|page| page.id.0 == "diplomacy").unwrap().placements.iter().find(|tile| tile.view.kind == "event-feed").unwrap().id.0;
    let names = |text: &str, title: &str| text.contains(title) || (title == HIDDEN_EVENT && text.contains(HIDDEN_TOKEN));
    let mut wrong: Vec<String> = Vec::new();
    for first in ["command line", "app"] {
        let run = Run::new(&format!("feed-{}-first", first.replace(' ', "-")));
        let path = run.dir.join("campaign.battleplan");
        fed_recording(&path);
        let recording = path.to_string_lossy().into_owned();
        let kept = config(&run).join("viewer").join("form-cache");
        let derived = || -> Vec<PathBuf> {
            let folders = std::fs::read_dir(&kept).into_iter().flatten().flatten();
            folders.flat_map(|folder| std::fs::read_dir(folder.path()).into_iter().flatten().flatten()).map(|file| file.path()).filter(|file| file.extension().is_some_and(|kind| kind == "form")).collect()
        };
        let kinds = |cache: &Path, extra: &[&str]| -> Vec<Option<Value>> {
            let out = Command::new(battleplan())
                .env("BATTLEPLAN_CLI_SHIM", "1")
                .envs(platform::redirect(&run.dir.join("elsewhere"), &run.dir.join("elsewhere")))
                .env(recorder_forms::local_cache::FORM_CACHE_ENV, cache)
                .args(["data", "read", &recording, "politics.feed", "--from", "0", "--to", &(FED_HOURS - 1).to_string(), "--limit", "0"])
                .args(extra)
                .output()
                .unwrap();
            let reply: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|why| panic!("the feed is read: {why}: {}", String::from_utf8_lossy(&out.stderr)));
            let result = &reply["result"];
            let column = |key: &str| result["columns"].as_array().unwrap_or_else(|| panic!("the feed is a log: {reply:#}")).iter().position(|column| column["key"] == key).unwrap();
            let (kind, event) = (column("kind"), column("event"));
            let rows = result["occurrences"].as_array().unwrap();
            [ORDINARY_EVENT, ACE_EVENT, HIDDEN_EVENT].map(|title| rows.iter().find(|row| names(&row["cells"][event].to_string(), title)).map(|row| row["cells"][kind].clone())).to_vec()
        };
        assert!(kinds(&run.dir.join("apart"), &["--show-hidden"])[2].is_some(), "the recording holds the hidden event");
        let told = |wrong: &mut Vec<String>, when: &str| {
            let right = [Some(json!("Country event")), Some(json!("Air ace event")), None];
            for ((title, now), right) in [ORDINARY_EVENT, ACE_EVENT, HIDDEN_EVENT].into_iter().zip(kinds(&kept, &[])).zip(right) {
                if now != right {
                    wrong.push(format!("{first} first, command line {when}: {title:?} is told as {now:?}, not {right:?}"));
                }
            }
        };
        let shown = |wrong: &mut Vec<String>, when: &str| {
            let only = |ace: bool, name: &str| {
                let switch = |kind: &str, on: bool| app(json!({ "Frames": { "Set": [feed, { "Option": [kind, { "Toggle": on }] }] } }));
                vec![switch(views::table::kinds::AIR_ACE_EVENTS, ace), switch(views::table::kinds::COUNTRY_EVENTS, !ace), frames(2), json!("settle"), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path(name) })]
            };
            let page = vec![app(json!({ "Pages": { "Show": "diplomacy" } })), frames(2), json!("settle"), frames(2), json!("settle"), frames(2)];
            run.play(script([opened(&recording), page, only(true, "aces.json"), only(false, "countries.json")]), &["--size", "1920x1080"]);
            assert!(!derived().is_empty(), "the app keeps what it works out in {}", kept.display());
            for (name, listed) in [("aces.json", ACE_EVENT), ("countries.json", ORDINARY_EVENT)] {
                let labels = labels(&run.snapshot(name));
                for title in [ORDINARY_EVENT, ACE_EVENT, HIDDEN_EVENT] {
                    let now = labels.iter().any(|label| names(label, title));
                    if now != (title == listed) {
                        wrong.push(format!("{first} first, app {when}, {name}: {title:?} is {}", if now { "listed" } else { "missing" }));
                    }
                }
            }
        };
        if first == "app" {
            shown(&mut wrong, "at first");
            told(&mut wrong, "after it");
        } else {
            told(&mut wrong, "at first");
            shown(&mut wrong, "after it");
        }
        for file in derived() {
            std::fs::remove_file(file).unwrap();
        }
        shown(&mut wrong, "once the results are worked out again");
    }
    assert!(wrong.is_empty(), "{} answers are wrong:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn what_an_ended_program_left_half_written_in_the_app_s_folder_is_gone_after_the_next_start() {
    app_shell::install();
    let run = Run::new("cut-off-list");
    let library = run.dir.join("library");
    std::fs::create_dir_all(&library).unwrap();
    synthetic_of(&library.join("alpha.battleplan"), b"campaign-alpha");
    let mut ended = Command::new(battleplan()).arg("--help").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    ended.wait().unwrap();
    let folder = run.data().join(platform::Layout::CURRENT.app_folder());
    std::fs::create_dir_all(&folder).unwrap();
    let (cut_off, other) = (folder.join(format!(".tmp.{}.3", ended.id())), folder.join(format!(".tmp.{}.3.txt", ended.id())));
    std::fs::write(&cut_off, b"cut off").unwrap();
    std::fs::write(&other, b"not ours").unwrap();
    run.play(script([vec![frames(1), json!("settle"), frames(1)]]), &["--library", library.to_str().unwrap()]);
    assert!(folder.join("library-index.json").exists(), "the library was listed and saved");
    assert!(!cut_off.exists() && other.exists(), "only the half-written file is cleared away");
}

#[test]
fn the_graphics_driver_is_given_a_shader_folder_that_exists() {
    app_shell::install();
    let run = Run::new("driver-shaders");
    let script_path = run.dir.join("script.json");
    std::fs::write(&script_path, serde_json::to_vec(&script([vec![frames(1)]])).unwrap()).unwrap();
    let elsewhere = run.dir.join("elsewhere");
    let mut command = Command::new(battleplan());
    command.arg("--headless").arg("--data").arg(run.data()).arg("--script").arg(&script_path).arg("--size").arg("640x400");
    for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
        command.env(name, &elsewhere);
    }
    command.env_remove("BATTLEPLAN_TEST_SHADER_CACHE");
    let out = command.output().unwrap();
    assert!(out.status.success(), "the headless run failed: {}", String::from_utf8_lossy(&out.stderr));
    let shaders = run.data().join(platform::Layout::CURRENT.app_folder()).join("driver-shaders");
    assert!(shaders.is_dir(), "a driver told to keep its shaders in a folder that is not there keeps none: {}", shaders.display());
    let left: Vec<_> = std::fs::read_dir(&shaders).unwrap().map(|entry| entry.unwrap().file_name()).filter(|name| name.to_string_lossy().starts_with("probe-")).collect();
    assert!(left.is_empty(), "the file that tried the folder is gone again: {left:?}");
}

#[test]
fn a_frame_thread_that_panics_ends_with_its_reason() {
    app_shell::install();
    let why = app_shell::window::ended(|| panic!("a frame failed")).expect("a panic is a failure");
    assert!(why.starts_with(app_shell::window::STOPPED) && why.contains("a frame failed"), "{why}");
    assert_eq!(app_shell::window::ended(|| Err("no device".to_owned())).as_deref(), Some("no device"));
    assert_eq!(app_shell::window::ended(|| Ok(())), None);
}

#[test]
fn focus_is_never_told_to_a_screen_reader_for_an_element_it_was_not_told_about() {
    app_shell::install();
    use egui::accesskit::{Node, NodeId, Role, Tree, TreeId, TreeUpdate};
    let (window, button, gone) = (NodeId(1), NodeId(2), NodeId(3));
    let mut root = Node::new(Role::Window);
    root.set_children(vec![button]);
    let mut mirror = app_shell::kept::Mirror::default();
    let told = |mirror: &mut app_shell::kept::Mirror, nodes, tree, focus| {
        let mut update = TreeUpdate { nodes, tree, tree_id: TreeId::ROOT, focus };
        mirror.apply(&mut update);
        update.focus
    };
    assert_eq!(told(&mut mirror, vec![(window, root.clone()), (button, Node::new(Role::Button))], Some(Tree::new(window)), button), button);
    assert_eq!(told(&mut mirror, vec![(button, Node::new(Role::Button))], None, gone), window, "focus asked for before its control exists");
    root.set_children(Vec::new());
    assert_eq!(told(&mut mirror, vec![(window, root)], None, button), window, "focus left on a control that has gone");
}
