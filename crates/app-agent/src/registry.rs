use std::sync::LazyLock;

use serde_json::{Value, json};

use crate::envelope::Class;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Read,
    WritesFile,
    DrivesApp,
    Records,
    Sessions,
}

impl Effect {
    pub const ALL: [Effect; 5] = [Effect::Read, Effect::WritesFile, Effect::DrivesApp, Effect::Records, Effect::Sessions];

    pub fn name(self) -> &'static str {
        match self {
            Effect::Read => "read",
            Effect::WritesFile => "writes-file",
            Effect::DrivesApp => "drives-app",
            Effect::Records => "records",
            Effect::Sessions => "sessions",
        }
    }

    pub fn meaning(self) -> &'static str {
        match self {
            Effect::Read => "reads only; writes nothing outside BattlePlan's own caches and agent folder",
            Effect::WritesFile => "writes the file named by --out",
            Effect::DrivesApp => "changes what the app shows, in a headless session or the user's window",
            Effect::Records => "starts or stops recording the game through the tray app",
            Effect::Sessions => "starts or stops headless session processes in the agent folder",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Path,
    PathOr(&'static str),
    Int,
    Number,
    Switch,
    When,
    Choice(&'static [&'static str]),
    List,
    ListOf(&'static [&'static str]),
    Size([u32; 2]),
    Pairs,
    Rest,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Range {
    Any,
    AtLeast(f64),
    Above(f64),
    Between(f64, f64),
}

impl Range {
    pub fn holds(self, value: f64) -> bool {
        match self {
            Range::Any => true,
            Range::AtLeast(least) => value >= least,
            Range::Above(floor) => value > floor,
            Range::Between(least, most) => (least..=most).contains(&value),
        }
    }

    pub fn words(self) -> String {
        match self {
            Range::Any => "a number".into(),
            Range::AtLeast(least) => format!("{least} or more"),
            Range::Above(floor) => format!("a number above {floor}"),
            Range::Between(least, most) => format!("a number from {least} to {most}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arg {
    pub name: &'static str,
    pub kind: Kind,
    pub repeat: bool,
    pub required: bool,
    pub positional: bool,
    pub range: Range,
    pub help: &'static str,
}

impl Arg {
    pub const fn flag(name: &'static str, kind: Kind, help: &'static str) -> Self {
        Arg { name, kind, repeat: false, required: false, positional: false, range: Range::Any, help }
    }

    pub const fn switch(name: &'static str, help: &'static str) -> Self {
        Self::flag(name, Kind::Switch, help)
    }

    pub const fn spot(name: &'static str, kind: Kind, help: &'static str) -> Self {
        Arg { name, kind, repeat: false, required: true, positional: true, range: Range::Any, help }
    }

    pub const fn required(mut self) -> Self {
        self.required = true;
        self
    }

    pub const fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    pub const fn repeated(mut self) -> Self {
        self.repeat = true;
        self
    }

    pub const fn within(mut self, range: Range) -> Self {
        self.range = range;
        self
    }

    pub fn key(&self) -> String {
        camel(self.name)
    }
}

pub fn camel(kebab: &str) -> String {
    let mut out = String::with_capacity(kebab.len());
    let mut upper = false;
    for c in kebab.chars() {
        if c == '-' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Discovery,
    Library,
    Data,
    Simulator,
    Export,
    Session,
    App,
    Record,
    Dev,
    Hidden,
}

impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Group::Discovery => "schema",
            Group::Library => "library",
            Group::Data => "data",
            Group::Simulator => "simulator",
            Group::Export => "export",
            Group::Session => "session",
            Group::App => "app",
            Group::Record => "record",
            Group::Dev => "dev",
            Group::Hidden => "hidden",
        }
    }

    pub const NAMES: [&'static str; 9] = ["schema", "library", "data", "simulator", "export", "session", "app", "record", "dev"];
    pub const SHOWN: [Group; 9] = [Group::Discovery, Group::Library, Group::Data, Group::Simulator, Group::Export, Group::Session, Group::App, Group::Record, Group::Dev];

    pub fn title(self) -> &'static str {
        match self {
            Group::Discovery => "Discovery",
            Group::Library => "Library and recordings",
            Group::Data => "Data",
            Group::Simulator => "Naval simulator",
            Group::Export => "Render and export",
            Group::Session => "Headless sessions",
            Group::App => "The app (headless session or the user's window)",
            Group::Record => "Recording (through the tray app)",
            Group::Dev => "Developer (unstable: no JSON stability promise; replies carry \"unstable\": true)",
            Group::Hidden => "Hidden",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runs {
    Here,
    SessionOptional,
    App,
}

pub struct Command {
    pub name: &'static str,
    pub group: Group,
    pub summary: &'static str,
    pub effect: Effect,
    pub runs: Runs,
    pub args: Vec<Arg>,
    pub actions: &'static [&'static str],
    pub result: fn() -> Value,
    pub errors: &'static [(&'static str, Class, &'static str)],
    pub notes: &'static str,
    pub example: &'static str,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}

impl Command {
    pub fn words(&self) -> Vec<&'static str> {
        self.name.split(' ').collect()
    }

    pub fn tool(&self) -> String {
        self.name.replace(' ', "_")
    }

    pub fn arg(&self, key: &str) -> Option<&Arg> {
        self.args.iter().find(|arg| arg.key() == key || arg.name == key)
    }

    pub fn changes_the_app(&self, args: &serde_json::Map<String, Value>) -> bool {
        self.effect == Effect::DrivesApp && (self.actions.is_empty() || self.actions.iter().any(|action| args.get(&camel(action)).is_some_and(|value| !value.is_null() && value != &Value::Bool(false))))
    }

    pub fn unstable(&self) -> bool {
        self.group == Group::Dev
    }

    pub fn housekeeping(&self) -> bool {
        self.group == Group::Session || self.name == "app resize"
    }

    pub fn exclusive(&self) -> &'static [&'static [&'static str]] {
        match self.name {
            "data read" | "data export" => &[&["hour", "from"], &["hour", "to"]],
            "app playback" => &[&["play", "pause"], &["speed", "hours-per-second"]],
            "app widget" => &[&["expand", "restore"], &["title", "no-title"]],
            "app map" => &[&["move", "frame"]],
            "app page" => &[&["new", "duplicate", "rename", "position", "delete", "reset", "add"], &["new", "duplicate", "rename", "position", "delete", "reset", "place"], &["new", "duplicate", "rename", "position", "delete", "reset", "remove"]],
            "app drag" => &[&["to", "by"]],
            "app wait" => &[&["shown", "gone", "pictured", "seconds"]],
            "app shot" => &[&["widget", "target", "region"]],
            "session stop" => &[&["id", "all"]],
            _ => &[],
        }
    }

    pub(crate) fn needs_one_of(&self) -> &'static [&'static str] {
        match self.name {
            "app drag" => &["to", "by"],
            "app wait" => &["shown", "gone", "pictured", "seconds"],
            "recording edit" => &["name", "flag"],
            "session stop" => &["id", "all"],
            _ => &[],
        }
    }

    pub fn known_errors(&self) -> Vec<(&'static str, Class, &'static str)> {
        let mut all = self.errors.to_vec();
        if self.runs != Runs::Here {
            all.extend_from_slice(&SESSION_ERRORS);
        }
        if self.runs == Runs::App {
            all.extend_from_slice(&APP_ERRORS);
        }
        if self.group == Group::Record {
            all.extend_from_slice(&RECORDER_ERRORS);
        }
        all.extend_from_slice(&COMMON_ERRORS);
        let mut seen = std::collections::HashSet::new();
        all.retain(|(code, ..)| seen.insert(*code));
        all
    }

    pub(crate) fn effect_line(&self) -> String {
        if self.unstable() {
            return match self.effect {
                Effect::Records => "Effect: records the game standalone into --out (developer tool, unstable). Refused while the tray app is recording.".into(),
                Effect::WritesFile => "Effect: writes into the --out folder (developer tool, unstable).".into(),
                _ => "Effect: a developer tool (unstable: no JSON stability promise).".into(),
            };
        }
        match self.effect {
            Effect::Read => "Effect: read-only.".into(),
            Effect::WritesFile => "Effect: writes the --out file.".into(),
            Effect::Records => "Effect: records the game through the tray app.".into(),
            Effect::Sessions => "Effect: starts or stops headless session processes (BattlePlan's agent folder only).".into(),
            Effect::DrivesApp if !self.actions.is_empty() => "Effect: changes the app when an action flag is given, else reads.".into(),
            Effect::DrivesApp => "Effect: changes the app.".into(),
        }
    }
}

pub const GLOBAL: [Arg; 6] = [
    Arg::switch("help", "help for the command; with --json, its schema entry"),
    Arg::switch("json", "with --help, print the command's schema entry"),
    Arg::switch("pretty", "indent the JSON reply"),
    Arg::flag("data", Kind::Path, "the BattlePlan data folder treated as the user's (default the user's own); read, and never written but for its caches"),
    Arg::switch("progress", "write JSON progress lines to stderr for long commands"),
    Arg::flag("schema-version", Kind::Int, "the schema version the caller expects; another is refused by name"),
];

pub const LARGEST_FRAME: [u32; 2] = [7680, 4320];
const ANY_SIZE: [u32; 2] = [u32::MAX; 2];
const SECONDS: Range = Range::Between(0.0, 3600.0);
const SESSION: Arg = Arg::flag("session", Kind::Text, "where to run: window, or a session id (default: the window when open, else the headless session default)");
const SESSION_WARM: Arg = Arg::flag("session", Kind::Text, "run inside this running session, where readers and the GPU are warm");
const OVERWRITE: Arg = Arg::switch("overwrite", "replace --out if it exists (otherwise an existing file is refused)");
const RECORDING: Arg = Arg::spot("recording", Kind::Path, "a .battleplan recording");
const BRANCH: Arg = Arg::flag("branch", Kind::Int, "a history number from `recording branches` (default the main history)");
const JOIN: Arg = Arg::flag("join", Kind::Text, "CHILD:PARENT history numbers: where a history goes on from").repeated();
const BUTTON: Kind = Kind::Choice(&["primary", "secondary", "middle"]);
const LIMIT: Arg = Arg::flag("limit", Kind::Int, "at most this many entries in the reply (0 = all)").within(Range::AtLeast(0.0));
const AFTER: Arg = Arg::flag("after", Kind::Text, "the next cursor of a cut reply, for the following page");
const SETUP: Arg = Arg::spot("setup", Kind::Text, "a battle: a BPN1 code, a JSON file, `OWN vs ENEMY` or `battle N` of the recording");
const MODS: Arg = Arg::flag("recording", Kind::Path, "read this recording's mods, fleets and battles instead of the installed game's");
const READ_AT: Arg = Arg::flag("hour", Kind::When, "read the recording at this game hour or date (YEAR.MONTH.DAY[.HOUR])");
const TIMEOUT: Arg = Arg::flag("timeout", Kind::Number, "seconds to wait for the change to settle and be pictured (default 10, or 60 while analytics update)").within(SECONDS);
const NO_SETTLE: Arg = Arg::switch("no-settle", "reply at once, without waiting for the change to be pictured");
const STATE: Arg = Arg::switch("state", "add the app's compact state to the reply");
const UI: Arg = Arg::switch("ui", "add the UI tree (as `app ui`) to the reply");
const SHOT: Arg = Arg::switch("shot", "add a screenshot path to the reply");
const ROLE: Arg = Arg::flag("role", Kind::Text, "narrow a name to nodes of this role");
const WITHIN: Arg = Arg::flag("within", Kind::Text, "narrow a name to nodes inside the node with this name");
const HOLD: Arg = Arg::flag("hold", Kind::ListOf(&["ctrl", "shift", "alt"]), "keys held down meanwhile, e.g. ctrl,shift");
const TARGET: Arg = Arg::spot("target", Kind::Text, "an exact accessible name, ref:eN (from `app ui`), at:X,Y or map:X,Z");

fn act(mut args: Vec<Arg>) -> Vec<Arg> {
    args.extend([SESSION, TIMEOUT, NO_SETTLE, STATE, UI, SHOT]);
    args
}

fn reading_args(paged: bool) -> Vec<Arg> {
    let mut args = vec![
        RECORDING,
        Arg::spot("dataset", Kind::Text, "a dataset name from `data datasets`"),
        Arg::flag("hour", Kind::When, "read at this game hour or date (YEAR.MONTH.DAY[.HOUR])"),
        Arg::flag("from", Kind::When, "with --to, read every hour from this one"),
        Arg::flag("to", Kind::When, "with --from, the last hour read"),
        Arg::flag("every", Kind::Int, "in a range, one reading every this many hours (24 = daily); --to is always read").within(Range::AtLeast(1.0)),
        Arg::flag("param", Kind::Pairs, "NAME=VALUE dataset parameter; `data describe` lists them").repeated(),
        Arg::flag("columns", Kind::List, "only these columns, comma separated (default all)"),
        Arg::flag("keys", Kind::List, "filter tables, series and histories by row key, e.g. country tags (default all)"),
        Arg::flag("sort", Kind::Text, "order table or series rows by this value column, with unrecorded values last"),
        Arg::switch("desc", "with --sort, highest first"),
    ];
    if paged {
        args.extend([LIMIT, AFTER]);
    }
    args.extend([BRANCH, JOIN, Arg::switch("show-hidden", "include content the game never shows a player, by raw key"), SESSION_WARM]);
    args
}

fn picture_args() -> Vec<Arg> {
    vec![
        Arg::flag("size", Kind::Size(ANY_SIZE), "WxH output size, up to 3840x2160 (default 1920x1080)"),
        Arg::flag("date-stamp", Kind::Choice(&["on", "off"]), "the corner date stamp (default on)"),
        Arg::switch("follow-pinned", "make time-pinned widgets follow the export hour"),
        Arg::flag("preset", Kind::Choice(&["view", "16:9", "9:16", "1:1"]), "the output shape"),
        Arg::flag("interface-scale", Kind::Text, "auto, or 75, 125, 150 or 200 percent of Auto"),
        Arg::flag("camera", Kind::Text, "map only: X,Z,HEIGHT camera"),
        Arg::flag("viewport", Kind::Size(ANY_SIZE), "map only: WxH view the crop is drawn on"),
        Arg::flag("crop", Kind::Text, "map only: X,Y,W,H as fractions of that view"),
        Arg::flag("layout", Kind::Choice(&["map-only", "beside", "two-beside", "corner", "two-corners"]), "map only: draw widgets with it, one --slot each (beside means below at 9:16)"),
        Arg::flag("slot", Kind::Text, "PAGE/N: a widget for --layout, or for a page one of its widgets to draw instead of those that fit; add :X,Y,W,H to place it as fractions of the frame").repeated(),
        Arg::flag("corner", Kind::Choice(&["top-left", "top-right", "bottom-left", "bottom-right"]), "map only: where --layout corner puts its widget (default top-right)"),
        BRANCH,
        JOIN,
        SESSION_WARM,
    ]
}

fn s() -> Value {
    json!({ "type": "string" })
}
fn int() -> Value {
    json!({ "type": "integer" })
}
fn num() -> Value {
    json!({ "type": "number" })
}
fn boolean() -> Value {
    json!({ "type": "boolean" })
}
fn any() -> Value {
    json!({})
}
fn arr(items: Value) -> Value {
    json!({ "type": "array", "items": items })
}
fn opt(schema: Value) -> Value {
    json!({ "anyOf": [schema, { "type": "null" }] })
}
fn one_of(choices: &[&str]) -> Value {
    json!({ "type": "string", "enum": choices })
}
fn reference(name: &str) -> Value {
    json!({ "$ref": format!("#/$defs/{name}") })
}
fn time() -> Value {
    reference("Time")
}
fn strings() -> Value {
    arr(s())
}

pub fn obj(fields: &[(&str, Value)]) -> Value {
    let mut properties = serde_json::Map::new();
    let mut required = Vec::new();
    for (name, schema) in fields {
        match name.strip_suffix('?') {
            Some(name) => properties.insert(name.to_owned(), schema.clone()),
            None => {
                required.push(json!(name));
                properties.insert((*name).to_owned(), schema.clone())
            }
        };
    }
    json!({ "type": "object", "properties": properties, "required": required })
}

fn gpu() -> Value {
    obj(&[("adapter", s()), ("backend", s()), ("software", boolean())])
}

fn settled(mut fields: Vec<(&'static str, Value)>) -> Value {
    fields.extend([
        ("settled", boolean()),
        ("pictured", boolean()),
        ("waiting?", arr(obj(&[("widget", int()), ("title", s()), ("reason?", s())]))),
        ("state?", reference("State")),
        ("ui?", reference("Ui")),
        ("shot?", reference("Shot")),
    ]);
    obj(&fields)
}

fn battle_report() -> Value {
    let terms = || arr(obj(&[("key", s()), ("value", int()), ("sources", arr(arr(any()))), ("edited", boolean())]));
    let class = obj(&[
        ("nation", int()), ("design", int()), ("name", s()), ("sprite", s()), ("role", s()), ("count", int()), ("cost", num()), ("meanSunk", num()), ("dealt", arr(num())), ("received", arr(num())),
        ("stats", arr(obj(&[("key", s()), ("value", int()), ("designed", int()), ("edited", boolean())]))), ("terms", terms()),
    ]);
    let side = obj(&[
        ("cost", num()), ("meanLost", num()), ("lostRange", arr(num())), ("meanPlanesLost", num()), ("meanSunk", num()), ("meanConvoysSunk", num()), ("classes", arr(class)), ("dealt", arr(num())), ("command", terms()),
        ("positioning", arr(arr(any()))), ("leastScreening", num()), ("firstPositioning", num()), ("wings", arr(obj(&[("name", s()), ("nation", int()), ("icons", strings())]))), ("convoy", s()),
    ]);
    obj(&[
        ("battles", int()), ("wins", arr(num())), ("draws", num()), ("margin", num()), ("meanHours", num()),
        ("meeting", opt(obj(&[("met", num()), ("meanHours", num()), ("attacked", arr(num())), ("declined", arr(num())), ("spotting", arr(arr(arr(any()))))]))),
        ("sides", arr(side)), ("sinkings", arr(obj(&[("hour", int()), ("side", int()), ("ship", s()), ("class", opt(int())), ("cause", s()), ("by", opt(s())), ("rescued", boolean())]))),
        ("reasons", arr(any())), ("problems", strings()), ("finished", boolean()), ("hours?", arr(any())), ("losses?", arr(arr(num()))), ("settings?", arr(obj(&[("section", s()), ("key", s()), ("values", arr(int()))]))),
    ])
}

fn recording_now() -> Value {
    opt(obj(&[
        ("state", one_of(&["recording", "saving"])), ("campaign", opt(s())), ("name", opt(s())), ("first", opt(time())), ("last", opt(time())),
        ("spoolBytes", opt(int())), ("session", opt(s())), ("stopping", boolean()),
    ]))
}

fn recorder_state(mut fields: Vec<(&'static str, Value)>) -> Value {
    fields.extend([
        ("recorder", one_of(&["running", "notRunning"])),
        ("campaign?", opt(s())),
        ("phase?", one_of(&["noGame", "notRecording", "connecting", "waitingForCampaign", "recording", "saving", "saved", "discarded", "unsaved"])),
        ("recording?", recording_now()),
        ("waiting?", arr(obj(&[
            ("campaign", s()), ("state", one_of(&["waiting", "recovered", "saving"])), ("first", opt(time())), ("last", opt(time())), ("spoolBytes", opt(int())), ("session", s()), ("folder", s()),
        ]))),
        ("settings?", obj(&[
            ("recordEveryCampaign", opt(boolean())), ("autoSave", opt(boolean())), ("saveFolder", opt(s())), ("showAfterSave?", opt(boolean())), ("startWithBattlePlan?", opt(boolean())), ("startWithWindows?", opt(boolean())), ("gameUserFolder?", opt(s())), ("unread?", strings()),
        ])),
        ("problem?", obj(&[("title", s()), ("reason", opt(s())), ("details", opt(s()))])),
        ("buildWarning?", s()),
    ]);
    obj(&fields)
}

pub fn defs() -> Value {
    json!({
        "Time": obj(&[("hour", int()), ("date", opt(s())), ("shownDate?", opt(s()))]),
        "Target": { "anyOf": [
            reference("Node"),
            obj(&[("at", arr(num()))]),
            obj(&[("map", arr(num())), ("cameraMoved", boolean())]),
        ]},
        "Page": obj(&[("id", s()), ("title", s()), ("widgets", arr(obj(&[("n", int()), ("title", s()), ("body", s()), ("says?", s()), ("reason?", s()), ("control?", s())])))]),
        "Notes": obj(&[
            ("missing?", json!({ "anyOf": [obj(&[("notRecorded", int())]), obj(&[("partial", json!({ "type": "null" })), ("reason", int())])] })),
            ("refused?", obj(&[("notRecorded", int())])),
            ("unplaced?", int()),
            ("breakdown?", obj(&[("notRecorded", int())])),
        ]),
        "Reading": obj(&[
            ("hour", int()), ("date", opt(s())), ("shownDate?", opt(s())), ("shows?", int()), ("quality?", one_of(&["exact", "coarse", "beyond"])),
            ("notes?", reference("Notes")), ("rows?", arr(arr(reference("Cell")))), ("notRecorded?", int()),
        ]),
        "Occurrence": obj(&[
            ("position", int()), ("born", int()), ("date", opt(s())), ("id", int()), ("amended", opt(int())), ("cells", arr(reference("Cell"))),
            ("children", arr(obj(&[("hour", int()), ("date", opt(s())), ("cells", arr(reference("Cell")))]))),
        ]),
        "Gap": obj(&[("first", time()), ("last", opt(time())), ("kind", one_of(&["gap", "blind", "varies", "load"])), ("reason", int())]),
        "Cell": { "anyOf": [
            { "type": ["number", "string", "null"] },
            obj(&[("partial", json!({ "type": ["number", "string"] })), ("reason", int())]),
            obj(&[("atLeast", json!({ "type": ["number", "string"] })), ("reason", int())]),
            obj(&[("notRecorded", int())]),
            obj(&[("notApplicable", int())]),
            obj(&[("pending", int())]),
            { "type": "array", "items": { "anyOf": [
                { "type": "string" },
                obj(&[("partial", s()), ("reason", int())]),
                obj(&[("atLeast", s()), ("reason", int())]),
                obj(&[("notRecorded", int())]),
                obj(&[("notApplicable", int())]),
                obj(&[("pending", int())]),
            ]}},
        ]},
        "Node": obj(&[("ref", s()), ("role", s()), ("name", s()), ("value?", s()), ("box", arr(num())), ("depth", int()), ("actions?", strings()), ("state?", strings())]),
        "Ui": obj(&[("generation", int()), ("size", arr(num())), ("nodes", arr(reference("Node"))), ("truncated", boolean()), ("next?", s())]),
        "Shot": obj(&[("path", s()), ("size", arr(int())), ("bytes", int()), ("generation", int()), ("png?", s())]),
        "State": obj(&[
            ("session?", s()), ("kind?", s()), ("location?", s()), ("settingsSection?", opt(s())),
            ("recording?", opt(obj(&[("path", s()), ("name", s()), ("branch", int()), ("first", time()), ("last", time())]))),
            ("playhead?", opt(obj(&[("hour", int()), ("date", opt(s())), ("shownDate?", opt(s()))]))),
            ("playing?", boolean()), ("speed?", obj(&[("level", opt(int())), ("hoursPerSecond", num())])),
            ("page?", opt(reference("Page"))),
            ("pages?", arr(obj(&[("id", s()), ("title", s())]))),
            ("expanded?", opt(int())), ("menu?", opt(obj(&[("widget", int()), ("menu", s())]))),
            ("details?", arr(obj(&[("id", int()), ("subject", s()), ("title", s())]))),
            ("map?", opt(obj(&[("open", boolean()), ("camera", opt(obj(&[("x", num()), ("z", num()), ("height", num())]))), ("failed?", s())]))),
            ("notices?", arr(obj(&[("kind", s()), ("text", s())]))),
            ("dialog?", opt(obj(&[("title", opt(s())), ("detail", opt(s()))]))), ("loading?", strings()), ("agent?", obj(&[("lease", boolean())])),
            ("path?", s()), ("unstable?", boolean()),
        ]),
        "Envelope": obj(&[("schemaVersion", int()), ("ok", boolean()), ("command", s()), ("unstable?", boolean()), ("result?", any()), ("error?", reference("Error")), ("warnings?", arr(obj(&[("code", s()), ("message", s())]))), ("session?", s())]),
        "Error": obj(&[("code", s()), ("class", json!({ "enum": Class::ALL.iter().map(|class| class.name()).collect::<Vec<_>>() })), ("message", s()), ("hint?", s()), ("details?", any())]),
    })
}

pub(crate) const COMMON_ERRORS: [(&str, Class, &str); 7] = [
    ("args.missing", Class::Usage, "a needed argument is missing"),
    ("args.unknown", Class::Usage, "the command has no such argument"),
    ("args.invalid", Class::Usage, "an argument has a value it can't take, or two arguments conflict"),
    ("schema.older", Class::Failed, "the caller pinned an older schema version than this program serves"),
    ("schema.newer", Class::Failed, "the caller pinned a newer schema version than this program serves"),
    ("request.cancelled", Class::Failed, "the caller cancelled the request"),
    ("internal", Class::Failed, "BattlePlan itself went wrong; the message says how"),
];

const APP_ERRORS: [(&str, Class, &str); 2] = [
    ("gpu.lost", Class::Failed, "the graphics device stopped answering"),
    ("write.failed", Class::Failed, "a picture or snapshot could not be written to the session's folder"),
];

const RECORDER_ERRORS: [(&str, Class, &str); 2] = [
    ("recorder.unreachable", Class::Unavailable, "the tray app is running but didn't answer"),
    ("recorder.pipe", Class::Failed, "the tray app's control pipe has no name on this account"),
];

const RECORDING_ERRORS: [(&str, Class, &str); 5] = [
    ("recording.notFound", Class::Usage, "no file is at that path"),
    ("recording.notARecording", Class::Usage, "the file is not a .battleplan recording"),
    ("recording.olderFormat", Class::Failed, "the recording is in an older format this BattlePlan does not open"),
    ("recording.newerFormat", Class::Failed, "the recording was written by a newer BattlePlan"),
    ("recording.unreadable", Class::Failed, "the recording could not be read"),
];

const SESSION_ERRORS: [(&str, Class, &str); 15] = [
    ("gpu.unavailable", Class::Failed, "the headless session found no graphics adapter it could use"),
    ("timeout", Class::Timeout, "the session didn't answer in time"),
    ("session.failedToStart", Class::Failed, "the headless session couldn't start; details name its log"),
    ("session.ended", Class::Failed, "the session stopped while it ran this command; what it had open is gone, and details name its log"),
    ("session.pipe", Class::Failed, "the session's pipe has no name on this account"),
    ("agent.folder", Class::Failed, "BattlePlan's agent folder can't be used"),
    ("window.folder", Class::Failed, "the window's data folder isn't known"),
    ("window.pipe", Class::Failed, "the window's control pipe has no name on this account"),
    ("window.launch", Class::Failed, "the BattlePlan window couldn't be started"),
    ("session.unknown", Class::Unavailable, "no session with that id is running"),
    ("session.stale", Class::Unavailable, "the session runs another BattlePlan build; stop it"),
    ("session.busy", Class::Busy, "the session's queue didn't reach this request in time"),
    ("window.notOpen", Class::Unavailable, "no BattlePlan window is open on the data folder"),
    ("window.otherAgent", Class::Busy, "another agent holds the window"),
    ("window.stoppedByUser", Class::Refused, "the user pressed Stop on the Agent chip; don't retry"),
];

macro_rules! errors {
    ($($list:expr),* $(,)?) => {{
        static ALL: LazyLock<Vec<(&'static str, Class, &'static str)>> = LazyLock::new(|| {
            let mut all = Vec::new();
            $(all.extend_from_slice(&$list);)*
            all
        });
        ALL.as_slice()
    }};
}

const SIMULATOR_ERRORS: [(&str, Class, &str); 4] = [
    ("simulator.noGame", Class::Unavailable, "no game folder is set"),
    ("simulator.unread", Class::Failed, "the game's ships could not be read"),
    ("data.unreadable", Class::Failed, "the recorded fleets and battles could not be read"),
    ("hour.outside", Class::Usage, "the hour is outside the history read"),
];
const SIMULATOR_SETUP_ERRORS: [(&str, Class, &str); 3] = [
    ("simulator.setup", Class::Usage, "the code or file could not be read, or holds something else"),
    ("simulator.navy", Class::Usage, "the country or start year has no navy to read"),
    ("simulator.battle", Class::Usage, "the recording holds no such battle"),
];
const SIMULATOR_FIGHT_ERRORS: [(&str, Class, &str); 1] = [("simulator.missing", Class::Usage, "the game and its mods don't have some of what the battle uses")];
const PATH_ERRORS: [(&str, Class, &str); 5] = [
    ("path.exists", Class::Refused, "--out exists; add --overwrite to replace it"),
    ("path.protected", Class::Refused, "--out is inside the game, the Paradox folder, the user's BattlePlan data or the agent folder"),
    ("path.extension", Class::Refused, "--out has the wrong extension for this command"),
    ("path.isRecording", Class::Refused, "--out is a recording; BattlePlan never writes into one"),
    ("write.failed", Class::Failed, "the file could not be written"),
];

const REFUSED: (&str, Class, &str) = ("app.refused", Class::Usage, "the app doesn't allow that change; the message gives its words, and nothing changed");
const NEEDS_FILE: (&str, Class, &str) = ("ui.needsFile", Class::Usage, "it opens a file window, which an agent can't use; give the path with --file");

const UI_ERRORS: [(&str, Class, &str); 6] = [
    ("ui.offScreen", Class::Usage, "the point is outside the frame"),
    ("map.notOpen", Class::Usage, "a map: target needs the map open and showing; `app show map`"),
    ("ui.notFound", Class::Usage, "nothing has that accessible name; the nearest names are in details"),
    ("ui.ambiguous", Class::Usage, "several nodes have that name; narrow with --role or --within, or use a ref"),
    ("ui.stale", Class::Usage, "the ref is from an older UI generation; run `app ui` again"),
    ("window.userActive", Class::Busy, "the user used the window in the last 2 seconds"),
];

const DATA_ERRORS: [(&str, Class, &str); 11] = [
    ("data.notRecorded", Class::Failed, "the recording holds nothing for this dataset at the hour asked"),
    ("data.notUpToDate", Class::Failed, "the recording's analytics are not up to date for this dataset"),
    ("data.unreadable", Class::Failed, "the recorded data could not be read"),

    ("dataset.unknown", Class::Usage, "no dataset has that name; the nearest are in details"),
    ("param.unknown", Class::Usage, "the dataset has no such parameter"),
    ("param.choice", Class::Usage, "the parameter can't take that value"),
    ("column.unknown", Class::Usage, "the dataset has no such column"),
    ("hour.outside", Class::Usage, "the hour is outside the history read"),
    ("branch.unknown", Class::Usage, "the recording holds no such history"),
    ("join.invalid", Class::Usage, "--join takes CHILD:PARENT history numbers"),
    ("facts.notGiven", Class::Failed, "the recording was written without a fact this read needs"),
];

const EXPORT_ERRORS: [(&str, Class, &str); 7] = [
    ("join.invalid", Class::Usage, "--join takes CHILD:PARENT history numbers"),
    ("target.invalid", Class::Usage, "--target takes map, page:PAGE or widget:PAGE/N"),
    ("options.invalid", Class::Usage, "an option has a value it can't take, or two options conflict"),
    ("hour.outside", Class::Usage, "the hour is outside the history read"),
    ("gpu.unavailable", Class::Failed, "no graphics adapter can draw the map"),
    ("encoder.unavailable", Class::Failed, "the video encoder is missing (Windows N needs the Media Feature Pack)"),
    ("export.failed", Class::Failed, "the export stopped; the message says why"),
];


fn dev(name: &'static str, summary: &'static str, notes: &'static str, example: &'static str) -> Command {
    Command {
        name,
        group: Group::Dev,
        summary,
        effect: Effect::Read,
        runs: Runs::Here,
        args: vec![Arg { name: "args", kind: Kind::Rest, repeat: true, required: false, positional: true, range: Range::Any, help: "the tool's own arguments, passed through unchanged" }],
        actions: &[],
        result: || obj(&[("exitCode", opt(int())), ("output?", s()), ("stderr?", s())]),
        errors: &[("dev.failed", Class::Failed, "the tool failed; the message gives its words")],
        notes,
        example,
    }
}

const UNSTABLE: &str = "Developer tool: no JSON stability promise. The tool's own output streams unchanged, then one envelope line marked \"unstable\": true.";

pub(crate) const WIDGET_STATES: &[&str] = &["default", "compact", "hover", "expanded", "playing"];

fn widgets() -> Command {
    Command {
        name: "dev widgets",
        group: Group::Dev,
        summary: "Pictures every dashboard widget, or the ones named, in every state: one folder of crops per widget, an index and a manifest.",
        effect: Effect::WritesFile,
        runs: Runs::Here,
        args: vec![
            RECORDING,
            Arg::flag("out", Kind::Path, "the folder to write: new or empty, or an earlier run's with --overwrite").required(),
            Arg::switch("overwrite", "replace the files an earlier run wrote into --out"),
            Arg::flag("hour", Kind::When, "the hour pictured in every state (default a week before the history's last, so playback has room)"),
            Arg::flag("also-hour", Kind::When, "another hour, pictured in default, hover and expanded").repeated(),
            Arg::flag("country", Kind::Text, "another header country by tag, pictured in default, hover and expanded").repeated(),
            Arg::flag("page", Kind::Text, "only this page, by id or title").repeated(),
            Arg::flag("widget", Kind::Text, "only this widget: PAGE/N or its exact title").repeated(),
            Arg::flag("scheme", Kind::Choice(&["dark", "light"]), "colour schemes (default dark, light); the first pictures every state").repeated(),
            Arg::flag("state", Kind::Choice(WIDGET_STATES), "states pictured (default all)").repeated(),
            Arg::flag("size", Kind::Size(LARGEST_FRAME), "WxH frame, up to 7680x4320 (default 1920x1080); pages grow taller until every widget shows"),
            Arg::flag("scale", Kind::Number, "pixels per point (default 1)").within(Range::Above(0.0)),
            Arg::flag("parallel", Kind::Int, "headless sessions at once (default 6)").within(Range::AtLeast(1.0)),
            BRANCH,
            Arg::flag("game", Kind::Path, "the game install, read for art only (default found as Settings > Folders finds it)"),
            Arg::flag("user", Kind::Path, "the Paradox user folder, read for art only (default found the same way)"),
        ],
        actions: &[],
        result: || obj(&[
            ("out", s()), ("index", s()), ("manifest", s()), ("widgets", int()), ("files", int()), ("seconds", num()), ("sessions", int()),
            ("hour", time()), ("recording", obj(&[("path", s()), ("rebuiltCopy", boolean())])),
            ("unpictured", arr(obj(&[("widget", s()), ("title", s()), ("file", s()), ("reason", s())]))), ("unpicturedTotal", int()),
        ]),
        errors: errors!(
            RECORDING_ERRORS,
            [
                ("path.exists", Class::Refused, "--out holds files; add --overwrite to replace an earlier run's"),
                ("path.protected", Class::Refused, "--out is inside the game, the Paradox folder, the user's BattlePlan data or the agent folder"),
                ("path.isRecording", Class::Refused, "--out is a recording"),
                ("write.failed", Class::Failed, "a file could not be written"),
                ("hour.outside", Class::Usage, "the hour is outside the history"),
                ("branch.unknown", Class::Usage, "the recording holds no such history"),
                ("page.unknown", Class::Usage, "no page has that id or title"),
                ("widget.unknown", Class::Usage, "no widget is PAGE/N or has that title"),
                ("session.failedToStart", Class::Failed, "no headless session could start; details name its log"),
                ("request.cancelled", Class::Failed, "the caller cancelled the run"),
            ],
        ),
        notes: "Developer tool: no JSON stability promise; the reply is one envelope marked \"unstable\": true.\n\
Each widget gets <out>/<page>-<nn>-<title>/ holding <state>[-<frame>][-<view>]-<scheme>.png: default and compact (every widget at its least size) in each scheme, \
hover-a and hover-b (the pointer at 40%,30% and 50%,55% of the widget, with its card) in each scheme, expanded (the whole frame) and playing-a and playing-b \
(2.5 s into playback and 0.7 s later) in the first scheme. Each --country and --also-hour adds default, hover-a and expanded in the first scheme, named by the \
tag or the date. index.md says what each file shows; manifest.json lists every widget (page, placement, title, kind, view) and file (state, scheme, country, hour).\n\
A widget-state that failed, showed loading, waiting or its spinner, lay outside the frame or was still moving when pictured is listed under unpictured with the reason, never left as a blank picture.\n\
The recording is never written: one whose analytics are stale for this build is pictured from a rebuilt copy in the agent folder.\n\
Pages run as jobs in --parallel headless sessions; every page with both schemes, one extra country and every state (114 widgets, about 1,600 files) took 2.5 minutes on a 16-core machine with an RTX 5090.",
        example: "dev widgets spain.battleplan --out C:\\review\\widgets --country ENG",
    }
}

fn widgets_job() -> Command {
    Command {
        name: "dev widgets-job",
        group: Group::Hidden,
        summary: "One page of a `dev widgets` run, inside the headless session that pictures it.",
        effect: Effect::DrivesApp,
        runs: Runs::App,
        args: vec![Arg::flag("plan", Kind::Text, "the job, as `dev widgets` writes it").required(), SESSION],
        actions: &[],
        result: any,
        errors: &[],
        notes: "",
        example: "dev widgets-job --plan {} --session widgets-1",
    }
}

fn developer() -> Vec<Command> {
    let mut record = dev(
        "dev record",
        "Records the running game standalone into --out only (for development, smoke tests, benchmarks and oracle cases).",
        "Developer tool: no JSON stability promise. The tool's own output streams unchanged, then one envelope line marked \"unstable\": true.\nArguments: --out DIR (required) [--user-dir DIR] [--cache-dir DIR, default DIR\\cache] [--once] [--capture-mode full|map] [--no-game-score] [--disable-operation-outcomes] [--disable-politics-capture] [--alloc-fault PHASE:ORDINAL[:HOURS]]\nRefused while the tray app is recording, so it never fights the user's live session.",
        "dev record --out C:\\captures\\run1 --once",
    );
    record.effect = Effect::Records;
    record.errors = &[
        ("dev.outRequired", Class::Usage, "standalone recording writes only into --out, so --out is required"),
        ("recorder.trayRecording", Class::Busy, "the tray app is recording; standalone recording would fight the user's live session"),
        ("dev.failed", Class::Failed, "the recorder failed; the message gives its words"),
    ];
    vec![
        record,
        dev("dev detach", "Asks a standalone recorder writing into --out to stop and save.", UNSTABLE, "dev detach --out C:\\captures\\run1"),
        dev("dev refresh", "Asks a standalone recorder writing into --out to refresh its content.", UNSTABLE, "dev refresh --out C:\\captures\\run1"),
        dev("dev finalize", "Finalizes a standalone session's spool into recordings in --out.", UNSTABLE, "dev finalize C:\\captures\\run1\\session-7 --out C:\\captures\\run1"),
        dev("dev inspect", "Prints a recording's raw header, identity, sessions and runs (or characters with --characters --hour --branch).", UNSTABLE, "dev inspect spain.battleplan"),
        dev("dev commands", "Prints the player commands a recording holds.", UNSTABLE, "dev commands spain.battleplan"),
        dev("dev features", "Prints the spool journal features this build writes.", UNSTABLE, "dev features"),
        dev("dev clock", "Reads the game's clock and the local country read-only as JSON lines, one per line read on stdin.", UNSTABLE, "dev clock --pid 1234"),
        dev("dev derived", "Rebuilds and checks a recording's derived forms.", UNSTABLE, "dev derived spain.battleplan"),
        dev("dev sizes", "Reports what each part of a recording costs on disk.", UNSTABLE, "dev sizes spain.battleplan"),
        dev("dev metrics", "Reports a recording's capture metrics.", UNSTABLE, "dev metrics spain.battleplan"),
        dev("dev oracle", "Runs recorder oracle cases.", UNSTABLE, "dev oracle spain.battleplan spain.hoi4 --hour 1000"),
        dev("dev movement-oracle", "Runs the movement oracle.", UNSTABLE, "dev movement-oracle --report movement.json"),
        dev("dev ship-name-witness", "Runs the ship-name witness.", UNSTABLE, "dev ship-name-witness --paused --hour 1000 --branch 0"),
        widgets(),
        widgets_job(),
    ]
}

pub static COMMANDS: LazyLock<Vec<Command>> = LazyLock::new(|| {
    let mut all = vec![
        Command {
            name: "schema",
            group: Group::Discovery,
            summary: "Prints the machine-readable contract: every command, its arguments, result schema, errors and exit codes.",
            effect: Effect::Read,
            runs: Runs::Here,
            args: vec![Arg::spot("command", Kind::Text, "only these commands, e.g. `data read` (each as one argument or its words)").optional().repeated()],
            actions: &[],
            result: || obj(&[
                ("schemaVersion", int()), ("build", s()), ("exitCodes?", json!({ "type": "object" })), ("cellStates?", strings()), ("effects?", json!({ "type": "object" })), ("globalArgs?", json!({ "type": "object" })), ("$defs?", json!({ "type": "object" })),
                ("commands", arr(obj(&[
                    ("name", s()), ("summary", s()), ("effect", s()), ("args", json!({ "type": "object" })), ("positional", strings()), ("exclusive?", arr(strings())), ("needsOneOf?", strings()), ("result", json!({ "type": "object" })),
                    ("errors", arr(obj(&[("code", s()), ("class", s()), ("meaning", s())]))), ("notes?", s()), ("example", strings()), ("unstable", boolean()),
                ]))),
            ]),
            errors: &[("command.unknown", Class::Usage, "no command has that name")],
            notes: "The whole document is large; ask for the commands you need.",
            example: "schema data read",
        },
        Command {
            name: "simulator setup",
            group: Group::Simulator,
            summary: "Makes a naval battle to simulate, as JSON to edit and a code to share.",
            effect: Effect::Read,
            runs: Runs::Here,
            args: vec![Arg { help: "a BPN1 code, a JSON file, a fleet, `FLEET vs FLEET` (yours first; a fleet is TAG:YEAR, a ready-made enemy or a code) or `battle N` of the recording", ..SETUP }, MODS, READ_AT],
            actions: &[],
            result: || obj(&[("held", any()), ("code", s())]),
            errors: errors!(RECORDING_ERRORS, SIMULATOR_ERRORS, SIMULATOR_SETUP_ERRORS),
            notes: "TAG:YEAR is a country's navy at a start of the game, such as GER:1936. `simulator catalogue` lists the ready-made enemies and a recording's battles.",
            example: "simulator setup battle.json",
        },
        Command {
            name: "simulator run",
            group: Group::Simulator,
            summary: "Fights a naval battle many times with the game's maths: win chance, losses and why.",
            effect: Effect::Read,
            runs: Runs::Here,
            args: vec![
                Arg { help: "as simulator_setup takes", ..SETUP },
                MODS,
                READ_AT,
                Arg::flag("battles", Kind::Int, "at most this many").within(Range::AtLeast(1.0)),
                Arg::switch("full", "add each hour, every battle's losses and the settings used"),
            ],
            actions: &[],
            result: || obj(&[("report", battle_report()), ("code", s())]),
            errors: errors!(RECORDING_ERRORS, SIMULATOR_ERRORS, SIMULATOR_SETUP_ERRORS, SIMULATOR_FIGHT_ERRORS),
            notes: "Side 0 is yours. Without --battles it fights until the result is steady.",
            example: "simulator run battle.json",
        },
        Command {
            name: "simulator search",
            group: Group::Simulator,
            summary: "Finds the best fleet for a goal by changing yours within limits and fighting each one.",
            effect: Effect::Read,
            runs: Runs::Here,
            args: vec![
                Arg { help: "as simulator_setup takes", ..SETUP },
                MODS,
                READ_AT,
                Arg::flag("side", Kind::Choice(&["own", "enemy"]), "the side to improve"),
                Arg::flag("goal", Kind::Choice(&["trade", "win-chance", "fewest-losses", "capitals-sunk", "convoys-sunk", "cheapest-win"]), "default trade: production sunk per production lost"),
                Arg::flag("change", Kind::ListOf(&["numbers", "designs", "orders", "doctrine", "research", "admiral", "spirits"]), "what it may change (default numbers, designs, orders)"),
                Arg::flag("most", Kind::Pairs, "limits: production, experience, year, admiral").repeated(),
                Arg::flag("against", Kind::List, "more ready-made enemies to test against"),
                Arg::flag("fleets", Kind::Int, "how many to try (default 500)").within(Range::AtLeast(1.0)),
            ],
            actions: &[],
            result: || {
                let score = || obj(&[("cost", num()), ("lost", num()), ("enemyLost", num()), ("win", num()), ("capitalsSunk", num()), ("convoysSunk", num())]);
                let change = obj(&[("what", s()), ("before", s()), ("after", s())]);
                let found = obj(&[("score", score()), ("against", arr(arr(any()))), ("changes", arr(change)), ("experience", int()), ("code", s())]);
                obj(&[("tried", int()), ("battles", int()), ("yours", score()), ("best", arr(found))])
            },
            errors: errors!(RECORDING_ERRORS, SIMULATOR_ERRORS, SIMULATOR_SETUP_ERRORS, SIMULATOR_FIGHT_ERRORS, [("simulator.noShips", Class::Usage, "the side to improve has no ships that can fight")]),
            notes: "--most production=20000 caps what the fleet costs (default what it costs now), experience the navy experience spent, year the research and admiral the admiral's level.",
            example: "simulator search battle.json --goal win-chance",
        },
        Command {
            name: "simulator catalogue",
            group: Group::Simulator,
            summary: "Lists the ships, parts, research and enemies to simulate with, and a recording's fleets and battles.",
            effect: Effect::Read,
            runs: Runs::Here,
            args: vec![Arg::flag("fields", Kind::List, "only these lists (all of them is large)"), MODS, READ_AT],
            actions: &[],
            result: || {
                let lists = ["countries?", "hulls?", "planes?", "designers?", "technologies?", "grandDoctrines?", "tracks?", "subdoctrines?", "spirits?", "traits?", "terrains?", "parts?", "medals?", "aces?", "enemies?"].map(|list| (list, arr(any())));
                let battle = obj(&[("startHour", int()), ("endHour", int()), ("region", s()), ("sides", arr(strings())), ("ships", arr(int())), ("sunk", arr(int())), ("convoys", boolean())]);
                let fleet = obj(&[("id", int()), ("tag", s()), ("country", s()), ("name", s()), ("mission", opt(s())), ("ships", int()), ("region", opt(s()))]);
                let recorded = obj(&[("branch", int()), ("hour", int()), ("fleets", arr(fleet)), ("battles", arr(battle)), ("fleetGaps", strings()), ("battleGaps", strings())]);
                let mut fields = vec![("content?", s()), ("years?", arr(int())), ("modules?", any()), ("upgrades?", any()), ("labels?", any()), ("notes?", strings()), ("bonuses?", strings()), ("recorded?", recorded)];
                fields.extend(lists);
                obj(&fields)
            },
            errors: errors!(RECORDING_ERRORS, SIMULATOR_ERRORS),
            notes: "With --recording, `recorded` holds its fleets at --hour (default the last) and all its naval battles, numbered from 0 for `battle N`. `fleetGaps` and `battleGaps` say what the recording lacks for those lists.",
            example: "simulator catalogue --fields hulls,modules",
        },
        Command {
            name: "library list",
            group: Group::Library,
            summary: "Lists the recordings in the library folder (names and headers only).",
            effect: Effect::Read,
            runs: Runs::Here,
            args: vec![Arg::flag("folder", Kind::Path, "list this folder (default the folder the app's library lists)"), LIMIT, AFTER],
            actions: &[],
            result: || obj(&[("folder", s()), ("recordings", arr(obj(&[("path", s()), ("name", s()), ("id", s()), ("bytes", int()), ("modified", opt(s())), ("unread?", s())]))), ("truncated", boolean()), ("next?", s())]),
            errors: &[("library.noFolder", Class::Unavailable, "no library folder is set and none was given"), ("library.unreadable", Class::Failed, "the folder could not be listed")],
            notes: "",
            example: "library list --limit 20",
        },
        Command {
            name: "recording info",
            group: Group::Library,
            summary: "Describes one recording: format, campaign, game build, mod stack, DLC, sessions, recorded span and whether its analytics are up to date.",
            effect: Effect::Read,
            runs: Runs::SessionOptional,
            args: vec![RECORDING, Arg::flag("fields", Kind::List, "only these top-level fields"), SESSION_WARM],
            actions: &[],
            result: || obj(&[
                ("path?", s()), ("bytes?", int()), ("format?", int()), ("revision?", int()), ("campaign?", obj(&[("id", s())])),
                ("game?", obj(&[("build", s()), ("language", s())])), ("modStack?", arr(obj(&[("id", s()), ("name", s()), ("version", s())]))),
                ("dlc?", strings()), ("captureMode?", s()), ("sessions?", arr(obj(&[("id", int()), ("build", s())]))),
                ("span?", opt(obj(&[("first", time()), ("last", time())]))), ("branches?", int()), ("mainBranch?", opt(int())), ("contentVerified?", boolean()), ("contentWithheld?", opt(s())),
                ("analytics?", obj(&[("state", one_of(&["current", "updating", "stale", "thisSessionOnly", "stillRecording", "notUpdated"])), ("staleGroups?", int()), ("totalGroups?", int()), ("reason?", s()), ("error?", s())])),
            ]),
            errors: &RECORDING_ERRORS,
            notes: "With --fields the reply holds only the fields asked for.",
            example: "recording info spain.battleplan",
        },
        Command {
            name: "recording branches",
            group: Group::Library,
            summary: "Lists a recording's histories (branches) with their spans, parents, candidate parents and unrecorded gaps.",
            effect: Effect::Read,
            runs: Runs::SessionOptional,
            args: vec![RECORDING, JOIN, SESSION_WARM],
            actions: &[],
            result: || obj(&[
                ("main", opt(int())),
                ("branches", arr(obj(&[
                    ("number", int()), ("main", boolean()), ("start", time()), ("end", time()), ("recordedHours", int()),
                    ("joins", arr(obj(&[("child", int()), ("parent", int()), ("at", time()), ("evidence", s()), ("candidates", arr(obj(&[("run", int()), ("span", obj(&[("first", time()), ("last", time())]))])))]))),
                    ("gaps", arr(obj(&[("first", time()), ("last", time()), ("reason", int())]))),
                ]))),
                ("reasons", strings()),
            ]),
            errors: errors!(RECORDING_ERRORS, [("join.invalid", Class::Usage, "--join takes CHILD:PARENT history numbers")]),
            notes: "A branch's number is what --branch takes everywhere; a join's child and candidate runs are what --join CHILD:PARENT takes.",
            example: "recording branches spain.battleplan",
        },
        Command {
            name: "recording edit",
            group: Group::Library,
            summary: "Renames a recording's file or sets the flag its campaign shows.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: vec![RECORDING, Arg::flag("name", Kind::Text, "the new file name, without .battleplan"), Arg::flag("flag", Kind::Text, "a country tag, or none to follow the country shown"), SESSION],
            actions: &[],
            result: || obj(&[("path", s()), ("name", opt(s())), ("flag", opt(s()))]),
            errors: errors!(RECORDING_ERRORS, [REFUSED, ("recording.notChanged", Class::Failed, "the recording could not be changed; the message says why")]),
            notes: "A rename changes the file itself, from a headless session too. A flag set in a headless session is that session's own.",
            example: "recording edit spain.battleplan --name \"Spain 1936\"",
        },
        Command {
            name: "data datasets",
            group: Group::Data,
            summary: "Lists the datasets a recording can be read through.",
            effect: Effect::Read,
            runs: Runs::Here,
            args: vec![Arg::flag("match", Kind::Text, "only names or titles containing this"), Arg::flag("kind", Kind::Choice(&["table", "series", "history", "log"]), "only this kind")],
            actions: &[],
            result: || obj(&[("datasets", arr(obj(&[("name", s()), ("title", s()), ("kind", s()), ("version", int()), ("cadence", s()), ("parameters", int())])))]),
            errors: &[],
            notes: "`data describe DATASET` gives one dataset's parameters and columns.",
            example: "data datasets --match manpower",
        },
        Command {
            name: "data describe",
            group: Group::Data,
            summary: "Describes one dataset: its key, parameters with their choices, and columns with kind, unit and decimals.",
            effect: Effect::Read,
            runs: Runs::Here,
            args: vec![Arg::spot("dataset", Kind::Text, "a dataset name from `data datasets`")],
            actions: &[],
            result: || obj(&[
                ("name", s()), ("title", s()), ("kind", s()), ("version", int()), ("cadence", s()), ("content", boolean()), ("key", s()), ("missing", s()),
                ("parameters", arr(obj(&[("name", s()), ("default", s()), ("choices", strings()), ("meaning", s())]))),
                ("columns", arr(obj(&[("key", s()), ("label", s()), ("kind", s()), ("unit", opt(s())), ("decimals", int()), ("family", boolean()), ("indexed", boolean()), ("meaning", s())]))),
            ]),
            errors: &[("dataset.unknown", Class::Usage, "no dataset has that name; the nearest are in details")],
            notes: "",
            example: "data describe world.countries",
        },
        Command {
            name: "data read",
            group: Group::Data,
            summary: "Reads one dataset from a recording, at one game hour or over a range.",
            effect: Effect::Read,
            runs: Runs::SessionOptional,
            args: [reading_args(true), vec![Arg::flag("format", Kind::Choice(&["json", "csv"]), "csv returns the reading as CSV text in result.csv (default json)")]].concat(),
            actions: &[],
            result: || json!({ "anyOf": [
                obj(&[
                    ("recording", s()), ("branch", int()), ("dataset", s()), ("instance", s()), ("kind", s()), ("version", int()), ("from", time()), ("to", time()),
                    ("columns?", arr(obj(&[("key", s()), ("label", s()), ("kind", s()), ("unit", opt(s())), ("decimals", int())]))),
                    ("reasons", strings()),
                    ("readings?", arr(reference("Reading"))), ("occurrences?", arr(reference("Occurrence"))), ("runFields?", strings()), ("runs?", arr(arr(json!({ "type": ["integer", "boolean", "null"] })))),
                    ("runDates?", arr(arr(opt(s())))), ("gaps?", arr(reference("Gap"))), ("asOf?", time()), ("count?", reference("Cell")), ("hidden?", obj(&[("count", int()), ("reason", int())])), ("note?", s()), ("unmatchedKeys?", strings()), ("truncated", boolean()), ("next?", s()),
                ]),
                obj(&[("format", s()), ("csv", s()), ("unmatchedKeys?", strings())]),
            ]}),
            errors: errors!(DATA_ERRORS, [("session.replyTooLarge", Class::Failed, "the session reply exceeds 256 MiB; use smaller pages or data export")], RECORDING_ERRORS),
            notes: "Tables and series: readings[].rows are [key, name, ...cells] in the order of columns. Logs: occurrences born in the hours asked, as known at the last; `hidden` counts the ones in this page left out because the game never shows them (--show-hidden includes them). Histories: runs open at any hour asked.\nA recorded value is a bare number or string; anything else names why: {\"notRecorded\":i} {\"partial\":v,\"reason\":i} {\"atLeast\":v,\"reason\":i} {\"notApplicable\":i} {\"pending\":i}, where i indexes reasons. A list cell is an array of text values, each a string or one of those states. A missing value is never 0 or blank.\nFor the whole result in a file, use `data export`.",
            example: "data read spain.battleplan land.army --hour 1939.9.1 --columns manpower --sort manpower --desc --limit 10",
        },
        Command {
            name: "data export",
            group: Group::Data,
            summary: "Writes one dataset's whole reading (no paging) to a .json or .csv file.",
            effect: Effect::WritesFile,
            runs: Runs::SessionOptional,
            args: {
                let mut args = reading_args(false);
                args.extend([Arg::flag("out", Kind::Path, "the .json or .csv file to write").required(), OVERWRITE]);
                args
            },
            actions: &[],
            result: || obj(&[("path", s()), ("bytes", int()), ("readings", int()), ("rows", int()), ("format", s()), ("unmatchedKeys?", strings())]),
            errors: errors!(DATA_ERRORS, PATH_ERRORS, RECORDING_ERRORS),
            notes: "The file holds the same JSON as `data read` without a limit, or CSV with a state column.",
            example: "data export spain.battleplan world.countries --from 1936.1.1.12 --to 1937.1.1 --every 24 --out countries.csv",
        },
        Command {
            name: "render",
            group: Group::Export,
            summary: "Renders a map frame, a page or a widget of a recording at one hour to a PNG.",
            effect: Effect::WritesFile,
            runs: Runs::SessionOptional,
            args: {
                let mut args = vec![
                    RECORDING,
                    Arg::flag("target", Kind::Text, "map, page:PAGE or widget:PAGE/N").required(),
                    Arg::flag("hour", Kind::When, "the game hour or date drawn; a fractional hour draws in-between map motion").required(),
                    Arg::flag("out", Kind::Path, "the .png file to write").required(),
                    OVERWRITE,
                    Arg::flag("framing", Kind::Choice(&["fit", "full", "viewport"]), "for a page: the widgets that fit and read well (default), the whole page or the viewport"),
                ];
                args.extend(picture_args());
                args
            },
            actions: &[],
            result: || obj(&[("path", s()), ("bytes", int()), ("size", arr(int())), ("at", time()), ("target", s()), ("backend?", s()), ("leftOut?", strings())]),
            errors: errors!(EXPORT_ERRORS, PATH_ERRORS, RECORDING_ERRORS),
            notes: "Pages come from --data's saved pages, or from the session's pages with --session. `leftOut` names a page's widgets that had no room, as PAGE/N; --framing full draws them all.",
            example: "render spain.battleplan --target map --hour 1939.9.1 --out map.png",
        },
        Command {
            name: "export",
            group: Group::Export,
            summary: "Exports a recording's map, page or widget over a range as an MP4 video, or a GIF or WebP loop.",
            effect: Effect::WritesFile,
            runs: Runs::SessionOptional,
            args: {
                let mut args = vec![
                    RECORDING,
                    Arg::flag("target", Kind::Text, "map, page:PAGE or widget:PAGE/N").required(),
                    Arg::flag("from", Kind::When, "the first game hour or date").required(),
                    Arg::flag("to", Kind::When, "the last game hour or date").required(),
                    Arg::flag("out", Kind::Path, "the .mp4, .gif or .webp file to write; the extension picks the format").required(),
                    OVERWRITE,
                    Arg::flag("framing", Kind::Text, "fit (default), full or viewport for a page; HOUR:X,Z,HEIGHT for the map, repeated for a Scripted Move").repeated(),
                    Arg::flag("fps", Kind::Int, "frames a second: 24, 30, 60 or 120 for video; 10, 15, 20 or 25 for a loop"),
                    Arg::flag("speed", Kind::Number, "game hours a second"),
                    Arg::switch("linear", "play at a constant speed"),
                    Arg::flag("cut-seconds", Kind::Number, "seconds each recording-gap card shows"),
                    Arg::flag("quality", Kind::Choice(&["standard", "high", "max"]), "video quality (default high)"),
                    Arg::switch("audio", "not available yet: exports are silent, so asking for sound is refused"),
                    Arg::flag("seam", Kind::Choice(&["end", "pingpong"]), "a loop's seam (default end)"),
                    Arg::flag("size-limit", Kind::Number, "megabytes the file must fit in"),
                    Arg::flag("follow", Kind::Text, "front, territory, unit:ID or unit:army:ID; needs --country"),
                    Arg::flag("country", Kind::Text, "the country --follow follows"),
                    Arg::flag("follow-zoom", Kind::Number, "zoom factor while following"),
                ];
                args.extend(picture_args());
                args
            },
            actions: &[],
            result: || obj(&[("path", s()), ("bytes", int()), ("format", s()), ("frames", int()), ("fps", int()), ("size", arr(int())), ("from", time()), ("to", time()), ("backend?", s()), ("leftOut?", strings())]),
            errors: errors!(EXPORT_ERRORS, PATH_ERRORS, RECORDING_ERRORS),
            notes: "Long exports take minutes: run them in the background, or raise your tool timeout. `export-video` is now `export`. `leftOut` names a page's widgets that had no room, as PAGE/N; --framing full draws them all.",
            example: "export spain.battleplan --target map --from 1936.1.1.12 --to 1939.9.1 --out campaign.mp4",
        },
        Command {
            name: "session start",
            group: Group::Session,
            summary: "Starts a headless session process and waits until its app is ready.",
            effect: Effect::Sessions,
            runs: Runs::Here,
            args: vec![
                Arg::spot("id", Kind::Text, "the session id, [a-z0-9-] up to 32 (default `default`)").optional(),
                Arg::switch("from-profile", "copy --data's settings, pages and notes into the session once; nothing is copied back"),
                Arg::flag("size", Kind::Size(LARGEST_FRAME), "WxH frame size, up to 7680x4320 (default 1500x950)"),
                Arg::flag("scale", Kind::Number, "pixels per point (default 1)").within(Range::Above(0.0)),
                Arg::flag("scheme", Kind::Choice(&["light", "dark"]), "colour scheme"),
                Arg::flag("idle", Kind::Int, "minutes without a request before it exits (default 15; 0 never)").within(Range::AtLeast(0.0)),
                Arg::switch("keep", "keep the session folder after it stops"),
            ],
            actions: &[],
            result: || obj(&[("id", s()), ("pid", int()), ("folder", s()), ("out", s()), ("size", arr(int())), ("scale", num()), ("idleMinutes", int()), ("gpu", gpu()), ("build", s()), ("started", s())]),
            errors: &[
                ("session.exists", Class::Usage, "a session with that id is already running"),
                ("session.idInvalid", Class::Usage, "ids are [a-z0-9-], up to 32, and not `window`"),
                ("gpu.unavailable", Class::Failed, "no graphics adapter could be used"),
                ("session.failedToStart", Class::Failed, "the session process stopped before it was ready; details name its log"),
                ("agent.folder", Class::Failed, "BattlePlan's agent folder can't be used"),
                ("timeout", Class::Timeout, "the session didn't become ready in time"),
            ],
            notes: "The first `app` command without --session starts `default` itself. A session exits after --idle minutes without a request.",
            example: "session start --from-profile",
        },
        Command {
            name: "session list",
            group: Group::Session,
            summary: "Lists running and crashed headless sessions, and whether the user's window is open.",
            effect: Effect::Read,
            runs: Runs::Here,
            args: vec![Arg::spot("id", Kind::Text, "only this session").optional()],
            actions: &[],
            result: || obj(&[
                ("sessions", arr(obj(&[("id", s()), ("pid", int()), ("state", s()), ("idleMinutes", int()), ("build", s()), ("folder", s()), ("started?", s()), ("busy?", boolean()), ("log?", s())]))),
                ("window", obj(&[("open", boolean()), ("lease?", boolean())])),
            ]),
            errors: &[("agent.folder", Class::Failed, "BattlePlan's agent folder can't be used")],
            notes: "",
            example: "session list",
        },
        Command {
            name: "session stop",
            group: Group::Session,
            summary: "Stops headless sessions and cleans up their folders (crashed ones too).",
            effect: Effect::Sessions,
            runs: Runs::Here,
            args: vec![Arg::spot("id", Kind::Text, "the sessions to stop").optional().repeated(), Arg::switch("all", "stop every session"), Arg::switch("keep", "keep their folders")],
            actions: &[],
            result: || obj(&[("stopped", strings()), ("kept", strings()), ("cleaned", strings())]),
            errors: &[("session.unknown", Class::Unavailable, "no session with that id"), ("session.busy", Class::Busy, "the session's folder is still in use"), ("agent.folder", Class::Failed, "the session's folder could not be cleaned up"), ("timeout", Class::Timeout, "the session didn't stop in time")],
            notes: "",
            example: "session stop --all",
        },
        Command {
            name: "app open",
            group: Group::App,
            summary: "Opens a recording in the app, at a history, hour and camera.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: act(vec![RECORDING, BRANCH, Arg::flag("hour", Kind::When, "open at this game hour or date"), Arg::flag("camera", Kind::Text, "X,Z,HEIGHT map camera"), JOIN, Arg::switch("launch", "with --session window: start battleplan.exe when no window is open")]),
            actions: &[],
            result: || settled(vec![("recording", obj(&[("path", s()), ("name", s()), ("branch", int()), ("first", time()), ("last", time())])), ("playhead", opt(time()))]),
            errors: errors!(RECORDING_ERRORS, [("join.invalid", Class::Usage, "--join requires a valid CHILD:PARENT history choice"), ("branch.unknown", Class::Usage, "no such history"), ("hour.outside", Class::Usage, "the hour is outside the history")]),
            notes: "",
            example: "app open spain.battleplan --hour 1939.9.1",
        },
        Command {
            name: "app playback",
            group: Group::App,
            summary: "Moves through time: seek, step, play or pause, and set the speed. With no action, reads the playhead.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: act(vec![
                Arg::flag("seek", Kind::When, "go to this game hour or date"),
                Arg::flag("step", Kind::Int, "step this many game hours forward (negative: back)"),
                Arg::switch("play", "start playing"),
                Arg::switch("pause", "pause"),
                Arg::flag("speed", Kind::Int, "a speed level from 1 to 5, as the app's speed buttons number them").within(Range::Between(1.0, 5.0)),
                Arg::flag("hours-per-second", Kind::Number, "a custom speed in game hours a second, from 0.25 to 1440").within(Range::Between(0.25, 1440.0)),
            ]),
            actions: &["seek", "step", "play", "pause", "speed", "hours-per-second"],
            result: || settled(vec![("playhead", opt(time())), ("playing", boolean()), ("speed", obj(&[("level", opt(int())), ("hoursPerSecond", num())])), ("branch", opt(int())), ("span", opt(obj(&[("first", time()), ("last", time())])))]),
            errors: &[("app.noRecording", Class::Usage, "no recording is open; `app open` one"), ("hour.outside", Class::Usage, "the hour is outside the history")],
            notes: "In a headless session time stands still between commands: --play starts playback and `app wait --seconds S` lets S seconds run.",
            example: "app playback --seek 1939.9.1 --play --speed 3",
        },
        Command {
            name: "app show",
            group: Group::App,
            summary: "Shows the map, the analytics pages, one page, or Settings.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: act(vec![Arg::spot("place", Kind::Text, "map, analytics, page:PAGE or settings[:SECTION]")]),
            actions: &[],
            result: || settled(vec![("location", s()), ("page?", opt(reference("Page")))]),
            errors: &[("page.unknown", Class::Usage, "no page has that id or title"), ("section.unknown", Class::Usage, "Settings has no such section")],
            notes: "",
            example: "app show page:economy",
        },
        Command {
            name: "app widget",
            group: Group::App,
            summary: "Reads or changes one widget: its view, options, menus, expansion and drill-down. With no action, lists its settings and choices.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: act(vec![
                Arg::spot("widget", Kind::Text, "a placement number, PAGE/N, or an exact title. Window reads require the page to be showing"),
                Arg::flag("option", Kind::Pairs, "NAME=VALUE: set a widget option to one of its choices").repeated(),
                Arg::flag("title", Kind::Text, "rename the widget"),
                Arg::switch("no-title", "go back to the widget's own title"),
                Arg::flag("zoom", Kind::Int, "zoom level").within(Range::AtLeast(0.0)),
                Arg::switch("expand", "expand the widget"),
                Arg::switch("restore", "restore an expanded widget"),
                Arg::flag("campaign", Kind::PathOr("shown"), "compare: the .battleplan recording this widget reads, or `shown` for the one the page shows"),
                Arg::flag("menu", Kind::Choice(&["settings", "countries", "time", "view", "measure", "close"]), "open one of the widget's menus, or close it"),
                Arg::switch("reset", "reset the widget to its defaults"),
                Arg::switch("undo", "undo the last widget change"),
                Arg::switch("values", "add what the widget shows, as its semantic nodes say it"),
            ]),
            actions: &["option", "title", "no-title", "zoom", "campaign", "expand", "restore", "menu", "reset", "undo"],
            result: || settled(vec![("page", s()), ("n", int()), ("title", s()), ("view", s()), ("body", s()), ("says?", s()), ("reason?", s()), ("control?", s()), ("expanded", boolean()), ("campaign?", opt(s())), ("menu", opt(s())), ("options", arr(obj(&[("name", s()), ("label?", s()), ("value", any()), ("choices", strings())]))), ("values?", arr(obj(&[("role", s()), ("name", s()), ("hour", opt(int())), ("value", opt(s()))])))]),
            errors: errors!(RECORDING_ERRORS, [REFUSED, ("join.invalid", Class::Usage, "the compared recording no longer holds the history chosen for it"), ("widget.unknown", Class::Usage, "no widget matches"), ("widget.ambiguous", Class::Usage, "several widgets have that title"), ("widget.option", Class::Usage, "the widget has no such option or choice")]),
            notes: "To drill into a row, click it: `app click` with the row's name from `app ui`.",
            example: "app widget 3 --option metric=manpower",
        },
        Command {
            name: "app page",
            group: Group::App,
            summary: "Lists a dashboard page's widgets, or changes the page: add, rename, copy, order or delete it, and add, place or remove widgets.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: act(vec![
                Arg::spot("page", Kind::Text, "the page's id or title (default the page shown)").optional(),
                Arg::flag("new", Kind::Text, "add an empty page with this title"),
                Arg::flag("duplicate", Kind::Text, "copy the page under this title"),
                Arg::flag("rename", Kind::Text, "give the page this title"),
                Arg::flag("position", Kind::Int, "move it to this place in the page list, from 1").within(Range::AtLeast(1.0)),
                Arg::switch("delete", "delete the page"),
                Arg::switch("reset", "put a built-in page back as it came; a page you made becomes empty"),
                Arg::flag("add", Kind::Text, "KIND/VIEW: add this widget at the first free place").repeated(),
                Arg::flag("place", Kind::Pairs, "N=X,Y,W,H: put widget N there; X and W are parts of the width such as 1/3, Y and H rows").repeated(),
                Arg::flag("remove", Kind::Int, "remove the widget with this number").repeated(),
                Arg::switch("views", "add every widget that can be added, as KIND/VIEW"),
            ]),
            actions: &["new", "duplicate", "rename", "position", "delete", "reset", "add", "place", "remove"],
            result: || settled(vec![
                ("page", obj(&[("id", s()), ("title", s())])), ("position", opt(int())),
                ("widgets", arr(obj(&[("n", int()), ("view", s()), ("place", s()), ("title", opt(s()))]))),
                ("views?", arr(obj(&[("view", s()), ("title", s()), ("category", s())]))),
            ]),
            errors: &[REFUSED, ("page.unknown", Class::Usage, "no page has that id or title"), ("page.editing", Class::Busy, "the page is open for editing in the app"), ("view.unknown", Class::Usage, "no widget is KIND/VIEW; the nearest are in details"), ("widget.unknown", Class::Usage, "the page has no widget with that number")],
            notes: "Options, title and compared campaign of one widget are `app widget`.",
            example: "app page economy --place 3=0,0,1/2,4",
        },
        Command {
            name: "app settings",
            group: Group::App,
            summary: "Lists the app's settings with their values and choices, or changes them with --set.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: act(vec![Arg::flag("set", Kind::Pairs, "NAME=VALUE for a setting listed here").repeated(), Arg::flag("match", Kind::Text, "only settings whose name contains this")]),
            actions: &["set"],
            result: || settled(vec![("settings", arr(obj(&[("name", s()), ("value", s()), ("choices", strings())])))]),
            errors: &[REFUSED, ("setting.unknown", Class::Usage, "there is no such setting; the nearest are in details"), ("setting.value", Class::Usage, "the setting can't take that value; details give its choices")],
            notes: "In a headless session this changes only the session's own settings. `game` follows the game's setting and `default` the app's. A theme is imported or exported with `app click` and --file, on Settings > Appearance.",
            example: "app settings --set appearance.scheme=Dark",
        },
        Command {
            name: "app map",
            group: Group::App,
            summary: "Moves the map camera, frames a province, country, front or unit, or picks the map mode. With no action, reads the camera; --report adds what the map shows.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: act(vec![
                Arg::flag("move", Kind::Text, "X,Z,HEIGHT camera"),
                Arg::flag("frame", Kind::Text, "province:ID, territory[:TAG], front[:TAG], unit:ID or unit:army:ID, as they are at the hour shown"),
                Arg::flag("mode", Kind::Text, "a map mode the map lists, by token: default, terrain, diplomacy, scripted:NAME"),
                Arg::switch("report", "add what the map shows: the hour on screen, its mode, layers, counters, the province under the camera and its warnings"),
            ]),
            actions: &["move", "frame", "mode"],
            result: || {
                settled(vec![
                    ("open", boolean()),
                    ("camera", opt(obj(&[("x", num()), ("z", num()), ("height", num())]))),
                    ("framed?", s()),
                    ("mode?", s()),
                    (
                        "report?",
                        opt(obj(&[
                            ("shown", opt(obj(&[("branch", int()), ("hour", time()), ("stale", boolean())]))),
                            ("loaded", boolean()),
                            ("waiting", strings()),
                            ("side", strings()),
                            ("mode", s()),
                            ("modeShown", opt(s())),
                            ("modeLine", s()),
                            ("modes", arr(obj(&[("token", s()), ("label", s()), ("unavailable", opt(s()))]))),
                            ("layersHour", opt(int())),
                            ("layers", arr(obj(&[("name", s()), ("ready", boolean()), ("hour", opt(int())), ("refused", opt(s()))]))),
                            ("province", opt(obj(&[("id", int()), ("owner", opt(int())), ("controller", opt(int())), ("painted", opt(s()))]))),
                            ("counters", obj(&[("hour", opt(int())), ("land", int()), ("naval", int()), ("landCombats", int()), ("navalCombats", int()), ("questionMarked", int()), ("unplaced", int()), ("units", strings())])),
                            ("refused", opt(s())),
                            ("layersRefused", opt(s())),
                            ("warnings", strings()),
                        ])),
                    ),
                ])
            },
            errors: &[
                ("map.notOpen", Class::Usage, "the map isn't showing; `app show map`"),
                ("map.frameUnsupported", Class::Usage, "--frame takes province:ID, territory[:TAG], front[:TAG], unit:ID or unit:army:ID"),
                ("map.frameMissing", Class::Usage, "there is nothing of that kind to frame at the hour shown; the message says why"),
                ("map.modeUnknown", Class::Usage, "the map lists no such mode; details.modes lists the ones it has"),
                ("map.modeUnavailable", Class::Usage, "the map can't show that mode for this recording; the message says why"),
                ("timeout", Class::Timeout, "the map's layers didn't show the chosen mode in time"),
            ],
            notes: "`camera` is null while the map fits the whole world, as it opens; after a move or frame it is where the camera is. `report` is null until the map has read the recording; read it as the map's final picture only once `loaded` is true, and `waiting` says what the map is still waiting on, `side` what its layers' side is waiting on, layer by layer. Its `province` is the one at the camera's centre, with the owner and controller country ids its political layer was given for the hour on screen; outside the default mode that layer stands down, so they are null and `painted` says what the mode's fill gives the province instead.",
            example: "app map --mode terrain --report",
        },
        Command {
            name: "app hover",
            group: Group::App,
            summary: "Hovers a UI node or map point and replies with the tooltip it shows.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: act(vec![TARGET, ROLE, WITHIN]),
            actions: &[],
            result: || settled(vec![("target", reference("Target")), ("tooltip", opt(obj(&[("title", s()), ("at?", opt(time())), ("rows", arr(obj(&[("label", s()), ("value", s())]))), ("lines?", strings())])))]),
            errors: &UI_ERRORS,
            notes: "A widget's hover card comes back as the lines it shows, each value the text it prints (`data read` gives typed values and reasons); a control has no card, and its accessible name and value (from `app ui`) say what it is. The map's own cards come back as their text, under `lines`.",
            example: "app hover \"Manpower\" --role chart",
        },
        Command {
            name: "app click",
            group: Group::App,
            summary: "Clicks a UI node or point: presses buttons, opens menus, drills into rows.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: act(vec![TARGET, Arg::flag("button", BUTTON, "which button (default primary)"), Arg::switch("double", "double-click"), HOLD, Arg::flag("file", Kind::Path, "for a button that opens a file window: the file or folder to give it"), ROLE, WITHIN]),
            actions: &[],
            result: || settled(vec![("target", reference("Target"))]),
            errors: errors!(UI_ERRORS, PATH_ERRORS, [("ui.notActionable", Class::Usage, "the node takes no click"), NEEDS_FILE, ("ui.fileRefused", Class::Failed, "the app couldn't use the file given; the message says why")]),
            notes: "",
            example: "app click \"Play\"",
        },
        Command {
            name: "app key",
            group: Group::App,
            summary: "Presses keys or key combinations, e.g. ctrl+z, Escape, shift+Tab.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: act(vec![Arg::spot("combo", Kind::Text, "a key or combination; several are pressed in turn").repeated(), Arg::flag("seconds", Kind::Number, "hold the last one down this long, e.g. an arrow key to move the map").within(Range::Between(0.0, 60.0))]),
            actions: &[],
            result: || settled(vec![]),
            errors: &[NEEDS_FILE, ("key.unknown", Class::Usage, "no key has that name"), ("window.userActive", Class::Busy, "the user used the window in the last 2 seconds")],
            notes: "",
            example: "app key Escape",
        },
        Command {
            name: "app type",
            group: Group::App,
            summary: "Types text into the focused field.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: act(vec![Arg::spot("text", Kind::Text, "the text")]),
            actions: &[],
            result: || settled(vec![]),
            errors: &[("ui.notFocused", Class::Usage, "no text field has the focus"), ("window.userActive", Class::Busy, "the user used the window in the last 2 seconds")],
            notes: "Focus a field first with `app click`.",
            example: "app type \"Spain\"",
        },
        Command {
            name: "app scroll",
            group: Group::App,
            summary: "Scrolls the wheel over a UI node or point.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: act(vec![TARGET, Arg::flag("by", Kind::Number, "vertical amount (negative scrolls down)").required(), Arg::flag("dx", Kind::Number, "horizontal amount"), Arg::flag("unit", Kind::Choice(&["point", "line", "page"]), "the amount's unit (default line)"), HOLD, ROLE, WITHIN]),
            actions: &[],
            result: || settled(vec![("target?", reference("Target"))]),
            errors: &UI_ERRORS,
            notes: "",
            example: "app scroll map:2800,1200 --by -3",
        },
        Command {
            name: "app drag",
            group: Group::App,
            summary: "Drags from a UI node or point to another, or by an offset.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: act(vec![TARGET, Arg::flag("to", Kind::Text, "where to drop: an exact accessible name, ref:eN or at:X,Y"), Arg::flag("by", Kind::Text, "DX,DY offset in logical pixels"), Arg::flag("button", BUTTON, "which button (default primary; middle moves the map)"), HOLD, ROLE, WITHIN]),
            actions: &[],
            result: || settled(vec![("target?", reference("Target"))]),
            errors: errors!(UI_ERRORS, [NEEDS_FILE]),
            notes: "",
            example: "app drag \"Timeline\" --by 200,0",
        },
        Command {
            name: "app wait",
            group: Group::App,
            summary: "Waits until a name shows or goes, the playhead is pictured, or some seconds pass.",
            effect: Effect::Read,
            runs: Runs::App,
            args: vec![
                Arg::flag("shown", Kind::Text, "until a node with this name shows"),
                Arg::flag("gone", Kind::Text, "until no node has this name"),
                Arg::switch("pictured", "until visible widgets and the map picture the playhead"),
                Arg::flag("seconds", Kind::Number, "this many seconds; in a headless session, app time runs for them").within(SECONDS),
                Arg::flag("timeout", Kind::Number, "give up after this many seconds (default 30)").within(SECONDS),
                SESSION,
            ],
            actions: &[],
            result: || obj(&[("met", boolean()), ("waitedSeconds", num())]),
            errors: &[("timeout", Class::Timeout, "the condition wasn't met in time"), ("map.notOpen", Class::Usage, "the map can't open, so it can never be pictured; the message says why")],
            notes: "",
            example: "app wait --shown \"Economy\"",
        },
        Command {
            name: "app resize",
            group: Group::App,
            summary: "Resizes a headless session's frame.",
            effect: Effect::DrivesApp,
            runs: Runs::App,
            args: vec![Arg::spot("size", Kind::Size(LARGEST_FRAME), "WxH in whole pixels, up to 7680x4320"), Arg::flag("scale", Kind::Number, "pixels per point").within(Range::Above(0.0)), SESSION],
            actions: &[],
            result: || obj(&[("size", arr(int())), ("scale", num())]),
            errors: &[("window.resizeRefused", Class::Refused, "the user owns the window's size")],
            notes: "",
            example: "app resize 1920x1080",
        },
        Command {
            name: "app state",
            group: Group::App,
            summary: "Reads the app's compact state: location, recording, playhead, page and widgets, menus, map camera, notices.",
            effect: Effect::Read,
            runs: Runs::App,
            args: vec![Arg::flag("fields", Kind::List, "only these top-level fields"), Arg::switch("debug", "write the full, unstable debug snapshot to the session folder and reply with its path"), SESSION],
            actions: &[],
            result: || reference("State"),
            errors: &[],
            notes: "With --fields the reply holds only the fields asked for.",
            example: "app state --fields playhead,page",
        },
        Command {
            name: "app ui",
            group: Group::App,
            summary: "Lists what is on screen as accessible nodes with refs, roles, names, values, boxes and actions.",
            effect: Effect::Read,
            runs: Runs::App,
            args: vec![Arg::flag("within", Kind::Text, "only nodes inside this one"), ROLE, Arg::flag("match", Kind::Text, "only names or values containing this"), Arg::flag("depth", Kind::Int, "only nodes this deep or shallower").within(Range::AtLeast(0.0)), Arg::switch("all", "include nodes off screen"), LIMIT, AFTER, SESSION],
            actions: &[],
            result: || reference("Ui"),
            errors: &[("ui.notFound", Class::Usage, "nothing has the --within name")],
            notes: "A ref (e12) is valid until the generation changes.",
            example: "app ui --match Play",
        },
        Command {
            name: "app shot",
            group: Group::App,
            summary: "Draws the app's frame (or one widget, node or region) to a PNG in the session folder and replies with its path.",
            effect: Effect::Read,
            runs: Runs::App,
            args: vec![
                Arg::flag("widget", Kind::Text, "only this widget"),
                Arg::flag("target", Kind::Text, "only this node"),
                Arg::flag("region", Kind::Text, "only X,Y,W,H in logical pixels"),
                Arg::switch("popout", "the popped-out map"),
                Arg::flag("max-edge", Kind::Int, "scale down so the longer edge is at most this many pixels").within(Range::AtLeast(1.0)),
                Arg::switch("inline", "add the PNG as base64 (for MCP, which shows it as an image)"),
                SESSION,
            ],
            actions: &[],
            result: || reference("Shot"),
            errors: &[("ui.notFound", Class::Usage, "nothing has that name"), ("ui.stale", Class::Usage, "the ref is from an older UI generation; run `app ui` again"), ("ui.ambiguous", Class::Usage, "several nodes have that name; use a ref"), ("widget.unknown", Class::Usage, "no widget matches"), ("widget.ambiguous", Class::Usage, "several widgets have that title"), ("region.invalid", Class::Usage, "the region isn't inside the frame"), ("popout.none", Class::Usage, "no pop-out map is open"), ("window.popoutUnsupported", Class::Refused, "the user's window couldn't draw its popped-out map; the message says why")],
            notes: "It draws the app's own frame offscreen: never a screen capture.",
            example: "app shot --max-edge 1024",
        },
        Command {
            name: "record status",
            group: Group::Record,
            summary: "Reads the tray app's recorder: whether it runs, the game, the current recording and its live size, set-aside sessions and settings.",
            effect: Effect::Read,
            runs: Runs::Here,
            args: vec![],
            actions: &[],
            result: || recorder_state(vec![]),
            errors: &[],
            notes: "\"recorder\":\"notRunning\" is a state, not an error.",
            example: "record status",
        },
        Command {
            name: "record start",
            group: Group::Record,
            summary: "Asks the tray app to record the loaded campaign (starting the tray app if needed) and waits until it records.",
            effect: Effect::Records,
            runs: Runs::Here,
            args: vec![Arg::flag("timeout", Kind::Number, "seconds to wait for recording to begin (default 120)").within(Range::Between(1.0, 3600.0))],
            actions: &[],
            result: || recorder_state(vec![]),
            errors: &[
                ("recorder.refused", Class::Failed, "the tray app refused; the message gives its words"),
                ("recorder.unreachable", Class::Unavailable, "the tray app didn't answer"),
                ("timeout", Class::Timeout, "recording didn't begin in time"),
            ],
            notes: "The tray app's own settings decide what is recorded and where.",
            example: "record start",
        },
        Command {
            name: "record stop",
            group: Group::Record,
            summary: "Stops the tray app's current recording, or with --waiting finishes one it set aside. It is saved, or --discard throws it away.",
            effect: Effect::Records,
            runs: Runs::Here,
            args: vec![Arg::flag("waiting", Kind::Text, "a set-aside recording from `record status`: its campaign id, or its session folder"), Arg::switch("discard", "throw the unsaved recording away"), Arg::flag("timeout", Kind::Number, "seconds to wait for the stop (default 60)").within(Range::Between(1.0, 3600.0))],
            actions: &[],
            result: || recorder_state(vec![("discarded", boolean())]),
            errors: &[
                ("recorder.notRunning", Class::Unavailable, "the tray app isn't running"),
                ("recorder.notRecording", Class::Unavailable, "nothing is being recorded"),
                ("recorder.refused", Class::Failed, "the tray app refused; the message gives its words"),
                ("recorder.notWaiting", Class::Usage, "nothing set aside has that campaign id or session folder; details list what is"),
                ("timeout", Class::Timeout, "the recording didn't stop in time"),
            ],
            notes: "",
            example: "record stop",
        },
        Command {
            name: "record settings",
            group: Group::Record,
            summary: "Reads the tray app's settings and which campaigns it records, or changes them with --set and --campaign.",
            effect: Effect::Records,
            runs: Runs::Here,
            args: vec![
                Arg::flag("set", Kind::Pairs, "NAME=VALUE for a setting the reply lists: on or off, or a folder").repeated(),
                Arg::flag("campaign", Kind::Pairs, "ID=on or off, whether that campaign is recorded when it loads, and continue or new-file, what its next load records into: ID=on,new-file").repeated(),
            ],
            actions: &["set", "campaign"],
            result: || recorder_state(vec![("campaigns", arr(obj(&[("campaign", s()), ("record", opt(boolean())), ("nextLoad", one_of(&["continue", "newFile"]))])))]),
            errors: &[
                ("recorder.notRunning", Class::Unavailable, "the tray app isn't running"),
                ("recorder.refused", Class::Failed, "the tray app refused; the message gives its words"),
                ("setting.unknown", Class::Usage, "there is no such setting; details list them"),
                ("setting.value", Class::Usage, "the setting can't take that value"),
                ("timeout", Class::Timeout, "the tray app didn't start or answer in time"),
            ],
            notes: "A campaign whose `record` is null follows recordEveryCampaign. A change applies from the next campaign loaded; the recording under way is not stopped.",
            example: "record settings --set autoSave=on",
        },
        Command {
            name: "mcp",
            group: Group::Hidden,
            summary: "Serves these commands as MCP tools over stdio.",
            effect: Effect::Read,
            runs: Runs::Here,
            args: vec![Arg::flag("groups", Kind::ListOf(&Group::NAMES), "only these groups: schema, library, data, export, session, app, record, dev (dev is offered only when named)")],
            actions: &[],
            result: any,
            errors: &[],
            notes: "Claude Code: claude mcp add --scope user battleplan -- battleplan-cli mcp",
            example: "mcp --groups library,data,schema",
        },
    ];
    all.extend(developer());
    all
});

pub fn find(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.name == name)
}

pub fn shown() -> impl Iterator<Item = &'static Command> {
    COMMANDS.iter().filter(|command| command.group != Group::Hidden)
}
