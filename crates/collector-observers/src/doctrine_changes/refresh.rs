use super::{Domain, WatchRegistry};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const REFRESH_DOMAINS: [Domain; 9] = [
    Domain::Status,
    Domain::StatusFolders,
    Domain::Folder,
    Domain::Track,
    Domain::Bank,
    Domain::Progress,
    Domain::Gains,
    Domain::Equipment,
    Domain::Costs,
];
static MARKS: [WatchRegistry; REFRESH_DOMAINS.len()] =
    [const { WatchRegistry::marks_only() }; REFRESH_DOMAINS.len()];
static LOST: AtomicBool = AtomicBool::new(false);
static UNKNOWN: AtomicU64 = AtomicU64::new(0);

fn registry(domain: Domain) -> Option<&'static WatchRegistry> {
    let index = match domain {
        Domain::Status => 0,
        Domain::StatusFolders => 1,
        Domain::Folder => 2,
        Domain::Track => 3,
        Domain::Bank => 4,
        Domain::Progress => 5,
        Domain::Gains => 6,
        Domain::Equipment => 7,
        Domain::Costs => 8,
        _ => return None,
    };
    Some(&MARKS[index])
}

pub fn mark(domain: Domain, pointer: usize) -> bool {
    let Some(marks) = registry(domain) else {
        return false;
    };
    let notification = marks.notify(pointer);
    if !notification.has_mark() {
        UNKNOWN.fetch_add(1, Ordering::Relaxed);
        LOST.store(true, Ordering::Release);
    }
    true
}

pub fn prepare(
    domain: Domain,
    count: usize,
    pointers: impl Iterator<Item = usize>,
) -> Result<(), &'static str> {
    let marks = registry(domain).expect("coalesced doctrine domain");
    marks.collect();
    marks.offer(count);
    marks.boundary(true);
    for pointer in pointers {
        if marks.register(pointer).is_none() {
            LOST.store(true, Ordering::Release);
            return Err("doctrine refresh receiver registration unavailable");
        }
    }
    marks
        .take(|_| {})
        .ok_or("doctrine refresh preparation overlapped a writer")?;
    Ok(())
}

pub fn take(domain: Domain, visit: impl FnMut(usize)) -> Option<u64> {
    registry(domain)?.take(visit)
}

pub fn take_lost() -> bool {
    LOST.swap(false, Ordering::AcqRel)
}

pub(super) fn enabled(enabled: bool) {
    for marks in &MARKS {
        marks.set_enabled(enabled);
    }
}

pub(super) fn invalidate() {
    for marks in &MARKS {
        marks.boundary(true);
    }
}

/// # Safety
/// The enclosing doctrine observer and acquisition worker are quiescent.
pub(super) unsafe fn release() {
    for marks in &MARKS {
        unsafe { marks.release() };
    }
}
