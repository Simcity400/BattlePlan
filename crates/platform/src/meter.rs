#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub private: u64,
    pub peak_private: u64,
    pub working_set: u64,
}

#[cfg(windows)]
mod os {
    use super::Memory;
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetCurrentThread, GetProcessTimes, GetThreadTimes, SetPriorityClass,
    };
    use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;
    use std::sync::OnceLock;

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

    static RATE: OnceLock<f64> = OnceLock::new();

    pub fn calibrated() -> bool {
        RATE.get().is_some()
    }

    fn ns_per_cycle() -> f64 {
        *RATE.get_or_init(|| {
            let (t0, c0) = (thread_cpu_ns(), cycles());
            let mut spin = 0u64;
            while thread_cpu_ns().saturating_sub(t0) < 250_000_000 {
                spin = std::hint::black_box(spin.wrapping_add(1));
            }
            let (t1, c1) = (thread_cpu_ns(), cycles());
            (t1 - t0) as f64 / (c1.saturating_sub(c0)).max(1) as f64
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
        // SAFETY: the counters struct is plain data that the call fills; zero is a valid starting value.
        let mut counters: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
        let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>()).unwrap_or(u32::MAX);
        counters.cb = size;
        // SAFETY: the out-pointer is a correctly sized local and the process pseudo-handle is always valid.
        let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut counters).cast(), size) };
        if ok == 0 {
            return Memory::default();
        }
        Memory { private: counters.PrivateUsage as u64, peak_private: counters.PeakPagefileUsage as u64, working_set: counters.WorkingSetSize as u64 }
    }

    pub fn lower_priority() -> bool {
        // SAFETY: the pseudo-handle of the current process is always valid.
        unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) != 0 }
    }
}

#[cfg(target_os = "linux")]
mod os {
    use super::Memory;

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

    pub fn calibrated() -> bool {
        false
    }

    pub fn memory() -> Memory {
        let Ok(status) = std::fs::read_to_string("/proc/self/status") else { return Memory::default() };
        let field = |name: &str| {
            status.lines().find_map(|line| line.strip_prefix(name)).and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse::<u64>().ok()).map_or(0, |kb| kb * 1024)
        };
        Memory { private: field("RssAnon:"), peak_private: field("VmHWM:"), working_set: field("VmRSS:") }
    }

    pub fn lower_priority() -> bool {
        // SAFETY: setpriority on the calling process with a fixed niceness has no memory effects.
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) == 0 }
    }
}

pub use os::{calibrated, lower_priority, memory, precise_thread_ns, process_cpu_ns, thread_cpu_ns};
