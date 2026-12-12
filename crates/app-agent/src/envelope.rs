use serde_json::{Map, Value, json};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Failed,
    Usage,
    Refused,
    Unavailable,
    Busy,
    Timeout,
}

impl Class {
    pub const ALL: [Class; 6] = [Class::Failed, Class::Usage, Class::Refused, Class::Unavailable, Class::Busy, Class::Timeout];

    pub fn name(self) -> &'static str {
        match self {
            Class::Failed => "failed",
            Class::Usage => "usage",
            Class::Refused => "refused",
            Class::Unavailable => "unavailable",
            Class::Busy => "busy",
            Class::Timeout => "timeout",
        }
    }

    pub fn exit(self) -> u8 {
        match self {
            Class::Failed => 1,
            Class::Usage => 2,
            Class::Refused => 3,
            Class::Unavailable => 4,
            Class::Busy => 5,
            Class::Timeout => 6,
        }
    }

    pub fn meaning(self) -> &'static str {
        match self {
            Class::Failed => "could not complete: an unreadable recording, I/O, no usable GPU, the encoder failed",
            Class::Usage => "the request is malformed or names something that doesn't exist",
            Class::Refused => "refused for safety: --confirm, --overwrite or --discard missing, a protected path, or the user pressed Stop",
            Class::Unavailable => "the target isn't there: no window, session, tray app or game",
            Class::Busy => "the target is held: another agent, the user's own input, a full session queue, another recorder",
            Class::Timeout => "a wait didn't finish in time",
        }
    }

    pub fn of(name: &str) -> Option<Class> {
        Class::ALL.into_iter().find(|class| class.name() == name)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub code: String,
    pub class: Class,
    pub message: String,
    pub hint: Option<String>,
    pub details: Option<Value>,
}

impl Failure {
    pub fn new(code: impl Into<String>, class: Class, message: impl Into<String>) -> Self {
        Failure { code: code.into(), class, message: message.into(), hint: None, details: None }
    }

    pub fn usage(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(code, Class::Usage, message)
    }

    pub fn failed(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(code, Class::Failed, message)
    }

    pub fn refused(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(code, Class::Refused, message)
    }

    pub fn unavailable(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(code, Class::Unavailable, message)
    }

    pub fn busy(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(code, Class::Busy, message)
    }

    pub fn timeout(message: impl Into<String>) -> Self {
        Self::new("timeout", Class::Timeout, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::failed("internal", message)
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn to_json(&self) -> Value {
        let mut error = Map::new();
        error.insert("code".into(), json!(self.code));
        error.insert("class".into(), json!(self.class.name()));
        error.insert("message".into(), json!(self.message));
        if let Some(hint) = &self.hint {
            error.insert("hint".into(), json!(hint));
        }
        if let Some(details) = &self.details {
            error.insert("details".into(), details.clone());
        }
        Value::Object(error)
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        Some(Failure {
            code: value["code"].as_str()?.to_owned(),
            class: Class::of(value["class"].as_str()?)?,
            message: value["message"].as_str().unwrap_or_default().to_owned(),
            hint: value["hint"].as_str().map(str::to_owned),
            details: value.get("details").cloned(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Warning {
    pub code: String,
    pub message: String,
}

impl Warning {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Warning { code: code.into(), message: message.into() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub result: Result<Value, Failure>,
    pub warnings: Vec<Warning>,
    pub session: Option<String>,
}

impl Reply {
    pub fn ok(result: Value) -> Self {
        Reply { result: Ok(result), warnings: Vec::new(), session: None }
    }

    pub fn failed(failure: Failure) -> Self {
        Reply { result: Err(failure), warnings: Vec::new(), session: None }
    }

    pub fn warn(mut self, warning: Warning) -> Self {
        self.warnings.push(warning);
        self
    }

    pub fn exit(&self) -> u8 {
        match &self.result {
            Ok(_) => 0,
            Err(failure) => failure.class.exit(),
        }
    }

    pub fn envelope(&self, command: &str) -> Value {
        self.clone().into_envelope(command)
    }

    pub fn into_envelope(self, command: &str) -> Value {
        let mut out = Map::new();
        out.insert("schemaVersion".into(), json!(SCHEMA_VERSION));
        out.insert("ok".into(), json!(self.result.is_ok()));
        out.insert("command".into(), json!(command));
        if command.starts_with("dev ") {
            out.insert("unstable".into(), json!(true));
        }
        match self.result {
            Ok(result) => out.insert("result".into(), result),
            Err(failure) => out.insert("error".into(), failure.to_json()),
        };
        if !self.warnings.is_empty() {
            out.insert("warnings".into(), Value::Array(self.warnings.into_iter().map(|w| json!({ "code": w.code, "message": w.message })).collect()));
        }
        if let Some(session) = self.session {
            out.insert("session".into(), json!(session));
        }
        Value::Object(out)
    }

    pub fn from_envelope(value: &Value) -> Option<Self> {
        let result = if value["ok"].as_bool()? { Ok(value.get("result").cloned().unwrap_or(Value::Null)) } else { Err(Failure::from_json(&value["error"])?) };
        let warnings = value["warnings"].as_array().map(|all| all.iter().filter_map(|w| Some(Warning::new(w["code"].as_str()?, w["message"].as_str().unwrap_or_default()))).collect()).unwrap_or_default();
        Some(Reply { result, warnings, session: value["session"].as_str().map(str::to_owned) })
    }
}

#[derive(Default, Debug)]
pub struct Reasons {
    texts: Vec<String>,
}

impl Reasons {
    pub fn index(&mut self, reason: &str) -> usize {
        match self.texts.iter().position(|known| known == reason) {
            Some(at) => at,
            None => {
                self.texts.push(reason.to_owned());
                self.texts.len() - 1
            }
        }
    }

    pub fn into_json(self) -> Value {
        Value::Array(self.texts.into_iter().map(Value::String).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Partial,
    AtLeast,
    NotRecorded,
    NotApplicable,
    Pending,
}

impl State {
    pub const NAMES: [&'static str; 5] = ["partial", "atLeast", "notRecorded", "notApplicable", "pending"];

    pub fn name(self) -> &'static str {
        match self {
            State::Partial => "partial",
            State::AtLeast => "atLeast",
            State::NotRecorded => "notRecorded",
            State::NotApplicable => "notApplicable",
            State::Pending => "pending",
        }
    }

    pub fn rank(self) -> u8 {
        match self {
            State::Partial => 1,
            State::AtLeast => 2,
            State::NotRecorded => 3,
            State::NotApplicable => 4,
            State::Pending => 5,
        }
    }
}

pub fn cell(state: State, value: Option<Value>, reason: usize) -> Value {
    match (state, value) {
        (State::Partial | State::AtLeast, Some(value)) => json!({ state.name(): value, "reason": reason }),
        (state, _) => json!({ state.name(): reason }),
    }
}

pub fn state_of(cell: &Value) -> Option<State> {
    let object = cell.as_object()?;
    [State::Partial, State::AtLeast, State::NotRecorded, State::NotApplicable, State::Pending].into_iter().find(|state| object.contains_key(state.name()))
}

pub fn rank(cell: &Value) -> u8 {
    state_of(cell).map_or(0, State::rank)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_envelope_round_trips_and_leaves_empty_warnings_out() {
        let ok = Reply::ok(json!({ "n": 1 }));
        let text = ok.envelope("schema");
        assert_eq!(text, json!({ "schemaVersion": 1, "ok": true, "command": "schema", "result": { "n": 1 } }));
        let failed = Reply::failed(Failure::usage("dataset.unknown", "No dataset is named x.").hint("Nearest: y.")).warn(Warning::new("w", "said"));
        let back = Reply::from_envelope(&failed.envelope("data read")).expect("reads back");
        assert_eq!(back, failed);
        assert_eq!(back.exit(), 2);
    }

    #[test]
    fn every_class_has_its_own_exit_code() {
        let mut codes: Vec<u8> = Class::ALL.iter().map(|class| class.exit()).collect();
        codes.dedup();
        assert_eq!(codes, [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn a_reason_is_written_once_and_cells_name_their_state() {
        let mut reasons = Reasons::default();
        assert_eq!((reasons.index("gone"), reasons.index("other"), reasons.index("gone")), (0, 1, 0));
        assert_eq!(cell(State::AtLeast, Some(json!(40)), 1), json!({ "atLeast": 40, "reason": 1 }));
        assert_eq!(cell(State::NotRecorded, None, 0), json!({ "notRecorded": 0 }));
        assert_eq!(state_of(&json!({ "pending": 2 })), Some(State::Pending));
        assert_eq!(rank(&json!(0)), 0, "a recorded zero ranks with the recorded values");
        assert!(rank(&json!({ "notRecorded": 0 })) > rank(&json!({ "partial": 1, "reason": 0 })));
    }
}
