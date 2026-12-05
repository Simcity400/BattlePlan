use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

pub(crate) struct Counting;

thread_local! {
    static MADE: Cell<usize> = const { Cell::new(0) };
}

fn count() {
    let _ = MADE.try_with(|made| made.set(made.get() + 1));
}

// SAFETY: every call is passed unchanged to the system allocator, which upholds the GlobalAlloc contract; counting touches only a thread-local integer.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller's layout is passed through as GlobalAlloc::alloc requires.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller's layout is passed through as GlobalAlloc::alloc_zeroed requires.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        // SAFETY: the pointer was allocated by System with this layout, as the caller guarantees.
        unsafe { System.realloc(pointer, layout, size) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the pointer was allocated by System with this layout, as the caller guarantees.
        unsafe { System.dealloc(pointer, layout) }
    }
}

pub(crate) fn allocations<T>(run: impl FnOnce() -> T) -> (T, usize) {
    let before = MADE.get();
    let result = run();
    (result, MADE.get() - before)
}
