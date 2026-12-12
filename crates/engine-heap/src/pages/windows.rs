use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_DECOMMIT, MEM_RELEASE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_READWRITE,
    VirtualAlloc, VirtualFree, VirtualQuery,
};

pub(super) const ALIGNMENT: usize = 64 << 10;

pub(super) fn map(bytes: usize) -> *mut u8 {
    let Some(reserved) = bytes.checked_mul(2).and_then(|doubled| doubled.checked_next_multiple_of(ALIGNMENT)) else {
        return std::ptr::null_mut();
    };
    // SAFETY: a fresh reservation at an address the system picks touches no existing memory.
    let base = unsafe { VirtualAlloc(std::ptr::null(), reserved, MEM_RESERVE, PAGE_READWRITE) };
    if base.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: the first `bytes` of the reservation just made.
    if unsafe { VirtualAlloc(base, bytes, MEM_COMMIT, PAGE_READWRITE) }.is_null() {
        // SAFETY: the base of the reservation just made, which nothing uses.
        unsafe { VirtualFree(base, 0, MEM_RELEASE) };
        return std::ptr::null_mut();
    }
    base.cast()
}

/// # Safety
/// `base` is a block [`map`] returned whose first `held` bytes are committed, and nothing uses the
/// bytes past `keep`.
pub(super) unsafe fn trim(base: *mut u8, held: usize, keep: usize) -> bool {
    // SAFETY: committed pages past the kept part, in the block's own reservation.
    unsafe { VirtualFree(base.add(keep).cast(), held - keep, MEM_DECOMMIT) != 0 }
}

/// # Safety
/// `base` is a live block [`map`] returned whose first `held` bytes are committed.
pub(super) unsafe fn grow(base: *mut u8, held: usize, wanted: usize) -> bool {
    // SAFETY: one past the committed part of the block's own reservation.
    let tail = unsafe { base.add(held) };
    // SAFETY: an all-zero MEMORY_BASIC_INFORMATION is a valid value of the plain struct.
    let mut region: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: region is writable with the size VirtualQuery is told.
    let read = unsafe { VirtualQuery(tail.cast(), &raw mut region, size_of::<MEMORY_BASIC_INFORMATION>()) };
    if read == 0
        || region.AllocationBase != base.cast()
        || region.State != MEM_RESERVE
        || region.RegionSize < wanted - held
    {
        return false;
    }
    // SAFETY: reserved, uncommitted pages of the block's own reservation.
    !unsafe { VirtualAlloc(tail.cast(), wanted - held, MEM_COMMIT, PAGE_READWRITE) }.is_null()
}

/// # Safety
/// `base` is a block [`map`] returned that nothing uses again.
pub(super) unsafe fn unmap(base: *mut u8, _bytes: usize) -> bool {
    // SAFETY: the base of the block's reservation.
    unsafe { VirtualFree(base.cast(), 0, MEM_RELEASE) != 0 }
}
