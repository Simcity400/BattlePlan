use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::envelope::{Failure, Reply};
use crate::registry::{self, Command, Effect, Kind};
use crate::request::{self, Request};

pub const STATELESS: &str = "2026-07-28";
pub const PROTOCOLS: [&str; 5] = [STATELESS, "2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
pub const INSTRUCTIONS: &str = "BattlePlan reads campaign recordings, renders and exports them, drives the app (headless sessions or the user's window) and records through the tray app. Every tool replies with one JSON envelope: result, or error with a code, a class and usually a hint.
Values that weren't recorded are objects naming why, never 0. A time is a game hour or a date YEAR.MONTH.DAY[.HOUR].
Writing a file, recording, or changing the user's window needs the user's yes. Leave confirm out and BattlePlan asks them itself where the client can; pass confirm: true only when they have already agreed.
Start with library_list, recording_info and data_datasets. `schema` gives any tool's full contract: its reply, errors and notes.";

const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER: &str = "io.modelcontextprotocol/serverInfo";
const CONSENT: &str = "confirm";
const NOTE_EVERY: Duration = Duration::from_millis(100);
const LIST_KEPT_MS: u64 = 3_600_000;

const BRIEF: [(&str, &str); 19] = [
    ("confirm", "true once the user agreed; left out, they are asked"),
    ("overwrite", "replace out if it exists"),
    ("session", "window, or a headless session id"),
    ("recording", "path of a .battleplan recording"),
    ("hour", "game hour or date"),
    ("from", "first game hour or date"),
    ("to", "last game hour or date"),
    ("branch", "history number from recording_branches"),
    ("join", "CHILD:PARENT runs from recording_branches"),
    ("limit", "page size; 0 = all"),
    ("after", "next cursor of a cut reply"),
    ("target", "exact accessible name, ref:eN, at:X,Y or map:X,Z"),
    ("role", "only nodes of this role"),
    ("within", "only inside the node with this name"),
    ("timeout", "seconds to wait"),
    ("noSettle", "reply at once"),
    ("state", "add the app's state"),
    ("ui", "add the UI nodes"),
    ("shot", "add a screenshot path"),
];

fn effect(command: &Command) -> &'static str {
    match command.effect {
        Effect::Read => "Read-only.",
        Effect::WritesFile => "Writes --out once the user agrees.",
        Effect::Records => "Records the game once the user agrees.",
        Effect::Sessions => "Starts or stops headless sessions.",
        Effect::DrivesApp if command.actions.is_empty() => "Changes the app; the user's window only once they agree.",
        Effect::DrivesApp => "Changes the app when an action is given; the user's window only once they agree.",
    }
}

fn input_schema(command: &Command) -> Value {
    let mut schema = request::args_schema(command);
    if schema["required"].as_array().is_some_and(Vec::is_empty)
        && let Some(object) = schema.as_object_mut()
    {
        object.remove("required");
    }
    if let Some(properties) = schema["properties"].as_object_mut() {
        for (name, property) in properties.iter_mut() {
            let own = match command.name {
                "render" | "export" | "app shot" => name == "target",
                "app drag" => name == "to",
                name => name == "dev widgets",
            };
            if let Some((_, brief)) = BRIEF.iter().find(|(brief, _)| !own && brief == name) {
                property["description"] = json!(brief);
            } else if let Some(help) = property["description"].as_str() {
                property["description"] = json!(in_tool_words(help));
            }
        }
        if command.name == "session start" {
            properties.insert("data".into(), json!({ "type": "string", "description": "the BattlePlan data folder fromProfile copies (default the user's own)" }));
        }
    }
    schema
}

fn in_tool_words(text: &str) -> String {
    let pieces: Vec<&str> = text.split('`').collect();
    if pieces.len() % 2 == 0 {
        return flags_as_arguments(text);
    }
    pieces.iter().enumerate().map(|(at, piece)| if at % 2 == 1 { call_in_tool_words(piece) } else { flags_as_arguments(piece) }).collect()
}

fn call_in_tool_words(code: &str) -> String {
    let line = code.strip_prefix("battleplan-cli ").unwrap_or(code);
    let words = request::words_of(line);
    let named = registry::COMMANDS.iter().filter(|command| words.len() >= command.words().len() && command.words().iter().zip(&words).all(|(part, word)| part == word)).max_by_key(|command| command.words().len());
    let Some(command) = named else {
        return if line == "--help" || line == "dev --help" { "tools/list".into() } else { format!("`{}`", flags_as_arguments(line)) };
    };
    let mut rest = words[command.words().len()..].iter().peekable();
    if rest.peek().is_some_and(|word| word.as_str() == "--help") {
        return format!("`schema` with command: [\"{}\"]", command.name);
    }
    let mut positional = command.args.iter().filter(|arg| arg.positional);
    let mut given = Vec::new();
    while let Some(word) = rest.next() {
        let Some(flag) = word.strip_prefix("--") else {
            given.push(positional.next().map_or_else(|| word.clone(), |arg| format!("{}: {word}", arg.key())));
            continue;
        };
        match command.arg(flag) {
            Some(arg) if arg.kind == Kind::Switch => given.push(format!("{}: true", arg.key())),
            Some(arg) => given.push(format!("{}: {}", arg.key(), rest.next().map_or("…", String::as_str))),
            None => given.push(registry::camel(flag)),
        }
    }
    if given.is_empty() { format!("`{}`", command.tool()) } else { format!("`{}` with {}", command.tool(), given.join(", ")) }
}

fn flags_as_arguments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("--") {
        let (before, flagged) = (&rest[..at], &rest[at + 2..]);
        let name: String = flagged.chars().take_while(|c| c.is_ascii_lowercase() || *c == '-').collect();
        out.push_str(before);
        if name.is_empty() || before.ends_with(|c: char| c.is_alphanumeric() || c == '-') {
            out.push_str("--");
            rest = flagged;
            continue;
        }
        out.push_str(&registry::camel(name.trim_end_matches('-')));
        rest = &flagged[name.trim_end_matches('-').len()..];
        if before.ends_with("add ") && registry::COMMANDS.iter().filter_map(|command| command.arg(&name)).any(|arg| arg.kind == Kind::Switch) {
            out.push_str(": true");
        }
    }
    out.push_str(rest);
    out
}

pub trait Executor: Send + Sync {
    fn execute(&self, request: Request, progress: &(dyn Fn(Value) + Sync), cancel: &Arc<AtomicBool>) -> Reply;
    fn stack_bytes(&self) -> usize;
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
        "description": in_tool_words(&format!("{} {}", command.summary, effect(command))),
        "inputSchema": input_schema(command),
        "annotations": { "title": command.name, "readOnlyHint": read, "destructiveHint": destructive, "idempotentHint": read, "openWorldHint": false },
    })
}

pub fn tools(groups: &[String]) -> Value {
    json!({ "tools": offered(groups).into_iter().map(tool).collect::<Vec<_>>() })
}

pub fn result(command: &Command, reply: Reply) -> Value {
    let failed = reply.result.is_err();
    let mut envelope = reply.into_envelope(command.name);
    for field in ["message", "hint"] {
        if let Some(text) = envelope["error"][field].as_str() {
            envelope["error"][field] = json!(in_tool_words(text));
        }
    }
    let png = envelope.get_mut("result").and_then(Value::as_object_mut).and_then(|result| result.remove("png"));
    let mut content = vec![json!({ "type": "text", "text": envelope.to_string() })];
    if let Some(png) = png {
        content.push(json!({ "type": "image", "data": png, "mimeType": "image/png" }));
    }
    json!({ "content": content, "isError": failed })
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

struct Batch {
    left: usize,
    replies: Vec<Value>,
}

struct Back<W> {
    out: Arc<Out<W>>,
    batch: Option<Arc<Mutex<Batch>>>,
}

impl<W> Clone for Back<W> {
    fn clone(&self) -> Self {
        Back { out: Arc::clone(&self.out), batch: self.batch.clone() }
    }
}

impl<W: Write> Back<W> {
    fn done(&self, reply: Option<Value>) {
        let Some(batch) = &self.batch else {
            if let Some(reply) = reply {
                self.out.send(&reply);
            }
            return;
        };
        let mut batch = batch.lock().unwrap_or_else(PoisonError::into_inner);
        batch.left -= 1;
        batch.replies.extend(reply);
        if batch.left == 0 && !batch.replies.is_empty() {
            self.out.send(&Value::Array(std::mem::take(&mut batch.replies)));
        }
    }
}

#[derive(Clone, Copy)]
struct Caller {
    stateless: bool,
    asks: bool,
}

fn can_ask(capabilities: &Value) -> bool {
    capabilities["elicitation"].as_object().is_some_and(|modes| modes.is_empty() || modes.contains_key("form"))
}

fn question(asked: &str) -> Value {
    json!({ "mode": "form", "message": asked, "requestedSchema": { "type": "object", "properties": {} } })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Yes,
    No,
    Dismissed,
}

impl Answer {
    fn of(result: &Value) -> Self {
        match result["action"].as_str() {
            Some("accept") => Answer::Yes,
            Some("decline") => Answer::No,
            _ => Answer::Dismissed,
        }
    }
}

fn declined() -> Reply {
    Reply::failed(Failure::refused("confirm.declined", "The user was asked and said no.").hint("Don't ask again unless they bring it up."))
}

struct Server<W> {
    out: Arc<Out<W>>,
    groups: Vec<String>,
    executor: Arc<dyn Executor>,
    build: String,
    cwd: PathBuf,
    data: Option<PathBuf>,
    asks: AtomicBool,
    questions: Mutex<HashMap<String, Sender<Value>>>,
    asked: AtomicU64,
    key: [u8; 32],
}

struct Worker {
    id: Value,
    cancel: Arc<AtomicBool>,
    handle: std::thread::JoinHandle<()>,
}

struct Call {
    command: &'static Command,
    request: Request,
    caller: Caller,
    token: Value,
    answers: Value,
    state: Value,
}

fn random_key() -> [u8; 32] {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let mut key = [0; 32];
    for part in key.chunks_mut(8) {
        part.copy_from_slice(&RandomState::new().build_hasher().finish().to_le_bytes());
    }
    key
}

impl<W: Write + Send + 'static> Server<W> {
    fn info(&self) -> Value {
        json!({ "name": "battleplan", "title": "BattlePlan", "version": self.build })
    }

    fn initialize(&self, params: &Value) -> Value {
        self.asks.store(can_ask(&params["capabilities"]), Ordering::Release);
        let legacy = &PROTOCOLS[1..];
        let version = legacy.iter().find(|known| Some(**known) == params["protocolVersion"].as_str()).copied().unwrap_or(legacy[0]);
        json!({ "protocolVersion": version, "capabilities": { "tools": { "listChanged": false } }, "serverInfo": self.info(), "instructions": INSTRUCTIONS })
    }

    fn caller(&self, id: &Value, params: &Value) -> Result<Caller, Value> {
        let meta = &params["_meta"];
        let Some(version) = meta.get(VERSION) else {
            return Ok(Caller { stateless: false, asks: self.asks.load(Ordering::Acquire) });
        };
        if version != STATELESS {
            let mut refused = error(id, -32022, "Unsupported protocol version");
            refused["error"]["data"] = json!({ "supported": PROTOCOLS, "requested": version });
            return Err(refused);
        }
        if !meta[CAPABILITIES].is_object() {
            return Err(error(id, -32602, &format!("_meta needs {CAPABILITIES}.")));
        }
        Ok(Caller { stateless: true, asks: can_ask(&meta[CAPABILITIES]) })
    }

    fn complete(&self, caller: Caller, mut result: Value) -> Value {
        if caller.stateless {
            if result.get("resultType").is_none() {
                result["resultType"] = json!("complete");
            }
            result["_meta"] = json!({ SERVER: self.info() });
        }
        result
    }

    fn kept(&self, caller: Caller, mut result: Value) -> Value {
        if caller.stateless {
            result["ttlMs"] = json!(LIST_KEPT_MS);
            result["cacheScope"] = json!("public");
        }
        self.complete(caller, result)
    }

    fn receive(self: &Arc<Self>, message: Value, back: &Back<W>, workers: &mut Vec<Worker>) {
        let id = message.get("id").cloned();
        let Some(method) = message["method"].as_str() else {
            if message.get("result").is_some() || message.get("error").is_some() {
                let waiting = id.as_ref().and_then(Value::as_str).and_then(|id| self.questions.lock().unwrap_or_else(PoisonError::into_inner).remove(id));
                if let Some(waiting) = waiting {
                    let _ = waiting.send(message["result"].clone());
                }
                return back.done(None);
            }
            return back.done(Some(error(&id.unwrap_or(Value::Null), -32600, "The message names no method.")));
        };
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let Some(id) = id else {
            if method == "notifications/cancelled" {
                for worker in workers.iter().filter(|worker| worker.id == params["requestId"]) {
                    worker.cancel.store(true, Ordering::Release);
                }
            }
            return back.done(None);
        };
        if !(id.is_string() || id.is_number()) {
            return back.done(Some(error(&Value::Null, -32600, "A request's id is a string or a number.")));
        }
        let caller = match self.caller(&id, &params) {
            Ok(caller) => caller,
            Err(refused) => return back.done(Some(refused)),
        };
        let answered = match method {
            "initialize" => reply(&id, self.initialize(&params)),
            "server/discover" => reply(&id, self.kept(Caller { stateless: true, ..caller }, json!({ "supportedVersions": PROTOCOLS, "capabilities": { "tools": {} }, "instructions": INSTRUCTIONS }))),
            "ping" => reply(&id, self.complete(caller, json!({}))),
            "tools/list" => reply(&id, self.kept(caller, tools(&self.groups))),
            "tools/call" => match self.call(&params, caller) {
                Ok(call) => return self.start(id, call, back, workers),
                Err(Refused::Protocol(message)) => error(&id, -32602, &message),
                Err(Refused::Command(command, failure)) => reply(&id, self.complete(caller, result(command, Reply::failed(failure)))),
            },
            method => error(&id, -32601, &format!("BattlePlan's MCP server has no method {method}.")),
        };
        back.done(Some(answered));
    }

    fn call(&self, params: &Value, caller: Caller) -> Result<Call, Refused> {
        let name = params["name"].as_str().unwrap_or_default();
        let offered = offered(&self.groups);
        let Some(command) = offered.iter().copied().find(|command| command.tool() == name) else {
            let names: Vec<String> = offered.iter().map(|command| command.tool()).collect();
            let nearest = request::nearest(name, names.iter().map(String::as_str));
            return Err(Refused::Protocol(format!("No tool is named {name:?}. {}", request::suggest(&nearest, "", "tools/list lists them."))));
        };
        let arguments = match params.get("arguments") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(arguments)) => arguments.clone(),
            Some(_) => return Err(Refused::Protocol("arguments must be an object.".into())),
        };
        let mut request = request::from_json(command, &arguments, &self.cwd).map_err(|failure| {
            let failure = if failure.code == "args.missing" { failure.hint(format!("Example arguments: {}", request::example_args(command))) } else { failure };
            Refused::Command(command, failure)
        })?;
        request.data = request.data.or_else(|| self.data.clone());
        Ok(Call { command, request, caller, token: params["_meta"]["progressToken"].clone(), answers: params["inputResponses"].clone(), state: params["requestState"].clone() })
    }

    fn start(self: &Arc<Self>, id: Value, call: Call, back: &Back<W>, workers: &mut Vec<Worker>) {
        let cancel = Arc::new(AtomicBool::new(false));
        let (server, done, cancelled, asked) = (Arc::clone(self), back.clone(), Arc::clone(&cancel), id.clone());
        let worker = std::thread::Builder::new().name("battleplan tool".into()).stack_size(self.executor.stack_bytes()).spawn(move || {
            let caller = call.caller;
            let finished = server.complete(caller, server.run(call, &cancelled));
            done.done((!cancelled.load(Ordering::Acquire)).then(|| reply(&asked, finished)));
        });
        match worker {
            Ok(handle) => workers.push(Worker { id, cancel, handle }),
            Err(why) => back.done(Some(error(&id, -32603, &format!("The tool couldn't start: {why}")))),
        }
    }

    fn run(&self, mut call: Call, cancel: &Arc<AtomicBool>) -> Value {
        let noted: Mutex<Option<(Instant, Value)>> = Mutex::new(None);
        let progress = |value: Value| {
            if call.token.is_null() {
                return;
            }
            let (done, total) = (value.get("done").or(value.get("progress")).cloned().unwrap_or(json!(0)), value.get("of").cloned());
            let mut noted = noted.lock().unwrap_or_else(PoisonError::into_inner);
            let last = total.as_ref() == Some(&done);
            if !last && noted.as_ref().is_some_and(|(at, what)| at.elapsed() < NOTE_EVERY && *what == value["what"]) {
                return;
            }
            *noted = Some((Instant::now(), value["what"].clone()));
            let mut note = Map::new();
            note.insert("progressToken".into(), call.token.clone());
            note.insert("progress".into(), done);
            note.extend(total.map(|total| ("total".to_owned(), total)));
            note.extend(value.get("reason").or(value.get("what")).map(|what| ("message".to_owned(), what.clone())));
            self.out.send(&json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": note }));
        };
        let first = self.executor.execute(call.request.clone(), &progress, cancel);
        let wanted = match &first.result {
            Err(failure) if failure.code == "confirm.required" && call.caller.asks => failure.details.as_ref().and_then(|details| details["question"].as_str()).map(str::to_owned),
            _ => None,
        };
        let Some(asked) = wanted else { return result(call.command, first) };
        let answer = if call.caller.stateless {
            let state = self.state(&call.request);
            if call.answers[CONSENT].is_null() || call.state != state {
                return json!({ "resultType": "input_required", "inputRequests": { CONSENT: { "method": "elicitation/create", "params": question(&asked) } }, "requestState": state });
            }
            Answer::of(&call.answers[CONSENT])
        } else {
            self.ask(&asked, cancel)
        };
        match answer {
            Answer::Yes => {
                call.request.args.insert("confirm".into(), Value::Bool(true));
                result(call.command, self.executor.execute(call.request.clone(), &progress, cancel))
            }
            Answer::No => result(call.command, declined()),
            Answer::Dismissed => result(call.command, first),
        }
    }

    fn state(&self, request: &Request) -> String {
        blake3::keyed_hash(&self.key, request.wire().to_string().as_bytes()).to_hex().to_string()
    }

    fn ask(&self, asked: &str, cancel: &AtomicBool) -> Answer {
        let id = format!("battleplan-{}", self.asked.fetch_add(1, Ordering::Relaxed));
        let (sent, answer) = mpsc::channel();
        self.questions.lock().unwrap_or_else(PoisonError::into_inner).insert(id.clone(), sent);
        self.out.send(&json!({ "jsonrpc": "2.0", "id": id, "method": "elicitation/create", "params": question(asked) }));
        loop {
            match answer.recv_timeout(NOTE_EVERY) {
                Ok(result) => return Answer::of(&result),
                Err(RecvTimeoutError::Timeout) if !cancel.load(Ordering::Acquire) => {}
                Err(_) => {
                    self.questions.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
                    self.out.send(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id } }));
                    return Answer::Dismissed;
                }
            }
        }
    }
}

enum Refused {
    Protocol(String),
    Command(&'static Command, Failure),
}

pub fn serve(groups: Vec<String>, executor: Arc<dyn Executor>, build: &str, cwd: &Path, data: Option<PathBuf>) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let out = Arc::new(Out(Mutex::new(io::stdout())));
    let server = Arc::new(Server {
        out: Arc::clone(&out),
        groups,
        executor,
        build: build.to_owned(),
        cwd: cwd.to_owned(),
        data,
        asks: AtomicBool::new(false),
        questions: Mutex::default(),
        asked: AtomicU64::new(1),
        key: random_key(),
    });
    let mut workers: Vec<Worker> = Vec::new();
    let mut line = Vec::new();
    let status = loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(0) => break Ok(()),
            Ok(_) => {}
            Err(why) if why.kind() == io::ErrorKind::Interrupted => continue,
            Err(why) => break Err(why),
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let alone = Back { out: Arc::clone(&out), batch: None };
        match serde_json::from_slice::<Value>(&line) {
            Err(_) => alone.done(Some(error(&Value::Null, -32700, "The message isn't JSON."))),
            Ok(Value::Array(batch)) if !batch.is_empty() => {
                let back = Back { batch: Some(Arc::new(Mutex::new(Batch { left: batch.len(), replies: Vec::new() }))), ..alone };
                for message in batch {
                    server.receive(message, &back, &mut workers);
                }
            }
            Ok(message) => server.receive(message, &alone, &mut workers),
        }
        workers.retain(|worker| !worker.handle.is_finished());
    };
    for worker in &workers {
        worker.cancel.store(true, Ordering::Release);
    }
    for worker in workers {
        let _ = worker.handle.join();
    }
    server.executor.finish();
    status
}
