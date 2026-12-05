use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
    static LOCKS: Cell<u64> = const { Cell::new(0) };
    static COPIES: Cell<u64> = const { Cell::new(0) };
    static RESETS: Cell<u64> = const { Cell::new(0) };
    static DECODED: Cell<u64> = const { Cell::new(0) };
}

fn bump(counter: &'static std::thread::LocalKey<Cell<u64>>) {
    let _ = counter.try_with(|held| held.set(held.get() + 1));
}

pub fn lock() {
    bump(&LOCKS);
}

pub fn copy() {
    bump(&COPIES);
}

pub fn reset() {
    bump(&RESETS);
}

pub fn decoded(changes: u64) {
    let _ = DECODED.try_with(|held| held.set(held.get() + changes));
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub allocations: u64,
    pub locks: u64,
    pub copies: u64,
    pub resets: u64,
    pub decoded: u64,
}

pub fn now() -> Counts {
    let read = |counter: &'static std::thread::LocalKey<Cell<u64>>| counter.try_with(Cell::get).unwrap_or(0);
    Counts { allocations: read(&ALLOCATIONS), locks: read(&LOCKS), copies: read(&COPIES), resets: read(&RESETS), decoded: read(&DECODED) }
}

impl std::ops::Sub for Counts {
    type Output = Counts;

    fn sub(self, before: Counts) -> Counts {
        Counts {
            allocations: self.allocations - before.allocations,
            locks: self.locks - before.locks,
            copies: self.copies - before.copies,
            resets: self.resets - before.resets,
            decoded: self.decoded - before.decoded,
        }
    }
}

pub struct Counting;

// SAFETY: every call is forwarded unchanged to the system allocator, which upholds the `GlobalAlloc` contract; the only
// addition is a thread-local counter with a constant initialiser and no destructor, which never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump(&ALLOCATIONS);
        // SAFETY: the caller's layout is passed through as the caller gave it.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump(&ALLOCATIONS);
        // SAFETY: the caller's layout is passed through as the caller gave it.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump(&ALLOCATIONS);
        // SAFETY: the pointer was allocated by this allocator, which is the system allocator, with this layout.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the pointer was allocated by this allocator, which is the system allocator, with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;
