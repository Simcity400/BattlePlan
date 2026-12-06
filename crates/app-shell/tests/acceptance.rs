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

    fn baked(&self, recording: &str) {
        let cache = self.data().join(platform::Layout::CURRENT.app_folder());
        let status = Command::new(battleplan()).arg(app_shell::bake::WORKER).arg(recording).arg("--cache").arg(&cache).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().unwrap();
        assert!(status.success(), "the bake of {recording} failed: {status}");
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
        command.args(extra);
        for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
            command.env(name, &elsewhere);
        }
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
    synthetic_of(path, dashboard_core::test_fixtures::CAMPAIGN);
}

fn synthetic_of(path: &Path, campaign: &[u8]) {
    synthetic_hours(path, campaign, 48);
}

fn synthetic_hours(path: &Path, campaign: &[u8], hours: i32) {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static BUILT: OnceLock<Mutex<HashMap<(Vec<u8>, i32), Vec<u8>>>> = OnceLock::new();
    let cache = BUILT.get_or_init(Mutex::default);
    let key = (campaign.to_vec(), hours);
    let bytes = cache.lock().unwrap().get(&key).cloned();
    match bytes {
        Some(bytes) => std::fs::write(path, bytes).unwrap(),
        None => {
            dashboard_base::test_fixtures::bakeable_recording(path, campaign, hours);
            let bytes = std::fs::read(path).unwrap();
            cache.lock().unwrap().insert(key, bytes);
        }
    }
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

fn said(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).lines().filter(|line| line.starts_with("battleplan: ")).collect::<Vec<_>>().join("\n")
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
    fixture::install(&run);
    run.baked(&recording);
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
    for widget in widgets {
        assert!(widget["body"].is_string(), "every widget names its body: {widget:#}");
        assert!(widget["faults"].is_null(), "no widget has scene faults: {widget:#}");
        assert!(["picture", "choose"].contains(&widget["body"].as_str().unwrap()), "baked data gives a picture or names its choice: {widget:#}");
        if widget["body"] == "picture" {
            assert!(!widget["drawn"].as_array().unwrap().is_empty(), "a picture reports what it drew: {widget:#}");
        }
    }
    let labels = labels(&end);
    for wanted in [app_shell::chrome::TIMELINE, "Play", "Campaign Map", fixture::LABEL] {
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

fn native_recording(run: &Run, name: &str) -> String {
    let path = run.dir.join(format!("{name}.battleplan"));
    dashboard_base::test_fixtures::bakeable_native_recording(&path, dashboard_core::test_fixtures::CAMPAIGN, 48);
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

fn refusal(snapshot: &Value, at: usize) -> Option<String> {
    snapshot["dashboard"]["widgets"][at]["semantics"].as_array()?.iter().filter_map(|node| node["name"].as_str()).find(|name| name.starts_with("Couldn’t load") || name.starts_with("This recording doesn’t hold")).map(str::to_owned)
}

#[test]
fn a_new_format_recording_opens_on_one_reader_shows_what_it_holds_and_releases_it_on_close() {
    let run = Run::new("native-open");
    fixture::install(&run);
    let old = run.recording("old");
    run.baked(&old);
    let native = native_recording(&run, "native");
    run.play(script([opened(&old), vec![json!({ "snapshot": run.path("old.json") })]]), &[]);
    let today = run.snapshot("old.json");
    let (first, last) = extent(&today);
    let far = last - 3;
    let scrubbed = |name: &str| vec![app(json!({ "Playback": { "Seek": far } })), frames(1), json!("settle"), frames(1), json!("settle"), frames(1), json!({ "snapshot": run.path(name) })];
    run.play(script([opened(&old), scrubbed("old-far.json")]), &[]);
    let on_the_map = |name: &str| vec![app(json!({ "Go": "Map" })), frames(2), json!("settle"), frames(1), json!({ "snapshot": run.path(name) }), app(json!({ "Go": "Analytics" })), frames(1)];
    run.play(script([opened(&old), on_the_map("old-map.json")]), &[]);
    let steps = script([
        opened(&native),
        vec![json!({ "snapshot": run.path("native.json") })],
        scrubbed("native-far.json"),
        on_the_map("native-map.json"),
        vec![app(json!({ "Campaign": [0, "Close"] })), frames(2), json!("settle"), frames(1), json!({ "snapshot": run.path("closed.json") })],
        opened(&old),
        vec![json!({ "snapshot": run.path("beside.json") })],
    ]);
    run.play(steps, &[]);
    let opened_native = run.snapshot("native.json");
    assert_eq!(opened_native["app"]["campaigns"][0]["state"], "open", "{:#}", opened_native["app"]["campaigns"]);
    assert_eq!(extent(&opened_native), (first, last), "the new format names the same hours as the old one of the same campaign");
    assert_eq!(opened_native["resources"]["readers"], 1);
    assert_eq!(opened_native["resources"]["recordingReaders"], 1, "one reader is open for the recording, shared by every surface");
    assert!(opened_native["bakes"].as_array().unwrap().iter().all(|bake| bake["bake"]["state"] == "refused" && bake["bake"]["why"] == app_shell::native::NO_BAKE), "a recording of this format is never baked, and says why: {:#}", opened_native["bakes"]);
    assert!(!notices(&opened_native).iter().any(|text| text == app_shell::native::NO_BAKE), "reading the recording directly is how this format is read, never a failure to show: {:#}", opened_native["app"]["notices"]);
    let native_far = run.snapshot("native-far.json");
    assert_eq!(native_far["app"]["playback"]["hour"], far);
    for (shot, reference) in [(&opened_native, &today), (&native_far, &run.snapshot("old-far.json"))] {
        let (ours, theirs) = (shown_values(shot), shown_values(reference));
        assert_eq!(ours.len(), theirs.len());
        let mut agreed = Vec::new();
        for (at, ((view, body, values), (_, today_body, today_values))) in ours.iter().zip(&theirs).enumerate() {
            match body.as_str() {
                "loading" | "waiting" | "held" => panic!("{view} is still pending after the app settled: {body}"),
                _ if body == today_body => {
                    assert_eq!(sorted(values), sorted(today_values), "{view} shows the values and country names the recording holds, as the old format of the same campaign does");
                    if body == "picture" {
                        agreed.push((view.clone(), values.clone()));
                    }
                }
                _ => assert!(refusal(shot, at).is_some_and(|why| why.contains(" is not read live ") || why.ends_with("over time, so it has no line yet.")), "{view} is refused by name where today's path draws it ({today_body}): {body} {:?}", refusal(shot, at)),
            }
        }
        assert!(agreed.iter().any(|(view, values)| view.ends_with("/table") && values.iter().any(|(name, value)| [name, value].iter().any(|text| text.contains("Zedland")))), "a table widget shows the recording's values with its countries' names: {ours:#?}");
        assert!(agreed.iter().any(|(view, _)| view.ends_with("/race")), "a chart widget shows the recording's values: {ours:#?}");
        let countries = |shot: &Value| shot["countries"]["list"].clone();
        assert!(countries(shot).as_array().is_some_and(|list| list.iter().any(|country| country["name"] == "Zedland")), "the header lists the countries by name: {:#}", shot["countries"]);
        assert_eq!(countries(shot), countries(reference), "the header and the picker list the same countries, names and flags as the old format");
    }
    let race = |shot: &Value| shown_values(shot).into_iter().find(|(view, ..)| view == "factories/race").map(|(_, _, values)| values);
    assert_ne!(race(&opened_native), race(&native_far), "the hour scrubbed to shows that hour's values, not the first hour's");
    let (map, old_map) = (run.snapshot("native-map.json"), run.snapshot("old-map.json"));
    assert_eq!(map["map"]["opened"], 1, "the map page is made for the new format: {:#}", map["map"]);
    for key in ["opened", "destroyed", "refused", "layersRefused", "showing"] {
        assert_eq!(map["map"][key], old_map["map"][key], "the map's {key} on the new format is the old format's");
    }
    let hours = |shot: &Value| shot["map"]["given"]["pieces"].as_array().map(|pieces| pieces.iter().map(|piece| (piece[1].clone(), piece[2].clone())).collect::<Vec<_>>());
    assert!(hours(&map).is_some_and(|hours| !hours.is_empty()), "the map is given the history it shows: {:#}", map["map"]);
    assert_eq!(hours(&map), hours(&old_map), "the map is given the same hours of the campaign's history as the old format's");
    let map_notices = |shot: &Value| notices(shot).into_iter().filter(|text| text.to_lowercase().contains("map")).collect::<Vec<_>>();
    assert_eq!(map_notices(&map), map_notices(&old_map), "the map says on the new format what it says on the old one");
    let closed = run.snapshot("closed.json");
    assert_eq!(closed["resources"]["readers"], 0);
    assert_eq!(closed["resources"]["recordingReaders"], 0, "closing the recording leaves no reader alive");
    let beside = run.snapshot("beside.json");
    assert_eq!(beside["resources"]["recordingReaders"], 0, "an old-format recording opens no reader of the new format");
    assert_eq!(shown_values(&beside), shown_values(&today), "an old-format recording opened after it shows what it shows today");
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
    let run = Run::new("export-picture");
    let recording = native_recording(&run, "campaign");
    pages_file(&run, &fixture::of(&[("factories", "race"), ("army-size", "race")]));
    let out = run.path("page.png");
    std::fs::write(&out, b"the picture before").unwrap();
    let config = app_state::export::ExportConfig { output: app_state::export::Output::Picture, at: 20.0, width: 1280, height: 720, ..app_state::export::ExportConfig::new(playback_clock::Extent { first: 0, last: 47 }) };
    let steps = script([
        opened(&recording),
        vec![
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
    assert_eq!(end["app"]["export"]["state"], "done", "{:#}", end["app"]["export"]);
    assert_eq!(end["app"]["export"]["output"].as_str().map(|path| path.replace('\\', "/")), Some(out.replace('\\', "/")));
    let shot = app_harness::Shot::read_png(std::path::Path::new(&out)).expect("the published picture reads back");
    assert_eq!([shot.width, shot.height], [1280, 720], "the picture has the chosen size");
    let mut left: Vec<String> = std::fs::read_dir(&run.dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).filter(|name| name.contains("page")).collect();
    left.sort();
    assert_eq!(left, ["page.png"], "the stage was published over the confirmed file and nothing else was left");
}

#[test]
fn the_command_line_renders_a_page_and_refuses_4k_and_a_map_without_the_game_s_folders_by_name() {
    let run = Run::new("export-command");
    let recording = native_recording(&run, "campaign");
    pages_file(&run, &fixture::of(&[("factories", "race"), ("army-size", "race")]));
    let out = run.path("page.png");
    let data = run.data().to_string_lossy().into_owned();
    let page = format!("page:{}", fixture::PAGE);
    let rendered = Command::new(battleplan()).args(["render", "--recording", &recording, "--target", &page, "--hour", "20", "--size", "640x360", "--data", &data, "--out", &out]).output().unwrap();
    assert!(rendered.status.success(), "{}", String::from_utf8_lossy(&rendered.stderr));
    assert_eq!(String::from_utf8_lossy(&rendered.stdout).trim(), out, "the published path is printed on stdout");
    let shot = app_harness::Shot::read_png(std::path::Path::new(&out)).expect("the rendered picture reads back");
    assert_eq!([shot.width, shot.height], [640, 360]);
    let uhd = Command::new(battleplan()).args(["export-video", "--recording", &recording, "--target", &page, "--from-hour", "10", "--to-hour", "20", "--size", "3840x2160", "--data", &data, "--out", &run.path("uhd.mp4")]).output().unwrap();
    assert_eq!(uhd.status.code(), Some(2), "a 4K request is a refused argument");
    assert!(String::from_utf8_lossy(&uhd.stderr).contains(app_state::export::UHD_LEFT_OUT), "{}", String::from_utf8_lossy(&uhd.stderr));
    let map = Command::new(battleplan()).args(["render", "--recording", &recording, "--target", "map", "--hour", "20", "--data", &data, "--out", &run.path("map.png")]).output().unwrap();
    assert_eq!(map.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&map.stderr).contains("game folder"), "without the game's folders the map refuses by its own name: {}", String::from_utf8_lossy(&map.stderr));
    assert!(!run.dir.join("uhd.mp4").exists() && !run.dir.join("map.png").exists(), "refused commands write nothing");
}

#[test]
fn a_widget_whose_family_is_not_built_shows_the_named_body() {
    use app_state::layout::{Cell, ViewRef};
    let run = Run::new("unbuilt");
    let recording = run.recording("campaign");
    let mut document = fixture::document();
    let mut placement = fixture::placement(0, 999, Cell { x: 0, y: 99, w: 4, h: 6 });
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
    assert_ne!(lost["app"]["map"]["state"], "ready", "the map made on the lost device is gone: {:#}", lost["app"]["map"]);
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
    assert_eq!(map["app"]["map"]["state"], "failed", "{:#}", map["app"]["map"]);
    assert!(labels(&map).iter().any(|label| label == app_shell::chrome::TRY_AGAIN));
    assert_eq!(run.snapshot("retried.json")["map"]["opened"], 2, "pressing Try again makes the map again");
    assert!(!end["dashboard"]["widgets"].as_array().unwrap().is_empty());
}

#[test]
fn the_one_map_moves_into_the_pop_out_and_a_map_tile_and_every_other_place_reads_as_a_plate_with_one_control() {
    use app_shell::map::{BRING_BACK, IN_POPOUT, IN_TILE, POPOUT_STOPPED, SHOW_HERE};
    let run = Run::new("popout");
    let recording = run.recording("campaign");
    let tile = || vec![app(json!({ "Pages": "Edit" })), app(json!({ "Pages": "Picker" })), app(json!({ "Pages": { "Add": { "kind": "map", "view": "default" } } })), app(json!({ "Pages": "Back" })), app(json!({ "Pages": "Done" })), app(json!({ "Pages": { "Save": "Update" } })), frames(3)];
    let steps = script([
        opened(&recording),
        vec![app(json!({ "Go": "Map" })), frames(2), app(json!({ "PopOut": "Open" })), frames(3), json!({ "snapshot": run.path("popped.json") })],
        vec![app(json!({ "Go": "Analytics" })), app(json!({ "Pages": "AddPage" })), frames(1), app(json!({ "Pages": "Back" })), frames(1)],
        tile(),
        vec![json!({ "snapshot": run.path("tile.json") }), json!({ "a11y-click": BRING_BACK }), frames(3), json!({ "snapshot": run.path("back.json") })],
        tile(),
        vec![json!({ "snapshot": run.path("two.json") }), app(json!({ "PopOut": "Open" })), frames(3), json!("popout-lost"), frames(3), json!({ "snapshot": run.path("lost.json") })],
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
    assert!(labels(&lost).iter().any(|label| label.starts_with(POPOUT_STOPPED)), "the lost window is named with a retry");
    assert_eq!(end["map"]["opened"], popped["map"]["opened"], "no move after the map reached the Map page opened another map: {:#}", end["map"]);
    assert_eq!((end["resources"]["readers"].as_u64(), end["resources"]["readersOpened"].as_u64()), (Some(1), Some(1)), "and the one reader: {:#}", end["resources"]);
}

fn relative_files(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                stack.push(path);
            } else {
                out.push(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

#[cfg(windows)]
fn quick_baker(run: &Run) -> (PathBuf, PathBuf) {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_default();
    let ready = run.dir.join("ready-baker.exe");
    std::fs::copy(root.join("System32").join("cmd.exe"), &ready).unwrap();
    (ready, run.dir.join("retry-baker.exe"))
}

#[cfg(unix)]
fn quick_baker(run: &Run) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let ready = run.dir.join("ready-baker.sh");
    std::fs::write(&ready, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&ready, std::fs::Permissions::from_mode(0o755)).unwrap();
    (ready, run.dir.join("retry-baker.sh"))
}

#[test]
fn an_unstartable_bake_names_the_os_reason_and_starts_when_retried() {
    let run = Run::new("bake");
    let recording = run.recording("campaign");
    let (ready, target) = quick_baker(&run);
    let steps = script([
        opened(&recording),
        vec![json!("settle"), frames(2), json!({ "snapshot": run.path("refused.json") })],
        vec![json!({ "rename": [ready, target] }), json!({ "press": app_shell::chrome::TRY_AGAIN }), json!("settle"), json!("wait-bakes"), json!("settle"), frames(2)],
    ]);
    let end = run.play(steps, &["--baker", target.to_str().unwrap()]);
    let refused = run.snapshot("refused.json");
    let bakes = refused["bakes"].as_array().unwrap();
    assert_eq!(bakes.len(), 1, "{:#}", refused["bakes"]);
    assert_eq!(bakes[0]["bake"]["state"], "refused", "{:#}", refused["bakes"]);
    let why = bakes[0]["bake"]["why"].as_str().unwrap();
    let prefix = format!("{}: ", app_shell::bake::NOT_STARTED);
    let detail = why.strip_prefix(&prefix).unwrap_or_else(|| panic!("expected OS start failure prefix, got: {why}"));
    assert!(!detail.trim().is_empty(), "the OS reason is named: {why}");
    assert!(notices(&refused).iter().any(|text| text == why), "the refusal is a notice of its own: {:#}", refused["app"]["notices"]);
    assert!(find(&refused, app_shell::chrome::TRY_AGAIN).is_some(), "the refusal notice offers Try again: {:#}", refused["accessibility"]);

    let retried = end["bakes"].as_array().unwrap();
    assert_eq!(retried.len(), 1, "{:#}", end["bakes"]);
    assert_eq!(retried[0]["bake"]["state"], "ended", "retrying starts the bake once the process can run: {:#}", end["bakes"]);
    assert_eq!(retried[0]["bake"]["code"], 0, "the retried stand-in exited cleanly: {:#}", end["bakes"]);
    assert!(retried[0]["bake"]["pid"].as_u64().is_some(), "the retried bake has a process id: {:#}", end["bakes"]);
    assert!(end["rebakes"]["bakesEnded"].as_u64().unwrap() >= 1, "the retried bake's exit arrived: {:#}", end["rebakes"]);
    assert!(!notices(&end).iter().any(|text| text == why), "the refusal notice clears once the retry starts: {:?}", notices(&end));
}

#[test]
fn worker_mode_bakes_a_synthetic_recording_without_app_startup() {
    let run = Run::new("worker-mode");
    let recording = run.recording("campaign");
    let profile = run.dir.join("profile");
    let app_dir = profile.join(platform::Layout::CURRENT.app_folder());
    std::fs::create_dir_all(&app_dir).unwrap();
    let lock_path = app_dir.join("instance.lock");
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path).unwrap();
    lock.try_lock().unwrap();
    let broken = b"{not valid json";
    std::fs::write(app_dir.join("settings.json"), broken).unwrap();
    std::fs::write(app_dir.join("pages.json"), broken).unwrap();
    let before = relative_files(&profile);

    let cache_dir = run.dir.join("worker-cache");
    let mut command = Command::new(battleplan());
    command.arg(app_shell::bake::WORKER).arg(&recording).arg("--cache").arg(&cache_dir).arg("--dataset").arg("world.factories");
    for (name, _) in platform::redirect(&profile, &profile) {
        command.env(name, &profile);
    }
    let out = command.output().unwrap();
    assert!(out.status.success(), "worker mode bakes even with instance.lock held and broken profile files: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(relative_files(&profile), before, "worker mode creates no app files, logs, or caches in the user profile");
    assert_eq!(std::fs::read(app_dir.join("settings.json")).unwrap(), broken, "worker mode does not touch settings");
    assert_eq!(std::fs::read(app_dir.join("pages.json")).unwrap(), broken, "worker mode does not touch layouts");

    let cache = timeline::Cache::new(&cache_dir, u64::MAX).unwrap();
    let identity = dataset::recording_identity(Path::new(&recording)).unwrap();
    let source = bake_app::open_with(Path::new(&recording), &bake_app::Inputs { branch: None, joins: Default::default(), content_cache: cache_dir.join("content") }).unwrap();
    let variants = dataset::chain_variants(&cache, &identity, source.branch, &source.recording.segments).unwrap();
    assert!(!variants.is_empty(), "worker mode wrote discovery for the baked recording");
    let registration = catalogue::dataset("world.factories").unwrap();
    let instance = registration.descriptor().instance(registration.descriptor().defaults());
    let chunk = *dataset::chunks(source.span).first().unwrap();
    assert_eq!(bake::frontier(&cache, &variants[0].manifest.recording, registration, &instance, chunk), Some(chunk.last()), "worker mode baked the requested unit into its cache folder");

    let mut overwrite = Command::new(battleplan());
    overwrite.arg(app_shell::bake::WORKER).arg(&recording).arg("--cache").arg(&recording);
    let refused = overwrite.output().unwrap();
    assert_eq!(refused.status.code(), Some(1), "worker mode refuses to overwrite the input recording");
    assert!(String::from_utf8_lossy(&refused.stderr).contains("overwritten"), "the refusal names overwriting: {}", String::from_utf8_lossy(&refused.stderr));
    drop(lock);

    let app_run = Run::new("self-bake");
    let app_recording = app_run.recording("campaign");
    fixture::install(&app_run);
    let end = app_run.play(script([opened(&app_recording), vec![json!("wait-bakes"), json!("settle"), frames(1), json!("settle"), frames(2)]]), &[]);
    assert!(end["rebakes"]["bakesEnded"].as_u64().unwrap() >= 1, "the app started itself in worker mode and finished baking: {:#} {:?}", end["rebakes"], notices(&end));
    let bodies: Vec<&Value> = end["dashboard"]["widgets"].as_array().unwrap().iter().map(|w| &w["body"]).collect();
    assert!(bodies.iter().all(|b| *b == "picture" || *b == "choose"), "every fixture widget fills from the app's own worker process: {bodies:?} {:?}", notices(&end));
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
        vec![json!({ "press": "Recordings Folder" }), frames(1), json!({ "text": typed }), frames(1), json!({ "key": { "name": "Enter" } }), frames(2), json!("settle"), frames(2), json!("settle"), frames(2)],
        vec![json!({ "press": "Appearance" }), frames(2), json!({ "press": "Light" }), frames(2), json!("settle"), frames(1)],
    ]);
    let end = run.play(steps, &[]);
    let folders = run.snapshot("folders.json");
    assert_eq!(folders["app"]["location"], json!({ "Settings": "Folders" }));
    for field in ["Game Folder", "Paradox User Folder", "Recordings Folder", app_shell::settings_page::CHOOSE] {
        assert!(find(&folders, field).is_some(), "the folders page offers {field}");
    }
    assert_eq!(end["app"]["settings"]["folders"]["recordings"].as_str().map(|p| p.replace('\\', "/")), Some(typed.replace('\\', "/")));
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
    let run = Run::new("relative");
    let steps = script([vec![frames(1), json!({ "press": "Settings" }), frames(2), json!({ "press": "Recordings Folder" }), frames(1), json!({ "text": "recordings" }), frames(1), json!({ "key": { "name": "Enter" } }), frames(2)]]);
    let end = run.play(steps, &[]);
    assert_eq!(end["app"]["settings"]["folders"]["recordings"], Value::Null, "nothing was kept: {:#}", end["app"]["settings"]["folders"]);
    assert!(notices(&end).iter().any(|text| text.contains("recordings")), "the refusal names the path: {:#}", end["app"]["notices"]);
}

#[test]
fn a_failed_settings_write_shows_the_failure_and_its_retry() {
    let run = Run::new("unwritten");
    std::fs::create_dir_all(config(&run).join("settings.json")).unwrap();
    let steps = script([vec![frames(1), light(), frames(1), json!("settle"), frames(1), json!({ "press": "Settings" }), frames(2)]]);
    let end = play_failing_save(&run, steps, &[]);
    assert_eq!(end["app"]["writes"]["settings"]["state"], "failed", "{:#}", end["app"]["writes"]);
    assert!(find(&end, app_shell::chrome::TRY_AGAIN).is_some(), "the failed write offers its retry");
    assert_eq!(end["app"]["settings"]["appearance"]["scheme"], "Light", "the change still applies for this session");
}

#[test]
fn the_library_opens_by_click_and_by_enter_and_refreshes_when_search_gains_focus() {
    let run = Run::new("library");
    let folder = run.dir.join("library");
    std::fs::create_dir_all(&folder).unwrap();
    synthetic_of(&folder.join("alpha.battleplan"), b"campaign-alpha");
    synthetic_of(&folder.join("bravo.battleplan"), b"campaign-bravo");
    let lib = folder.to_string_lossy().into_owned();
    let steps = script([
        vec![app(json!({ "Go": "Map" })), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("listed.json") })],
        vec![json!({ "press": "alpha" }), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("clicked.json") })],
        vec![json!({ "press": app_shell::chrome::SEARCH }), frames(1), json!({ "text": "br" }), frames(1), json!("device-lost"), frames(2), json!({ "text": "av" }), frames(1), json!({ "key": { "name": "Enter" } }), frames(1), json!("settle"), frames(2)],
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
    let run = Run::new("notices");
    std::fs::write(config(&run).join("pages.json"), br#"{"version":99,"document":{}}"#).unwrap();
    let steps = script([vec![frames(2), json!({ "snapshot": run.path("shown.json") }), json!({ "press": "Dismiss" }), frames(2)]]);
    let end = run.play(steps, &[]);
    let shown = run.snapshot("shown.json");
    let text = notices(&shown).into_iter().find(|text| text.contains("version 99")).expect("the unreadable file is named");
    assert!(find(&shown, &text).is_some(), "the notice is on screen");
    assert!(!notices(&end).contains(&text), "dismissed through the machine");
    assert_eq!(std::fs::read(config(&run).join("pages.json")).unwrap(), br#"{"version":99,"document":{}}"#, "the unreadable file is kept");
}

#[test]
fn closing_with_unsaved_writes_goes_through_the_leave_prompt() {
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
    let run = Run::new("idle");
    let recording = run.recording("campaign");
    let steps = script([
        vec![app(json!({ "Load": recording })), json!("settle"), frames(1), app(json!({ "Go": "Map" }))],
        vec![json!({ "until": { "label": app_shell::map::COULD_NOT_OPEN, "frames": 6000 } }), frames(120), json!("settle"), frames(30), json!({ "snapshot": run.path("settled.json") }), frames(30), json!({ "snapshot": run.path("still.json") })],
        vec![json!({ "click": { "x": 640.0, "y": 2.0 } }), frames(1), json!({ "snapshot": run.path("clicked.json") }), frames(120), json!({ "snapshot": run.path("after.json") }), frames(30), json!({ "snapshot": run.path("again.json") })],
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
    use app_state::layout::Cell;
    let run = Run::new("scroll");
    let recording = run.recording("campaign");
    let mut document = fixture::document();
    document.pages[0].layouts[0].placements = (0..12u16).map(|at| fixture::placement(0, u32::from(at) + 1, Cell { x: 0, y: at * 10, w: 12, h: 10 })).collect();
    pages_file(&run, &document);
    let probe = prepared(&run, &recording);
    let r: Vec<f64> = probe["dashboard"]["widgets"][0]["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let header = json!({ "wheel": { "x": (r[0] + r[2]) / 2.0, "y": r[1] + 4.0, "dy": -400.0 } });
    let steps = script([opened(&recording), vec![json!("wait-bakes"), json!("settle"), frames(2), json!({ "snapshot": run.path("top.json") }), header, frames(3)]]);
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
    prepared_cache(&run, &recording);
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
    let written: Value = serde_json::from_slice(&std::fs::read(&to).unwrap()).unwrap();
    assert_eq!(written["name"], "second", "only the job that was not cancelled wrote its theme");
}

#[test]
fn a_recorded_scrub_position_replays_to_the_same_snapshot() {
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
    let run = Run::new("resize");
    let recording = run.recording("campaign");
    fixture::install(&run);
    prepared_cache(&run, &recording);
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
    let run = Run::new("input");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let (_, x, y) = widget_centres(&run, &recording)[0];
    let steps = script([opened(&recording), vec![frames(2), json!("wait-bakes"), json!("settle"), frames(2), json!({ "click": { "x": x, "y": y } }), frames(1), json!({ "key": { "name": "ArrowDown" } }), frames(1)]]);
    let end = run.play(steps, &[]);
    let hovered = end["hovered"].as_str().unwrap_or("");
    assert!(hovered.starts_with("Widget"), "the pointer is over a widget surface: {hovered}");
    assert!(end["app"]["input"]["focus"].to_string().contains("Widget"), "the press gave the widget the keyboard: {:#}", end["app"]["input"]);
    let said = end["accessibility"].as_array().unwrap().iter().find(|node| node["role"] == "Status").and_then(|node| node["label"].as_str()).unwrap_or_default();
    assert!(!said.is_empty(), "the key on the baked line was announced: {:#}", end["accessibility"]);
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
    const WIDE: u16 = 4;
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
        Cell { x: at % ACROSS * WIDE, y: at / ACROSS * TALL, w: WIDE, h: TALL }
    }

    fn page(placements: impl Iterator<Item = Placement>) -> PagesDocument {
        let mut document = Catalogue::default().document();
        let page = &mut document.pages[0];
        page.id = PageId(PAGE.to_owned());
        page.label = LABEL.to_owned();
        page.layouts[0].placements = placements.collect();
        document.shown = page.id.clone();
        document
    }

    pub fn document() -> PagesDocument {
        page((0..VIEWS.len()).map(|at| placement(at, u32::try_from(at).unwrap() + 1, cell(at))))
    }

    pub fn stacked() -> PagesDocument {
        page((0..VIEWS.len()).map(|at| {
            let row = u16::try_from(at).unwrap();
            placement(at, u32::from(row) + 1, Cell { x: 0, y: row * TALL, w: ACROSS * WIDE, h: TALL })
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
    let run = Run::new("layouts-unwritten");
    std::fs::create_dir_all(config(&run).join("pages.json")).unwrap();
    let steps = script([vec![
        frames(1),
        app(json!({ "Pages": "AddPage" })),
        frames(1),
        app(json!({ "Pages": "Back" })),
        frames(1),
        json!("settle"),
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
    let text = format!("Couldn’t save your pages and layouts: {}", failed["app"]["writes"]["layouts"]["why"].as_str().unwrap());
    assert!(find(&failed, &text).is_some(), "the failure is drawn by name");
    let started = |snapshot: &Value| snapshot["files"]["started"].as_array().unwrap().len();
    assert!(started(&end) > started(&failed), "Try again writes the document again: {:#}", end["files"]);
    assert_eq!(end["app"]["writes"]["layouts"]["state"], "failed", "the folder is still in the way, and it says so");
}

#[test]
fn a_page_switch_arranges_by_placement_and_a_shared_source_keeps_its_readings() {
    use app_state::layout::{Cell, PageId};
    let run = Run::new("switch");
    let recording = run.recording("campaign");
    let mut document = fixture::document();
    let first = document.pages[0].clone();
    let mut second = first.clone();
    second.id = PageId("second".into());
    second.label = "Second".into();
    let shared = first.layouts[0].placements[0].clone();
    let other = fixture::placement(fixture::VIEWS.len() - 1, 90, Cell { x: 6, y: 0, w: 6, h: 10 });
    second.layouts[0].placements = vec![shared.clone(), other];
    document.pages = vec![first, second];
    pages_file(&run, &document);
    prepared(&run, &recording);
    let steps = script([opened(&recording), vec![frames(2), json!("wait-bakes"), json!("settle"), frames(2), json!({ "snapshot": run.path("before.json") }), app(json!({ "Pages": { "Show": "second" } })), frames(2), json!("settle"), frames(2)]]);
    let end = run.play(steps, &[]);
    let before = run.snapshot("before.json");
    assert_eq!(end["app"]["page"]["id"], "second");
    assert_eq!(end["dashboard"]["generation"], before["dashboard"]["generation"], "a page switch keeps the page: it is arranged, never built anew");
    assert!(end["dashboard"]["arranged"].as_u64().unwrap() > before["dashboard"]["arranged"].as_u64().unwrap());
    let id = u64::from(shared.id.0);
    assert_eq!(widget(&end, id)["source"], widget(&before, id)["source"], "the shared widget keeps its source");
    assert_eq!(widget(&end, id)["body"], widget(&before, id)["body"], "and its reading");
    assert_eq!(widget(&end, id)["requests"], widget(&before, id)["requests"], "nothing was asked again for the shared source");
    assert!(widget(&end, 90)["body"].is_string());
}

#[test]
fn a_widget_outside_the_area_is_hidden_and_makes_no_request_and_no_patch() {
    let run = Run::new("offscreen");
    let recording = run.recording("campaign");
    let grid_top = prepared_cache(&run, &recording)["dashboard"]["widgets"][0]["shown"][1].as_f64().unwrap();
    pages_file(&run, &fixture::stacked());
    let header = json!({ "wheel": { "x": 700.0, "y": grid_top + 4.0, "dy": -100000.0 } });
    let steps = script([opened(&recording), vec![frames(3), json!("settle"), frames(3), json!({ "snapshot": run.path("top.json") }), header, frames(3), json!("settle"), frames(3)]]);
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
    assert_eq!(revealed["hidden"], false, "scrolled into the area, it is shown: {revealed:#}");
    assert!(revealed["requests"].as_u64().unwrap() > 0 || revealed["patches"].as_u64().unwrap() > 0, "and asks and draws: {revealed:#}");
}

#[test]
fn hovering_a_widget_draws_its_tooltip_from_the_data() {
    let run = Run::new("tooltip");
    let recording = run.recording("campaign");
    fixture::install(&run);
    prepared_cache(&run, &recording);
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

fn through_rebake_retries() -> Vec<Value> {
    (0..app_state::bake::BUSY_TRIES).flat_map(|tried| [json!({ "frames": { "count": 1, "dt": app_state::bake::BUSY_FIRST_WAIT * f64::from(1u32 << tried) } }), json!("settle"), json!("wait-bakes"), json!("settle"), frames(1)]).collect()
}

fn rebuilt(end: &Value) {
    assert!(end["rebakes"]["done"].as_u64().unwrap() >= 1 && end["rebakes"]["owed"] == 0, "the damaged unit was discarded, a held try retried until it was, and nothing is owed: {:#} {:?}", end["rebakes"], notices(end));
}

#[test]
fn a_bake_child_exit_refreshes_the_store_then_the_page() {
    let run = Run::new("damage");
    let recording = run.recording("campaign");
    fixture::install(&run);
    run.baked(&recording);
    let steps = script([
        vec![json!({ "damage": recording })],
        opened(&recording),
        vec![
            json!("settle"),
            frames(1),
            json!("wait-bakes"),
            json!("settle"),
            frames(1),
            json!("settle"),
            frames(1),
            json!("settle"),
            frames(1),
            json!("wait-bakes"),
            json!("settle"),
            frames(1),
            json!("settle"),
            frames(2),
            json!({ "shot": run.path("repaired.png") }),
        ],
        through_rebake_retries(),
    ]);
    let end = run.play(steps, &[]);
    assert!(end["failedSeen"].as_array().unwrap().iter().any(|f| f.as_str().unwrap().contains("damaged")), "the damage was named: {:#}", end["failedSeen"]);
    rebuilt(&end);
    assert!(end["rebakes"]["bakesEnded"].as_u64().unwrap() >= 1, "the ordinary bake child wrote it again and its end was delivered: {:#}", end["rebakes"]);
    let bodies: Vec<&Value> = end["dashboard"]["widgets"].as_array().unwrap().iter().map(|w| &w["body"]).collect();
    assert!(bodies.iter().all(|b| *b == "picture" || *b == "choose"), "every widget comes back with no user action once the child has baked: {bodies:?} {} {:?}", end["rebakes"], notices(&end));
}

#[test]
fn a_damaged_unit_of_a_domain_stream_is_discarded_rebuilt_and_shown_again() {
    let run = Run::new("stream-damage");
    let recording = run.recording("campaign");
    pages_file(&run, &fixture::of(&[("nuclear-arsenal", "race")]));
    run.baked(&recording);
    let guard = app_shell::io::Guard(app_shell::publish::Protection::default());
    let cache = run.data().join(platform::Layout::CURRENT.app_folder());
    let descriptor = catalogue::dataset("world.nuclear-arsenal").unwrap().descriptor();
    app_shell::io::damage(&guard, &cache, Path::new(&recording), &descriptor.instance(descriptor.defaults())).unwrap();
    let settle = || vec![json!("settle"), frames(1)];
    let steps = script([opened(&recording), settle(), vec![json!("wait-bakes")], settle(), settle(), settle(), vec![json!("wait-bakes")], settle(), vec![json!("settle"), frames(2)], through_rebake_retries()]);
    let end = run.play(steps, &[]);
    let failed: Vec<&str> = end["failedSeen"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(failed.iter().any(|f| f.contains("world.nuclear-arsenal") && f.contains("damaged")), "the damage was named: {failed:?}");
    assert!(!notices(&end).iter().any(|n| n.contains("No dataset is named")), "repair knows every registered dataset: {:?}", notices(&end));
    rebuilt(&end);
    assert!(end["rebakes"]["bakesEnded"].as_u64().unwrap() >= 1, "and baked again: {:#}", end["rebakes"]);
    let shown = widget(&end, 1);
    assert!((shown["body"] == "picture" || shown["body"] == "not-recorded") && !shown["reason"].as_str().unwrap_or_default().contains("damaged"), "the widget shows its reading of the recording again: {shown:#} {:?}", notices(&end));
}

#[test]
fn a_paused_dashboard_reads_the_data_when_its_bake_exits() {
    let run = Run::new("paused-bake");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let steps = script([opened(&recording), vec![json!({ "snapshot": run.path("waiting.json") }), json!("wait-bakes"), json!("settle"), frames(1), json!("settle"), frames(2)]]);
    let end = run.play(steps, &[]);
    let waiting = run.snapshot("waiting.json");
    assert!(waiting["bakes"].as_array().unwrap().iter().any(|bake| bake["bake"]["state"] == "running" || bake["bake"]["state"] == "starting"), "the bake was running while the dashboard waited: {:#}", waiting["bakes"]);
    assert!(end["rebakes"]["bakesEnded"].as_u64().unwrap() >= 1, "{:#}", end["rebakes"]);
    let bodies: Vec<&Value> = end["dashboard"]["widgets"].as_array().unwrap().iter().map(|w| &w["body"]).collect();
    assert!(bodies.iter().all(|b| *b == "picture" || *b == "choose"), "a paused dashboard reads what its bake prepared within frames of its exit: {bodies:?} {:?}", notices(&end));
}

#[test]
fn a_view_switched_to_an_instance_no_bake_planned_is_baked_and_fills() {
    let run = Run::new("placed-instance");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let lines = fixture::VIEWS.iter().position(|view| *view == ("army-size", "lines", "Army")).unwrap();
    let placement = u64::try_from(lines).unwrap() + 1;
    let progress_frames = u32::try_from(app_shell::shell::PROGRESS_FRAMES).unwrap();
    let host = app(json!({ "Frames": { "Set": [placement, { "Option": ["countFor", { "Choice": "host" }] }] } }));
    let steps = script([
        opened(&recording),
        vec![json!("wait-bakes"), json!("settle"), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("owner.json") })],
        vec![host, frames(progress_frames), json!("settle"), frames(1), json!("settle"), frames(1), json!("settle"), frames(1)],
        vec![json!("wait-bakes"), json!("settle"), frames(1), json!("settle"), frames(progress_frames), json!("settle"), frames(2)],
    ]);
    let end = run.play(steps, &[]);
    let owner = run.snapshot("owner.json");
    assert_eq!(widget(&owner, placement)["body"], "picture", "the first bake filled the view at its default: {:#}", widget(&owner, placement));
    let ended = owner["rebakes"]["bakesEnded"].as_u64().unwrap();
    assert_ne!(widget(&end, placement)["source"], widget(&owner, placement)["source"], "counting by host, the view reads another instance: {:#}", widget(&end, placement));
    assert!(end["rebakes"]["bakesEnded"].as_u64().unwrap() > ended, "a second bake ran for the instance the first never planned: {:#} {:?}", end["rebakes"], notices(&end));
    assert_eq!(widget(&end, placement)["body"], "picture", "the view of an instance no default bake makes fills, never waiting for ever: {:#} {:?}", widget(&end, placement), notices(&end));
}

#[cfg(windows)]
fn pipe_gate(tag: &str) -> (String, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
    use std::io::Write;
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_OUTBOUND;
    use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_TYPE_BYTE, PIPE_WAIT};
    let name = format!(r"\\.\pipe\battleplan-stage-{tag}-{}", std::process::id());
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the name is a NUL-terminated wide string that outlives the call; no security attributes are passed.
    let pipe = unsafe { CreateNamedPipeW(wide.as_ptr(), PIPE_ACCESS_OUTBOUND, PIPE_TYPE_BYTE | PIPE_WAIT, 1, 4096, 0, 0, std::ptr::null()) };
    assert_ne!(pipe, INVALID_HANDLE_VALUE, "the stage pipe is made: {}", std::io::Error::last_os_error());
    let pipe = pipe as usize;
    let (arrived_tx, arrived_rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let handle = pipe as windows_sys::Win32::Foundation::HANDLE;
        // SAFETY: the handle is open and owned exclusively by this thread; no overlapped I/O is used.
        let connected = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED };
        // SAFETY: the handle is open and nothing else closes it.
        let mut file = unsafe { std::fs::File::from_raw_handle(handle.cast()) };
        if connected {
            let _ = arrived_tx.send(());
            let _ = go_rx.recv();
            let _ = file.write_all(b"go\r\n");
            let _ = file.flush();
        }
    });
    (name, arrived_rx, go_tx)
}

#[cfg(windows)]
fn staged_baker(run: &Run) -> (PathBuf, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
    let (before_pipe, before_at, before_go) = pipe_gate("before");
    let (after_pipe, after_at, after_go) = pipe_gate("after");
    let (baker, worker) = (battleplan(), app_shell::bake::WORKER);
    let path = run.dir.join("staged-baker.cmd");
    let script = format!("@echo off\r\nset /p _= < {before_pipe}\r\n\"{baker}\" {worker} %* --dataset world.factories\r\nif errorlevel 1 exit /b %errorlevel%\r\nset /p _= < {after_pipe}\r\n\"{baker}\" {worker} %*\r\n");
    std::fs::write(&path, script).unwrap();
    (path, before_at, before_go, after_at, after_go)
}

#[cfg(target_os = "linux")]
fn fifo_gate(dir: &Path, tag: &str) -> (PathBuf, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    let fifo = dir.join(format!("stage-{tag}"));
    let name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
    // SAFETY: the name is a NUL-terminated path that outlives the call.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "the stage fifo is made");
    let (arrived_tx, arrived_rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel();
    let path = fifo.clone();
    std::thread::spawn(move || {
        if let Ok(mut file) = std::fs::OpenOptions::new().write(true).open(&path) {
            let _ = arrived_tx.send(());
            let _ = go_rx.recv();
            let _ = file.write_all(b"go\n");
            let _ = file.flush();
        }
    });
    (fifo, arrived_rx, go_tx)
}

#[cfg(target_os = "linux")]
fn staged_baker(run: &Run) -> (PathBuf, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
    use std::os::unix::fs::PermissionsExt;
    let (before_fifo, before_at, before_go) = fifo_gate(&run.dir, "before");
    let (after_fifo, after_at, after_go) = fifo_gate(&run.dir, "after");
    let (baker, worker) = (battleplan(), app_shell::bake::WORKER);
    let path = run.dir.join("staged-baker.sh");
    let script = format!("#!/bin/sh\nread _ < '{}'\n'{}' '{}' \"$@\" --dataset world.factories || exit $?\nread _ < '{}'\nexec '{}' '{}' \"$@\"\n", before_fifo.display(), baker, worker, after_fifo.display(), baker, worker);
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    (path, before_at, before_go, after_at, after_go)
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn a_first_bake_fills_the_dashboard_unit_by_unit_before_it_ends() {
    use std::io::{BufRead, BufReader, Write};
    let run = Run::new("first-bake");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let (baker, before_at, before_go, after_at, after_go) = staged_baker(&run);
    let waiting_path = run.path("waiting.json");
    let mid_path = run.path("mid.json");
    let end_path = run.dir.join("end.json");
    let progress_frames = u32::try_from(app_shell::shell::PROGRESS_FRAMES).unwrap();
    let steps = script([
        vec![json!({ "scratch": run.dir.to_string_lossy() })],
        opened(&recording),
        vec![
            json!({ "snapshot": waiting_path }),
            json!({ "say": "waiting" }),
            json!("wait-input"),
            frames(progress_frames),
            json!("settle"),
            frames(1),
            json!("settle"),
            frames(2),
            json!({ "snapshot": mid_path }),
            json!({ "say": "mid" }),
            json!("wait-input"),
            json!("wait-bakes"),
            json!("settle"),
            frames(1),
            json!("settle"),
            frames(2),
        ],
    ]);
    let script_path = run.dir.join("script.json");
    std::fs::write(&script_path, serde_json::to_vec(&steps).unwrap()).unwrap();
    let elsewhere = run.dir.join("elsewhere");
    let mut command = Command::new(battleplan());
    command
        .arg("--headless")
        .arg("--data")
        .arg(run.data())
        .arg("--script")
        .arg(&script_path)
        .arg("--snapshot")
        .arg(&end_path)
        .arg("--size")
        .arg("1280x800")
        .arg("--baker")
        .arg(&baker)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
        command.env(name, &elsewhere);
    }
    struct ChildGuard(Option<std::process::Child>);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            if let Some(mut child) = self.0.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
    let mut app = ChildGuard(Some(command.spawn().unwrap()));
    let mut stdin = app.0.as_mut().unwrap().stdin.take().unwrap();
    let mut stdout = BufReader::new(app.0.as_mut().unwrap().stdout.take().unwrap());
    let mut line = String::new();

    stdout.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "waiting", "the shell reached its waiting snapshot");
    before_at.recv_timeout(SAID_WITHIN).expect("the bake child started");
    before_go.send(()).unwrap();
    after_at.recv_timeout(SAID_WITHIN).expect("the first unit finished baking while the child stays alive");

    writeln!(stdin).unwrap();
    stdin.flush().unwrap();
    line.clear();
    stdout.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "mid", "the shell reached its mid-bake snapshot");

    after_go.send(()).unwrap();
    writeln!(stdin).unwrap();
    stdin.flush().unwrap();
    drop(stdin);
    let mut child = app.0.take().unwrap();
    let status = child.wait().unwrap();
    let mut stderr = String::new();
    let _ = std::io::Read::read_to_string(&mut child.stderr.take().unwrap(), &mut stderr);
    assert!(status.success(), "the headless run failed: {stderr}");

    let waiting = run.snapshot("waiting.json");
    let mid = run.snapshot("mid.json");
    let end = run.snapshot("end.json");

    let widget_bodies = |snap: &Value| -> std::collections::BTreeMap<String, String> {
        snap["dashboard"]["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| (w["name"].as_str().unwrap().to_owned(), w["body"].as_str().unwrap().to_owned()))
            .collect()
    };

    let prepared = ["Army size · Lines", "Factories · Lines"];
    let waiting_bodies = widget_bodies(&waiting);
    assert!(
        prepared.iter().all(|name| waiting_bodies.get(*name).map(String::as_str) == Some("waiting")),
        "before any unit is written, the views that read a prepared series are waiting: {waiting_bodies:?}"
    );
    assert!(
        waiting_bodies.iter().filter(|(name, _)| !prepared.contains(&name.as_str()) && *name != "Factories · One country").all(|(_, body)| body == "picture"),
        "the views read from the recording at the hour show before any unit is written: {waiting_bodies:?}"
    );

    assert!(
        mid["bakes"].as_array().unwrap().iter().any(|bake| bake["bake"]["state"] == "running"),
        "the bake child is still running at the mid-bake snapshot: {:#}",
        mid["bakes"]
    );
    assert_eq!(mid["rebakes"]["bakesEnded"], 0, "the bake child has not ended yet: {:#}", mid["rebakes"]);
    let mid_bodies = widget_bodies(&mid);
    assert_eq!(
        mid_bodies.get("Factories · Lines").map(String::as_str),
        Some("picture"),
        "the prepared factories view became a picture while the first bake child was still running: {mid_bodies:?}"
    );
    assert_eq!(
        mid_bodies.get("Army size · Lines").map(String::as_str),
        Some("waiting"),
        "the prepared view whose units are not written yet is still waiting while the first bake child runs: {mid_bodies:?}"
    );

    assert!(end["rebakes"]["bakesEnded"].as_u64().unwrap() >= 1, "the bake child ended: {:#}", end["rebakes"]);
    let end_bodies = widget_bodies(&end);
    assert!(
        end_bodies.values().all(|body| body == "picture" || body == "choose"),
        "every widget is a picture or choose once the bake ends: {end_bodies:?} {:?}",
        notices(&end)
    );
}

#[test]
fn sidebar_pages_add_rename_and_delete_a_page_through_the_pages_machine() {
    use app_shell::arrange::*;
    let run = Run::new("tabs");
    let recording = run.recording("campaign");
    let select_all = json!({ "key": { "name": "A", "ctrl": true } });
    let steps = script([
        opened(&recording),
        vec![json!({ "press": ADD_PAGE }), frames(2), json!({ "press": NAME }), frames(1), select_all, json!({ "text": "Logistics" }), frames(1), json!({ "press": SAVE }), frames(2), json!({ "snapshot": run.path("added.json") })],
        vec![json!({ "press": "Logistics" }), frames(2), json!({ "key": { "name": "F10", "shift": true } }), frames(2), json!({ "press": DELETE_PAGE }), frames(2), json!({ "snapshot": run.path("asking.json") }), json!({ "press": CONFIRM_DELETE }), frames(2), json!("settle"), frames(1)],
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
    assert_eq!(labels(&written_pages(&run)["pages"]), defaults, "the deletion is saved");
}

#[test]
fn edit_mode_moves_and_resizes_a_widget_and_saves_it_as_a_new_page_then_switches_back() {
    use app_shell::arrange::*;
    let run = Run::new("edit");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording)]), &[]);
    let moved_widget = probe["dashboard"]["widgets"].as_array().unwrap().iter().filter(|w| {
        let cell = &entry(&probe, w["placement"].as_u64().unwrap())["cell"];
        cell["x"].as_u64().unwrap() > 0 && cell["y"].as_u64().unwrap() == 0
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
        vec![json!({ "press": app_shell::frame::input::SAVE_OPTIONS }), frames(2), json!({ "press": SAVE_AS_PAGE }), frames(2), json!({ "press": NAME }), frames(1), select_all, json!({ "text": "Tall" }), frames(1), json!({ "press": SAVE }), frames(2), json!("settle"), frames(1), json!({ "snapshot": run.path("saved.json") })],
        vec![json!({ "press": probe["app"]["page"]["label"].as_str().unwrap() }), frames(2), json!("settle"), frames(1)],
    ]);
    let end = run.play(steps, &[]);
    let editing = run.snapshot("editing.json");
    assert_eq!(editing["app"]["page"]["state"], "editing");
    let moved = run.snapshot("moved.json");
    let cell = |snapshot: &Value| entry(snapshot, placement)["cell"].clone();
    assert_eq!(cell(&moved)["x"].as_u64().unwrap() + 1, cell(&probe)["x"].as_u64().unwrap(), "moved one cell left");
    assert_eq!(cell(&moved)["h"].as_u64().unwrap(), cell(&probe)["h"].as_u64().unwrap() + 1, "one cell taller");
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
    use app_shell::arrange::*;
    let run = Run::new("popover");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording)]), &[]);
    let placement = probe["app"]["page"]["widgets"][0]["placement"].as_u64().unwrap();
    let title = widget(&probe, placement)["name"].as_str().unwrap().to_owned();
    let open = app(json!({ "Frames": { "Open": [placement, "Settings"] } }));
    let steps = script([
        opened(&recording),
        vec![open, frames(2), json!({ "snapshot": run.path("open.json") }), json!({ "shot": run.path("popover.png") })],
        vec![json!({ "press": TITLE }), frames(1), json!({ "text": "Mine" }), json!({ "key": { "name": "Enter" } }), frames(2), json!("settle"), frames(1), json!({ "snapshot": run.path("titled.json") })],
        vec![json!({ "press": RESET_WIDGET }), frames(2), json!({ "snapshot": run.path("reset.json") }), json!({ "press": UNDO }), frames(2), json!("settle"), frames(1)],
    ]);
    let end = run.play(steps, &[]);
    let open = run.snapshot("open.json");
    assert_eq!(entry(&open, placement)["popover"], "Settings");
    assert!(find(&open, &format!("{title} · Widget settings")).is_some(), "the popover is drawn");
    let titled = run.snapshot("titled.json");
    assert_eq!(entry(&titled, placement)["title"], "Mine");
    let reset = run.snapshot("reset.json");
    assert!(entry(&reset, placement)["undo_seconds"].as_f64().unwrap() > 5.0, "{:#}", entry(&reset, placement));
    assert_eq!(entry(&reset, placement)["title"], Value::Null, "the reset took the default title");
    assert!(find(&reset, UNDO).is_some(), "the toast offers its undo");
    assert_eq!(entry(&end, placement)["title"], "Mine", "Undo restored it");
}

#[test]
fn a_view_changes_through_the_popover() {
    let run = Run::new("view");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let catalogue = app_shell::catalogue::build();
    let (current, other) = (fixture::entry(&catalogue, 0), fixture::entry(&catalogue, 1));
    assert_eq!(current.view.kind, other.view.kind, "the fixture's first two views are views of one widget");
    let label = app_shell::catalogue::view_label(app_shell::catalogue::find(&other.view).unwrap());
    let placement = 1;
    let probe = run.play(script([opened(&recording)]), &[]);
    assert_eq!(entry(&probe, placement)["view"], current.view.view.as_str(), "{:#}", entry(&probe, placement));
    let steps = script([opened(&recording), vec![app(json!({ "Frames": { "Open": [placement, "View"] } })), frames(2), json!({ "press": label }), frames(2), json!("settle"), frames(2)]]);
    let end = run.play(steps, &[]);
    assert_eq!(entry(&end, placement)["view"], other.view.view.as_str(), "{:#}", entry(&end, placement));
}

#[test]
fn a_flip_away_and_back_through_the_popover_keeps_the_first_views_own_option() {
    let run = Run::new("view-kept");
    let recording = run.recording("campaign");
    let (race, lines, placement) = (2, 0, 3);
    let mut document = fixture::document();
    document.pages[0].layouts[0].placements[race].options.insert("byType".into(), app_state::layout::OptionValue::Toggle(true));
    pages_file(&run, &document);
    let catalogue = app_shell::catalogue::build();
    let label = |at: usize| app_shell::catalogue::view_label(app_shell::catalogue::find(&fixture::entry(&catalogue, at).view).unwrap());
    assert!(fixture::entry(&catalogue, lines).options.iter().all(|option| option.name != "byType"), "the other view does not offer the option");
    let flip = |at: usize| vec![app(json!({ "Frames": { "Open": [placement, "View"] } })), frames(2), json!({ "press": label(at) }), frames(2), json!("settle"), frames(2)];
    let end = run.play(script([opened(&recording), flip(lines), flip(race)]), &[]);
    assert_eq!(entry(&end, placement as u64)["view"], "race", "{:#}", entry(&end, placement as u64));
    let saved = written_pages(&run)["pages"][0]["layouts"][0]["placements"].as_array().unwrap().iter().find(|held| held["id"] == placement).cloned().unwrap();
    assert_eq!(saved["options"]["byType"], json!({ "Toggle": true }), "the race view's own option came back after the flip: {saved:#}");
}

#[test]
fn the_catalogue_lists_one_card_per_widget_grouped_and_searchable_and_adds_the_chosen_view() {
    use app_shell::add_widgets::{ADD_TO_PAGE, NOT_IN_RECORDING, cards, view_label};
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
        vec![json!({ "press": FIND_VIEW }), frames(1), json!({ "text": card.title }), frames(2), json!({ "snapshot": run.path("found.json") })],
        choose,
        vec![json!({ "press": ADD_TO_PAGE }), frames(2), json!({ "snapshot": run.path("added.json") }), json!({ "press": CLOSE_PICKER }), frames(2)],
    ]);
    let end = run.play(steps, &[]);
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
    assert!(listed(&found) < listed(&all) && find(&found, card.title).is_some(), "the search narrows the list and keeps the match");
    let added = run.snapshot("added.json");
    assert!(find(&added, CLOSE_PICKER).is_some(), "adding keeps the catalogue open");
    let before = all["app"]["page"]["widgets"].as_array().unwrap().len();
    assert_eq!(end["app"]["page"]["widgets"].as_array().unwrap().len(), before + 1, "the chosen view was added");
    let picked = |snapshot: &Value| snapshot["app"]["page"]["widgets"].as_array().unwrap().iter().filter(|w| w["kind"] == pick.view.kind.as_str() && w["view"] == pick.view.view.as_str()).count();
    assert_eq!(picked(&end), picked(&all) + 1, "the chosen view is the one added");
}

fn switch_of<'a>(snapshot: &'a Value, placement: u64, label: &str) -> Vec<(&'a str, bool, [f64; 4])> {
    let nodes = widget(snapshot, placement)["semantics"].as_array().unwrap();
    let Some(group) = nodes.iter().position(|node| node["role"] == "Group" && node["name"] == label) else { return Vec::new() };
    nodes[group + 1..]
        .iter()
        .take_while(|node| node["role"] == "Button" && node["name"].as_str().is_some_and(|name| !name.contains(':')))
        .map(|node| {
            let shown: Vec<f64> = node["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
            (node["name"].as_str().unwrap(), node["value"] == "selected", [shown[0], shown[1], shown[2], shown[3]])
        })
        .collect()
}

#[test]
fn a_view_added_by_its_own_picker_entry_shows_the_switch_and_flips_with_it() {
    use app_shell::arrange::*;
    let mut document = fixture::document();
    document.pages[0].layouts[0].placements.truncate(1);
    let fresh_run = |name: &str| {
        let run = Run::new(name);
        let recording = run.recording("campaign");
        prepared_cache(&run, &recording);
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
    let labels: Vec<String> = app_shell::arrange::own_views(&segmented.view.kind).into_iter().map(|(_, label, _)| label).collect();
    let current = app_shell::catalogue::view_label(app_shell::catalogue::find(&segmented.view).unwrap());
    let other = labels.iter().find(|label| *label != current).unwrap().clone();
    let select_all = json!({ "key": { "name": "A", "ctrl": true } });
    let add = |entry: &app_state::layout::ViewEntry| {
        let mut steps = vec![json!({ "press": FIND_VIEW }), frames(1), select_all.clone(), json!({ "text": entry.title }), frames(2), json!({ "press": entry.title }), frames(1)];
        if app_shell::catalogue::kin(&entry.view.kind).len() > 1 {
            steps.extend([json!({ "press": app_shell::add_widgets::view_label(entry) }), frames(1)]);
        }
        steps.extend([json!({ "press": app_shell::add_widgets::ADD_TO_PAGE }), frames(2)]);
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
    assert!(notices(&added).iter().all(|text| !text.starts_with(app_shell::chrome::PREPARING)), "both runs draw the page without the preparing notice, so the switch is where it was measured: {:?}", notices(&added));
    let fresh: Vec<u64> = added["app"]["page"]["widgets"].as_array().unwrap().iter().map(|w| w["placement"].as_u64().unwrap()).filter(|id| !before.contains(id)).collect();
    assert_eq!(fresh.len(), 2, "both views were added: {:#}", added["app"]["page"]["widgets"]);
    let on = |id: &&u64, wanted: &app_state::layout::ViewEntry| entry(&added, **id)["kind"] == wanted.view.kind.as_str() && entry(&added, **id)["view"] == wanted.view.view.as_str();
    let tile = *fresh.iter().find(|id| on(id, segmented)).expect("the tile sits on the view its entry named");
    let lone = *fresh.iter().find(|id| on(id, single)).expect("the single-view tile was added");
    let label = format!("{} view", widget(&added, tile)["title"].as_str().unwrap());
    let drawn = switch_of(&added, tile, &label);
    assert_eq!(drawn.iter().map(|(name, ..)| (*name).to_owned()).collect::<Vec<_>>(), labels, "the switch names each of the widget's views by its own label: {:#}", widget(&added, tile)["semantics"]);
    assert_eq!(drawn.iter().filter(|(_, selected, _)| *selected).map(|(name, ..)| *name).collect::<Vec<_>>(), [current], "the added view is the selected one");
    let lone_title = widget(&added, lone)["title"].as_str().unwrap().to_owned();
    assert!(widget(&added, lone)["semantics"].as_array().unwrap().iter().all(|node| !node["name"].as_str().unwrap_or("").starts_with(&format!("{lone_title} view"))), "a single-view tile draws no switch: {:#}", widget(&added, lone)["semantics"]);
    let menu = format!("{} view: ", widget(&added, 1)["title"].as_str().unwrap());
    assert!(widget(&added, 1)["semantics"].as_array().unwrap().iter().any(|node| node["role"] == "Button" && node["name"].as_str().is_some_and(|name| name.starts_with(&menu))), "a widget with four views shows one trigger named for its current view: {:#}", widget(&added, 1)["semantics"]);
    let (_, _, at) = *drawn.iter().find(|(name, ..)| *name == other).unwrap();
    let (again, recording) = fresh_run("view-switch-again");
    let mut clicked = steps(&recording);
    clicked.push(vec![json!({ "click": { "x": (at[0] + at[2]) / 2.0, "y": (at[1] + at[3]) / 2.0 } }), frames(2), json!("settle"), frames(2), json!("settle"), frames(2)]);
    let flipped = again.play(script(clicked), &[]);
    let other_view = app_shell::arrange::own_views(&segmented.view.kind).into_iter().find(|(_, label, _)| *label == other).unwrap().0;
    assert_eq!(entry(&flipped, tile)["view"], other_view.view.as_str(), "the switch changed the tile's view: {:#}", entry(&flipped, tile));
    assert_eq!(switch_of(&flipped, tile, &label).iter().filter(|(_, selected, _)| *selected).map(|(name, ..)| *name).collect::<Vec<_>>(), [other.as_str()], "and the switch shows the other view selected");
}

#[test]
fn the_chrome_is_keyboard_operable_with_every_control_named_and_focus_visible() {
    use app_shell::arrange::*;
    let run = Run::new("keyboard");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let tabs = 40;
    let mut steps = vec![opened(&recording)];
    for at in 0..tabs {
        steps.push(vec![json!({ "key": { "name": "Tab" } }), frames(1), json!({ "snapshot": run.path(&format!("tab{at}.json")) })]);
    }
    let end = run.play(script(steps), &[]);
    for node in end["accessibility"].as_array().unwrap() {
        if ["Button", "TextInput", "CheckBox", "Slider", "ComboBox", "Tab"].contains(&node["role"].as_str().unwrap()) {
            assert!(node["label"].as_str().is_some_and(|l| !l.is_empty()) || node["value"].as_str().is_some_and(|v| !v.is_empty()), "every control has a name: {node:#}");
        }
    }
    let focused: Vec<Option<String>> = (0..tabs)
        .map(|at| run.snapshot(&format!("tab{at}.json"))["accessibility"].as_array().unwrap().iter().find(|n| n["focused"] == true).and_then(|n| n["label"].as_str().map(str::to_owned)))
        .collect();
    assert!(focused.iter().filter(|l| l.is_some()).count() > tabs / 2, "Tab moves the focus through named controls: {focused:?}");
    let at = focused.iter().position(|l| l.as_deref() == Some(EDIT)).unwrap_or_else(|| panic!("Tab reaches {EDIT}: {focused:?}"));
    let mut steps = vec![opened(&recording)];
    steps.extend((0..=at).map(|_| vec![json!({ "key": { "name": "Tab" } }), frames(1)]));
    steps.push(vec![json!({ "shot": run.path("focus.png") }), json!({ "key": { "name": "Space" } }), frames(2)]);
    let end = run.play(script(steps), &[]);
    assert_eq!(end["app"]["page"]["state"], "editing", "Space on the focused {EDIT} enters edit mode");
}

#[test]
fn without_a_game_folder_every_flag_is_a_named_placeholder_the_renderer_knows() {
    let run = Run::new("flags");
    let recording = run.recording("campaign");
    fixture::install(&run);
    run.baked(&recording);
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
    let run = Run::new("persist");
    let mut first = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    first["appearance"]["scheme"] = json!("Light");
    let mut last = first.clone();
    last["appearance"]["contrast"] = json!(80.0);
    let end = run.play(script([vec![frames(1), app(json!({ "Settings": first })), app(json!({ "Settings": last }))]]), &[]);
    let written: Value = serde_json::from_slice(&std::fs::read(config(&run).join("settings.json")).unwrap()).unwrap();
    assert_eq!(written["document"]["appearance"]["contrast"], 80.0, "the last change reached the disk");
    assert_eq!(written["document"]["appearance"]["scheme"], end["app"]["settings"]["appearance"]["scheme"], "the file equals the app's settings");
    assert_eq!(end["app"]["settings"]["appearance"]["contrast"], 80.0);
    assert_eq!(end["app"]["awaiting"], json!([]), "nothing is awaited at the end");
}

#[test]
fn equal_size_and_mtime_keep_campaign_notes_separate() {
    let run = Run::new("identity");
    let (first, second) = (run.dir.join("first.battleplan"), run.dir.join("second.battleplan"));
    synthetic_of(&first, b"campaign-alpha");
    let length = |path: &Path| std::fs::metadata(path).unwrap().len();
    let matched = (0..64).map(|n| format!("campaign-{n:05}")).find(|id| {
        synthetic_of(&second, id.as_bytes());
        length(&second) == length(&first)
    });
    assert!(matched.is_some_and(|id| id.len() == "campaign-alpha".len()), "an id of the same length gives a file of the same length: {} bytes", length(&first));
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
    dashboard_base::test_fixtures::bakeable_native_loads(&path, campaign, sessions);
    path.to_string_lossy().into_owned()
}

fn settled(name: String) -> Vec<Value> {
    vec![frames(1), json!("settle"), frames(1), json!("settle"), frames(1), json!({ "snapshot": name })]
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
    other.label = "Second".into();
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
        steps.push(settled(run.path(&format!("alone-{hour}.json"))));
    }
    run.play(script(steps), &[]);
    hours.iter().map(|hour| run.snapshot(&format!("alone-{hour}.json"))).collect()
}

#[test]
fn a_widget_reads_a_second_campaign_at_the_same_date_on_one_clock_and_each_recording_keeps_one_reader() {
    let run = Run::new("compared");
    let first = native_recording(&run, "first");
    let second = native_sessions(&run, "second", SECOND, &[(24..60, 0), (70..96, 1)]);
    let reference = alone(&run, &second, &[30, 65, 80]);
    pages_file(&run, &compared_document(app_state::compare::Alignment::Calendar));
    let steps = script([
        opened(&first),
        vec![app(json!({ "Load": second }))],
        settled(run.path("start.json")),
        vec![seek(30)],
        settled(run.path("thirty.json")),
        vec![seek(65)],
        settled(run.path("gap.json")),
        vec![seek(80)],
        settled(run.path("eighty.json")),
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
    assert_eq!((at_start["campaign"].as_u64(), at_start["body"].as_str(), at_start["reason"].as_str()), (Some(1), Some("unavailable"), Some(widget_core::missing::DASH)), "before the second recording began its widget shows a dash: {at_start:#}");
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
    assert_eq!((beyond["body"].as_str(), beyond["reason"].as_str()), (Some("unavailable"), Some(widget_core::missing::DASH)), "after the shown recording ended its own widgets show a dash: {beyond:#}");
    let held: Vec<&Value> = thirty["resources"]["recordingMemory"].as_array().unwrap().iter().filter(|memory| memory["role"] == 1).collect();
    let [memory] = held[..] else { panic!("the second recording's reader reports what it holds: {:#}", thirty["resources"]["recordingMemory"]) };
    let n = |key: &str| memory[key].as_u64().unwrap();
    assert_eq!((n("cacheCap"), n("materialisedCap")), (48 << 20, 31 << 20), "the second reader is held to the assigned caps");
    assert!(n("cache") <= n("cacheCap") && n("materialised") <= n("materialisedCap"), "{memory:#}");
    let bound = n("directory") + n("cacheCap") + n("materialisedCap") + n("lexicons") + n("facts") + n("marks");
    assert!(bound <= 132_000_000, "a second campaign holds at most about 132 MB: {bound} ({memory:#})");
    let page = run.snapshot("page.json");
    assert_eq!(page["resources"]["dashboardParts"], json!([{ "role": 1, "sources": 1 }]), "the second page's widget reads the second campaign through its own part");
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
fn a_stored_layout_with_anchors_aligns_the_second_campaign_at_its_anchor() {
    use std::collections::BTreeMap;
    use app_state::session::Role;
    let run = Run::new("anchored");
    let first = native_recording(&run, "first");
    let second = native_sessions(&run, "second", SECOND, &[(24..96, 0)]);
    let reference = alone(&run, &second, &[24, 30]);
    pages_file(&run, &compared_document(app_state::compare::Alignment::Anchors(BTreeMap::from([(Role(0), 0), (Role(1), 0)]))));
    let steps = script([opened(&first), vec![app(json!({ "Load": second }))], settled(run.path("anchored.json")), vec![seek(6)], settled(run.path("six.json"))]);
    run.play(steps, &[]);
    let anchored = run.snapshot("anchored.json");
    assert_eq!(extent(&anchored), (0, 71), "the second campaign sits on the clock from its anchor");
    assert_eq!(widget(&anchored, COMPARED)["body"], "picture");
    assert_eq!(values(&anchored, COMPARED), values(&reference[0], COMPARED), "at the first campaign's start the second is read at its own start");
    assert_eq!(values(&run.snapshot("six.json"), COMPARED), values(&reference[1], COMPARED), "six hours later both have moved six hours");
}

#[test]
fn the_campaign_chooser_assigns_an_open_campaign_and_opens_a_library_recording_without_showing_it() {
    use app_shell::popovers::{DEFAULT_CAMPAIGN, campaign_control};
    let run = Run::new("chooser");
    let folder = run.dir.join("library");
    std::fs::create_dir_all(&folder).unwrap();
    let first = folder.join("first.battleplan");
    dashboard_base::test_fixtures::bakeable_native_recording(&first, dashboard_core::test_fixtures::CAMPAIGN, 48);
    dashboard_base::test_fixtures::bakeable_native_loads(&folder.join("second.battleplan"), SECOND, &[(0..96, 0)]);
    fixture::install(&run);
    let lib = folder.to_string_lossy().into_owned();
    let open = app(json!({ "Frames": { "Open": [COMPARED, "Settings"] } }));
    let choose = |label: &str, then: &str| vec![open.clone(), frames(2), json!({ "press": campaign_control(DEFAULT_CAMPAIGN) }), frames(2), json!({ "snapshot": run.path(&format!("{then}-menu.json")) }), json!({ "press": label }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path(&format!("{then}.json")) })];
    let steps = script([opened(&first.to_string_lossy()), choose("second", "library")]);
    run.play(steps, &["--library", &lib]);
    let menu = run.snapshot("library-menu.json");
    assert!(find(&menu, DEFAULT_CAMPAIGN).is_some(), "the chooser lists the default campaign: {:?}", labels(&menu));
    assert!(find(&menu, "second").is_some(), "and the library's recordings that are not open");
    let chosen = run.snapshot("library.json");
    assert_eq!(chosen["app"]["campaigns"].as_array().unwrap().len(), 2, "choosing a library recording opens it");
    assert_eq!(chosen["app"]["shown"]["role"], 0, "without showing it");
    assert_eq!(widget(&chosen, COMPARED)["campaign"], 1, "and the widget reads it: {:#}", widget(&chosen, COMPARED));
    assert_eq!(chosen["resources"]["recordingReaders"], 2);
}

fn alive(pid: u64) -> bool {
    if cfg!(windows) {
        let out = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
    } else {
        Path::new(&format!("/proc/{pid}")).exists()
    }
}

#[cfg(windows)]
fn lingering_baker(run: &Run) -> PathBuf {
    let path = run.dir.join("baker.cmd");
    std::fs::write(&path, "@ping -n 30 127.0.0.1 >nul
").unwrap();
    path
}

#[cfg(unix)]
fn lingering_baker(run: &Run) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = run.dir.join("baker.sh");
    std::fs::write(&path, "#!/bin/sh
sleep 30
").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn closing_while_a_bake_runs_leaves_no_child_alive() {
    let run = Run::new("reap");
    let recording = run.recording("campaign");
    let baker = lingering_baker(&run);
    let steps = script([vec![app(json!({ "Load": recording })), json!("settle"), frames(1), app(json!({ "Go": "Analytics" })), frames(1), json!("settle"), frames(1), json!({ "snapshot": run.path("baking.json") }), app(json!({ "Leave": "Close" }))]]);
    let end = run.play(steps, &["--baker", baker.to_str().unwrap()]);
    let baking = run.snapshot("baking.json");
    let pids: Vec<u64> = baking["bakes"].as_array().unwrap().iter().filter_map(|bake| bake["bake"]["pid"].as_u64()).collect();
    assert!(!pids.is_empty(), "the bake was started: {:#}", baking["bakes"]);
    for pid in pids {
        assert!(!alive(pid), "the bake child {pid} does not outlive the app");
    }
    assert_eq!(end["bakes"], json!([]), "the app holds no child when it has left: {:#}", end["bakes"]);
    assert_eq!(end["app"]["leaving"]["state"], "going", "it left once its child was gone: {:#}", end["app"]["leaving"]);
}

const GONE_WITHIN_MS: u32 = 20_000;
const SAID_WITHIN: std::time::Duration = std::time::Duration::from_secs(300);

#[cfg(windows)]
fn signalling_baker(run: &Run) -> (PathBuf, std::sync::mpsc::Receiver<u32>) {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_INBOUND;
    use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT};
    let name = format!(r"\\.\pipe\battleplan-bake-test-{}", std::process::id());
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the name is a NUL-terminated wide string that outlives the call; no security attributes are passed.
    let pipe = unsafe { CreateNamedPipeW(wide.as_ptr(), PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, 1, 0, 4096, 0, std::ptr::null()) };
    assert_ne!(pipe, INVALID_HANDLE_VALUE, "the test pipe is made: {}", std::io::Error::last_os_error());
    let pipe = pipe as usize;
    let (tell, said) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let handle = pipe as windows_sys::Win32::Foundation::HANDLE;
        let mut pid = 0u32;
        // SAFETY: the pipe handle is open and owned by this thread until it is wrapped below; the pointer is to a local.
        let connected = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) != 0 && GetNamedPipeClientProcessId(handle, &raw mut pid) != 0 };
        // SAFETY: the handle is open and nothing else closes it.
        let mut file = unsafe { std::fs::File::from_raw_handle(handle.cast()) };
        let mut line = String::new();
        let _ = std::io::Read::read_to_string(&mut file, &mut line);
        if connected {
            let _ = tell.send(pid);
        }
    });
    let path = run.dir.join("signalling-baker.cmd");
    std::fs::write(&path, format!("@echo started>{name}\r\n@ping -n 600 127.0.0.1 >nul\r\n")).unwrap();
    (path, said)
}

#[cfg(windows)]
fn gone_within(pid: u32, millis: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    // SAFETY: opening a process by id takes no pointers; a null result means no such process.
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if process.is_null() {
        return true;
    }
    // SAFETY: the handle was just opened with the right to wait on it, and is closed once.
    unsafe {
        let waited = WaitForSingleObject(process, millis);
        CloseHandle(process);
        waited == WAIT_OBJECT_0
    }
}

#[cfg(target_os = "linux")]
fn signalling_baker(run: &Run) -> (PathBuf, std::sync::mpsc::Receiver<u32>) {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    let fifo = run.dir.join("said");
    let name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
    // SAFETY: the name is a NUL-terminated path that outlives the call.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "the test fifo is made");
    let (tell, said) = std::sync::mpsc::channel();
    let reading = fifo.clone();
    std::thread::spawn(move || {
        if let Ok(text) = std::fs::read_to_string(&reading) {
            if let Ok(pid) = text.trim().parse::<u32>() {
                let _ = tell.send(pid);
            }
        }
    });
    let path = run.dir.join("signalling-baker.sh");
    std::fs::write(&path, format!("#!/bin/sh\necho $$ > '{}'\nexec sleep 600\n", fifo.display())).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    (path, said)
}

#[cfg(target_os = "linux")]
fn gone_within(pid: u32, millis: u32) -> bool {
    // SAFETY: pidfd_open takes an id and flags; a negative result is checked.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) } as libc::c_int;
    if fd < 0 {
        return std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
    }
    let mut poll = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    // SAFETY: one valid pollfd for an open descriptor, which is closed once afterwards.
    unsafe {
        let ready = libc::poll(&raw mut poll, 1, millis as libc::c_int);
        libc::close(fd);
        ready == 1
    }
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn terminating_the_shell_ends_its_bake() {
    let run = Run::new("terminate");
    let recording = run.recording("campaign");
    let (baker, said) = signalling_baker(&run);
    let steps = script([opened(&recording), vec![json!({ "until": { "label": "a label no screen shows", "frames": 100_000_000 } })]]);
    let script_path = run.dir.join("script.json");
    std::fs::write(&script_path, serde_json::to_vec(&steps).unwrap()).unwrap();
    let elsewhere = run.dir.join("elsewhere");
    let mut command = Command::new(battleplan());
    command.arg("--headless").arg("--data").arg(run.data()).arg("--script").arg(&script_path).arg("--size").arg("1280x800").arg("--baker").arg(&baker);
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
        command.env(name, &elsewhere);
    }
    let mut app = command.spawn().unwrap();
    let pid = match said.recv_timeout(SAID_WITHIN) {
        Ok(pid) => pid,
        Err(_) => {
            let _ = app.kill();
            let _ = app.wait();
            panic!("the bake child never said it started");
        }
    };
    assert!(app.try_wait().unwrap().is_none(), "the app is still running when it is ended");
    assert!(!gone_within(pid, 0), "the bake child {pid} runs while the app does");
    app.kill().unwrap();
    app.wait().unwrap();
    assert!(gone_within(pid, GONE_WITHIN_MS), "the bake child {pid} ended with the app that was terminated");
}

#[test]
fn a_run_whose_last_turns_have_no_surface_ends_cleanly() {
    let run = Run::new("undrawn-end");
    let out = run.attempt(script([vec![frames(2), json!({ "draw": false }), json!({ "press": "Settings" }), frames(3)]]), &run.dir.join("end.json"), &[]);
    assert!(out.status.success(), "a shell that ends after turns it could not draw still exits cleanly: {}", String::from_utf8_lossy(&out.stderr));
    assert!(run.snapshot("end.json")["app"]["location"].to_string().contains("Settings"), "and the undrawn turns still took the press");
}

#[test]
fn surface_timeout_preserves_scrub_release() {
    let run = Run::new("timeout");
    let recording = run.recording("campaign");
    let probe = run.play(script([opened(&recording)]), &[]);
    let slider = probe["accessibility"].as_array().unwrap().iter().find(|n| n["role"] == "Slider" && n["label"] == app_shell::chrome::TIMELINE).expect("the timeline slider")["bounds"].clone();
    let b: Vec<f64> = slider.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let (from, to, y) = (b[0] + (b[2] - b[0]) * 0.2, b[0] + (b[2] - b[0]) * 0.6, (b[1] + b[3]) / 2.0);
    let steps = script([opened(&recording), vec![
        json!({ "down": { "x": from, "y": y } }), frames(1),
        json!({ "down": { "x": to, "y": y } }), frames(1),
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
    let run = Run::new("gutter-press");
    let recording = run.recording("campaign");
    prepared_cache(&run, &recording);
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
fn reopening_an_incomplete_campaign_restarts_its_bake() {
    let run = Run::new("rebake-reopen");
    let recording = run.recording("campaign");
    let baker = lingering_baker(&run);
    let open = vec![app(json!({ "Load": recording })), json!("settle"), frames(1), app(json!({ "Go": "Analytics" })), frames(1), json!("settle"), frames(2), json!("settle"), frames(2)];
    let steps = script([open.clone(), vec![json!({ "snapshot": run.path("first.json") }), app(json!({ "Campaign": [0, "Close"] })), frames(1), json!("settle"), frames(1)], open]);
    let end = run.play(steps, &["--baker", baker.to_str().unwrap()]);
    let running = |snapshot: &Value| snapshot["bakes"].as_array().unwrap().iter().filter(|bake| bake["bake"]["state"] == "running").filter_map(|bake| bake["bake"]["pid"].as_u64()).collect::<Vec<_>>();
    let first = running(&run.snapshot("first.json"));
    assert_eq!(first.len(), 1, "the first open bakes: {:#}", run.snapshot("first.json")["bakes"]);
    let again = running(&end);
    assert_eq!(again.len(), 1, "reopening the incomplete campaign bakes again: {:#}", end["bakes"]);
    assert_ne!(again, first, "with a new child, not the stopped one's record: {:#}", end["bakes"]);
}

#[test]
fn widget_release_reaches_the_placement_that_received_the_press() {
    let run = Run::new("capture");
    let recording = run.recording("campaign");
    prepared_cache(&run, &recording);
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
    let run = Run::new("settings-idle");
    let recording = run.recording("campaign");
    let (first, _) = extent(&run.play(script([opened(&recording)]), &[]));
    let steps = script([opened(&recording), vec![
        app(json!({ "Playback": { "Seek": first + 30 } })), frames(1),
        app(json!({ "Go": { "Settings": "Folders" } })), frames(1), json!("settle"), frames(5),
        json!({ "snapshot": run.path("settled.json") }), frames(30),
    ]]);
    let end = run.play(steps, &[]);
    let settled = run.snapshot("settled.json");
    assert_eq!(end["frames"]["drawn"], settled["frames"]["drawn"], "the settings page settles: {:#}", end["frames"]);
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
            11 => vec![json!({ "resize": [900 + random.below(800), 600 + random.below(400)] })],
            12 => vec![json!({ "fail-jobs": 1 + random.below(2) })],
            13 => vec![json!({ "scramble": random.next() })],
            14 => vec![app(json!({ "Files": { "Start": { "ImportTheme": { "from": files.join("missing-theme.json") } } } }))],
            15 => {
                let (x, y) = (200 + random.below(900), 150 + random.below(500));
                vec![json!({ "down": { "x": x, "y": y } }), frames(1), json!({ "down": { "x": x + 40, "y": y, "button": "secondary" } }), frames(1), json!({ "up": { "x": x + 40, "y": y, "button": "secondary" } }), json!({ "up": { "x": x + 80, "y": y } })]
            }
            16 => if random.below(2) == 0 { vec![json!("device-lost")] } else { vec![json!("hide"), frames(2), json!("unhide")] },
            17 => vec![json!("hold-pool"), app(json!({ "Files": { "Start": { "ExportTheme": { "theme": { "id": "theme-p", "name": "P", "dark": {}, "light": {} }, "to": files.join("export.json") } } } })), frames(1), app(json!({ "Files": "Cancel" })), json!("release-pool")],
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
    let run = Run::new("property");
    fixture::install(&run);
    let folder = run.dir.join("library");
    std::fs::create_dir_all(&folder).unwrap();
    let (a, b) = (folder.join("a.battleplan"), folder.join("b.battleplan"));
    synthetic_of(&a, b"campaign-alpha");
    synthetic_of(&b, b"campaign-bravo");
    let recordings = [a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned()];
    for seed in [3_u64, 17, 2024, 77_777, 5, 99, 4_242, 123_456] {
        let mut steps = user_sequence(seed, &recordings, &run.dir, 40);
        steps.push(frames(30));
        steps.push(json!("settle"));
        steps.push(json!({ "snapshot": run.path("settled.json") }));
        steps.push(frames(30));
        let out = run.attempt(Value::Array(steps), &run.dir.join("end.json"), &["--library", folder.to_str().unwrap()]);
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
        for bake in end["bakes"].as_array().unwrap() {
            if let Some(pid) = bake["bake"]["pid"].as_u64() {
                assert!(!alive(pid), "seed {seed}: no bake child {pid} is alive");
            }
        }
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
fn a_widget_drags_to_a_cell_and_resizes_by_its_corner_with_one_change_each_and_escape_cancels() {
    use app_shell::arrange::*;
    let run = Run::new("drag");
    let recording = run.recording("campaign");
    fixture::install(&run);
    prepared(&run, &recording);
    let probe = run.play(script([opened(&recording), vec![json!({ "press": EDIT }), frames(3)]]), &[]);
    let widget = probe["dashboard"]["widgets"].as_array().unwrap()[0].clone();
    let placement = widget["placement"].as_u64().unwrap();
    let title = widget["name"].as_str().unwrap().to_owned();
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
        }
        steps.extend([json!({ "up": { "x": to.0, "y": to.1 } }), frames(2)]);
        steps
    };
    let cell = |snapshot: &Value| entry(snapshot, placement)["cell"].clone();
    let sent = |snapshot: &Value| snapshot["pagesSent"].as_array().unwrap().iter().filter(|e| e.as_str().unwrap().starts_with("Move") || e.as_str().unwrap().starts_with("Resize")).count();
    let edit = vec![opened(&recording), vec![json!({ "press": EDIT }), frames(3)]];
    let cancelled = run.play(script(edit.clone().into_iter().chain([drag((bx, by), (bx + across, by), true)])), &[]);
    assert_eq!(sent(&cancelled), 0, "Escape cancels the drag and nothing is sent: {:#}", cancelled["pagesSent"]);
    assert_eq!(cell(&cancelled), cell(&probe));
    let moved = run.play(script(edit.clone().into_iter().chain([drag((bx, by), (bx + across, by), false), vec![json!({ "shot": run.path("dropped.png") })]])), &[]);
    assert_eq!(sent(&moved), 1, "a drop sends one change, not one per cell crossed: {:#}", moved["pagesSent"]);
    assert!(cell(&moved)["x"].as_u64().unwrap() > cell(&probe)["x"].as_u64().unwrap(), "the widget moved right: {} then {}", cell(&probe), cell(&moved));
    let resized = run.play(script(edit.into_iter().chain([drag((cx, cy), (cx + across / 2.0, cy + across / 2.0), false)])), &[]);
    assert_eq!(sent(&resized), 1, "{:#}", resized["pagesSent"]);
    let (before, after) = (cell(&probe), cell(&resized));
    assert!(after["w"].as_u64().unwrap() > before["w"].as_u64().unwrap() && after["h"].as_u64().unwrap() > before["h"].as_u64().unwrap(), "the corner made it wider and taller: {before} then {after}");
}

#[test]
fn a_title_typed_in_the_popover_over_several_frames_takes() {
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
    use app_shell::arrange::*;
    let run = Run::new("edit-nav");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording)]), &[]);
    let title = probe["dashboard"]["widgets"][0]["name"].as_str().unwrap().to_owned();
    let cancel = vec![json!({ "down-on": format!("{MOVE} “{title}”") }), frames(1), json!({ "move-by": { "dx": 120.0, "dy": 40.0 } }), frames(1), json!({ "move-by": { "dx": 120.0, "dy": 40.0 } }), frames(1), json!({ "key": { "name": "Escape" } }), frames(1), json!("up-here"), frames(2)];
    let steps = script([opened(&recording), vec![json!({ "press": EDIT }), frames(3)], cancel, vec![json!({ "press": "Settings" }), frames(2), json!({ "press": "Appearance" }), frames(2), json!({ "press": "Light" }), frames(2)]]);
    let end = run.play(steps, &[]);
    assert_eq!(end["app"]["location"], json!({ "Settings": "Appearance" }), "{:?}", notices(&end));
    assert_eq!(end["app"]["settings"]["appearance"]["scheme"], "Light");
}

fn rect(node: &Value) -> Option<[f64; 4]> {
    let b = node["bounds"].as_array()?;
    Some([b[0].as_f64()?, b[1].as_f64()?, b[2].as_f64()?, b[3].as_f64()?])
}

fn overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

#[test]
fn notices_cover_no_widget_and_no_control() {
    let run = Run::new("notices-place");
    let recording = run.recording("campaign");
    std::fs::write(config(&run).join("pages.json"), br#"{"version":99,"document":{}}"#).unwrap();
    std::fs::create_dir_all(config(&run).join("settings.json")).unwrap();
    let missing = run.dir.join("no-baker.exe");
    let steps = script([vec![frames(1), light(), frames(1), json!("settle"), frames(1)], opened(&recording), vec![frames(5), json!({ "shot": run.path("notices.png") })]]);
    let end = play_failing_save(&run, steps, &["--baker", missing.to_str().unwrap()]);
    let texts = notices(&end);
    assert!(texts.len() + usize::from(end["app"]["writes"]["settings"]["state"] == "failed") >= 3, "three notices are shown: {texts:?}");
    let tree = end["accessibility"].as_array().unwrap();
    let said = |n: &Value| n["label"].as_str().filter(|l| !l.is_empty()).or(n["value"].as_str()).unwrap_or("").to_owned();
    let strip: Vec<[f64; 4]> = tree.iter().filter(|n| { let l = said(n); texts.contains(&l) || l.starts_with("Couldn’t save") }).filter_map(rect).collect();
    assert!(!strip.is_empty(), "the notices are on screen: {texts:?} {:?}", tree.iter().filter(|n| rect(n).is_some_and(|r| r[1] < 200.0)).map(|n| (n["role"].as_str().unwrap_or(""), n["label"].as_str().unwrap_or(""))).collect::<Vec<_>>());
    let owned = |label: &str| label == app_shell::chrome::DISMISS || label == app_shell::chrome::TRY_AGAIN || label.ends_with(app_shell::chrome::NOTICES_MORE);
    let frames: Vec<[f64; 4]> = end["dashboard"]["widgets"].as_array().unwrap().iter().filter(|w| w["hidden"] == false).map(|w| {
        let r: Vec<f64> = w["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        [r[0], r[1], r[2], r[3]]
    }).collect();
    assert!(!frames.is_empty());
    let controls: Vec<[f64; 4]> = tree.iter().filter(|n| ["Button", "TextInput", "Slider", "ComboBox"].contains(&n["role"].as_str().unwrap()) && !n["label"].as_str().is_some_and(owned)).filter_map(rect).collect();
    for notice in &strip {
        for frame in &frames {
            assert!(!overlap(*notice, *frame), "a notice {notice:?} covers a widget {frame:?}");
        }
        for control in &controls {
            assert!(!overlap(*notice, *control), "a notice {notice:?} covers a control {control:?}");
        }
    }
}

#[test]
fn in_edit_mode_a_card_is_one_named_node_with_a_grip_in_its_header_and_a_corner_and_nothing_covers_its_rows() {
    use app_shell::arrange::*;
    let run = Run::new("edit-chrome");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let end = run.play(script([opened(&recording), vec![json!({ "press": EDIT }), frames(3), json!({ "shot": run.path("edit.png") })]]), &[]);
    let tree = end["accessibility"].as_array().unwrap();
    assert!(!tree.iter().any(|n| n["label"].as_str().is_some_and(|l| l.starts_with(REMOVE))), "no Remove button covers a widget; removing is in the settings popover");
    let shown: Vec<&Value> = end["dashboard"]["widgets"].as_array().unwrap().iter().filter(|w| w["hidden"] == false).collect();
    assert!(!shown.is_empty());
    for widget in shown {
        let r: Vec<f64> = widget["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        let name = widget["name"].as_str().unwrap();
        let named = |label: String| tree.iter().find(|n| n["label"].as_str() == Some(&label)).unwrap_or_else(|| panic!("{label} is in the tree"));
        let cell = &entry(&end, widget["placement"].as_u64().unwrap())["cell"];
        let at = |key: &str| cell[key].as_u64().unwrap() as u16;
        let card = named(format!("{MOVE_OR_RESIZE} “{name}”"));
        let value = placed_at(app_state::layout::Cell { x: at("x"), y: at("y"), w: at("w"), h: at("h") });
        assert_eq!((card["role"].as_str(), card["value"].as_str()), (Some("Button"), Some(value.as_str())), "{name}");
        let grip = rect(named(format!("{MOVE} “{name}”"))).unwrap();
        assert!(grip[1] >= r[1] && grip[3] <= r[1] + 40.0 && grip[0] < r[0] + 40.0, "the grip sits at the left of {name}'s header: {grip:?} in {r:?}");
        let corner = named(format!("{RESIZE} “{name}”"));
        let c = rect(corner).unwrap();
        assert!(c[2] >= r[2] - 1.0 && c[3] >= r[3] - 1.0, "the resize corner sits at {name}'s bottom right: {c:?} in {r:?}");
        for handle in [named(format!("{MOVE} “{name}”")), corner] {
            let actions: Vec<&str> = handle["actions"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
            assert!(actions.contains(&"Increment") && actions.contains(&"Decrement"), "{actions:?}");
        }
        for control in tree.iter().filter(|n| n["role"] == "Button" && !n["label"].as_str().is_some_and(|l| l.starts_with(MOVE_OR_RESIZE) || l.starts_with(RESIZE))).filter_map(rect) {
            let inside_body = control[1] > r[1] + 40.0 && control[3] < r[3] - 16.0 && control[0] > r[0] && control[2] < r[2];
            assert!(!inside_body, "no control sits over {name}'s rows: {control:?}");
        }
    }
}

#[test]
fn a_focused_card_moves_by_arrow_resizes_by_shift_arrow_and_says_each_change_and_each_refusal() {
    use app_shell::arrange::*;
    let run = Run::new("edit-keys");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let probe = run.play(script([opened(&recording)]), &[]);
    let widget = probe["dashboard"]["widgets"].as_array().unwrap().iter().find(|w| entry(&probe, w["placement"].as_u64().unwrap())["cell"]["x"].as_u64().unwrap() > 0).unwrap().clone();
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
    let cell = |snapshot: &Value| {
        let c = &entry(snapshot, placement)["cell"];
        let n = |k: &str| c[k].as_u64().unwrap() as u16;
        app_state::layout::Cell { x: n("x"), y: n("y"), w: n("w"), h: n("h") }
    };
    let said = |snapshot: &Value| snapshot["accessibility"].as_array().unwrap().iter().filter(|n| n["role"] == "Status").filter_map(|n| n["label"].as_str().map(str::to_owned)).collect::<Vec<_>>();
    let (left, taller, edge) = (run.snapshot("left.json"), run.snapshot("taller.json"), run.snapshot("edge.json"));
    assert_eq!(cell(&left).x + 1, cell(&probe).x, "Arrow moves one cell");
    assert!(said(&left).contains(&moved_to(cell(&left))), "the move is said: {:?}", said(&left));
    assert_eq!(cell(&taller).h, cell(&left).h + 1, "Shift+Arrow resizes one cell");
    assert!(said(&taller).contains(&now_sized(cell(&taller))), "the new size is said: {:?}", said(&taller));
    assert_eq!(cell(&edge).x, 0, "Home moves to the first column");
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
    let backdrop = end["documents"]["settings"]["appearance"]["backdrop"]["kind"]["Image"].as_str().expect("the stored image is the backdrop").to_owned();
    assert!(config(&run).join("images").join(&backdrop).exists() || run.data().join(platform::Layout::CURRENT.app_folder()).join("images").join(&backdrop).exists(), "stored under the app's images, named by content: {backdrop}");
    assert!(notices(&end).iter().any(|n| n.contains(&backdrop) || n == app_shell::shell::NO_IMAGE_BACKDROP), "the image backdrop is a named state, never a blank: {:?}", notices(&end));
    let export = |to: &Path, name: &str| step(json!({ "ExportTheme": { "theme": theme, "to": path(to) } }), name);
    run.play(script([export(&refused, "refused.json"), export(&exported, "exported.json")]), &["--library", library.to_str().unwrap()]);
    assert!(failed("refused.json").contains(app_shell::io::RECORDING_DESTINATION), "{}", failed("refused.json"));
    assert!(!refused.exists());
    let back: Value = serde_json::from_slice(&std::fs::read(&exported).unwrap()).unwrap();
    assert_eq!(back["themeInputs"]["dark"]["canvas"], "#08090b", "the export is the design tool's themeInputs: {back:#}");
}

#[test]
fn a_theme_the_gate_refuses_is_refused_by_name_and_a_draft_previews_live() {
    let run = Run::new("theme-gate");
    let glaring = run.dir.join("glaring.json");
    std::fs::write(&glaring, serde_json::to_vec(&theme_file("Glaring", "#ffffff")).unwrap()).unwrap();
    let draft = json!({ "id": "theme-9", "name": "Draft", "dark": { "canvas": "#101820", "accent": "#5394ff", "glow": "#3a7bd5" }, "light": {} });
    let end = run.play(script([vec![
        frames(1), start(json!({ "ImportTheme": { "from": glaring.to_string_lossy() } })), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("gate.json") }),
        app(json!({ "Go": { "Settings": "Appearance" } })), app(json!({ "Theme": { "Begin": { "base": null, "draft": draft } } })), frames(2), json!({ "snapshot": run.path("draft.json") }),
        app(json!({ "Theme": "Cancel" })), frames(2),
    ]]), &[]);
    let files = run.snapshot("gate.json")["fileFailure"].as_str().unwrap_or("").to_owned();
    assert!(files.contains("can’t be used"), "a dark theme on a white canvas is refused by the gate's own reason: {files}");
    assert_eq!(run.snapshot("draft.json")["themeInUse"]["dark"], "theme-9", "the page behind the editor uses the draft: {:#} {:?}", run.snapshot("draft.json")["app"]["settings"], notices(&run.snapshot("draft.json")));
    assert_eq!(end["themeInUse"]["dark"], "battleplan", "and the chosen theme again after Cancel");
    let draft = run.snapshot("draft.json");
    let refusal = draft["accessibility"].as_array().unwrap().iter().filter_map(|n| n["value"].as_str().or(n["label"].as_str())).find(|t| t.starts_with(app_shell::settings_page::DRAFT_REFUSED)).unwrap_or_else(|| panic!("the editor names the refusal of the draft as it is: {:?}", notices(&draft))).to_owned();
    assert!(refusal.contains("dark") && refusal.contains("1.16:1") && refusal.contains("3:1"), "with the pair, its ratio and the floor: {refusal}");
}

#[test]
fn the_header_country_is_picked_from_the_recordings_countries_with_its_name() {
    use app_shell::header::*;
    let run = Run::new("header");
    let recording = run.recording("campaign");
    let first = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2), json!("settle"), frames(30), json!("settle"), frames(30)]]), &[]);
    assert!(find(&first, &format!("{HEADER}: {PLAYER}")).is_some(), "the header follows the player until one is picked");
    assert_eq!(first["countriesAsked"], 1, "the countries of one hour are asked for once, whatever the answer");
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
    use app_shell::settings_page::{COPY, DIAGNOSTICS};
    let run = Run::new("diagnostics");
    let recording = run.recording("campaign");
    let steps = script([opened(&recording), vec![json!({ "press": "Settings" }), frames(2), json!({ "press": DIAGNOSTICS }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("shown.json") }), json!({ "press": COPY }), frames(2)]]);
    let end = run.play(steps, &[]);
    let shown = run.snapshot("shown.json");
    let text = shown["accessibility"].as_array().unwrap().iter().filter_map(|n| n["value"].as_str()).find(|v| v.contains("\"versions\"")).expect("the diagnostics text is on the page").to_owned();
    let report: Value = serde_json::from_str(&text).unwrap();
    assert!(report["cache"]["bytes"].as_u64().is_some(), "the cache size was measured: {report:#}");
    assert_eq!(report["recordings"][0]["identity"], shown["app"]["campaigns"][0]["recording"]);
    assert!(find(&shown, DIAGNOSTICS).is_some());
    let copied: Value = serde_json::from_str(end["copied"].as_str().expect("Copy put text on the clipboard")).unwrap();
    assert_eq!(copied, report, "Copy copies the Diagnostics report shown on screen");
    assert!(copied.get("app").is_none() && copied.get("keysGiven").is_none(), "Copy Diagnostics omits snapshot-only trace fields");
}

#[test]
fn a_writer_that_never_lets_go_ends_the_rebuild_with_a_named_failure() {
    let run = Run::new("busy-writer");
    let recording = run.recording("campaign");
    fixture::install(&run);
    run.baked(&recording);
    let wait: Vec<Value> = (0..16).flat_map(|_| [json!({ "frames": { "count": 10, "dt": 1.0 } }), json!("settle")]).collect();
    let steps = script([vec![json!({ "hold-writer": recording }), json!({ "damage": recording })], opened(&recording), wait]);
    let end = run.play(steps, &[]);
    assert_eq!(end["rebakes"]["done"], 0, "the held unit was never rebuilt: {:#}", end["rebakes"]);
    assert_eq!(end["rebakes"]["asked"], app_shell::bake::BUSY_TRIES, "each try was asked, up to the bound: {:#} {:?} {:#}", end["rebakes"], notices(&end), end["failedSeen"]);
    assert_eq!(end["rebakes"]["waiting"], 0, "no retry is still waiting: {:#}", end["rebakes"]);
    let named = notices(&end).into_iter().find(|text| text.contains(app_shell::bake::STILL_HELD)).unwrap_or_else(|| panic!("the failure is named: {:?}", notices(&end)));
    assert!(named.contains(&app_shell::bake::BUSY_TRIES.to_string()), "with the bound: {named}");
}

#[test]
fn a_key_after_a_click_goes_to_the_surface_clicked_and_escape_in_a_popover_stops_there() {
    let run = Run::new("key-focus");
    let recording = run.recording("campaign");
    prepared_cache(&run, &recording);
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
    let map = script([opened(&recording), vec![
        app(json!({ "Go": "Map" })), frames(2), json!("settle"), frames(30), json!("settle"), frames(30),
        json!({ "click": { "x": 640.0, "y": 500.0 } }), frames(1), key("ArrowLeft"), frames(1), json!({ "snapshot": run.path("map.json") }),
    ]]);
    run.play(map, &["--game", &game, "--user", &user]);
    let end = run.snapshot("map.json");
    assert!(end["map"]["showing"].is_object(), "the map opened: {:#} {:?}", end["map"], notices(&end));
    let given: Vec<&str> = end["keysGiven"].as_array().unwrap().iter().map(|k| k.as_str().unwrap()).collect();
    assert_eq!(given, ["map Left"], "a key after a click on the map goes to the map");
}

#[test]
fn glass_radius_and_chart_motion_restyle_the_app_in_those_values_and_nothing_else() {
    use app_state::settings::{ChartMotion, Settings};
    use scene_style::{Appearance, ColourRole, GlassSurface, GlassTier, Mode, RadiusRole, Scale, Theme, Tokens};
    let resolved = |settings: &Settings| app_shell::style::styled(&app_shell::style::theme(settings, Mode::Dark).unwrap(), 1.0).unwrap().tokens;
    let defaults = Settings::default();
    let plain = resolved(&defaults);
    assert_eq!(plain, Tokens::resolve(Theme::dark(), Scale::ONE), "the default settings resolve today's tokens");
    assert_eq!(
        (app_state::settings::GLASS, app_state::settings::CHROME_GLASS, app_state::settings::RADIUS),
        (Appearance::GLASS, Appearance::CHROME_GLASS, Appearance::RADIUS),
        "the settings allow the ranges the style resolves"
    );

    let run = Run::new("appearance");
    let mut changed = serde_json::to_value(&defaults).unwrap();
    changed["appearance"]["glass"] = json!(92.0);
    changed["appearance"]["radius"] = json!(12.0);
    changed["appearance"]["chart_motion"] = json!("Cinematic");
    let end = run.play(script([vec![frames(1), app(json!({ "Settings": changed })), frames(2)]]), &[]);
    let settings: Settings = serde_json::from_value(end["documents"]["settings"].clone()).unwrap();
    assert_eq!((settings.appearance.glass, settings.appearance.radius, settings.appearance.chart_motion), (92.0, 12.0, ChartMotion::Cinematic));
    assert_ne!(app_shell::style::Look::of(&settings, (true, false), 1.0), app_shell::style::Look::of(&defaults, (true, false), 1.0), "the change restyles the window");

    let styled = resolved(&settings);
    let (panel, was) = (styled.glass(GlassTier::Full, GlassSurface::Panel), plain.glass(GlassTier::Full, GlassSurface::Panel));
    assert!(panel.tint.alpha > was.tint.alpha && panel.blur < was.blur, "widget glass is stronger: {panel:?} against {was:?}");
    assert_eq!(styled.glass(GlassTier::Full, GlassSurface::Chrome).tint, plain.glass(GlassTier::Full, GlassSurface::Chrome).tint, "chrome glass is its own setting");
    assert_eq!(styled.radius.get(RadiusRole::Panel), plain.radius.get(RadiusRole::Panel) * 1.5);
    assert!(styled.motion.enter.duration_ms > plain.motion.enter.duration_ms && styled.motion.hover == plain.motion.hover);
    assert_eq!((styled.appearance.glass, styled.appearance.radius), (92.0, 12.0));
    let tints = [ColourRole::GlassPanel, ColourRole::GlassPanelFlat, ColourRole::GlassOverlay, ColourRole::GlassOverlayFlat];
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
        ..styled
    };
    assert_eq!(only, plain, "nothing else in the resolved style moves");
}

#[test]
fn glass_the_theme_holds_back_is_shown_with_both_numbers_and_the_setting_kept() {
    use app_state::settings::Settings;
    let run = Run::new("glass-held");
    let mut changed = serde_json::to_value(Settings::default()).unwrap();
    changed["appearance"]["scheme"] = json!("Light");
    changed["appearance"]["glass"] = json!(40.0);
    let end = run.play(script([vec![frames(1), app(json!({ "Settings": changed })), app(json!({ "Go": { "Settings": "Appearance" } })), frames(3)]]), &[]);
    let settings: Settings = serde_json::from_value(end["documents"]["settings"].clone()).unwrap();
    assert_eq!(settings.appearance.glass, 40.0, "the saved setting is still 40");
    let used = end["appearanceInUse"]["glass"].as_f64().unwrap();
    assert!(used > 40.0, "the built-in light theme holds glass 40 back: {used}");
    let said: Vec<String> = end["accessibility"].as_array().unwrap().iter().filter_map(|n| n["value"].as_str().or(n["label"].as_str())).filter(|t| t.starts_with(app_shell::settings_page::HELD_AT)).map(str::to_owned).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    assert_eq!(said.len(), 1, "one line, under the glass slider: {said:?}");
    assert!(said[0].contains(&format!("{used:.0}")) && said[0].contains("40"), "with both numbers: {}", said[0]);
}

#[test]
fn a_refused_custom_theme_falls_back_to_the_built_in_one_with_the_appearance_kept() {
    use app_state::settings::Settings;
    let run = Run::new("refused-keeps-appearance");
    let mut changed = serde_json::to_value(Settings::default()).unwrap();
    changed["appearance"]["scheme"] = json!("Dark");
    changed["appearance"]["radius"] = json!(12.0);
    changed["appearance"]["glass"] = json!(92.0);
    changed["appearance"]["dark_theme"] = json!("too-dim");
    changed["themes"] = json!([{ "id": "too-dim", "name": "Too dim", "dark": { "canvas": "#101820" }, "light": {} }]);
    let end = run.play(script([vec![frames(1), app(json!({ "Settings": changed })), frames(3)]]), &[]);
    assert!(notices(&end).iter().any(|text| text.contains("frame.liveMark") && text.contains("3:1")), "the theme was refused by name: {:?}", notices(&end));
    assert_eq!(end["appearanceInUse"]["radius"], 12.0, "the radius set is kept: {:#}", end["appearanceInUse"]);
    assert_eq!(end["appearanceInUse"]["glass"], 92.0, "and the glass: {:#}", end["appearanceInUse"]);
}

#[test]
fn a_press_on_a_control_outside_the_window_fails_by_name() {
    let run = Run::new("press-outside");
    let recording = run.recording("campaign");
    pages_file(&run, &fixture::stacked());
    prepared(&run, &recording);
    let probe = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2)]]), &[]);
    let below = probe["dashboard"]["widgets"].as_array().unwrap().iter().find(|w| w["shown"][1].as_f64().unwrap() > 800.0 - 20.0).expect("at the default size a widget of the stacked page starts below the window");
    let label = format!("{} “{}”", app_shell::arrange::RESIZE, below["name"].as_str().unwrap());
    let steps = script([opened(&recording), vec![frames(2), json!("settle"), frames(2), json!({ "press": app_shell::arrange::EDIT }), frames(3), json!({ "press": label })]]);
    let out = run.attempt(steps, &run.dir.join("end.json"), &[]);
    let said = said(&out);
    assert!(!out.status.success() && said.contains(&format!("“{label}” is not on screen")), "the press fails by name, never presses nothing: {said}");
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
fn every_default_page_has_its_every_widget_test_and_the_pages_together_hold_every_view() {
    let catalogue = app_shell::catalogue::build();
    let pages: Vec<&str> = catalogue.pages.iter().map(|page| page.id.0.as_str()).collect();
    assert_eq!(pages, EVERY_WIDGET_PAGES, "each default page has its own `every_widget_on!` test, in the catalogue's order");
    let missing: Vec<String> = catalogue.views.iter().filter(|entry| !entry.map && !catalogue.pages.iter().any(|page| page.views.iter().any(|(view, _)| *view == entry.view))).map(|entry| format!("{}/{}", entry.view.kind, entry.view.view)).collect();
    assert!(missing.is_empty(), "the default pages together hold every view of the catalogue but the campaign map tile: {missing:?} missing");
    let maps: Vec<String> = catalogue.views.iter().filter(|entry| entry.map).map(|entry| format!("{}/{}", entry.view.kind, entry.view.view)).collect();
    assert_eq!(maps, ["map/default"], "the one view no default page holds is the campaign map tile, loaded only where the user places it");
}

fn prepared(run: &Run, recording: &str) -> Value {
    let end = run.play(script([opened(recording), vec![frames(2), json!("wait-bakes"), json!("settle"), frames(2)]]), &[]);
    assert!(notices(&end).iter().all(|text| !text.starts_with(app_shell::chrome::PREPARING)), "the app prepared the campaign's data before anything is measured, so later runs draw the same page: {:?}", notices(&end));
    end
}

fn prepared_cache(run: &Run, recording: &str) -> Value {
    use std::hash::{Hash, Hasher};
    let exe = std::fs::metadata(battleplan()).unwrap();
    let mut hasher = std::hash::DefaultHasher::new();
    std::fs::read(recording).unwrap().hash(&mut hasher);
    (exe.len(), exe.modified().unwrap()).hash(&mut hasher);
    let key = format!("{:016x}", hasher.finish());
    let shared = std::env::temp_dir().join("battleplan-shell-prepared").join(&key);
    static BUILDING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let building = BUILDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !shared.is_dir() {
        let builder = Run::new(&format!("prepare-{key}"));
        let own = builder.dir.join("campaign.battleplan");
        std::fs::hard_link(recording, &own).or_else(|_| std::fs::copy(recording, &own).map(drop)).unwrap();
        let end = prepared(&builder, &own.to_string_lossy());
        let staged = shared.with_extension(std::process::id().to_string());
        std::fs::create_dir_all(&staged).unwrap();
        std::fs::write(staged.join("prepared.json"), serde_json::to_vec(&end).unwrap()).unwrap();
        std::fs::rename(builder.data(), staged.join("prepared")).unwrap();
        let moved = std::fs::rename(&staged, &shared);
        let _ = std::fs::remove_dir_all(&staged);
        assert!(moved.is_ok() || shared.is_dir(), "the prepared data folder was kept for the tests that copy it: {moved:?}");
    }
    drop(building);
    let data = shared.join("prepared");
    for from in walk(&data).into_iter().filter(|path| path.is_file()) {
        let to = run.data().join(from.strip_prefix(&data).unwrap());
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(&from, &to).unwrap();
    }
    serde_json::from_slice(&std::fs::read(shared.join("prepared.json")).unwrap()).unwrap()
}

fn every_widget_on_the_page_hovers_presses_and_opens_its_popover_whatever_its_family(id: &str) {
    let catalogue = app_shell::catalogue::build();
    let page = catalogue.pages.iter().find(|page| page.id.0 == id).unwrap_or_else(|| panic!("the catalogue has the default page “{id}”"));
    let run = Run::new(&format!("every-family-{id}"));
    let recording = run.recording("campaign");
    let sidebar = prepared_cache(&run, &recording);
    let node = sidebar["accessibility"]
        .as_array()
        .unwrap()
        .iter()
        .take_while(|node| node["label"].as_str() != Some(app_shell::access::DASHBOARD))
        .find(|node| node["role"] == "Button" && node["label"].as_str() == Some(page.label.as_str()) && node["bounds"].is_array())
        .unwrap_or_else(|| panic!("sidebar lists page “{}”", page.label));
    let b: Vec<f64> = node["bounds"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let (tab_x, tab_y) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let visit = || vec![json!({ "click": { "x": tab_x, "y": tab_y } }), frames(2), json!("settle"), frames(1), json!("settle"), frames(1), json!("wait-bakes"), json!("settle"), frames(1), json!("settle"), frames(2)];
    let probe = |height: u32, name: &str| -> (Value, Value) {
        let steps = vec![vec![json!({ "draw": false })], opened(&recording), vec![json!({ "resize": [1280, height] }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path(&format!("{name}-landing.json")) })], visit(), vec![json!({ "snapshot": run.path(&format!("{name}.json")) })]];
        run.play(script(steps), &[]);
        (run.snapshot(&format!("{name}-landing.json")), run.snapshot(&format!("{name}.json")))
    };
    let (landing, measured) = probe(800, "measure");
    assert_eq!(landing["app"]["page"]["id"], catalogue.pages[0].id.0.as_str(), "an opened recording lands on the first default page");
    assert!(notices(&measured).iter().all(|text| !text.starts_with(app_shell::chrome::PREPARING)), "the shared preparation left nothing to bake, so every run draws the same page: {:?}", notices(&measured));
    let bottom = measured["dashboard"]["widgets"].as_array().unwrap().iter().map(|w| w["rect"][3].as_f64().unwrap()).fold(0.0, f64::max);
    let tall = 800.max(bottom.ceil() as u32 + 200);
    let (_, probed) = probe(tall, "page");
    assert_eq!(probed["app"]["page"]["id"], page.id.0.as_str(), "pressing “{}” shows its page", page.label);
    let drawn = probed["dashboard"]["widgets"].as_array().unwrap();
    assert!(drawn.len() == page.views.len() && drawn.iter().all(|w| w["hidden"] == false), "every placed widget of {} is shown in a window {tall} tall: {drawn:#?}", page.label);
    let mut placed: Vec<(String, String)> = probed["app"]["page"]["widgets"].as_array().unwrap().iter().map(|w| (w["kind"].as_str().unwrap().to_owned(), w["view"].as_str().unwrap().to_owned())).collect();
    let mut defaults: Vec<(String, String)> = page.views.iter().map(|(view, _)| (view.kind.clone(), view.view.clone())).collect();
    placed.sort();
    defaults.sort();
    assert_eq!(placed, defaults, "{} places its default views", page.label);
    let widgets: Vec<(u64, String, f64, f64)> = drawn
        .iter()
        .map(|w| {
            let r: Vec<f64> = w["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
            (w["placement"].as_u64().unwrap(), w["name"].as_str().unwrap().to_owned(), (r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0)
        })
        .collect();
    let mut steps = vec![vec![json!({ "draw": false })], opened(&recording), vec![json!({ "resize": [1280, tall] }), frames(2), json!("settle"), frames(2)], visit()];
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
    start(json!({ "ExportTheme": { "theme": { "id": "theme-x", "name": "X", "dark": {}, "light": {} }, "to": to.to_string_lossy() } }))
}

#[test]
fn opening_a_recording_leaves_a_protected_cache_tree_untouched() {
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

    let mut moved = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    moved["folders"]["user"] = json!(run.dir.to_string_lossy());
    let end = run.play(script([vec![frames(1), app(json!({ "Settings": moved })), frames(2), json!("settle"), frames(1)]]), &[]);
    assert!(end["documents"]["settings"]["folders"]["user"].is_null(), "a folder setting that holds the data folder is refused: {:#}", end["documents"]["settings"]["folders"]);
    assert!(notices(&end).iter().any(|text| text.contains(app_shell::publish::DATA_INSIDE)), "by name: {:?}", notices(&end));
}

#[test]
fn a_folder_committed_in_the_text_field_cannot_make_its_profile_unopenable() {
    let run = Run::new("typed-folder");
    let typed = run.dir.to_string_lossy().into_owned();
    let steps = script([vec![frames(1), json!({ "press": "Settings" }), frames(2), json!({ "press": "Recordings Folder" }), frames(1), json!({ "text": typed }), frames(1), json!({ "key": { "name": "Enter" } }), frames(2), json!("settle"), frames(2)]]);
    let end = run.play(steps, &[]);
    assert!(end["documents"]["settings"]["folders"]["recordings"].is_null(), "a typed folder that holds the data folder is not saved: {:#}", end["documents"]["settings"]);
    assert!(notices(&end).iter().any(|text| text.contains(app_shell::publish::DATA_INSIDE)), "it is refused by name: {:?}", notices(&end));
    let again = run.attempt(script([vec![frames(1)]]), &run.dir.join("again.json"), &[]);
    assert!(again.status.success(), "the profile still opens: {}", String::from_utf8_lossy(&again.stderr));
}

#[test]
fn a_profile_whose_saved_folder_holds_its_data_still_opens_and_says_so() {
    let run = Run::new("set-aside");
    let mut settings = app_state::settings::Settings::default();
    settings.folders.recordings = Some(run.dir.clone());
    std::fs::write(config(&run).join("settings.json"), serde_json::to_vec(&app_state::document::Stored(settings)).unwrap()).unwrap();
    let end = run.play(script([vec![frames(2), json!("settle"), frames(1)]]), &[]);
    let set_aside: Vec<String> = notices(&end).into_iter().filter(|text| text.contains(app_state::app::SET_ASIDE)).collect();
    assert!(set_aside.len() == 1 && set_aside[0].contains("recordings folder") && set_aside[0].contains(&*run.dir.to_string_lossy()), "the notice says which saved folder was set aside: {:?}", notices(&end));
    assert!(end["library"]["watching"].is_null(), "nothing is read from the set-aside folder: {:#}", end["library"]);
    let written: Value = serde_json::from_slice(&std::fs::read(config(&run).join("settings.json")).unwrap()).unwrap();
    assert!(written.to_string().contains("recordings"), "the saved setting itself is left as it was: {written:#}");
}

#[test]
fn a_blocked_folder_identity_check_does_not_stop_the_next_input_turn() {
    let run = Run::new("blocked-folder");
    let mut chosen = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    chosen["folders"]["user"] = json!(run.dir.join("elsewhere").to_string_lossy());
    let steps = script([vec![frames(1), json!("hold-pool"), app(json!({ "Settings": chosen })), frames(2), json!({ "press": "Settings" }), frames(2), json!({ "snapshot": run.path("held.json") }), json!("release-pool"), frames(1), json!("settle"), frames(2)]]);
    let end = run.play(steps, &[]);
    let held = run.snapshot("held.json");
    assert_eq!(held["app"]["location"], json!({ "Settings": "Folders" }), "the press after the folder change was taken while its check was held");
    assert!(held["app"]["awaiting"].as_array().unwrap().iter().any(|awaited| awaited["for"] == "Folders"), "the check waits on a worker: {:#}", held["app"]["awaiting"]);
    assert!(held["app"]["settings"]["folders"]["user"].is_null(), "the folder is not taken before its check answers");
    assert_eq!(end["app"]["settings"]["folders"]["user"], chosen["folders"]["user"], "and is taken once it does: {:?}", notices(&end));
}

#[test]
fn output_aliases_preserve_the_open_recording_and_protected_folders() {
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
fn link_folder(link: &Path, target: &Path) {
    let status = Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(link).arg(target).stdout(std::process::Stdio::null()).status().unwrap();
    assert!(status.success());
}

#[cfg(not(windows))]
fn link_folder(link: &Path, target: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[test]
fn pending_exports_respect_saved_and_newly_selected_protected_folders() {
    let run = Run::new("pending-protection");
    let (saved_game, session_game, picked) = (run.dir.join("saved-game"), run.dir.join("session-game"), run.dir.join("picked"));
    for folder in [&saved_game, &session_game, &picked] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let mut saved = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    saved["folders"]["game"] = json!(saved_game.to_string_lossy());
    let mut chosen = saved.clone();
    chosen["folders"]["user"] = json!(picked.to_string_lossy());
    let steps = script([vec![
        frames(1), app(json!({ "Settings": saved })), frames(1), json!("settle"), frames(1),
        export_theme(&saved_game.join("out.json")), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("saved.json") }), app(json!({ "Files": "Dismiss" })), frames(1),
        json!("hold-files"), export_theme(&picked.join("out.json")), frames(1), app(json!({ "Settings": chosen })), frames(1), json!("release-files"), frames(1), json!("settle"), frames(2),
    ]]);
    let end = run.play(steps, &["--game", session_game.to_str().unwrap(), "--user", run.dir.join("session-user").to_str().unwrap()]);
    let failed = |snapshot: &Value| snapshot["fileFailure"].as_str().unwrap_or("").to_owned();
    assert!(failed(&run.snapshot("saved.json")).contains(app_shell::io::RECORDING_DESTINATION), "the saved game folder stays protected under a session override: {}", failed(&run.snapshot("saved.json")));
    assert!(failed(&end).contains(app_shell::io::RECORDING_DESTINATION), "a folder chosen while the export waited protects it: {}", failed(&end));
    assert!(!saved_game.join("out.json").exists() && !picked.join("out.json").exists());
}

#[test]
fn a_failed_theme_export_preserves_the_previous_file() {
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
    let run = Run::new("stopped-export");
    let to = run.dir.join("theme.json");
    std::fs::write(&to, b"previous").unwrap();
    let steps = script([vec![frames(1), json!("hold-pool"), export_theme(&to), frames(2), json!({ "snapshot": run.path("dispatched.json") }), app(json!({ "Files": "Cancel" })), frames(1), json!("release-pool"), frames(1), json!("settle"), frames(2)]]);
    let end = run.play(steps, &[]);
    assert!(run.snapshot("dispatched.json")["files"]["queued"] == 0, "the lane had dispatched the export: {:#}", run.snapshot("dispatched.json")["files"]);
    assert_eq!(std::fs::read(&to).unwrap(), b"previous", "a stopped export publishes nothing");
    assert_eq!(end["app"]["files"], "idle");
}

#[test]
fn a_second_instance_on_a_data_folder_in_use_is_refused_by_name() {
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
    let refused = crate::said(&second);
    assert!(!second.status.success() && refused.contains(app_shell::io::IN_USE), "the second is refused by name: {refused}");
    assert!(run.attempt(script([vec![frames(1)]]), &run.dir.join("third.json"), &[]).status.success(), "once the first has ended, the folder is free again");
}

#[test]
fn a_narrow_window_draws_the_transport_without_a_panic() {
    let run = Run::new("narrow");
    let recording = run.recording("campaign");
    run.play(script([opened(&recording), vec![json!({ "resize": [320, 200] }), frames(2), json!("settle"), frames(2)]]), &[]);
}

#[test]
fn close_finishes_with_a_named_error_when_a_worker_never_replies() {
    let run = Run::new("stuck-worker");
    let out = run.attempt(script([vec![frames(1), json!({ "finish-budget": 0 }), json!("hold-pool"), frames(1)]]), &run.dir.join("end.json"), &[]);
    let said = said(&out);
    assert!(!out.status.success(), "ending with a worker that never replies is a failure: {said}");
    assert!(said.contains(app_shell::shell::NOT_SETTLED) && said.contains(app_shell::shell::HELD_BY_SCRIPT), "named, with what the worker was doing: {said}");
}

#[test]
fn native_close_reaches_its_deadline_for_a_locked_save_or_unanswered_spawn() {
    let run = Run::new("closing-deadline");
    let mut changed = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    changed["appearance"]["scheme"] = json!("Light");
    let hidden_seconds = 11;
    let steps = script([vec![frames(1), json!({ "finish-budget": 0 }), json!("hold-pool"), app(json!({ "Settings": changed })), frames(1), app(json!({ "Leave": "Close" })), frames(1), json!("hide"), json!({ "frames": { "count": hidden_seconds * 60, "dt": 1.0 / 60.0 } })]]);
    let out = run.attempt(steps, &run.dir.join("end.json"), &[]);
    let said = said(&out);
    let end = run.snapshot("end.json");
    assert_eq!(end["app"]["leaving"]["state"], "going", "the closing deadline ran while the window was hidden: {:#}", end["app"]["leaving"]);
    assert!(!out.status.success() && said.contains(app_shell::shell::UNFINISHED) && said.contains("the save of the settings"), "the save still outstanding at the deadline is named: {said}");
}

#[test]
fn driver_failure_preserves_the_latest_edit_in_both_modes() {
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
    let run = Run::new("unconfirmed-save");
    let mut changed = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    changed["appearance"]["scheme"] = json!("Light");
    let steps = script([vec![frames(1), json!({ "unconfirm-writes": 1 }), app(json!({ "Settings": changed })), frames(1), json!("settle"), frames(1), json!({ "snapshot": run.path("saved.json") })]]);
    let out = run.attempt(steps, &run.dir.join("end.json"), &[]);
    let notices = notices(&run.snapshot("saved.json"));
    assert!(notices.iter().any(|text| text.contains(app_shell::shell::UNCONFIRMED) && text.contains("settings") && text.contains(app_shell::shell::UNCONFIRMED_BY_SCRIPT)), "the app says the save was made but not confirmed: {notices:?}");
    let said = said(&out);
    assert!(!out.status.success() && said.contains(app_shell::shell::UNCONFIRMED) && said.contains("settings"), "and the run's end names it: {said}");
}

#[test]
fn script_exit_reports_the_final_save_failure_and_drains_after_output_errors() {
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
fn a_refused_bake_and_a_hidden_expired_deadline_both_return_to_idle() {
    let run = Run::new("idle-refused");
    let recording = run.recording("campaign");
    let missing = run.dir.join("no-baker.exe");
    let settle = || vec![frames(2), json!("settle"), frames(2)];
    let steps = script([opened(&recording), settle(), vec![frames(180), json!({ "snapshot": run.path("a.json") }), frames(180), json!({ "snapshot": run.path("b.json") })]]);
    run.play(steps, &["--baker", missing.to_str().unwrap()]);
    let (a, b) = (run.snapshot("a.json"), run.snapshot("b.json"));
    assert_eq!(b["frames"]["drawn"], a["frames"]["drawn"], "a waiting dashboard whose bake was refused stops drawing: {:#} {} {:?} {:#}", b["frames"]["lastDrawnBecause"], b["dueFor"], b["dashboard"]["widgets"].as_array().unwrap().iter().map(|w| (w["body"].clone(), w["reason"].clone())).collect::<Vec<_>>(), b["bakes"]);

    let run = Run::new("idle-hidden");
    let recording = run.recording("campaign");
    let steps = script([opened(&recording), vec![frames(1), json!("hide"), frames(240), json!({ "snapshot": run.path("hidden.json") })]]);
    run.play(steps, &["--baker", missing.to_str().unwrap()]);
    let hidden = run.snapshot("hidden.json");
    assert!(hidden["nextDue"].as_f64().is_none_or(|due| due > 0.0), "a hidden window has no deadline already due: {} {}", hidden["nextDue"], hidden["dueFor"]);
}

fn diagnostics_report(snapshot: &Value) -> Value {
    let text = snapshot["accessibility"].as_array().unwrap().iter().filter_map(|n| n["value"].as_str()).find(|v| v.contains("\"versions\"")).expect("the diagnostics text is on the page").to_owned();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn copying_diagnostics_twice_does_not_embed_the_first_copy() {
    use app_shell::settings_page::COPY;
    let run = Run::new("copy-twice");
    let end = run.play(script([vec![frames(1), app(json!({ "Go": { "Settings": "Diagnostics" } })), frames(2), json!({ "press": COPY }), frames(2), json!({ "press": COPY }), frames(2)]]), &[]);
    let copied: Value = serde_json::from_str(end["copied"].as_str().unwrap()).unwrap();
    assert!(copied["versions"].is_object() && copied["failures"].is_array(), "a Diagnostics report was copied");
    assert!(copied.get("app").is_none() && copied.get("copied").is_none_or(Value::is_null), "the copy does not carry snapshot state or the previous copy: {copied}");
}

#[test]
fn diagnostics_distinguishes_an_unreadable_cache_from_an_empty_one_and_refreshes_it() {
    let run = Run::new("cache-size");
    let open = || vec![app(json!({ "Go": { "Settings": "Diagnostics" } })), frames(2), json!("settle"), frames(2)];
    let leave = || vec![app(json!({ "Go": { "Settings": "Folders" } })), frames(2)];
    let steps = script([vec![frames(1), json!({ "fail-jobs": 1 })], open(), vec![json!({ "snapshot": run.path("failed.json") })], leave(), open(), vec![json!({ "snapshot": run.path("first.json") })], leave()]);
    run.play(steps, &[]);
    let failed = diagnostics_report(&run.snapshot("failed.json"));
    assert!(failed["cache"]["bytes"].is_null() && failed["cache"]["failed"].is_string(), "a measure that failed is not a size: {:#}", failed["cache"]);
    let first = diagnostics_report(&run.snapshot("first.json"));
    let before = first["cache"]["bytes"].as_u64().expect("measured again on entering");
    std::fs::write(config(&run).join("grown.bin"), vec![0u8; 1 << 20]).unwrap();
    let again = run.play(script([open(), vec![json!({ "snapshot": run.path("again.json") })]]), &[]);
    drop(again);
    let after = diagnostics_report(&run.snapshot("again.json"))["cache"]["bytes"].as_u64().unwrap();
    assert!(after >= before + (1 << 20), "the size is measured again, not kept: {before} then {after}");
}

#[test]
fn the_appearance_page_offers_no_control_whose_value_nothing_reads() {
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
    use app_state::settings::{ChartMotion, Settings};
    let node = |depth: u64, role: &str, label: Option<&str>, value: Option<&str>| json!({ "depth": depth, "role": role, "label": label, "value": value });
    let tree = vec![
        node(6, "GenericContainer", None, None),
        node(7, "Label", None, Some("Themes")),
        node(8, "TextRun", None, Some("Themes")),
        node(7, "Slider", Some("Glass"), None),
        node(7, "SpinButton", None, Some("78.0")),
        node(7, "CheckBox", Some("Large header flag"), None),
        node(7, "Button", Some("Something new"), None),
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
    app_state::settings::Theme { id: "probe".into(), name: "Probe".into(), dark: [("glow".to_owned(), "#ff8800".to_owned())].into(), light: [("glow".to_owned(), "#ff8800".to_owned())].into() }
}

fn tokens_of(settings: &app_state::settings::Settings, mode: scene_style::Mode) -> Option<scene_style::Tokens> {
    app_shell::style::theme(settings, mode).and_then(|theme| app_shell::style::styled(&theme, 1.0)).ok().map(|styled| styled.typed(app_shell::style::typography(settings)).tokens)
}

fn chart_motion_drives(tokens: &scene_style::Tokens) -> String {
    format!("{:?} {:?}", tokens.motion, tokens.followers)
}

fn glass_drives(tokens: &scene_style::Tokens, surfaces: &[scene_style::GlassSurface]) -> String {
    use scene_style::GlassTier;
    surfaces.iter().map(|&surface| [GlassTier::Full, GlassTier::Flat].map(|tier| tokens.glass(tier, surface)).map(|g| format!("{:?} {}", g.tint, g.blur)).join(" ")).collect::<Vec<_>>().join(" | ")
}

const APPEARANCE_CONTROLS: [(&str, fn(&mut app_state::settings::Settings), &str, Driven); 16] = {
    use app_state::settings::{BackdropKind, ChartMotion, FrameRate, Motion, Scheme};
    use scene_style::{GlassSurface, Mode};
    [
        ("Dark Scheme Theme", |s| s.appearance.dark_theme = "probe".into(), "the dark theme built, or its refusal by name", Driven::By(|s| Some(format!("{:?}", app_shell::style::theme(s, Mode::Dark).map(|t| *t.inputs()))))),
        ("Light Scheme Theme", |s| s.appearance.light_theme = "probe".into(), "the light theme built, or its refusal by name", Driven::By(|s| Some(format!("{:?}", app_shell::style::theme(s, Mode::Light).map(|t| *t.inputs()))))),
        ("Colour Scheme", |s| s.appearance.scheme = Scheme::Light, "the mode drawn", Driven::By(|s| Some(format!("{:?}", app_shell::style::theme_mode(s, true))))),
        ("Motion", |s| s.appearance.motion = Motion::Reduced, "whether motion is cut", Driven::By(|s| Some(app_shell::style::reduced(s, false).to_string()))),
        ("Chart Motion", |s| s.appearance.chart_motion = ChartMotion::Cinematic, "the chart durations and followers", Driven::By(|s| tokens_of(s, Mode::Dark).map(|t| chart_motion_drives(&t)))),
        ("Playback Frame Rate", |s| s.appearance.frame_rate = FrameRate::Uncapped, "the dashboard clock's frame rate (shell::frame_rate)", Driven::Source(include_str!("../src/shell.rs"), "settings.appearance.frame_rate")),
        ("Backdrop", |s| s.appearance.backdrop.kind = BackdropKind::Ambient, "the backdrop's lights (shell::dress)", Driven::Source(include_str!("../src/shell.rs"), "appearance.backdrop.kind")),
        ("Contrast", |s| s.appearance.contrast = 90.0, "the theme's colours", Driven::By(|s| tokens_of(s, Mode::Dark).map(|t| format!("{:?}", t.colour)))),
        ("Glass", |s| s.appearance.glass = 92.0, "the panel and overlay glass tints and blurs", Driven::By(|s| tokens_of(s, Mode::Dark).map(|t| glass_drives(&t, &[GlassSurface::Panel, GlassSurface::Overlay])))),
        ("Chrome Glass", |s| s.appearance.chrome_glass = 95.0, "the chrome glass tint and blur", Driven::By(|s| tokens_of(s, Mode::Dark).map(|t| glass_drives(&t, &[GlassSurface::Chrome])))),
        ("Corner Radius", |s| s.appearance.radius = 12.0, "the radii", Driven::By(|s| tokens_of(s, Mode::Dark).map(|t| format!("{:?}", t.radius)))),
        ("Advanced", |s| s.typography.advanced = true, "whether the diagnostics family and size apply (Settings::drawn_families)", Driven::Source(include_str!("../../app-state/src/settings.rs"), "if self.typography.advanced")),
        ("Interface font size", |s| s.typography.interface_size = 20, "the interface type sizes", Driven::By(|s| tokens_of(s, Mode::Dark).map(|t| format!("{:?}", t.type_scale.body)))),
        ("Interface Font", |s| s.fonts.interface = "Probe Sans".into(), "the family the chrome and the widgets draw the interface in", Driven::By(|s| Some(format!("{:?}", app_shell::style::Look::of(s, (true, false), 1.0).families[0])))),
        ("Tables Font", |s| s.fonts.tables = "Probe Mono".into(), "the family the table widgets draw in", Driven::By(|s| Some(format!("{:?}", app_shell::style::Look::of(s, (true, false), 1.0).families[2])))),
        ("Word Wrapping", |s| s.typography.word_wrap = false, "the technical reports' layout (settings_page::report)", Driven::Source(include_str!("../src/settings_page.rs"), "typography.word_wrap")),
    ]
};

const VALUE_ROLES: [&str; 7] = ["Slider", "CheckBox", "ComboBox", "TextInput", "MultilineTextInput", "RadioButton", "Switch"];

fn appearance_controls(tree: &[Value]) -> Vec<String> {
    use app_shell::settings_page::{EDIT_THEME, EXPORT_THEME, IMPORT_THEME, NEW_THEME, RESET, RESET_PAGES, STORE_IMAGE};
    let role = |at: usize| tree.get(at).and_then(|node| node["role"].as_str()).unwrap_or("");
    let depth = |at: usize| tree.get(at).and_then(|node| node["depth"].as_u64()).unwrap_or(0);
    let name = |at: usize| tree[at]["label"].as_str().or(tree[at]["value"].as_str()).unwrap_or("").to_owned();
    let action = |label: &str| [NEW_THEME, IMPORT_THEME, STORE_IMAGE, RESET, RESET_PAGES].contains(&label) || [EDIT_THEME, EXPORT_THEME].iter().any(|verb| label.starts_with(&format!("{verb} “")));
    let themes = tree.iter().position(|node| node["value"].as_str() == Some("Themes")).expect("the Appearance page holds its themes");
    let page = (0..themes).rev().find(|&at| depth(at) < depth(themes)).expect("the page's frame holds its themes heading");
    let mut offered = Vec::new();
    let mut grouped = std::collections::BTreeSet::new();
    for at in (page + 1..tree.len()).take_while(|&at| depth(at) > depth(page)) {
        match role(at) {
            r if VALUE_ROLES.contains(&r) => offered.push(name(at)),
            "SpinButton" if role(at - 1) == "Slider" => {}
            "SpinButton" => offered.push(name(at)),
            "Label" => {
                let track = (at + 1..tree.len()).find(|&next| role(next) != "TextRun").filter(|&next| depth(next) == depth(at) && role(next) == "GenericContainer");
                let Some(track) = track else { continue };
                let tabs: Vec<usize> = (track + 1..tree.len()).take_while(|&next| depth(next) > depth(at)).filter(|&next| role(next) == "Button").collect();
                if !tabs.is_empty() {
                    offered.push(name(at));
                    grouped.extend(tabs);
                }
            }
            "Button" if !grouped.contains(&at) && !action(&name(at)) => offered.push(name(at)),
            _ => {}
        }
    }
    offered
}


const DISABLED_CAPTIONS: &str = "Text that informs is drawn outside any disabled scope; a disabled control's own caption (the timeline label, an unavailable picker row) stays at egui's disabled opacity and is exempt, because a control that cannot be used is not a message.";
const GROUNDS: [&str; 4] = ["panel", "chrome", "overlay", "backdrop"];
const CHROME: &str = "chrome";
const PAGE: &str = "backdrop";
const PANEL: &str = "panel";
const CHROME_MENU: &str = "chrome+overlayPlate";
const PAGE_PLATE: &str = "backdrop+overlayPlate";
const PLATE: &str = "backdrop+overlayGround+overlayPlate";
const NATIVE: [&str; 5] = ["egui::Slider", ".checkbox(", "egui::ComboBox", "menu_button(", "egui::TextEdit"];
const VISUALS: [&str; 2] = ["button_ink", "quiet_ink"];
const SITES: &[(&str, &str, &str, &[&str])] = &[
    ("chrome.rs", "run", PLATE, &[]),
    ("chrome.rs", "header", CHROME, &[]),
    ("export/dialog.rs", "counts", PLATE, &[]),
    ("export/dialog.rs", "date_field", PLATE, &[]),
    ("export/dialog.rs", "settings", PLATE, &[]),
    ("export/dialog.rs", "draw", PLATE, &[]),
    ("export/dialog.rs", "quiet", PLATE, &[]),
    ("export/dialog.rs", "said", PLATE, &[]),
    ("export/dialog.rs", "number_field", PLATE, &[]),
    ("export/dialog.rs", "size", PLATE, &[]),
    ("export/dialog.rs", "range", PLATE, &[]),
    ("export/dialog.rs", "preview", PLATE, &[]),
    ("settings_page.rs", "encoding", PANEL, &[]),
    ("chrome.rs", "nav_row", CHROME, &[]),
    ("chrome.rs", "nav_group", CHROME, &[]),
    ("chrome.rs", "two_line_row", CHROME, &[]),
    ("chrome.rs", "brand", CHROME, &[]),
    ("chrome.rs", "setup_note", CHROME, &[]),
    ("chrome.rs", "search_row", CHROME, &[]),
    ("chrome.rs", "campaigns", CHROME, &[]),
    ("chrome.rs", "library", CHROME, &[]),
    ("library_controls.rs", "edit_line", CHROME, &[]),
    ("library_controls.rs", "rename_field", CHROME, &[]),
    ("chrome.rs", "breadcrumb", CHROME, &[]),
    ("chrome.rs", "step_button", CHROME, &[]),
    ("chrome.rs", "play_button", CHROME, &[]),
    ("chrome.rs", "timeline", CHROME, &[]),
    ("chrome.rs", "timeline_hover_readout", PLATE, &[]),
    ("chrome.rs", "notices", CHROME, &[]),
    ("chrome.rs", "notices", CHROME_MENU, &["notice_ink", "error_ink", "button_ink"]),
    ("chrome.rs", "empty_analytics_page", PANEL, &[]),
    ("chrome.rs", "map_refused_note", PAGE, &[]),
    ("chrome.rs", "page", PANEL, &[]),
    ("chrome.rs", "detail_modal", PLATE, &[]),
    ("map_controls.rs", "segment", CHROME, &[]),
    ("map_controls.rs", "popout", CHROME, &[]),
    ("chrome.rs", "map_plate", PANEL, &[]),
    ("chrome.rs", "run_popout", PANEL, &[]),
    ("update_entry.rs", "draw", CHROME, &["warning_mark"]),
    ("update_entry.rs", "draw", PLATE, &["overlay_ink", "quiet_ink"]),
    ("recording_diagnostics.rs", "rows", PANEL, &[]),
    ("recording_diagnostics.rs", "list", PANEL, &[]),
    ("chrome.rs", "mute", CHROME, &[]),
    ("map_gear.rs", "gear", CHROME, &[]),
    ("map_gear.rs", "popover", PLATE, &[]),
    ("map_gear.rs", "body", PLATE, &[]),
    ("map_gear.rs", "fog_row", PLATE, &[]),
    ("map_gear.rs", "chosen_countries", PLATE, &[]),
    ("map_gear.rs", "panel_failure", PANEL, &[]),
    ("map_gear.rs", "plate_failure", PLATE, &[]),
    ("map_gear.rs", "reset_button", PANEL, &[]),
    ("map_gear.rs", "reset_button", PLATE, &[]),
    ("map_gear.rs", "reset_scope", PANEL, &[]),
    ("map_gear.rs", "reset_scope", PLATE, &[]),
    ("map_gear.rs", "switch_row", PANEL, &[]),
    ("map_gear.rs", "switch_row", PLATE, &[]),
    ("map_gear.rs", "tabs_row", PANEL, &[]),
    ("map_gear.rs", "tabs_row", PLATE, &[]),
    ("map_gear.rs", "volume_row", PANEL, &[]),
    ("map_gear.rs", "volume_row", PLATE, &[]),
    ("map_mods.rs", "section", PANEL, &[]),
    ("map_mods.rs", "section", PLATE, &[]),
    ("map_mods.rs", "inherit", PANEL, &[]),
    ("map_mods.rs", "inherit", PLATE, &[]),
    ("icons.rs", "button", CHROME, &[]),
    ("popovers.rs", "speed_popover", PLATE, &[]),
    ("popovers.rs", "undo_toast", PLATE, &[]),
    ("popovers.rs", "rename_page_modal", PLATE, &[]),
    ("popovers.rs", "confirm_modal", PLATE, &[]),
    ("add_widgets.rs", "modal", PLATE, &[]),
    ("add_widgets.rs", "rail_row", PLATE, &[]),
    ("add_widgets.rs", "marked", PLATE, &[]),
    ("add_widgets.rs", "card_row", PLATE, &[]),
    ("add_widgets.rs", "details_pane", PLATE, &[]),
    ("add_widgets.rs", "switch", PLATE, &[]),
    ("add_widgets.rs", "tile", PLATE, &[]),
    ("menu/build.rs", "search", PLATE, &[]),
    ("popovers.rs", "header_tooltips", PLATE, &[]),
    ("table_menu.rs", "line", PLATE, &[]),
    ("popovers.rs", "count_option", PLATE, &[]),
    ("popovers.rs", "group_choice", PLATE, &[]),
    ("popovers.rs", "time", PLATE, &[]),
    ("components/picker.rs", "picker_row", PLATE, &[]),
    ("components/picker.rs", "picker", PLATE, &[]),
    ("popovers.rs", "time_menu", PLATE, &[]),
    ("popovers.rs", "setting_row", PLATE, &[]),
    ("components/calendar.rs", "date_time_picker", PLATE, &[]),
    ("components/calendar.rs", "date_time_trigger", CHROME, &[]),
    ("components/calendar.rs", "date_time_trigger", PLATE, &[]),
    ("components/calendar.rs", "calendar_nav", PLATE, &[]),
    ("components/calendar.rs", "calendar_arrow_button", PLATE, &[]),
    ("components/calendar.rs", "calendar_select_button", PLATE, &[]),
    ("components/calendar.rs", "calendar_grid", PLATE, &[]),
    ("components/calendar.rs", "calendar_time_row", PLATE, &[]),
    ("components/calendar.rs", "calendar_footer", PLATE, &[]),
    ("components/calendar.rs", "calendar_shortcut_button", PLATE, &[]),
    ("settings_page.rs", "settings_search_row", CHROME, &[]),
    ("settings_page.rs", "search_result_row", CHROME, &[]),
    ("settings_page.rs", "nav", CHROME, &[]),
    ("settings_page.rs", "section_header", PAGE, &[]),
    ("settings_page.rs", "block_heading", PAGE, &[]),
    ("settings_page.rs", "row_label", PANEL, &[]),
    ("settings_page.rs", "page", PAGE, &[]),
    ("settings_page.rs", "folder_row", PANEL, &[]),
    ("settings_page.rs", "detect_row", PANEL, &[]),
    ("settings_page.rs", "folders", PAGE, &[]),
    ("settings_page.rs", "choice_row", PANEL, &[]),
    ("settings_page.rs", "slider_row", PANEL, &[]),
    ("settings_page.rs", "frame_limit_row", PANEL, &[]),
    ("settings_page.rs", "map", PANEL, &[]),
    ("settings_page.rs", "themes", PANEL, &[]),
    ("settings_page.rs", "appearance", PANEL, &[]),
    ("settings_page.rs", "typography", PANEL, &[]),
    ("settings_page.rs", "font_row", PANEL, &[]),
    ("settings_page.rs", "font_menu", PANEL, &[]),
    ("settings_page.rs", "size_menu", PANEL, &[]),
    ("settings_page.rs", "font_sample", PANEL, &[]),
    ("settings_page.rs", "report", PANEL, &[]),
    ("settings_page.rs", "reset_pages", PANEL, &[]),
    ("settings_page.rs", "theme_editor", PAGE_PLATE, &[]),
    ("settings_page.rs", "updates", PANEL, &[]),
    ("settings_page.rs", "diagnostics_page", PANEL, &[]),
    ("settings_page.rs", "prompt", PLATE, &[]),
    ("details/aircraft.rs", "header_bar", PLATE, &[]),
    ("details/aircraft.rs", "origin_tabs", PLATE, &[]),
    ("details/aircraft.rs", "status_strip", PLATE, &[]),
    ("details/aircraft.rs", "failure_banner", PLATE, &[]),
    ("details/aircraft.rs", "aircraft_row", PLATE, &[]),
    ("chrome.rs", "history_popover", PLATE, &[]),
    ("chrome.rs", "history_years", PLATE, &[]),
    ("chrome.rs", "recording_details_body", PLATE, &[]),
    ("components/picker.rs", "chosen_list", PLATE, &[]),
    ("frame/paint.rs", "item", CHROME, &[]),
    ("frame/paint.rs", "ink", CHROME, &["negative_ink"]),
    ("menu/build.rs", "button_as", PLATE, &[]),
    ("menu/build.rs", "confirm", PLATE, &[]),
    ("menu/build.rs", "field", PLATE, &[]),
    ("menu/build.rs", "ghost", PLATE, &[]),
    ("menu/build.rs", "group", PLATE, &[]),
    ("menu/build.rs", "heading", PLATE, &[]),
    ("menu/build.rs", "heading_text", PLATE, &[]),
    ("menu/build.rs", "item_as", PLATE, &[]),
    ("menu/build.rs", "note", PLATE, &[]),
    ("menu/build.rs", "row_choice", PLATE, &[]),
    ("menu/build.rs", "segments", PLATE, &[]),
    ("menu/build.rs", "switch_row", PLATE, &[]),
    ("menu/paint.rs", "sheet", PLATE, &[]),
    ("popovers.rs", "custom_speed_row", PLATE, &[]),
    ("popovers.rs", "zoom_row", PLATE, &[]),
    ("table_menu.rs", "columns", PLATE, &[]),
    ("table_menu.rs", "table", PLATE, &[]),
    ("table_menu.rs", "under", PLATE, &[]),
];

fn functions(source: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in source.lines().take_while(|line| line.trim() != "#[cfg(test)]") {
        let indent = line.len() - line.trim_start().len();
        let item = line.trim_start();
        let item = item.strip_prefix("pub(crate) ").or_else(|| item.strip_prefix("pub ")).unwrap_or(item);
        match item.strip_prefix("fn ").and_then(|rest| rest.split(['(', '<']).next()) {
            Some(name) if indent <= 4 => out.push((name.to_owned(), String::new())),
            _ => {
                if let Some((_, body)) = out.last_mut() {
                    body.push_str(line);
                    body.push('\n');
                }
            }
        }
    }
    out
}

fn named_inks(body: &str, inks: &std::collections::BTreeSet<String>) -> std::collections::BTreeSet<String> {
    let mut found = std::collections::BTreeSet::new();
    for (at, _) in body.match_indices("c.") {
        if body[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let name: String = body[at + 2..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if inks.contains(&name) {
            found.insert(name);
        }
    }
    found
}

fn called<'a>(body: &str, names: impl Iterator<Item = &'a String>, prefixes: &[&str]) -> Vec<String> {
    names.filter(|name| prefixes.iter().any(|prefix| body.contains(&format!("{prefix}{name}(")))).cloned().collect()
}

const BUTTON_KINDS: [(&str, &str); 4] = [("Kind::Primary", "primary_ink"), ("Kind::Secondary", "button_ink"), ("Kind::Quiet", "quiet_ink"), ("Kind::Danger", "danger_ink")];

fn through(component: &str, body: &str, drawn_by: &std::collections::BTreeMap<String, std::collections::BTreeSet<String>>) -> std::collections::BTreeSet<String> {
    let kinds: std::collections::BTreeSet<String> = BUTTON_KINDS.iter().filter(|(kind, _)| body.contains(kind)).map(|(_, ink)| (*ink).to_owned()).collect();
    if component == "button" && !kinds.is_empty() { kinds } else { drawn_by[component].clone() }
}

fn snake(key: &str) -> String {
    key.chars().fold(String::new(), |mut out, c| {
        if c.is_uppercase() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
        out
    })
}

fn stack_of(stack: &str) -> Vec<String> {
    let mut parts: Vec<String> = stack.split('+').map(str::to_owned).collect();
    if !GROUNDS.contains(&parts[0].as_str()) {
        parts.insert(0, "panel".to_owned());
    }
    parts
}

fn family_styles() -> Value {
    serde_json::from_str(&std::fs::read_to_string(manifest_dir().join("../../design/family-styles.json")).unwrap()).unwrap()
}

#[test]
fn every_chrome_ink_the_shell_draws_is_measured_on_the_ground_it_is_drawn_on() {
    let problems = site_problems(&family_styles());
    assert!(problems.is_empty(), "{DISABLED_CAPTIONS}\n{} problems:\n{}", problems.len(), problems.join("\n"));
}

fn site_problems(styles: &Value) -> Vec<String> {
    use std::collections::{BTreeMap, BTreeSet};
    let root = &manifest_dir();
    let mut declared: BTreeMap<String, Vec<Vec<String>>> = BTreeMap::new();
    for (key, value) in styles["chrome"].as_object().unwrap() {
        if !(key.ends_with("Ink") || key.ends_with("Mark")) {
            continue;
        }
        let stacks = value["on"].as_array().map_or_else(|| vec![stack_of("panel")], |on| on.iter().map(|s| stack_of(s.as_str().unwrap())).collect());
        declared.insert(snake(key), stacks);
    }
    let inks: BTreeSet<String> = declared.keys().cloned().collect();
    let read = |file: &str| std::fs::read_to_string(root.join("src").join(file)).unwrap();
    let components = functions(&read("components/mod.rs"));
    let mut drawn_by: BTreeMap<String, BTreeSet<String>> = components.iter().map(|(name, body)| (name.clone(), named_inks(body, &inks))).collect();
    if let Some(field) = drawn_by.get_mut("field") {
        field.extend(VISUALS.map(str::to_owned));
    }
    for _ in 0..components.len() {
        for (name, body) in &components {
            let inner: BTreeSet<String> = called(body, components.iter().map(|(n, _)| n).filter(|n| *n != name), &[" ", "("]).iter().flat_map(|n| through(n, body, &drawn_by)).collect();
            drawn_by.get_mut(name).unwrap().extend(inner);
        }
    }
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    let mut files: Vec<String> = Vec::new();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(root.join("src").join(&folder)).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{folder}{}", entry.file_name().into_string().unwrap());
            if entry.file_type().unwrap().is_dir() {
                folders.push(format!("{name}/"));
            } else if name.ends_with(".rs") {
                files.push(name);
            }
        }
    }
    files.sort();
    for file in files {
        if ["components/mod.rs", "style.rs"].contains(&file.as_str()) {
            continue;
        }
        for (name, body) in functions(&read(&file)) {
            let mut drawn = named_inks(&body, &inks);
            for component in called(&body, drawn_by.keys(), &["kit_ui::", "components::"]) {
                drawn.extend(through(&component, &body, &drawn_by));
            }
            if NATIVE.iter().any(|native| body.contains(native)) {
                drawn.extend(VISUALS.map(str::to_owned));
            }
            let sites: Vec<_> = SITES.iter().filter(|(f, n, ..)| *f == file && *n == name).collect();
            if drawn.is_empty() {
                continue;
            }
            seen.insert((file.clone(), name.clone()));
            let mut covered = BTreeSet::new();
            for (_, _, ground, listed) in sites {
                let at: Vec<String> = if listed.is_empty() { drawn.iter().cloned().collect() } else { listed.iter().map(|s| (*s).to_owned()).collect() };
                for ink in at {
                    if !drawn.contains(&ink) {
                        problems.push(format!("{file} {name} lists {ink} on {ground}, which it does not draw"));
                        continue;
                    }
                    if !declared[&ink].iter().any(|stack| stack.starts_with(&stack_of(ground))) {
                        problems.push(format!("{ink} is drawn by {file} {name} on {ground}, and its pairing does not declare that ground"));
                    }
                    covered.insert(ink);
                }
            }
            for ink in drawn.difference(&covered) {
                problems.push(format!("{file} {name} draws {ink} and no site says on what ground"));
            }
        }
    }
    for (file, name, ..) in SITES {
        if !seen.contains(&((*file).to_owned(), (*name).to_owned())) {
            problems.push(format!("{file} {name} is listed but draws no chrome ink"));
        }
    }
    problems.sort();
    problems.dedup();
    problems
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
    f64::from(theme.gate_report().text.iter().find(|ink| ink.name == name).unwrap_or_else(|| panic!("{name} is reported")).worst)
}

#[test]
fn light_analytics_selected_tab_clears_the_floor_over_the_ambient_backdrop() {
    use app_state::settings::{Scheme, Settings};
    use scene_style::Mode;
    let mut settings = Settings::default();
    settings.appearance.scheme = Scheme::Light;
    settings.appearance.contrast = *app_state::settings::CONTRAST.start();
    let theme = app_shell::style::theme(&settings, Mode::Light).unwrap();
    let styled = app_shell::style::styled(&theme, 1.0).unwrap();
    let (tokens, c) = (&styled.tokens, &styled.styles.chrome);
    let measured = worst_over_backdrop(tokens, &[tokens.colour(c.tab_track_band), tokens.colour(c.tab_selected_band)], tokens.colour(c.tab_selected_ink));
    assert!(measured >= 4.5, "the selected tab over the bare backdrop measures {measured}");
    assert!(reported(&theme, "chrome.tabSelectedInk") <= measured + 0.005, "the gate reports {} where the tab measures {measured}", reported(&theme, "chrome.tabSelectedInk"));
}

#[test]
fn chrome_ink_reports_include_the_theme_editor_plate_and_notice_ground() {
    use app_state::settings::Settings;
    use scene_style::Mode;
    let mut settings = Settings::default();
    settings.appearance.glass = 100.0;
    settings.appearance.chrome_glass = 100.0;
    let theme = app_shell::style::theme(&settings, Mode::Dark).unwrap();
    let styled = app_shell::style::styled(&theme, 1.0).unwrap();
    let (tokens, c) = (&styled.tokens, &styled.styles.chrome);
    let plate = tokens.colour(c.overlay_plate);
    assert_eq!(plate.alpha, 1.0, "at glass 100 the theme editor's plate is opaque");
    let on_plate = f64::from(scene_style::contrast_ratio(tokens.colour(c.group_ink).srgb, plate.srgb));
    assert!(reported(&theme, "chrome.groupInk") <= on_plate + 0.005, "the group heading measures {on_plate} on the editor's plate; the gate reports {}", reported(&theme, "chrome.groupInk"));
    let ground = composite(tokens.colour(c.overlay_ground), [0.0; 3]);
    let band = tokens.colour(c.notice_band);
    let under = composite(band.with_alpha(band.alpha * c.notice_opacity), ground);
    let notice = ratio(composite(tokens.colour(c.notice_ink), under), under);
    assert!(reported(&theme, "chrome.noticeInk") <= notice + 0.005, "a warning measures {notice} on its opaque ground; the gate reports {}", reported(&theme, "chrome.noticeInk"));
}

#[test]
fn moving_only_the_sidebar_heading_back_to_panel_fails_its_ground_check() {
    let mut styles = family_styles();
    styles["chrome"]["groupInk"]["on"] = json!(["panel"]);
    let problems = site_problems(&styles);
    assert!(problems.iter().any(|p| p == "group_ink is drawn by chrome.rs nav_group on chrome, and its pairing does not declare that ground"), "{problems:#?}");
}

#[test]
fn sidebar_fill_follows_the_configured_chrome_material() {
    use app_state::settings::Settings;
    use scene_style::{GlassSurface, GlassTier, Mode};
    for (mode, chrome_glass) in [(Mode::Dark, 40.0), (Mode::Dark, 100.0), (Mode::Light, 40.0)] {
        let mut settings = Settings::default();
        settings.appearance.chrome_glass = chrome_glass;
        let styled = app_shell::style::styled(&app_shell::style::theme(&settings, mode).unwrap(), 1.0).unwrap();
        let tier = if styled.tokens.material(GlassSurface::Chrome).solid { GlassTier::Solid } else { GlassTier::Flat };
        let recipe = styled.tokens.glass(tier, GlassSurface::Chrome).tint;
        let drawn = egui::Color32::from_rgba_unmultiplied(recipe.srgb.r, recipe.srgb.g, recipe.srgb.b, scene_style::pack_alpha(recipe.alpha));
        let style = app_shell::style::egui_style(&styled.tokens, &styled.styles, false);
        assert_eq!((style.visuals.panel_fill, style.visuals.widgets.noninteractive.bg_fill), (drawn, drawn), "{mode:?} at chrome glass {chrome_glass}");
    }
    let source = include_str!("../src/style.rs");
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
    restored["appearance"]["backdrop"]["kind"] = json!({ "Image": "gone.png" });
    run.play(script([vec![frames(1), app(json!({ "Settings": restored })), frames(1), json!("settle"), frames(1)]]), &[]);
    let start_again = run.play(script([vec![frames(2), json!("settle"), frames(2)]]), &[]);
    assert!(notices(&start_again).iter().any(|text| text.contains("gone.png")), "a restored backdrop whose image is gone is reported at start: {:?}", notices(&start_again));
}

#[test]
fn reimporting_a_saved_theme_has_a_resolvable_duplicate_outcome() {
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
    let run = Run::new("frame-rates");
    let mut saved = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    saved["appearance"]["frame_rate"] = json!("Uncapped");
    let end = run.play(script([vec![frames(1), app(json!({ "Settings": saved })), app(json!({ "Go": { "Settings": "Appearance" } })), frames(3)]]), &[]);
    assert!(find(&end, app_shell::settings_page::UNCAPPED).is_some(), "Uncapped is offered, because the dashboard clock paces by the display's rate (shell::frame_rate)");
    assert!(include_str!("../src/shell.rs").contains("FrameRate::Uncapped => display"), "and Uncapped is the display's rate, not 60");
    for rate in ["30", "60", "120"] {
        assert!(find(&end, rate).is_some(), "{rate} is offered");
    }
}

#[test]
fn reusing_a_role_and_hour_cannot_reuse_the_previous_campaigns_countries_or_flag() {
    let run = Run::new("header-scope");
    let recording = run.recording("campaign");
    let settle = || vec![frames(2), json!("settle"), frames(2), json!("settle"), frames(2)];
    let end = run.play(script([opened(&recording), settle(), vec![app(json!({ "Campaign": [0, "Close"] })), frames(2)], opened(&recording), settle()]), &[]);
    assert_eq!(end["countriesAsked"], 2, "a campaign opened again in the same role and hour asks for its own countries: {}", end["countriesAsked"]);
}

#[test]
fn renaming_an_open_recording_repoints_subsequent_disk_reads() {
    use std::io::{BufRead, Write};
    let run = Run::new("repoint");
    let recording = run.recording("campaign");
    let own = own_copy(&run, &recording);
    let moved = run.dir.join("moved.battleplan");
    let steps = script([vec![json!({ "scratch": run.dir.to_string_lossy() })], opened(own.to_str().unwrap()), vec![json!({ "say": "ready" }), json!("wait-input"), app(json!({ "Campaign": [0, { "Moved": [moved.to_string_lossy()] }] })), frames(1), json!("settle"), frames(1), app(json!({ "Go": { "Settings": "Diagnostics" } })), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("moved.json") })]]);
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
    let run = Run::new("replaced-on-open");
    let recording = run.recording("campaign");
    let own = own_copy(&run, &recording);
    let other = run.dir.join("other.bin");
    std::fs::write(&other, vec![7u8; 4096]).unwrap();
    let end = run.play(script([vec![json!({ "replace-on-open": other.to_string_lossy() })], opened(own.to_str().unwrap())]), &[]);
    assert!(end["app"]["campaigns"][0]["state"] != "open", "a file replaced while it opened is not opened: {:#}", end["app"]["campaigns"][0]);
    assert!(end["app"]["campaigns"][0]["why"].as_str().unwrap_or("").contains(app_shell::io::CHANGED_WHILE_OPENING), "and says why: {:#}", end["app"]["campaigns"][0]);
}

#[test]
fn touching_another_content_variant_does_not_change_the_dashboard_store() {
    let run = Run::new("content-variant");
    let recording = run.recording("campaign");
    run.baked(&recording);
    let look = |name: &str| vec![app(json!({ "Go": { "Settings": "Diagnostics" } })), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path(name) }), app(json!({ "Go": "Analytics" })), frames(2)];
    let first = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2)], look("first.json")]), &[]);
    drop(first);
    let named = diagnostics_report(&run.snapshot("first.json"))["recordings"][0]["contentShown"].as_str().map(str::to_owned);
    assert!(named.is_some(), "the content variant shown is named: {:#}", diagnostics_report(&run.snapshot("first.json"))["recordings"]);
    for manifest in walk(&config(&run)).into_iter().filter(|path| path.extension().is_some_and(|ext| ext == "manifest")) {
        let bytes = std::fs::read(&manifest).unwrap();
        std::fs::write(&manifest, bytes).unwrap();
    }
    let steps = script([opened(&recording), vec![frames(2), json!("settle"), frames(2)], look("second.json")]);
    run.play(steps, &[]);
    assert_eq!(diagnostics_report(&run.snapshot("second.json"))["recordings"][0]["contentShown"].as_str().map(str::to_owned), named, "touching manifests does not change which variant is shown");
}

fn widget_centres(run: &Run, recording: &str) -> Vec<(u64, f64, f64)> {
    prepared_cache(run, recording);
    let probe = run.play(script([opened(recording), vec![frames(2), json!("settle"), frames(2)]]), &[]);
    assert!(notices(&probe).iter().all(|text| !text.starts_with(app_shell::chrome::PREPARING)), "the centres are measured on the page every later run draws: {:?}", notices(&probe));
    probe["dashboard"]["widgets"].as_array().unwrap().iter().filter(|w| w["hidden"] == false && w["shown"][3].as_f64().unwrap() < 780.0).map(|w| {
        let r: Vec<f64> = w["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        (w["placement"].as_u64().unwrap(), (r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0)
    }).collect()
}

#[test]
fn losing_the_surface_or_leaving_the_window_finishes_pointer_capture() {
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
    let run = Run::new("slash-field");
    let recording = run.recording("campaign");
    fixture::install(&run);
    let focused = |snapshot: &Value| snapshot["accessibility"].as_array().unwrap().iter().find(|n| n["focused"] == true).map(|n| n["label"].as_str().unwrap_or("").to_owned());
    let end = run.play(script([vec![frames(1), json!({ "press": "Settings" }), frames(2), json!({ "press": "Recordings Folder" }), frames(2), json!({ "text": "/" }), json!({ "key": { "name": "Slash" } }), frames(2)]]), &[]);
    assert_eq!(focused(&end).as_deref(), Some("Recordings Folder"), "the slash stays in the folder field: {:#}", end["app"]["input"]);
    let probe = run.play(script([opened(&recording)]), &[]);
    let placement = probe["app"]["page"]["widgets"][0]["placement"].as_u64().unwrap();
    let end = run.play(script([opened(&recording), vec![app(json!({ "Frames": { "Open": [placement, "Settings"] } })), frames(2), json!({ "press": app_shell::arrange::TITLE }), frames(2), json!({ "text": "/" }), json!({ "key": { "name": "Slash" } }), frames(2)]]), &[]);
    assert_eq!(focused(&end).as_deref(), Some(app_shell::arrange::TITLE), "and in a popover field: {:#}", end["app"]["input"]);
}

#[test]
fn shortcuts_follow_the_actual_text_field_after_a_caret_click_or_button_focus() {
    let run = Run::new("caret-click");
    let focused = |snapshot: &Value| snapshot["accessibility"].as_array().unwrap().iter().find(|n| n["focused"] == true).map(|n| n["label"].as_str().unwrap_or("").to_owned());
    let end = run.play(script([vec![frames(1), json!({ "press": "Settings" }), frames(2), json!({ "press": "Recordings Folder" }), frames(2), json!({ "press": "Recordings Folder" }), frames(2), json!({ "text": "/" }), json!({ "key": { "name": "Slash" } }), frames(2)]]), &[]);
    assert_eq!(focused(&end).as_deref(), Some("Recordings Folder"), "a caret click inside the focused field keeps the slash in it: {:#}", end["app"]["input"]);
    let end = run.play(script([vec![frames(1), json!({ "key": { "name": "Tab" } }), frames(2), json!({ "snapshot": run.path("button.json") }), json!({ "key": { "name": "Slash" } }), frames(2)]]), &[]);
    let button = run.snapshot("button.json");
    let on = button["accessibility"].as_array().unwrap().iter().find(|n| n["focused"] == true).map(|n| n["role"].as_str().unwrap_or("").to_owned());
    assert_eq!(on.as_deref(), Some("Button"), "the keyboard focus is on a button: {:#}", button["accessibility"]);
    assert_eq!(end["app"]["input"]["focus"], json!({ "Text": "Search" }), "a focused button does not hold back the find shortcut: {:#}", end["app"]["input"]);
}

#[test]
fn motion_after_button_up_in_one_batch_cannot_move_the_dropped_widget() {
    use app_shell::arrange::*;
    let run = Run::new("drop-then-move");
    let recording = run.recording("campaign");
    prepared_cache(&run, &recording);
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
    use app_shell::arrange::*;
    let run = Run::new("drop-position");
    let recording = run.recording("campaign");
    prepared_cache(&run, &recording);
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
    let run = Run::new("click-then-move");
    let probe = run.play(script([vec![app(json!({ "Go": "Map" })), frames(2)]]), &[]);
    let (settings, map) = (centre(&probe, "Settings"), centre(&probe, "Campaign Map"));
    let end = run.play(script([vec![app(json!({ "Go": "Map" })), frames(2), json!({ "click": { "x": settings.0, "y": settings.1 } }), json!({ "move": { "x": map.0, "y": map.1 } }), frames(2)]]), &[]);
    assert!(end["app"]["location"].to_string().contains("Settings"), "the click on Settings opens Settings although the pointer moved on to Campaign map in the same batch: {}", end["app"]["location"]);
}

#[test]
fn a_press_dragged_off_a_control_and_released_on_another_in_one_batch_clicks_neither() {
    let run = Run::new("press-drag-release");
    let probe = run.play(script([vec![app(json!({ "Go": "Map" })), frames(2)]]), &[]);
    let (settings, map) = (centre(&probe, "Settings"), centre(&probe, "Campaign Map"));
    let end = run.play(script([vec![app(json!({ "Go": "Map" })), frames(2), json!({ "down": { "x": map.0, "y": map.1 } }), json!({ "up": { "x": settings.0, "y": settings.1 } }), frames(2)]]), &[]);
    assert_eq!(end["app"]["location"], json!("Map"), "a press on Campaign map released on Settings does not open Settings");
}

fn play_failing_save(run: &Run, steps: Value, extra: &[&str]) -> Value {
    let out = run.attempt(steps, &run.dir.join("end.json"), extra);
    let said = said(&out);
    assert!(!out.status.success() && said.contains(app_shell::shell::NOT_SAVED), "the run ends by naming the save that failed: {said}");
    run.snapshot("end.json")
}

#[test]
fn native_clicks_hit_the_drawn_control_at_double_interface_scale() {
    for scale in [150, 200] {
        let run = Run::new(&format!("native-scale-{scale}"));
        let mut scaled = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
        scaled["map"]["interface_scale"] = json!(scale);
        let script_path = run.dir.join("native.json");
        let steps = script([vec![json!({ "scratch": run.dir.to_string_lossy() }), app(json!({ "Go": "Map" })), frames(2), app(json!({ "Settings": scaled })), frames(10), json!({ "os-click": "Settings" }), frames(10), json!({ "snapshot": run.path("clicked.json") }), app(json!({ "Leave": "Close" })), frames(2)]]);
        std::fs::write(&script_path, serde_json::to_vec(&steps).unwrap()).unwrap();
        let elsewhere = run.dir.join("elsewhere");
        let mut command = Command::new(battleplan());
        command.arg("--data").arg(run.data()).arg("--script").arg(&script_path).arg("--size").arg("1280x800");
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
    let node = |depth: u64, role: &str, label: Option<&str>, value: Option<&str>| json!({ "depth": depth, "role": role, "label": label, "value": value });
    let tree = vec![
        node(5, "GenericContainer", None, None),
        node(6, "Button", Some("Settings sidebar row"), None),
        node(6, "GenericContainer", None, None),
        node(7, "CheckBox", Some("Before the themes"), None),
        node(7, "Label", None, Some("Themes")),
        node(8, "TextRun", None, Some("Themes")),
        node(7, "Slider", Some("Glass"), None),
        node(5, "CheckBox", Some("Outside the page"), None),
    ];
    assert_eq!(appearance_controls(&tree), ["Before the themes", "Glass"], "the whole page is enumerated, and nothing outside it");
}

#[test]
fn a_previous_diagnostics_visit_cannot_overwrite_the_current_cache_measurement() {
    for seed in [1u64, 2, 3, 4] {
        let run = Run::new(&format!("diagnostics-visits-{seed}"));
        let go = |section: &str| app(json!({ "Go": { "Settings": section } }));
        let steps = script([vec![frames(1), json!("hold-pool"), go("Diagnostics"), frames(1), go("Folders"), frames(1), go("Diagnostics"), frames(1), json!("release-pool"), json!({ "scramble": seed }), frames(2), json!("settle"), frames(2)]]);
        let end = run.play(steps, &[]);
        let cache = &diagnostics_report(&end)["cache"];
        assert_eq!(cache["visit"], 2, "seed {seed}: the shown measurement is the current visit's: {cache:#}");
    }
}

#[test]
fn shipping_script_steps_preserve_recordings_and_protected_sources_and_destinations() {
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
    assert!(first.wait_with_output().unwrap().status.success());
    let refused = crate::said(&second);
    assert!(!second.status.success() && refused.contains(app_shell::io::IN_USE), "a second instance on the same documents is refused: {refused}");
}

#[test]
fn publishing_output_cannot_replace_the_active_instance_lock() {
    let run = Run::new("lock-output");
    let folder = config(&run);
    for name in ["instance.lock", "settings.lock"] {
        let out = run.attempt(script([vec![frames(1), json!({ "snapshot": folder.join(name).to_string_lossy() })]]), &run.dir.join("end.json"), &[]);
        assert!(!out.status.success() && said(&out).contains(app_shell::publish::COORDINATION), "{name} is not a destination: {}", said(&out));
    }
}

#[test]
fn retrying_the_recreated_library_root_restores_recursive_notifications() {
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

#[test]
fn replace_on_open_preserves_an_unopened_capture_in_the_default_profile() {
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
    let run = Run::new("idle-before-close");
    let mut changed = serde_json::to_value(app_state::settings::Settings::default()).unwrap();
    changed["appearance"]["scheme"] = json!("Light");
    let idle = json!({ "frames": { "count": 1, "dt": app_state::leaving::FINISH_SECONDS + 1.0 } });
    let closing = run.dir.join("closing.json");
    let steps = script([vec![frames(1), json!("hold-pool"), app(json!({ "Settings": changed })), frames(5), idle, app(json!({ "Leave": "Close" })), frames(1), json!({ "snapshot": closing.to_string_lossy() }), json!("release-pool"), frames(60)]]);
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
    dashboard_base::test_fixtures::bakeable_army_recording(&path, dashboard_core::test_fixtures::CAMPAIGN, 48, &armies);
    path.to_string_lossy().into_owned()
}
fn custom_page(placements: Vec<app_state::layout::Placement>) -> app_state::layout::PagesDocument {
    use app_state::layout::{Catalogue, PageId};
    let mut document = Catalogue::default().document();
    let page = &mut document.pages[0];
    page.id = PageId("custom".into());
    page.label = "Custom".into();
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
    use app_state::layout::Cell;
    use app_shell::header::FIND_COUNTRY;
    let run = Run::new("choose-country-prompt");
    let recording = run.recording("campaign");
    prepared_cache(&run, &recording);
    pages_file(&run, &custom_page(vec![place_view("factories", "country", 1, Cell { x: 0, y: 0, w: 6, h: 10 })]));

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
            .any(|n| [n["label"].as_str(), n["value"].as_str()].into_iter().flatten().any(|text| text.contains("Narnia") && text.contains("isn’t in this recording"))),
        "searching an unknown country names it explicitly"
    );

    assert!(end["popover"].is_null(), "picking a country closes the popover");
    assert_eq!(widget(&end, 1)["body"], "picture", "the tile now draws its data: {:#}", widget(&end, 1));
    let sem_names: Vec<&str> = widget(&end, 1)["semantics"].as_array().unwrap().iter().filter_map(|n| n["name"].as_str()).collect();
    assert!(sem_names.iter().any(|n| n.contains("Zedland")), "the drawn tile names Zedland: {sem_names:?}");
}

#[test]
fn the_header_country_reaches_unpinned_cards_while_pinned_cards_and_multi_country_views_stay_put() {
    use app_state::layout::{Cell, OptionValue};
    use app_shell::header::HEADER;
    let run = Run::new("header-reaches-cards");
    let recording = run.recording("campaign");
    prepared_cache(&run, &recording);
    let table = place_view("army-size", "table", 1, Cell { x: 0, y: 0, w: 6, h: 10 });
    let following = place_view("factories", "country", 2, Cell { x: 6, y: 0, w: 6, h: 10 });
    let mut pinned = place_view("factories", "country", 3, Cell { x: 0, y: 10, w: 6, h: 10 });
    pinned.options.insert("country".into(), OptionValue::Country(Some("ZZB".into())));
    let multi = place_view("factories", "race", 4, Cell { x: 6, y: 10, w: 6, h: 10 });
    pages_file(&run, &custom_page(vec![table, following, pinned, multi]));

    let probe = run.play(script([opened(&recording), vec![json!({ "resize": [1280, 1200] }), frames(2), json!("settle"), frames(2), json!("settle"), frames(2)]]), &[]);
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

    let steps = script([
        opened(&recording),
        vec![
            json!({ "resize": [1280, 1200] }), frames(2), json!("settle"), frames(2), json!("settle"), frames(2),
            json!({ "click": { "x": rx, "y": ry } }), frames(2), json!("settle"), frames(2), json!("settle"), frames(2),
        ],
    ]);
    let end = run.play(steps, &[]);
    assert!(find(&end, &format!("{HEADER}: Zedland (ZZA)")).is_some(), "clicking Zedland in the table picks Zedland in the header");
    assert_eq!(widget(&end, 2)["body"], "picture", "the unpinned card receives Zedland from the header: {:#}", widget(&end, 2));
    let following_names: Vec<&str> = widget(&end, 2)["semantics"].as_array().unwrap().iter().filter_map(|n| n["name"].as_str()).collect();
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
    use app_state::layout::Cell;
    use app_shell::arrange::{TITLE, ZOOM};
    let run = Run::new("title-and-zoom");
    let recording = run.recording("campaign");
    prepared_cache(&run, &recording);
    pages_file(&run, &custom_page(vec![place_view("factories", "race", 1, Cell { x: 0, y: 0, w: 8, h: 10 })]));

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
fn failure_details_open_readable_and_copyable_from_a_failed_widget() {
    use app_state::layout::Cell;
    let run = Run::new("failure-details");
    let recording = run.recording("campaign");
    pages_file(&run, &custom_page(vec![place_view("factories", "lines", 1, Cell { x: 0, y: 0, w: 6, h: 10 })]));
    let missing_baker = run.path("no-such-baker");

    let probe = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2), json!("settle"), frames(2)]]), &["--baker", &missing_baker]);
    assert_eq!(widget(&probe, 1)["body"], "failed-retry", "missing baker puts the widget in Failed: {:#}", widget(&probe, 1));
    let details = widget(&probe, 1)["semantics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["role"] == "Button" && n["name"] == "Details")
        .expect("Details button on failed widget");
    let db: Vec<f64> = details["shown"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let (dx, dy) = ((db[0] + db[2]) / 2.0, (db[1] + db[3]) / 2.0);

    let steps = script([
        opened(&recording),
        vec![
            frames(2), json!("settle"), frames(2), json!("settle"), frames(2),
            json!({ "click": { "x": dx, "y": dy } }), frames(2),
            json!({ "snapshot": run.path("modal.json") }),
            json!({ "press": "Copy Details" }), frames(2),
            json!({ "press": "Close Details" }), frames(2),
        ],
    ]);
    let end = run.play(steps, &["--baker", &missing_baker]);
    let modal = run.snapshot("modal.json");
    assert!(find(&modal, "Copy Details").is_some(), "clicking Details opens the failure detail modal");
    let copied = end["copied"].as_str().expect("Copy details copies the technical detail");
    assert!(!copied.trim().is_empty(), "copied failure detail is non-empty");
    assert!(find(&end, "Copy Details").is_none(), "Close details dismisses the modal");
}

#[test]
fn tables_scroll_down_with_the_wheel_take_typeahead_letters_and_copy_on_ctrl_c() {
    use app_state::layout::{Cell, OptionValue};
    let run = Run::new("table-wheel-keys");
    let recording = twenty_armies(&run);
    let mut table = place_view("army-size", "table", 1, Cell { x: 0, y: 0, w: 6, h: 7 });
    table.options.insert("top".into(), OptionValue::Count(Some(20)));
    pages_file(&run, &custom_page(vec![table]));
    prepared(&run, &recording);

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
            json!({ "wheel": { "x": wx, "y": wy, "dy": -2.0, "unit": "line" } }), frames(2),
            json!({ "snapshot": run.path("scrolled_lines.json") }),
            json!({ "click": { "x": name_x, "y": wy } }), frames(1),
            json!({ "key": { "name": "Home" } }), frames(1),
            json!({ "key": { "name": "J" } }), frames(2),
            json!({ "snapshot": run.path("keyed.json") }),
            json!({ "frames": { "count": 1, "dt": 1.5 } }),
            json!({ "text": "t" }), frames(2),
            json!({ "snapshot": run.path("typed.json") }),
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
    use app_shell::chrome::SEARCH;
    use app_shell::settings_page::{COPY, DIAGNOSTICS};
    let run = Run::new("copy-diagnostics-clean");
    let recording = run.recording("campaign");
    let steps = script([
        opened(&recording),
        vec![
            json!({ "press": SEARCH }), frames(1),
            json!({ "text": "secret-campaign-query" }), frames(2),
            json!({ "press": "Settings" }), frames(2),
            json!({ "press": DIAGNOSTICS }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("shown.json") }),
            json!({ "press": COPY }), frames(2),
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
    dashboard_base::test_fixtures::bakeable_forked_recording(path, b"campaign-forked", 48, 24, 10);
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
    let run = Run::new("fork");
    let path = run.dir.join("forked.battleplan");
    forked(&path);
    let recording = path.to_string_lossy().into_owned();
    fixture::install(&run);
    run.baked(&recording);
    let probe = run.play(script([opened(&recording), vec![frames(2), json!("settle"), frames(2)]]), &[]);
    let held = branches(&probe);
    assert_eq!(held.len(), 2, "a reload to an earlier hour forks the recording: {held:#?}");
    let main = held.iter().find(|branch| branch["main"] == true).expect("one history is the main one");
    let left = held.iter().find(|branch| branch["main"] == false).expect("and one was left behind");
    let (main_id, left_id) = (main["id"].as_u64().unwrap(), left["id"].as_u64().unwrap());
    assert_eq!(shown_branch(&probe), Some(main_id), "the main history is shown first");
    let title = labelled(&probe, app_shell::chrome::HISTORY).first().map(|label| (*label).to_owned()).expect("the transport offers the recording's histories");
    assert!(labels(&probe).iter().any(|label| label.starts_with("Fork · ")), "the fork is marked on the timeline at its date: {:?}", labels(&probe));

    let hours = |branch: &Value, key: &str| i32::try_from(branch[key].as_i64().unwrap()).unwrap();
    let listed: Vec<app_state::session::Branch> = held.iter().map(|branch| app_state::session::Branch { id: branch["id"].as_u64().unwrap(), extent: playback_clock::Extent { first: hours(branch, "first"), last: hours(branch, "last") }, gaps: Vec::new(), fork: branch["fork"].as_i64().map(|hour| i32::try_from(hour).unwrap()), joins: Vec::new(), main: branch["main"] == true }).collect();
    let rows = app_shell::chrome::history_labels(&listed);
    let left_row = app_shell::chrome::history_row(listed.iter().find(|branch| branch.id == left_id).unwrap(), &rows);
    let hour_30 = vec![app(json!({ "Playback": { "Seek": 30 } })), frames(2), json!("settle"), frames(2)];
    let choose = vec![json!({ "press": title }), frames(2), json!({ "press": left_row }), frames(2), json!("settle"), frames(2)];
    let bakes = vec![json!("wait-bakes"), json!("settle"), frames(2), json!("wait-bakes"), json!("settle"), frames(2)];
    let steps = script([opened(&recording), hour_30.clone(), bakes.clone(), vec![json!({ "snapshot": run.path("main.json") })], choose, hour_30, bakes.clone(), vec![json!({ "snapshot": run.path("chosen.json") }), app(json!({ "Go": "Map" })), frames(2), json!({ "snapshot": run.path("chosen-map.json") }), app(json!({ "Go": "Analytics" })), frames(2), app(json!({ "Leave": "Close" })), frames(2), json!("settle"), frames(2)]]);
    let extra: Vec<&str> = Vec::new();
    run.play(steps, &extra);
    let chosen = run.snapshot("chosen.json");
    assert_eq!(shown_branch(&chosen), Some(left_id), "the history chosen in the transport is shown: {:#}", chosen["app"]["shown"]);
    assert_eq!(chosen["app"]["playback"]["branch"].as_u64(), Some(left_id), "the one clock plays it");
    assert!(chosen["map"]["given"].is_null(), "no map is made while none is on screen: {:#}", chosen["map"]);
    let chosen_map = run.snapshot("chosen-map.json");
    let given = &chosen_map["map"]["given"];
    assert_eq!(given["branch"].as_u64(), Some(left_id), "the map is given the same selection: {given:#}");
    assert_eq!(given["pieces"], json!([[1, 0, 47]]), "and the history it holds is the one left behind, hour 30 from the first play: {given:#}");
    {
        assert_eq!(military_at(&run.snapshot("main.json"), "Zedland", 30), Some(16), "before the choice the dashboard reads the main history, reloaded at hour 24");
        assert_eq!(military_at(&chosen, "Zedland", 30), Some(6), "the dashboard reads the value unique to the left-behind history at hour 30: {:#}", chosen["dashboard"]["widgets"]);
    }

    let again_map = run.play(script([vec![frames(2), json!("settle"), frames(2), json!("settle"), frames(2)], bakes, vec![json!({ "snapshot": run.path("again.json") }), app(json!({ "Go": "Map" })), frames(2)]]), &extra);
    let again = run.snapshot("again.json");
    assert_eq!(shown_branch(&again), Some(left_id), "reopening the app resumes the history chosen: {:#}", again["app"]["shown"]);
    assert_eq!(again["app"]["playback"]["hour"].as_i64(), Some(30), "at the hour it was left at");
    assert_eq!(again["app"]["playback"]["playing"], false, "paused");
    assert_eq!(again_map["map"]["given"]["pieces"], json!([[1, 0, 47]]), "and the map holds that history again");
    {
        assert_eq!(military_at(&again, "Zedland", 30), Some(6), "and the dashboard reads it again");
    }
}

#[test]
fn one_click_in_the_library_shows_the_campaign_clicked() {
    let run = Run::new("one-click");
    let folder = run.dir.join("library");
    std::fs::create_dir_all(&folder).unwrap();
    synthetic_of(&folder.join("alpha.battleplan"), b"campaign-alpha");
    synthetic_of(&folder.join("bravo.battleplan"), b"campaign-bravo");
    let lib = folder.to_string_lossy().into_owned();
    let steps = script([
        vec![app(json!({ "Go": "Map" })), frames(1), json!("settle"), frames(2), json!({ "press": "alpha" }), frames(1), json!("settle"), frames(2), json!({ "snapshot": run.path("alpha.json") })],
        vec![json!({ "press": "bravo" }), frames(1), json!("settle"), frames(2)],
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
        vec![json!({ "press": app_shell::chrome::SEARCH }), frames(1), json!({ "text": "zz-none" }), frames(2), json!({ "snapshot": run.path("nomatch.json") })],
    ]);
    run.play(steps, &["--library", &lib, "--game", &run.path("no-game"), "--user", &run.path("no-user")]);
    let listed = run.snapshot("listed.json");
    let readable: Vec<&str> = listed["app"]["library"]["entries"].as_array().unwrap().iter().map(|entry| entry["name"].as_str().unwrap()).collect();
    assert_eq!(readable, ["north", "north"], "both healthy recordings are listed beside the bad file: {:#}", listed["app"]["library"]);
    assert!(labels(&listed).iter().any(|label| label.starts_with(&app_shell::chrome::unreadable("truncated.battleplan", ""))), "the bad file is named: {:?}", labels(&listed));
    assert!(find(&listed, app_shell::chrome::READ_AGAIN).is_some(), "and the folder can be read again");
    let names: Vec<String> = labels(&listed).into_iter().filter(|label| label.starts_with("north")).collect();
    assert!(names.contains(&twin) && names.len() >= 2 && names.iter().collect::<std::collections::BTreeSet<_>>().len() == names.len(), "two recordings of one name are told apart: {names:?}");
    assert!(run.snapshot("opened.json")["app"]["shown"]["path"].as_str().is_some_and(|path| path.replace('\\', "/").ends_with("older/north.battleplan")), "the one chosen opens");
    assert!(find(&run.snapshot("nomatch.json"), &app_shell::chrome::no_match("zz-none")).is_some(), "a search with no matches says so");

    let empty = run.dir.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let rescan = vec![app(json!({ "Go": "Map" })), frames(1), json!("settle"), json!({ "until": { "label": app_shell::chrome::EMPTY_FOLDER, "frames": 6000 } }), json!({ "snapshot": run.path("blank.json") }), json!("hold-pool"), app(json!({ "Library": "Refresh" })), frames(2), json!({ "snapshot": run.path("held.json") }), json!("release-pool"), frames(1), json!("settle"), frames(1)];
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
fn back_from_settings_returns_to_the_page_it_was_entered_from() {
    let run = Run::new("back");
    let recording = run.recording("campaign");
    let end = run.play(script([opened(&recording), vec![json!({ "press": "Settings" }), frames(2), json!({ "press": "Appearance" }), frames(2), json!({ "press": app_shell::settings_page::BACK }), frames(2)]]), &[]);
    assert_eq!(end["app"]["location"], "Analytics", "Back to the campaign returns to the dashboard it left");
}

fn military_at(snapshot: &Value, country: &str, hour: i64) -> Option<i64> {
    snapshot["dashboard"]["widgets"].as_array()?.iter().flat_map(|widget| widget["semantics"].as_array().into_iter().flatten()).find_map(|node| {
        let spoken = node["value"].as_str().filter(|_| node["name"] == country && node["hour"] == hour)?;
        spoken.split(", ").find_map(|part| part.strip_prefix("Arms Works "))?.split(' ').next()?.parse().ok()
    })
}

#[test]
fn a_faction_chosen_from_the_recording_draws_its_goals_is_named_when_gone_by_the_hour_and_is_kept_across_a_restart() {
    use app_state::layout::Cell;
    let run = Run::new("faction-choice");
    let recording = run.dir.join("factions.battleplan");
    dashboard_base::test_fixtures::bakeable_faction_recording(&recording, b"campaign-factions", 48, 30);
    let recording = recording.to_string_lossy().into_owned();
    let view = catalogue::view("faction-goals", "default").expect("the faction goals view is listed");
    let mut instances = view.sources(&view.options(Vec::new()).unwrap()).unwrap();
    instances.push(dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()));
    let registered = instances.iter().map(|instance| catalogue::dataset(instance.name()).unwrap_or_else(|| panic!("{} is registered", instance.name()))).collect();
    let cache = timeline::Cache::new(&run.data().join(platform::Layout::CURRENT.app_folder()), u64::MAX).unwrap();
    let store = bake_app::open(Path::new(&recording), None, None).unwrap();
    let plan = bake::Plan { instances, from: None, through: None, workers: 1, registered };
    let baked = bake::bake(&store, &cache, &plan, &|_| {}, &std::sync::atomic::AtomicBool::new(false));
    assert!(matches!(baked.ended, bake::Ended::Complete), "the bake of the faction campaign failed: {:?}", baked.ended);
    drop(store);
    pages_file(&run, &custom_page(vec![place_view("faction-goals", "default", 1, Cell { x: 0, y: 0, w: 8, h: 10 })]));
    let at = |hour: i32| vec![app(json!({ "Playback": { "Seek": hour } })), frames(2), json!("settle"), frames(2), json!("settle"), frames(2)];
    let rows = |snapshot: &Value| -> Vec<(String, String, String)> {
        widget(snapshot, 1)["semantics"].as_array().unwrap().iter().map(|node| (node["role"].as_str().unwrap_or_default().to_owned(), node["name"].as_str().unwrap_or_default().to_owned(), node["value"].as_str().unwrap_or_default().to_owned())).collect()
    };
    let (roads, ports) = ("40%", "65%");
    let shows = |snapshot: &Value, progress: &str| {
        let nodes = rows(snapshot);
        nodes.iter().any(|(role, name, _)| role == "Row" && name == app_shell::missing::DATA_MISSING) && nodes.iter().any(|(role, name, value)| role == "Cell" && name == "Progress" && value == progress)
    };
    let spoken = |snapshot: &Value, text: &str| labels(snapshot).iter().any(|label| label.contains(text));

    let steps = script([
        opened(&recording),
        at(10),
        vec![json!({ "snapshot": run.path("unchosen.json") })],
        vec![app(json!({ "Header": [0, { "Pick": { "tag": "ZZA", "slot": 7 } }] })), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("following.json") })],
        vec![app(json!({ "Header": [0, "Follow"] })), frames(2), json!("settle"), frames(2)],
        vec![json!({ "a11y-click": "Choose Country" }), frames(2), json!({ "snapshot": run.path("opened.json") })],
        vec![json!({ "press": "Find a faction" }), frames(1), json!({ "text": "bex" }), frames(2), json!({ "snapshot": run.path("searched.json") })],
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
    assert_eq!(opened_snap["popover"].as_u64(), Some(1), "the tile's Choose country opens its chooser: {:#}", opened_snap["intents"]);
    assert!(find(&opened_snap, "Find a faction").is_some(), "the one chooser offers the faction search beside the country's");
    assert!(find(&opened_snap, "Zenith Accord").is_some() && find(&opened_snap, "Bexmark Compact").is_some(), "every faction of the hour is listed by its recorded name: {:?}", labels(&opened_snap));
    let follow = find(&opened_snap, "Follow header country’s faction").expect("unset, the faction row that follows the header is offered");
    assert!(follow["actions"].as_array().unwrap().iter().any(|action| action == "Click"), "and is a control the accessibility tree can press: {follow:#}");
    let searched = run.snapshot("searched.json");
    assert!(find(&searched, "Bexmark Compact").is_some() && find(&searched, "Zenith Accord").is_none(), "a search keeps only the factions whose names match: {:?}", labels(&searched));

    let chosen = run.snapshot("chosen.json");
    assert!(chosen["popover"].is_null(), "choosing one faction closes the chooser");
    assert_eq!(widget(&chosen, 1)["body"], "picture", "the chosen faction draws without a country: {:#}", widget(&chosen, 1));
    assert!(shows(&chosen, ports) && !shows(&chosen, roads), "the chosen faction's goals, not the header's faction's: {:?}", rows(&chosen));
    assert_eq!(written_pages(&run)["pages"][0]["layouts"][0]["placements"][0]["options"]["faction"], json!({ "Row": "faction#2" }), "the saved choice is the faction's key");

    assert_eq!(widget(&gone, 1)["body"], "not-recorded", "a faction dissolved by the hour is a named state: {:#}", widget(&gone, 1));
    assert_eq!(widget(&gone, 1)["reason"], "Faction faction#2 is not in this recording at this hour, so this view draws nothing", "naming its key, and never another faction");
    assert!(!shows(&gone, roads), "no other faction's goals stand in");

    let restarted = run.play(script([opened(&recording), at(10), vec![json!({ "a11y-click": "Configure Faction goals" }), frames(2)]]), &[]);
    assert_eq!(widget(&restarted, 1)["body"], "picture", "after a restart the choice is kept: {:#}", widget(&restarted, 1));
    assert!(shows(&restarted, ports), "and draws the chosen faction's goals: {:?}", rows(&restarted));
    assert!(spoken(&restarted, "Bexmark Compact") && find(&restarted, "Change faction…").is_some(), "the tile's option editor lists the faction like any other option: {:?}", labels(&restarted));
}

#[test]
fn the_header_country_picker_searches_navigates_with_keyboard_and_picks_a_country() {
    use app_shell::header::{FIND_COUNTRY, FOLLOW_PLAYER, HEADER, PLAYER};
    let run = Run::new("header-country-picker");
    let recording = run.recording("campaign");
    prepared_cache(&run, &recording);
    let steps = script([
        opened(&recording),
        vec![
            frames(2), json!("settle"), frames(2),
            json!({ "press": format!("{HEADER}: {PLAYER}") }), frames(2),
            json!({ "snapshot": run.path("opened.json") }),
            json!({ "text": "Ze" }), frames(2),
            json!({ "snapshot": run.path("searched.json") }),
            json!({ "key": { "name": "ArrowDown" } }), frames(2),
            json!({ "key": { "name": "Enter" } }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("picked.json") }),
            json!({ "press": format!("{HEADER}: Zedland (ZZA)") }), frames(2),
            json!({ "key": { "name": "Escape" } }), frames(2),
        ],
    ]);
    let end = run.play(steps, &[]);
    let opened_snap = run.snapshot("opened.json");
    assert!(find(&opened_snap, FIND_COUNTRY).is_some(), "opening header country focuses its search field");
    assert!(find(&opened_snap, FOLLOW_PLAYER).is_some(), "Follow the player is offered as the first row");
    assert!(find(&opened_snap, "Zedland (ZZA)").is_some() && find(&opened_snap, "Bexmark (ZZB)").is_some(), "countries at the hour are listed");

    let searched = run.snapshot("searched.json");
    assert!(find(&searched, "Zedland (ZZA)").is_some() && find(&searched, "Bexmark (ZZB)").is_none(), "search filters by country name");

    let picked = run.snapshot("picked.json");
    assert!(find(&picked, &format!("{HEADER}: Zedland (ZZA)")).is_some(), "ArrowDown + Enter chooses Zedland in the header");
    assert!(find(&picked, FIND_COUNTRY).is_none(), "choosing closes the header country popover");

    assert!(find(&end, &format!("{HEADER}: Zedland (ZZA)")).is_some(), "Escape keeps the picked country");
    assert!(find(&end, FIND_COUNTRY).is_none(), "Escape closes the header country popover");
}

#[test]
fn a_multi_country_widget_picker_shows_chosen_list_plus_n_chip_and_stays_open() {
    use app_state::layout::Cell;
    let run = Run::new("multi-country-picker");
    let recording = run.recording("campaign");
    prepared_cache(&run, &recording);
    pages_file(&run, &custom_page(vec![place_view("factories", "lines", 1, Cell { x: 0, y: 0, w: 8, h: 10 })]));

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
            frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("initial.json") }),
            app(json!({ "Frames": { "Open": [1, "Countries"] } })), frames(2),
            json!({ "snapshot": run.path("opened.json") }),
            json!({ "press": "Zedland (ZZA)" }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("one.json") }),
            json!({ "press": "Bexmark (ZZB)" }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("two.json") }),
            json!({ "press": "Remove Zedland" }), frames(2), json!("settle"), frames(2),
            json!({ "snapshot": run.path("removed.json") }),
            json!({ "press": "Top" }), frames(2), json!("settle"), frames(2),
        ],
    ]);
    let end = run.play(steps, &[]);
    assert_eq!(chip_value(&run.snapshot("initial.json")).as_deref(), Some("Top 10"));

    let opened_snap = run.snapshot("opened.json");
    assert_eq!(opened_snap["popover"].as_u64(), Some(1));
    assert!(find(&opened_snap, "Choose").is_some() && find(&opened_snap, "Top").is_some() && find(&opened_snap, "Groups").is_some(), "the countries menu offers Top, Choose and Groups");

    let one = run.snapshot("one.json");
    assert_eq!(one["popover"].as_u64(), Some(1), "multi-country popover stays open after picking one country");
    assert!(find(&one, "Remove Zedland").is_some(), "chosen country appears in the chosen list with a remove button");
    assert_eq!(chip_value(&one).as_deref(), Some("Zedland"));

    let two = run.snapshot("two.json");
    assert_eq!(two["popover"].as_u64(), Some(1), "multi-country popover stays open after picking a second country");
    assert!(find(&two, "Remove Zedland").is_some() && find(&two, "Remove Bexmark").is_some());
    assert_eq!(chip_value(&two).as_deref(), Some("Zedland +1"), "several countries show the +N chip form");

    let removed = run.snapshot("removed.json");
    assert!(find(&removed, "Remove Zedland").is_none() && find(&removed, "Remove Bexmark").is_some());
    assert_eq!(chip_value(&removed).as_deref(), Some("Bexmark"));

    assert_eq!(chip_value(&end).as_deref(), Some("Top 10"), "switching to Top clears the chosen countries");
}

#[test]
fn the_time_menu_sets_every_mode_persists_range_and_refuses_outside_dates() {
    let run = Run::new("time-menu-modes");
    let recording = run.recording("campaign");
    fixture::install(&run);
    run.baked(&recording);
    let steps = script([
        opened(&recording),
        vec![app(json!({ "Frames": { "Open": [1, "Time"] } })), frames(2), json!({ "snapshot": run.path("open-live.json") })],
        vec![json!({ "press": "Pin To A Date…" }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("pinned.json") })],
        vec![json!({ "press": "Date Range…" }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("range.json") })],
        vec![
            app(json!({ "Frames": { "Set": [1, { "Time": { "Range": { "from": 4, "to": 24 } } }] } })),
            frames(2),
            json!("settle"),
            frames(2),
            json!({ "snapshot": run.path("range-set.json") }),
        ],
        vec![json!({ "press": "Whole Campaign" }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("campaign.json") })],
        vec![app(json!({ "Frames": { "Open": [1, "Time"] } })), frames(2), json!({ "press": "Live" }), frames(2), json!("settle"), frames(2), json!({ "snapshot": run.path("back-live.json") })],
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
    assert!(find(&open_live, "Live").is_some() && find(&open_live, "Whole Campaign").is_some() && find(&open_live, "Pin To A Date…").is_some() && find(&open_live, "Date Range…").is_some(), "{:?}", labels(&open_live));

    let pinned = run.snapshot("pinned.json");
    assert_eq!(pinned["popover"].as_u64(), Some(1), "choosing Pin To A Date keeps the time popover open");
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
    assert!(back_live["popover"].is_null(), "choosing Live closes the time popover");

    let outside_pin = run.snapshot("outside-pin.json");
    assert_eq!(widget(&outside_pin, 1)["body"], "not-recorded");
    assert_eq!(widget(&outside_pin, 1)["reason"], dashboard_engine::PINNED_OUTSIDE);

    assert_eq!(written_pages(&run)["pages"][0]["layouts"][0]["placements"][0]["time"], json!({ "Range": { "from": 4, "to": 24 } }));
    assert_eq!(widget(&end, 1)["body"], "picture");
}

#[test]
fn first_run_opens_folders_settings_and_dashboard_offers_one_game_folder_notice() {
    use app_shell::chrome::{GAME_FOLDER_NOTICE, OPEN_FOLDER_SETTINGS, SETUP_NOTE};
    use app_shell::settings_page::{DETECT_FOLDERS, WELCOME};
    let run = Run::new("first-run-folders");
    let recording = run.recording("campaign");
    let steps = script([
        vec![frames(2), json!({ "snapshot": run.path("start.json") })],
        opened(&recording),
        vec![json!({ "snapshot": run.path("dashboard.json") }), json!({ "press": OPEN_FOLDER_SETTINGS }), frames(2)],
    ]);
    let end = run.play(steps, &[]);
    let start = run.snapshot("start.json");
    assert_eq!(start["app"]["location"], json!({ "Settings": "Folders" }), "unset game folders open Settings > Folders on first run");
    assert!(labels(&start).iter().any(|l| l == WELCOME), "welcome notice is shown on first run: {:?}", labels(&start));
    assert!(find(&start, DETECT_FOLDERS).is_some(), "auto-detect button is offered");

    let dashboard = run.snapshot("dashboard.json");
    assert_eq!(dashboard["app"]["location"], json!("Analytics"));
    assert!(find(&dashboard, SETUP_NOTE).is_some(), "sidebar shows setup note while game folder is unset");
    assert!(labels(&dashboard).iter().any(|l| l == GAME_FOLDER_NOTICE), "dashboard shows one clear game folder notice");
    assert!(find(&dashboard, OPEN_FOLDER_SETTINGS).is_some(), "dashboard notice offers a button to open folder settings");
    assert_eq!(end["app"]["location"], json!({ "Settings": "Folders" }), "clicking Open folder settings opens Folders settings");

    let ready_game = run.dir.join("game");
    let ready_user = run.dir.join("user");
    std::fs::create_dir_all(&ready_game).unwrap();
    std::fs::create_dir_all(&ready_user).unwrap();
    let ready = run.play(script([vec![frames(2)]]), &["--game", &ready_game.to_string_lossy(), "--user", &ready_user.to_string_lossy()]);
    assert_eq!(ready["app"]["location"], json!("Map"), "when game and user folders are set, startup lands on the map");
}

#[test]
fn settings_navigation_lists_updates_and_search_jumps_to_matching_section() {
    use app_shell::settings_page::{DIAGNOSTICS, NOT_BUILT, SEARCH_SETTINGS};
    let run = Run::new("settings-nav-search");
    let steps = script([
        vec![frames(2), json!({ "snapshot": run.path("nav.json") })],
        vec![json!({ "press": "Updates" }), frames(2), json!({ "snapshot": run.path("updates.json") })],
        vec![
            json!({ "press": SEARCH_SETTINGS }),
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
    assert_eq!((focused["label"].as_str(), focused["value"].as_str()), (Some(SEARCH_SETTINGS), Some("fog")), "the search field keeps the keyboard and the query while results replace the sections: {focused:#}");
    assert!(labels(&typed).iter().any(|l| l == "Fog of war · Map"), "the matching setting is listed: {:?}", labels(&typed));
    let nav = run.snapshot("nav.json");
    for section in ["Folders", "Appearance", "Map", "Updates", DIAGNOSTICS] {
        assert!(find(&nav, section).is_some(), "settings sidebar lists {section}: {:?}", labels(&nav));
    }
    let updates = run.snapshot("updates.json");
    assert_eq!(updates["app"]["location"], json!({ "Settings": "Updates" }));
    assert!(labels(&updates).iter().any(|l| l == NOT_BUILT), "Updates shows NOT_BUILT in its section body");
    assert_eq!(end["app"]["location"], json!({ "Settings": "Graphics" }), "search Enter jumps to the matching Map section");
}

#[test]
fn empty_analytics_page_shows_empty_state_and_opens_widget_picker() {
    use app_shell::arrange::{ADD_PAGE, CLOSE_PICKER, SAVE};
    use app_shell::chrome::{ADD_WIDGETS, EMPTY_PAGE};
    let run = Run::new("empty-analytics-page");
    let recording = run.recording("campaign");
    let steps = script([
        opened(&recording),
        vec![json!({ "press": ADD_PAGE }), frames(2), json!({ "press": SAVE }), frames(3), json!({ "snapshot": run.path("empty.json") })],
        vec![json!({ "press": ADD_WIDGETS }), frames(3)],
    ]);
    let end = run.play(steps, &[]);
    let empty = run.snapshot("empty.json");
    assert!(labels(&empty).iter().any(|l| l == EMPTY_PAGE), "empty page shows the empty state title: {:?}", labels(&empty));
    assert!(find(&empty, ADD_WIDGETS).is_some(), "empty page offers Add widgets button");
    assert!(find(&end, CLOSE_PICKER).is_some(), "Add widgets enters edit mode and opens the widget picker: {:?}", labels(&end));
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR when it runs a test"))
}

fn battleplan() -> String {
    if let Some(path) = std::env::var_os("NEXTEST_BIN_EXE_battleplan").or_else(|| std::env::var_os("CARGO_BIN_EXE_battleplan")) {
        return path.to_string_lossy().into_owned();
    }
    let test = std::env::current_exe().expect("the test knows its own path");
    let profile = test.parent().and_then(std::path::Path::parent).expect("a test runs from target/<profile>/deps");
    profile.join(format!("battleplan{}", std::env::consts::EXE_SUFFIX)).to_string_lossy().into_owned()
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
    let image = std::fs::read(battleplan()).unwrap();
    let header = u32::from_le_bytes(image[0x3c..0x40].try_into().unwrap()) as usize;
    assert_eq!(&image[header..header + 4], b"PE\0\0");
    let subsystem = u16::from_le_bytes(image[header + 24 + 68..header + 24 + 70].try_into().unwrap());
    assert_eq!(subsystem, 2, "IMAGE_SUBSYSTEM_WINDOWS_GUI: Windows gives the program no console window of its own");
}

#[test]
fn help_and_a_bad_argument_reach_a_pipe_with_their_exit_status() {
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
    use std::io::Write;
    use std::os::windows::io::IntoRawHandle;
    use windows_sys::Win32::System::Console::{STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};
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
    let screen = plain(&in_a_pseudo_console(&["--exact", "console_parent_stand_in", "--nocapture", "--test-threads=1", "--", CONSOLE_PARENT]));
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
    let run = CommandLine::new("data-unicode");
    let refused = run.command().arg("data").arg("read").arg(run.0.join(not_unicode("campaign "))).arg("world.factories").output().unwrap();
    assert_eq!(refused.status.code(), Some(2), "{}", spoken(&refused.stderr));
    assert!(spoken(&refused.stderr).contains("every argument must be Unicode text"), "{}", spoken(&refused.stderr));
    assert!(refused.stdout.is_empty());
}

#[test]
fn data_output_into_a_closed_pipe_ends_without_a_panic() {
    let run = CommandLine::new("data-closed");
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let ended = run.command().args(["data", "datasets", "--json"]).stdout(writer).stderr(std::process::Stdio::piped()).output().unwrap();
    assert!(!spoken(&ended.stderr).contains("panicked"), "{}", spoken(&ended.stderr));
    assert!(matches!(ended.status.code(), Some(0 | 1)), "a closed reader ends the listing by its own status: {:?} {}", ended.status, spoken(&ended.stderr));
}

#[test]
fn the_worker_bakes_a_recording_at_a_long_non_ascii_path_with_spaces() {
    let run = CommandLine::new("worker-paths");
    let folder = (0..3).fold(run.0.clone(), |folder, depth| folder.join(format!("{depth} {} 戦役 Ünïcødé", "a folder with spaces ".repeat(4))));
    std::fs::create_dir_all(&folder).unwrap();
    let recording = folder.join("the campaign ü.battleplan");
    let cache = folder.join("cache with spaces ü");
    assert!(cache.as_os_str().len() > 260, "the paths are longer than MAX_PATH");
    synthetic(&recording);
    let baked = run.command().arg(app_shell::bake::WORKER).arg(&recording).arg("--cache").arg(&cache).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped()).output().unwrap();
    assert!(baked.status.success(), "{:?}: {}", baked.status, spoken(&baked.stderr));
    assert!(std::fs::read_dir(&cache).unwrap().next().is_some(), "the worker wrote its cache under the long path");
}

fn primary(config: &Path) -> app_shell::instance::Arrivals {
    match app_shell::instance::claim(config) {
        Ok(app_shell::instance::Claimed::Owner(owner)) => owner.serve(),
        Ok(app_shell::instance::Claimed::Running(_)) => panic!("nothing else holds {}", config.display()),
        Err(why) => panic!("{why}"),
    }
}

#[test]
fn a_second_battleplan_hands_its_recording_to_the_running_one_and_exits() {
    use app_shell::instance::Arrival;
    let run = CommandLine::new("second");
    let data = run.0.join("data");
    let arrivals = primary(&run.config());
    let here = run.0.join("戦役 Ünïcødé with spaces");
    std::fs::create_dir_all(&here).unwrap();
    let relative = Path::new("the campaign ü.battleplan");
    let second = run.command().arg("--data").arg(&data).arg("--recording").arg(relative).current_dir(&here).output().unwrap();
    assert!(second.status.success(), "the second launch hands over and exits: {:?} {}", second.status, spoken(&second.stderr));
    assert_eq!(arrivals.take(), [Arrival::Open(here.join(relative))], "the running one receives the path resolved where the second was started");

    let long = (0..3).fold(run.0.clone(), |folder, depth| folder.join(format!("{depth} {} 戦役", "a folder with spaces ".repeat(5)))).join("campaign.battleplan");
    assert!(long.as_os_str().len() > 260);
    let positional = run.command().arg("--data").arg(&data).arg(&long).output().unwrap();
    assert!(positional.status.success(), "{}", spoken(&positional.stderr));
    assert_eq!(arrivals.take(), [Arrival::Open(long)], "a file manager's positional path arrives unchanged");

    let bare = run.command().arg("--data").arg(&data).output().unwrap();
    assert!(bare.status.success(), "{}", spoken(&bare.stderr));
    assert_eq!(arrivals.take(), [Arrival::Activate], "a second launch without a recording raises the first");

    arrivals.refuse_when(|| true);
    let refused = run.command().arg("--data").arg(&data).arg("--recording").arg(here.join(relative)).output().unwrap();
    assert_eq!(refused.status.code(), Some(1), "a refused handoff exits non-zero");
    assert!(spoken(&refused.stderr).contains(app_shell::instance::CLOSING), "the second says why by name: {}", spoken(&refused.stderr));
    assert!(arrivals.take().is_empty());
}

#[test]
fn a_profile_held_without_an_endpoint_refuses_by_name() {
    let run = CommandLine::new("held");
    let config = run.config();
    let _held = app_shell::io::lock_profile(&config).unwrap().expect("the test holds the profile, as a headless run does");
    let refused = run.command().arg("--data").arg(run.0.join("data")).arg("--recording").arg(run.0.join("campaign.battleplan")).output().unwrap();
    assert_eq!(refused.status.code(), Some(1), "{}", spoken(&refused.stderr));
    assert!(spoken(&refused.stderr).contains(app_shell::io::IN_USE), "{}", spoken(&refused.stderr));
}
