use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

struct Dir {
    path: PathBuf,
    draw: bool,
}

impl Dir {
    fn command(&self) -> Command {
        let mut command = program();
        command.env("BATTLEPLAN_AGENT_DIR", self.path.join("agent"));
        if !self.draw {
            command.env("BATTLEPLAN_HEADLESS_NO_DRAW", "1");
        }
        command
    }

    fn recording(&self) -> PathBuf {
        let path = self.path.join("campaign.battleplan");
        common::cached_fixture_recording(&path, dashboard_base::test_fixtures::CAMPAIGN, 48);
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = self.command().args(["session", "stop", "--all"]).output();
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn dir(name: &str) -> Dir {
    let root = std::env::temp_dir().join(format!("battleplan-agent-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    Dir { path: root, draw: true }
}

fn state_only(name: &str) -> Dir {
    let mut root = dir(name);
    root.draw = false;
    root
}

fn program() -> Command {
    let mut command = Command::new(common::battleplan());
    command.env("BATTLEPLAN_CLI_SHIM", "1");
    command.env("BATTLEPLAN_BUNDLED_FONTS", "1");
    command.env("BATTLEPLAN_TEST_SHADER_CACHE", std::env::temp_dir().join("battleplan-test-shaders"));
    command
}

fn cli(root: &Dir, args: &[&str]) -> (Output, Value) {
    let output = root.command().args(args).output().expect("the program starts");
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
    let root = state_only("wait-clock");
    let recording = root.path.join("campaign.battleplan");
    common::cached_fixture_recording(&recording, b"wait-clock", 96);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default", "--hour", "10"]);
    ok(&root, &["app", "playback", "--session", "default", "--play", "--hours-per-second", "60", "--no-settle"]);
    let hour = || ok(&root, &["app", "playback", "--session", "default"])["playhead"]["hour"].as_i64().unwrap();
    let before = hour();
    ok(&root, &["app", "wait", "--session", "default", "--seconds", "0.25"]);
    assert_eq!(hour() - before, 15);
}

fn the_committed_schema_is(printed: &Value) {
    let mut printed = printed.clone();
    printed["build"] = json!("");
    let text = format!("{}\n", serde_json::to_string_pretty(&printed).unwrap());
    let committed = common::manifest_dir().with_file_name("app-agent").join(format!("schema-v{}.json", app_agent::SCHEMA_VERSION));
    if std::env::var_os("BATTLEPLAN_BLESS").is_some() {
        std::fs::write(&committed, &text).unwrap_or_else(|e| panic!("the schema file {} could not be written: {e}", committed.display()));
        return;
    }
    let was = std::fs::read_to_string(&committed).unwrap_or_else(|e| panic!("the schema file {} could not be read ({e}); run this test once with BATTLEPLAN_BLESS=1 to write it", committed.display())).replace("\r\n", "\n");
    if was != text {
        let fresh = std::env::temp_dir().join("battleplan-agent-schema.json");
        std::fs::write(&fresh, &text).unwrap_or_else(|e| panic!("the printed schema could not be written to {}: {e}", fresh.display()));
        let line = was.lines().zip(text.lines()).take_while(|(was, now)| was == now).count() + 1;
        panic!("`battleplan-cli schema` no longer prints what {} says; they first differ at line {line}. What it prints now is at {}. If the change is intended, run with BATTLEPLAN_BLESS=1 to replace the file; tools/check-agent-schema.py then decides whether the change only adds.", committed.display(), fresh.display());
    }
}

#[test]
fn every_command_answers_its_help_and_the_schema_lists_it() {
    let root = dir("schema");
    let schema = ok(&root, &["schema"]);
    assert_eq!(schema["schemaVersion"], app_agent::SCHEMA_VERSION);
    the_committed_schema_is(&schema);
    let names: Vec<&str> = schema["commands"].as_array().unwrap().iter().map(|command| command["name"].as_str().unwrap()).collect();
    for wanted in ["data read", "render", "export", "session start", "app click", "record status", "dev record"] {
        assert!(names.contains(&wanted), "{wanted} is in the schema");
    }
    let dev = schema["commands"].as_array().unwrap().iter().find(|command| command["name"] == "dev inspect").unwrap();
    assert_eq!(dev["unstable"], true, "developer tools are marked unstable");
    let features = program().args(["dev", "features"]).output().unwrap();
    assert!(features.status.success(), "{}", String::from_utf8_lossy(&features.stdout));
    assert!(features.stdout.starts_with(b"features: "));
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

#[cfg(target_os = "linux")]
#[test]
fn record_status_finds_the_steam_tool_in_both_proton_prefix_layouts() {
    let root = dir("proton-prefix");
    let steam = root.path.join("snap/steam/common/.local/share/Steam");
    let game = steam.join("steamapps/common/Hearts of Iron IV");
    let tool = steam.join("steamapps/common/Proton test");
    let prefix = steam.join("steamapps/compatdata/394360");
    for folder in [&game, &tool, &prefix] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::write(game.join("hoi4.exe"), b"windows").unwrap();
    std::fs::write(tool.join("proton"), b"").unwrap();
    let status = |extra: &str| {
        let config = format!("version\nfonts\n{}/files/lib/\n{extra}{}\n", tool.display(), steam.display());
        std::fs::write(prefix.join("config_info"), config).unwrap();
        let output = root.command().args(["record", "status"])
            .env("HOME", &root.path)
            .envs(platform::redirect(&root.path, &root.path))
            .env_remove("STEAM_COMPAT_DATA_PATH")
            .output().unwrap();
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    for extra in [String::new(), format!("{}/files/lib64/\n", tool.display())] {
        let reply = status(&extra);
        assert!(reply["error"]["message"].as_str().is_some_and(|text| text.contains("Z: mapping")), "{reply}");
    }
    let other = status(&format!("{}/files/lib64/\n", game.display()));
    assert!(other["error"]["message"].as_str().is_some_and(|text| text.contains("installed Steam tools")), "{other}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_native_game_without_a_proton_prefix_reports_an_idle_recorder_and_explains_capture() {
    let root = dir("native-game");
    let game = root.path.join("Steam/steamapps/common/Hearts of Iron IV");
    std::fs::create_dir_all(&game).unwrap();
    std::fs::write(game.join("hoi4"), b"native").unwrap();
    let ask = |args: &[&str]| -> Value {
        let output = root.command().args(args)
            .env("HOME", &root.path)
            .envs(platform::redirect(&root.path, &root.path))
            .env_remove("STEAM_COMPAT_DATA_PATH")
            .output().unwrap();
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| panic!("{args:?}: {error}\n{}", String::from_utf8_lossy(&output.stderr)))
    };
    assert_eq!(ask(&["record", "status"])["result"]["recorder"], "notRunning");
    assert_eq!(ask(&["record", "stop", "--confirm"])["error"]["code"], "recorder.notRunning");
    let start = ask(&["record", "start", "--confirm"]);
    assert!(start["error"]["message"].as_str().unwrap().contains("native Linux"), "{start}");
    assert_eq!(ask(&["dev", "record", "--out", "--once", "--confirm"])["error"]["code"], "dev.outRequired");
    let oracle = ask(&["dev", "oracle"]);
    assert_eq!(oracle["error"]["code"], "dev.failed", "{oracle}");
    assert!(oracle["error"]["message"].as_str().unwrap().contains("dev oracle"), "{oracle}");
    let output = root.path.join("captures");
    let output = output.to_str().unwrap();
    for args in [
        vec!["--game-dir", "--once"],
        vec!["--user-dir", ""],
        vec!["--cache-dir"],
        vec!["--out", output],
    ] {
        let mut input = vec!["dev", "record", "--confirm", "--out", output];
        input.extend(args);
        let result = ask(&input);
        assert_eq!(result["error"]["class"], "usage", "{result}");
    }
    let user = root.path.join("Paradox Interactive/Hearts of Iron IV");
    std::fs::create_dir_all(&user).unwrap();
    let standalone = ask(&["dev", "record", "--out", output, "--game-dir", game.to_str().unwrap(), "--user-dir", user.to_str().unwrap(), "--once", "--confirm"]);
    assert_eq!(standalone["error"]["code"], "recorder.nativeLayout", "{standalone}");
    assert!(std::fs::read_dir(std::path::Path::new(output).join("sessions")).unwrap().next().is_none(), "a failed launch leaves no session in the library");
    let start = ask(&["record", "start", "--confirm"]);
    assert!(start["error"]["message"].as_str().unwrap().contains("ELF"), "{start}");
    assert_eq!(ask(&["record", "status"])["result"]["recorder"], "notRunning");

    let library = platform::Folders::under(&root.path, &root.path).captures().unwrap();
    let session = library.join("sessions/42");
    std::fs::create_dir_all(&session).unwrap();
    let lock = std::fs::File::create(library.join(".native-recorder.lock")).unwrap();
    let mut status = json!({
        "id": 42, "pid": std::process::id(), "state": "recording",
        "session": session, "hour": 60759371, "missedHours": 2,
    });
    let path = library.join(".native-recorder.json");
    std::fs::write(&path, serde_json::to_vec(&status).unwrap()).unwrap();
    lock.try_lock_shared().unwrap();
    assert_eq!(ask(&["record", "status"])["result"]["recorder"], "notRunning", "a concurrent status check is not a recording");
    lock.unlock().unwrap();
    lock.try_lock().unwrap();
    let current = ask(&["record", "status"]);
    assert_eq!(current["result"]["recording"]["last"]["date"], "1936.1.1.12", "{current}");
    assert_eq!(current["result"]["recording"]["missedHours"], 2);
    assert_eq!(current["result"]["coverage"], recorder_replay::native::COVERAGE);
    status["coverage"] = json!("Command observation unavailable");
    std::fs::write(&path, serde_json::to_vec(&status).unwrap()).unwrap();
    assert_eq!(ask(&["record", "status"])["result"]["coverage"], status["coverage"]);
    let target = library.to_str().unwrap();
    std::thread::scope(|scope| {
        let request = scope.spawn(|| ask(&["dev", "refresh", "--out", target]));
        let mut requests = replay_capture_spool::refresh::Requests::default();
        let mut accepted = 0;
        while !request.is_finished() && accepted == 0 {
            requests.poll(&session, || accepted += 1).unwrap();
            std::thread::yield_now();
        }
        let reply = request.join().unwrap();
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(accepted, 1);
        requests.poll(&session, || panic!("duplicate refresh")).unwrap();
        assert!(std::fs::read_dir(session.join("refresh-requests")).unwrap().next().is_none());
    });
    assert_eq!(ask(&["dev", "detach", "--out", target])["ok"], true);
    assert!(session.join("stop").is_file());
    assert_eq!(ask(&["dev", "refresh", "--out", target])["error"]["code"], "recorder.refused");
    let discard = ask(&["record", "stop", "--discard", "--confirm", "--timeout", "1"]);
    assert_eq!(discard["error"]["code"], "recorder.refused", "{discard}");
    assert!(!session.join("discard").exists(), "a second request cannot discard a session already stopping to save");
    drop(lock);
    assert_eq!(ask(&["record", "status"])["result"]["recorder"], "notRunning");
}

#[test]
fn the_mcp_server_offers_one_tool_per_command_and_replies_with_the_cli_envelope() {
    use app_agent::channel;

    let root = state_only("mcp");
    let recording = root.recording();
    let mut child = root.command().arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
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

    let profile = root.path.join("source");
    let config = platform::Folders::under(&profile, &profile).config().unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let mut settings = app_state::settings::Settings::default();
    settings.appearance.scheme = app_state::settings::Scheme::Light;
    let mut pages = app_shell::catalogue::build().document();
    pages.pages[0].label = Some("My overview".into());
    let documents = [
        ("settings.json", serde_json::to_vec(&app_state::document::Stored(settings)).unwrap()),
        ("pages.json", serde_json::to_vec(&app_state::document::Stored(pages)).unwrap()),
        ("campaign-notes.json", serde_json::to_vec(&app_state::document::Stored(app_state::session::CampaignNotes::default())).unwrap()),
    ];
    for (name, document) in &documents {
        std::fs::write(config.join(name), document).unwrap();
    }
    let copied = || {
        let data = root.path.join("agent/sessions/shared/data");
        let destination = platform::Folders::under(&data, &data).config().unwrap();
        for (name, document) in &documents {
            let bytes = std::fs::read(destination.join(name)).unwrap_or_else(|error| panic!("{name} missing from session: {error}"));
            assert_eq!(bytes, *document, "{name}");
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
    let mut active = channel::connect(&stale.pipe, std::time::Duration::from_secs(5)).unwrap();
    let wait = json!({ "command": "app wait", "args": { "shown": "Never shown" }, "cancellable": true });
    channel::write_frame(&mut active, &wait).unwrap();
    assert_eq!(channel::read_frame(&mut active).unwrap().unwrap()["cancelCheck"], true);
    let idle_stop = |pid| channel::ask(&stale.pipe, &json!({ "control": "stopIfIdle", "pid": pid }), std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(idle_stop(stale.pid)["stopping"], false, "a request negotiating cancellation has already entered the session");
    channel::write_frame(&mut active, &json!({ "cancelled": false })).unwrap();
    assert_eq!(channel::read_frame(&mut active).unwrap().unwrap()["cancelCheck"], true, "the request is now queued or running");
    stale.build = "older build".into();
    app_agent::sessions::write(&folder, &stale).unwrap();
    let (_, refused) = cli(&root, &["app", "state", "--session", "default"]);
    assert_eq!(refused["error"]["code"], "session.stale", "a different build cannot stop a busy session: {refused}");
    assert_eq!(app_agent::sessions::read(&folder).unwrap(), stale);
    channel::write_frame(&mut active, &json!({ "cancelled": true })).unwrap();
    assert_eq!(channel::read_frame(&mut active).unwrap().unwrap()["error"]["code"], "request.cancelled");
    let drained = channel::ask(&stale.pipe, &json!({ "command": "app state" }), std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(drained["ok"], true);
    assert_eq!(idle_stop(std::process::id())["stopping"], false, "a stop for a previous host must leave the current host running");
    let mut legacy = serde_json::to_value(&stale).unwrap();
    legacy.as_object_mut().unwrap().remove("stopIfIdle");
    std::fs::write(folder.join(app_agent::sessions::RECORD), serde_json::to_vec(&legacy).unwrap()).unwrap();
    let (_, refused) = cli(&root, &["app", "state", "--session", "default"]);
    assert_eq!(refused["error"]["code"], "session.stale", "an old host cannot promise to stop only while idle: {refused}");
    assert_eq!(app_agent::sessions::read(&folder).unwrap().pid, stale.pid);
    app_agent::sessions::write(&folder, &stale).unwrap();
    let restarted = ask(6, "tools/call", json!({ "name": "app_state", "arguments": { "session": "default" } }));
    assert_eq!(restarted["result"]["isError"], false, "{restarted}");
    #[cfg(windows)]
    assert_ne!(app_agent::sessions::read(&folder).unwrap().pipe, stale.pipe, "a client still holds the previous host's pipe");
    drop(active);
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
fn kept_session_output_survives_reuse_until_explicit_cleanup() {
    let root = dir("keep");
    let started = ok(&root, &["session", "start", "default", "--keep"]);
    let folder = PathBuf::from(started["folder"].as_str().unwrap());
    let shot = || {
        let result = ok(&root, &["app", "shot", "--session", "default", "--max-edge", "240"]);
        PathBuf::from(result["path"].as_str().unwrap())
    };
    let first = shot();
    let original = std::fs::read(&first).unwrap();
    let stopped = ok(&root, &["session", "stop", "default", "--keep"]);
    assert_eq!(stopped["kept"], json!([folder]));
    let log = folder.join(app_agent::sessions::LOG);
    std::fs::write(&log, b"retained log").unwrap();
    let collision = folder.join("run-1");
    std::fs::create_dir(&collision).unwrap();
    std::fs::write(collision.join("host.log"), b"existing output").unwrap();

    ok(&root, &["app", "state", "--session", "default"]);
    assert_eq!(std::fs::read(&first).unwrap(), original);
    assert_eq!(std::fs::read(&log).unwrap(), b"retained log");
    let second = shot();
    assert_ne!(first, second);
    assert!(!second.starts_with(&collision));
    ok(&root, &["session", "stop", "default"]);
    assert_eq!(std::fs::read(&first).unwrap(), original);
    assert_eq!(std::fs::read(collision.join("host.log")).unwrap(), b"existing output");
    assert!(!second.exists());
    assert_eq!(ok(&root, &["session", "list"])["sessions"][0]["log"], json!(log));
    let cleaned = ok(&root, &["session", "stop", "default"]);
    assert_eq!(cleaned["cleaned"], json!(["default"]));
    assert!(!folder.exists());

    ok(&root, &["session", "start", "default"]);
    let saved = shot();
    for _ in 0..2 {
        let setup = ok(&root, &["session", "stop", "--all", "--keep"]);
        assert_eq!(setup["kept"], json!([folder]));
        assert_eq!(setup["cleaned"], json!([]));
    }
    let replacement = ok(&root, &["session", "start", "default", "--keep"]);
    let next = shot();
    assert!(next.starts_with(replacement["out"].as_str().unwrap()));
    assert_ne!(next, saved);
    let mut stale = app_agent::sessions::read(&folder).unwrap();
    stale.build = "older build".into();
    app_agent::sessions::write(&folder, &stale).unwrap();
    let (_, restarted) = cli(&root, &["app", "state", "--session", "default"]);
    assert_eq!(restarted["warnings"][0]["code"], "session.restarted");
    ok(&root, &["session", "stop", "default"]);
    assert!(saved.is_file() && next.is_file());
    let listed = ok(&root, &["session", "list"]);
    assert_eq!(listed["sessions"][0]["pid"], replacement["pid"]);
    assert_eq!(listed["sessions"][0]["log"], json!(next.parent().unwrap().parent().unwrap().join(app_agent::sessions::LOG)));
}

#[test]
fn a_headless_session_opens_seeks_lists_and_shoots_and_cleans_up_after_itself() {
    let root = dir("session");
    let recording = root.recording();
    let recording = recording.to_str().unwrap().to_owned();
    let started = ok(&root, &["session", "start", "test-1", "--size", "960x600", "--idle", "5"]);
    let folder = PathBuf::from(started["folder"].as_str().unwrap());
    assert!(folder.starts_with(root.path.join("agent")), "the session lives in the agent folder only");
    let opened = ok(&root, &["app", "open", &recording, "--session", "test-1", "--hour", "30"]);
    assert_eq!(opened["playhead"]["hour"], 30);
    let sought = ok(&root, &["app", "playback", "--seek", "20", "--session", "test-1", "--state"]);
    assert_eq!(sought["playhead"]["hour"], 20);
    assert_eq!(sought["state"]["kind"], "headless");
    ok(&root, &["app", "show", "analytics", "--session", "test-1"]);
    let all = ok(&root, &["app", "ui", "--session", "test-1", "--all", "--limit", "0"]);
    assert!(all["nodes"].as_array().unwrap().iter().any(|node| node["name"] == "Ruling Party"));
    let (_, offscreen) = cli(&root, &["app", "wait", "--shown", "Ruling Party", "--timeout", "0", "--session", "test-1"]);
    assert_eq!(offscreen["error"]["code"], "timeout", "{offscreen}");
    ok(&root, &["app", "wait", "--shown", "Scoreboard", "--timeout", "0", "--session", "test-1"]);
    let ui = ok(&root, &["app", "ui", "--session", "test-1", "--limit", "500"]);
    assert!(ui["nodes"].as_array().unwrap().iter().all(|node| node["ref"].as_str().is_some_and(|r| r.starts_with('e'))));
    let shot = ok(&root, &["app", "shot", "--session", "test-1", "--max-edge", "480"]);
    let path = PathBuf::from(shot["path"].as_str().unwrap());
    assert!(path.starts_with(&folder) && path.is_file(), "a screenshot lands in the session's own folder");
    assert!(shot["size"][0].as_u64().unwrap() <= 480);
    let score_box = |nodes: &Value| {
        nodes["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["name"] == "Scoreboard")
            .and_then(|node| node["box"].as_array())
            .map(|b| (b[2].as_f64().unwrap(), b[1].as_f64().unwrap(), b[3].as_f64().unwrap()))
            .expect("Scoreboard bounds")
    };
    let (sx1, sy0, sy1) = score_box(&ui);
    let gap_at = format!("at:{:.1},{:.1}", sx1 + 4.0, sy0 + 8.0);
    ok(&root, &["app", "scroll", &gap_at, "--by", "-6", "--session", "test-1"]);
    let scrolled_ui = ok(&root, &["app", "ui", "--session", "test-1", "--all", "--limit", "0"]);
    let after_y1 = score_box(&scrolled_ui).2;
    assert!(after_y1 < sy1 - 100.0, "app scroll settles smooth page scroll before returning: before_y1={sy1} after_y1={after_y1} at={gap_at}");
    let (unknown, refused) = cli(&root, &["app", "state", "--session", "tset-1"]);
    assert_eq!((unknown.status.code(), refused["error"]["code"].as_str()), (Some(4), Some("session.unknown")), "a typo starts nothing");
    for option in [["--limit", "0"], ["--format", "csv"]] {
        let (unknown, refused) = cli(&root, &["data", "read", &recording, "world.factories", "--hour", "30", "--session", "tset-1", option[0], option[1]]);
        assert_eq!((unknown.status.code(), refused["error"]["code"].as_str()), (Some(4), Some("session.unknown")), "unbounded reads use the requested session");
    }
    let (_, refused) = cli(&root, &["data", "read", &recording, "world.factories", "--hour", "30", "--session", "window", "--data", root.path.to_str().unwrap()]);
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
    let root = state_only("widget-target");
    let recording = root.recording();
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
fn compact_state_tracks_detail_windows_as_they_open_stack_and_close() {
    let root = state_only("detail-stack");
    let recording = root.path.join("campaign.battleplan");
    dashboard_base::test_fixtures::fixture_faction_recording(&recording, b"detail-stack", 48, 30);
    ok(&root, &["session", "start", "details", "--size", "1920x1080"]);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--hour", "20", "--session", "details"]);
    ok(&root, &["app", "show", "page:overview", "--session", "details"]);
    let state = || ok(&root, &["app", "state", "--fields", "details", "--session", "details"]);
    let open = |faction: &str| {
        ok(&root, &["app", "click", faction, "--within", "Factions", "--role", "list-item", "--session", "details"]);
    };
    assert_eq!(state(), json!({ "details": [] }));
    open("Bexmark Compact");
    let first = state();
    let a = &first["details"][0];
    assert_eq!(a["subject"], "faction#2");
    assert_eq!(a["title"], "Faction");
    open("Zenith Accord");
    let stacked = state();
    assert_eq!(stacked["details"].as_array().unwrap().len(), 2);
    assert_eq!(&stacked["details"][0], a);
    assert_ne!(stacked["details"][1]["id"], a["id"]);
    assert_eq!(stacked["details"][1]["subject"], "faction#1");
    ok(&root, &["app", "key", "Escape", "--session", "details"]);
    assert_eq!(state(), first, "Escape closes the top detail and leaves the earlier one open");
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
    ok(&root, &["app", "show", "settings:key-bindings", "--session", "default"]);
    let keys_ui = ok(&root, &["app", "ui", "--session", "default", "--limit", "0"]);
    let first_row = keys_ui["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["name"].as_str().is_some_and(|name| name.starts_with("Change ")))
        .expect("a Change binding button inside key-bindings settings body");
    let row_name = first_row["name"].as_str().unwrap().to_owned();
    let row_y = first_row["box"][1].as_f64().unwrap();
    let scroll_at = format!("at:{:.1},{:.1}", (first_row["box"][0].as_f64().unwrap() + first_row["box"][2].as_f64().unwrap()) * 0.5, row_y + 10.0);
    let scrolled = ok(&root, &["app", "scroll", &scroll_at, "--by", "-6", "--session", "default"]);
    assert_eq!(scrolled["pictured"], true, "scrolling settings without a campaign settles cleanly: {scrolled}");
    let after_ui = ok(&root, &["app", "ui", "--session", "default", "--all", "--limit", "0"]);
    let after_y = after_ui["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["name"] == row_name)
        .and_then(|node| node["box"][1].as_f64())
        .expect("scrolled Change binding button");
    assert!(after_y < row_y - 20.0, "settings key-bindings body scrolled and settled: before={row_y} after={after_y} at={scroll_at} row={row_name}");
}

#[test]
fn scrolling_past_the_end_of_the_ui_leaves_the_session_usable() {
    let root = state_only("ui-cursor");
    let cursor = format!("r{}", usize::MAX);
    let ui = ok(&root, &["app", "ui", "--after", &cursor, "--session", "default"]);
    assert_eq!(ui["nodes"], json!([]));
    assert_eq!(ui["truncated"], false);
}

#[test]
fn scaled_dashboard_targets_and_crops_match_the_visible_widget() {
    let root = dir("scaled-dashboard");
    let recording = root.path.join("campaign.battleplan");
    dashboard_base::test_fixtures::fixture_faction_recording(&recording, b"scaled-dashboard", 48, 30);
    let profile = root.path.join("profile");
    let config = platform::Folders::under(&profile, &profile).config().unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let catalogue = app_shell::catalogue::build();
    let mut pages = catalogue.document();
    let factions = app_state::layout::ViewRef { kind: "factions".into(), view: "default".into() };
    let cell = app_state::layout::Cell { x: app_state::layout::Share::ZERO, y: 0, w: app_state::layout::Share::new(1, 2), h: 10 };
    pages.pages[0].layouts[0].placements = vec![catalogue.placement(&factions, app_state::layout::PlacementId(1), Some(cell)).unwrap()];
    std::fs::write(config.join("pages.json"), serde_json::to_vec(&app_state::document::Stored(pages)).unwrap()).unwrap();
    for (scale, zoom, size, pixels_per_point) in [("1.5", 100, "1920x1080", 1.5), ("2", 125, "3200x1800", 2.5)] {
        let mut settings = app_state::settings::Settings::default();
        settings.map.interface_scale = zoom;
        std::fs::write(config.join("settings.json"), serde_json::to_vec(&app_state::document::Stored(settings)).unwrap()).unwrap();
        ok(&root, &["session", "start", "scaled", "--size", size, "--scale", scale, "--from-profile", "--data", profile.to_str().unwrap()]);
        ok(&root, &["app", "open", recording.to_str().unwrap(), "--hour", "20", "--session", "scaled"]);
        ok(&root, &["app", "show", "page:overview", "--session", "scaled"]);
        let shot = ok(&root, &["app", "shot", "--widget", "Factions", "--session", "scaled"]);
        let ui = ok(&root, &["app", "ui", "--role", "group", "--limit", "0", "--session", "scaled"]);
        assert_eq!(ui["size"], json!([1280.0, 720.0]));
        let nodes = ui["nodes"].as_array().unwrap();
        let widget = nodes.iter().find(|node| node["name"] == "Factions").unwrap();
        let physical_size = |node: &Value| {
            let bounds = node["box"].as_array().unwrap().iter().map(|point| (point.as_f64().unwrap() * pixels_per_point).round() as u32).collect::<Vec<_>>();
            json!([bounds[2] - bounds[0], bounds[3] - bounds[1]])
        };
        assert_eq!(shot["size"], physical_size(widget));
        let country = || {
            let ui = ok(&root, &["app", "ui", "--within", "Factions", "--role", "list-item", "--limit", "0", "--all", "--session", "scaled"]);
            let rows: Vec<_> = ui["nodes"].as_array().unwrap().iter().filter(|node| node["name"] == "Zedland").collect();
            assert_eq!(rows.len(), 1, "{rows:?}");
            rows[0].clone()
        };
        let target = |row: &Value| format!("ref:{}", row["ref"].as_str().unwrap());
        let before = country();
        let row = ok(&root, &["app", "shot", "--target", &target(&before), "--session", "scaled"]);
        assert_eq!(row["size"], physical_size(&before));
        let after = country();
        assert_eq!(after["box"], before["box"]);
        let clicked = ok(&root, &["app", "click", &target(&after), "--state", "--session", "scaled"]);
        assert_eq!(clicked["state"]["details"][0]["subject"], "faction#1", "{clicked}");
        let header = ok(&root, &["app", "ui", "--match", "Header Country:", "--session", "scaled"]);
        assert_eq!(header["nodes"][0]["value"], app_shell::header::CHOOSE_COUNTRY, "{header}");
        ok(&root, &["session", "stop", "scaled"]);
    }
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

    let recording = root.recording();
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--session", "default", "--hour", "20"]);
    ok(&root, &["app", "show", "map", "--session", "default"]);
    ok(&root, &["app", "click", "Pop Out Map", "--session", "default"]);
    ok(&root, &["app", "show", "analytics", "--session", "default"]);
    let region = ok(&root, &["app", "shot", "--popout", "--region", "0,0,100,100", "--session", "default"]);
    assert_eq!(region["size"], json!([100, 100]));
    let ui = ok(&root, &["app", "ui", "--match", "Scoreboard", "--session", "default"]);
    let target = format!("ref:{}", ui["nodes"][0]["ref"].as_str().unwrap());
    for (flag, value) in [("--target", target.as_str()), ("--widget", "overview/1")] {
        let (_, refused) = cli(&root, &["app", "shot", "--popout", flag, value, "--session", "default"]);
        assert_eq!(refused["error"]["code"], "region.invalid", "{refused}");
    }
}

fn profile(root: &Dir, name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let data = root.path.join(name);
    let folders = platform::Folders::under(&data, &data);
    let config = folders.config().unwrap();
    let user = root.path.join(format!("{name}-user"));
    let game = root.path.join(format!("{name}-game"));
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir_all(&user).unwrap();
    std::fs::create_dir_all(&game).unwrap();
    let mut settings = app_state::settings::Settings::default();
    settings.folders.game = Some(game.clone());
    std::fs::write(config.join("settings.json"), serde_json::to_vec(&app_state::document::Stored(settings)).unwrap()).unwrap();
    let shared = replay_settings::shared_folders::SharedFolders { user: Some(user.clone()), ..Default::default() };
    std::fs::write(folders.data().unwrap().join(replay_settings::shared_folders::FILE), serde_json::to_vec(&shared).unwrap()).unwrap();
    (data, user, game)
}

#[test]
fn a_data_export_protects_both_the_session_and_the_callers_folders() {
    let root = state_only("session-export-folders");
    let recording = root.recording();
    let (source, session_user, session_game) = profile(&root, "source");
    let (caller, caller_user, caller_game) = profile(&root, "caller");
    ok(&root, &["session", "start", "guarded", "--data", source.to_str().unwrap(), "--from-profile"]);
    let export = |path: &std::path::Path| cli(&root, &[
        "data", "export", recording.to_str().unwrap(), "world.factories", "--hour", "20", "--out", path.to_str().unwrap(),
        "--session", "guarded", "--data", caller.to_str().unwrap(), "--confirm", "--overwrite",
    ]).1;
    for protected in [session_game, caller_game, session_user, caller_user] {
        let dest = protected.join("prior.csv");
        std::fs::write(&dest, b"prior contents").unwrap();
        let reply = export(&dest);
        assert_eq!(reply["error"]["code"], "path.protected", "{reply}");
        assert_eq!(std::fs::read(&dest).unwrap(), b"prior contents");
        assert_eq!(std::fs::read_dir(protected).unwrap().count(), 1);
    }
    assert_eq!(export(&root.path.join("allowed.csv"))["ok"], true);
}

#[test]
fn analytics_refresh_respects_the_session_and_callers_folders_and_reports_only_actual_replacements() {
    let root = state_only("refresh-folders");
    let recording = root.path.join("stale.battleplan");
    let campaign = format!("refresh-folders-{}", std::process::id());
    common::cached_fixture_recording(&recording, campaign.as_bytes(), 4);
    let dataset = String::from("wars.casualty-totals");
    assert!(
        recorder_forms::decl::written_of(&dataset).is_some() && app_shell::details::reading::registered(&dataset).is_some(),
        "{dataset} is a registered dataset the recorder writes a form of"
    );
    let stale = std::fs::read(&recording).unwrap();

    let (caller, _, game) = profile(&root, "caller");
    let (session, user, _) = profile(&root, "session");
    let caller_cache = dashboard_core::config::Config::content_cache_dir_in(&platform::Folders::under(&caller, &caller)).unwrap().join("form-cache");
    let session_cache = dashboard_core::config::Config::content_cache_dir_in(&platform::Folders::under(&session, &session)).unwrap().join("form-cache");
    let clear_caches = || {
        let _ = std::fs::remove_dir_all(&caller_cache);
        let _ = std::fs::remove_dir_all(&session_cache);
    };
    ok(&root, &["session", "start", "guarded", "--data", session.to_str().unwrap(), "--from-profile"]);
    let read = |path: &std::path::Path, extra: &[&str]| {
        let mut args = vec!["data", "read", path.to_str().unwrap(), &dataset, "--hour", "0", "--data", caller.to_str().unwrap()];
        args.extend_from_slice(extra);
        let reply = cli(&root, &args).1;
        assert_eq!(reply["ok"], true, "{reply}");
        reply
    };
    for protected in [&game, &user] {
        clear_caches();
        let path = protected.join("stale.battleplan");
        std::fs::write(&path, &stale).unwrap();
        let reply = read(&path, &["--session", "guarded"]);
        assert!(std::fs::read(&path).unwrap() == stale, "{} was replaced", path.display());
        assert!(reply.get("warnings").is_none(), "{reply}");
        assert_eq!(std::fs::read_dir(protected).unwrap().count(), 1);
    }
    let csv = root.path.join("results.csv");
    let export = |path: &std::path::Path| cli(&root, &[
        "data", "export", path.to_str().unwrap(), &dataset, "--hour", "0", "--data", caller.to_str().unwrap(),
        "--session", "guarded", "--out", csv.to_str().unwrap(), "--confirm", "--overwrite",
    ]).1;
    clear_caches();
    let guarded = user.join("stale.battleplan");
    let reply = export(&guarded);
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(reply.get("warnings").is_none(), "{reply}");
    assert!(std::fs::read(&guarded).unwrap() == stale);
    clear_caches();
    let exported = root.path.join("export.battleplan");
    std::fs::write(&exported, &stale).unwrap();
    let reply = export(&exported);
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(std::fs::read(&exported).unwrap() == stale, "local cache must never modify the recording");
    assert!(reply.get("warnings").is_none(), "{reply}");
    let failed_read = |flags: &[&str]| {
        clear_caches();
        std::fs::write(&recording, &stale).unwrap();
        let mut args = vec!["data", "read", recording.to_str().unwrap(), &dataset, "--data", caller.to_str().unwrap()];
        args.extend_from_slice(flags);
        let reply = cli(&root, &args).1;
        assert_eq!(reply["ok"], false, "{reply}");
        reply
    };
    for flags in [&[][..], &["--format", "csv"], &["--limit", "0"], &["--session", "guarded"]] {
        let mut args = vec!["--hour", "0", "--columns", "no-such-column"];
        args.extend_from_slice(flags);
        let reply = failed_read(&args);
        assert_eq!(reply["error"]["code"], "column.unknown", "{reply}");
        assert!(std::fs::read(&recording).unwrap() == stale);
        assert!(reply.get("warnings").is_none(), "{reply}");
        assert!(read(&recording, flags).get("warnings").is_none());
    }
    for (flags, code) in [
        (&["--hour", "4"][..], "hour.outside"),
        (&["--hour", "0", "--branch", "42"], "branch.unknown"),
        (&["--hour", "0", "--join", "42:41"], "join.invalid"),
    ] {
        let reply = failed_read(flags);
        assert_eq!(reply["error"]["code"], code, "{reply}");
        assert!(std::fs::read(&recording).unwrap() == stale, "{flags:?} replaced the recording");
        assert!(reply.get("warnings").is_none(), "{reply}");
    }
    for flags in [&[][..], &["--format", "csv"], &["--session", "guarded"]] {
        clear_caches();
        std::fs::write(&recording, &stale).unwrap();
        let reply = read(&recording, flags);
        assert!(std::fs::read(&recording).unwrap() == stale);
        assert!(reply.get("warnings").is_none(), "{reply}");
        assert!(read(&recording, flags).get("warnings").is_none());
    }
    let protected = game.join("stale.battleplan");
    clear_caches();
    assert!(read(&protected, &[]).get("warnings").is_none());
    assert!(std::fs::read(&protected).unwrap() == stale, "a direct read replaced the caller's protected recording");
    ok(&root, &["app", "open", protected.to_str().unwrap(), "--data", caller.to_str().unwrap(), "--session", "guarded"]);
    let rendered = root.path.join("overview.png");
    let render = |path: &std::path::Path, target: &str| cli(&root, &[
        "render", path.to_str().unwrap(), "--target", target, "--hour", "0", "--size", "640x360",
        "--out", rendered.to_str().unwrap(), "--data", caller.to_str().unwrap(), "--confirm", "--overwrite",
    ]).1;
    clear_caches();
    let reply = render(&protected, "page:overview");
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(reply.get("warnings").is_none(), "{reply}");
    assert!(std::fs::read(&protected).unwrap() == stale, "the headless desktop or renderer replaced the caller's protected recording");
    clear_caches();
    let writable = root.path.join("render.battleplan");
    std::fs::write(&writable, &stale).unwrap();
    let reply = render(&writable, "page:missing");
    assert_eq!(reply["ok"], false, "{reply}");
    assert!(std::fs::read(&writable).unwrap() == stale);
    assert!(reply.get("warnings").is_none(), "{reply}");
    clear_caches();
    let reply = render(&writable, "page:overview");
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(std::fs::read(&writable).unwrap() == stale);
    assert!(reply.get("warnings").is_none(), "{reply}");
    clear_caches();
}

#[test]
fn a_session_render_uses_its_own_pages_even_with_a_different_caller_profile() {
    let root = state_only("session-render");
    let recording = root.recording();
    let caller = root.path.join("caller");
    let config = platform::Folders::under(&caller, &caller).config().unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let mut pages = app_shell::catalogue::build().document();
    pages.pages.retain(|page| page.id == pages.shown);
    pages.shown = app_state::layout::PageId("caller".into());
    pages.pages[0].id = pages.shown.clone();
    std::fs::write(config.join("pages.json"), serde_json::to_vec(&app_state::document::Stored(pages)).unwrap()).unwrap();
    let out = root.path.join("overview.png");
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
fn a_session_render_follows_the_header_only_for_its_own_history_and_unpinned_widgets() {
    use app_state::layout::{Cell, OptionValue, PlacementId, Reads, Share, ViewRef};
    use app_state::session::Role;
    let root = state_only("session-follow");
    let recording = root.path.join("campaign.battleplan");
    let other = root.path.join("other.battleplan");
    let revised = root.path.join("revised.battleplan");
    dashboard_base::test_fixtures::fixture_loads(&recording, b"session-follow", &[(0..21, 0), (5..16, 1), (40..51, 2)]);
    dashboard_base::test_fixtures::fixture_loads(&revised, b"session-follow", &[(0..21, 0), (5..16, 1), (40..52, 2)]);
    common::cached_fixture_recording(&other, b"unrelated", 48);
    let profile = root.path.join("profile");
    let config = platform::Folders::under(&profile, &profile).config().unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let catalogue = app_shell::catalogue::build();
    let mut pages = catalogue.document();
    let card = |n| {
        let view = ViewRef { kind: "factories".into(), view: "country".into() };
        let cell = Cell { x: Share::new((n - 1) % 2, 2), y: ((n - 1) / 2) as u16 * 10, w: Share::new(1, 2), h: 10 };
        catalogue.placement(&view, PlacementId(n), Some(cell)).unwrap()
    };
    let mut pinned = card(2);
    pinned.options.insert("country".into(), OptionValue::Country(Some("ZZB".into())));
    let mut first = card(3);
    first.reads = Reads::Role(Role(0));
    let mut second = card(4);
    second.reads = Reads::Role(Role(1));
    let mut first_map = catalogue.placement(&app_shell::catalogue::map_view(), PlacementId(5), Some(card(5).cell)).unwrap();
    first_map.reads = Reads::Role(Role(0));
    pages.pages[0].layouts[0].placements = vec![card(1), pinned, first, second, first_map];
    std::fs::write(config.join("pages.json"), serde_json::to_vec(&app_state::document::Stored(pages)).unwrap()).unwrap();
    ok(&root, &["session", "start", "--from-profile", "--data", profile.to_str().unwrap()]);
    ok(&root, &["app", "open", recording.to_str().unwrap(), "--hour", "10", "--session", "default"]);
    ok(&root, &["app", "show", "analytics", "--session", "default"]);
    let render = |path: &std::path::Path, widget, history: &[&str]| {
        let out = root.path.join("card.png");
        let target = format!("widget:overview/{widget}");
        let mut args = vec![
            "render", path.to_str().unwrap(), "--target", &target, "--hour", "10", "--size", "640x360",
            "--out", out.to_str().unwrap(), "--overwrite", "--confirm", "--session", "default",
        ];
        args.extend_from_slice(history);
        ok(&root, &args);
        blake3::hash(&std::fs::read(out).unwrap())
    };
    let before = render(&recording, 1, &[]);
    let pinned = render(&recording, 2, &[]);
    let header = format!("{}: {}", app_shell::header::HEADER, app_shell::header::CHOOSE_COUNTRY);
    let country = "Zedland (ZZA)";
    ok(&root, &["app", "click", &header, "--session", "default"]);
    ok(&root, &["app", "wait", "--shown", country, "--session", "default"]);
    ok(&root, &["app", "click", country, "--session", "default"]);
    assert_ne!(render(&recording, 1, &[]), before, "the following card now shows Zedland");
    assert_eq!(render(&recording, 2, &[]), pinned, "the pinned card keeps Bexmark");
    assert_eq!(render(&recording, 1, &["--branch", "0"]), before, "a different branch keeps its player");
    assert_eq!(render(&recording, 1, &["--join", "2:0"]), before, "the same tip with another parent keeps its player");
    assert_eq!(render(&revised, 1, &[]), before, "a later revision of the campaign starts with its own player");
    assert_eq!(render(&other, 1, &[]), before, "a different campaign starts with its own player");
    ok(&root, &["app", "open", other.to_str().unwrap(), "--hour", "10", "--session", "default"]);
    assert_eq!(render(&other, 4, &[]), before, "a widget assigned to the second campaign reads its shown player");
    let unavailable = render(&other, 3, &[]);
    assert_ne!(unavailable, before, "a widget assigned to the first campaign stays unavailable");
    assert_eq!(render(&revised, 3, &[]), unavailable, "a foreign revision cannot stand in for the first campaign");
    render(&other, 5, &[]);
}

#[test]
fn a_size_limited_export_reports_the_dimensions_encoded_in_the_file() {
    let root = dir("export-metadata");
    let recording = root.recording();
    let out = root.path.join("result.gif");
    let data = root.path.join("data");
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
    let root = state_only("open-history");
    let path = root.path.join("history.battleplan");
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
    let other = root.path.join("other.battleplan");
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
    let root = state_only("open-retry");
    let bad = root.path.join("damaged.battleplan");
    let good = root.path.join("other.battleplan");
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
    let root = state_only("widget-switches");
    let recording = root.recording();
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
    let root = state_only("step-distance");
    let recording = root.path.join("campaign.battleplan");
    dashboard_base::test_fixtures::fixture_loads(&recording, b"step-distance", &[(0..5, 0), (1202..1205, 1)]);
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

#[test]
fn dev_widgets_expanded_before_playing_keeps_last_row_crops_full_size() {
    let root = dir("widgets-expand-play");
    let recording = root.path.join("campaign.battleplan");
    let out = root.path.join("out");
    common::cached_fixture_recording(&recording, b"widgets-expand-play", 96);
    let result = ok(
        &root,
        &[
            "dev",
            "widgets",
            recording.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
            "--confirm",
            "--widget",
            "overview/1",
            "--widget",
            "overview/20",
            "--state",
            "expanded",
            "--state",
            "playing",
            "--hour",
            "10",
            "--parallel",
            "1",
        ],
    );
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(result["manifest"].as_str().unwrap()).unwrap()).unwrap();
    let last = manifest["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["page"] == "overview" && w["placement"] == 20)
        .expect("overview/20 in manifest");
    let files = last["files"].as_array().unwrap();
    for frame in ["playing-a-dark.png", "playing-b-dark.png"] {
        let entry = files.iter().find(|f| f["file"] == frame).unwrap_or_else(|| panic!("missing {frame} for overview/20; manifest unpictured={}", manifest["unpictured"]));
        assert!(
            entry["reason"].as_str().is_none_or(|why| !why.contains("outside")),
            "{frame} for overview/20 lay outside frame: {entry}"
        );
        let size = entry["size"].as_array().unwrap();
        let (w, h) = (size[0].as_u64().unwrap(), size[1].as_u64().unwrap());
        assert!(w >= 400 && h >= 200, "{frame} for overview/20 was clipped to {w}x{h}: {entry}");
    }
}
