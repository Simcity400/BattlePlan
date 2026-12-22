use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use app_agent::registry;
use serde_json::{Value, json};

use crate::agent_cli::{Dir, cli, crash, declared, dir, ok, state_only};
use crate::common;

const SOURCES: [&str; 8] = [
    include_str!("agent_changes.rs"),
    include_str!("agent_contract.rs"),
    include_str!("agent_cli.rs"),
    include_str!("acceptance.rs"),
    include_str!("common/map.rs"),
    include_str!("unrecognised_build.rs"),
    include_str!("datasets_sweep.rs"),
    include_str!("naval_simulator.rs"),
];

const NEEDS_A_MACHINE_WE_DO_NOT_HAVE: [(&str, &str); 25] = [
    ("agent.folder", "an agent folder the disk refuses"),
    ("data.notRecorded", "a table the collector never wrote"),
    ("data.notUpToDate", "a recording another program holds while its analytics are stale"),
    ("data.unreadable", "a recording damaged inside a table"),
    ("encoder.unavailable", "a Windows N edition"),
    ("export.failed", "an encoder that fails midway"),
    ("facts.notGiven", "a recording written without its game facts"),
    ("gpu.lost", "a graphics driver that resets"),
    ("gpu.unavailable", "a machine without DirectX 12 or Vulkan"),
    ("internal", "a bug in BattlePlan"),
    ("map.modeUnavailable", "a map mode its recording can't show"),
    ("recorder.notRecording", "the tray app"),
    ("recorder.notWaiting", "the tray app"),
    ("recorder.pipe", "an account whose user can't be read"),
    ("recorder.refused", "the tray app and the game"),
    ("session.busy", "a session kept busy for half a minute"),
    ("session.failedToStart", "a session process that dies as it starts"),
    ("session.pipe", "an account whose user can't be read"),
    ("session.replyTooLarge", "a reply over 256 MiB"),
    ("session.stale", "covered in agent_cli.rs by rewriting a record"),
    ("window.folder", "an account without a data folder"),
    ("window.launch", "a missing battleplan.exe"),
    ("window.pipe", "an account whose user can't be read"),
    ("window.popoutUnsupported", "the user's window, on a graphics driver that resets"),
    ("window.resizeRefused", "the user's window"),
];

fn busy(root: &Dir, session: &str) {
    let working = (0..300).any(|_| ok(root, &["session", "list", session])["sessions"][0]["busy"] == true);
    assert!(working, "session {session} never took the command up");
}

pub(crate) fn refused(root: &Dir, args: &[&str], code: &str) -> Value {
    let (output, reply) = cli(root, args);
    assert_eq!(reply["error"]["code"], code, "{args:?}: {reply}");
    let class = app_agent::Class::of(reply["error"]["class"].as_str().unwrap()).unwrap();
    assert_eq!(output.status.code(), Some(i32::from(class.exit())), "{args:?} exits as its class says");
    reply["error"].clone()
}

#[test]
fn every_stable_command_argument_and_error_is_exercised_by_name() {
    let tested = SOURCES.concat();
    let quoted = |text: &str| tested.contains(&format!("\"{text}\""));
    let stable = || registry::shown().filter(|command| !command.unstable());
    let commands: Vec<&str> = stable().filter(|command| !tested.contains(&format!("\"{}\"", command.words().join("\", \"")))).map(|command| command.name).collect();
    assert!(commands.is_empty(), "no end-to-end test runs these commands: {commands:?}");
    let flags: BTreeSet<&str> = stable().flat_map(|command| &command.args).filter(|arg| !arg.positional).map(|arg| arg.name).filter(|name| !quoted(&format!("--{name}")) && !quoted(&registry::camel(name))).collect();
    assert!(flags.is_empty(), "no end-to-end test gives these arguments: {flags:?}");
    let codes: BTreeSet<&str> = stable().flat_map(|command| command.known_errors()).map(|(code, ..)| code).filter(|code| !quoted(code)).collect();
    assert!(codes.is_empty(), "no end-to-end test meets these error codes, and none says why it can't: {codes:?}");
    let excused: Vec<&str> = NEEDS_A_MACHINE_WE_DO_NOT_HAVE.iter().map(|(code, _)| *code).filter(|code| !stable().flat_map(|command| command.known_errors()).any(|(known, ..)| known == *code)).collect();
    assert!(excused.is_empty(), "no command answers these any more: {excused:?}");
}

#[test]
fn every_example_parses_and_every_reply_field_has_a_schema() {
    for command in registry::shown() {
        let words = app_agent::request::words_of(command.example);
        assert!(words.iter().all(|word| !word.contains('"')), "{}: {words:?}", command.name);
        match app_agent::request::parse(words.iter().map(Into::into), std::path::Path::new("C:\\")) {
            Ok(app_agent::request::Asked::Run(request)) => assert_eq!(request.command.name, command.name),
            Ok(_) => panic!("{}'s example asks for help", command.name),
            Err((_, failure)) => panic!("{}'s example is refused: {}", command.name, failure.message),
        }
    }
    let defs = registry::defs();
    let loose = json!({ "met": true, "waitedSeconds": 1.0, "extra": 1 });
    let wait = registry::find("app wait").unwrap();
    assert!(app_agent::validate::check(&loose, &(wait.result)(), &defs).is_err(), "a field no schema names is a failure here, so replies can't drift from the contract");
}

#[test]
fn help_and_version_answer_for_groups_and_name_what_they_do_not_know() {
    let root = state_only("help");
    let said = |args: &[&str]| {
        let output = root.command().args(args).output().unwrap();
        (output.status.code(), String::from_utf8_lossy(&output.stdout).into_owned())
    };
    for args in [["data", "--help"], ["help", "data"]] {
        let (code, text) = said(&args);
        assert!(code == Some(0) && text.contains("data read") && text.contains("data export") && !text.contains("app click"), "{args:?}: {text}");
    }
    let (code, text) = said(&["--version"]);
    assert!(code == Some(0) && text.starts_with("battleplan-cli ") && text.contains("schema 3"), "{text}");
    let group = ok(&root, &["app", "--help", "--json"]);
    assert!(group["commands"].as_array().unwrap().iter().all(|command| command["name"].as_str().unwrap().starts_with("app ")));
    refused(&root, &["help", "bogus"], "command.unknown");
    let bare = refused(&root, &["data"], "command.unknown");
    assert!(bare["hint"].as_str().unwrap().contains("data read"), "{bare}");
    let typo = refused(&root, &["data", "raed"], "command.unknown");
    assert_eq!(typo["details"]["nearest"], json!(["data read"]), "only names that are near are offered");
    let nothing = refused(&root, &["zzzzzzzzzz"], "command.unknown");
    assert_eq!(nothing["details"]["nearest"], json!([]));
    refused(&root, &["schema", "--schema-version", "2"], "schema.older");
    refused(&root, &["schema", "--schema-version", "4"], "schema.newer");
    refused(&root, &["mcp", "--groups", "bogus"], "args.invalid");
    refused(&root, &["data.battleplan"], "command.unknown");
}

#[test]
fn arguments_out_of_range_or_in_conflict_are_refused_before_anything_runs() {
    let root = state_only("ranges");
    let file = root.recording();
    let file = file.to_str().unwrap();
    for args in [
        &["library", "list", "--limit", "-1"][..],
        &["data", "read", file, "world.factories", "--hour", "3", "--every", "0"],
        &["data", "read", file, "world.factories", "--hour", "3", "--from", "1", "--to", "2"],
        &["session", "start", "s", "--idle", "-5"],
        &["session", "start", "s", "--scale", "0"],
        &["session", "start", "s", "--size", "0x10"],
        &["session", "start", "s", "--size", "99999x99999"],
        &["session", "start", "s", "--size", "wide"],
        &["app", "resize", "0x0"],
        &["app", "resize", "99999x99999"],
        &["app", "resize", "800x600", "--scale", "-1"],
        &["app", "playback", "--hours-per-second", "-5"],
        &["app", "playback", "--hours-per-second", "1441"],
        &["app", "drag", "at:10,10", "--to", "map:1,1"],
        &["app", "playback", "--play", "--pause"],
        &["app", "playback", "--speed", "9"],
        &["app", "widget", "1", "--expand", "--restore"],
        &["app", "widget", "1", "--title", "A", "--no-title"],
        &["app", "map", "--move", "1,2,3", "--frame", "province:1"],
        &["app", "wait", "--pictured", "--seconds", "1"],
        &["app", "wait", "--timeout", "4000", "--pictured"],
        &["app", "state", "--fields", "bogus"],
        &["recording", "info", file, "--fields", "bogus"],
        &["data", "datasets", "--kind", "tables"],
    ] {
        refused(&root, args, "args.invalid");
    }
    refused(&root, &["data", "datasets", "--mach", "x"], "args.unknown");
    for args in [&["data", "read", file][..], &["app", "wait", "--timeout", "5"], &["app", "drag", "at:10,10"], &["session", "stop"]] {
        refused(&root, args, "args.missing");
    }
    let playback = registry::find("app playback").unwrap();
    assert_eq!(playback.arg("hours-per-second").unwrap().range, registry::Range::Between(app_state::playback::SLOWEST, app_state::playback::FASTEST));
    assert_eq!(playback.arg("speed").unwrap().range, registry::Range::Between(1.0, app_state::speeds::LEVELS as f64));
    let listed = ok(&root, &["session", "list"]);
    assert_eq!(listed["sessions"], json!([]), "a refused command starts no session and leaves no folder");
}

#[test]
fn the_library_and_a_recording_describe_themselves() {
    let root = state_only("library");
    let file = root.recording();
    let listed = ok(&root, &["library", "list", "--folder", root.path.to_str().unwrap()]);
    assert_eq!(listed["recordings"].as_array().unwrap().len(), 1);
    assert_eq!(listed["truncated"], false);
    let second = root.path.join("second.battleplan");
    common::cached_fixture_recording(&second, b"agent-second", 48);
    let first = ok(&root, &["library", "list", "--folder", root.path.to_str().unwrap(), "--limit", "1"]);
    let rest = ok(&root, &["library", "list", "--folder", root.path.to_str().unwrap(), "--limit", "1", "--after", first["next"].as_str().unwrap()]);
    assert_ne!(first["recordings"][0]["path"], rest["recordings"][0]["path"]);
    let info = ok(&root, &["recording", "info", file.to_str().unwrap()]);
    assert_eq!(info["branches"], 1);
    assert!(info["contentWithheld"].is_null(), "nothing is withheld from this recording: {info}");
    let one = ok(&root, &["recording", "info", file.to_str().unwrap(), "--fields", "span"]);
    assert_eq!(one, json!({ "span": info["span"] }), "only the field asked for");
    refused(&root, &["library", "list", "--folder", root.path.join("nowhere").to_str().unwrap()], "library.unreadable");
    let empty = root.path.join("empty-profile");
    std::fs::create_dir_all(&empty).unwrap();
    refused(&root, &["library", "list", "--data", empty.to_str().unwrap()], "library.noFolder");
    let library = platform::Folders::under(&empty, &empty).data().unwrap().join("captures");
    std::fs::create_dir_all(&library).unwrap();
    std::fs::copy(&second, library.join("own.battleplan")).unwrap();
    let own = ok(&root, &["library", "list", "--data", empty.to_str().unwrap()]);
    assert_eq!(own["recordings"].as_array().unwrap().len(), 1, "--data names whose library is listed: {own}");
    assert!(!own["folder"].as_str().unwrap().starts_with(r"\\?\"), "a path an agent can pass on: {own}");
    refused(&root, &["recording", "info", root.path.join("none.battleplan").to_str().unwrap()], "recording.notFound");
    let text = root.path.join("notes.txt");
    std::fs::write(&text, "notes").unwrap();
    refused(&root, &["recording", "info", text.to_str().unwrap()], "recording.notARecording");
    use recording_format::header::{HEADER_BYTES, MAGIC, MIN_FORMAT};
    let bytes = std::fs::read(&file).unwrap();
    for (name, code, format) in [("older", "recording.olderFormat", MIN_FORMAT - 1), ("newer", "recording.newerFormat", u32::MAX)] {
        let mut changed = bytes.clone();
        changed[MAGIC.len()..HEADER_BYTES].copy_from_slice(&format.to_le_bytes());
        let path = root.path.join(format!("{name}.battleplan"));
        std::fs::write(&path, changed).unwrap();
        refused(&root, &["recording", "info", path.to_str().unwrap()], code);
    }
    let torn = root.path.join("torn.battleplan");
    std::fs::write(&torn, &bytes[..HEADER_BYTES + 8]).unwrap();
    refused(&root, &["recording", "info", torn.to_str().unwrap()], "recording.unreadable");
}

#[test]
fn a_read_pages_sorts_and_filters_to_the_same_rows_and_names_keys_it_never_found() {
    let root = state_only("reads");
    let file = root.recording();
    let file = file.to_str().unwrap();
    let read = |more: &[&str]| ok(&root, &[&["data", "read", file, "world.factories", "--hour", "30"], more].concat());
    let rows = |reply: &Value| reply["readings"][0]["rows"].as_array().unwrap().clone();
    let whole = read(&["--limit", "0"]);
    let all = rows(&whole);
    assert!(all.len() > 1, "{whole}");
    let (mut paged, mut after) = (Vec::new(), None::<String>);
    loop {
        let mut more = vec!["--limit", "1"];
        more.extend(after.iter().flat_map(|after| ["--after", after.as_str()]));
        let page = read(&more);
        paged.extend(rows(&page));
        let Some(next) = page["next"].as_str() else { break };
        after = Some(next.to_owned());
    }
    assert_eq!(paged, all, "pages join up into the whole reading");
    let columns: Vec<&str> = whole["columns"].as_array().unwrap().iter().map(|column| column["key"].as_str().unwrap()).collect();
    let (at, column) = columns.iter().enumerate().find(|(at, _)| all.iter().all(|row| row[at + 2].is_number())).expect("a column of numbers");
    let sorted = rows(&read(&["--limit", "0", "--sort", column, "--desc"]));
    let values: Vec<f64> = sorted.iter().map(|row| row[at + 2].as_f64().unwrap()).collect();
    assert!(values.is_sorted_by(|a, b| a >= b), "{values:?}");
    assert_eq!(sorted.len(), all.len());
    let key = all[0][0].as_str().unwrap();
    let kept = read(&["--keys", &format!("{key},nowhere")]);
    assert_eq!(rows(&kept), all[..1]);
    assert_eq!(kept["unmatchedKeys"], json!(["nowhere"]), "a key that matched nothing is named, never read as empty");
    assert!(read(&["--keys", &format!("{key},{key}")]).get("unmatchedKeys").is_none(), "every key that matches a row is found, even one asked for twice");
    let csv = ok(&root, &["data", "read", file, "world.factories", "--hour", "30", "--format", "csv", "--keys", "nowhere"]);
    assert_eq!(csv["unmatchedKeys"], json!(["nowhere"]));
    ok(&root, &["data", "read", file, "world.factories", "--hour", "30", "--show-hidden"]);
    refused(&root, &["data", "read", file, "world.factorys", "--hour", "3"], "dataset.unknown");
    refused(&root, &["data", "read", file, "world.factories", "--hour", "3", "--param", "nope=1"], "param.unknown");
    let (dataset, parameter) = ok(&root, &["data", "datasets"])["datasets"].as_array().unwrap().iter().filter(|dataset| dataset["parameters"] != 0).find_map(|dataset| {
        let name = dataset["name"].as_str().unwrap().to_owned();
        let described = ok(&root, &["data", "describe", &name]);
        let parameter = described["parameters"].as_array().unwrap().iter().find(|parameter| !parameter["choices"].as_array().unwrap().is_empty())?["name"].as_str().unwrap().to_owned();
        Some((name, parameter))
    }).expect("a dataset with a choice");
    refused(&root, &["data", "read", file, &dataset, "--hour", "3", "--param", &format!("{parameter}=never-a-choice")], "param.choice");
    refused(&root, &["data", "read", file, "world.factories", "--hour", "3", "--columns", "nope"], "column.unknown");
    refused(&root, &["data", "read", file, "world.factories", "--hour", "3", "--branch", "99"], "branch.unknown");
    refused(&root, &["data", "read", file, "world.factories", "--hour", "3", "--join", "1"], "join.invalid");
    let bare = refused(&root, &["data", "read", file, "world.factories", "--hour", "1939"], "hour.outside");
    assert!(bare["hint"].as_str().unwrap().contains("YEAR.MONTH.DAY"), "a bare year is a game hour, and the hint says so: {bare}");
}

struct HidesTheSecondOfThree(i32);

impl app_runtime::data::Reads for HidesTheSecondOfThree {
    fn ask(&mut self, instance: &dataset::Instance, request: &dashboard_engine::Request) -> dashboard_engine::Found {
        use dataset::log::Occurrence;
        use dataset::log_read::{Page, Row};
        let HidesTheSecondOfThree(born) = *self;
        let asked = request.window.as_ref().and_then(|scope| scope.log.as_ref()).expect("a log is read by the page");
        let total: u64 = if request.hour < born { 0 } else { 3 };
        let end = total.saturating_sub(u64::from(asked.offset));
        let rows = (end.saturating_sub(u64::from(asked.limit))..end).filter(|position| *position != 1).map(|position| {
            let cells = vec![widget_core::model::Cell::Int(7); instance.descriptor.columns.len()];
            Row { position, occurrence: Occurrence { born, id: position, index: Vec::new(), cells, children: Vec::new(), amended: None } }
        });
        let page = Page { hour: request.hour, ask: Default::default(), total, bounded: false, rows: rows.collect(), gaps: Vec::new(), light: None, cost: Default::default() };
        let window = views::Window::new(views::Base::Log(Box::new(page)), 0, request.hour, Vec::new());
        dashboard_engine::Found::Reading { shows: request.hour, quality: timeline::Quality::Exact, content: dashboard_engine::Content::Window(views::Slice { window, through: request.hour }) }
    }
}

#[test]
fn a_log_says_how_many_occurrences_it_holds_back_and_how_to_see_them() {
    use app_runtime::data::{self, Ask, Header, PageAsk};
    app_shell::install();
    let instance = data::instance("politics.feed", &[]).unwrap();
    let head = Header { recording: "c.battleplan".into(), branch: 0, warnings: Vec::new() };
    let ask = || Ask { from: 5, to: 5, ..Default::default() };
    let still = |_: usize, _: usize| {};
    let mut store = HidesTheSecondOfThree(5);
    let mut streamed = Vec::new();
    data::stream_json(&mut store, &instance, &ask(), &head, PageAsk::default(), None, false, &mut streamed, &still).unwrap();
    for read in [data::read_paged(&mut store, &instance, &ask(), &head, PageAsk::default(), &still).unwrap(), serde_json::from_slice(&streamed).unwrap()] {
        assert_eq!((&read["count"], read["occurrences"].as_array().unwrap().len(), &read["hidden"]["count"]), (&json!(3), 2, &json!(1)), "{read}");
        let why = read["reasons"][read["hidden"]["reason"].as_u64().unwrap() as usize].as_str().unwrap();
        assert!(why.contains("hidden content") && !why.contains("--"), "{why}");
        app_agent::validate::check(&read, &(registry::find("data read").unwrap().result)(), &registry::defs()).unwrap();
    }
    let first = data::read_paged(&mut store, &instance, &ask(), &head, PageAsk { limit: 1, after: 0 }, &still).unwrap();
    assert!(first.get("hidden").is_none(), "a page counts only what it holds back itself: {first}");
    let mut csv = Vec::new();
    data::stream_csv(&mut store, &instance, &ask(), PageAsk::default(), &mut csv, &still).unwrap();
    assert!(String::from_utf8(csv).unwrap().lines().any(|line| line.starts_with("hidden,") && line.contains(",occurrences,1,")));
}

#[test]
fn files_are_written_where_asked_and_never_over_what_must_not_change() {
    let root = dir("writes");
    let file = root.recording();
    let file = file.to_str().unwrap();
    let out = |name: &str| root.path.join(name).to_str().unwrap().to_owned();
    let export = |target: &str, more: &[&str]| -> Vec<String> { [&["data", "export", file, "world.factories", "--hour", "3", "--out", target], more].concat().into_iter().map(str::to_owned).collect() };
    let refuse = |args: Vec<String>, code: &str| refused(&root, &args.iter().map(String::as_str).collect::<Vec<_>>(), code);
    std::fs::write(out("kept.json"), "keep").unwrap();
    refuse(export(&out("kept.json"), &[]), "path.exists");
    assert_eq!(std::fs::read_to_string(out("kept.json")).unwrap(), "keep");
    refuse(export(&out("a.txt"), &[]), "path.extension");
    refuse(export(&out("a.battleplan"), &[]), "path.isRecording");
    refuse(export(root.path.join("agent/sessions/a.json").to_str().unwrap(), &[]), if root.path.join("agent/sessions").is_dir() { "path.protected" } else { "args.invalid" });
    #[cfg(windows)]
    {
        refuse(export(&out("a.json:hidden.json"), &[]), "path.protected");
        refuse(export(&out("con.json"), &[]), "path.protected");
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::File::options().read(true).share_mode(0).open(out("kept.json")).unwrap();
        refuse(export(&out("kept.json"), &["--overwrite"]), "write.failed");
        drop(held);
        assert_eq!(std::fs::read_to_string(out("kept.json")).unwrap(), "keep", "a write that fails keeps the file it would have replaced");
    }
    for name in ["a.json", "a.txt", "a.battleplan"] {
        assert!(!std::path::Path::new(&out(name)).exists(), "a refused write leaves nothing at {name}");
    }
    let render = |more: &[&str]| -> Vec<String> { [&["render", file, "--hour", "3", "--out"], &[out("p.png").as_str()][..], more].concat().into_iter().map(str::to_owned).collect() };
    refuse(render(&["--target", "elsewhere"]), "target.invalid");
    refuse(render(&["--target", "page:nosuch"]), "target.invalid");
    refuse(render(&["--target", "widget:overview/9999"]), "target.invalid");
    refuse(render(&["--target", "page:overview", "--camera", "1,2,3"]), "options.invalid");
    refuse(render(&["--target", "page:overview", "--crop", "0,0,1,1"]), "options.invalid");
    refuse(render(&["--target", "map", "--follow-pinned"]), "options.invalid");
    refuse(render(&["--target", "map", "--size", "9000x9000"]), "options.invalid");
    let video = |more: &[&str]| -> Vec<String> { [&["export", file, "--target", "map", "--from", "1", "--to", "2", "--out"], &[out("v.mp4").as_str()][..], more].concat().into_iter().map(str::to_owned).collect() };
    refuse(video(&["--fps", "7"]), "options.invalid");
    refuse(video(&["--seam", "pingpong"]), "options.invalid");
    refuse(video(&["--follow", "front", "--follow-zoom", "2", "--quality", "max", "--cut-seconds", "0.5", "--interface-scale", "auto", "--preset", "16:9"]), "options.invalid");
    refuse(video(&["--interface-scale", "3"]), "options.invalid");
    refuse(video(&["--framing", "full"]), "options.invalid");
    refuse(video(&["--audio"]), "options.invalid");
    let gif = out("steady.gif");
    let made = ok(&root, &["export", file, "--target", "widget:overview/1", "--from", "20", "--to", "21", "--speed", "10", "--fps", "10", "--linear", "--date-stamp", "off", "--size", "320x180", "--data", root.path.join("profile").to_str().unwrap(), "--out", &gif]);
    assert_eq!(made["format"], "gif");
    assert_eq!(&std::fs::read(&gif).unwrap()[..3], b"GIF");
}

#[test]
fn a_failed_open_leaves_the_recording_hour_and_page_as_they_were() {
    let root = state_only("open-kept");
    let first = root.recording();
    let second = root.path.join("second.battleplan");
    common::cached_fixture_recording(&second, b"agent-kept", 48);
    ok(&root, &["app", "open", first.to_str().unwrap(), "--hour", "17", "--session", "default"]);
    ok(&root, &["app", "show", "page:overview", "--session", "default"]);
    let before = ok(&root, &["app", "state", "--session", "default", "--fields", "recording,playhead,location,page"]);
    let second = second.to_str().unwrap();
    for (more, code) in [(["--branch", "999"], "branch.unknown"), (["--branch", "-1"], "branch.unknown"), (["--hour", "999"], "hour.outside"), (["--join", "7:8"], "join.invalid"), (["--join", "x"], "join.invalid")] {
        refused(&root, &["app", "open", second, "--session", "default", more[0], more[1]], code);
        let after = ok(&root, &["app", "state", "--session", "default", "--fields", "recording,playhead,location,page"]);
        assert_eq!(after, before, "{more:?} is refused, so nothing changes");
    }
}

#[test]
fn pointer_and_key_commands_say_when_they_reach_nothing() {
    let root = dir("reach");
    let recording = root.recording();
    let run = |args: &[&str]| ok(&root, &[args, &["--session", "default"]].concat());
    let refuse = |args: &[&str], code: &str| refused(&root, &[args, &["--session", "default"]].concat(), code);
    refuse(&["app", "playback", "--play"], "app.noRecording");
    refuse(&["app", "map", "--move", "1,2,3"], "map.notOpen");
    refused(&root, &["session", "start"], "session.exists");
    refused(&root, &["session", "start", "Bad_ID"], "session.idInvalid");
    refused(&root, &["session", "stop", "nosuch"], "session.unknown");
    let (_, unknown) = cli(&root, &["session", "list", "nosuch"]);
    assert_eq!(unknown["warnings"][0]["code"], "session.unknown", "an unknown id is said, not shown as an empty list");
    run(&["app", "open", recording.to_str().unwrap(), "--hour", "20", "--camera", "100,100,600"]);
    run(&["app", "show", "page:overview", "--state", "--ui", "--shot"]);
    let hour = || run(&["app", "playback"])["playhead"]["hour"].as_i64().unwrap();
    let before = hour();
    run(&["app", "click", "Campaign Timeline"]);
    assert_ne!(hour(), before, "a click on the timeline goes to that hour");
    run(&["app", "playback", "--seek", "20"]);
    refuse(&["app", "click", "at:-50,-50"], "ui.offScreen");
    refuse(&["app", "scroll", "at:99999,10", "--by", "1"], "ui.offScreen");
    refuse(&["app", "click", "Scorebord"], "ui.notFound");
    refuse(&["app", "click", "ref:e99999"], "ui.stale");
    refuse(&["app", "click", "Scoreboard"], "ui.ambiguous");
    refuse(&["app", "type", "hello"], "ui.notFocused");
    refuse(&["app", "key", "ctrl+banana"], "key.unknown");
    run(&["app", "key", "Escape"]);
    run(&["app", "playback", "--hours-per-second", "24"]);
    refuse(&["app", "show", "page:nosuch"], "page.unknown");
    refuse(&["app", "show", "settings:nosuch"], "section.unknown");
    refuse(&["app", "widget", "9999"], "widget.unknown");
    refuse(&["app", "widget", "1", "--option", "nosuch=1"], "widget.option");
    refuse(&["app", "widget", "economy/1", "--option", "nosuch=1"], "widget.option");
    assert_eq!(run(&["app", "state", "--fields", "page"])["page"]["id"], "overview", "a refused change turns no page");
    refuse(&["app", "shot", "--region", "9000,0,5,5"], "region.invalid");
    refuse(&["app", "shot", "--popout"], "popout.none");
    refuse(&["app", "map", "--move", "1,2,3"], "map.notOpen");
    refuse(&["app", "wait", "--shown", "Never shown", "--timeout", "0"], "timeout");
    refuse(&["app", "drag", "at:200,300", "--by", "0,99999"], "ui.offScreen");
    refuse(&["app", "shot", "--target", "Scoreboard"], "ui.ambiguous");
    let (_, roles) = cli(&root, &["app", "ui", "--role", "nosuch", "--session", "default"]);
    assert_eq!(roles["warnings"][0]["code"], "ui.roleUnknown", "{roles}");
    let twice = run(&["app", "widget", "1", "--menu", "settings"]);
    assert_eq!(twice["menu"], "settings", "{twice}");
    run(&["app", "widget", "1", "--menu", "close"]);
    run(&["app", "widget", "1", "--zoom", "1"]);
    run(&["app", "widget", "1", "--undo"]);
    run(&["app", "widget", "1", "--reset", "--values"]);
    let hovered = run(&["app", "hover", "Scoreboard", "--role", "group", "--within", "Scoreboard", "--no-settle"]);
    assert!(hovered["target"].is_object());
    run(&["app", "drag", "at:200,300", "--by", "0,5"]);
    run(&["app", "drag", "at:200,300", "--to", "at:201,301"]);
    run(&["app", "scroll", "at:200,300", "--by", "-1", "--dx", "1", "--unit", "point"]);
    run(&["app", "click", "at:5,5", "--double", "--button", "secondary"]);
    let resized = run(&["app", "resize", "800x600", "--scale", "1"]);
    assert_eq!(resized["size"], json!([800, 600]));
    let inline = run(&["app", "shot", "--inline", "--widget", "1"]);
    assert!(inline["png"].as_str().unwrap().starts_with("iVBOR"));
    run(&["app", "state", "--debug"]);
    run(&["app", "ui", "--depth", "2", "--match", "Map"]);
    run(&["app", "show", "map", "--timeout", "30"]);
    refuse(&["app", "wait", "--pictured", "--timeout", "3000"], "map.notOpen");
    refuse(&["app", "map", "--mode", "nosuch"], "map.notOpen");
    refuse(&["app", "click", "map:100,100"], "map.notOpen");
    let (_, empty) = cli(&root, &["app", "click", "at:600,560", "--session", "default"]);
    assert_eq!(empty["warnings"][0]["code"], "ui.nothingThere", "a map that isn't open takes no click: {empty}");
    refuse(&["app", "map", "--frame", "fleet:1"], "map.frameUnsupported");
}

#[test]
fn a_click_on_bare_text_and_a_title_two_widgets_share_are_refused() {
    let root = state_only("bare");
    let recording = root.recording();
    let run = |args: &[&str]| ok(&root, &[args, &["--session", "default"]].concat());
    run(&["app", "show", "settings:about"]);
    let nodes = run(&["app", "ui", "--limit", "0"])["nodes"].as_array().unwrap().clone();
    let edges = |node: &Value| -> Vec<f64> { node["box"].as_array().unwrap().iter().map(|edge| edge.as_f64().unwrap()).collect() };
    let bare = nodes.iter().find(|node| {
        let own = edges(node);
        let (x, y) = ((own[0] + own[2]) / 2.0, (own[1] + own[3]) / 2.0);
        !nodes.iter().filter(|other| other.get("actions").is_some()).any(|other| {
            let other = edges(other);
            (other[0] - 1.0..=other[2] + 1.0).contains(&x) && (other[1] - 1.0..=other[3] + 1.0).contains(&y)
        })
    }).expect("the About page has text that is not a control");
    refused(&root, &["app", "click", &format!("ref:{}", bare["ref"].as_str().unwrap()), "--session", "default"], "ui.notActionable");
    let own = edges(bare);
    let (_, by_point) = cli(&root, &["app", "click", &format!("at:{},{}", (own[0] + own[2]) / 2.0, (own[1] + own[3]) / 2.0), "--session", "default"]);
    assert_eq!((&by_point["ok"], &by_point["warnings"][0]["code"]), (&json!(true), &json!("ui.nothingThere")), "a point may be drawn without a control, so it is clicked and said: {by_point}");
    run(&["app", "open", recording.to_str().unwrap(), "--hour", "20"]);
    let page = run(&["app", "show", "page:overview"]);
    let (first, second) = (&page["page"]["widgets"][0], &page["page"]["widgets"][1]);
    let title = first["title"].as_str().unwrap();
    run(&["app", "widget", &second["n"].to_string(), "--title", title]);
    refused(&root, &["app", "widget", title, "--session", "default"], "widget.ambiguous");
    refused(&root, &["app", "shot", "--widget", title, "--session", "default"], "widget.ambiguous");
}

#[test]
fn typed_text_reaches_the_field_that_was_clicked() {
    let root = state_only("typed");
    let run = |args: &[&str]| ok(&root, &[args, &["--session", "default"]].concat());
    run(&["app", "show", "settings:key-bindings"]);
    let field = run(&["app", "ui", "--limit", "0"])["nodes"].as_array().unwrap().iter().find(|node| node["role"].as_str().is_some_and(|role| role.contains("input"))).cloned().expect("the key bindings page has a search field");
    run(&["app", "click", &format!("ref:{}", field["ref"].as_str().unwrap())]);
    run(&["app", "type", "zoom"]);
    let typed = run(&["app", "ui", "--limit", "0", "--match", "zoom"]);
    assert!(typed["nodes"].as_array().unwrap().iter().any(|node| node["role"] == field["role"] && node["value"] == "zoom"), "{typed}");
}

#[test]
fn a_session_that_dies_mid_command_says_so_and_the_next_default_says_it_is_new() {
    let root = state_only("died");
    let started = ok(&root, &["session", "start"]);
    let pid = u32::try_from(started["pid"].as_u64().unwrap()).unwrap();
    let waiting = root.command().args(["app", "wait", "--shown", "Never shown", "--timeout", "60", "--session", "default"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    busy(&root, "default");
    crash(pid).unwrap();
    let output = waiting.wait_with_output().unwrap();
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!((output.status.code(), reply["error"]["code"].as_str()), (Some(1), Some("session.ended")), "{reply}");
    assert!(reply["error"]["message"].as_str().unwrap().contains("app wait"), "it names what was running: {reply}");
    assert!(std::path::Path::new(reply["error"]["details"]["log"].as_str().unwrap()).is_file(), "the log it names is kept: {reply}");
    #[cfg(windows)]
    assert_eq!(reply["error"]["details"]["exitCode"], 1, "{reply}");
    let (_, fresh) = cli(&root, &["app", "state", "--fields", "recording"]);
    assert_eq!(fresh["warnings"][0]["code"], "session.restarted", "{fresh}");
}

#[test]
fn the_window_is_leased_to_one_agent_and_stop_ends_it() {
    use app_runtime::agent::window::{Agents, admit};
    let request = |name: &str, args: Value| app_agent::Request::new(registry::find(name).unwrap(), args.as_object().unwrap().clone());
    let mut agents = Agents::default();
    let click = request("app click", json!({ "target": "Play" }));
    let by = |name: &str| json!({ "agent": name });
    admit(&mut agents, &click, &by("one")).unwrap();
    assert_eq!(admit(&mut agents, &click, &by("two")).unwrap_err().code, "window.otherAgent");
    admit(&mut agents, &request("app state", json!({})), &by("two")).expect("reading needs no lease");
    agents.stop();
    assert_eq!(admit(&mut agents, &click, &by("one")).unwrap_err().code, "window.stoppedByUser");
    let root = state_only("no-window");
    let data = root.path.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let click = ["app", "click", "Play", "--session", "window", "--data", data.to_str().unwrap()];
    refused(&root, &click, "window.notOpen");
    let known = registry::find("app click").unwrap().known_errors();
    assert!(known.iter().any(|(code, ..)| *code == "window.userActive"));
    assert!(registry::find("app open").unwrap().arg("--launch".trim_start_matches('-')).is_some());
}

#[cfg(windows)]
#[test]
fn recorder_commands_report_what_the_tray_app_says_or_that_it_says_nothing() {
    use app_agent::channel::{Listener, endpoint, read_frame, write_frame};
    let root = state_only("tray");
    let Ok(mut tray) = Listener::bind(&endpoint("recorder", &[]).unwrap()) else {
        eprintln!("BattlePlan Recorder is running for this user, so its pipe can't be stood in for.");
        return;
    };
    let said = json!({
        "recorder": "running", "phase": "recording",
        "recording": { "state": "recording", "campaign": "c", "name": null, "first": { "hour": 1, "date": null }, "last": { "hour": 2, "date": null }, "spoolBytes": 10, "session": "s", "stopping": false },
        "waiting": [{ "campaign": "old", "state": "recovered", "first": null, "last": null, "spoolBytes": 5, "session": "s0", "folder": "f" }],
        "settings": { "recordEveryCampaign": null, "autoSave": null, "saveFolder": null, "unread": ["The recorder's settings could not be read: damaged"] },
    });
    let replied = move |command: &str| {
        let mut said = said.clone();
        match command {
            "record finish" => said["discarded"] = json!(false),
            "record settings" => said["campaigns"] = json!([{ "campaign": "old", "record": false, "nextLoad": "newFile" }]),
            _ => {}
        }
        said
    };
    let stand_in = std::thread::spawn(move || {
        for _ in 0..5 {
            let mut stream = tray.accept().unwrap();
            let request = read_frame(&mut stream).unwrap().unwrap();
            let command = request["command"].as_str().unwrap().to_owned();
            write_frame(&mut stream, &json!({ "schemaVersion": app_agent::SCHEMA_VERSION, "ok": true, "command": command, "result": replied(&command) })).unwrap();
        }
        drop(tray.accept().unwrap());
    });
    let status = ok(&root, &["record", "status"]);
    assert_eq!(status["waiting"][0]["campaign"], "old");
    let busy = root.command().args(["dev", "record", "--out", root.path.to_str().unwrap()]).output().unwrap();
    let busy: Value = serde_json::from_slice(&busy.stdout).unwrap();
    assert_eq!(busy["error"]["code"], "recorder.trayRecording", "{busy}");
    let started = ok(&root, &["record", "start", "--timeout", "5"]);
    assert_eq!(started["recording"]["state"], "recording", "one command, no question: {started}");
    let saved = ok(&root, &["record", "stop", "--waiting", "old"]);
    assert_eq!(saved["waiting"][0]["session"], "s0");
    let settings = ok(&root, &["record", "settings", "--set", "autoSave=on", "--campaign", "old=off,new-file"]);
    assert_eq!(settings["campaigns"][0]["record"], false);
    refused(&root, &["record", "status"], "recorder.unreachable");
    stand_in.join().unwrap();
    refused(&root, &["record", "stop", "--discard"], "recorder.notRunning");
    refused(&root, &["record", "settings"], "recorder.notRunning");
}

struct Client {
    child: Child,
    input: ChildStdin,
    lines: Receiver<String>,
}

impl Client {
    fn new(root: &Dir, more: &[&str]) -> Self {
        let mut command: Command = root.command();
        let mut child = command.arg("mcp").args(more).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let (input, output) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let (sent, lines) = mpsc::channel();
        std::thread::spawn(move || BufReader::new(output).lines().map_while(Result::ok).all(|line| sent.send(line).is_ok()));
        Client { child, input, lines }
    }

    fn raw(&mut self, bytes: &[u8]) {
        self.input.write_all(bytes).unwrap();
        self.input.write_all(b"\n").unwrap();
        self.input.flush().unwrap();
    }

    fn send(&mut self, message: &Value) {
        self.raw(message.to_string().as_bytes());
    }

    fn next(&self) -> Value {
        serde_json::from_str(&self.lines.recv_timeout(Duration::from_secs(60)).expect("the server answers")).unwrap()
    }

    fn ask(&mut self, id: u64, method: &str, params: Value) -> Value {
        let params = if params.get("_meta").is_some() { params } else { carried(&params) };
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let reply = self.next();
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    fn close(mut self) {
        drop(self.input);
        assert!(self.child.wait().unwrap().success());
    }
}

fn envelope(reply: &Value) -> Value {
    serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("no envelope: {reply}"))).unwrap()
}

pub(crate) fn carried(params: &Value) -> Value {
    let mut params = params.clone();
    params["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!("2026-07-28");
    params["_meta"]["io.modelcontextprotocol/clientCapabilities"] = json!({});
    params
}

#[test]
fn the_mcp_server_survives_malformed_input_and_says_what_was_wrong() {
    let root = state_only("mcp-input");
    let mut client = Client::new(&root, &[]);
    client.raw(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\",\"params\":{\"x\":\"\xff\xfe\"}}");
    assert_eq!(client.next()["error"]["code"], -32700);
    client.raw(b"{not json");
    assert_eq!(client.next()["error"]["code"], -32700);
    client.send(&json!([{ "jsonrpc": "2.0", "id": 5, "method": "tools/list" }]));
    assert_eq!(client.next()["error"]["code"], -32600, "a line holds one message");
    client.send(&json!({ "jsonrpc": "2.0", "id": null, "method": "tools/list" }));
    assert_eq!(client.next()["error"]["code"], -32600);
    client.send(&json!({ "jsonrpc": "2.0", "id": "stray", "result": {} }));
    let odd = client.ask(7, "tools/call", json!({ "name": "data_datasets", "arguments": [1] }));
    assert_eq!(odd["error"]["code"], -32602);
    let typo = client.ask(8, "tools/call", json!({ "name": "data_raed" }));
    assert!(typo["error"]["message"].as_str().unwrap().contains("data_read"), "{typo}");
    for gone in ["ping", "resources/list"] {
        assert_eq!(client.ask(9, gone, json!({}))["error"]["code"], -32601);
    }
    assert!(client.ask(10, "tools/list", json!({}))["result"]["tools"].is_array(), "the server is still there");
    client.close();
}

#[test]
fn every_mcp_tool_describes_every_argument_and_advises_in_its_own_words() {
    let root = state_only("mcp-words");
    let mut client = Client::new(&root, &["--groups", "schema,library,data,simulator,export,session,app,record,dev"]);
    let listed = client.ask(1, "tools/list", json!({}));
    for tool in listed["result"]["tools"].as_array().unwrap() {
        assert_eq!(tool["inputSchema"]["additionalProperties"], false, "{}", tool["name"]);
        for (name, property) in tool["inputSchema"]["properties"].as_object().unwrap() {
            let said = property["description"].as_str().unwrap_or_default();
            assert!(!said.is_empty() && !said.contains("--") && !said.contains("battleplan-cli"), "{}.{name}: {said:?}", tool["name"]);
        }
        let said = tool["description"].as_str().unwrap();
        assert!(!said.contains("--") && !said.contains("battleplan-cli"), "{}: {said:?}", tool["name"]);
    }
    let mut usual = Client::new(&root, &[]);
    let listed = usual.ask(1, "tools/list", json!({}));
    let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    assert!(names.len() <= 32 && !names.iter().any(|name| name.starts_with("session_") || *name == "app_resize"), "sessions look after themselves, so the usual list leaves them out: {names:?}");
    assert!(listed["result"].to_string().len() <= 34 * 1024, "the tool list keeps to its budget");
    let held_back = usual.ask(2, "tools/call", json!({ "name": "session_start" }));
    assert!(held_back["error"]["message"].as_str().unwrap().contains("--groups"), "a tool held back says how to add it: {held_back}");
    usual.close();
    let recording = root.recording();
    let mut at = 1;
    let mut call = |name: &str, arguments: Value| {
        at += 1;
        envelope(&client.ask(at, "tools/call", json!({ "name": name, "arguments": arguments })))
    };
    let missing = call("data_read", json!({ "recording": recording }));
    assert!(missing["error"]["hint"].as_str().unwrap().contains("\"dataset\":\"land.army\""), "{missing}");
    for reply in [
        call("render", json!({ "recording": recording, "target": "map", "hour": 1, "out": root.path.join("x.png") })),
        call("app_state", json!({ "session": "nosuch" })),
        call("data_describe", json!({ "dataset": "world.factorys" })),
        call("session_start", json!({ "id": "x", "scale": 0 })),
        call("data_read", json!({ "recording": recording, "dataset": "world.factories" })),
    ] {
        let error = format!("{} {}", reply["error"]["message"].as_str().unwrap(), reply["error"]["hint"].as_str().unwrap_or_default());
        assert!(!error.contains("--") && !error.contains("battleplan-cli"), "{error}");
    }
    let contract = call("schema", json!({ "command": ["data_read", "recording_info", "app wait"] }));
    let named: Vec<&str> = contract["result"]["commands"].as_array().unwrap().iter().map(|command| command["name"].as_str().unwrap()).collect();
    assert_eq!(named, ["data read", "recording info", "app wait"], "a tool is found by the name MCP gives it: {contract}");
    let whole = call("data_datasets", json!({ "match": "fuel" }));
    assert_eq!(whole["ok"], true);
    let whole_number = call("library_list", json!({ "folder": root.path, "limit": 5.0 }));
    assert_eq!(whole_number["ok"], true, "5.0 is a whole number in JSON: {whole_number}");
    client.close();
}

#[test]
fn every_request_carries_its_protocol_version_and_an_older_client_is_told_which_one_to_speak() {
    let root = state_only("mcp-version");
    let mut client = Client::new(&root, &[]);
    let found = client.ask(1, "server/discover", json!({}));
    assert_eq!(found["result"]["supportedVersions"], json!(["2026-07-28"]));
    assert!(found["result"]["instructions"].is_string() && found["result"]["capabilities"]["tools"].is_object());
    let listed = client.ask(2, "tools/list", json!({}));
    for reply in [&found, &listed] {
        assert_eq!(reply["result"]["resultType"], "complete");
        assert!(reply["result"]["ttlMs"].is_number() && reply["result"]["cacheScope"].is_string());
        assert_eq!(reply["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "battleplan");
    }
    let mut old = carried(&json!({}));
    old["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!("1900-01-01");
    let handshake = json!({ "protocolVersion": "1900-01-01", "capabilities": {}, "clientInfo": { "name": "old", "version": "0" }, "_meta": {} });
    for (id, method, params) in [(3, "tools/list", old), (4, "initialize", handshake)] {
        let refused = client.ask(id, method, params);
        assert_eq!((refused["error"]["code"].as_i64(), &refused["error"]["data"]), (Some(-32022), &json!({ "supported": ["2026-07-28"], "requested": "1900-01-01" })), "{refused}");
        assert!(refused["error"]["message"].as_str().unwrap().contains("2026-07-28"));
    }
    for (id, meta) in [(5, json!({})), (6, json!({ "io.modelcontextprotocol/protocolVersion": "2026-07-28" }))] {
        assert_eq!(client.ask(id, "tools/list", json!({ "_meta": meta }))["error"]["code"], -32602, "a request without its metadata is malformed");
    }
    client.close();
}

#[test]
fn a_tool_that_writes_a_file_just_writes_it() {
    let root = state_only("mcp-writes");
    let recording = root.recording();
    let mut client = Client::new(&root, &[]);
    let out = root.path.join("written.json");
    let export = json!({ "name": "data_export", "arguments": { "recording": recording, "dataset": "world.factories", "hour": 3, "out": out } });
    let first = client.ask(1, "tools/call", export.clone());
    assert_eq!((first["result"]["resultType"].as_str(), envelope(&first)["ok"].as_bool()), (Some("complete"), Some(true)), "one call, no question: {first}");
    assert!(out.is_file());
    assert_eq!(envelope(&client.ask(2, "tools/call", export))["error"]["code"], "path.exists");
    let listed = client.ask(3, "tools/list", json!({}));
    assert!(listed["result"]["tools"].as_array().unwrap().iter().all(|tool| tool["inputSchema"]["properties"].get("confirm").is_none()));
    client.close();
}

#[test]
fn a_cancelled_call_stops_and_is_not_answered_and_progress_comes_at_a_readable_rate() {
    let root = state_only("mcp-cancel");
    let recording = root.recording();
    ok(&root, &["session", "start"]);
    let mut client = Client::new(&root, &[]);
    client.send(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": carried(&json!({ "name": "app_wait", "arguments": { "shown": "Never shown", "timeout": 60, "session": "default" } })) }));
    busy(&root, "default");
    client.send(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 1 } }));
    client.send(&json!({ "jsonrpc": "2.0", "id": 2, "method": "server/discover", "params": carried(&json!({})) }));
    assert_eq!(client.next()["id"], 2, "a cancelled call is not answered");
    let (_, state) = cli(&root, &["app", "state", "--fields", "location", "--session", "default"]);
    assert_eq!(state["ok"], true, "the session is free again: {state}");
    client.send(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": carried(&json!({ "name": "data_read", "arguments": { "recording": recording, "dataset": "world.factories", "from": 0, "to": 47, "limit": 0 }, "_meta": { "progressToken": "t" } })) }));
    let mut notes = Vec::new();
    let reply = loop {
        let message = client.next();
        if message["id"] == 3 {
            break message;
        }
        notes.push(message);
    };
    assert_eq!(envelope(&reply)["result"]["readings"].as_array().unwrap().len(), 48);
    assert!(notes.iter().all(|note| note["params"]["progressToken"] == "t" && note["params"]["total"] == 48.0), "{notes:?}");
    let steps: Vec<f64> = notes.iter().map(|note| note["params"]["progress"].as_f64().unwrap()).collect();
    assert!(steps.is_sorted_by(|a, b| a < b), "progress only ever increases: {steps:?}");
    assert!(notes.len() < 24, "one note a tenth of a second at most, not one an hour read: {}", notes.len());
    client.close();
    let wait = app_agent::Request::new(registry::find("app wait").unwrap(), json!({ "shown": "Never shown", "timeout": 60 }).as_object().unwrap().clone());
    let pipe = app_agent::sessions::read(&root.path.join("agent/sessions/default")).unwrap().pipe;
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let reply = std::thread::scope(|scope| {
        let asked = scope.spawn(|| app_agent::channel::ask_cancellable(&pipe, &wait.wire(), Duration::from_secs(5), &|_| {}, &cancel));
        busy(&root, "default");
        cancel.store(true, std::sync::atomic::Ordering::Release);
        asked.join().unwrap().unwrap()
    });
    assert_eq!(reply["error"]["code"], "request.cancelled", "{reply}");
    declared(&reply);
}
