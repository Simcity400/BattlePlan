use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Map, Value, json};

use crate::envelope::{Failure, Reply};
use crate::registry::{self, Command, Effect};
use crate::request::{self, Request};

pub const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
pub const BUDGET_BYTES: usize = 28 * 1024;
pub const INSTRUCTIONS: &str = "BattlePlan reads campaign recordings, renders and exports them, drives the app (headless sessions or the user's window) and records through the tray app. Every tool replies with the battleplan-cli JSON envelope. Values that weren't recorded are objects naming why, never 0.
Arguments many tools share: confirm (true only after the user agreed to the tool's effect: writing a file, recording, or changing the user's window); session (window, or a headless session id; app tools default to the window when open, else the session default); recording (a .battleplan path); hour, from, to (a game hour or date YEAR.MONTH.DAY[.HOUR]); branch and join (history numbers and CHILD:PARENT runs from recording_branches); limit and after (page size, 0 = all, and the next cursor of a cut reply); target (an exact accessible name, ref:eN from app_ui, at:X,Y or map:X,Z), narrowed by role and within; timeout, noSettle, state, ui, shot (how long a change may take to be pictured, reply at once, and add the state, UI tree or a screenshot to the reply).
`schema` gives any tool's full contract.";

const SHARED: [&str; 18] = ["confirm", "session", "recording", "hour", "from", "to", "branch", "join", "limit", "after", "target", "role", "within", "timeout", "noSettle", "state", "ui", "shot"];

fn effect(command: &Command) -> &'static str {
    match command.effect {
        Effect::Read => "Read-only.",
        Effect::WritesFile => "Writes the out file; needs confirm, so ask the user first.",
        Effect::Records => "Records the game; needs confirm, so ask the user first.",
        Effect::Sessions => "Starts or stops headless sessions.",
        Effect::DrivesApp if command.actions.is_empty() => "Changes the app; on the user's window it needs confirm, so ask first.",
        Effect::DrivesApp => "Changes the app when an action is given; on the user's window that needs confirm, so ask first.",
    }
}

fn input_schema(command: &Command) -> Value {
    let mut schema = request::args_schema(command);
    if let Some(object) = schema.as_object_mut() {
        object.remove("additionalProperties");
        if object.get("required").and_then(Value::as_array).is_some_and(Vec::is_empty) {
            object.remove("required");
        }
        if let Some(properties) = object.get_mut("properties").and_then(Value::as_object_mut) {
            for (name, property) in properties.iter_mut() {
                if SHARED.contains(&name.as_str())
                    && let Some(property) = property.as_object_mut()
                {
                    property.remove("description");
                }
            }
        }
    }
    schema
}

pub trait Executor: Send + Sync {
    fn execute(&self, request: Request, progress: &(dyn Fn(Value) + Sync), cancel: &Arc<AtomicBool>) -> Reply;
    fn finish(&self);
}

pub fn offered(groups: &[String]) -> Vec<&'static Command> {
    registry::shown().filter(|command| if groups.is_empty() { command.group != registry::Group::Dev } else { groups.iter().any(|group| group == command.group.name()) }).collect()
}

pub fn tool(command: &Command) -> Value {
    let read = command.effect == Effect::Read;
    let destructive = matches!(command.effect, Effect::WritesFile) || command.name == "record stop";
    json!({
        "name": command.tool(),
        "description": format!("{} {}", command.summary, effect(command)),
        "inputSchema": input_schema(command),
        "annotations": { "title": command.name, "readOnlyHint": read, "destructiveHint": destructive, "idempotentHint": read, "openWorldHint": false },
    })
}

pub fn tools(groups: &[String]) -> Value {
    json!({ "tools": offered(groups).into_iter().map(tool).collect::<Vec<_>>() })
}

pub fn result(command: &Command, reply: &Reply) -> Value {
    let mut envelope = reply.envelope(command.name);
    let mut content = Vec::new();
    if let Some(png) = envelope.get_mut("result").and_then(|result| result.as_object_mut()).and_then(|result| result.remove("png")) {
        content.push(json!({ "type": "image", "data": png, "mimeType": "image/png" }));
    }
    content.insert(0, json!({ "type": "text", "text": envelope.to_string() }));
    json!({ "content": content, "isError": reply.result.is_err() })
}

struct Out<W>(Mutex<W>);

impl<W: Write> Out<W> {
    fn send(&self, message: &Value) {
        let mut out = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = writeln!(out, "{message}");
        let _ = out.flush();
    }
}

fn reply(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

pub fn initialize(params: &Value, build: &str) -> Value {
    let asked = params["protocolVersion"].as_str().unwrap_or(PROTOCOLS[0]);
    let version = PROTOCOLS.iter().find(|known| **known == asked).copied().unwrap_or(PROTOCOLS[0]);
    json!({ "protocolVersion": version, "capabilities": { "tools": { "listChanged": false } }, "serverInfo": { "name": "battleplan", "version": build }, "instructions": INSTRUCTIONS })
}

pub fn call(params: &Value, groups: &[String], cwd: &Path) -> Result<(&'static Command, Request), Value> {
    let name = params["name"].as_str().unwrap_or_default();
    let command = offered(groups).into_iter().find(|command| command.tool() == name).ok_or_else(|| json!({ "code": -32602, "message": format!("No tool is named {name}.") }))?;
    let arguments = params["arguments"].as_object().cloned().unwrap_or_default();
    request::from_json(command, &arguments, cwd).map(|request| (command, request)).map_err(|failure| json!({ "failure": failure.to_json(), "command": command.name }))
}

pub fn serve(groups: Vec<String>, executor: Arc<dyn Executor>, build: &str, cwd: PathBuf) -> io::Result<()> {
    serve_io(io::stdin().lock(), io::stdout(), groups, executor, build, cwd)
}

fn serve_io(input: impl BufRead, output: impl Write + Send + 'static, groups: Vec<String>, executor: Arc<dyn Executor>, build: &str, cwd: PathBuf) -> io::Result<()> {
    struct Worker {
        id: Value,
        cancel: Arc<AtomicBool>,
        handle: std::thread::JoinHandle<()>,
    }

    let out = Arc::new(Out(Mutex::new(output)));
    let mut status = Ok(());
    let mut workers = Vec::new();
    for line in input.lines() {
        let line = match line {
            Ok(line) => line,
            Err(error) => {
                status = Err(error);
                break;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            out.send(&error(&Value::Null, -32700, "The message isn't JSON."));
            continue;
        };
        let id = message.get("id").cloned();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        match (message["method"].as_str().unwrap_or_default(), id) {
            ("initialize", Some(id)) => out.send(&reply(&id, initialize(&params, build))),
            ("ping", Some(id)) => out.send(&reply(&id, json!({}))),
            ("tools/list", Some(id)) => out.send(&reply(&id, tools(&groups))),
            ("tools/call", Some(id)) => match call(&params, &groups, &cwd) {
                Err(protocol) if protocol.get("code").is_some() => out.send(&error(&id, protocol["code"].as_i64().unwrap_or(-32602), protocol["message"].as_str().unwrap_or_default())),
                Err(refused) => {
                    let command = registry::find(refused["command"].as_str().unwrap_or_default()).expect("a named command");
                    let failure = Failure::from_json(&refused["failure"]).unwrap_or_else(|| Failure::internal("unreadable refusal"));
                    out.send(&reply(&id, result(command, &Reply::failed(failure))));
                }
                Ok((command, request)) => {
                    let cancel = Arc::new(AtomicBool::new(false));
                    let (out, executor) = (Arc::clone(&out), Arc::clone(&executor));
                    let (request_id, cancelled) = (id.clone(), Arc::clone(&cancel));
                    let token = params["_meta"]["progressToken"].clone();
                    let handle = std::thread::spawn(move || {
                        let progress = |value: Value| {
                            if !token.is_null() {
                                let mut note = Map::new();
                                note.insert("progressToken".into(), token.clone());
                                note.insert("progress".into(), value.get("done").or(value.get("progress")).cloned().unwrap_or(json!(0)));
                                if let Some(total) = value.get("of") {
                                    note.insert("total".into(), total.clone());
                                }
                                if let Some(what) = value.get("what") {
                                    note.insert("message".into(), what.clone());
                                }
                                out.send(&json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": note }));
                            }
                        };
                        let done = executor.execute(request, &progress, &cancelled);
                        out.send(&reply(&request_id, result(command, &done)));
                    });
                    workers.push(Worker { id, cancel, handle });
                }
            },
            ("notifications/cancelled", None) => {
                for worker in workers.iter().filter(|worker| worker.id == params["requestId"]) {
                    worker.cancel.store(true, Ordering::Release);
                }
            }
            (_, None) => {}
            (method, Some(id)) => out.send(&error(&id, -32601, &format!("BattlePlan's MCP server has no method {method}."))),
        }
        workers.retain(|worker| !worker.handle.is_finished());
    }
    for worker in &workers {
        worker.cancel.store(true, Ordering::Release);
    }
    for worker in workers {
        let _ = worker.handle.join();
    }
    executor.finish();
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::Warning;

    #[test]
    fn a_closed_or_broken_input_cancels_tools_before_stopping_their_sessions() {
        use std::sync::mpsc;
        use std::time::Duration;

        #[derive(Default)]
        struct Waiting {
            cancelled: AtomicBool,
            finished: AtomicBool,
            abort: AtomicBool,
        }

        impl Executor for Waiting {
            fn execute(&self, _: Request, _: &(dyn Fn(Value) + Sync), cancel: &Arc<AtomicBool>) -> Reply {
                while !cancel.load(Ordering::Acquire) && !self.abort.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
                self.cancelled.store(cancel.load(Ordering::Acquire), Ordering::Release);
                Reply::ok(json!({}))
            }

            fn finish(&self) {
                self.finished.store(self.cancelled.load(Ordering::Acquire), Ordering::Release);
            }
        }

        for broken in [false, true] {
            let request = json!({ "id": 1, "method": "tools/call", "params": { "name": "app_wait", "arguments": { "seconds": 1 } } });
            let mut input = serde_json::to_vec(&request).unwrap();
            input.push(b'\n');
            if broken {
                input.push(0xff);
            }
            let executor = Arc::new(Waiting::default());
            let server = executor.clone();
            let (done, exit) = mpsc::channel();
            let handle = std::thread::spawn(move || {
                let result = serve_io(&input[..], io::sink(), Vec::new(), server, "test", PathBuf::new());
                let _ = done.send(result);
            });
            let result = exit.recv_timeout(Duration::from_secs(5));
            executor.abort.store(true, Ordering::Release);
            handle.join().unwrap();
            let result = result.expect("server must cancel the in-flight tool on disconnect");
            assert_eq!(result.is_err(), broken);
            assert!(executor.finished.load(Ordering::Acquire), "finish follows cancellation and worker exit, broken={broken}");
        }
    }

    #[test]
    fn every_shown_command_is_one_tool_within_the_budget() {
        let all = tools(&[]);
        let listed: Vec<&str> = all["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
        let commands: Vec<String> = registry::shown().filter(|command| !command.unstable()).map(Command::tool).collect();
        assert_eq!(listed, commands, "one tool per command, named by its words; developer tools only when asked");
        let dev = tools(&["dev".into()]);
        let dev = dev["tools"].as_array().unwrap();
        assert!(!dev.is_empty() && dev.iter().all(|tool| tool["name"].as_str().unwrap().starts_with("dev_")), "--groups dev offers the developer tools");
        assert!(!listed.contains(&"mcp"), "mcp itself is not a tool");
        let bytes = all.to_string().len();
        assert!(bytes <= BUDGET_BYTES, "tools/list is {bytes} bytes; the budget is {BUDGET_BYTES}");
        for tool in all["tools"].as_array().unwrap() {
            let command = registry::COMMANDS.iter().find(|command| command.tool() == tool["name"]).unwrap();
            assert_eq!(tool["annotations"]["readOnlyHint"], json!(command.effect == Effect::Read), "{}", command.name);
            assert_eq!(tool["inputSchema"]["properties"].get("confirm").is_some(), command.confirm != registry::Confirm::Never, "{} offers confirm exactly when it can need it", command.name);
        }
        let data_only = tools(&["data".into(), "schema".into()]);
        assert!(data_only["tools"].as_array().unwrap().iter().all(|tool| tool["name"].as_str().unwrap().starts_with("data_") || tool["name"] == "schema"));
    }

    #[test]
    fn a_result_is_the_cli_envelope_and_an_inline_png_becomes_an_image() {
        let shot = registry::find("app shot").unwrap();
        let reply = Reply::ok(json!({ "path": "a.png", "png": "iVBOR" })).warn(Warning::new("gpu.software", "slow"));
        let out = result(shot, &reply);
        assert_eq!(out["isError"], json!(false));
        assert_eq!(out["content"][1], json!({ "type": "image", "data": "iVBOR", "mimeType": "image/png" }));
        let text: Value = serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(text["result"], json!({ "path": "a.png" }), "the base64 leaves the text");
        let failed = result(shot, &Reply::failed(Failure::usage("ui.notFound", "No node.")));
        assert_eq!(failed["isError"], json!(true));
    }

    #[test]
    fn a_tool_call_builds_the_command_request_or_names_its_refusal() {
        let (command, request) = call(&json!({ "name": "data_read", "arguments": { "recording": "/r/a.battleplan", "dataset": "world.countries", "hour": 1200 } }), &[], Path::new("/")).unwrap();
        assert_eq!((command.name, request.str("hour")), ("data read", Some("1200")));
        let refused = call(&json!({ "name": "data_read", "arguments": { "dataset": "x" } }), &[], Path::new("/")).unwrap_err();
        assert_eq!(refused["failure"]["code"], json!("args.missing"));
        let unknown = call(&json!({ "name": "nope" }), &[], Path::new("/")).unwrap_err();
        assert_eq!(unknown["code"], json!(-32602));
        assert_eq!(initialize(&json!({ "protocolVersion": "2024-11-05" }), "b")["protocolVersion"], json!("2024-11-05"));
    }
}
