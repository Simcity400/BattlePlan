use std::fmt;
use std::io;

pub const NEWER_FORMAT: &str =
    "This recording was made with a newer BattlePlan than this one; update BattlePlan to open it";

pub const NOT_A_RECORDING: &str = "This file is not a BattlePlan recording";

pub const DEVELOPMENT_BUILD: &str = "This recording was made by a development build of BattlePlan and can't be opened";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    DevelopmentBuild,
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
            Refused::NewerFormat { .. } => "newer recording format",
            Refused::NotARecording => "not a recording",
            Refused::NoRevision => "no whole revision",
            Refused::Damaged { .. } => "damaged recording",
            Refused::Codec { .. } => "codec not in this build",
            Refused::Io { .. } => "recording unreadable",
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
