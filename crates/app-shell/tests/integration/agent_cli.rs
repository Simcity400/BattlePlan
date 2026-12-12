use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = program().args(["session", "stop", "--all"]).env("BATTLEPLAN_AGENT_DIR", self.0.join("agent")).output();
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let root = std::env::temp_dir().join(format!("battleplan-agent-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    Dir(root)
}

fn program() -> Command {
    let mut command = Command::new(common::battleplan());
    command.env("BATTLEPLAN_CLI_SHIM", "1");
    command.env("BATTLEPLAN_BUNDLED_FONTS", "1");
    command.env("BATTLEPLAN_TEST_SHADER_CACHE", std::env::temp_dir().join("battleplan-test-shaders"));
    command
}

fn cli(root: &Dir, args: &[&str]) -> (Output, Value) {
    let output = program().args(args).env("BATTLEPLAN_AGENT_DIR", root.0.join("agent")).output().expect("the program starts");
    let reply = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{args:?} replies with one JSON envelope: {e}\n{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)));
    (output, reply)
}

fn ok(root: &Dir, args: &[&str]) -> Value {
    let (output, reply) = cli(root, args);
    assert!(output.status.success() && reply["ok"] == true, "{args:?}: {reply}");
    let defs = app_agent::registry::defs();
    app_agent::validate::check(&reply, &json!({ "$ref": "#/$defs/Envelope" }), &defs).unwrap_or_else(|why| panic!("{args:?}: the envelope breaks its schema: {why}"));
    let command = app_agent::registry::find(reply["command"].as_str().unwrap()).unwrap();
    app_agent::validate::check(&reply["result"], &(command.result)(), &defs).unwrap_or_else(|why| panic!("{args:?}: the result breaks {}'s schema: {why}
{reply}", command.name));
    reply["result"].clone()
}

#[test]
fn a_headless_wait_advances_the_clock_once_including_a_fractional_frame() {
    let root = dir("wait-clock");
    let recording = root.0.join("campaign.battleplan");
    common::cached_fixture_recording(&recording, b"wait-clock", 96);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default", "--hour", "10"]);
    ok(&root, &["app", "playback", "--session", "default", "--play", "--hours-per-second", "60", "--no-settle"]);
    let hour = || ok(&root, &["app", "playback", "--session", "default"])["playhead"]["hour"].as_i64().unwrap();
    let before = hour();
    ok(&root, &["app", "wait", "--session", "default", "--seconds", "0.25"]);
    assert_eq!(hour() - before, 15);
}

#[test]
fn every_command_answers_its_help_and_the_schema_lists_it() {
    let root = dir("schema");
    let schema = ok(&root, &["schema"]);
    assert_eq!(schema["schemaVersion"], 1);
    let names: Vec<&str> = schema["commands"].as_array().unwrap().iter().map(|command| command["name"].as_str().unwrap()).collect();
    for wanted in ["data read", "render", "export", "session start", "app click", "record status", "dev record"] {
        assert!(names.contains(&wanted), "{wanted} is in the schema");
    }
    let dev = schema["commands"].as_array().unwrap().iter().find(|command| command["name"] == "dev inspect").unwrap();
    assert_eq!(dev["unstable"], true, "developer tools are marked unstable");
    let one = ok(&root, &["schema", "data", "read"]);
    assert_eq!(one["commands"].as_array().unwrap().len(), 1);
    let help = program().args(["render", "--help"]).output().unwrap();
    assert!(help.status.success(), "help is not an error");
    assert!(String::from_utf8_lossy(&help.stdout).contains("Needs --confirm: ask the user"));
    let overview = String::from_utf8_lossy(&program().arg("--help").output().unwrap().stdout).into_owned();
    assert!(overview.contains("Developer (unstable"), "the overview lists the developer tools under their own heading");
    let (gone, reply) = cli(&root, &["export-video", "a.battleplan"]);
    assert_eq!((gone.status.code(), reply["error"]["code"].as_str()), (Some(2), Some("command.unknown")), "export-video is refused by name and points at export");
}

#[test]
fn the_mcp_server_offers_one_tool_per_command_and_replies_with_the_cli_envelope() {
    let root = dir("mcp");
    let recording = root.0.join("campaign.battleplan");
    common::cached_fixture_recording(&recording, b"mcp-campaign", 48);
    let mut child = program().arg("mcp").env("BATTLEPLAN_AGENT_DIR", root.0.join("agent")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut ask = |id: u64, method: &str, params: Value| -> Value {
        writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
        loop {
            let line = lines.next().expect("a reply").unwrap();
            let message: Value = serde_json::from_str(&line).unwrap();
            if message["id"] == id {
                return message;
            }
        }
    };
    let init = ask(1, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } }));
    assert_eq!(init["result"]["serverInfo"]["name"], "battleplan");
    let listed = ask(2, "tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|tool| tool["name"] == "data_read") && !tools.iter().any(|tool| tool["name"].as_str().unwrap().starts_with("dev_")), "developer tools only when asked");
    assert!(listed["result"].to_string().len() <= 28 * 1024, "the tool list keeps to its budget");
    let read = ask(3, "tools/call", json!({ "name": "data_read", "arguments": { "recording": recording, "dataset": "world.factories", "hour": 30 } }));
    let text: Value = serde_json::from_str(read["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let (_, direct) = cli(&root, &["data", "read", recording.to_str().unwrap(), "world.factories", "--hour", "30"]);
    assert_eq!(text, direct, "a tool call replies with exactly the CLI's envelope");
    let refused = ask(4, "tools/call", json!({ "name": "data_describe", "arguments": { "dataset": "world.factorys" } }));
    assert_eq!(refused["result"]["isError"], true);
    let error: Value = serde_json::from_str(refused["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(error["error"]["code"], "dataset.unknown");

    let profile = root.0.join("source");
    let config = platform::Folders::under(&profile, &profile).config().unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let mut settings = app_state::settings::Settings::default();
    settings.appearance.scheme = app_state::settings::Scheme::Light;
    let mut pages = app_shell::catalogue::build().document();
    pages.pages[0].label = "My overview".into();
    let documents = [
        ("settings.json", json!(app_state::document::Stored(settings))),
        ("pages.json", json!(app_state::document::Stored(pages))),
        ("campaign-notes.json", json!(app_state::document::Stored(app_state::session::CampaignNotes::default()))),
    ];
    for (name, document) in &documents {
        std::fs::write(config.join(name), serde_json::to_vec(document).unwrap()).unwrap();
    }
    let copied = || {
        let data = root.0.join("agent/sessions/shared/data");
        let destination = platform::Folders::under(&data, &data).config().unwrap();
        for (name, document) in &documents {
            let bytes = std::fs::read(destination.join(name)).unwrap_or_else(|error| panic!("{name} missing from session: {error}"));
            assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), *document, "{name}");
        }
    };
    let started = ask(5, "tools/call", json!({ "name": "session_start", "arguments": { "id": "shared", "fromProfile": true, "data": profile } }));
    assert_eq!(started["result"]["isError"], false, "{started}");
    copied();
    ok(&root, &["session", "stop", "shared"]);
    let replacement = ok(&root, &["session", "start", "shared", "--from-profile", "--data", profile.to_str().unwrap(), "--idle", &i64::MAX.to_string()]);
    copied();

    let default = ok(&root, &["session", "start"]);
    let folder = PathBuf::from(default["folder"].as_str().unwrap());
    let mut stale = app_agent::sessions::read(&folder).unwrap();
    stale.build = "older build".into();
    app_agent::sessions::write(&folder, &stale).unwrap();
    let restarted = ask(6, "tools/call", json!({ "name": "app_state", "arguments": { "session": "default" } }));
    assert_eq!(restarted["result"]["isError"], false, "{restarted}");
    let reply: Value = serde_json::from_str(restarted["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(reply["warnings"][0]["code"], "session.restarted");
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default"]);
    let shown = ok(&root, &["app", "show", "analytics", "--session", "default"]);
    let widget = shown["page"]["widgets"][0]["n"].as_u64().unwrap().to_string();
    ok(&root, &["app", "widget", &widget, "--session", "default", "--title", "Custom title"]);
    let reset = ask(7, "tools/call", json!({ "name": "app_widget", "arguments": { "session": "default", "widget": widget, "noTitle": true, "noSettle": true } }));
    let reset: Value = serde_json::from_str(reset["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(reset["ok"], true, "{reset}");
    assert_eq!(reset["result"]["settled"], false);
    assert_ne!(reset["result"]["title"], "Custom title");
    drop(stdin);
    assert!(child.wait().unwrap().success(), "closing stdin ends the server");
    let remaining = ok(&root, &["session", "list"]);
    assert_eq!(remaining["sessions"].as_array().unwrap().len(), 1, "the server stops the default it restarted");
    assert_eq!(remaining["sessions"][0]["state"], "running");
    assert_eq!(remaining["sessions"][0]["pid"], replacement["pid"], "the replacement belongs to another client");
}

#[test]
fn a_headless_session_opens_seeks_lists_and_shoots_and_cleans_up_after_itself() {
    let root = dir("session");
    let recording = root.0.join("campaign.battleplan");
    common::cached_fixture_recording(&recording, b"session-campaign", 48);
    let recording = recording.to_str().unwrap().to_owned();
    let started = ok(&root, &["session", "start", "test-1", "--size", "960x600", "--idle", "5"]);
    let folder = PathBuf::from(started["folder"].as_str().unwrap());
    assert!(folder.starts_with(root.0.join("agent")), "the session lives in the agent folder only");
    let opened = ok(&root, &["app", "open", &recording, "--session", "test-1", "--hour", "30"]);
    assert_eq!(opened["playhead"]["hour"], 30);
    let sought = ok(&root, &["app", "playback", "--seek", "20", "--session", "test-1", "--state"]);
    assert_eq!(sought["playhead"]["hour"], 20);
    assert_eq!(sought["state"]["kind"], "headless");
    let ui = ok(&root, &["app", "ui", "--session", "test-1", "--limit", "500"]);
    assert!(ui["nodes"].as_array().unwrap().iter().all(|node| node["ref"].as_str().is_some_and(|r| r.starts_with('e'))));
    let shot = ok(&root, &["app", "shot", "--session", "test-1", "--max-edge", "480"]);
    let path = PathBuf::from(shot["path"].as_str().unwrap());
    assert!(path.starts_with(&folder) && path.is_file(), "a screenshot lands in the session's own folder");
    assert!(shot["size"][0].as_u64().unwrap() <= 480);
    let (unknown, refused) = cli(&root, &["app", "state", "--session", "tset-1"]);
    assert_eq!((unknown.status.code(), refused["error"]["code"].as_str()), (Some(4), Some("session.unknown")), "a typo starts nothing");
    for option in [["--limit", "0"], ["--format", "csv"]] {
        let (unknown, refused) = cli(&root, &["data", "read", &recording, "world.factories", "--hour", "30", "--session", "tset-1", option[0], option[1]]);
        assert_eq!((unknown.status.code(), refused["error"]["code"].as_str()), (Some(4), Some("session.unknown")), "unbounded reads use the requested session");
    }
    let (_, refused) = cli(&root, &["data", "read", &recording, "world.factories", "--hour", "30", "--session", "window", "--data", root.0.to_str().unwrap()]);
    assert_eq!(refused["error"]["code"], "window.notOpen");
    let (_, read) = cli(&root, &["data", "read", &recording, "world.factories", "--hour", "30", "--session", "test-1", "--limit", "0"]);
    assert_eq!(read["session"], "test-1");
    assert_eq!(read["ok"], true);
    let listed = ok(&root, &["session", "list"]);
    assert!(listed["sessions"].as_array().unwrap().iter().any(|session| session["id"] == "test-1" && session["state"] == "running"));
    assert!(listed["sessions"].as_array().unwrap().iter().all(|session| session["id"] != "tset-1"));
    let stopped = ok(&root, &["session", "stop", "test-1"]);
    assert_eq!(stopped["stopped"], json!(["test-1"]));
    assert!(!folder.exists(), "a stopped session removes its folder");
}

#[test]
fn widget_requests_stay_on_their_named_page() {
    let root = dir("widget-target");
    let recording = root.0.join("campaign.battleplan");
    common::cached_fixture_recording(&recording, b"widget-target", 48);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default"]);
    ok(&root, &["app", "show", "analytics", "--session", "default"]);
    let page = || ok(&root, &["app", "state", "--fields", "page", "--session", "default"])["page"].clone();
    let before = page();
    let first = &before["widgets"][0];
    let number = first["n"].as_u64().unwrap();
    let typo = format!("nonexistent/{number}");
    let (_, refused) = cli(&root, &["app", "widget", &typo, "--title", "Wrong page", "--session", "default"]);
    assert_eq!(refused["error"]["code"], "widget.unknown", "{refused}");
    assert_eq!(page()["widgets"][0]["title"], first["title"]);
    for args in [
        &["app", "widget", "economy/999999", "--session", "default"][..],
        &["app", "shot", "--widget", "economy/999999", "--session", "default"],
    ] {
        let (_, refused) = cli(&root, args);
        assert_eq!(refused["error"]["code"], "widget.unknown", "{refused}");
        assert_eq!(page()["id"], before["id"]);
    }
    let qualified = format!("{}/{number}", before["id"].as_str().unwrap());
    ok(&root, &["app", "show", "page:economy", "--session", "default"]);
    let edited = ok(&root, &["app", "widget", &qualified, "--title", "Right page", "--session", "default"]);
    assert_eq!(edited["page"], before["id"]);
    assert_eq!(edited["title"], "Right page");
    ok(&root, &["app", "playback", "--seek", "3", "--play", "--hours-per-second", "30", "--timeout", "0", "--session", "default"]);
    let hour = || ok(&root, &["app", "playback", "--session", "default"])["playhead"]["hour"].clone();
    let playing = hour();
    assert_eq!(playing, 3);
    ok(&root, &["app", "map", "--session", "default"]);
    assert_eq!(hour(), playing, "querying the camera must not run the clock");
}

#[test]
fn only_a_published_ui_listing_refreshes_stale_refs() {
    let root = dir("stale-ref");
    ok(&root, &["app", "show", "analytics", "--session", "default"]);
    let ui = ok(&root, &["app", "ui", "--session", "default"]);
    let target = format!("ref:{}", ui["nodes"][0]["ref"].as_str().unwrap());
    let shown = ok(&root, &["app", "show", "settings", "--session", "default", "--state"]);
    assert_eq!(shown["location"], "settings");
    assert_eq!(shown["state"]["settingsSection"], "folders");
    assert_eq!(shown["state"]["page"], Value::Null);
    ok(&root, &["app", "wait", "--gone", "not-present", "--session", "default"]);
    for _ in 0..2 {
        let (_, refused) = cli(&root, &["app", "shot", "--target", &target, "--session", "default"]);
        assert_eq!(refused["error"]["code"], "ui.stale", "{refused}");
    }
    let fresh = ok(&root, &["app", "ui", "--session", "default"]);
    assert_ne!(fresh["generation"], ui["generation"]);
    let (_, refused) = cli(&root, &["app", "shot", "--target", &target, "--session", "default"]);
    assert_eq!(refused["error"]["code"], "ui.stale", "{refused}");
    let target = format!("ref:{}", fresh["nodes"][0]["ref"].as_str().unwrap());
    ok(&root, &["app", "shot", "--target", &target, "--session", "default"]);
}

#[test]
fn scrolling_past_the_end_of_the_ui_leaves_the_session_usable() {
    let root = dir("ui-cursor");
    let cursor = format!("r{}", usize::MAX);
    let ui = ok(&root, &["app", "ui", "--after", &cursor, "--session", "default"]);
    assert_eq!(ui["nodes"], json!([]));
    assert_eq!(ui["truncated"], false);
}

#[test]
fn invalid_shot_regions_are_refused_before_resizing_the_image() {
    let root = dir("crop-edges");
    ok(&root, &["session", "start", "--size", "960x600"]);
    for region in ["2000,0,10,500", "0,900,500,10", "NaN,0,50,50", "0,0,inf,20", "1,2,bad,3,4", "-55,0,10,10"] {
        let (_, refused) = cli(&root, &["app", "shot", "--region", region, "--max-edge", "128", "--session", "default"]);
        assert_eq!(refused["error"]["code"], "region.invalid", "{region}: {refused}");
    }
    let clipped = ok(&root, &["app", "shot", "--region", "930,550,100,100", "--session", "default"]);
    assert_eq!(clipped["size"], json!([30, 50]));
    let (_, refused) = cli(&root, &["app", "shot", "--target", "map:100,100", "--session", "default"]);
    assert_eq!(refused["error"]["code"], "region.invalid", "{refused}");
}

#[test]
fn a_session_render_uses_its_own_pages_even_with_a_different_caller_profile() {
    let root = dir("session-render");
    let recording = root.0.join("campaign.battleplan");
    common::cached_fixture_recording(&recording, b"session-render", 48);
    let caller = root.0.join("caller");
    let config = platform::Folders::under(&caller, &caller).config().unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let mut pages = app_shell::catalogue::build().document();
    pages.pages.retain(|page| page.id == pages.shown);
    pages.shown = app_state::layout::PageId("caller".into());
    pages.pages[0].id = pages.shown.clone();
    std::fs::write(config.join("pages.json"), serde_json::to_vec(&app_state::document::Stored(pages)).unwrap()).unwrap();
    let out = root.0.join("overview.png");
    let args = ["render", recording.to_str().unwrap(), "--target", "page:overview", "--hour", "20", "--size", "640x360", "--out", out.to_str().unwrap(), "--data", caller.to_str().unwrap(), "--confirm"];
    let (_, direct) = cli(&root, &args);
    assert!(direct["error"]["message"].as_str().unwrap().contains(app_shell::export::NO_PAGE), "{direct}");
    ok(&root, &["session", "start", "render-profile", "--size", "960x600"]);
    let mut session = args.to_vec();
    session.extend(["--session", "render-profile"]);
    let rendered = ok(&root, &session);
    assert_eq!(rendered["target"], "page:overview");
    assert!(out.is_file());
}

#[test]
fn a_size_limited_export_reports_the_dimensions_encoded_in_the_file() {
    let root = dir("export-metadata");
    let recording = root.0.join("campaign.battleplan");
    common::cached_fixture_recording(&recording, b"export-metadata", 48);
    let out = root.0.join("result.gif");
    let data = root.0.join("data");
    let result = ok(&root, &[
        "export", recording.to_str().unwrap(), "--target", "page:overview", "--from", "20", "--to", "21",
        "--speed", "15", "--fps", "15", "--size-limit", "10", "--out", out.to_str().unwrap(), "--data", data.to_str().unwrap(), "--confirm",
    ]);
    let gif = std::fs::read(out).unwrap();
    let width = u16::from_le_bytes([gif[6], gif[7]]);
    let height = u16::from_le_bytes([gif[8], gif[9]]);
    assert_eq!(result["size"], json!([width, height]));
    assert_eq!(result["fps"], 15);
}

#[test]
fn app_open_uses_the_requested_ancestry_and_rejects_invalid_joins_and_hours() {
    let root = dir("open-history");
    let path = root.0.join("history.battleplan");
    dashboard_base::test_fixtures::fixture_loads(&path, b"agent-history", &[(0..21, 0), (5..16, 1), (40..51, 2)]);
    let file = path.to_str().unwrap();
    let histories = ok(&root, &["recording", "branches", file, "--join", "2:0"]);
    let original = ok(&root, &["recording", "branches", file]);
    let added = histories["branches"].as_array().unwrap().iter()
        .find(|branch| !original["branches"].as_array().unwrap().iter().any(|old| old["number"] == branch["number"]))
        .expect("choosing another parent makes a new tip");
    let branch = added["number"].to_string();
    ok(&root, &["session", "start", "history"]);
    ok(&root, &["app", "open", file, "--session", "history"]);
    let opened = ok(&root, &["app", "open", file, "--session", "history", "--join", "2:0", "--branch", &branch]);
    assert_eq!(opened["recording"]["branch"], added["number"]);
    let other = root.0.join("other.battleplan");
    common::cached_fixture_recording(&other, b"agent-switch", 48);
    ok(&root, &["app", "open", other.to_str().unwrap(), "--session", "history", "--hour", "23"]);
    for invalid in ["2", "2:999"] {
        let (_, reply) = cli(&root, &["app", "open", file, "--session", "history", "--join", invalid]);
        assert_eq!(reply["error"]["code"], "join.invalid", "{reply}");
    }
    assert_eq!(ok(&root, &["app", "playback", "--session", "history"])["playhead"]["hour"], 23);
    let main = histories["main"].to_string();
    let switched = ok(&root, &["app", "open", file, "--session", "history", "--branch", &main, "--hour", "44"]);
    assert_eq!(switched["recording"]["branch"], histories["main"]);
    assert_eq!(switched["playhead"]["hour"], 44);
    let (_, reply) = cli(&root, &["app", "open", file, "--session", "history", "--hour", "999"]);
    assert_eq!(reply["error"]["code"], "hour.outside", "{reply}");
}

#[test]
fn app_open_checks_only_its_requested_recording_and_retries_a_repaired_file() {
    let root = dir("open-retry");
    let bad = root.0.join("damaged.battleplan");
    let good = root.0.join("other.battleplan");
    std::fs::write(&bad, b"unreadable").unwrap();
    common::cached_fixture_recording(&good, b"agent-other", 48);
    ok(&root, &["session", "start", "retry"]);
    let (_, reply) = cli(&root, &["app", "open", bad.to_str().unwrap(), "--session", "retry"]);
    assert_eq!(reply["ok"], false, "{reply}");
    let opened = ok(&root, &["app", "open", good.to_str().unwrap(), "--session", "retry", "--hour", "17"]);
    assert_eq!(opened["playhead"]["hour"], 17);
    common::cached_fixture_recording(&bad, b"agent-repaired", 48);
    let retried = ok(&root, &["app", "open", bad.to_str().unwrap(), "--session", "retry", "--hour", "23"]);
    assert_eq!(retried["playhead"]["hour"], 23);
}

#[cfg(windows)]
fn crash(pid: u32) -> Result<(), String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    // SAFETY: the handle is opened for this pid only, used once and closed.
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if handle.is_null() {
            return Err(format!("opening it: {}", std::io::Error::last_os_error()));
        }
        let ended = TerminateProcess(handle, 1);
        let why = std::io::Error::last_os_error();
        CloseHandle(handle);
        if ended == 0 { Err(format!("terminating it: {why}")) } else { Ok(()) }
    }
}

#[cfg(not(windows))]
fn crash(pid: u32) -> Result<(), String> {
    let ended = Command::new("kill").args(["-9", &pid.to_string()]).output().map_err(|error| error.to_string())?;
    if ended.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&ended.stderr).into_owned()) }
}

#[test]
fn a_crashed_session_is_listed_gone_and_cleaned_by_stop() {
    let root = dir("crash");
    let started = ok(&root, &["session", "start", "crash-1"]);
    let pid = u32::try_from(started["pid"].as_u64().unwrap()).unwrap();
    crash(pid).unwrap_or_else(|why| panic!("the session host {pid} is killed: {why}"));
    let gone = (0..200).any(|_| ok(&root, &["session", "list", "crash-1"])["sessions"][0]["state"] == "gone");
    assert!(gone, "a killed session host is listed gone");
    let cleaned = ok(&root, &["session", "stop", "crash-1"]);
    assert_eq!(cleaned["cleaned"], json!(["crash-1"]));
    assert!(!PathBuf::from(started["folder"].as_str().unwrap()).exists());
}

#[test]
fn headless_widget_switches_restore_the_title_and_skip_settling() {
    let root = dir("widget-switches");
    let recording = root.0.join("campaign.battleplan");
    common::cached_fixture_recording(&recording, b"widget-switches", 48);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default"]);
    let shown = ok(&root, &["app", "show", "analytics", "--session", "default"]);
    let number = shown["page"]["widgets"][0]["n"].as_u64().unwrap().to_string();
    let original = ok(&root, &["app", "widget", &number, "--session", "default"]);
    let changed = ok(&root, &["app", "widget", &number, "--session", "default", "--title", "Custom title"]);
    assert_eq!(changed["title"], "Custom title");
    let reset = ok(&root, &["app", "widget", &number, "--session", "default", "--no-title", "--no-settle"]);
    assert_eq!(reset["title"], original["title"]);
    assert_eq!(reset["settled"], false);
}

#[test]
fn playback_steps_use_the_whole_signed_distance_and_stop_at_branch_ends() {
    let root = dir("step-distance");
    let recording = root.0.join("campaign.battleplan");
    common::cached_fixture_recording(&recording, b"step-distance", 1205);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default", "--hour", "3"]);
    let step = |distance: i64| {
        let result = ok(&root, &["app", "playback", "--step", &distance.to_string(), "--session", "default", "--no-settle"]);
        result["playhead"]["hour"].as_i64().unwrap()
    };
    assert_eq!(step(1200), 1203);
    assert_eq!(step(-1200), 3);
    assert_eq!(step(i64::MAX), 1204);
    assert_eq!(step(i64::MIN), 0);
    let both = ok(&root, &["app", "playback", "--seek", "1203", "--step", "-1200", "--session", "default"]);
    assert_eq!(both["playhead"]["hour"], 3);
}
