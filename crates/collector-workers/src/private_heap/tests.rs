use super::*;
use windows_sys::Win32::System::Memory::{GetProcessHeaps, };

pub(super) const CREATE: usize = 1;
pub(super) const ALLOCATE: usize = 2;
pub(super) const REALLOCATE: usize = 4;

struct Heap(PrivateHeap);
impl Heap {
    fn new() -> Self {
        Self(PrivateHeap::new())
    }
}
impl Drop for Heap {
    fn drop(&mut self) {
        unsafe { self.0.detach(DLL_PROCESS_DETACH, ptr::null_mut()) };
    }
}

#[test]
fn alignment_and_zeroing() {
    let heap = Heap::new();
    for align in [1, 2, 4, 8, 16, 32, 64, 256, 4096, 65536] {
        for size in [1, 3, 16, 17, 100, 4097, 65539] {
            let layout = Layout::from_size_align(size, align).unwrap();
            for zeroed in [false, true] {
                let pointer = unsafe {
                    if zeroed {
                        heap.0.alloc_zeroed(layout)
                    } else {
                        heap.0.alloc(layout)
                    }
                };
                assert!(!pointer.is_null());
                assert_eq!(pointer as usize % align, 0);
                let bytes = unsafe { std::slice::from_raw_parts_mut(pointer, size) };
                if zeroed {
                    assert!(bytes.iter().all(|&byte| byte == 0));
                }
                bytes.fill(0x5a);
                unsafe { heap.0.dealloc(pointer, layout) };
            }
        }
    }
}

#[test]
fn realloc_growth_and_shrink_preserve_payload_and_alignment() {
    let heap = Heap::new();
    for align in [1, 16, 32, 256, 4096, 65536] {
        let mut layout = Layout::from_size_align(257, align).unwrap();
        let mut pointer = unsafe { heap.0.alloc(layout) };
        assert!(!pointer.is_null());
        unsafe { pointer.write_bytes(0xa5, layout.size()) };
        for new_size in [8193, 31, 32769, 1] {
            let next = unsafe { heap.0.realloc(pointer, layout, new_size) };
            assert!(!next.is_null());
            assert_eq!(next as usize % align, 0);
            assert!(
                unsafe { std::slice::from_raw_parts(next, layout.size().min(new_size)) }
                    .iter()
                    .all(|&byte| byte == 0xa5)
            );
            layout = Layout::from_size_align(new_size, align).unwrap();
            pointer = next;
            unsafe { pointer.write_bytes(0xa5, new_size) };
        }
        unsafe { heap.0.dealloc(pointer, layout) };
    }
}

#[test]
fn cross_thread_free_uses_the_same_serialized_heap() {
    let heap = Heap::new();
    std::thread::scope(|scope| {
        let mut threads = Vec::new();
        for align in [16, 64, 4096, 65536] {
            let layout = Layout::from_size_align(517, align).unwrap();
            let pointer = unsafe { heap.0.alloc(layout) };
            assert!(!pointer.is_null());
            unsafe { pointer.write_bytes(0x29, layout.size()) };
            let address = pointer as usize;
            let heap = &heap.0;
            threads.push(scope.spawn(move || {
                let pointer = address as *mut u8;
                assert!(
                    unsafe { std::slice::from_raw_parts(pointer, layout.size()) }
                        .iter()
                        .all(|&v| v == 0x29)
                );
                unsafe { heap.dealloc(pointer, layout) };
                let replacement = unsafe { heap.alloc_zeroed(layout) };
                assert!(!replacement.is_null());
                (replacement as usize, layout)
            }));
        }
        for thread in threads {
            let (address, layout) = thread.join().unwrap();
            let pointer = address as *mut u8;
            assert!(
                unsafe { std::slice::from_raw_parts(pointer, layout.size()) }
                    .iter()
                    .all(|&v| v == 0)
            );
            unsafe { heap.0.dealloc(pointer, layout) };
        }
    });
}

fn process_heaps() -> Vec<HANDLE> {
    let mut count = unsafe { GetProcessHeaps(0, ptr::null_mut()) };
    loop {
        let mut heaps = vec![ptr::null_mut(); count as usize];
        let returned = unsafe { GetProcessHeaps(count, heaps.as_mut_ptr()) };
        assert!(returned > 0);
        if returned <= count {
            heaps.truncate(returned as usize);
            return heaps;
        }
        count = returned;
    }
}

#[test]
fn destroy_runs_only_for_free_library_process_detach() {
    let heap = Heap::new();
    assert!(heap.0.heap.get().is_none());
    let layout = Layout::from_size_align(1024 * 1024, 64).unwrap();
    let pointer = unsafe { heap.0.alloc_zeroed(layout) };
    assert!(!pointer.is_null());
    let handle = heap.0.heap();
    assert!(process_heaps().contains(&handle));
    for (reason, reserved) in [
        (1, ptr::null_mut()),
        (2, ptr::null_mut()),
        (3, ptr::null_mut()),
        (DLL_PROCESS_DETACH, ptr::dangling_mut::<c_void>()),
    ] {
        assert!(!unsafe { heap.0.detach(reason, reserved) });
        assert_eq!(heap.0.heap(), handle);
        assert!(process_heaps().contains(&handle));
        unsafe { pointer.write(37) };
    }
    assert!(unsafe { heap.0.detach(DLL_PROCESS_DETACH, ptr::null_mut()) });
    assert!(!process_heaps().contains(&handle));
    assert!(heap.0.pages.made.load(Ordering::Relaxed).is_null());
    assert!(!unsafe { heap.0.detach(DLL_PROCESS_DETACH, ptr::null_mut()) });
    assert!(unsafe { heap.0.alloc(layout) }.is_null());
}

#[test]
fn size_classes_fit_every_small_size_in_16_byte_blocks() {
    let mut previous = 0;
    for class in 0..CLASSES {
        let size = class_size(class);
        assert!(size > previous && size % HEAP_ALIGNMENT == 0);
        assert_eq!(super::class(size), Some(class));
        assert_eq!(super::class(previous + 1), Some(class));
        previous = size;
    }
    assert_eq!(previous, SMALL_LIMIT);
    assert_eq!(super::class(0), Some(0));
    assert_eq!(super::class(SMALL_LIMIT + 1), None);
    for size in 1..=SMALL_LIMIT {
        assert!(class_size(super::class(size).unwrap()) >= size);
    }
}

#[test]
fn freed_small_blocks_are_reused_and_cleared_on_request() {
    let heap = Heap::new();
    for size in [1, 100, 1024, 1025, SMALL_LIMIT] {
        let layout = Layout::from_size_align(size, 16).unwrap();
        let pointer = unsafe { heap.0.alloc(layout) };
        assert!(!pointer.is_null());
        unsafe { pointer.write_bytes(0x7c, size) };
        unsafe { heap.0.dealloc(pointer, layout) };
        let reused = unsafe { heap.0.alloc_zeroed(layout) };
        assert_eq!(reused, pointer);
        let bytes = unsafe { std::slice::from_raw_parts(reused, size) };
        assert!(bytes.iter().all(|&byte| byte == 0));
        unsafe { heap.0.dealloc(reused, layout) };
    }
    assert!(!collector_memory::terminal::failed());
}

fn heap_blocks(heap: &PrivateHeap, class: usize, count: usize) -> Vec<*mut u8> {
    let blocks: Vec<*mut u8> = (0..count)
        .map(|_| unsafe { HeapAlloc(heap.heap(), 0, class_size(class)) }.cast())
        .collect();
    assert!(blocks.iter().all(|block| !block.is_null()));
    blocks
}



#[test]
fn blocks_freed_on_other_threads_come_back_intact() {
    let heap = Heap::new();
    let layouts = [16, 112, 2048].map(|size| Layout::from_size_align(size, 16).unwrap());
    std::thread::scope(|scope| {
        let (sender, receiver) = std::sync::mpsc::channel::<(usize, usize, u8)>();
        let heap = &heap.0;
        for producer in 1..=4_u8 {
            let sender = sender.clone();
            scope.spawn(move || {
                for round in 0..10_000 {
                    let index = round % layouts.len();
                    let block = unsafe { heap.alloc(layouts[index]) };
                    assert!(!block.is_null());
                    unsafe { block.write_bytes(producer, layouts[index].size()) };
                    sender.send((block as usize, index, producer)).unwrap();
                }
            });
        }
        drop(sender);
        for (address, index, fill) in receiver {
            let block = address as *mut u8;
            let bytes = unsafe { std::slice::from_raw_parts(block, layouts[index].size()) };
            assert!(bytes.iter().all(|&byte| byte == fill));
            unsafe { heap.dealloc(block, layouts[index]) };
        }
    });
    assert!(!collector_memory::terminal::failed());
}

#[test]
fn detach_forgets_cached_blocks_and_releases_every_reservation() {
    let heap = Heap::new();
    let layout = Layout::from_size_align(64, 16).unwrap();
    let pointer = unsafe { heap.0.alloc(layout) };
    assert!(!pointer.is_null());
    unsafe { heap.0.dealloc(pointer, layout) };
    let class = super::class(SMALL_LIMIT).unwrap();
    let mut other = Cache::EMPTY;
    for block in heap_blocks(&heap.0, class, 3) {
        other.keep(class, block, &heap.0.depot);
    }
    let large = Layout::from_size_align(1024 * 1024, 16).unwrap();
    let kept = unsafe { heap.0.alloc(large) };
    assert!(!kept.is_null());
    unsafe { heap.0.dealloc(kept, large) };
    assert_eq!(
        heap.0.pages.made.load(Ordering::Relaxed),
        PrivateHeap::record(kept)
    );
    let handle = heap.0.heap();
    assert!(unsafe { heap.0.detach(DLL_PROCESS_DETACH, ptr::null_mut()) });
    assert!(!process_heaps().contains(&handle));
    assert!((0..CLASSES).all(|class| heap.0.depot.take(class).is_null()));
    assert!((0..CLASSES).all(|class| heap.0.depot.take_single(class).is_null()));
    assert!(heap.0.pages.free.iter().flatten().all(|list| list.pop().is_null()));
    assert!(heap.0.pages.made.load(Ordering::Relaxed).is_null());
    assert_eq!(heap.0.pages.kept.load(Ordering::Relaxed), 0);
    let cache = unsafe { &(*thread()).cache };
    assert!(
        cache
            .lists
            .iter()
            .all(|list| list.head.is_null() && list.spare.is_null())
    );
    assert!(unsafe { heap.0.alloc(layout) }.is_null());
    assert!(unsafe { heap.0.alloc(large) }.is_null());
}

#[test]
fn warm_large_reservation_reused_by_zeroed_page_class_is_zeroed() {
    for size in [4096, SMALL_LIMIT] {
        let heap = Heap::new();
        let heap = &heap.0;
        let large = Layout::from_size_align(48 * 1024, 16).unwrap();
        let page = Layout::from_size_align(size, 16).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                off_hold_path();
                let dirty = unsafe { heap.alloc(large) };
                assert!(!dirty.is_null());
                unsafe { dirty.write_bytes(0xa5, large.size()) };
                unsafe { heap.dealloc(dirty, large) };
                let block = unsafe { heap.alloc_zeroed(page) };
                assert!(!block.is_null());
                assert!(
                    unsafe { std::slice::from_raw_parts(block, size) }
                        .iter()
                        .all(|&b| b == 0),
                    "dirty bytes leaked into zeroed {size}-byte page class"
                );
                unsafe { heap.dealloc(block, page) };
                unsafe { heap.thread_exit() };
            });
        });
    }
}

#[test]
fn dealloc_and_alloc_after_detach_do_not_touch_freed_memory() {
    let heap = PrivateHeap::new();
    let small = Layout::from_size_align(64, 16).unwrap();
    let large = Layout::from_size_align(32 * 1024, 16).unwrap();
    let overaligned = Layout::from_size_align(64, 64).unwrap();
    let p_small = unsafe { heap.alloc(small) };
    let p_large = unsafe { heap.alloc(large) };
    let p_over = unsafe { heap.alloc(overaligned) };
    assert!(!p_small.is_null() && !p_large.is_null() && !p_over.is_null());
    assert!(unsafe { heap.detach(DLL_PROCESS_DETACH, ptr::null_mut()) });
    unsafe {
        heap.dealloc(p_small, small);
        heap.dealloc(p_large, large);
        heap.dealloc(p_over, overaligned);
        assert!(heap.alloc(small).is_null());
        assert!(heap.alloc_zeroed(small).is_null());
        assert!(heap.realloc(p_small, small, 128).is_null());
    }
}
