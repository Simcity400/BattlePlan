use crate::common;
use crate::common::map::{Drawn, Session, THE_SCENE_AS_IT_IS};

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

const LAND_COLOUR: [u8; 3] = [204, 51, 153];
const WATER_COLOUR: [u8; 3] = [51, 204, 102];
const LAND_ON_A_QUARTER_OF_THE_SCREEN: Drawn<'static> = Drawn {
    constants: "",
    inputs: "\tint4 vPosition : POSITION;\n",
    position: "float4( float2( v.vPosition.xy ), 0.0f, 1.0f )",
    samplers: "",
    colour: "float4( 0.8f, 0.2f, 0.6f, 0.0f )",
    techniques: &["terrain", "terrain_low_gfx", "underwater", "terrainunlit"],
};
const LAND_IN_ITS_PLACE: Drawn<'static> = Drawn {
    constants: "ConstantBuffer( 0, 0 )\n{\n\tfloat4x4 ZZ_ViewProjection;\n};\n\nConstantBuffer( 1, 32 )\n{\n\tfloat4x4 ZZ_Shadow;\n\tfloat4 ZZ_Origin_Step;\n};\n\n",
    inputs: "\tint4 vPosition : POSITION;\n\tint2 vHeight : TEXCOORD0;\n",
    position: "mul( ZZ_ViewProjection, float4( ZZ_Origin_Step.x + v.vPosition.x * ZZ_Origin_Step.z, v.vHeight.x * 0.01f, ZZ_Origin_Step.y + v.vPosition.y * ZZ_Origin_Step.z, 1.0f ) )",
    ..LAND_ON_A_QUARTER_OF_THE_SCREEN
};
const WATER_ON_ANOTHER_QUARTER: Drawn<'static> = Drawn {
    constants: "",
    inputs: "\tint2 vPosition : POSITION;\n",
    position: "float4( -float2( v.vPosition.xy ), 0.0f, 1.0f )",
    samplers: "",
    colour: "float4( 0.2f, 0.8f, 0.4f, 0.0f )",
    techniques: &["water", "water_no_refractions", "water_low_gfx"],
};
const BORDERS_OFF_THE_SCREEN: Drawn<'static> = Drawn {
    constants: "",
    inputs: "\tfloat3 vPosition : POSITION;\n",
    position: "float4( 2.0f + v.vPosition.x * 0.0f, 2.0f, 0.0f, 1.0f )",
    samplers: "",
    colour: "float4( 0.0f, 0.0f, 0.0f, 0.0f )",
    techniques: &["border"],
};

#[test]
fn land_and_water_shaders_that_read_few_of_the_maps_constants_run_as_written_and_show_their_own_colours() {
    for (name, land) in [("map-shader-no-constants", LAND_ON_A_QUARTER_OF_THE_SCREEN), ("map-shader-no-light-grid", LAND_IN_ITS_PLACE)] {
        let session = Session::new(name);
        let recording = session.folder.join("map.battleplan");
        let shaders = [land.shader(), WATER_ON_ANOTHER_QUARTER.shader(), THE_SCENE_AS_IT_IS.shader(), BORDERS_OFF_THE_SCREEN.shader()];
        let files = [("gfx/FX/pdxmap.shader", shaders[0].as_str()), ("gfx/FX/pdxwater.shader", shaders[1].as_str()), ("gfx/FX/restorescene.shader", shaders[2].as_str()), ("gfx/FX/border.shader", shaders[3].as_str())];
        let game = common::map::world_with(&recording, &common::map::Variant { files: &files, ..Default::default() });
        session.open(&game, &recording);
        session.loaded(0, &[]);
        session.ok(&["app", "map", "--move", WHOLE_MAP, "--timeout", "120"]);
        session.ok(&["app", "wait", "--pictured", "--timeout", "120"]);
        let report = session.loaded(0, &[]);

        let refused: Vec<&str> = report["warnings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|warning| ["Map shader terrain:", "Map shader underwater:", "Map shader land borders:", "Map shader water:"].iter().any(|pass| warning.starts_with(pass)))
            .collect();
        assert!(refused.is_empty(), "{name}: land and water are drawn with what their shaders declare: {refused:#?}");

        let shot = session.ok(&["app", "shot"]);
        let picture = app_capture::Shot::read_png(Path::new(shot["path"].as_str().expect("a shot replies with its path"))).expect("the shot reads back");
        for (what, colour) in [("land", LAND_COLOUR), ("water", WATER_COLOUR)] {
            let shown = picture.rgba.chunks_exact(4).filter(|pixel| pixel.iter().zip(colour).all(|(&got, want)| got.abs_diff(want) <= 3)).count();
            assert!(shown > 5_000, "{name}: the picture shows the {what} shader's own colour in {shown} pixels: {}", shot["path"]);
        }

        let (path, log) = session.log().expect("the session keeps a log");
        for shader in ["gfx/FX/pdxmap.shader", "gfx/FX/pdxwater.shader"] {
            let named = log.lines().filter(|line| line.contains(shader) && line.contains("runs as written")).count();
            assert_eq!(named, 1, "{name}: {shader} is not the checked program, and {} names it once:\n{}", path.display(), session.log_tail());
        }
    }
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

pub(crate) struct Scripted {
    pub(crate) folder: std::path::PathBuf,
    game: synthetic_game::Built,
    said: String,
}

impl Scripted {
    fn run(name: &str, steps: impl FnOnce(&Path) -> Vec<Value>) -> Self {
        Self::run_with(name, &common::map::Variant::default(), steps)
    }

    pub(crate) fn run_with(name: &str, variant: &common::map::Variant<'_>, steps: impl FnOnce(&Path) -> Vec<Value>) -> Self {
        let mut run = Self::of(name, variant);
        let steps = steps(&run.folder);
        run.play(steps);
        run
    }

    fn new(name: &str) -> Self {
        Self::of(name, &common::map::Variant::default())
    }

    fn of(name: &str, variant: &common::map::Variant<'_>) -> Self {
        let folder = std::env::temp_dir().join(format!("battleplan-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("elsewhere")).unwrap();
        let game = common::map::world_with(&folder.join("map.battleplan"), variant);
        Self { folder, game, said: String::new() }
    }

    fn play(&mut self, steps: Vec<Value>) {
        use serde_json::json;

        let Self { folder, game, .. } = &*self;
        let elsewhere = folder.join("elsewhere");
        let mut script = vec![json!({ "scratch": folder.to_string_lossy() }), json!({ "app": { "Load": folder.join("map.battleplan").to_string_lossy() } })];
        script.extend(steps);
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
        self.said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "the headless run in {} failed: {}", self.folder.display(), self.told());
    }

    fn snapshot(&self, name: &str) -> Value {
        serde_json::from_slice(&std::fs::read(self.folder.join(name)).unwrap()).unwrap()
    }

    pub(crate) fn told(&self) -> String {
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
fn a_map_rendered_with_a_data_folder_keeps_its_map_data_there_and_not_in_the_users() {
    let folder = std::env::temp_dir().join(format!("battleplan-map-data-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let (recording, data, users, picture) = (folder.join("map.battleplan"), folder.join("data"), folder.join("users"), folder.join("map.png"));
    let game = common::map::world(&recording);
    common::save_folders(&data, &game.game_dir, &game.user_dir);
    let mut command = std::process::Command::new(common::battleplan());
    command.arg("render").arg(&recording).args(["--target", "map", "--hour", "0", "--size", "640x360", "--out"]).arg(&picture).arg("--data").arg(&data);
    command.env("BATTLEPLAN_CLI_SHIM", "1").env("BATTLEPLAN_TEST_SHADER_CACHE", std::env::temp_dir().join("battleplan-test-shaders"));
    let out = command.envs(platform::redirect(&users, &users)).output().unwrap();
    assert!(out.status.success() && picture.is_file(), "the map is pictured: {}", String::from_utf8_lossy(&out.stdout));
    let kept = |profile: &Path| dashboard_core::config::Config::content_cache_dir_in(&platform::Folders::under(profile, profile)).unwrap().join("map-cache");
    assert!(!common::files_in(&kept(&data)).is_empty(), "its map data is kept beside its settings");
    assert!(!kept(&users).exists(), "none of it is in the user's own folder");
    std::fs::remove_dir_all(&folder).unwrap();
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

const LONGER_THAN_A_LATE_TABLE_IS_GIVEN_MS: u64 = 5;

fn on_a_page_without_a_map_with_slow_reads() -> Vec<Value> {
    use serde_json::json;

    vec![
        json!({ "app": { "Go": "Analytics" } }),
        json!({ "app": { "Pages": { "Show": "army" } } }),
        json!("settle"),
        json!({ "app": { "Playback": { "Seek": 0 } } }),
        json!({ "until-snapshot": { "at": "/app/playback/hour", "is": 0, "seconds": 10.0 } }),
        json!({ "until-snapshot": { "at": "/map/opened", "is": 0, "seconds": 0.0 } }),
        json!({ "slow-map-reads": LONGER_THAN_A_LATE_TABLE_IS_GIVEN_MS }),
    ]
}

#[test]
fn a_battle_gives_the_map_back_where_it_was_waits_untouched_behind_full_screen_and_says_when_the_pop_out_has_the_map() {
    use app_shell::details::battle::{CLOSE, DETAILS_TAB, MAP_TAB};
    use serde_json::json;

    const ARMY: &str = "army";
    const FOUGHT: i32 = 10;
    const LARGER: [u32; 2] = [1600, 900];
    const AS_BEFORE: [u32; 2] = [1280, 720];
    let mut run = Scripted::new("battle-map");
    let folder = run.folder.clone();
    let rest = || vec![json!({ "frames": { "count": 10, "dt": 1.0 / 60.0 } }), json!("settle"), json!({ "frames": { "count": 60, "dt": 1.0 / 60.0 } })];
    let whole = || vec![json!({ "until-snapshot": { "at": "/map/unfinished", "is": [], "seconds": 60.0 } })];
    let seen = |name: &str| [rest(), vec![json!({ "snapshot": folder.join(name).to_string_lossy() })]].concat();
    let app = |event: Value| vec![json!({ "app": event })];
    let press = |label: &str| [vec![json!({ "press": label })], rest()].concat();
    let f11 = || [vec![json!({ "key": { "name": "F11" } })], rest()].concat();
    let map = || [vec![json!("settle"), json!({ "app": { "Playback": { "Seek": FOUGHT } } }), json!({ "app": { "Go": "Map" } }), json!({ "until-snapshot": { "at": "/map/showing/shown/hour", "is": FOUGHT, "seconds": 60.0 } })], whole()].concat();
    let zoom = || [vec![json!({ "wheel": { "x": 500.0, "y": 300.0, "dy": 1.0, "unit": "line" } })], rest()].concat();

    run.play([map(), seen("opened.json")].concat());
    let mut battle = crate::acceptance::a_battle(&run.snapshot("opened.json"));
    battle["app"]["Details"]["Open"]["hour"] = json!(FOUGHT);
    let battle = || [vec![battle.clone()], rest()].concat();
    run.play([
        [map(), zoom(), zoom(), seen("moved.json"), app(json!({ "Go": "Analytics" })), app(json!({ "Pages": { "Show": ARMY } })), rest(), battle(), press(MAP_TAB), whole(), seen("battle.json")].concat(),
        [app(json!({ "Details": "Escape" })), rest(), app(json!({ "Go": "Map" })), seen("back.json"), battle(), press(DETAILS_TAB), seen("measured.json")].concat(),
    ].concat());

    let camera = |run: &Scripted, name: &str| -> Vec<f64> { run.snapshot(name)["map"]["camera"].as_array().unwrap_or_else(|| panic!("the map is drawn from somewhere in {name}\n{}", run.told())).iter().map(|side| side.as_f64().unwrap()).collect() };
    let near = |a: &[f64], b: &[f64]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
    let place = |run: &Scripted, name: &str| run.snapshot(name)["map"]["place"].as_str().map(str::to_owned);
    let nodes = |run: &Scripted, name: &str, role: &str| -> Vec<Value> { run.snapshot(name)["accessibility"].as_array().unwrap().iter().filter(|node| node["role"] == role).cloned().collect() };
    let window = |run: &Scripted, name: &str| nodes(run, name, "Dialog").pop().unwrap_or_else(|| panic!("the battle is open in {name}\n{}", run.told()))["bounds"].clone();
    let tab = |run: &Scripted, name: &str| nodes(run, name, "Tab").into_iter().find(|node| node["label"] == MAP_TAB).unwrap_or_else(|| panic!("the battle has a Map tab in {name}\n{}", run.told()));

    let [opened, moved, lent, back] = ["opened.json", "moved.json", "battle.json", "back.json"].map(|name| camera(&run, name));
    assert!(!near(&opened, &moved), "the wheel moved the Map page's map: {opened:?} and {moved:?}\n{}", run.told());
    assert_eq!(place(&run, "battle.json").as_deref(), Some("Battle"), "the battle's Map tab has the map\n{}", run.told());
    assert!(!near(&moved, &lent), "the battle's Map tab shows the battle's own place: {moved:?} and {lent:?}");
    assert_eq!(place(&run, "back.json").as_deref(), Some("Page"));
    assert!(near(&moved, &back), "after a battle opened on another page the Map page is where it was left: {moved:?} and {back:?}");

    let bounds: [f64; 4] = serde_json::from_value(tab(&run, "measured.json")["bounds"].clone()).unwrap();
    let on_the_tab = json!({ "click": { "x": (bounds[0] + bounds[2]) / 2.0, "y": (bounds[1] + bounds[3]) / 2.0 } });
    let held = [vec![json!({ "down-on": CLOSE }), json!({ "key": { "name": "F11" } })], rest(), vec![json!("up-here")], rest(), f11(), seen("held.json")].concat();
    run.play([
        [map(), battle(), press(DETAILS_TAB), seen("before.json"), f11(), vec![json!({ "resize": LARGER })], rest(), vec![on_the_tab], seen("full.json")].concat(),
        [vec![json!({ "resize": AS_BEFORE })], rest(), f11(), seen("after.json"), held].concat(),
        [press(MAP_TAB), app(json!({ "PopOut": "Open" })), seen("popped.json")].concat(),
    ].concat());

    assert_eq!(place(&run, "before.json").as_deref(), Some("Page"), "a battle on its Details tab leaves the map on the page");
    assert_eq!(window(&run, "before.json"), window(&run, "measured.json"), "the tab was measured where it lies now");
    let full = run.snapshot("full.json");
    assert_eq!(full["map"]["fullScreen"], "Main", "F11 enters full screen\n{}", run.told());
    assert!(nodes(&run, "full.json", "Dialog").is_empty(), "full screen shows only the map, so a screen reader hears of no window");
    assert_eq!((full["focus"].as_str(), place(&run, "full.json").as_deref()), (Some("Map(0)"), Some("Page")), "a press where the battle's Map tab was is the map's");
    let after = run.snapshot("after.json");
    assert!(after["map"]["fullScreen"].is_null(), "F11 leaves full screen");
    assert_eq!((window(&run, "after.json"), place(&run, "after.json").as_deref()), (window(&run, "before.json"), Some("Page")), "the battle is where and as large as it was, and still on its Details tab");
    assert_eq!(window(&run, "held.json"), window(&run, "before.json"), "a press begun on its close button before full screen does not close it");
    assert!(run.snapshot("held.json")["focus"].as_str().is_some_and(|focus| focus.starts_with("Detail")), "and it has the keyboard again: {}", run.snapshot("held.json")["focus"]);
    assert_eq!((place(&run, "popped.json").as_deref(), tab(&run, "popped.json")["value"].as_str()), (Some("PopOut"), Some(app_shell::map::IN_POPOUT)), "the battle's Map tab says who has the map");
}

#[test]
fn a_map_opened_during_a_drag_shows_its_hour_before_the_drag_ends() {
    use serde_json::json;

    let run = Scripted::run("open-in-drag", |folder| {
        let mut steps = on_a_page_without_a_map_with_slow_reads();
        steps.extend([
            json!({ "app": { "Playback": { "ScrubBegin": 10.0 } } }),
            json!({ "frames": { "count": 2, "dt": 1.0 / 60.0 } }),
            json!({ "app": { "Go": "Map" } }),
            json!({ "until-snapshot": { "at": "/map/showing/shown/hour", "is": 10, "seconds": 60.0 } }),
            json!({ "snapshot": folder.join("dragging.json").to_string_lossy() }),
            json!({ "app": { "Playback": "ScrubEnd" } }),
        ]);
        steps
    });
    let dragging = run.snapshot("dragging.json");
    assert_eq!(dragging["app"]["playback"]["state"].as_str(), Some("scrubbing"), "the drag goes on while the map opens: {:#}\n{}", dragging["app"]["playback"], run.told());
}

#[test]
fn a_map_opened_while_time_plays_shows_a_picture_before_it_stops() {
    use serde_json::json;

    let run = Scripted::run("open-in-play", |folder| {
        let mut steps = on_a_page_without_a_map_with_slow_reads();
        steps.extend([
            json!({ "app": { "Playback": { "Speed": 0 } } }),
            json!({ "app": { "Playback": "Play" } }),
            json!({ "frames": { "count": 2, "dt": 1.0 / 60.0 } }),
            json!({ "app": { "Go": "Map" } }),
            json!({ "app": { "Playback": { "Speed": 0 } } }),
            json!({ "until-snapshot": { "at": "/map/showing/shown/stale", "is": false, "seconds": 60.0 } }),
            json!({ "snapshot": folder.join("playing.json").to_string_lossy() }),
        ]);
        steps
    });
    let playing = run.snapshot("playing.json");
    assert_eq!(playing["app"]["playback"]["state"].as_str(), Some("playing"), "time still plays when the map is shown: {:#}\n{}", playing["app"]["playback"], run.told());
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
            json!({ "hold-map": "trains" }),
            json!({ "measure": { "name": "map_load" } }),
            json!({ "app": { "Go": "Map" } }),
            json!({ "until-pictured": { "name": "map_load", "seconds": 60.0 } }),
            json!({ "until-map": { "held": "trains", "seen": "reached", "seconds": 60.0 } }),
            json!({ "snapshot": folder.join("pictured.json").to_string_lossy() }),
            json!({ "app": { "Campaign": [0, "Close"] } }),
            json!({ "until-map": { "held": "trains", "seen": "stopped", "seconds": 60.0 } }),
            json!({ "until-map": { "held": "trains", "seen": "awaited", "seconds": 60.0 } }),
            json!({ "snapshot": folder.join("closed.json").to_string_lossy() }),
            json!({ "release-map": "trains" }),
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

#[test]
fn a_map_ended_before_its_first_picture_never_holds_the_window_while_its_layers_work() {
    use serde_json::json;

    let run = Scripted::run("held-layers", |folder| {
        vec![
            json!("settle"),
            json!({ "hold-map": "layers" }),
            json!({ "app": { "Go": "Map" } }),
            json!({ "until-map": { "held": "layers", "seen": "reached", "seconds": 60.0 } }),
            json!({ "snapshot": folder.join("opening.json").to_string_lossy() }),
            json!({ "app": { "Campaign": [0, "Close"] } }),
            json!({ "frames": { "count": 5, "dt": 1.0 / 60.0 } }),
            json!({ "snapshot": folder.join("closed.json").to_string_lossy() }),
            json!({ "release-map": "layers" }),
            json!("settle"),
            json!({ "snapshot": folder.join("ended.json").to_string_lossy() }),
        ]
    });
    let [opening, closed, ended] = ["opening.json", "closed.json", "ended.json"].map(|name| run.snapshot(name)["map"].take());
    assert_eq!((&opening["destroyed"], &opening["ending"]), (&json!(0), &json!(0)), "the map is still opening: {opening:#}\n{}", run.told());
    assert!(opening["showing"]["shown"].is_null(), "it has shown no picture yet: {opening:#}\n{}", run.told());
    assert!(closed["showing"].is_null(), "the window went on and closed the map while its layers were held: {closed:#}\n{}", run.told());
    assert_eq!(closed["ending"], 1, "the map ends behind the window, once its layers let go: {closed:#}\n{}", run.told());
    assert_eq!(ended["ending"], 0, "then it is gone: {ended:#}\n{}", run.told());
}

#[test]
fn a_paused_map_follows_the_wheel_and_keeps_what_it_shows_while_its_buildings_are_read_or_put_together() {
    use serde_json::json;

    const BUILDINGS_BELOW: f64 = 30.0;
    const WATER: f64 = 9.5;
    const LOOKS: u32 = 10;
    let define = format!("NDefines.NGraphics.MAP_BUILDINGS_SHRINK_DISTANCE = {BUILDINGS_BELOW}\nNDefines.NGraphics.CITY_SPRAWL_SHRINK_DISTANCE = 1\nNDefines.NGraphics.CAMERA_ZOOM_SPEED = 20\nNDefines.NFrontend.CAMERA_INTERPOLATION_SPEED = 1000000\n");
    let variant = common::map::Variant { files: &[("common/defines/zz_buildings.lua", &define)], ..Default::default() };
    let run = Scripted::run_with("held-buildings", &variant, |folder| {
        let seen = |name: &str| vec![json!({ "snapshot": folder.join(name).to_string_lossy() })];
        let frames = |count: u32| vec![json!({ "frames": { "count": count, "dt": 1.0 / 60.0 } })];
        let wheel = |lines: f64| vec![json!({ "wheel": { "x": 640.0, "y": 360.0, "dy": lines, "unit": "line" } })];
        let whole = || vec![json!({ "until-snapshot": { "at": "/map/unfinished", "is": [], "seconds": 60.0 } })];
        let zoom = |lines: f64| std::iter::repeat_with(|| [wheel(lines), frames(2)].concat()).take(20).flatten().collect::<Vec<_>>();
        let hold = || vec![json!({ "hold-map": "buildings" })];
        let while_held = |work: &str| {
            [
                zoom(1.0),
                vec![json!({ "until-map": { "held": "buildings", "seen": "reached", "seconds": 60.0 } })],
                seen(&format!("{work}-near.json")),
                wheel(-1.0),
                frames(2),
                seen(&format!("{work}-next.json")),
                frames(30),
                (0..LOOKS).flat_map(|look| [frames(3), seen(&format!("{work}-look-{look}.json"))].concat()).collect(),
                seen(&format!("{work}-held.json")),
                vec![json!({ "release-map": "buildings" })],
                whole(),
                frames(10),
                seen(&format!("{work}-whole.json")),
            ]
            .concat()
        };
        [
            vec![json!("settle")],
            hold(),
            vec![json!({ "app": { "Go": "Map" } })],
            whole(),
            frames(10),
            seen("opened.json"),
            while_held("read"),
            zoom(-1.0),
            whole(),
            seen("away.json"),
            hold(),
            while_held("built"),
        ]
        .concat()
    });
    let map = |name: &str| run.snapshot(name)["map"].take();
    let height = |map: &Value| map["camera"][2].as_f64().unwrap_or_else(|| panic!("the map is drawn from somewhere: {map:#}\n{}", run.told()));
    let beside_buildings = |map: &Value| {
        let layers: Vec<Value> = map["drawn"]["layers"].as_array().into_iter().flatten().filter(|layer| *layer != "buildings").cloned().collect();
        (layers, map["drawn"]["orders"].clone(), map["drawn"]["landCounters"].clone())
    };
    let limit = BUILDINGS_BELOW + WATER;
    let (opened, away) = (map("opened.json"), map("away.json"));
    assert!(height(&opened) > limit && height(&away) > limit, "the map opens, and zooms out again, above the height its buildings are drawn from: {opened:#} and {away:#}");
    assert_eq!(opened["drawn"]["orders"], true, "the opened map has its orders: {opened:#}\n{}", run.told());
    for work in ["read", "built"] {
        let [near, next, held, whole] = ["near", "next", "held", "whole"].map(|at| map(&format!("{work}-{at}.json")));
        assert!(height(&near) < limit, "{work}: the wheel brings the camera down past that height while the buildings are held: {near:#}\n{}", run.told());
        assert!(height(&next) > height(&near), "{work}: a wheel step moves the camera within two frames: {near:#} and {next:#}\n{}", run.told());
        let busy: Vec<Value> = (0..LOOKS).map(|look| map(&format!("{work}-look-{look}.json"))["waits"]["side"].take()).collect();
        assert!(busy.iter().any(|side| !side.to_string().contains("holds its layers")), "{work}: the map's thread is free while the buildings are held: {busy:#?}\n{}", run.told());
        assert_eq!(held["drawn"]["orders"], true, "{work}: the orders stay on the map meanwhile: {held:#}\n{}", run.told());
        assert_eq!(height(&held), height(&whole), "{work}: both pictures are drawn from the same place");
        assert_eq!(beside_buildings(&held), beside_buildings(&whole), "{work}: nothing but the buildings was missing: {held:#}\n{}", run.told());
        assert_ne!(held["waits"]["picture"], json!([]), "{work}: the picture is not called whole without its buildings: {held:#}\n{}", run.told());
    }
}
