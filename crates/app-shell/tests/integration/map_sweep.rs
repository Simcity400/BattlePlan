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

const LAND_SHADER: &str = "Includes = {
	\"constants.fxh\"
}

VertexStruct VS_INPUT
{
	int4 vPosition : POSITION;
};

VertexStruct VS_OUTPUT
{
	float4 vPosition : PDX_POSITION;
};

VertexShader =
{
	MainCode VertexShader
	[[
		VS_OUTPUT main( const VS_INPUT v )
		{
			VS_OUTPUT Out;
			Out.vPosition = float4( float2( v.vPosition.xy ), 0.0f, 1.0f );
			return Out;
		}
	]]
}

PixelShader =
{
	MainCode PixelShader
	[[
		float4 main( VS_OUTPUT v ) : PDX_COLOR
		{
			return float4( ZZ_SHADE, ZZ_SHADE, ZZ_SHADE, 1.0f );
		}
	]]
}

Effect terrain
{
	VertexShader = \"VertexShader\"
	PixelShader = \"PixelShader\"
}
";

#[test]
fn a_land_shader_the_viewer_was_not_checked_with_runs_as_written_and_the_log_names_it_once() {
    let session = Session::new("map-unchecked-shader");
    let recording = session.folder.join("map.battleplan");
    let constants = "Code\n[[\nstatic const float ZZ_SHADE = 0.5f;\n]]\n";
    let files = [("gfx/FX/pdxmap.shader", LAND_SHADER), ("gfx/FX/constants.fxh", constants)];
    let game = common::map::world_with(&recording, &common::map::Variant { files: &files, ..Default::default() });
    session.open(&game, &recording);
    session.loaded(0, &[]);
    let (path, log) = session.log().expect("the session keeps a log");
    let named = log.lines().filter(|line| line.contains("gfx/FX/pdxmap.shader") && line.contains("runs as written")).count();
    assert_eq!(named, 1, "a land shader that is not the checked program is named once in {}:\n{}", path.display(), session.log_tail());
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

#[test]
fn map_scrub_dwell_then_advance_shows_the_new_hour_without_releasing() {
    use serde_json::json;

    let folder = std::env::temp_dir().join(format!("battleplan-scrub-dwell-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("elsewhere")).unwrap();
    let recording = folder.join("map.battleplan");
    let game = common::map::world(&recording);
    let data = folder.join("data");
    let before_dwell = folder.join("before-dwell.json");
    let after_advance = folder.join("after-advance.json");
    let end = folder.join("end.json");
    let script_path = folder.join("script.json");
    let steps = json!([
        { "scratch": folder.to_string_lossy() },
        { "app": { "Load": recording.to_string_lossy() } },
        "settle",
        { "measure": { "name": "map_load" } },
        { "app": { "Go": "Map" } },
        { "until-pictured": { "name": "map_load", "seconds": 60.0 } },
        { "measure": { "name": "scrub_10" } },
        { "app": { "Playback": { "ScrubBegin": 10.0 } } },
        { "until-pictured": { "name": "scrub_10", "seconds": 30.0 } },
        { "snapshot": before_dwell.to_string_lossy() },
        { "frames": { "count": 2, "dt": 0.1 } },
        { "measure": { "name": "scrub_14" } },
        { "app": { "Playback": { "ScrubMove": 14.0 } } },
        { "until-pictured": { "name": "scrub_14", "seconds": 30.0 } },
        { "snapshot": after_advance.to_string_lossy() },
        { "app": { "Playback": "ScrubEnd" } },
        "settle",
        { "frames": { "count": 2, "dt": 1.0 / 60.0 } },
    ]);
    std::fs::write(&script_path, serde_json::to_vec(&steps).unwrap()).unwrap();
    let elsewhere = folder.join("elsewhere");
    let mut command = std::process::Command::new(common::battleplan());
    command
        .arg("--headless")
        .arg("--data")
        .arg(&data)
        .arg("--game")
        .arg(&game.game_dir)
        .arg("--user")
        .arg(&game.user_dir)
        .arg("--script")
        .arg(&script_path)
        .arg("--snapshot")
        .arg(&end)
        .arg("--size")
        .arg("1280x720");
    for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
        command.env(name, &elsewhere);
    }
    command.env("BATTLEPLAN_BUNDLED_FONTS", "1");
    command.env("BATTLEPLAN_TEST_SHADER_CACHE", std::env::temp_dir().join("battleplan-test-shaders"));
    command.env("BATTLEPLAN_HEADLESS_NO_DRAW", "1");
    let out = command.output().unwrap();
    assert!(out.status.success(), "headless scrub-dwell run failed: {}", String::from_utf8_lossy(&out.stderr));
    let before: Value = serde_json::from_slice(&std::fs::read(&before_dwell).unwrap()).unwrap();
    let after: Value = serde_json::from_slice(&std::fs::read(&after_advance).unwrap()).unwrap();
    assert_eq!(before["map"]["showing"]["shown"]["hour"].as_i64(), Some(10), "initial drag reached hour 10: {:#}", before["map"]);
    assert_eq!(after["app"]["playback"]["state"].as_str(), Some("scrubbing"), "scrub stayed active across dwell and advance: {:#}", after["app"]["playback"]);
    assert_eq!(after["map"]["showing"]["shown"]["hour"].as_i64(), Some(14), "map advanced to hour 14 after dwell without releasing: {:#}", after["map"]);
    let _ = std::fs::remove_dir_all(&folder);
}
