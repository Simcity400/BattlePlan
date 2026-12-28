use engine_heap::SegmentHeap;
use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;

struct Counting;

#[global_allocator]
static HEAP: Counting = Counting;

thread_local! {
    static ASKED: Cell<[u64; 2]> = const { Cell::new([0; 2]) };
}

fn count(bytes: usize) {
    let _ = ASKED.try_with(|held| {
        let [times, sum] = held.get();
        held.set([times + 1, sum + bytes as u64]);
    });
}

pub fn asked() -> [u64; 2] {
    ASKED.with(Cell::get)
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { SegmentHeap.alloc(layout) }
    }

    unsafe fn dealloc(&self, held: *mut u8, layout: Layout) {
        unsafe { SegmentHeap.dealloc(held, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { SegmentHeap.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, held: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        unsafe { SegmentHeap.realloc(held, layout, size) }
    }
}
