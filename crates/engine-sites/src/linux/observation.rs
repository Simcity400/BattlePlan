use std::{
    fs::File,
    io,
    os::fd::AsRawFd,
    sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering},
};

pub const LIBRARY: &str = "libbattleplan_collector.so";
pub const DESCRIPTOR: &str = "BATTLEPLAN_OBSERVATION_FD";
pub const VERSION: u32 = 4;
pub const ARMED: u32 = 1;
pub const PENDING: u32 = 2;
pub const RED_ZONE: usize = 128;
pub const SAVED_WORDS: usize = 18;
pub const SCHEDULED_SITE: usize = 1 << 29;
pub const SEALS: i32 = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
pub const CONCURRENT_HIT: u32 = 1;
pub const RECORDER_TIMEOUT: u32 = 2;
const INSTALL_FAILED: u32 = 3;

#[repr(transparent)]
struct StartupError([AtomicU8; 256]);

impl Default for StartupError {
    fn default() -> Self {
        Self([const { AtomicU8::new(0) }; 256])
    }
}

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
    startup_error: StartupError,
}

impl Control {
    pub fn install_failed(&self, reason: &str) {
        for (byte, value) in self.startup_error.0.iter().zip(reason.bytes()) {
            byte.store(value, Ordering::Relaxed);
        }
        self.interrupted.store(INSTALL_FAILED, Ordering::Release);
    }

    pub fn check(&self, pid: u32) -> io::Result<()> {
        match self.interrupted.load(Ordering::Acquire) {
            0 if self.pid.load(Ordering::Acquire) == pid => Ok(()),
            INSTALL_FAILED => {
                let bytes = self.startup_error.0.each_ref().map(|b| b.load(Ordering::Relaxed));
                let message = String::from_utf8_lossy(&bytes);
                Err(io::Error::other(format!(
                    "Native event collector could not start. {}",
                    message.trim_end_matches('\0')
                )))
            }
            RECORDER_TIMEOUT => Err(io::Error::other(
                "The recorder stopped responding. Relaunch the game from BattlePlan to resume event capture.",
            )),
            CONCURRENT_HIT => Err(io::Error::other(
                "The game reported overlapping events or events on another thread. Relaunch the game from BattlePlan to resume event capture.",
            )),
            _ => Err(io::Error::other(
                "Native event collector did not initialize. Check your BattlePlan installation.",
            )),
        }
    }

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
