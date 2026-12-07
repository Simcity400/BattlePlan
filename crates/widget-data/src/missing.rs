use std::cell::RefCell;

use crate::body::Cause;
use crate::value::Reason;

pub const DASH: &str = "\u{2014}";
pub const BUSY: &str = "\u{2026}";
pub const NOT_RECORDED: &str = "Not recorded";
pub const RECORDING_GAP: &str = "Recording gap";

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
