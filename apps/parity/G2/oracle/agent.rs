use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use app_agent::channel::{self, Listener};
use app_agent::envelope::{self, Reasons, State};
use app_agent::mcp::Executor;
use app_agent::registry::{self, Group};
use app_agent::request::{self, Asked, Request, Topic};
use app_agent::sessions::{self, Record, Standing};
use app_agent::{Class, Failure, Reply, Warning, validate};
use serde_json::{Map, Value, json};

const BUILD: &str = "1.2.3-nightly.4+20260101";

fn strings(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn ran(request: &Request) -> Value {
    json!({ "command": request.command.name, "args": request.args, "pretty": request.pretty, "progress": request.progress, "data": request.data, "wire": request.wire() })
}

fn asked(answer: Result<Asked, (Option<&'static registry::Command>, Failure)>) -> Value {
    match answer {
        Ok(Asked::Run(request)) => json!({ "run": ran(&request) }),
        Ok(Asked::Version) => json!("version"),
        Ok(Asked::Help { topic, json }) => {
            let topic = match topic {
                Topic::All => json!("all"),
                Topic::Group(word) => json!({ "group": word, "text": request::group_help(word) }),
                Topic::Command(command) => json!({ "command": command.name }),
            };
            json!({ "help": topic, "json": json })
        }
        Err((command, failure)) => json!({ "refused": failure.to_json(), "command": command.map(|command| command.name) }),
    }
}

fn answered(answer: Result<Request, Failure>) -> Value {
    match answer {
        Ok(request) => json!({ "run": ran(&request) }),
        Err(failure) => json!({ "refused": failure.to_json() }),
    }
}

fn case(asks: &Value) -> Value {
    let list = |key: &str| strings(&asks[key]);
    match text(asks, "do") {
        "parse" => asked(request::parse(list("argv").into_iter().map(Into::into), Path::new(text(asks, "cwd")))),
        "from_json" => match registry::find(text(asks, "command")) {
            Some(command) => answered(request::from_json(command, asks["args"].as_object().unwrap(), Path::new(text(asks, "cwd")))),
            None => Value::Null,
        },
        "from_wire" => answered(Request::from_wire(&asks["value"])),
        "getters" => {
            let request = Request::new(registry::find("app ui").unwrap(), asks["args"].as_object().cloned().unwrap());
            let keys: Vec<String> = request.args.keys().cloned().chain(["none".to_owned()]).collect();
            keys.iter().map(|key| json!([key, request.str(key), request.int(key), request.number(key), request.flag(key), request.list(key), request.pairs(key)])).collect()
        }
        "changes" => json!(registry::find(text(asks, "command")).unwrap().changes_the_app(asks["args"].as_object().unwrap())),
        "nearest" => {
            let among = list("among");
            json!(request::nearest(text(asks, "name"), among.iter().map(String::as_str)))
        }
        "distance" => json!(request::distance(text(asks, "a"), text(asks, "b"))),
        "camel" => json!(registry::camel(text(asks, "text"))),
        "size" => json!(request::size_of(text(asks, "text"), [asks["most"][0].as_u64().unwrap() as u32, asks["most"][1].as_u64().unwrap() as u32])),
        "words" => json!(request::words_of(text(asks, "text"))),
        "resolve" => match request::resolve_schema_names(&list("words")) {
            Ok(commands) => json!(commands.iter().map(|command| command.name).collect::<Vec<_>>()),
            Err(failure) => failure.to_json(),
        },
        "read" => match serde_json::from_str::<Value>(text(asks, "text")) {
            Ok(value) => json!({ "value": value, "text": value.to_string(), "integer": value.as_i64(), "natural": value.as_u64(), "number": value.as_f64() }),
            Err(error) => json!(error.to_string()),
        },
        "validate" => match validate::check(&asks["value"], &asks["schema"], &registry::defs()) {
            Ok(()) => Value::Null,
            Err(why) => json!(why),
        },
        "reply" => match Reply::from_envelope(&asks["value"]) {
            Some(reply) => json!({ "exit": reply.exit(), "envelope": reply.envelope(text(asks, "command")), "tool": app_agent::mcp::result(registry::find("app shot").unwrap(), reply) }),
            None => Value::Null,
        },
        "cell" => {
            let states = [State::Partial, State::AtLeast, State::NotRecorded, State::NotApplicable, State::Pending];
            let made: Vec<Value> = states.into_iter().flat_map(|state| [envelope::cell(state, Some(asks["value"].clone()), 3), envelope::cell(state, None, 4)]).collect();
            json!({ "made": made, "rank": envelope::rank(&asks["value"]), "state": envelope::state_of(&asks["value"]).map(State::name) })
        }
        "reasons" => {
            let mut reasons = Reasons::default();
            let empty = reasons.is_empty();
            let places: Vec<usize> = list("texts").iter().map(|text| reasons.index(text)).collect();
            json!([empty, places, reasons.is_empty(), reasons.into_json()])
        }
        "failure" => {
            let made = [Failure::usage("a", "b"), Failure::failed("a", "b").hint("c"), Failure::refused("a", "b").details(json!({ "z": 1, "a": null })), Failure::unavailable("a", "b"), Failure::busy("a", "b"), Failure::timeout("b"), Failure::internal("b")];
            json!({ "made": made.iter().map(|failure| json!([failure.to_json(), failure.class.exit(), failure.class.meaning(), Class::of(failure.class.name()) == Some(failure.class)])).collect::<Vec<_>>(), "read": Failure::from_json(&asks["value"]).map(|failure| failure.to_json()), "warned": Reply::ok(json!(1)).warn(Warning::new("w", "x")).envelope("dev x"), "large": channel::reply_too_large().to_json() })
        }
        "letter" => {
            let (mut runs, mut inside, mut count) = (Vec::new(), false, 0_u64);
            for sign in 0..0x11_0000_u32 {
                let is = char::from_u32(sign).is_some_and(char::is_alphanumeric);
                count += u64::from(is);
                if is != inside {
                    inside = is;
                    runs.push(sign);
                }
            }
            json!([count, runs])
        }
        "iso" => json!(sessions::iso(asks["seconds"].as_u64().unwrap())),
        "id" => json!(sessions::valid_id(text(asks, "text"))),
        "digest" => {
            let parts = list("parts");
            json!(channel::digest(&parts.iter().map(String::as_bytes).collect::<Vec<_>>()))
        }
        "record" => match serde_json::from_str::<Record>(text(asks, "text")) {
            Ok(record) => json!(serde_json::to_string_pretty(&record).unwrap()),
            Err(_) => Value::Null,
        },
        other => panic!("no case is called {other}"),
    }
}

pub fn cases(from: &str, to: &str) {
    let lines: Vec<String> = std::fs::read_to_string(from).unwrap().split_terminator('\n').map(|line| case(&serde_json::from_str(line).unwrap()).to_string()).collect();
    std::fs::write(to, lines.join("\n") + "\n").unwrap();
}

pub fn whole(to: &str) {
    let mut out = Vec::new();
    let mut say = |name: String, text: String| out.push(format!("== {name}\n{text}"));
    say("contract".into(), serde_json::to_string_pretty(&request::document(BUILD, &[])).unwrap());
    say("overview".into(), request::overview());
    say("version".into(), request::version(BUILD));
    for name in Group::NAMES {
        say(format!("group {name}"), request::group_help(name));
        say(format!("group json {name}"), request::group_document(BUILD, name).to_string());
        say(format!("tools {name}"), app_agent::mcp::tools(&[name.to_owned()]).to_string());
    }
    say("tools".into(), app_agent::mcp::tools(&[]).to_string());
    for command in registry::COMMANDS.iter() {
        say(format!("help {}", command.name), request::help(command));
        say(format!("entry {}", command.name), request::entry(command).to_string());
        let errors: Vec<String> = command.known_errors().iter().map(|(code, class, meaning)| format!("{code} {} {meaning}", class.name())).collect();
        say(format!("rest {}", command.name), format!("{:?} {} {} {} {}\n{}", command.runs, command.group.name(), command.group.title(), command.housekeeping(), command.actions.join(","), errors.join("\n")));
    }
    for table in crate::reach::TABLES {
        say(format!("reach {}", table.0), format!("{:?}", table.1));
    }
    std::fs::write(to, out.join("\n")).unwrap();
}

struct Echo;

impl Executor for Echo {
    fn execute(&self, request: Request, progress: &(dyn Fn(Value) + Sync), cancel: &Arc<AtomicBool>) -> Reply {
        let notes = request.int("limit").unwrap_or(0);
        for at in 0..notes {
            progress(json!({ "done": at + 1, "of": notes, "what": format!("step {at}") }));
            std::thread::sleep(Duration::from_millis(120));
        }
        match request.str("match") {
            Some("wait") => {
                while !cancel.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Reply::failed(Failure::failed("request.cancelled", "It was cancelled."))
            }
            Some("refuse") => Reply::failed(Failure::refused("path.exists", "Add --overwrite, or run `battleplan-cli data read x.battleplan land.army --hour 3 --desc`.").hint("Run `battleplan-cli data describe --help`, or give --show-hidden.")),
            Some("picture") => Reply::ok(json!({ "path": "a.png", "png": "aGVsbG8=" })).warn(Warning::new("a", "b")),
            _ => Reply::ok(request.wire()),
        }
    }

    fn stack_bytes(&self) -> usize {
        1 << 20
    }

    fn finish(&self) {
        eprintln!("finished");
    }
}

pub fn mcp(groups: Vec<String>) {
    app_agent::mcp::serve(groups, Arc::new(Echo), BUILD, Path::new(if cfg!(windows) { r"C:\work" } else { "/work" }), Some(PathBuf::from("data"))).unwrap();
}

pub fn serve(name: &str, connections: usize) {
    let mut listener = Listener::bind(name).unwrap();
    println!("bound again: {:?}", Listener::bind(name).err().map(|error| error.kind()));
    println!("ready");
    for _ in 0..connections {
        let mut stream = listener.accept().unwrap();
        while let Ok(Some(request)) = channel::read_frame(&mut stream) {
            println!("asked {request}");
            let ended = channel::relay(&mut stream, request, |call| {
                std::thread::spawn(move || {
                    let args = &call.request["args"];
                    for at in 0..args["notes"].as_u64().unwrap_or(0) {
                        call.progress(json!({ "done": at }));
                    }
                    if args["wait"] == true {
                        while !call.cancel.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    }
                    if args["silent"] == true {
                        return;
                    }
                    if let Some(large) = args["large"].as_u64() {
                        return call.finish(json!({ "command": "data read", "session": "s", "text": "x".repeat(large as usize) }));
                    }
                    call.finish(args["reply"].clone());
                });
            }, || json!("unavailable"));
            println!("relayed {}", ended.is_ok());
        }
    }
}

pub fn hosts(name: &str) {
    let mut listener = Listener::bind(name).unwrap();
    println!("ready");
    let (asks, asked) = std::sync::mpsc::channel::<Option<channel::Call>>();
    std::thread::spawn(move || {
        while let Ok(stream) = listener.accept() {
            let asks = asks.clone();
            std::thread::spawn(move || hosted(stream, &asks));
        }
    });
    let mut held = Vec::new();
    while let Ok(Some(call)) = asked.recv() {
        let args = &call.request["args"];
        if let Some(large) = args["large"].as_u64() {
            call.finish(json!("x".repeat(large as usize)));
        } else if args["hold"] == true {
            held.push(call);
        } else {
            call.finish(args["reply"].clone());
        }
    }
}

fn hosted(mut stream: channel::Stream, asks: &std::sync::mpsc::Sender<Option<channel::Call>>) {
    while let Ok(Some(frame)) = channel::read_frame(&mut stream) {
        if frame["control"] == "stop" {
            let _ = channel::write_frame(&mut stream, &json!({ "stopping": true }));
            let _ = asks.send(None);
            return;
        }
        if channel::relay(&mut stream, frame, |call| drop(asks.send(Some(call))), || json!("unavailable")).is_err() {
            return;
        }
    }
}

pub fn ask(name: &str, from: &str) {
    for line in std::fs::read_to_string(from).unwrap().lines() {
        let step: Value = serde_json::from_str(line).unwrap();
        let answer = if step["cancel"].is_null() {
            channel::ask(name, &step["request"], Duration::from_secs(10))
        } else {
            let cancel = AtomicBool::new(step["cancel"] == "before");
            std::thread::scope(|scope| {
                if let Some(after) = step["cancel"].as_u64() {
                    let cancel = &cancel;
                    scope.spawn(move || {
                        std::thread::sleep(Duration::from_millis(after));
                        cancel.store(true, Ordering::Release);
                    });
                }
                channel::ask_cancellable(name, &step["request"], Duration::from_secs(10), &|note| println!("note {note}"), &cancel)
            })
        };
        match answer {
            Ok(answer) => {
                let text = answer.to_string();
                println!("answer {} {}", text.len(), text.chars().take(600).collect::<String>());
            }
            Err(error) => println!("no answer: {:?}", error.kind()),
        }
    }
}

pub fn pipe(folder: &str, id: &str, process: &str) {
    let name = if process.is_empty() {
        sessions::pipe_name(Path::new(folder), id).map_err(|failure| failure.message)
    } else {
        channel::endpoint("agent", &[folder.as_bytes(), id.as_bytes(), #[cfg(windows)] &process.parse::<u32>().unwrap().to_le_bytes()])
    };
    println!("{}", name.unwrap_or_else(|why| why));
}

pub fn endpoint(kind: &str, parts: &[String]) {
    println!("{}", channel::endpoint(kind, &parts.iter().map(String::as_bytes).collect::<Vec<_>>()).unwrap());
}

fn stood(standing: Standing) -> String {
    match standing {
        Standing::Live(record) => format!("live {} {}", record.id, record.run),
        Standing::Starting => "starting".into(),
        Standing::Gone(record) => format!("gone {:?}", record.map(|record| record.run)),
    }
}

fn tree(folder: &Path, below: &str, out: &mut Vec<String>) {
    let mut names: Vec<String> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.file_name().into_string().unwrap()).collect();
    names.sort();
    for name in names {
        let path = folder.join(&name);
        out.push(format!("{below}{name}"));
        if path.is_dir() {
            tree(&path, &format!("{below}{name}/"), out);
        }
    }
}

pub fn folders(agent: &str, steps: &[String]) {
    let agent = Path::new(agent);
    let mut held = std::collections::BTreeMap::new();
    let record = |id: &str, run: u64| -> Record {
        serde_json::from_value(json!({ "id": id, "pid": 7, "pipe": "p", "build": "b", "schemaVersion": 3, "started": "s", "idleMinutes": 15, "keep": false, "run": run, "size": [1, 2], "scale": 1.5, "gpu": null })).unwrap()
    };
    for step in steps {
        let words: Vec<&str> = step.split(' ').collect();
        let id = words.get(1).copied().unwrap_or("");
        let folder = sessions::folder(agent, id);
        let run = || words[2].parse::<u64>().unwrap();
        let said = match words[0] {
            "hold" => match sessions::hold(&folder) {
                Ok(Some(hold)) => {
                    held.insert(id.to_owned(), hold);
                    "held".to_owned()
                }
                Ok(None) => "busy".to_owned(),
                Err(error) => format!("{:?}", error.kind()),
            },
            "prepare" => format!("{:?}", held[id].prepare().map_err(|error| error.kind())),
            "write" => format!("{:?}", sessions::write(&folder, &record(id, run())).map_err(|error| error.kind())),
            "file" => format!("{:?}", std::fs::write(sessions::run_folder(&folder, run()).join("file.txt"), "x").map_err(|error| error.kind())),
            "discard" => format!("{:?}", held.remove(id).unwrap().discard_run(run()).map_err(|error| error.kind())),
            "remove" => format!("{:?}", held.remove(id).unwrap().remove().map_err(|error| error.kind())),
            "drop" => format!("{}", held.remove(id).is_some()),
            "standing" => stood(sessions::standing(&folder)),
            "list" => sessions::list(agent).into_iter().map(|(id, standing)| format!("{id}: {}", stood(standing))).collect::<Vec<_>>().join("; "),
            "tree" => {
                let mut out = Vec::new();
                tree(agent, "", &mut out);
                out.join(" ")
            }
            "say" => id.to_owned(),
            "wait" => {
                let mut line = String::new();
                std::io::stdin().read_line(&mut line).unwrap();
                "went on".to_owned()
            }
            other => panic!("no step is called {other}"),
        };
        println!("{step}: {said}");
    }
}

pub fn place() {
    println!("{}", match sessions::agent_dir() {
        Ok(folder) => folder.display().to_string(),
        Err(failure) => failure.to_json().to_string(),
    });
    println!("{}", sessions::agent_name());
    println!("{}", sessions::shared_cache(Path::new("a")).display());
}

#[allow(dead_code)]
fn unused(_: Map<String, Value>) {}
