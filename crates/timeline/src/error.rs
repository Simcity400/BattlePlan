use crate::CodecError;
use std::{fmt, io};

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Corrupt(&'static str),
    Mismatch(&'static str),
    ForeignKey,
    WriterBusy,
    InUse,
    ReadersPresent,
    Exists,
    Outside { hour: i32 },
    Order { expected: i64, got: i64 },
    Complete,
    WrongDelta { hour: i32 },
    Codec(CodecError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "timeline I/O failed: {error}"),
            Self::Corrupt(what) => write!(f, "timeline is corrupt: {what}"),
            Self::Mismatch(what) => write!(f, "timeline belongs to another view: {what}"),
            Self::ForeignKey => f.write_str("the file at this path names another cache key"),
            Self::WriterBusy => f.write_str("another writer holds this timeline"),
            Self::InUse => f.write_str("timeline is in use or being evicted"),
            Self::ReadersPresent => f.write_str("recovery must roll back history that readers hold open; they must let go first"),
            Self::Exists => f.write_str("timeline already exists"),
            Self::Outside { hour } => write!(f, "hour {hour} is outside the timeline's branch"),
            Self::Order { expected, got } => write!(f, "expected {expected}, got {got}"),
            Self::Complete => f.write_str("the pass already reached the end of the branch"),
            Self::WrongDelta { hour } => write!(f, "the deltas handed through hour {hour} do not reach the state given for it"),
            Self::Codec(error) => write!(f, "payload codec failed: {error}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Codec(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<CodecError> for Error {
    fn from(error: CodecError) -> Self {
        Self::Codec(error)
    }
}
