use std::fmt;
use std::io;

pub const NEWER_FORMAT: &str =
    "This recording was made with a newer BattlePlan than this one; update BattlePlan to open it";

pub const NOT_A_RECORDING: &str = "This file is not a BattlePlan recording";

pub const DEVELOPMENT_BUILD: &str = "This recording was made by a development build of BattlePlan and can't be opened";

pub(crate) const OLDER_FORMATS: [(u32, &str); 2] = [
    (1, "This recording was made with an older BattlePlan nightly. The last version that opens it is 0.1.1-nightly.20261216.5436"),
    (5, "This recording was made with an older BattlePlan nightly. The last version that opens it is 0.1.1-nightly.20261217.5470"),
];

pub(crate) const OLDER_TEST_BUILD: &str = "This recording was made with an older BattlePlan test build that this version can't open";

pub(crate) fn older_format(format: u32) -> &'static str {
    OLDER_FORMATS.iter().find(|(shipped, _)| *shipped == format).map_or(OLDER_TEST_BUILD, |(_, text)| text)
}

pub fn is_older_format(why: &str) -> bool {
    why == OLDER_TEST_BUILD || OLDER_FORMATS.iter().any(|(_, text)| *text == why)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    DevelopmentBuild,
    OlderFormat { format: u32 },
    NewerFormat { format: u32 },
    NotARecording,
    NoRevision,
    Damaged { what: &'static str, detail: String },
    Codec { tag: u8 },
    Io { kind: io::ErrorKind, detail: String },
    Superseded { revision: u64 },
}

impl Refused {
    pub fn name(&self) -> &'static str {
        match self {
            Refused::DevelopmentBuild => "development build recording",
            Refused::OlderFormat { .. } => "older recording format",
            Refused::NewerFormat { .. } => "newer recording format",
            Refused::NotARecording => "not a recording",
            Refused::NoRevision => "no whole revision",
            Refused::Damaged { .. } => "damaged recording",
            Refused::Codec { .. } => "codec not in this build",
            Refused::Io { .. } => recording_index::UNREADABLE,
            Refused::Superseded { .. } => "revision rewritten",
        }
    }

    pub(crate) fn damaged(what: &'static str, detail: impl Into<String>) -> Refused {
        Refused::Damaged { what, detail: detail.into() }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::DevelopmentBuild => out.write_str(DEVELOPMENT_BUILD),
            Refused::OlderFormat { format } => out.write_str(older_format(*format)),
            Refused::NewerFormat { .. } => out.write_str(NEWER_FORMAT),
            Refused::NotARecording => out.write_str(NOT_A_RECORDING),
            Refused::NoRevision => out.write_str("The recording holds no whole revision: it was cut short before its first commit"),
            Refused::Damaged { what, detail } => write!(out, "The recording is damaged: {what} {detail}"),
            Refused::Codec { tag } => write!(out, "The recording uses codec {tag}, which this BattlePlan cannot read"),
            Refused::Io { detail, .. } => write!(out, "The recording could not be read: {detail}"),
            Refused::Superseded { revision } => write!(out, "The recorder rewrote the recording after its revision {revision} was opened; open its newest revision"),
        }
    }
}

impl std::error::Error for Refused {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Superseded { .. } => Some(&recording_index::revision::Superseded),
            _ => None,
        }
    }
}

impl From<io::Error> for Refused {
    fn from(error: io::Error) -> Self {
        Refused::Io { kind: error.kind(), detail: error.to_string() }
    }
}

impl From<Refused> for io::Error {
    fn from(refused: Refused) -> Self {
        match refused {
            Refused::Io { kind, detail } => io::Error::new(kind, detail),
            other => io::Error::new(io::ErrorKind::InvalidData, other),
        }
    }
}
