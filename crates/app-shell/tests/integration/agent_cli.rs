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

    let started = ask(5, "tools/call", json!({ "name": "session_start", "arguments": { "id": "shared" } }));
    assert_eq!(started["result"]["isError"], false, "{started}");
    ok(&root, &["session", "stop", "shared"]);
    let replacement = ok(&root, &["session", "start", "shared"]);

    let default = ok(&root, &["session", "start"]);
    let folder = PathBuf::from(default["folder"].as_str().unwrap());
    let mut stale = app_agent::sessions::read(&folder).unwrap();
    stale.build = "older build".into();
    app_agent::sessions::write(&folder, &stale).unwrap();
    let restarted = ask(6, "tools/call", json!({ "name": "app_state", "arguments": { "session": "default" } }));
    assert_eq!(restarted["result"]["isError"], false, "{restarted}");
    let reply: Value = serde_json::from_str(restarted["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(reply["warnings"][0]["code"], "session.restarted");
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
