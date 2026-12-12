use libc::{MAP_ANONYMOUS, MAP_FAILED, MAP_PRIVATE, PROT_READ, PROT_WRITE, c_void};

pub(super) const ALIGNMENT: usize = 4 << 10;

pub(super) fn map(bytes: usize) -> *mut u8 {
    // SAFETY: a fresh private anonymous mapping at an address the kernel picks touches no existing memory.
    let base = unsafe {
        libc::mmap(std::ptr::null_mut(), bytes, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0)
    };
    if base == MAP_FAILED { std::ptr::null_mut() } else { base.cast() }
}

/// # Safety
/// `base` is a block [`map`] returned and mapped for its first `held` bytes, and nothing uses the
/// bytes past `keep`.
pub(super) unsafe fn trim(base: *mut u8, held: usize, keep: usize) -> bool {
    // SAFETY: page-aligned mapped pages past the kept part of the block's own mapping.
    unsafe { libc::munmap(base.add(keep).cast::<c_void>(), held - keep) == 0 }
}

/// # Safety
/// `base` is a live block [`map`] returned and mapped for its first `held` bytes.
#[cfg(target_os = "linux")]
pub(super) unsafe fn grow(base: *mut u8, held: usize, wanted: usize) -> bool {
    // SAFETY: without MREMAP_MAYMOVE the kernel grows the block's own mapping in place or refuses.
    unsafe { libc::mremap(base.cast::<c_void>(), held, wanted, 0) != MAP_FAILED }
}

/// # Safety
/// As the Linux `grow`.
#[cfg(not(target_os = "linux"))]
pub(super) unsafe fn grow(_base: *mut u8, _held: usize, _wanted: usize) -> bool {
    false
}

/// # Safety
/// `base` is a block [`map`] returned, mapped for exactly `bytes`, that nothing uses again.
pub(super) unsafe fn unmap(base: *mut u8, bytes: usize) -> bool {
    // SAFETY: the block's whole mapping.
    unsafe { libc::munmap(base.cast::<c_void>(), bytes) == 0 }
}
