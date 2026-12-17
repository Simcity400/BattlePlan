use std::{
    fmt::Display,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

pub struct Check {
    variable: &'static str,
    on: OnceLock<bool>,
    checked: AtomicU64,
    differing: AtomicU64,
}

pub static HOUR: Check = Check::new("BATTLEPLAN_VIEWER_CHECK_HOUR");
pub static INSTALL: Check = Check::new("BATTLEPLAN_VIEWER_CHECK_INSTALL");
pub static PUBLICATION: Check = Check::new("BATTLEPLAN_VIEWER_CHECK_PUBLICATION");

impl Check {
    const fn new(variable: &'static str) -> Self {
        Self { variable, on: OnceLock::new(), checked: AtomicU64::new(0), differing: AtomicU64::new(0) }
    }

    pub fn on(&self) -> bool {
        *self.on.get_or_init(|| std::env::var_os(self.variable).is_some_and(|value| !value.is_empty() && value != "0"))
    }

    pub fn judged(&self) {
        if self.on() {
            self.checked.fetch_add(1, Relaxed);
        }
    }

    pub fn due(&self, installs: &AtomicU64) -> bool {
        if !self.on() {
            return false;
        }
        let due = installs.fetch_add(1, Relaxed) % 64 == 0;
        if due {
            self.checked.fetch_add(1, Relaxed);
        }
        due
    }

    pub fn backwards(&self, part: &'static str, before: impl Display, shown: impl Display) {
        if self.on() {
            self.found(part, format!("showed {shown} after {before}"));
        }
    }

    pub fn found(&self, part: &str, why: impl Display) {
        self.differing.fetch_add(1, Relaxed);
        eprintln!("{}: {part}: {why}", self.variable);
    }

    pub fn counted(&self) -> (u64, u64) {
        (self.checked.load(Relaxed), self.differing.load(Relaxed))
    }
}
