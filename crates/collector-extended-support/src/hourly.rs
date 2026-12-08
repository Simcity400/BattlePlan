
use std::sync::atomic::{AtomicU32, Ordering};

pub const BUFFERS: usize = 3;
static ANY_TICKING: AtomicU32 = AtomicU32::new(0);
std::thread_local! {
    pub static TICKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
pub fn ticking() -> bool {
    TICKING.get()
}
pub fn any_ticking() -> bool {
    ANY_TICKING.load(Ordering::Acquire) != 0
}
pub struct TickGuard {
    prev: bool,
}
impl Drop for TickGuard {
    fn drop(&mut self) {
        TICKING.set(self.prev);
        ANY_TICKING.fetch_sub(1, Ordering::Release);
    }
}
pub fn enter_tick() -> TickGuard {
    ANY_TICKING.fetch_add(1, Ordering::AcqRel);
    TickGuard {
        prev: TICKING.replace(true),
    }
}
#[cfg(any(test, feature = "test-support"))]
pub fn in_tick<T>(body: impl FnOnce() -> T) -> T {
    let _guard = enter_tick();
    body()
}
