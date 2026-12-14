use std::cell::RefCell;
use std::fmt;
use std::sync::Arc;

use crate::body::{Cause, Why};
use crate::value::Reason;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Missing {
    why: Why,
    part: bool,
}

impl Missing {
    pub fn whole(why: impl Into<Why>) -> Missing {
        Missing { why: why.into(), part: false }
    }

    pub fn part(why: impl Into<Why>) -> Missing {
        Missing { why: why.into(), part: true }
    }

    pub fn why(&self) -> &Why {
        &self.why
    }

    pub fn in_part(&self) -> bool {
        self.part
    }

    pub fn as_str(&self) -> &str {
        &self.why
    }

    pub fn memory_bytes(&self) -> usize {
        size_of::<Self>().saturating_add(self.why.len())
    }

    pub fn encode(&self, w: &mut crate::model::Writer) {
        self.why.encode(w);
        w.bool(self.part);
    }

    pub fn decode(r: &mut crate::model::Reader<'_>) -> Result<Missing, crate::model::CodecError> {
        Ok(Missing { why: Why::decode(r)?, part: r.bool()? })
    }
}

impl std::ops::Deref for Missing {
    type Target = str;

    fn deref(&self) -> &str {
        &self.why
    }
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.why)
    }
}

impl From<Why> for Missing {
    fn from(why: Why) -> Missing {
        Missing::whole(why)
    }
}

impl From<&Missing> for Missing {
    fn from(missing: &Missing) -> Missing {
        missing.clone()
    }
}

impl From<&str> for Missing {
    fn from(why: &str) -> Missing {
        Missing::whole(why)
    }
}

impl From<String> for Missing {
    fn from(why: String) -> Missing {
        Missing::whole(why)
    }
}

impl From<&String> for Missing {
    fn from(why: &String) -> Missing {
        Missing::whole(why)
    }
}

impl From<Arc<str>> for Missing {
    fn from(why: Arc<str>) -> Missing {
        Missing::whole(why)
    }
}

impl From<&Arc<str>> for Missing {
    fn from(why: &Arc<str>) -> Missing {
        Missing::whole(why)
    }
}

impl From<&Reason> for Missing {
    fn from(why: &Reason) -> Missing {
        Missing::whole(why.as_str())
    }
}

pub const DASH: &str = "\u{2014}";
pub const BUSY: &str = "\u{2026}";
pub const NOT_RECORDED: &str = "Not recorded";
pub const RECORDING_GAP: &str = "Recording Gap";
pub const PART_NOT_RECORDED: &str = "Part Not Recorded";
pub const SAVE_LOADED: &str = "Save Loaded";
pub const NAME_NOT_RECORDED: &str = "Name Not Recorded";

pub const AT_HOUR_NOT_RECORDED: &str = "not recorded at this hour";
pub const AT_HOUR_IN_PART: &str = "only partly recorded at this hour";
pub const AT_HOUR_NOT_AVAILABLE: &str = "not available at this hour";
pub const HOUR_NOT_RECORDED: &str = "This hour was not recorded";
pub const NAME_NOT_HELD: &str = "This recording does not hold this name";

pub fn unrecorded_part(kind: scene_marks::Unrecorded) -> &'static str {
    kind.reason()
}

pub fn made_before(what: &str) -> String {
    format!("This recording was made before the recorder kept {what}")
}

pub fn named(name: crate::format::Formatted) -> crate::format::Formatted {
    if name.drawn != DASH && !name.drawn.trim().is_empty() {
        return name;
    }
    crate::format::Formatted { drawn: NAME_NOT_RECORDED.to_owned(), unabbreviated: NAME_NOT_RECORDED.to_owned(), exact: NAME_NOT_RECORDED.to_owned(), spoken: NAME_NOT_RECORDED.to_owned(), ..name }
}

thread_local! {
    static SUBJECT: RefCell<String> = const { RefCell::new(String::new()) };
}

pub struct Within {
    _thread: std::marker::PhantomData<*const ()>,
}

impl Drop for Within {
    fn drop(&mut self) {
        SUBJECT.with(|s| s.borrow_mut().clear());
    }
}

pub fn within(subject: &str) -> Within {
    SUBJECT.with(|s| {
        let mut s = s.borrow_mut();
        s.clear();
        s.push_str(subject);
    });
    Within { _thread: std::marker::PhantomData }
}

fn cause_of(cause: &Cause) -> unheld::Cause {
    match cause {
        Cause::CaptureMode { .. } => unheld::Cause::CaptureMode,
        Cause::OlderFormat => unheld::Cause::OlderFormat,
        Cause::FormatChanged => unheld::Cause::FormatChanged,
        Cause::Mod { mod_name, .. } => unheld::Cause::Mod { name: mod_name.clone() },
        Cause::Dlc { dlc_name } => unheld::Cause::Dlc { name: dlc_name.clone() },
        Cause::GameBuild { version } => unheld::Cause::GameBuild { version: version.clone() },
        Cause::Damage => unheld::Cause::Damage,
    }
}

pub fn met_as(data: &str, reason: &str, cause: Option<&Cause>, hour: Option<i32>) {
    if !data.is_empty() {
        unheld::report(data, reason, cause.map(cause_of), hour);
    }
}

pub fn met(reason: &str, cause: Option<&Cause>, hour: Option<i32>) {
    SUBJECT.with(|s| met_as(&s.borrow(), reason, cause, hour));
}

pub fn met_reason(reason: &Reason, hour: Option<i32>) {
    met(reason.as_str(), reason.cause(), hour);
}

impl From<Missing> for Arc<str> {
    fn from(missing: Missing) -> Arc<str> {
        Arc::from(missing.as_str())
    }
}

impl From<&Missing> for Arc<str> {
    fn from(missing: &Missing) -> Arc<str> {
        Arc::from(missing.as_str())
    }
}

impl From<Missing> for String {
    fn from(missing: Missing) -> String {
        missing.as_str().to_owned()
    }
}
