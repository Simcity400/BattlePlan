use std::time::Duration;

#[derive(Clone, Copy)]
struct CalibrationReading {
    before: Duration,
    cycles: u64,
    after: Duration,
}

#[derive(Clone, Copy)]
struct CalibrationSample {
    start: CalibrationReading,
    end: CalibrationReading,
}

impl CalibrationSample {
    fn estimate(self) -> Option<(Duration, u64)> {
        let start_skew = self.start.after.checked_sub(self.start.before)?;
        let end_skew = self.end.after.checked_sub(self.end.before)?;
        let skew = start_skew.checked_add(end_skew)?;
        let interval = self.end.before.checked_sub(self.start.after)?;
        if interval < Duration::from_millis(10) || skew > interval / 1000 {
            return None;
        }
        let elapsed = interval.checked_add(skew / 2)?;
        Some((
            skew,
            calibrated_hz(self.start.cycles, self.end.cycles, elapsed)?,
        ))
    }
}

fn select_calibration(samples: impl IntoIterator<Item = CalibrationSample>) -> Option<u64> {
    samples
        .into_iter()
        .filter_map(CalibrationSample::estimate)
        .min_by_key(|(skew, _)| *skew)
        .map(|(_, hz)| hz)
}

pub fn cpu_clock_hz() -> Option<u64> {
    #[cfg(all(windows, any(target_arch = "x86", target_arch = "x86_64")))]
    {
        static HZ: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
        *HZ.get_or_init(|| {
            #[cfg(target_arch = "x86")]
            use std::arch::x86::{__cpuid, _mm_lfence, _rdtsc};
            #[cfg(target_arch = "x86_64")]
            use std::arch::x86_64::{__cpuid, _mm_lfence, _rdtsc};
            use std::time::Instant;
            if __cpuid(0x8000_0000).eax < 0x8000_0007 || __cpuid(0x8000_0007).edx & (1 << 8) == 0 {
                return None;
            }
            let stamp = || unsafe {
                _mm_lfence();
                let cycles = _rdtsc();
                _mm_lfence();
                cycles
            };
            let origin = Instant::now();
            let read = || {
                let before = origin.elapsed();
                let cycles = stamp();
                let after = origin.elapsed();
                CalibrationReading {
                    before,
                    cycles,
                    after,
                }
            };
            let samples: [_; 5] = std::array::from_fn(|_| {
                let start = read();
                std::thread::sleep(Duration::from_millis(10));
                CalibrationSample { start, end: read() }
            });
            select_calibration(samples)
        })
    }
    #[cfg(not(all(windows, any(target_arch = "x86", target_arch = "x86_64"))))]
    None
}

pub(super) fn current() -> Option<Duration> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{Foundation::HANDLE, System::Threading::GetCurrentThread};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn QueryThreadCycleTime(thread: HANDLE, cycles: *mut u64) -> i32;
        }
        let hz = cpu_clock_hz()?;
        let mut cycles = 0;
        if unsafe { QueryThreadCycleTime(GetCurrentThread(), &raw mut cycles) } == 0 {
            return None;
        }
        cycles_duration(cycles, hz)
    }
    #[cfg(target_os = "linux")]
    {
        let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: time is writable; this thread's CPU clock always exists.
        if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) } != 0 {
            return None;
        }
        Some(Duration::new(u64::try_from(time.tv_sec).ok()?, u32::try_from(time.tv_nsec).ok()?))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    None
}

fn calibrated_hz(before: u64, after: u64, elapsed: Duration) -> Option<u64> {
    if elapsed < Duration::from_millis(10) {
        return None;
    }
    let cycles = after.checked_sub(before)?;
    let hz = u128::from(cycles) * 1_000_000_000 / elapsed.as_nanos();
    u64::try_from(hz).ok().filter(|hz| *hz != 0)
}

fn cycles_duration(cycles: u64, hz: u64) -> Option<Duration> {
    if hz == 0 {
        return None;
    }
    let ns = u128::from(cycles) * 1_000_000_000 / u128::from(hz);
    Some(Duration::new(
        u64::try_from(ns / 1_000_000_000).ok()?,
        (ns % 1_000_000_000) as u32,
    ))
}
