use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

const KEPT: usize = 4;

static SAID: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

struct Errors;

impl log::Log for Errors {
    fn enabled(&self, about: &log::Metadata<'_>) -> bool {
        about.level() == log::Level::Error && ["wgpu_hal", "wgpu_core"].iter().any(|from| about.target().starts_with(from))
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
        if said.len() == KEPT {
            said.pop_front();
        }
        said.push_back(one_line(&record.args().to_string()));
    }

    fn flush(&self) {}
}

pub(crate) fn listen() {
    if log::set_logger(&Errors).is_ok() {
        log::set_max_level(log::LevelFilter::Error);
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn told(why: &str) -> String {
    let why = one_line(why);
    let said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
    if said.is_empty() || !(why.starts_with("wgpu error") || why.starts_with("Validation Error")) {
        return why;
    }
    format!("{why} The graphics driver said: {}", said.iter().cloned().collect::<Vec<_>>().join("; "))
}
