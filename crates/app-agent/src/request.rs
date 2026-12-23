use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::envelope::{Class, Failure, SCHEMA_VERSION};
use crate::registry::{self, Arg, Command, GLOBAL, Group, Kind, Range, camel};
use crate::sessions;

#[derive(Clone, Debug)]
pub struct Request {
    pub command: &'static Command,
    pub args: Map<String, Value>,
    pub pretty: bool,
    pub progress: bool,
    pub data: Option<PathBuf>,
}

pub enum Topic {
    All,
    Group(&'static str),
    Command(&'static Command),
}

pub enum Asked {
    Run(Request),
    Help { topic: Topic, json: bool },
    Version,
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
        let text = |value: &Value| value.as_str().map_or_else(|| value.to_string(), str::to_owned);
        match self.get(key) {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items.iter().map(text).collect(),
            Some(one) => vec![text(one)],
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
        check(command, &args)?;
        let mut request = Request::new(command, args);
        request.data = value["data"].as_str().map(PathBuf::from);
        request.progress = value["progress"].as_bool().unwrap_or(false);
        Ok(request)
    }
}

fn group_commands(word: &str) -> Vec<&'static Command> {
    registry::shown().filter(|command| matches!(command.words().as_slice(), [first, _, ..] if *first == word)).collect()
}

fn unknown_command(name: &str) -> Failure {
    let group: Vec<&str> = group_commands(name).iter().map(|command| command.name).collect();
    if !group.is_empty() {
        return Failure::usage("command.unknown", format!("`{name}` is a group of commands, not one.")).hint(format!("Its commands: {}. `battleplan-cli {name} --help` explains them.", group.join(", "))).details(json!({ "commands": group }));
    }
    let nearest = nearest(name, registry::shown().map(|command| command.name));
    Failure::usage("command.unknown", format!("battleplan-cli has no command `{name}`.")).hint(suggest(&nearest, "", "Run `battleplan-cli --help` for the commands.")).details(json!({ "nearest": nearest }))
}

pub(crate) fn suggest(nearest: &[String], prefix: &str, then: &str) -> String {
    if nearest.is_empty() { then.to_owned() } else { format!("Nearest: {}. {then}", nearest.iter().map(|name| format!("{prefix}{name}")).collect::<Vec<_>>().join(", ")) }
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
    let near = lowered.chars().count().max(4) / 2;
    all.retain(|(distance, _)| *distance <= near);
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

fn topic(words: &[String]) -> Option<Topic> {
    let Some(first) = words.first() else { return Some(Topic::All) };
    if let Some((command, _)) = match_command(words) {
        return Some(Topic::Command(command));
    }
    if words.len() > 1 {
        return None;
    }
    group_commands(first).first().map(|command| Topic::Group(command.words()[0]))
}

pub fn size_of(text: &str, largest: [u32; 2]) -> Option<[u32; 2]> {
    let (width, height) = text.split_once('x')?;
    let side = |side: &str, largest: u32| Some(side).filter(|side| side.bytes().all(|byte| byte.is_ascii_digit()))?.parse().ok().filter(|side| (1..=largest).contains(side));
    Some([side(width, largest[0])?, side(height, largest[1])?])
}

fn typed(command: &Command, arg: &Arg, text: &str, cwd: &Path) -> Result<Value, Failure> {
    let bad = |what: &str| Failure::usage("args.invalid", format!("--{} takes {what}, not {text:?}.", arg.name)).hint(format!("Run `battleplan-cli {} --help`.", command.name));
    Ok(match arg.kind {
        Kind::Text if arg.name == "session" && text != sessions::WINDOW && !sessions::valid_id(text) => {
            return Err(bad("window or a session id ([a-z0-9-], up to 32 characters)"));
        }
        Kind::Text | Kind::When | Kind::Rest => Value::String(text.to_owned()),
        Kind::PathOr(word) if text == word => Value::String(text.to_owned()),
        Kind::Path | Kind::PathOr(_) => Value::String(absolute(Path::new(text), cwd).display().to_string()),
        Kind::Size(largest) => {
            if size_of(text, largest).is_none() {
                return Err(bad(&if largest == registry::LARGEST_FRAME { format!("WxH in whole pixels up to {}x{}", largest[0], largest[1]) } else { "WxH in whole pixels, such as 1920x1080".to_owned() }));
            }
            Value::String(text.to_owned())
        }
        Kind::Int => json!(text.parse::<i64>().map_err(|_| bad("a whole number"))?),
        Kind::Number => json!(text.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| bad("a number"))?),
        Kind::Switch => Value::Bool(text.parse().map_err(|_| bad("true or false"))?),
        Kind::Choice(choices) => {
            if !choices.contains(&text) {
                return Err(bad(&choices.join(", ")));
            }
            Value::String(text.to_owned())
        }
        Kind::ListOf(choices) => {
            let items: Vec<&str> = text.split(',').map(str::trim).filter(|item| !item.is_empty()).collect();
            if let Some(unknown) = items.iter().find(|item| !choices.contains(item)) {
                return Err(Failure::usage("args.invalid", format!("--{} has no choice {unknown:?}.", arg.name)).hint(format!("Its choices: {}.", choices.join(", "))));
            }
            json!(items)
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
        (_, true) => {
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
    let json = words.iter().any(|word| word == "--json");
    if words.first().is_some_and(|word| matches!(word.as_str(), "--version" | "-V" | "version")) {
        return Ok(Asked::Version);
    }
    let helped = words.first().is_some_and(|word| word == "help");
    if words.is_empty() || helped || words.iter().any(|word| word == "--help" || word == "-h") {
        let named: Vec<String> = words.iter().skip(usize::from(helped)).take_while(|word| !word.starts_with('-')).cloned().collect();
        return topic(&named).map(|topic| Asked::Help { topic, json }).ok_or_else(|| (None, unknown_command(&named.iter().take(2).cloned().collect::<Vec<_>>().join(" "))));
    }
    if let Some(option) = words.first().filter(|word| word.starts_with('-')) {
        return Err((None, Failure::usage("command.unknown", format!("battleplan-cli takes the command first, and {option} isn't one.")).hint("Run `battleplan-cli --help` for the commands; `battleplan-cli --version` names this build.")));
    }
    let (command, taken) = match_command(&words).ok_or_else(|| (None, unknown_command(&words.iter().take_while(|word| !word.starts_with('-')).take(2).cloned().collect::<Vec<_>>().join(" "))))?;
    let mut request = Request::new(command, Map::new());
    let positional: Vec<&Arg> = command.args.iter().filter(|arg| arg.positional).collect();
    let mut placed = 0;
    let fail = |failure: Failure| (Some(command), failure);
    if let Some(rest_arg) = command.args.iter().find(|arg| arg.kind == Kind::Rest) {
        let mut passed = Vec::new();
        for word in &words[taken..] {
            match word.as_str() {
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
            fail(Failure::usage("args.unknown", format!("`{}` has no option --{name}.", command.name)).hint(suggest(&near, "--", &format!("Run `battleplan-cli {} --help`.", command.name))).details(json!({ "nearest": near })))
        })?;
        let value = if arg.kind == Kind::Switch && inline.is_none() {
            Value::Bool(true)
        } else {
            let text = inline.or_else(|| rest.next().cloned()).ok_or_else(|| fail(Failure::usage("args.missing", format!("--{} needs a value.", arg.name)).hint(arg.help)))?;
            typed(command, arg, &text, cwd).map_err(fail)?
        };
        put(&mut request.args, arg, value).map_err(fail)?;
    }
    check(command, &request.args).map_err(fail)?;
    Ok(Asked::Run(request))
}

pub(crate) fn schema_refused(asked: u32) -> Failure {
    Failure::failed(if asked < SCHEMA_VERSION { "schema.older" } else { "schema.newer" }, format!("This battleplan-cli serves schema version {SCHEMA_VERSION}, not {asked}."))
}

fn given(args: &Map<String, Value>, name: &str) -> bool {
    match args.get(&camel(name)) {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::Array(items)) => !items.is_empty(),
        Some(_) => true,
    }
}

fn fields_of(command: &Command) -> Vec<String> {
    let schema = (command.result)();
    let schema = schema["$ref"].as_str().map_or_else(|| schema.clone(), |name| registry::defs()[name.trim_start_matches("#/$defs/")].clone());
    schema["properties"].as_object().map(|fields| fields.keys().cloned().collect()).unwrap_or_default()
}

fn shown(arg: &Arg) -> String {
    if arg.positional { arg.name.to_uppercase() } else { format!("--{}", arg.name) }
}

pub fn check(command: &Command, args: &Map<String, Value>) -> Result<(), Failure> {
    for arg in &command.args {
        let value = args.get(&arg.key()).filter(|value| !value.is_null());
        if arg.required && value.is_none() {
            return Err(Failure::usage("args.missing", format!("`{}` needs {}: {}.", command.name, shown(arg), arg.help)).hint(format!("Example: `battleplan-cli {}`.", command.example)));
        }
        if let Some(number) = value.and_then(Value::as_f64)
            && !arg.range.holds(number)
        {
            return Err(Failure::usage("args.invalid", format!("{} takes {}, not {number}.", shown(arg), arg.range.words())));
        }
    }
    let names = |all: &[&str]| all.iter().filter_map(|name| command.arg(name)).map(shown).collect::<Vec<_>>();
    let needed = command.needs_one_of();
    if !needed.is_empty() && !needed.iter().any(|name| given(args, name)) {
        return Err(Failure::usage("args.missing", format!("`{}` needs one of {}.", command.name, names(needed).join(", "))).hint(format!("Example: `battleplan-cli {}`.", command.example)));
    }
    for choices in command.exclusive() {
        let both: Vec<&str> = choices.iter().copied().filter(|name| given(args, name)).collect();
        if both.len() > 1 {
            return Err(Failure::usage("args.invalid", format!("{} can't be used together.", names(&both).join(" and "))).hint(format!("Give one of {}.", names(choices).join(", "))));
        }
    }
    if command.name == "app drag" && args.get("to").and_then(Value::as_str).is_some_and(|to| to.starts_with("map:")) {
        return Err(Failure::usage("args.invalid", "--to can't be a map: point, because reaching one moves the camera under the drag.").hint("Drag the map --by an offset, or move its camera with `app map --move`."));
    }
    if let Some(Value::Array(asked)) = args.get("fields") {
        let known = fields_of(command);
        if let Some(unknown) = asked.iter().filter_map(Value::as_str).find(|field| !known.iter().any(|known| known == field)) {
            return Err(Failure::usage("args.invalid", format!("`{}` has no field {unknown:?}.", command.name)).hint(format!("Its fields: {}.", known.join(", "))));
        }
    }
    Ok(())
}

pub fn words_of(example: &str) -> Vec<String> {
    let (mut words, mut word, mut quoted, mut begun) = (Vec::new(), String::new(), false, false);
    for c in example.chars() {
        match c {
            '"' => (quoted, begun) = (!quoted, true),
            ' ' if !quoted => {
                if begun {
                    words.push(std::mem::take(&mut word));
                }
                begun = false;
            }
            c => {
                word.push(c);
                begun = true;
            }
        }
    }
    if begun {
        words.push(word);
    }
    words
}

pub(crate) fn example_args(command: &Command) -> Value {
    match parse(words_of(command.example).into_iter().map(OsString::from), Path::new("")) {
        Ok(Asked::Run(request)) => Value::Object(request.args),
        _ => json!({}),
    }
}

pub fn from_json(command: &'static Command, given: &Map<String, Value>, cwd: &Path) -> Result<Request, Failure> {
    let mut request = Request::new(command, Map::new());
    for (key, value) in given {
        if value.is_null() {
            continue;
        }
        match key.as_str() {
            "data" if command.name == "session start" => {
                request.data = value.as_str().map(|path| absolute(Path::new(path), cwd));
                continue;
            }
            _ => {}
        }
        let arg = command.args.iter().find(|arg| &arg.key() == key).ok_or_else(|| {
            let near = nearest(key, command.args.iter().map(|arg| arg.name));
            let near: Vec<String> = near.iter().map(|name| camel(name)).collect();
            Failure::usage("args.unknown", format!("`{}` has no argument {key}.", command.name)).hint(suggest(&near, "", &format!("`battleplan-cli schema {}` lists them.", command.name))).details(json!({ "nearest": near }))
        })?;
        let wrong = || Failure::usage("args.invalid", format!("{key} has the wrong type: {}.", arg.help));
        let value = match (arg.kind, value) {
            (Kind::Switch, _) => Value::Bool(value.as_bool().ok_or_else(wrong)?),
            (Kind::Int, Value::Number(n)) if n.is_i64() => value.clone(),
            (Kind::Int, Value::Number(n)) if n.as_f64().is_some_and(|n| n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0) => json!(n.as_f64().unwrap_or_default() as i64),
            (Kind::Number, Value::Number(n)) if n.as_f64().is_some() => value.clone(),
            (Kind::When, Value::Number(n)) if n.is_i64() => Value::String(n.to_string()),
            (Kind::List, Value::Array(items)) if items.iter().all(Value::is_string) => value.clone(),
            (Kind::ListOf(_), Value::Array(items)) if items.iter().all(Value::is_string) => typed(command, arg, &items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(","), cwd)?,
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
    check(command, &request.args)?;
    Ok(request)
}

fn arg_schema(arg: &Arg) -> Value {
    let mut base = match arg.kind {
        Kind::Text | Kind::Path | Kind::PathOr(_) | Kind::Rest => json!({ "type": "string" }),
        Kind::Size(_) => json!({ "type": "string", "pattern": "^[0-9]+x[0-9]+$" }),
        Kind::When => json!({ "type": ["string", "integer"] }),
        Kind::Int => json!({ "type": "integer" }),
        Kind::Number => json!({ "type": "number" }),
        Kind::Switch => json!({ "type": "boolean" }),
        Kind::Choice(choices) => json!({ "type": "string", "enum": choices }),
        Kind::List => json!({ "type": "array", "items": { "type": "string" } }),
        Kind::ListOf(choices) => json!({ "type": "array", "items": { "type": "string", "enum": choices } }),
        Kind::Pairs => json!({ "type": "object", "additionalProperties": { "type": "string" } }),
    };
    let limit = |value: f64| if arg.kind == Kind::Int { json!(value as i64) } else { json!(value) };
    match arg.range {
        Range::Any => {}
        Range::AtLeast(least) => base["minimum"] = limit(least),
        Range::Above(floor) => base["exclusiveMinimum"] = limit(floor),
        Range::Between(least, most) => (base["minimum"], base["maximum"]) = (limit(least), limit(most)),
    }
    let mut schema = if arg.repeat && !matches!(arg.kind, Kind::List | Kind::ListOf(_) | Kind::Pairs) { json!({ "type": "array", "items": base }) } else { base };
    schema["description"] = Value::String(arg.help.to_owned());
    schema
}

pub(crate) fn args_schema(command: &Command) -> Value {
    let mut properties = Map::new();
    for arg in &command.args {
        properties.insert(arg.key(), arg_schema(arg));
    }
    let required: Vec<String> = command.args.iter().filter(|arg| arg.required).map(Arg::key).collect();
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

pub fn entry(command: &Command) -> Value {
    let mut entry = json!({
        "name": command.name,
        "summary": command.summary,
        "effect": command.effect.name(),
        "args": args_schema(command),
        "positional": command.args.iter().filter(|arg| arg.positional).map(Arg::key).collect::<Vec<_>>(),
        "result": (command.result)(),
        "errors": command.known_errors().iter().map(|(code, class, meaning)| json!({ "code": code, "class": class.name(), "meaning": meaning })).collect::<Vec<_>>(),
        "example": words_of(command.example),
        "unstable": command.unstable(),
    });
    if !command.exclusive().is_empty() {
        entry["exclusive"] = command.exclusive().iter().map(|names| names.iter().map(|name| camel(name)).collect::<Vec<_>>()).collect::<Vec<_>>().into();
    }
    if !command.needs_one_of().is_empty() {
        entry["needsOneOf"] = json!(command.needs_one_of().iter().map(|name| camel(name)).collect::<Vec<_>>());
    }
    if !command.notes.is_empty() {
        entry["notes"] = json!(command.notes);
    }
    entry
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
    let words: Vec<String> = words.iter().map(|word| registry::COMMANDS.iter().find(|command| command.tool() == *word).map_or_else(|| word.clone(), |command| command.name.to_owned())).collect();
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
        Kind::Path | Kind::PathOr(_) => "PATH",
        Kind::Size(_) => "WxH",
        Kind::When => "WHEN",
        Kind::Int => "N",
        Kind::Number => "X",
        Kind::List | Kind::ListOf(_) => "A,B",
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
    let mut classes: Vec<Class> = command.known_errors().iter().map(|(_, class, _)| *class).collect();
    classes.sort_by_key(|class| class.exit());
    classes.dedup();
    exits.extend(classes.iter().map(|class| format!("{} {}", class.exit(), class.name())));
    out.push_str(&format!("\nReply: one JSON envelope on stdout (`battleplan-cli schema {}` gives its schema).\nExit: {}\nExample: battleplan-cli {}\n", command.name, exits.join(" · "), command.example));
    out
}

pub fn group_help(word: &str) -> String {
    let commands = group_commands(word);
    let mut out = format!("battleplan-cli {word}: {}\n\n", commands.first().map_or("", |command| command.group.title()));
    for command in &commands {
        out.push_str(&format!("  {:<22} {}\n", command.name, command.summary));
    }
    out.push_str(&format!("\n`battleplan-cli {word} COMMAND --help` explains one; `battleplan-cli {word} --help --json` gives them all as JSON.\n"));
    out
}

pub fn group_document(build: &str, word: &str) -> Value {
    document(build, &group_commands(word))
}

pub fn version(build: &str) -> String {
    format!("battleplan-cli {} (schema {SCHEMA_VERSION})\n", build.split('+').next().unwrap_or(build))
}

pub fn overview() -> String {
    let mut out = String::from(
        "battleplan-cli: BattlePlan for agents and scripts. Every command replies with one JSON envelope on stdout:\n  {\"schemaVersion\":3,\"ok\":true,\"command\":…,\"result\":…} or {\"schemaVersion\":3,\"ok\":false,\"error\":{\"code\",\"class\",\"message\",\"hint\"}}\n\n",
    );
    for group in Group::SHOWN {
        out.push_str(&format!("{}:\n", group.title()));
        for command in registry::shown().filter(|command| command.group == group) {
            out.push_str(&format!("  {:<22} {}\n", command.name, command.summary));
        }
        out.push('\n');
    }
    out.push_str("MCP:\n  mcp                    serve these commands as MCP tools over stdio (--groups to limit them; dev and simulator only when named)\n\n");
    out.push_str(
        "Values: a recorded value is a bare number or string; anything else names why: {\"notRecorded\":i} {\"partial\":v,\"reason\":i} {\"atLeast\":v,\"reason\":i} {\"notApplicable\":i} {\"pending\":i} (i indexes reasons). A list cell is an array of text values, each a string or one of those states. A missing value is never 0 or blank.\n\
WHEN is a game hour (12345) or a game date YEAR.MONTH.DAY[.HOUR] (1937.3.14.12).\n\
Exit: 0 done · 1 failed · 2 usage · 3 refused · 4 unavailable · 5 busy · 6 timeout\n\
`battleplan-cli COMMAND --help` explains one command and `battleplan-cli GROUP --help` a group (data, app, session…); `battleplan-cli schema COMMAND` gives a command's full contract as JSON; `battleplan-cli --version` names this build.\n",
    );
    out
}
