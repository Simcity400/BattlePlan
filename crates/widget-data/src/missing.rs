use std::cell::RefCell;

use crate::body::Cause;
use crate::value::Reason;

pub const DASH: &str = "\u{2014}";
pub const BUSY: &str = "\u{2026}";
pub const NOT_RECORDED: &str = "Not recorded";
pub const RECORDING_GAP: &str = "Recording Gap";
pub const READ_IN_PART: &str = "Read In Part";
pub const SAVE_LOADED: &str = "Save Loaded";
pub const NAME_NOT_RECORDED: &str = "Name Not Recorded";

pub const AT_HOUR_NOT_RECORDED: &str = "not recorded at this hour";
pub const AT_HOUR_IN_PART: &str = "read only in part at this hour";
pub const AT_HOUR_NOT_AVAILABLE: &str = "not available at this hour";
pub const HOUR_NOT_RECORDED: &str = "This hour was not recorded";
pub const NAME_NOT_HELD: &str = "This recording does not hold this name";

pub fn unrecorded_part(kind: scene_marks::Unrecorded) -> &'static str {
    match kind {
        scene_marks::Unrecorded::Name => "This recording does not hold the name the game shows here",
        scene_marks::Unrecorded::Adjective => "This recording does not hold the adjective the game shows here",
        scene_marks::Unrecorded::Value => "This recording does not hold the value the game shows here",
        scene_marks::Unrecorded::Text => "This recording does not hold the text the game shows here",
    }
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
