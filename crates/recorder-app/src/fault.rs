use std::io;

pub use chrome_controls::status::Tone;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    Missing,
    Denied,
    InUse,
    NotRecording,
    Gone,
    Said(String),
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub cause: Cause,
    pub details: Option<String>,
}

const SHARING_VIOLATION: i32 = 32;
const LOCK_VIOLATION: i32 = 33;

impl Fault {
    pub fn new(cause: Cause, details: impl Into<String>) -> Self {
        Self { cause, details: Some(details.into()) }
    }

    pub fn bare(cause: Cause) -> Self {
        Self { cause, details: None }
    }

    pub fn io(error: &io::Error, details: impl Into<String>) -> Self {
        let cause = match (error.kind(), error.raw_os_error()) {
            (io::ErrorKind::NotFound, _) => Cause::Missing,
            (io::ErrorKind::PermissionDenied, _) => Cause::Denied,
            (_, Some(SHARING_VIOLATION | LOCK_VIOLATION)) => Cause::InUse,
            _ => Cause::Unknown,
        };
        Self::new(cause, details)
    }

    pub fn reason(&self) -> Option<&str> {
        Some(match &self.cause {
            Cause::Missing => "Not found.",
            Cause::Denied => "Windows denied access.",
            Cause::InUse => "Another program is using it.",
            Cause::NotRecording => "Not a BattlePlan recording.",
            Cause::Gone => "No longer on disk.",
            Cause::Said(said) => said,
            Cause::Unknown => return None,
        })
    }
}

impl From<String> for Fault {
    fn from(message: String) -> Self {
        let trimmed = message.trim();
        match chrome_controls::status::short_reason(trimmed) {
            Some(said) if said == trimmed => Self::bare(Cause::Said(said.to_owned())),
            Some(said) => Self::new(Cause::Said(said.to_owned()), message.clone()),
            None => Self::new(Cause::Unknown, message),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    Again,
    ChooseFolder,
    ShowFolder,
    BrowseUser,
    Refresh,
    ShowFiles,
    Dismiss,
    OpenSettings,
    CheckForUpdates,
    Download,
    Restart,
    Switch,
}

impl Fix {
    pub fn label(self) -> &'static str {
        match self {
            Fix::Again => "Try Again",
            Fix::ChooseFolder => "Choose Folder",
            Fix::ShowFolder => "Show Folder",
            Fix::BrowseUser => "Browse",
            Fix::Refresh => "Refresh Recordings",
            Fix::ShowFiles => "Show Files",
            Fix::Dismiss => "Dismiss",
            Fix::OpenSettings => "Open Settings",
            Fix::CheckForUpdates => "Check For Updates",
            Fix::Download => "Download",
            Fix::Restart => "Restart To Update",
            Fix::Switch => "Restart To Switch",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    StoppedEarly,
    HoursNotRecorded,
    NotConnected,
    NewFile,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub tone: Tone,
    pub title: String,
    pub problem: Option<Problem>,
    pub quantity: Option<String>,
    pub fix: Option<Fix>,
    pub reason: Option<String>,
    pub details: Option<String>,
}

impl Notice {
    pub fn new(tone: Tone, title: impl Into<String>) -> Self {
        Self { tone, title: title.into(), problem: None, quantity: None, fix: None, reason: None, details: None }
    }

    pub fn is(&self, problem: Problem) -> bool {
        self.problem == Some(problem)
    }

    pub fn problem(self, problem: Problem) -> Self {
        Self { problem: Some(problem), ..self }
    }

    pub fn failed(title: impl Into<String>) -> Self {
        Self::new(Tone::Error, title)
    }

    pub fn warning(title: impl Into<String>) -> Self {
        Self::new(Tone::Warning, title)
    }

    pub fn of(title: impl Into<String>, fault: &Fault) -> Self {
        let notice = Self { reason: fault.reason().map(str::to_owned), ..Self::failed(title) };
        match &fault.details {
            Some(details) => notice.details(details.as_str()),
            None => notice,
        }
    }

    pub fn quantity(self, quantity: impl Into<String>) -> Self {
        Self { quantity: Some(quantity.into()), ..self }
    }

    pub fn fix(self, fix: impl Into<Option<Fix>>) -> Self {
        Self { fix: fix.into(), ..self }
    }

    pub fn reason(self, reason: impl Into<String>) -> Self {
        Self { reason: Some(reason.into()), ..self }
    }

    pub fn details(self, details: impl Into<String>) -> Self {
        let details = details.into();
        Self { details: (!details.trim().is_empty()).then_some(details), ..self }
    }

    pub fn failure(&self) -> bool {
        self.tone == Tone::Error
    }

    pub(crate) fn with_details(mut self, more: &str) -> Self {
        if more.trim().is_empty() {
            return self;
        }
        self.details = Some(match self.details.take() {
            Some(held) => format!("{held}\n{more}"),
            None => more.to_owned(),
        });
        self
    }
}
