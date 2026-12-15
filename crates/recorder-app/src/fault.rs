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
    Recover,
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
            Fix::BrowseUser => "Browse…",
            Fix::Recover => "Recover",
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

    pub fn with_details(mut self, more: &str) -> Self {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fault_keeps_paths_and_os_text_as_details_and_names_only_a_short_cause() {
        let denied = io::Error::from_raw_os_error(5);
        let fault = Fault::io(&denied, format!(r"C:\Users\Player\Recordings: {denied}"));
        assert_eq!(fault.cause, Cause::Denied);
        assert_eq!(fault.reason(), Some("Windows denied access."));
        assert!(fault.details.as_deref().is_some_and(|details| details.contains(r"C:\Users\Player") && details.contains("os error 5")));
        assert_eq!(Fault::io(&io::Error::from_raw_os_error(2), "x").cause, Cause::Missing);
        assert_eq!(Fault::io(&io::Error::from_raw_os_error(32), "x").cause, Cause::InUse);
        assert_eq!(Fault::io(&io::Error::other("odd"), "x").reason(), None);
    }

    #[test]
    fn a_message_the_recorder_wrote_for_people_is_the_reason_and_anything_else_is_details() {
        let said = Fault::from("BattlePlan Recorder had already begun saving this session, so nothing was changed.".to_owned());
        assert_eq!((said.reason(), said.details.as_deref()), (Some("BattlePlan Recorder had already begun saving this session, so nothing was changed."), None));
        for raw in ["access is denied", r"spool retained at C:\Recordings\sessions\7", r"C:\Users\Player\My Recordings: Access is denied. (os error 5)", "error sending request for url (https://example.invalid/feed.json): connection refused", "Opened Spain.battleplan."] {
            let fault = Fault::from(raw.to_owned());
            assert_eq!((fault.reason(), fault.details.as_deref()), (None, Some(raw)), "{raw}");
        }
        let headed = Fault::from("Couldn’t find BattlePlan: C:\\x\\battleplan.exe is missing.".to_owned());
        assert_eq!((headed.reason(), headed.details.as_deref()), (Some("Couldn’t find BattlePlan"), Some("Couldn’t find BattlePlan: C:\\x\\battleplan.exe is missing.")), "a plain head is the reason and the whole text stays in Details");
    }

    #[test]
    fn a_notice_drops_blank_details_and_appends_later_ones() {
        assert_eq!(Notice::failed("Recording Stopped").details("  ").details, None);
        let joined = Notice::warning("Hours Not Recorded").details("queue full").with_details("collector remains loaded").with_details("");
        assert_eq!(joined.details.as_deref(), Some("queue full\ncollector remains loaded"));
    }
}
