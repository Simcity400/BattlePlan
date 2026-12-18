use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

const UNLOCATED: u8 = 0;
const ORIGINAL: u8 = 1;
const POSTERN: u8 = 2;
static LOCATED: AtomicU8 = AtomicU8::new(UNLOCATED);

thread_local! {
    static SYNTHETIC_POSTERN: Cell<bool> = const { Cell::new(false) };
}

pub fn locate(postern_1_20_2: bool) {
    LOCATED.store(if postern_1_20_2 { POSTERN } else { ORIGINAL }, Ordering::Release);
}

#[inline]
pub fn postern_1_20_2() -> bool {
    match LOCATED.load(Ordering::Acquire) {
        POSTERN => true,
        ORIGINAL => false,
        _ => SYNTHETIC_POSTERN.try_with(Cell::get).unwrap_or(false),
    }
}

pub fn with_postern_1_20_2<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            SYNTHETIC_POSTERN.set(self.0);
        }
    }
    let _restore = Restore(SYNTHETIC_POSTERN.replace(true));
    f()
}
