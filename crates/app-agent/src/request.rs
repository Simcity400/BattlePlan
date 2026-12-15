use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::envelope::{Class, Failure, SCHEMA_VERSION};
use crate::registry::{self, Arg, Command, GLOBAL, Group, Kind, camel};
use crate::sessions;

#[derive(Clone, Debug)]
pub struct Request {
    pub command: &'static Command,
    pub args: Map<String, Value>,
    pub pretty: bool,
    pub progress: bool,
    pub data: Option<PathBuf>,
}

pub enum Asked {
    Run(Request),
    Help { command: Option<&'static Command>, json: bool },
}

impl Request {
    pub fn new(command: &'static Command, args: Map<String, Value>) -> Self {
        Request { command, args, pretty: false, progress: false, data: None }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.args.get(key).filter(|value| !value.is_null())
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }

    pub fn path(&self, key: &str) -> Option<PathBuf> {
        self.str(key).map(PathBuf::from)
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(Value::as_i64)
    }

    pub fn number(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Value::as_f64)
    }

    pub fn flag(&self, key: &str) -> bool {
        self.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn list(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Some(Value::Array(all)) => all.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect(),
            Some(Value::String(one)) => vec![one.clone()],
            _ => Vec::new(),
        }
    }

    pub fn pairs(&self, key: &str) -> Vec<(String, String)> {
        match self.get(key) {
            Some(Value::Object(all)) => all.iter().map(|(name, value)| (name.clone(), value.as_str().map_or_else(|| value.to_string(), str::to_owned))).collect(),
            _ => Vec::new(),
        }
    }

    pub fn session(&self) -> Option<&str> {
        self.str("session")
    }

    pub fn wire(&self) -> Value {
        json!({ "schemaVersion": SCHEMA_VERSION, "command": self.command.name, "args": self.args, "data": self.data, "progress": self.progress })
    }

    pub fn from_wire(value: &Value) -> Result<Self, Failure> {
        let name = value["command"].as_str().ok_or_else(|| Failure::usage("args.invalid", "The request names no command."))?;
        let command = registry::find(name).ok_or_else(|| unknown_command(name))?;
        let args = value["args"].as_object().cloned().unwrap_or_default();
        let mut request = Request::new(command, args);
        request.data = value["data"].as_str().map(PathBuf::from);
        request.progress = value["progress"].as_bool().unwrap_or(false);
        Ok(request)
    }
}

fn unknown_command(name: &str) -> Failure {
    let nearest = nearest(name, registry::shown().map(|command| command.name));
    Failure::usage("command.unknown", format!("battleplan-cli has no command `{name}`.")).hint(format!("Run `battleplan-cli --help` for the commands. Nearest: {}.", nearest.join(", "))).details(json!({ "nearest": nearest }))
}

pub fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1).min(row[j] + 1).min(diagonal + usize::from(ca != *cb));
            diagonal = above;
        }
    }
    row[b.len()]
}

pub fn nearest<'a>(name: &str, among: impl Iterator<Item = &'a str>) -> Vec<String> {
    let lowered = name.to_lowercase();
    let mut all: Vec<(usize, &str)> = among.map(|candidate| (if candidate.to_lowercase().contains(&lowered) { 0 } else { distance(&lowered, &candidate.to_lowercase()) }, candidate)).collect();
    all.sort();
    all.dedup_by(|a, b| a.1 == b.1);
    all.into_iter().take(3).map(|(_, name)| name.to_owned()).collect()
}

fn match_command(words: &[String]) -> Option<(&'static Command, usize)> {
    registry::COMMANDS
        .iter()
        .filter_map(|command| {
            let parts = command.words();
            (words.len() >= parts.len() && parts.iter().zip(words).all(|(part, word)| part == word)).then_some((command, parts.len()))
        })
        .max_by_key(|(_, taken)| *taken)
}

fn typed(command: &Command, arg: &Arg, text: &str, cwd: &Path) -> Result<Value, Failure> {
    let bad = |what: &str| Failure::usage("args.invalid", format!("--{} takes {what}, not {text:?}.", arg.name)).hint(format!("Run `battleplan-cli {} --help`.", command.name));
    Ok(match arg.kind {
        Kind::Text if arg.name == "session" && text != sessions::WINDOW && !sessions::valid_id(text) => {
            return Err(bad("window or a session id ([a-z0-9-], up to 32 characters)"));
        }
        Kind::Text | Kind::When | Kind::Rest => Value::String(text.to_owned()),
        Kind::Path => Value::String(absolute(Path::new(text), cwd).display().to_string()),
        Kind::Int => json!(text.parse::<i64>().map_err(|_| bad("a whole number"))?),
        Kind::Number => json!(text.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| bad("a number"))?),
        Kind::Switch => Value::Bool(text.parse().map_err(|_| bad("true or false"))?),
        Kind::Choice(choices) => {
            if !choices.contains(&text) {
                return Err(bad(&choices.join(", ")));
            }
            Value::String(text.to_owned())
        }
        Kind::List => Value::Array(text.split(',').map(str::trim).filter(|item| !item.is_empty()).map(|item| Value::String(item.to_owned())).collect()),
        Kind::Pairs => {
            let (name, value) = text.split_once('=').ok_or_else(|| bad("NAME=VALUE"))?;
            json!({ name: value })
        }
    })
}

pub fn absolute(path: &Path, cwd: &Path) -> PathBuf {
    if path.is_absolute() { path.to_owned() } else { cwd.join(path) }
}

fn put(args: &mut Map<String, Value>, arg: &Arg, value: Value) -> Result<(), Failure> {
    let key = arg.key();
    match (arg.kind, arg.repeat) {
        (Kind::Pairs, _) => {
            let entry = args.entry(key).or_insert_with(|| Value::Object(Map::new()));
            if let (Value::Object(all), Value::Object(more)) = (entry, value) {
                all.extend(more);
            }
        }
        (Kind::List, true) | (_, true) => {
            let entry = args.entry(key).or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(all) = entry {
                match value {
                    Value::Array(more) => all.extend(more),
                    one => all.push(one),
                }
            }
        }
        _ => {
            if args.insert(key, value).is_some() && arg.kind != Kind::Switch {
                return Err(Failure::usage("args.invalid", format!("--{} is given twice.", arg.name)));
            }
        }
    }
    Ok(())
}

pub fn parse(argv: impl IntoIterator<Item = OsString>, cwd: &Path) -> Result<Asked, (Option<&'static Command>, Failure)> {
    let mut words: Vec<String> = Vec::new();
    for arg in argv {
        words.push(arg.into_string().map_err(|arg| (None, Failure::usage("args.invalid", format!("Every argument must be Unicode text, and {} is not.", arg.to_string_lossy()))))?);
    }
    let globals_help = words.iter().any(|word| word == "--help" || word == "-h");
    let json = words.iter().any(|word| word == "--json");
    if words.is_empty() || (globals_help && words.first().is_some_and(|word| word.starts_with('-'))) || words.first().is_some_and(|word| word == "help") {
        let command = if words.first().is_some_and(|word| word == "help") { match_command(&words[1..]).map(|(command, _)| command) } else { None };
        return Ok(Asked::Help { command, json });
    }
    if let Some(option) = words.first().filter(|word| word.starts_with('-')) {
        return Err((None, Failure::usage("command.unknown", format!("battleplan-cli takes the command first, and {option} isn't one.")).hint("Run `battleplan-cli --help` for the commands; `battleplan-cli schema` names this build.")));
    }
    let (command, taken) = match_command(&words).ok_or_else(|| (None, unknown_command(&words.iter().take_while(|word| !word.starts_with('-')).take(2).cloned().collect::<Vec<_>>().join(" "))))?;
    if globals_help {
        return Ok(Asked::Help { command: Some(command), json });
    }
    let mut request = Request::new(command, Map::new());
    let positional: Vec<&Arg> = command.args.iter().filter(|arg| arg.positional).collect();
    let mut placed = 0;
    let fail = |failure: Failure| (Some(command), failure);
    if let Some(rest_arg) = command.args.iter().find(|arg| arg.kind == Kind::Rest) {
        let mut passed = Vec::new();
        for word in &words[taken..] {
            match word.as_str() {
                "--confirm" if command.arg("confirm").is_some() => {
                    request.args.insert("confirm".into(), Value::Bool(true));
                }
                "--pretty" => request.pretty = true,
                _ => passed.push(Value::String(word.clone())),
            }
        }
        request.args.insert(rest_arg.key(), Value::Array(passed));
        return Ok(Asked::Run(request));
    }
    let mut rest = words[taken..].iter();
    while let Some(word) = rest.next() {
        let Some(flag) = word.strip_prefix("--").filter(|flag| !flag.is_empty()) else {
            let arg = positional.get(placed).copied().ok_or_else(|| fail(Failure::usage("args.unknown", format!("`{}` takes no more positional arguments, and {word:?} is one too many.", command.name)).hint(format!("Run `battleplan-cli {} --help`.", command.name))))?;
            let value = typed(command, arg, word, cwd).map_err(fail)?;
            put(&mut request.args, arg, value).map_err(fail)?;
            if !arg.repeat {
                placed += 1;
            }
            continue;
        };
        let (name, inline) = match flag.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (flag, None),
        };
        if let Some(global) = GLOBAL.iter().find(|global| global.name == name) {
            match global.name {
                "pretty" => request.pretty = true,
                "progress" => request.progress = true,
                "data" => {
                    let value = inline.or_else(|| rest.next().cloned()).ok_or_else(|| fail(Failure::usage("args.missing", "--data needs a folder.")))?;
                    request.data = Some(absolute(Path::new(&value), cwd));
                }
                "schema-version" => {
                    let value = inline.or_else(|| rest.next().cloned()).ok_or_else(|| fail(Failure::usage("args.missing", "--schema-version needs a number.")))?;
                    let asked: u32 = value.parse().map_err(|_| fail(Failure::usage("args.invalid", "--schema-version takes a whole number.")))?;
                    if asked != SCHEMA_VERSION {
                        return Err(fail(schema_refused(asked)));
                    }
                }
                _ => {}
            }
            continue;
        }
        let arg = command.args.iter().find(|arg| !arg.positional && arg.name == name).ok_or_else(|| {
            let flags: Vec<&str> = command.args.iter().filter(|arg| !arg.positional).map(|arg| arg.name).collect();
            let near = nearest(name, flags.iter().copied());
            fail(Failure::usage("args.unknown", format!("`{}` has no option --{name}.", command.name)).hint(format!("Nearest: {}. Run `battleplan-cli {} --help`.", near.iter().map(|n| format!("--{n}")).collect::<Vec<_>>().join(", "), command.name)).details(json!({ "nearest": near })))
        })?;
        let value = if arg.kind == Kind::Switch && inline.is_none() {
            Value::Bool(true)
        } else {
            let text = inline.or_else(|| rest.next().cloned()).ok_or_else(|| fail(Failure::usage("args.missing", format!("--{} needs a value.", arg.name)).hint(arg.help)))?;
            typed(command, arg, &text, cwd).map_err(fail)?
        };
        put(&mut request.args, arg, value).map_err(fail)?;
    }
    check_required(command, &request.args).map_err(fail)?;
    Ok(Asked::Run(request))
}

pub fn schema_refused(asked: u32) -> Failure {
    Failure::failed(if asked < SCHEMA_VERSION { "schema.older" } else { "schema.newer" }, format!("This battleplan-cli serves schema version {SCHEMA_VERSION}, not {asked}."))
}

fn check_required(command: &Command, args: &Map<String, Value>) -> Result<(), Failure> {
    for arg in &command.args {
        if arg.required && !args.contains_key(&arg.key()) {
            let shown = if arg.positional { arg.name.to_uppercase() } else { format!("--{}", arg.name) };
            return Err(Failure::usage("args.missing", format!("`{}` needs {shown}: {}.", command.name, arg.help)).hint(format!("Example: battleplan-cli {}", command.example)));
        }
    }
    Ok(())
}

pub fn from_json(command: &'static Command, given: &Map<String, Value>, cwd: &Path) -> Result<Request, Failure> {
    let mut request = Request::new(command, Map::new());
    for (key, value) in given {
        if value.is_null() {
            continue;
        }
        match key.as_str() {
            "pretty" => continue,
            "data" => {
                request.data = value.as_str().map(|path| absolute(Path::new(path), cwd));
                continue;
            }
            _ => {}
        }
        let arg = command.args.iter().find(|arg| &arg.key() == key).ok_or_else(|| {
            let near = nearest(key, command.args.iter().map(|arg| arg.name));
            Failure::usage("args.unknown", format!("`{}` has no argument {key}.", command.name)).details(json!({ "nearest": near.iter().map(|n| camel(n)).collect::<Vec<_>>() }))
        })?;
        let wrong = || Failure::usage("args.invalid", format!("{key} has the wrong type: {}.", arg.help));
        let value = match (arg.kind, value) {
            (Kind::Switch, _) => Value::Bool(value.as_bool().ok_or_else(wrong)?),
            (Kind::Int, Value::Number(n)) if n.is_i64() => value.clone(),
            (Kind::Number, Value::Number(n)) if n.as_f64().is_some() => value.clone(),
            (Kind::When, Value::Number(n)) if n.is_i64() => Value::String(n.to_string()),
            (Kind::List, Value::Array(items)) if items.iter().all(Value::is_string) => value.clone(),
            (Kind::Pairs, Value::Object(pairs)) => Value::Object(pairs.iter().map(|(name, value)| (name.clone(), Value::String(value.as_str().map_or_else(|| value.to_string(), str::to_owned)))).collect()),
            (_, Value::Array(items)) if arg.repeat && arg.kind != Kind::List => {
                let mut all = Vec::new();
                for item in items {
                    let text = item.as_str().map(str::to_owned).or_else(|| item.as_i64().map(|n| n.to_string())).ok_or_else(wrong)?;
                    all.push(typed(command, arg, &text, cwd)?);
                }
                Value::Array(all)
            }
            (_, Value::String(text)) => typed(command, arg, text, cwd)?,
            _ => return Err(wrong()),
        };
        put(&mut request.args, arg, value)?;
    }
    check_required(command, &request.args)?;
    Ok(request)
}

fn arg_schema(arg: &Arg) -> Value {
    let base = match arg.kind {
        Kind::Text | Kind::Path => json!({ "type": "string" }),
        Kind::When => json!({ "type": ["string", "integer"] }),
        Kind::Int => json!({ "type": "integer" }),
        Kind::Number => json!({ "type": "number" }),
        Kind::Switch => json!({ "type": "boolean" }),
        Kind::Choice(choices) => json!({ "type": "string", "enum": choices }),
        Kind::List => json!({ "type": "array", "items": { "type": "string" } }),
        Kind::Pairs => json!({ "type": "object", "additionalProperties": { "type": "string" } }),
        Kind::Rest => json!({ "type": "string" }),
    };
    let mut schema = if arg.repeat && !matches!(arg.kind, Kind::List | Kind::Pairs) { json!({ "type": "array", "items": base }) } else { base };
    schema["description"] = Value::String(arg.help.to_owned());
    schema
}

pub fn args_schema(command: &Command) -> Value {
    let mut properties = Map::new();
    for arg in &command.args {
        properties.insert(arg.key(), arg_schema(arg));
    }
    let required: Vec<String> = command.args.iter().filter(|arg| arg.required).map(Arg::key).collect();
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

pub fn entry(command: &Command) -> Value {
    json!({
        "name": command.name,
        "summary": command.summary,
        "effect": command.effect.name(),
        "confirm": command.confirm.words(command),
        "args": args_schema(command),
        "positional": command.args.iter().filter(|arg| arg.positional).map(Arg::key).collect::<Vec<_>>(),
        "result": (command.result)(),
        "errors": command.errors.iter().map(|(code, class, meaning)| json!({ "code": code, "class": class.name(), "meaning": meaning })).collect::<Vec<_>>(),
        "example": command.example.split(' ').collect::<Vec<_>>(),
        "unstable": command.unstable(),
    })
}

pub fn document(build: &str, only: &[&Command]) -> Value {
    let commands: Vec<Value> = if only.is_empty() { registry::shown().map(entry).collect() } else { only.iter().map(|command| entry(command)).collect() };
    json!({
        "schemaVersion": SCHEMA_VERSION,
        "build": build,
        "exitCodes": std::iter::once(("0".to_owned(), json!("done, perhaps with warnings"))).chain(Class::ALL.iter().map(|class| (class.exit().to_string(), json!(format!("{}: {}", class.name(), class.meaning()))))).collect::<Map<_, _>>(),
        "cellStates": crate::envelope::State::NAMES,
        "effects": registry::Effect::ALL.iter().map(|effect| (effect.name().to_owned(), json!(effect.meaning()))).collect::<Map<_, _>>(),
        "globalArgs": GLOBAL.iter().map(|arg| (arg.key(), arg_schema(arg))).collect::<Map<_, _>>(),
        "commands": commands,
        "$defs": registry::defs(),
    })
}

pub fn resolve_schema_names(words: &[String]) -> Result<Vec<&'static Command>, Failure> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let parts: Vec<String> = words[at..].iter().flat_map(|word| word.split(' ').map(str::to_owned)).collect();
        let (command, taken) = match_command(&parts).ok_or_else(|| unknown_command(&words[at]))?;
        out.push(command);
        let mut consumed = 0;
        let mut counted = 0;
        while counted < taken {
            counted += words[at + consumed].split(' ').count();
            consumed += 1;
        }
        at += consumed;
    }
    Ok(out)
}

fn usage_line(command: &Command) -> String {
    let mut line = format!("battleplan-cli {}", command.name);
    for arg in &command.args {
        let shown = match (arg.positional, arg.kind) {
            (true, _) => arg.name.to_uppercase(),
            (false, Kind::Switch) => format!("--{}", arg.name),
            (false, Kind::Choice(choices)) => format!("--{} {}", arg.name, choices.join("|")),
            (false, _) => format!("--{} {}", arg.name, value_name(arg)),
        };
        let shown = if arg.repeat { format!("{shown}…") } else { shown };
        line.push(' ');
        line.push_str(&if arg.required { shown } else { format!("[{shown}]") });
    }
    line
}

fn value_name(arg: &Arg) -> &'static str {
    match arg.kind {
        Kind::Path => "PATH",
        Kind::When => "WHEN",
        Kind::Int => "N",
        Kind::Number => "X",
        Kind::List => "A,B",
        Kind::Pairs => "NAME=VALUE",
        _ => "TEXT",
    }
}

pub fn help(command: &Command) -> String {
    let mut out = format!("{}\n{}\n{}\n\n", usage_line(command), command.summary, command.effect_line());
    for arg in &command.args {
        let label = if arg.positional { arg.name.to_uppercase() } else { format!("--{}", arg.name) };
        out.push_str(&format!("  {label:<20} {}\n", arg.help));
    }
    if !command.notes.is_empty() {
        out.push('\n');
        out.push_str(command.notes);
        out.push('\n');
    }
    let mut exits: Vec<String> = vec!["0 done".into()];
    let mut classes: Vec<Class> = command.errors.iter().map(|(_, class, _)| *class).collect();
    classes.extend([Class::Usage]);
    classes.sort_by_key(|class| class.exit());
    classes.dedup();
    exits.extend(classes.iter().map(|class| format!("{} {}", class.exit(), class.name())));
    out.push_str(&format!("\nReply: one JSON envelope on stdout (`battleplan-cli schema {}` gives its schema).\nExit: {}\nExample: battleplan-cli {}\n", command.name, exits.join(" · "), command.example));
    out
}

pub fn overview() -> String {
    let mut out = String::from(
        "battleplan-cli: BattlePlan for agents and scripts. Every command replies with one JSON envelope on stdout:\n  {\"schemaVersion\":2,\"ok\":true,\"command\":…,\"result\":…} or {\"schemaVersion\":2,\"ok\":false,\"error\":{\"code\",\"class\",\"message\",\"hint\"}}\n\n",
    );
    for group in Group::SHOWN {
        out.push_str(&format!("{}:\n", group.title()));
        for command in registry::shown().filter(|command| command.group == group) {
            out.push_str(&format!("  {:<22} {}\n", command.name, command.summary));
        }
        out.push('\n');
    }
    out.push_str("MCP:\n  mcp                    serve these commands as MCP tools over stdio (--groups to limit them; dev only when named)\n\n");
    out.push_str(
        "Commands that write a file, record, or change the user's window need --confirm: ask the user before adding it.\n\
Values: a recorded value is a bare number or string; anything else names why: {\"notRecorded\":i} {\"partial\":v,\"reason\":i} {\"atLeast\":v,\"reason\":i} {\"notApplicable\":i} {\"pending\":i} (i indexes reasons). A list cell is an array of text values, each a string or one of those states. A missing value is never 0 or blank.\n\
WHEN is a game hour (12345) or a game date YEAR.MONTH.DAY[.HOUR] (1937.3.14.12).\n\
Exit: 0 done · 1 failed · 2 usage · 3 refused · 4 unavailable · 5 busy · 6 timeout\n\
`battleplan-cli COMMAND --help` explains one command; `battleplan-cli schema COMMAND` gives its full contract as JSON.\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(words: &[&str]) -> Result<Request, Failure> {
        match parse(words.iter().map(OsString::from), Path::new(if cfg!(windows) { r"C:\work" } else { "/work" })) {
            Ok(Asked::Run(request)) => Ok(request),
            Ok(Asked::Help { .. }) => panic!("asked for help"),
            Err((_, failure)) => Err(failure),
        }
    }

    #[test]
    fn argv_and_json_make_the_same_request() {
        let argv = run(&["data", "read", "spain.battleplan", "world.countries", "--hour", "1939.9.1", "--param", "scope=all", "--columns", "manpower,factories", "--sort=manpower", "--desc", "--join", "4:3"]).unwrap();
        assert_eq!(argv.command.name, "data read");
        assert!(argv.str("recording").unwrap().ends_with("spain.battleplan") && Path::new(argv.str("recording").unwrap()).is_absolute(), "a path is made absolute against the caller's folder");
        let given = json!({ "recording": argv.str("recording").unwrap(), "dataset": "world.countries", "hour": "1939.9.1", "param": { "scope": "all" }, "columns": ["manpower", "factories"], "sort": "manpower", "desc": true, "join": ["4:3"] });
        let from_tool = from_json(argv.command, given.as_object().unwrap(), Path::new("/")).unwrap();
        assert_eq!(from_tool.args, argv.args, "an MCP call and the command line build the same arguments");

        let stop = run(&["record", "stop", "--confirm=true", "--discard=false"]).unwrap();
        assert!(stop.flag("confirm") && !stop.flag("discard"));
        let parse_stop = |args: Value| from_json(stop.command, args.as_object().unwrap(), Path::new("/"));
        assert_eq!(parse_stop(json!({ "confirm": true, "discard": false })).unwrap().args, stop.args);
        for args in [json!({ "confirm": "false" }), json!({ "confirm": true, "discard": "false" })] {
            assert_eq!(parse_stop(args).unwrap_err().code, "args.invalid");
        }
    }

    #[test]
    fn unknown_missing_and_mistyped_arguments_are_named() {
        let unknown = run(&["data", "read", "a.battleplan", "x", "--hour", "1", "--colums", "a"]).unwrap_err();
        assert_eq!((unknown.code.as_str(), unknown.class), ("args.unknown", Class::Usage));
        assert!(unknown.hint.unwrap().contains("--columns"), "the nearest flag is named");
        let missing = run(&["render", "a.battleplan", "--hour", "1"]).unwrap_err();
        assert_eq!(missing.code, "args.missing");
        let mistyped = run(&["app", "playback", "--step", "two"]).unwrap_err();
        assert_eq!(mistyped.code, "args.invalid");
        let playback = registry::find("app playback").unwrap();
        if let Ok(overflow) = serde_json::from_str::<Map<String, Value>>(r#"{"hoursPerSecond":1e999}"#) {
            assert_eq!(from_json(playback, &overflow, Path::new("/")).unwrap_err().code, "args.invalid");
        }
        let info = registry::find("recording info").unwrap();
        for path in ["../other", "/tmp/other", r"C:\other", ""] {
            let invalid = run(&["app", "state", "--session", path]).unwrap_err();
            assert_eq!(invalid.code, "args.invalid");
            let args = json!({ "recording": "a.battleplan", "session": path });
            assert_eq!(from_json(info, args.as_object().unwrap(), Path::new("/")).unwrap_err().code, "args.invalid");
        }
        for id in ["window", "default", "one-2"] {
            assert_eq!(run(&["app", "state", "--session", id]).unwrap().session(), Some(id));
        }
        for flag in ["--confirm=False", "--confirm=0", "--discard="] {
            let invalid = run(&["record", "stop", flag]).unwrap_err();
            assert_eq!(invalid.code, "args.invalid");
        }
        let command = run(&["dta", "read"]).unwrap_err();
        assert_eq!(command.code, "command.unknown");
        let leading = run(&["--version"]).unwrap_err();
        assert!(leading.code == "command.unknown" && leading.message.contains("--version"), "an option before any command is named: {}", leading.message);
        let older = run(&["schema", "--schema-version", "0"]).unwrap_err();
        assert_eq!((older.code.as_str(), older.class), ("schema.older", Class::Failed));
        let first = run(&["schema", "--schema-version", "1"]).unwrap_err();
        assert_eq!(first.code, "schema.older", "a client pinning version 1, before list cells were arrays, is refused by name");
        assert!(run(&["schema", "--schema-version", "2"]).is_ok(), "the version served is accepted");
    }

    #[test]
    fn confirm_follows_the_effect_and_the_session() {
        let render = registry::find("render").unwrap();
        assert!(render.needs_confirm(false, &Map::new()), "a file write always needs --confirm");
        let seek = registry::find("app playback").unwrap();
        let acting = json!({ "seek": "1939.9.1" });
        assert!(!seek.needs_confirm(false, acting.as_object().unwrap()), "a headless session needs no --confirm");
        assert!(seek.needs_confirm(true, acting.as_object().unwrap()), "the user's window does");
        assert!(!seek.needs_confirm(true, &Map::new()), "reading the playhead on the window does not");
        assert!(!registry::find("app shot").unwrap().needs_confirm(true, &Map::new()));
    }

    #[test]
    fn every_command_has_an_example_that_parses_and_a_help_that_says_its_effect() {
        for command in registry::COMMANDS.iter() {
            let words: Vec<String> = shell_words(command.example);
            let parsed = parse(words.iter().map(OsString::from), Path::new("/"));
            assert!(matches!(parsed, Ok(Asked::Run(ref request)) if request.command.name == command.name), "{}: {:?}", command.name, parsed.err().map(|(_, failure)| failure));
            let help = help(command);
            assert!(help.lines().nth(2).is_some_and(|line| line.starts_with("Effect:")), "{}", command.name);
            if command.arg("follow-pinned").is_some() {
                assert!(help.contains("time-pinned widgets"), "{help}");
            }
            if command.confirm == registry::Confirm::Always {
                assert!(help.contains("Needs --confirm: ask the user"), "{}", command.name);
                assert!(command.arg("confirm").is_some(), "{} takes --confirm", command.name);
            }
        }
    }

    fn shell_words(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut word = String::new();
        let mut quoted = false;
        for c in text.chars() {
            match c {
                '"' => quoted = !quoted,
                ' ' if !quoted => {
                    if !word.is_empty() {
                        out.push(std::mem::take(&mut word));
                    }
                }
                c => word.push(c),
            }
        }
        if !word.is_empty() {
            out.push(word);
        }
        out
    }

    #[test]
    fn schema_names_can_be_one_argument_or_their_words() {
        let words: Vec<String> = ["data read", "app", "click"].iter().map(|word| (*word).to_owned()).collect();
        let names: Vec<&str> = resolve_schema_names(&words).unwrap().iter().map(|command| command.name).collect();
        assert_eq!(names, ["data read", "app click"]);
    }
}

#[cfg(test)]
mod committed {
    #[test]
    fn the_committed_schema_is_the_registry() {
        let committed: serde_json::Value = serde_json::from_str(include_str!("../schema-v2.json")).expect("schema-v2.json is JSON");
        let generated = super::document("", &[]);
        assert!(committed == generated, "crates/app-agent/schema-v2.json differs from the registry: write `battleplan-cli schema --pretty`'s result there with \"build\": \"\", then run tools/check-agent-schema.py");
    }
}
