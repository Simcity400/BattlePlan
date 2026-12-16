use std::collections::BTreeMap;
use std::io;
use std::process::Child;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub private: u64,
    pub peak_private: u64,
    pub working_set: u64,
    pub private_working_set: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcessMemory {
    pub pid: u32,
    pub alive: bool,
    pub memory: Memory,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChildEntry {
    pub id: u64,
    pub role: String,
    pub pid: u32,
    pub alive: bool,
    pub current: Memory,
    pub observed_peak_private: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CensusSnapshot {
    pub app: Memory,
    pub children: Vec<ChildEntry>,
    pub live_children_private: u64,
    pub live_children_working_set: u64,
    pub total_private: u64,
    pub total_working_set: u64,
}

struct TrackedChild {
    role: String,
    handle: ProcessHandle,
    last: ProcessMemory,
    observed_peak_private: u64,
}

#[derive(Default)]
pub struct ChildCensus {
    next_id: u64,
    entries: BTreeMap<u64, TrackedChild>,
}

impl ChildCensus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn track_child(&mut self, role: impl Into<String>, child: &Child) -> io::Result<u64> {
        let handle = ProcessHandle::from_child(child)?;
        Ok(self.insert(role.into(), handle))
    }

    pub fn track_pid(&mut self, role: impl Into<String>, pid: u32) -> io::Result<u64> {
        let handle = ProcessHandle::from_pid(pid)?;
        Ok(self.insert(role.into(), handle))
    }

    fn insert(&mut self, role: String, handle: ProcessHandle) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        let pid = handle.pid();
        let initial = handle.sample().unwrap_or(ProcessMemory { pid, alive: handle.is_alive(), memory: Memory::default() });
        let observed_peak_private = initial.memory.private.max(initial.memory.peak_private);
        self.entries.insert(id, TrackedChild { role, handle, last: initial, observed_peak_private });
        id
    }

    pub fn untrack(&mut self, id: u64) -> Option<ChildEntry> {
        let mut tracked = self.entries.remove(&id)?;
        if let Ok(sample) = tracked.handle.sample() {
            tracked.observed_peak_private = tracked.observed_peak_private.max(sample.memory.private).max(sample.memory.peak_private);
            tracked.last = sample;
        }
        Some(child_entry(id, &tracked))
    }

    pub fn prune_exited(&mut self) -> Vec<ChildEntry> {
        let mut exited = Vec::new();
        let mut done_ids = Vec::new();
        for (&id, tracked) in &mut self.entries {
            if let Ok(sample) = tracked.handle.sample() {
                tracked.observed_peak_private = tracked.observed_peak_private.max(sample.memory.private).max(sample.memory.peak_private);
                tracked.last = sample;
            }
            if !tracked.handle.is_alive() {
                tracked.last.alive = false;
                tracked.last.memory.private = 0;
                tracked.last.memory.working_set = 0;
                done_ids.push(id);
            }
        }
        for id in done_ids {
            if let Some(tracked) = self.entries.remove(&id) {
                exited.push(child_entry(id, &tracked));
            }
        }
        exited
    }

    pub fn active_count(&self) -> usize {
        self.entries.values().filter(|tracked| tracked.handle.is_alive()).count()
    }

    pub fn tracked_count(&self) -> usize {
        self.entries.len()
    }

    pub fn sample(&mut self) -> CensusSnapshot {
        let app = memory();
        let mut children = Vec::with_capacity(self.entries.len());
        let mut live_children_private = 0u64;
        let mut live_children_working_set = 0u64;
        for (&id, tracked) in &mut self.entries {
            if let Ok(sample) = tracked.handle.sample() {
                tracked.observed_peak_private = tracked.observed_peak_private.max(sample.memory.private).max(sample.memory.peak_private);
                tracked.last = sample;
            } else if !tracked.handle.is_alive() {
                tracked.last.alive = false;
                tracked.last.memory.private = 0;
                tracked.last.memory.working_set = 0;
            }
            if tracked.last.alive {
                live_children_private = live_children_private.saturating_add(tracked.last.memory.private);
                live_children_working_set = live_children_working_set.saturating_add(tracked.last.memory.working_set);
            }
            children.push(child_entry(id, tracked));
        }
        CensusSnapshot {
            app,
            children,
            live_children_private,
            live_children_working_set,
            total_private: app.private.saturating_add(live_children_private),
            total_working_set: app.working_set.saturating_add(live_children_working_set),
        }
    }
}

fn child_entry(id: u64, tracked: &TrackedChild) -> ChildEntry {
    ChildEntry {
        id,
        role: tracked.role.clone(),
        pid: tracked.handle.pid(),
        alive: tracked.last.alive,
        current: tracked.last.memory,
        observed_peak_private: tracked.observed_peak_private,
    }
}

#[cfg(windows)]
mod os {
    use super::{Memory, ProcessMemory};
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::Child;
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, FILETIME, HANDLE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetCurrentThread, GetProcessTimes, GetThreadTimes, OpenProcess,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, SetPriorityClass, WaitForSingleObject,
    };
    use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

    pub struct ProcessHandle {
        pid: u32,
        handle: OwnedHandle,
    }

    impl ProcessHandle {
        pub fn from_child(child: &Child) -> io::Result<Self> {
            let mut duplicated: HANDLE = std::ptr::null_mut();
            // SAFETY: GetCurrentProcess returns a valid pseudo-handle, child.as_raw_handle is an open process handle owned by child, and duplicated is a valid local out-pointer.
            let ok = unsafe {
                let current = GetCurrentProcess();
                DuplicateHandle(current, child.as_raw_handle() as HANDLE, current, &raw mut duplicated, 0, 0, DUPLICATE_SAME_ACCESS)
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: duplicated was just created by DuplicateHandle and is owned by nothing else.
            let handle = unsafe { OwnedHandle::from_raw_handle(duplicated.cast()) };
            Ok(Self { pid: child.id(), handle })
        }

        pub fn from_pid(pid: u32) -> io::Result<Self> {
            // SAFETY: OpenProcess takes no pointers; a null return is checked before wrapping.
            let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, pid) };
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: raw was just opened by OpenProcess and is owned by nothing else.
            let handle = unsafe { OwnedHandle::from_raw_handle(raw.cast()) };
            Ok(Self { pid, handle })
        }

        pub fn pid(&self) -> u32 {
            self.pid
        }

        pub fn is_alive(&self) -> bool {
            // SAFETY: self.handle is an open process handle with synchronize rights.
            unsafe { WaitForSingleObject(self.handle.as_raw_handle() as HANDLE, 0) != WAIT_OBJECT_0 }
        }

        pub fn sample(&self) -> io::Result<ProcessMemory> {
            let alive = self.is_alive();
            let raw = sample_handle(self.handle.as_raw_handle() as HANDLE)?;
            let memory = if alive {
                raw
            } else {
                Memory { private: 0, peak_private: raw.peak_private, working_set: 0, private_working_set: 0 }
            };
            Ok(ProcessMemory { pid: self.pid, alive, memory })
        }
    }

    #[repr(C)]
    struct ProcessMemoryCountersEx2 {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
        private_working_set_size: usize,
        shared_commit_usage: u64,
    }

    fn sample_handle(handle: HANDLE) -> io::Result<Memory> {
        // SAFETY: ProcessMemoryCountersEx2 matches Windows' PROCESS_MEMORY_COUNTERS_EX2 layout and is plain data.
        let mut ex2: ProcessMemoryCountersEx2 = unsafe { std::mem::zeroed() };
        let ex2_size = u32::try_from(size_of::<ProcessMemoryCountersEx2>()).unwrap_or(u32::MAX);
        ex2.cb = ex2_size;
        // SAFETY: the out-pointer is a correctly sized local and the process handle is open with query rights.
        if unsafe { GetProcessMemoryInfo(handle, (&raw mut ex2).cast(), ex2_size) } != 0 {
            return Ok(Memory {
                private: ex2.private_usage as u64,
                peak_private: ex2.peak_pagefile_usage as u64,
                working_set: ex2.working_set_size as u64,
                private_working_set: ex2.private_working_set_size as u64,
            });
        }
        // SAFETY: the counters struct is plain data that the call fills; zero is a valid starting value.
        let mut counters: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
        let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>()).unwrap_or(u32::MAX);
        counters.cb = size;
        // SAFETY: the out-pointer is a correctly sized local and the process handle is open with query rights.
        let ok = unsafe { GetProcessMemoryInfo(handle, (&raw mut counters).cast(), size) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Memory {
            private: counters.PrivateUsage as u64,
            peak_private: counters.PeakPagefileUsage as u64,
            working_set: counters.WorkingSetSize as u64,
            private_working_set: counters.WorkingSetSize as u64,
        })
    }

    fn ns(time: FILETIME) -> u64 {
        ((u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)) * 100
    }

    pub fn thread_cpu_ns() -> u64 {
        let mut times = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: the pseudo-handle of the current thread is always valid and the four out-pointers are distinct locals.
        let ok = unsafe { GetThreadTimes(GetCurrentThread(), created, exited, kernel, user) };
        if ok == 0 { 0 } else { ns(*kernel) + ns(*user) }
    }

    fn cycles() -> u64 {
        let mut count = 0u64;
        // SAFETY: the pseudo-handle of the current thread is always valid and the out-pointer is a local.
        let ok = unsafe { QueryThreadCycleTime(GetCurrentThread(), &raw mut count) };
        if ok == 0 { 0 } else { count }
    }

    const RATE_WINDOW: Duration = Duration::from_millis(1);

    static ANCHOR: OnceLock<(Instant, u64)> = OnceLock::new();
    static RATE: OnceLock<f64> = OnceLock::new();

    fn ticks() -> u64 {
        // SAFETY: the time-stamp counter is readable from user mode on every x86-64 processor Windows runs on.
        unsafe { core::arch::x86_64::_rdtsc() }
    }

    fn mark() -> (Instant, u64) {
        (Instant::now(), ticks())
    }

    pub fn anchor() {
        ANCHOR.get_or_init(mark);
    }

    fn ns_per_cycle() -> f64 {
        *RATE.get_or_init(|| {
            let (wall, tick) = *ANCHOR.get_or_init(mark);
            let (now, ticked) = loop {
                let (now, ticked) = mark();
                if now.duration_since(wall) >= RATE_WINDOW {
                    break (now, ticked);
                }
                std::hint::spin_loop();
            };
            now.duration_since(wall).as_nanos() as f64 / ticked.saturating_sub(tick).max(1) as f64
        })
    }

    pub fn precise_thread_ns() -> u64 {
        let rate = ns_per_cycle();
        (cycles() as f64 * rate) as u64
    }

    pub fn process_cpu_ns() -> u64 {
        let mut times = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: the pseudo-handle of the current process is always valid and the four out-pointers are distinct locals.
        let ok = unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) };
        if ok == 0 { 0 } else { ns(*kernel) + ns(*user) }
    }

    pub fn memory() -> Memory {
        // SAFETY: GetCurrentProcess returns a valid pseudo-handle with query rights.
        sample_handle(unsafe { GetCurrentProcess() }).unwrap_or_default()
    }

    pub fn available_physical_memory() -> Option<u64> {
        // SAFETY: MEMORYSTATUSEX is plain data and dwLength is set to its exact byte size.
        let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        status.dwLength = u32::try_from(size_of::<MEMORYSTATUSEX>()).ok()?;
        // SAFETY: status is a valid initialized local out-pointer.
        let ok = unsafe { GlobalMemoryStatusEx(&raw mut status) };
        (ok != 0 && status.ullAvailPhys > 0).then_some(status.ullAvailPhys)
    }

    pub fn lower_priority() -> bool {
        // SAFETY: the pseudo-handle of the current process is always valid.
        unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) != 0 }
    }
}

#[cfg(target_os = "linux")]
mod os {
    use super::{Memory, ProcessMemory};
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::process::Child;

    pub struct ProcessHandle {
        pid: u32,
        pidfd: OwnedFd,
    }

    impl ProcessHandle {
        pub fn from_child(child: &Child) -> io::Result<Self> {
            Self::from_pid(child.id())
        }

        pub fn from_pid(pid: u32) -> io::Result<Self> {
            // SAFETY: pidfd_open takes a pid and zero flags; negative return is checked before wrapping.
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) } as libc::c_int;
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: fd was just opened by pidfd_open and is owned by nothing else.
            let pidfd = unsafe { OwnedFd::from_raw_fd(fd) };
            Ok(Self { pid, pidfd })
        }

        pub fn pid(&self) -> u32 {
            self.pid
        }

        pub fn is_alive(&self) -> bool {
            let mut pfd = libc::pollfd { fd: self.pidfd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: pfd is one valid local pollfd referencing an open pidfd owned by self.
            let ready = unsafe { libc::poll(&raw mut pfd, 1, 0) };
            ready == 0
        }

        pub fn sample(&self) -> io::Result<ProcessMemory> {
            if !self.is_alive() {
                return Ok(ProcessMemory { pid: self.pid, alive: false, memory: Memory::default() });
            }
            let status = match std::fs::read_to_string(format!("/proc/{}/status", self.pid)) {
                Ok(text) => text,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Ok(ProcessMemory { pid: self.pid, alive: false, memory: Memory::default() });
                }
                Err(error) => return Err(error),
            };
            if !self.is_alive() {
                return Ok(ProcessMemory { pid: self.pid, alive: false, memory: Memory::default() });
            }
            Ok(ProcessMemory { pid: self.pid, alive: true, memory: parse_proc_status(&status) })
        }
    }

    fn parse_proc_status(status: &str) -> Memory {
        let field = |name: &str| {
            status
                .lines()
                .find_map(|line| line.strip_prefix(name))
                .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
                .map_or(0, |kb| kb * 1024)
        };
        let rss_anon = field("RssAnon:");
        Memory { private: rss_anon, peak_private: field("VmHWM:"), working_set: field("VmRSS:"), private_working_set: rss_anon }
    }

    fn clock(id: libc::clockid_t) -> u64 {
        let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: the out-pointer is a valid local timespec.
        if unsafe { libc::clock_gettime(id, &raw mut time) } != 0 {
            return 0;
        }
        u64::try_from(time.tv_sec).unwrap_or(0) * 1_000_000_000 + u64::try_from(time.tv_nsec).unwrap_or(0)
    }

    pub fn thread_cpu_ns() -> u64 {
        clock(libc::CLOCK_THREAD_CPUTIME_ID)
    }

    pub fn process_cpu_ns() -> u64 {
        clock(libc::CLOCK_PROCESS_CPUTIME_ID)
    }

    pub fn precise_thread_ns() -> u64 {
        thread_cpu_ns()
    }

    pub fn anchor() {}

    pub fn memory() -> Memory {
        let Ok(status) = std::fs::read_to_string("/proc/self/status") else { return Memory::default() };
        parse_proc_status(&status)
    }

    pub fn available_physical_memory() -> Option<u64> {
        let info = std::fs::read_to_string("/proc/meminfo").ok()?;
        info.lines()
            .find_map(|line| line.strip_prefix("MemAvailable:"))
            .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
            .filter(|&kb| kb > 0)
            .map(|kb| kb * 1024)
    }

    pub fn lower_priority() -> bool {
        // SAFETY: setpriority on the calling process with a fixed niceness has no memory effects.
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) == 0 }
    }
}

pub use os::{ProcessHandle, anchor, available_physical_memory, lower_priority, memory, precise_thread_ns, process_cpu_ns, thread_cpu_ns};

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, ExitStatus, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    const CHILD_ENV: &str = "PLATFORM_METER_CENSUS_CHILD";
    const READY: &str = "platform-meter-census-child-ready";
    const ALLOC_BYTES: usize = 6 * 1024 * 1024;
    const MIN_REPORTED_BYTES: u64 = 4 * 1024 * 1024;
    const CHILD_BOUND: Duration = Duration::from_secs(60);

    enum Output {
        Ready,
        Closed,
        Failed(io::Error),
    }

    struct Reaped(Child);

    impl Reaped {
        fn wait_for_exit(&mut self, output: &mpsc::Receiver<Output>) -> ExitStatus {
            loop {
                match output.recv_timeout(CHILD_BOUND) {
                    Ok(Output::Ready) => {}
                    Ok(Output::Closed) => break,
                    Ok(Output::Failed(error)) => panic!("reading child output after its stdin closed: {error}"),
                    Err(mpsc::RecvTimeoutError::Timeout) => panic!("child never exited after its stdin closed within {CHILD_BOUND:?}"),
                    Err(mpsc::RecvTimeoutError::Disconnected) => panic!("child output reader ended without reporting"),
                }
            }
            self.0.wait().expect("wait child")
        }
    }

    impl Drop for Reaped {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn the_precise_thread_clock_is_fine_from_its_first_read() {
        let before = thread_cpu_ns();
        let first = precise_thread_ns();
        let set_up = thread_cpu_ns().saturating_sub(before);
        assert!(set_up < 100_000_000, "the first read of the precise thread clock spent {set_up} ns of this thread");
        let mut next = precise_thread_ns();
        while next == first {
            next = precise_thread_ns();
        }
        let step = next - first;
        assert!(step < 1_000_000, "the precise thread clock moved in a step of {step} ns");
    }

    #[test]
    fn child_census_tracks_live_memory_and_retires_exited_handle() {
        if std::env::var_os(CHILD_ENV).is_some() {
            let mut hold = vec![0u8; ALLOC_BYTES];
            for (index, byte) in hold.iter_mut().step_by(4096).enumerate() {
                *byte = (index & 0xff) as u8;
            }
            std::hint::black_box(&hold);
            println!("\n{READY}");
            std::io::stdout().flush().expect("flush ready");
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            std::hint::black_box(&hold);
            return;
        }
        let exe = std::env::current_exe().expect("current test exe");
        let mut child = Reaped(
            Command::new(exe)
                .args(["--exact", "meter::tests::child_census_tracks_live_memory_and_retires_exited_handle", "--nocapture", "--test-threads", "1"])
                .env(CHILD_ENV, "1")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn child"),
        );
        let stdout = child.0.stdout.take().expect("child stdout");
        let (sender, output) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let sent = match line {
                    Ok(line) if line.contains(READY) => sender.send(Output::Ready),
                    Ok(_) => Ok(()),
                    Err(error) => {
                        let _ = sender.send(Output::Failed(error));
                        return;
                    }
                };
                if sent.is_err() {
                    return;
                }
            }
            let _ = sender.send(Output::Closed);
        });
        match output.recv_timeout(CHILD_BOUND) {
            Ok(Output::Ready) => {}
            Ok(Output::Closed) => panic!("child never printed {READY}: its output closed first"),
            Ok(Output::Failed(error)) => panic!("child never printed {READY}: reading its output failed: {error}"),
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("child never printed {READY} within {CHILD_BOUND:?}"),
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("child never printed {READY}: its output reader ended"),
        }

        let mut census = ChildCensus::new();
        let id = census.track_child("worker", &child.0).expect("track child handle");
        assert_eq!(census.tracked_count(), 1);
        assert_eq!(census.active_count(), 1);
        let live = census.sample();
        assert_eq!(live.children.len(), 1);
        assert!(live.children[0].alive);
        assert_eq!(live.children[0].id, id);
        assert_eq!(live.children[0].role, "worker");
        assert!(live.children[0].current.private >= MIN_REPORTED_BYTES, "child private bytes {:?}", live.children[0]);
        assert_eq!(live.live_children_private, live.children[0].current.private);
        assert_eq!(live.total_private, live.app.private.saturating_add(live.live_children_private));

        drop(child.0.stdin.take());
        let status = child.wait_for_exit(&output);
        assert!(status.success(), "child exited with {status}");

        assert_eq!(census.active_count(), 0);
        let after = census.sample();
        assert!(!after.children[0].alive);
        assert_eq!(after.live_children_private, 0);
        assert_eq!(after.total_private, after.app.private);
        assert!(after.children[0].observed_peak_private >= MIN_REPORTED_BYTES);

        let pruned = census.prune_exited();
        assert_eq!(pruned.len(), 1);
        assert_eq!(pruned[0].id, id);
        assert_eq!(census.tracked_count(), 0);
    }
}
