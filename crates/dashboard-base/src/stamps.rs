use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct Stamp {
    pub name: String,
    pub at_ns: u64,
    pub took_ns: u64,
    pub cpu_ns: u64,
    pub thread: String,
}

const KEPT: usize = 4096;

static START: OnceLock<Instant> = OnceLock::new();
static STAMPS: Mutex<Vec<Stamp>> = Mutex::new(Vec::new());

pub fn start() -> Instant {
    *START.get_or_init(Instant::now)
}

fn keep(name: &str, began: Instant, took_ns: u64, cpu_ns: u64, once: bool) {
    let at_ns = u64::try_from(began.saturating_duration_since(start()).as_nanos()).unwrap_or(u64::MAX);
    let mut stamps = STAMPS.lock().unwrap_or_else(PoisonError::into_inner);
    if stamps.len() >= KEPT || (once && stamps.iter().any(|stamp| stamp.name == name)) {
        return;
    }
    let thread = std::thread::current().name().unwrap_or("unnamed").to_owned();
    stamps.push(Stamp { name: name.to_owned(), at_ns, took_ns, cpu_ns, thread });
}

pub fn mark(name: &str) {
    keep(name, Instant::now(), 0, 0, false);
}

pub fn first(name: &str) {
    keep(name, Instant::now(), 0, 0, true);
}

fn timed<T>(name: &str, once: bool, work: impl FnOnce() -> T) -> T {
    let (began, cpu) = (Instant::now(), platform::meter::thread_cpu_ns());
    let out = work();
    let took = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
    keep(name, began, took, platform::meter::thread_cpu_ns().saturating_sub(cpu), once);
    out
}

pub fn span<T>(name: &str, work: impl FnOnce() -> T) -> T {
    timed(name, false, work)
}

#[derive(Clone, Copy)]
pub struct Began {
    at: Instant,
    cpu_ns: u64,
}

pub fn began() -> Began {
    Began { at: Instant::now(), cpu_ns: platform::meter::thread_cpu_ns() }
}

pub fn ended(name: &str, began: Began) {
    let took = u64::try_from(began.at.elapsed().as_nanos()).unwrap_or(u64::MAX);
    keep(name, began.at, took, platform::meter::thread_cpu_ns().saturating_sub(began.cpu_ns), false);
}

pub fn ended_over(name: &str, began: Began, at_least: std::time::Duration) {
    if began.at.elapsed() >= at_least {
        ended(name, began);
    }
}

pub fn first_span<T>(name: &str, work: impl FnOnce() -> T) -> T {
    timed(name, true, work)
}

pub fn taken() -> Vec<Stamp> {
    STAMPS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_stamp_is_kept_once_and_a_span_keeps_its_duration_and_thread() {
        first("stamps test first");
        first("stamps test first");
        let answer = span("stamps test span", || 7);
        assert_eq!(answer, 7);
        let taken = taken();
        assert_eq!(taken.iter().filter(|stamp| stamp.name == "stamps test first").count(), 1);
        let spanned = taken.iter().find(|stamp| stamp.name == "stamps test span").expect("the span is kept");
        assert_eq!(spanned.thread, std::thread::current().name().unwrap_or("unnamed"));
    }
}
