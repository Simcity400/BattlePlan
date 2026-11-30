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
