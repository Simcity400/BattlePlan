use std::{
    fs::File,
    io,
    os::fd::AsRawFd,
    sync::atomic::{AtomicU32, AtomicU64, Ordering},
};

pub const LIBRARY: &str = "libbattleplan_collector.so";
pub const DESCRIPTOR: &str = "BATTLEPLAN_OBSERVATION_FD";
pub const VERSION: u32 = 3;
pub const ARMED: u32 = 1;
pub const PENDING: u32 = 2;
pub const RED_ZONE: usize = 128;
pub const SAVED_WORDS: usize = 18;
pub const SCHEDULED_SITE: usize = 1 << 29;
pub const SEALS: i32 = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;

#[repr(C)]
#[derive(Default)]
pub struct Control {
    pub version: AtomicU32,
    pub parent: AtomicU32,
    pub pid: AtomicU32,
    pub gate: AtomicU32,
    pub interrupted: AtomicU32,
    pub frame: AtomicU64,
    pub attempted: AtomicU64,
    pub received: AtomicU64,
    pub cancelled: AtomicU64,
    pub scheduled: [AtomicU32; 4],
    pub heartbeat: AtomicU32,
}

impl Control {
    pub fn arm(&self) {
        self.gate.fetch_or(ARMED, Ordering::Release);
    }

    pub fn pending(&self) -> bool {
        self.gate.load(Ordering::Acquire) & PENDING != 0
    }

    pub fn disarm(&self) {
        let flags = ARMED | PENDING;
        let next = (self.gate.load(Ordering::Relaxed) | flags).wrapping_add(1);
        let old = self.gate.swap(next, Ordering::AcqRel);
        if old & PENDING != 0 {
            self.cancelled.fetch_add(1, Ordering::Relaxed);
            self.wake();
        }
    }

    pub fn resume(&self) {
        if self.gate.fetch_and(!PENDING, Ordering::Release) & PENDING != 0 {
            self.wake();
        }
    }

    fn wake(&self) {
        // SAFETY: the futex is a shared, aligned 32-bit atomic in the live mapping.
        unsafe { libc::syscall(libc::SYS_futex, &self.gate, libc::FUTEX_WAKE, 1) };
    }
}

pub struct Channel(usize);

impl Channel {
    pub fn map(file: &File) -> io::Result<Self> {
        let fd = file.as_raw_fd();
        // SAFETY: F_GET_SEALS takes only an open file descriptor.
        if unsafe { libc::fcntl(fd, libc::F_GET_SEALS) } != SEALS
            || file.metadata()?.len() != size_of::<Control>() as u64
        {
            return Err(io::Error::other("Invalid native event channel"));
        }
        // SAFETY: the shared object is sealed to the size of one atomic control block.
        let address = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size_of::<Control>(),
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if address == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(address as usize))
    }

    pub fn control(&self) -> &Control {
        // SAFETY: mmap provides aligned storage, accessed only atomically until Drop.
        unsafe { &*(self.0 as *const Control) }
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        // SAFETY: this object owns the corresponding mapping.
        unsafe { libc::munmap(self.0 as *mut _, size_of::<Control>()) };
    }
}
