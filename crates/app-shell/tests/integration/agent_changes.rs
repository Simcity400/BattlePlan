use std::path::Path;

use serde_json::{Value, json};

use crate::agent_cli::{Dir, cli, dir, ok, state_only};
use crate::agent_contract::refused;
use crate::common;

struct Session<'a>(&'a Dir);

impl Session<'_> {
    fn run(&self, args: &[&str]) -> Value {
        ok(self.0, &[args, &["--session", "default"]].concat())
    }

    fn refuse(&self, args: &[&str], code: &str) -> Value {
        refused(self.0, &[args, &["--session", "default"]].concat(), code)
    }
}

fn setting(reply: &Value, name: &str) -> String {
    reply["settings"].as_array().unwrap().iter().find(|setting| setting["name"] == name).unwrap_or_else(|| panic!("no {name} in {reply}"))["value"].as_str().unwrap().to_owned()
}

#[test]
fn every_setting_is_listed_with_its_choices_and_each_kind_can_be_changed() {
    let root = state_only("settings");
    let app = Session(&root);
    let all = app.run(&["app", "settings"]);
    let listed = all["settings"].as_array().unwrap();
    assert!(listed.len() > 100 && listed.iter().all(|setting| !setting["choices"].as_array().unwrap().is_empty()), "{}", listed.len());
    let folder = root.path.join("recordings");
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.to_str().unwrap();
    let changes = [
        ("appearance.scheme", "Light"), ("appearance.smooth_numbers", "off"), ("appearance.colour_saturation", "150"), ("typography.size", "18"), ("map.frame_limit", "60"),
        ("map.interface_scale", "125"), ("widgets.footers", "off"), ("widgets.top", "20"), ("map.fog", "off"), ("map.samples", "4"), ("map.texture", "Low"), ("map.volume.music", "30"), ("map.shadows", "off"),
        ("export_backend", "MediaFoundation"), ("show_hidden", "on"), ("folders.recordings", folder),
        ("sidebar.width", "300"), ("sidebar.shown", "off"), ("map.overlay", "5000,9000"), ("catalogue.look", "Gallery"), ("windows.battle.land", "Map"), ("windows.dossier_columns", "Two"),
        ("sidebar_icons", r##"{"page:overview":{"colour":"#ff0000","icon":{"Named":"anchor"}}}"##), ("widget_icons", r##"{"scoreboard":{"colour":"#00ff00","icon":null}}"##),
        ("windows.battle.folds.land.Equipment", "on"), ("windows.battle.folds.naval.Fleet", "off"), ("windows.battle.choices.land.Course", "Progress"), ("map.visual_mods", r#"[{"id":"zz","name":"Z"}]"#),
    ];
    for (name, value) in changes {
        assert_ne!(setting(&all, name), value, "{name} starts at something else, so the change is seen");
    }
    let sets: Vec<String> = changes.iter().map(|(name, value)| format!("{name}={value}")).collect();
    let args: Vec<&str> = ["app", "settings"].into_iter().chain(sets.iter().flat_map(|set| ["--set", set.as_str()])).collect();
    let changed = app.run(&args);
    let after = app.run(&["app", "settings"]);
    for (name, value) in changes {
        assert_eq!((setting(&changed, name).as_str(), setting(&after, name).as_str()), (value, value), "{name}");
    }
    app.run(&["app", "settings", "--set", &format!("folders.recordings={folder}/"), "--set", "typography.size=17"]);
    let back = app.run(&["app", "settings", "--set", "windows.battle.folds.land.Equipment=default", "--set", "windows.battle.choices.land.Course=default", "--set", "map.shadows=game", "--set", "map.samples=game", "--set", "map.frame_limit=default", "--set", "folders.recordings=none", "--set", "map.overlay=default", "--set", "sidebar_icons=default", "--set", "map.visual_mods=game"]);
    for (name, value) in [("windows.battle.folds.land.Equipment", "default"), ("windows.battle.choices.land.Course", "default"), ("map.shadows", "game"), ("map.samples", "game"), ("map.frame_limit", "default"), ("map.overlay", "default"), ("sidebar_icons", "{}"), ("map.visual_mods", "game")] {
        assert_eq!(setting(&back, name), value, "{name} goes back");
    }
    let themes = app.run(&["app", "settings", "--match", "appearance.theme"]);
    assert_eq!(themes["settings"].as_array().unwrap().len(), 1);
    let (shown, other) = (setting(&themes, "appearance.theme"), themes["settings"][0]["choices"].as_array().unwrap().iter().rev().find(|id| **id != themes["settings"][0]["value"]).unwrap().as_str().unwrap().to_owned());
    assert_ne!(shown, other);
    assert_eq!(setting(&app.run(&["app", "settings", "--set", &format!("appearance.theme={other}")]), "appearance.theme"), other);
    let keys = app.run(&["app", "settings", "--match", "keys."]);
    let names: Vec<&str> = keys["settings"].as_array().unwrap().iter().map(|setting| setting["name"].as_str().unwrap()).collect();
    assert_eq!(setting(&app.run(&["app", "settings", "--set", &format!("{}=Ctrl+Shift+F11", names[0])]), names[0]), "Ctrl+Shift+F11");
    app.refuse(&["app", "settings", "--set", &format!("{}=Ctrl+Shift+F11", names[1])], "app.refused");
    let near = app.refuse(&["app", "settings", "--set", "appearance.sceme=Dark"], "setting.unknown");
    assert_eq!(near["details"]["nearest"][0], "appearance.scheme");
    for wrong in ["appearance.scheme=Blue", "typography.size=99", "map.volume.music=101", "map.samples=3", "map.texture=Huge", "folders.game=C:/nowhere", "appearance.theme=nosuch", "export_backend=Gif", "widgets.top=7", "sidebar.width=900", "map.overlay=5", "windows.designs=oops", "widget_icons=[]", "windows.battle.choices.land.Course=5",
        r#"backdrops=[{"name":"never-stored.png","label":"X"}]"#, r#"windows.designs=[{"recording":"R","branch":1,"source":"S","hour":0,"edit":"{}"}]"#,
        r#"sidebar_icons={"overview":{"colour":null,"icon":null}}"#, r#"widget_icons={"scorebord":{"colour":null,"icon":null}}"#, r#"sidebar_icons={"map":{"colour":null,"icon":{"Named":"anchr"}}}"#,
        r##"sidebar_icons={"map":{"color":"#ff0000"}}"##, r#"widget_icons={"scoreboard":{"icon":{"Image":"never-stored.png"}}}"#] {
        app.refuse(&["app", "settings", "--set", "show_hidden=off", "--set", wrong], "setting.value");
    }
    assert_eq!(setting(&app.run(&["app", "settings", "--match", "show_hidden"]), "show_hidden"), "on", "one wrong value changes nothing");
}

#[test]
fn a_page_is_made_filled_arranged_copied_ordered_and_deleted() {
    let root = state_only("pages");
    let app = Session(&root);
    let overview = app.run(&["app", "page", "overview", "--views"]);
    assert!(overview["widgets"].as_array().unwrap().len() > 1 && overview["position"] == 1, "{overview}");
    let views: Vec<&str> = overview["views"].as_array().unwrap().iter().map(|view| view["view"].as_str().unwrap()).collect();
    let made = app.run(&["app", "page", "--new", "Mine"]);
    assert_eq!((&made["page"]["title"], &made["widgets"]), (&json!("Mine"), &json!([])));
    let filled = app.run(&["app", "page", "Mine", "--add", views[0], "--add", views[1]]);
    let numbers: Vec<String> = filled["widgets"].as_array().unwrap().iter().map(|widget| widget["n"].to_string()).collect();
    assert_eq!(filled["widgets"].as_array().unwrap().iter().map(|widget| widget["view"].as_str().unwrap()).collect::<Vec<_>>(), views[..2]);
    let placed = app.run(&["app", "page", "Mine", "--place", &format!("{}=0,0,1/2,8", numbers[0]), "--place", &format!("{}=1/2,0,1/2,8", numbers[1])]);
    let places: Vec<&str> = placed["widgets"].as_array().unwrap().iter().map(|widget| widget["place"].as_str().unwrap()).collect();
    assert_eq!(places, ["0,0,1/2,8", "1/2,0,1/2,8"], "{placed}");
    let copy = app.run(&["app", "page", "Mine", "--duplicate", "Copy"]);
    assert_eq!((&copy["page"]["title"], copy["widgets"].as_array().unwrap().len()), (&json!("Copy"), 2), "{copy}");
    let first = app.run(&["app", "page", "Copy", "--position", "1"]);
    assert_eq!(first["position"], 1);
    let renamed = app.run(&["app", "page", "Copy", "--rename", "Second"]);
    assert_eq!(renamed["page"]["title"], "Second");
    let fewer = app.run(&["app", "page", "Second", "--remove", &numbers[0]]);
    assert_eq!(fewer["widgets"].as_array().unwrap().len(), 1);
    app.run(&["app", "page", "Second", "--delete"]);
    app.refuse(&["app", "page", "Second"], "page.unknown");
    app.refuse(&["app", "page", "Mine", "--add", "nosuch/view"], "view.unknown");
    app.refuse(&["app", "page", "Mine", "--remove", "999"], "widget.unknown");
    app.refuse(&["app", "page", "Mine", "--place", &format!("{}=2,0,1,1", numbers[0])], "args.invalid");
    app.refuse(&["app", "page", "Mine", "--delete", "--rename", "Both"], "args.invalid");
    let count = overview["widgets"].as_array().unwrap().len();
    let removed = overview["widgets"][0]["n"].to_string();
    assert_eq!(app.run(&["app", "page", "overview", "--remove", &removed])["widgets"].as_array().unwrap().len(), count - 1);
    assert_eq!(app.run(&["app", "page", "overview", "--reset"])["widgets"].as_array().unwrap().len(), count, "a built-in page comes back as it was");
    app.run(&["app", "open", root.recording().to_str().unwrap()]);
    app.run(&["app", "show", "page:overview"]);
    app.run(&["app", "click", "Edit Layout"]);
    app.refuse(&["app", "page", "overview", "--remove", &removed], "page.editing");
}

#[test]
fn a_widget_compares_another_campaign_and_goes_back_to_the_one_shown() {
    let root = state_only("compare");
    let app = Session(&root);
    let (first, second) = (root.recording(), root.path.join("second.battleplan"));
    common::cached_fixture_recording(&second, b"agent-compared", 48);
    app.run(&["app", "open", first.to_str().unwrap(), "--hour", "20"]);
    app.run(&["app", "show", "page:overview"]);
    assert_eq!(app.run(&["app", "widget", "1"])["campaign"], Value::Null);
    let beside = app.run(&["app", "widget", "1", "--campaign", second.to_str().unwrap()]);
    assert_eq!(beside["campaign"].as_str().map(Path::new), Some(second.as_path()), "{beside}");
    let near = root.command().current_dir(&root.path).args(["app", "widget", "2", "--campaign", "second.battleplan", "--session", "default"]).output().unwrap();
    let near: Value = serde_json::from_slice(&near.stdout).unwrap();
    assert_eq!(near["result"]["campaign"].as_str().map(Path::new), Some(second.as_path()), "a relative path is the caller's, not the session's: {near}");
    let torn = root.path.join("torn.battleplan");
    std::fs::write(&torn, "torn").unwrap();
    app.refuse(&["app", "widget", "economy/1", "--campaign", torn.to_str().unwrap()], "recording.unreadable");
    assert_eq!(app.run(&["app", "state", "--fields", "page"])["page"]["id"], "overview", "a refused comparison turns no page");
    assert_eq!(app.run(&["app", "state", "--fields", "recording"])["recording"]["path"].as_str().map(Path::new), Some(first.as_path()), "the page still shows the first");
    assert_eq!(app.run(&["app", "widget", "1", "--campaign", "shown"])["campaign"], Value::Null);
    app.refuse(&["app", "widget", "1", "--campaign", root.path.join("none.battleplan").to_str().unwrap()], "recording.notFound");
}

#[test]
fn a_recording_is_renamed_and_its_flag_is_set() {
    let root = state_only("rename");
    let app = Session(&root);
    let file = root.recording();
    let named = app.run(&["recording", "edit", file.to_str().unwrap(), "--name", "Spain Again", "--flag", "zza"]);
    let now = root.path.join("Spain Again.battleplan");
    assert_eq!((named["path"].as_str().map(Path::new), &named["flag"]), (Some(now.as_path()), &json!("ZZA")));
    assert!(now.is_file() && !file.exists());
    let taken = root.path.join("Taken.battleplan");
    std::fs::copy(&now, &taken).unwrap();
    let beside = app.run(&["recording", "edit", now.to_str().unwrap(), "--name", "Taken"]);
    let numbered = root.path.join("Taken (2).battleplan");
    assert_eq!(beside["path"].as_str().map(Path::new), Some(numbered.as_path()), "a name that is taken is numbered, and the reply says which file it is now");
    assert!(numbered.is_file() && taken.is_file() && !now.exists());
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::File::options().read(true).share_mode(1).open(&numbered).unwrap();
        app.refuse(&["recording", "edit", numbered.to_str().unwrap(), "--name", "Held", "--flag", "zzb"], "recording.notChanged");
        drop(held);
        assert!(numbered.is_file());
    }
    assert_eq!(app.run(&["recording", "edit", numbered.to_str().unwrap(), "--name", "Last"])["flag"], "ZZA", "a rename that failed left the flag alone");
    let last = root.path.join("Last.battleplan");
    assert_eq!(app.run(&["recording", "edit", last.to_str().unwrap(), "--flag", "none"])["flag"], Value::Null);
    app.refuse(&["recording", "edit", last.to_str().unwrap()], "args.missing");
}

#[test]
fn a_file_window_never_opens_and_takes_the_file_it_is_given() {
    let root = dir("files");
    let app = Session(&root);
    app.run(&["app", "show", "settings:appearance"]);
    app.run(&["app", "click", "Import A Theme"]);
    let needed = app.refuse(&["app", "click", "Choose A File"], "ui.needsFile");
    assert!(needed["hint"].as_str().unwrap().contains("--file"), "{needed}");
    app.refuse(&["app", "drag", "Choose A File", "--by", "1,0"], "ui.needsFile");
    let bad = root.path.join("bad.json");
    std::fs::write(&bad, "{}").unwrap();
    app.refuse(&["app", "click", "Choose A File", "--file", bad.to_str().unwrap()], "ui.fileRefused");
    app.run(&["app", "show", "settings:folders"]);
    let game = app.run(&["app", "ui", "--limit", "0", "--match", "Choose"])["nodes"][0]["ref"].as_str().unwrap().to_owned();
    app.refuse(&["app", "click", &format!("ref:{game}"), "--file", root.path.to_str().unwrap()], "ui.fileRefused");
    app.run(&["app", "show", "settings:appearance"]);
    let recording = root.recording();
    let (_, unused) = cli(&root, &["app", "click", "Appearance", "--file", recording.to_str().unwrap(), "--session", "default"]);
    assert_eq!(unused["warnings"][0]["code"], "ui.fileUnused", "{unused}");
    app.run(&["app", "click", "New Theme"]);
    app.run(&["app", "click", "Create Theme"]);
    let kept = root.path.join("kept.json");
    std::fs::write(&kept, "mine").unwrap();
    for more in [&[][..], &["--double"]] {
        app.refuse(&[&["app", "click", "Export Theme: New Theme", "--file", kept.to_str().unwrap()], more].concat(), "path.exists");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "mine", "a path that is refused is never written: {more:?}");
    }
    let made = root.path.join("made.json");
    let (_, exported) = cli(&root, &["app", "click", "Export Theme: New Theme", "--file", made.to_str().unwrap(), "--session", "default"]);
    assert_eq!((&exported["ok"], &exported["warnings"], made.is_file()), (&json!(true), &Value::Null, true), "{exported}");
    assert!(std::fs::read_to_string(&made).unwrap().contains("battleplan-theme"));
}

const FIND_GUI: &str = r#"guiTypes = {
	containerWindowType = {
		name = "MapmodesInterface_Ingame"
		position = { x = 0 y = 0 }
		size = { width = 64 height = 16 }
		buttonType = { name = "open_find_view_button" position = { x = 0 y = 0 } spriteType = "GFX_zz_counter" shortcut = "F" }
	}
	containerWindowType = {
		name = "find_view_item"
		size = { width = 160 height = 20 }
		instantTextboxType = { name = "name" position = { x = 0 y = 0 } font = "zz_font" maxWidth = 160 maxHeight = 20 }
	}
	containerWindowType = {
		name = "find_view"
		position = { x = 20 y = 20 }
		size = { width = 200 height = 160 }
		editBoxType = { name = "to_find_text" position = { x = 0 y = 0 } size = { x = 160 y = 20 } font = "zz_font" text = "" }
		containerWindowType = {
			name = "results_window"
			position = { x = 0 y = 24 }
			size = { width = 200 height = 100 }
			gridboxtype = { name = "results_grid_box" position = { x = 0 y = 0 } size = { width = 200 height = 100 } slotsize = { width = 160 height = 20 } max_slots_horizontal = 1 format = "UPPER_LEFT" }
		}
		buttonType = { name = "find_button" position = { x = 0 y = 130 } spriteType = "GFX_zz_counter" shortcut = "RETURN" }
		buttonType = { name = "goto_home_button" position = { x = 40 y = 130 } spriteType = "GFX_zz_counter" }
		buttonType = { name = "back_button" position = { x = 80 y = 130 } spriteType = "GFX_zz_counter" shortcut = "ESCAPE" }
	}
}
"#;

#[test]
fn the_map_is_framed_read_and_moved_by_hand() {
    let session = common::map::Session::new("map-changes");
    let recording = session.folder.join("map.battleplan");
    let game = common::map::world_with(&recording, &common::map::Variant { files: &[("interface/zz_find.gui", FIND_GUI)], ..Default::default() });
    session.open(&game, &recording);
    session.loaded(0, &[]);
    assert_eq!(unnamed(&session.ok(&["app", "ui", "--all", "--limit", "0"])), [""; 0], "everything on a map that takes a click has a name");
    let camera = || {
        let camera = session.ok(&["app", "state", "--fields", "map"])["map"]["camera"].clone();
        ["x", "z", "height"].map(|side| camera[side].as_f64().unwrap_or_default())
    };
    let away = || session.ok(&["app", "map", "--move", "60,60,30"]);
    for frame in ["province:1", "province:4", "territory:ZZA", "front:ZZA", "unit:1", "province:1"] {
        away();
        let before = camera();
        assert_eq!(session.ok(&["app", "map", "--frame", frame])["framed"], frame);
        assert_ne!(camera(), before, "{frame} moves the camera, even to what it framed before");
    }
    for (frame, code) in [("province:9999", "map.frameMissing"), ("territory:QQQ", "map.frameMissing"), ("unit:999999", "map.frameMissing"), ("fleet:1", "map.frameUnsupported")] {
        let before = camera();
        assert_eq!(session.cli(&["app", "map", "--frame", frame])["error"]["code"], code, "{frame}");
        assert_eq!(camera(), before, "{frame} is refused, so the camera stays");
    }
    let mode = || session.ok(&["app", "map", "--report"])["report"]["mode"].clone();
    let before = mode();
    assert_eq!(session.cli(&["app", "map", "--mode", "terrain", "--frame", "unit:999999"])["error"]["code"], "map.frameMissing");
    assert_eq!(mode(), before, "a frame that is refused leaves the mode alone too");
    session.ok(&["app", "map", "--move", "16,16,60"]);
    let card = session.ok(&["app", "hover", "map:16,16"]);
    assert!(card["tooltip"]["title"].as_str().is_some_and(|title| !title.is_empty()), "the map's own card is read: {card}");
    let landed = session.ok(&["app", "map", "--frame", "province:4"])["camera"].clone();
    session.ok(&["app", "wait", "--seconds", "1"]);
    let later = session.ok(&["app", "map"])["camera"].clone();
    let apart = |side: &str| (landed[side].as_f64().unwrap() - later[side].as_f64().unwrap()).abs();
    assert!(["x", "z", "height"].iter().all(|side| apart(side) < 0.5), "the reply waits until the map is there: {landed} then {later}");
    session.ok(&["app", "settings", "--set", "keys.map.find=Shift+K", "--set", "map.frame_limit=30", "--set", "map.cityNames=off"]);
    session.ok(&["app", "click", "map:32,32"]);
    session.ok(&["app", "key", "shift+K"]);
    let typed = session.ok(&["app", "type", "Zedland"]);
    assert_eq!((&typed["pictured"], &typed["waiting"]), (&json!(true), &Value::Null), "a search waits for no names the map does not draw");
    session.ok(&["app", "map", "--move", "20,20,40"]);
    session.ok(&["app", "click", "Zedland", "--role", "button"]);
    session.ok(&["app", "key", "shift+K"]);
    session.ok(&["app", "show", "settings:about"]);
    assert_eq!(session.cli(&["app", "type", "lost"])["error"]["code"], "ui.notFocused", "the map's search takes no typing from behind the settings");
    session.ok(&["app", "show", "map"]);
    session.ok(&["app", "type", "Bexmark"]);
    session.ok(&["app", "key", "Escape"]);
    session.ok(&["app", "map", "--move", "32,32,60"]);
    session.ok(&["app", "click", "map:32,32", "--hold", "ctrl"]);
    let [before, ..] = camera();
    session.ok(&["app", "settings", "--set", "keys.map.pan-right=Shift+L"]);
    session.ok(&["app", "key", "shift+L", "--seconds", "0.5"]);
    let [after, ..] = camera();
    assert_ne!(after, before, "holding a key keeps the map moving, round this small world as often as the machine is fast");
    session.ok(&["app", "map", "--move", "32,32,60"]);
    session.ok(&["app", "drag", "map:32,32", "--by", "150,0", "--button", "middle"]);
    assert!((camera()[0] - 32.0).abs() > 0.5, "the middle button drags the map: {:?}", camera());
    let picture = session.folder.join("beside.png");
    let render = |more: &[&str]| {
        let args = [&["render", recording.to_str().unwrap(), "--target", "map", "--hour", "0", "--size", "640x360", "--out", picture.to_str().unwrap(), "--session", "map-changes"], more].concat();
        session.cli(&args)
    };
    for wrong in [&["--layout", "corner"][..], &["--slot", "overview/1"], &["--layout", "two-beside", "--slot", "overview/1"]] {
        assert_eq!(render(wrong)["error"]["code"], "options.invalid", "{wrong:?}");
    }
    assert_eq!(render(&["--layout", "corner", "--slot", "overview/9999"])["error"]["code"], "target.invalid");
    let page = [&["render", recording.to_str().unwrap(), "--target", "page:overview", "--preset", "1:1", "--slot", "overview/1", "--slot", "overview/9999", "--hour", "0", "--out", picture.to_str().unwrap()][..]].concat();
    assert_eq!(session.cli(&page)["error"]["code"], "target.invalid", "a widget asked for is never left out quietly");
    let made = render(&["--layout", "corner", "--corner", "bottom-left", "--slot", "overview/1"]);
    assert_eq!(made["ok"], true, "{made}");
    assert!(picture.is_file());
}

#[test]
fn a_reply_waits_until_the_window_it_opened_is_filled() {
    let root = state_only("dossier");
    let recording = root.path.join("leaders.battleplan");
    dashboard_base::test_fixtures::fixture_leaders_recording(&recording, b"agent-dossier", &dashboard_base::test_fixtures::LEADERS_LOADED);
    let app = Session(&root);
    app.run(&["app", "open", recording.to_str().unwrap(), "--hour", "20"]);
    let made = app.run(&["app", "page", "--new", "Commanders"]);
    let page = made["page"]["id"].as_str().unwrap();
    app.run(&["app", "page", page, "--add", "generals/default"]);
    app.run(&["app", "show", &format!("page:{page}")]);
    let in_the_window = || {
        let listing = app.run(&["app", "ui", "--all", "--limit", "0"]);
        let nodes = listing["nodes"].as_array().unwrap().iter().skip_while(|node| node["role"] != "dialog");
        nodes.map(|node| format!("{} {} {}", node["role"], node["name"], node["box"])).collect::<Vec<_>>()
    };
    let opened = app.run(&["app", "click", "Varo Quill", "--state"]);
    assert_eq!((opened["state"]["details"].as_array().map(Vec::len), &opened["pictured"]), (Some(1), &json!(true)), "{opened}");
    let at_once = in_the_window();
    app.run(&["app", "wait", "--seconds", "0.6"]);
    assert_eq!(at_once, in_the_window(), "the dossier is complete when the click is answered");
    assert!(at_once.iter().any(|node| node.contains("Commanding Since")), "{at_once:?}");
}

#[test]
fn a_reply_waits_for_menus_and_leaves_the_campaigns_clock_where_it_was() {
    let root = state_only("settling");
    let app = Session(&root);
    app.run(&["app", "settings", "--set", "appearance.motion=Full"]);
    app.run(&["app", "open", root.recording().to_str().unwrap(), "--hour", "4"]);
    app.run(&["app", "show", "page:overview"]);
    let played = app.run(&["app", "playback", "--play", "--hours-per-second", "60", "--state"]);
    let hour = |reply: &Value| reply["playhead"]["hour"].as_f64().unwrap();
    assert_eq!((hour(&played), hour(&played["state"]), hour(&app.run(&["app", "playback"]))), (4.0, 4.0, 4.0), "the campaign plays only while an agent lets time run");
    app.run(&["app", "hover", "at:400,400"]);
    assert_eq!(hour(&app.run(&["app", "playback"])), 4.0, "pointing does not play on");
    app.run(&["app", "playback", "--seek", "8", "--play", "--no-settle"]);
    app.run(&["app", "wait", "--pictured"]);
    assert_eq!(hour(&app.run(&["app", "playback"])), 8.0, "nor does waiting for the picture");
    app.run(&["app", "wait", "--seconds", "0.2"]);
    assert!(hour(&app.run(&["app", "playback"])) > 8.0, "and then it does");
    app.run(&["app", "playback", "--pause"]);
    let boxes = || {
        let listing = app.run(&["app", "ui", "--all", "--limit", "0"]);
        listing["nodes"].as_array().unwrap().iter().map(|node| format!("{} {} {}", node["role"], node["name"], node["box"])).collect::<Vec<_>>()
    };
    for step in [&["app", "widget", "1", "--menu", "settings"][..], &["app", "widget", "1", "--menu", "close"], &["app", "show", "settings:appearance"], &["app", "show", "settings:map"]] {
        app.run(step);
        let at_once = boxes();
        app.run(&["app", "wait", "--seconds", "0.6"]);
        assert_eq!(at_once, boxes(), "{step:?} is over when it is answered");
    }
}

fn unnamed(listing: &Value) -> Vec<String> {
    let actions = |node: &Value| node["actions"].as_array().is_some_and(|actions| app_runtime::agent::ops::takes_clicks(node["role"].as_str().unwrap(), actions.iter().filter_map(Value::as_str)));
    listing["nodes"].as_array().unwrap().iter().filter(|node| actions(node) && node["name"].as_str().unwrap().trim().is_empty()).map(|node| format!("{} {} at {}", node["role"], node["value"], node["box"])).collect()
}

#[test]
fn everything_the_app_does_names_the_command_that_does_it() {
    use app_agent::{reach::Reach, registry};
    let tables = || app_runtime::agent::reach::TABLES.iter().chain(app_ui::reach::TABLES);
    let root = state_only("reach");
    let listed = Session(&root).run(&["app", "settings"]);
    let settings: Vec<&str> = listed["settings"].as_array().unwrap().iter().map(|setting| setting["name"].as_str().unwrap()).collect();
    let answers = |command: &str, argument: &str| registry::shown().find(|shown| shown.name == command).is_some_and(|command| !command.unstable() && (argument.is_empty() || command.arg(argument).is_some()));
    let mut wrong = Vec::new();
    for (kind, entries) in tables() {
        for (name, reach) in *entries {
            let held = match *reach {
                Reach::Command(command, argument) => answers(command, argument),
                Reach::Setting(setting) => settings.contains(&setting),
                Reach::In(other) => tables().any(|(kind, _)| kind.replace(' ', "") == other),
                Reach::Click(why) | Reach::Inside(why) => why.split(' ').count() > 2,
            };
            if !held {
                wrong.push(format!("{kind}::{name}: {reach:?}"));
            }
        }
    }
    let panel = include_str!("../../../recorder-app/src/reach.rs");
    let named: Vec<Vec<&str>> = panel.split("Command(").skip(1).map(|rest| rest.split(')').next().unwrap().split(',').map(|word| word.trim().trim_matches('"')).collect()).collect();
    assert!(!named.is_empty(), "the recorder panel's table is read");
    wrong.extend(named.iter().filter(|words| !answers(words[0], words[1])).map(|words| format!("the recorder panel: {words:?}")));
    assert!(wrong.is_empty(), "these name a command, argument or setting that does not exist:\n{}", wrong.join("\n"));
}

#[test]
fn everything_that_takes_a_click_has_a_name_an_agent_can_find() {
    use app_shell::settings_page::{MAP_PAGES, SECTIONS};
    use app_state::app::Section;
    let root = state_only("named");
    let app = Session(&root);
    app.run(&["app", "open", root.recording().to_str().unwrap(), "--hour", "20"]);
    let pages: Vec<String> = app.run(&["app", "state", "--fields", "pages"])["pages"].as_array().unwrap().iter().map(|page| format!("page:{}", page["id"].as_str().unwrap())).collect();
    let settings = SECTIONS.iter().map(|(section, _)| if matches!(section, Section::Map(_)) { "settings:map".to_owned() } else { format!("settings:{section:?}").to_lowercase() });
    let mut nameless = Vec::new();
    let mut read = |place: &str| {
        let listing = app.run(&["app", "ui", "--all", "--limit", "0"]);
        nameless.extend(unnamed(&listing).into_iter().map(|node| format!("{place}: {node}")));
        listing
    };
    for place in pages.into_iter().chain(settings) {
        app.run(&["app", "show", &place]);
        read(&place);
    }
    app.run(&["app", "show", "settings:map"]);
    let mut shown = std::collections::BTreeSet::new();
    for (_, label) in MAP_PAGES {
        app.run(&["app", "click", label]);
        let names: Vec<String> = read(label)["nodes"].as_array().unwrap().iter().map(|node| node["name"].to_string()).collect();
        assert!(shown.insert(names), "{label} opens a page of its own");
    }
    assert!(nameless.is_empty(), "{} controls take a click but have no name:\n{}", nameless.len(), nameless.join("\n"));
}
