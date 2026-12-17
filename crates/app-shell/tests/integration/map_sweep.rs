use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

const SESSION: &str = "map-sweep";
const FRAME: &str = "1280x720";
const MODES: [&str; 4] = ["default", "states", "terrain", "diplomacy"];
const PROVINCES: [u32; 3] = [1, 3, 4];
const WHOLE_MAP: &str = "32,32,120";
const ADAPTER: &str = "the adapter lacks";
const LOADS_WITHIN_SECONDS: u32 = 120;
const LOG_LINES: usize = 60;

struct Dir(PathBuf);

impl Dir {
    fn command(&self) -> Command {
        let mut command = Command::new(common::battleplan());
        command.env("BATTLEPLAN_CLI_SHIM", "1");
        command.env("BATTLEPLAN_BUNDLED_FONTS", "1");
        command.env("BATTLEPLAN_TEST_SHADER_CACHE", std::env::temp_dir().join("battleplan-test-shaders"));
        command.env("BATTLEPLAN_AGENT_DIR", self.0.join("agent"));
        command
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let _ = self.command().args(["session", "stop", "--all", "--keep"]).output();
            eprintln!("The map sweep's folder, with its session log, is kept at {}", self.0.display());
        } else {
            let _ = self.command().args(["session", "stop", "--all"]).output();
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn cli(root: &Dir, args: &[&str]) -> (Output, Value) {
    let mut all = args.to_vec();
    if args[0] == "app" {
        all.extend(["--session", SESSION]);
    }
    let output = root.command().args(&all).output().expect("the program starts");
    let reply = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{all:?} did not reply with one JSON envelope: {e}\n{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)));
    (output, reply)
}

fn ok(root: &Dir, args: &[&str]) -> Value {
    let (output, reply) = cli(root, args);
    assert!(output.status.success() && reply["ok"] == true, "{args:?} did not succeed: {reply:#}");
    let defs = app_agent::registry::defs();
    app_agent::validate::check(&reply, &json!({ "$ref": "#/$defs/Envelope" }), &defs).unwrap_or_else(|why| panic!("{args:?}: the reply breaks the envelope schema: {why}"));
    let command = app_agent::registry::find(reply["command"].as_str().unwrap()).unwrap();
    app_agent::validate::check(&reply["result"], &(command.result)(), &defs).unwrap_or_else(|why| panic!("{args:?}: the result breaks the schema of {}: {why}\n{reply}", command.name));
    reply["result"].clone()
}

fn loaded(root: &Dir, hour: i32) -> Value {
    for waited in 0..=LOADS_WITHIN_SECONDS {
        let reply = ok(root, &["app", "map", "--report"]);
        let report = &reply["report"];
        let refused_layers: Vec<String> = report["layers"].as_array().into_iter().flatten().filter_map(|layer| Some(format!("{}: {}", layer["name"].as_str()?, layer["refused"].as_str()?))).collect();
        assert!(refused_layers.is_empty(), "The synthetic map refuses layers at hour {hour}, so its installation lacks what they read:\n{}", refused_layers.join("\n"));
        let shown = report["shown"]["hour"]["hour"].as_i64() == Some(i64::from(hour)) && report["shown"]["stale"] == false;
        if report["loaded"] == true && shown && report["layersHour"].as_i64() == Some(i64::from(hour)) {
            return report.clone();
        }
        let refused = report["refused"].as_str().or_else(|| report["layersRefused"].as_str());
        let state = ok(root, &["app", "state", "--fields", "map"]);
        if let Some(failed) = state["map"]["failed"].as_str() {
            panic!("The synthetic map failed at hour {hour}: {failed}\nMap state: {:#}\nThe session's log ends:\n{}", state["map"], log_tail(root));
        }
        if refused.is_some() || waited == LOADS_WITHIN_SECONDS {
            panic!(
                "The synthetic map did not load at hour {hour} within {} drawn seconds.\nMap state: {:#}\nRefused: {}\nWaiting on: {:#}\nIts layers' side waits on: {:#}\nWarnings: {:#}\nWhole report: {report:#}\nThe session's log ends:\n{}",
                LOADS_WITHIN_SECONDS,
                state["map"],
                refused.unwrap_or("nothing"),
                report["waiting"],
                report["side"],
                report["warnings"],
                log_tail(root),
            );
        }
        ok(root, &["app", "wait", "--seconds", "1"]);
    }
    unreachable!("the last wait either returns the loaded map or fails")
}

fn log_tail(root: &Dir) -> String {
    let listed = ok(root, &["session", "list"]);
    let session = listed["sessions"].as_array().into_iter().flatten().find(|session| session["id"] == SESSION);
    let mut logs: Vec<PathBuf> = session.and_then(|session| session["log"].as_str()).map(PathBuf::from).into_iter().collect();
    let folder = session.and_then(|session| session["folder"].as_str()).map_or_else(|| root.0.join("agent").join("sessions").join(SESSION), PathBuf::from);
    let runs = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path().join(app_agent::sessions::LOG));
    logs.extend(std::iter::once(folder.join(app_agent::sessions::LOG)).chain(runs).filter(|log| log.is_file()));
    let newest = logs.into_iter().filter_map(|log| Some((std::fs::metadata(&log).and_then(|meta| meta.modified()).ok()?, log))).max();
    let Some((_, path)) = newest else {
        return format!("(the session has no log: {listed})");
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let lines: Vec<&str> = text.lines().collect();
            format!("{}\n{}", path.display(), lines[lines.len().saturating_sub(LOG_LINES)..].join("\n"))
        }
        Err(error) => format!("(the log {} could not be read: {error})", path.display()),
    }
}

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
    let root = Dir(std::env::temp_dir().join(format!("battleplan-map-sweep-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let recording = root.0.join("map.battleplan");
    let game = common::map::world(&recording);
    let profile = root.0.join("profile");
    let folders = platform::Folders::under(&profile, &profile);
    let config = folders.config().expect("a profile config folder");
    std::fs::create_dir_all(&config).unwrap();
    let mut settings = app_state::settings::Settings::default();
    settings.folders.game = Some(game.game_dir.clone());
    std::fs::write(config.join("settings.json"), serde_json::to_vec(&app_state::document::Stored(settings)).unwrap()).unwrap();
    let shared = replay_settings::shared_folders::SharedFolders { user: Some(game.user_dir.clone()), ..Default::default() };
    std::fs::write(folders.data().unwrap().join(replay_settings::shared_folders::FILE), serde_json::to_vec(&shared).unwrap()).unwrap();

    ok(&root, &["session", "start", SESSION, "--size", FRAME, "--scale", "1", "--idle", "30", "--from-profile", "--data", profile.to_str().unwrap()]);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--hour", "0", "--timeout", "180"]);
    ok(&root, &["app", "show", "map", "--timeout", "60"]);
    let first = loaded(&root, 0);

    let (lines, warnings) = described(&first, false);
    let mut sections = vec![Section { hour: 0, mode: "default", view: "as opened".to_owned(), lines, warnings }];
    let last = common::map::HOURS - 1;
    for hour in [0, common::map::FLIP - 1, common::map::FLIP, last] {
        if hour > 0 {
            ok(&root, &["app", "playback", "--seek", &(hour - 1).to_string(), "--timeout", "120"]);
            loaded(&root, hour - 1);
            ok(&root, &["app", "playback", "--step", "1", "--timeout", "120"]);
        }
        for mode in MODES {
            let switched = ok(&root, &["app", "map", "--mode", mode, "--report", "--timeout", "120"]);
            assert!(switched["report"]["loaded"] == true, "At hour {hour} the map mode {mode} settled before the map finished showing it:\n{:#}", switched["report"]["waiting"]);
            ok(&root, &["app", "map", "--move", WHOLE_MAP, "--timeout", "120"]);
            let (lines, warnings) = described(&loaded(&root, hour), true);
            sections.push(Section { hour, mode, view: "whole map".to_owned(), lines, warnings });
            for province in PROVINCES {
                ok(&root, &["app", "map", "--frame", &format!("province:{province}"), "--timeout", "120"]);
                let (lines, warnings) = described(&loaded(&root, hour), false);
                sections.push(Section { hour, mode, view: format!("province:{province}"), lines, warnings });
            }
        }
    }
    let text = scrub(&document(&first, &sections), &[&root.0, game.root()]);
    let fresh = root.0.join("map.txt");
    std::fs::write(&fresh, &text).unwrap_or_else(|e| panic!("the new map document could not be written to {}: {e}", fresh.display()));
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("integration").join("golden").join("map.txt");
    if std::env::var_os("BATTLEPLAN_BLESS").is_some() {
        std::fs::write(&golden, &text).unwrap_or_else(|e| panic!("the golden file {} could not be written: {e}", golden.display()));
        return;
    }
    let Ok(was) = std::fs::read_to_string(&golden).map(|was| was.replace("\r\n", "\n")) else {
        panic!("The golden file {} is missing. Run this test once with BATTLEPLAN_BLESS=1 to write it from what the map shows now, read it, and commit it. What it shows now is at {}", golden.display(), fresh.display());
    };
    assert!(was == text, "The map no longer shows what the golden file says. First difference {}\nThe new document is at {}. If the change is intended, run with BATTLEPLAN_BLESS=1 to replace {}.", first_difference(&was, &text), fresh.display(), golden.display());
}
