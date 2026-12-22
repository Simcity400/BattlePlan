use crate::common;
use crate::common::map::Session;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;

const MODES: [&str; 4] = ["default", "states", "terrain", "diplomacy"];
const PROVINCES: [u32; 3] = [1, 3, 4];
const WHOLE_MAP: &str = "32,32,120";
const ADAPTER: &str = "the adapter lacks";

fn scrub(text: &str, roots: &[&Path]) -> String {
    roots.iter().fold(text.to_owned(), |text, root| {
        let native = root.display().to_string();
        text.replace(&native, "<dir>").replace(&native.replace('\\', "/"), "<dir>")
    })
}

fn number(value: &Value) -> String {
    value.as_i64().map_or_else(|| "none".to_owned(), |number| number.to_string())
}

fn layer_names(report: &Value) -> Vec<&str> {
    report["layers"].as_array().into_iter().flatten().filter_map(|layer| layer["name"].as_str()).collect()
}

fn described(report: &Value, counted: bool) -> (Vec<String>, BTreeSet<String>) {
    let layers = report["layers"].as_array().map_or(&[][..], Vec::as_slice);
    let name = |layer: &Value| layer["name"].as_str().unwrap_or_default().to_owned();
    let not_ready: Vec<String> = layers.iter().filter(|layer| layer["ready"] != true).map(name).collect();
    let stamped: Vec<String> = layers.iter().filter_map(|layer| Some(format!("{} {}", name(layer), layer["hour"].as_i64()?))).collect();
    let mut drawn = format!("layers drawn at hour {}: {} of {} ready", number(&report["layersHour"]), layers.len() - not_ready.len(), layers.len());
    if !not_ready.is_empty() {
        drawn.push_str(&format!(", not ready: {}", not_ready.join(", ")));
    }
    if !stamped.is_empty() {
        drawn.push_str(&format!("; holding an hour: {}", stamped.join(", ")));
    }
    let province = &report["province"];
    let mut lines = vec![
        format!(
            "shown hour {} in mode {}, the layers show {}: {}",
            number(&report["shown"]["hour"]["hour"]),
            report["mode"].as_str().unwrap_or_default(),
            report["modeShown"].as_str().unwrap_or("none"),
            report["modeLine"].as_str().unwrap_or_default()
        ),
        drawn,
        match (province.is_null(), province["painted"].as_str()) {
            (true, _) => "province under the camera: none".to_owned(),
            (false, Some(painted)) => format!("province under the camera: {}, painted by the mode: {painted}", number(&province["id"])),
            (false, None) => format!("province under the camera: {}, owner {} controller {}", number(&province["id"]), number(&province["owner"]), number(&province["controller"])),
        },
    ];
    if counted {
        let counters = &report["counters"];
        lines.push(format!(
            "counters at hour {}: {} land, {} naval, {} land combats, {} naval combats; {} with the game's question mark, {} with no place on the map",
            number(&counters["hour"]),
            number(&counters["land"]),
            number(&counters["naval"]),
            number(&counters["landCombats"]),
            number(&counters["navalCombats"]),
            number(&counters["questionMarked"]),
            number(&counters["unplaced"])
        ));
        for unit in counters["units"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            lines.push(format!("  counter: {unit}"));
        }
    } else {
        let counters = &report["counters"];
        let units: Vec<&str> = counters["units"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        lines.push(format!("counters in view at hour {}: {}", number(&counters["hour"]), if units.is_empty() { "none".to_owned() } else { units.join("; ") }));
    }
    let warnings = report["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|line| !line.contains(ADAPTER)).map(|line| line.replace('\n', "\\n")).collect();
    (lines, warnings)
}

struct Section {
    hour: i32,
    mode: &'static str,
    view: String,
    lines: Vec<String>,
    warnings: BTreeSet<String>,
}

fn joined<T: ToString>(values: &BTreeSet<T>) -> String {
    values.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
}

fn scope(sections: &[Section], holders: &[usize]) -> Option<String> {
    let hours: BTreeSet<i32> = holders.iter().map(|&at| sections[at].hour).collect();
    let modes: BTreeSet<&str> = holders.iter().map(|&at| sections[at].mode).collect();
    let views: BTreeSet<&str> = holders.iter().map(|&at| sections[at].view.as_str()).collect();
    let product = sections.iter().filter(|section| hours.contains(&section.hour) && modes.contains(section.mode) && views.contains(section.view.as_str())).count();
    if product != holders.len() {
        return None;
    }
    let mut parts = Vec::new();
    if hours.len() < sections.iter().map(|section| section.hour).collect::<BTreeSet<_>>().len() {
        parts.push(format!("hours {}", joined(&hours)));
    }
    if modes.len() < sections.iter().map(|section| section.mode).collect::<BTreeSet<_>>().len() {
        parts.push(format!("modes {}", joined(&modes)));
    }
    if views.len() < sections.iter().map(|section| section.view.as_str()).collect::<BTreeSet<_>>().len() {
        parts.push(format!("views {}", joined(&views)));
    }
    Some(if parts.is_empty() { "everywhere".to_owned() } else { parts.join("; ") })
}

fn document(first: &Value, sections: &[Section]) -> String {
    let mut holders: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (at, section) in sections.iter().enumerate() {
        for warning in &section.warnings {
            holders.entry(warning.as_str()).or_default().push(at);
        }
    }
    let mut scoped: Vec<(String, &str)> = Vec::new();
    let mut scattered: BTreeSet<&str> = BTreeSet::new();
    for (warning, at) in &holders {
        match scope(sections, at) {
            Some(scope) => scoped.push((scope, *warning)),
            None => {
                scattered.insert(*warning);
            }
        }
    }
    scoped.sort_by(|a, b| (a.0 != "everywhere", &a.0, a.1).cmp(&(b.0 != "everywhere", &b.0, b.1)));
    let mut text = String::from("## modes\n");
    for mode in first["modes"].as_array().into_iter().flatten() {
        text.push_str(&format!("{}: {}{}\n", mode["token"].as_str().unwrap_or_default(), mode["label"].as_str().unwrap_or_default(), mode["unavailable"].as_str().map(|why| format!(" (unavailable: {why})")).unwrap_or_default()));
    }
    text.push_str(&format!("## layers\n{}\n", layer_names(first).join(", ")));
    text.push_str("## warnings, each with the hours, modes and views it appears in\n");
    for (scope, warning) in &scoped {
        text.push_str(&format!("[{scope}] {warning}\n"));
    }
    for section in sections {
        text.push_str(&format!("## {} | {} | {}\n", section.hour, section.mode, section.view));
        for line in &section.lines {
            text.push_str(line);
            text.push('\n');
        }
        for warning in section.warnings.iter().filter(|warning| scattered.contains(warning.as_str())) {
            text.push_str(&format!("warning: {warning}\n"));
        }
    }
    text
}

fn first_difference(golden: &str, now: &str) -> String {
    let (was, is): (Vec<&str>, Vec<&str>) = (golden.lines().collect(), now.lines().collect());
    let at = (0..was.len().max(is.len())).find(|&at| was.get(at) != is.get(at)).unwrap_or(0);
    let head = is[..at.min(is.len())].iter().rev().find(|line| line.starts_with("## ")).unwrap_or(&"(top)");
    format!("under {head}, line {}:\n    golden: {}\n    now:    {}", at + 1, was.get(at).unwrap_or(&"(nothing)"), is.get(at).unwrap_or(&"(nothing)"))
}

#[test]
fn the_map_of_a_synthetic_game_shows_the_same_hours_modes_and_provinces_as_last_time() {
    let session = Session::new("map-sweep");
    let recording = session.folder.join("map.battleplan");
    let game = common::map::world(&recording);
    session.open(&game, &recording);
    let first = session.loaded(0, &[]);

    let (lines, warnings) = described(&first, false);
    let mut sections = vec![Section { hour: 0, mode: "default", view: "as opened".to_owned(), lines, warnings }];
    let last = common::map::HOURS - 1;
    for hour in [0, common::map::FLIP - 1, common::map::FLIP, last] {
        if hour > 0 {
            session.ok(&["app", "playback", "--seek", &(hour - 1).to_string(), "--timeout", "120"]);
            session.loaded(hour - 1, &[]);
            session.ok(&["app", "playback", "--step", "1", "--timeout", "120"]);
        }
        for mode in MODES {
            let switched = session.ok(&["app", "map", "--mode", mode, "--report", "--timeout", "120"]);
            assert!(switched["report"]["loaded"] == true, "At hour {hour} the map mode {mode} settled before the map finished showing it:\n{:#}", switched["report"]["waiting"]);
            session.ok(&["app", "map", "--move", WHOLE_MAP, "--timeout", "120"]);
            let (lines, warnings) = described(&session.loaded(hour, &[]), true);
            sections.push(Section { hour, mode, view: "whole map".to_owned(), lines, warnings });
            for province in PROVINCES {
                session.ok(&["app", "map", "--frame", &format!("province:{province}"), "--timeout", "120"]);
                let (lines, warnings) = described(&session.loaded(hour, &[]), false);
                sections.push(Section { hour, mode, view: format!("province:{province}"), lines, warnings });
            }
        }
    }
    let text = scrub(&document(&first, &sections), &[&session.folder, game.root()]);
    let fresh = session.folder.join("map.txt");
    std::fs::write(&fresh, &text).unwrap_or_else(|e| panic!("the new map document could not be written to {}: {e}", fresh.display()));
    let golden = common::manifest_dir().join("tests").join("integration").join("golden").join("map.txt");
    if std::env::var_os("BATTLEPLAN_BLESS").is_some() {
        std::fs::write(&golden, &text).unwrap_or_else(|e| panic!("the golden file {} could not be written: {e}", golden.display()));
        return;
    }
    let Ok(was) = std::fs::read_to_string(&golden).map(|was| was.replace("\r\n", "\n")) else {
        panic!("The golden file {} is missing. Run this test once with BATTLEPLAN_BLESS=1 to write it from what the map shows now, read it, and commit it. What it shows now is at {}", golden.display(), fresh.display());
    };
    assert!(was == text, "The map no longer shows what the golden file says. First difference {}\nThe new document is at {}. If the change is intended, run with BATTLEPLAN_BLESS=1 to replace {}.", first_difference(&was, &text), fresh.display(), golden.display());
}

fn counts(session: &Session) -> (u64, u64, u64, u64) {
    let reply = session.cli(&["app", "state", "--debug"]);
    assert!(reply["ok"] == true, "the debug snapshot was not written: {reply:#}");
    let path = reply["result"]["path"].as_str().expect("the reply names the snapshot");
    let snapshot: Value = serde_json::from_slice(&std::fs::read(path).unwrap_or_else(|e| panic!("{path} could not be read: {e}"))).expect("the snapshot is JSON");
    let count = |part: &str, name: &str| snapshot[part][name].as_u64().unwrap_or_else(|| panic!("the snapshot has no {part}.{name}: {:#}", snapshot[part]));
    (count("map", "opened"), count("map", "revived"), count("map", "destroyed"), count("dashboard", "generation"))
}

#[test]
fn leaving_the_map_parks_it_coming_back_shows_it_again_and_the_dashboard_stays_as_it_stood() {
    let session = Session::new("map-parked");
    let recording = session.folder.join("map.battleplan");
    let game = common::map::world(&recording);
    session.open(&game, &recording);
    session.loaded(0, &[]);
    let (opened, revived, destroyed, _) = counts(&session);
    assert!(opened >= 1, "the map was made");

    session.ok(&["app", "show", "analytics", "--timeout", "120"]);
    let (.., built) = counts(&session);
    assert!(built > 0, "the dashboard page was built");
    assert_eq!(counts(&session), (opened, revived, destroyed, built), "leaving the map parks it: none is made and none is ended");

    for (visit, mode) in (1..=2).zip(["states", "terrain"]) {
        session.ok(&["app", "show", "map", "--timeout", "120"]);
        session.loaded(0, &[]);
        assert_eq!(counts(&session), (opened, revived + visit, destroyed, built), "visit {visit}: coming back shows the parked map again and makes none");
        session.ok(&["app", "map", "--mode", mode, "--timeout", "120"]);
        session.ok(&["app", "show", "analytics", "--timeout", "120"]);
        assert_eq!(counts(&session), (opened, revived + visit, destroyed, built), "visit {visit}: the map left the dashboard as it stood, and coming back builds no page again");
    }

    let last = common::map::HOURS - 1;
    session.ok(&["app", "playback", "--seek", &last.to_string(), "--timeout", "120"]);
    session.ok(&["app", "show", "map", "--timeout", "120"]);
    session.loaded(last, &[]);
    assert_eq!(counts(&session).0, opened, "a parked map revived at another hour shows that hour, and is still the one map");

    session.ok(&["app", "show", "analytics", "--timeout", "120"]);
    session.ok(&["app", "click", "Close map"]);
    let (opened, _, destroyed, _) = counts(&session);
    assert_eq!(destroyed, opened, "unloading the recording ends the map parked behind the dashboard");
}

struct Scripted {
    folder: std::path::PathBuf,
    said: String,
}

impl Scripted {
    fn run(name: &str, steps: impl FnOnce(&Path) -> Vec<Value>) -> Self {
        use serde_json::json;

        let folder = std::env::temp_dir().join(format!("battleplan-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let elsewhere = folder.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let recording = folder.join("map.battleplan");
        let game = common::map::world(&recording);
        let mut script = vec![json!({ "scratch": folder.to_string_lossy() }), json!({ "app": { "Load": recording.to_string_lossy() } })];
        script.extend(steps(&folder));
        let script_path = folder.join("script.json");
        std::fs::write(&script_path, serde_json::to_vec(&script).unwrap()).unwrap();
        let mut command = std::process::Command::new(common::battleplan());
        command.arg("--headless").arg("--data").arg(folder.join("data")).arg("--game").arg(&game.game_dir).arg("--user").arg(&game.user_dir);
        command.arg("--script").arg(&script_path).arg("--snapshot").arg(folder.join("end.json")).arg("--size").arg("1280x720");
        for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
            command.env(name, &elsewhere);
        }
        command.env("BATTLEPLAN_BUNDLED_FONTS", "1");
        command.env("BATTLEPLAN_TEST_SHADER_CACHE", std::env::temp_dir().join("battleplan-test-shaders"));
        command.env("BATTLEPLAN_HEADLESS_NO_DRAW", "1");
        let out = command.output().unwrap();
        let run = Self { folder, said: String::from_utf8_lossy(&out.stderr).into_owned() };
        assert!(out.status.success(), "the headless run {name} failed: {}", run.told());
        run
    }

    fn snapshot(&self, name: &str) -> Value {
        serde_json::from_slice(&std::fs::read(self.folder.join(name)).unwrap()).unwrap()
    }

    fn told(&self) -> String {
        let end: Value = std::fs::read(self.folder.join("end.json")).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        format!("The map at the end: {:#}\nIts state in the app: {:#}\nPlayback at the end: {:#}\nThe program said:\n{}", end["map"], end["app"]["map"], end["app"]["playback"], self.said)
    }
}

impl Drop for Scripted {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn map_scrub_dwell_then_advance_shows_the_new_hour_without_releasing() {
    use serde_json::json;

    let run = Scripted::run("scrub-dwell", |folder| {
        vec![
            json!("settle"),
            json!({ "measure": { "name": "map_load" } }),
            json!({ "app": { "Go": "Map" } }),
            json!({ "until-pictured": { "name": "map_load", "seconds": 60.0 } }),
            json!({ "measure": { "name": "scrub_10" } }),
            json!({ "app": { "Playback": { "ScrubBegin": 10.0 } } }),
            json!({ "until-pictured": { "name": "scrub_10", "seconds": 30.0 } }),
            json!({ "snapshot": folder.join("before-dwell.json").to_string_lossy() }),
            json!({ "frames": { "count": 2, "dt": 0.1 } }),
            json!({ "measure": { "name": "scrub_14" } }),
            json!({ "app": { "Playback": { "ScrubMove": 14.0 } } }),
            json!({ "until-pictured": { "name": "scrub_14", "seconds": 30.0 } }),
            json!({ "snapshot": folder.join("after-advance.json").to_string_lossy() }),
            json!({ "app": { "Playback": "ScrubEnd" } }),
            json!("settle"),
            json!({ "frames": { "count": 2, "dt": 1.0 / 60.0 } }),
        ]
    });
    let (before, after) = (run.snapshot("before-dwell.json"), run.snapshot("after-advance.json"));
    assert_eq!(before["map"]["showing"]["shown"]["hour"].as_i64(), Some(10), "initial drag reached hour 10: {:#}\n{}", before["map"], run.told());
    assert_eq!(after["app"]["playback"]["state"].as_str(), Some("scrubbing"), "scrub stayed active across dwell and advance: {:#}\n{}", after["app"]["playback"], run.told());
    assert_eq!(after["map"]["showing"]["shown"]["hour"].as_i64(), Some(14), "map advanced to hour 14 after dwell without releasing: {:#}\n{}", after["map"], run.told());
}

#[test]
fn a_map_opened_during_a_drag_shows_its_hour_before_the_drag_ends() {
    use serde_json::json;

    let run = Scripted::run("open-in-drag", |folder| {
        vec![
            json!("settle"),
            json!({ "frames": { "count": 1, "dt": 1.0 / 60.0 } }),
            json!({ "app": { "Playback": { "ScrubBegin": 10.0 } } }),
            json!({ "measure": { "name": "opened" } }),
            json!({ "app": { "Go": "Map" } }),
            json!({ "until-pictured": { "name": "opened", "seconds": 60.0 } }),
            json!({ "snapshot": folder.join("dragging.json").to_string_lossy() }),
            json!({ "app": { "Playback": "ScrubEnd" } }),
        ]
    });
    let dragging = run.snapshot("dragging.json");
    assert_eq!(dragging["app"]["playback"]["state"].as_str(), Some("scrubbing"), "the drag goes on while the map opens: {:#}\n{}", dragging["app"]["playback"], run.told());
    assert_eq!(dragging["map"]["showing"]["shown"]["hour"].as_i64(), Some(10), "the map shows the hour of the drag: {:#}\n{}", dragging["map"], run.told());
}

#[test]
fn the_open_map_stays_when_the_analytics_finish() {
    use serde_json::json;

    let battle = |indexed: bool| json!({ "until-snapshot": { "at": "/map/landBattles", "is": { "count": 1, "indexed": indexed }, "seconds": 60.0 } });
    let run = Scripted::run("analytics-finish", |folder| {
        vec![
            json!({ "app": { "Go": "Map" } }),
            json!("settle"),
            json!({ "app": { "Playback": { "ScrubBegin": 10.0 } } }),
            json!({ "until-snapshot": { "at": "/map/showing/shown/hour", "is": 10, "seconds": 60.0 } }),
            battle(false),
            json!({ "app": { "Playback": "ScrubEnd" } }),
            json!({ "frames": { "count": 2, "dt": 1.0 / 60.0 } }),
            json!("settle"),
            battle(true),
            json!({ "snapshot": folder.join("after.json").to_string_lossy() }),
        ]
    });
    let after = run.snapshot("after.json");
    assert_eq!((after["map"]["opened"].as_u64(), after["map"]["destroyed"].as_u64()), (Some(1), Some(0)), "the map opened before the analytics finished is the one still open: {:#}\n{}", after["map"], run.told());
    assert_eq!(after["map"]["showing"]["shown"]["hour"].as_i64(), Some(10), "it still shows its hour: {:#}\n{}", after["map"], run.told());
}

#[test]
fn closing_the_campaign_while_trains_load_behind_the_picture_ends_the_map_once_they_stopped_and_never_holds_the_window() {
    use serde_json::json;

    let run = Scripted::run("late-trains", |folder| {
        vec![
            json!("settle"),
            json!("hold-map-parts"),
            json!({ "measure": { "name": "map_load" } }),
            json!({ "app": { "Go": "Map" } }),
            json!({ "until-pictured": { "name": "map_load", "seconds": 60.0 } }),
            json!({ "snapshot": folder.join("pictured.json").to_string_lossy() }),
            json!({ "app": { "Campaign": [0, "Close"] } }),
            json!({ "wait": 2000 }),
            json!({ "snapshot": folder.join("closed.json").to_string_lossy() }),
            json!("release-map-parts"),
            json!("settle"),
            json!({ "snapshot": folder.join("ended.json").to_string_lossy() }),
        ]
    });
    let [pictured, closed, ended] = ["pictured.json", "closed.json", "ended.json"].map(|name| run.snapshot(name)["map"].take());
    assert!(pictured["showing"]["shown"].is_object(), "the first picture does not wait for the trains held behind it: {pictured:#}\n{}", run.told());
    assert_eq!(pictured["destroyed"], 0, "the map is open: {pictured:#}\n{}", run.told());
    assert!(closed["showing"].is_null(), "the window went on and closed the map while the trains were held: {closed:#}\n{}", run.told());
    assert_eq!(closed["destroyed"], closed["opened"], "the closed map is being ended: {closed:#}\n{}", run.told());
    assert_eq!(closed["ending"], 1, "its device stays until the trains' work has stopped: {closed:#}\n{}", run.told());
    assert_eq!(ended["ending"], 0, "once that work has stopped, the map is gone: {ended:#}\n{}", run.told());
}
