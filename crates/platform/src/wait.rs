use std::io;
use std::time::{Duration, Instant};

pub trait Clock {
    fn now(&self) -> Duration;
}

pub trait Sleep {
    fn sleep(&mut self, longest: Duration);
}

pub fn until<T>(deadline: Duration, clock: &impl Clock, sleep: &mut impl Sleep, mut take: impl FnMut() -> Option<T>) -> Option<T> {
    loop {
        if let Some(arrived) = take() {
            return Some(arrived);
        }
        let now = clock.now();
        if now >= deadline {
            return None;
        }
        sleep.sleep(deadline - now);
    }
}

pub struct Monotonic {
    origin: Instant,
}

impl Monotonic {
    pub fn new() -> Self {
        Self { origin: Instant::now() }
    }

    pub fn at(&self, instant: Instant) -> Duration {
        instant.saturating_duration_since(self.origin)
    }
}

impl Default for Monotonic {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for Monotonic {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }
}

#[derive(Clone)]
pub struct Ringer(os::Ringer);

impl Ringer {
    pub fn ring(&self) {
        self.0.ring();
    }
}

pub struct Waiter(os::Waiter);

impl Waiter {
    pub fn new() -> io::Result<(Waiter, Ringer)> {
        let (waiter, ringer) = os::pair()?;
        Ok((Waiter(waiter), Ringer(ringer)))
    }
}

impl Sleep for Waiter {
    fn sleep(&mut self, longest: Duration) {
        self.0.sleep(longest);
    }
}

#[cfg(windows)]
mod os {
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::sync::Arc;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Threading::{CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateEventW, CreateWaitableTimerExW, INFINITE, SetEvent, SetWaitableTimer, TIMER_ALL_ACCESS, WaitForMultipleObjects, WaitForSingleObject};

    #[derive(Clone)]
    pub struct Ringer(Arc<OwnedHandle>);

    impl Ringer {
        pub fn ring(&self) {
            // SAFETY: the handle is an open event owned by this ringer's Arc.
            unsafe { SetEvent(self.0.as_raw_handle() as HANDLE) };
        }
    }

    pub struct Waiter {
        event: Arc<OwnedHandle>,
        timer: OwnedHandle,
    }

    fn owned(raw: HANDLE) -> io::Result<OwnedHandle> {
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: raw was just created by the caller's Create call and is owned by nothing else.
        Ok(unsafe { OwnedHandle::from_raw_handle(raw.cast()) })
    }

    fn timer() -> io::Result<OwnedHandle> {
        // SAFETY: null attributes and name ask for an unnamed timer with default security; a null return is checked.
        let precise = unsafe { CreateWaitableTimerExW(std::ptr::null(), std::ptr::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS) };
        owned(precise).or_else(|_| {
            // SAFETY: as above, without the high-resolution flag that Windows before 10 1803 lacks.
            owned(unsafe { CreateWaitableTimerExW(std::ptr::null(), std::ptr::null(), 0, TIMER_ALL_ACCESS) })
        })
    }

    pub fn pair() -> io::Result<(Waiter, Ringer)> {
        // SAFETY: null attributes and name ask for an unnamed auto-reset event, initially unset; a null return is checked.
        let event = Arc::new(owned(unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) })?);
        Ok((Waiter { event: Arc::clone(&event), timer: timer()? }, Ringer(event)))
    }

    impl Waiter {
        pub fn sleep(&mut self, longest: Duration) {
            let due = -i64::try_from(longest.as_nanos().div_ceil(100)).unwrap_or(i64::MAX);
            let (event, timer) = (self.event.as_raw_handle() as HANDLE, self.timer.as_raw_handle() as HANDLE);
            // SAFETY: the timer is an open waitable timer owned by this waiter and due is a local relative time.
            let armed = unsafe { SetWaitableTimer(timer, &raw const due, 0, None, std::ptr::null(), 0) } != 0;
            if armed {
                let both = [event, timer];
                // SAFETY: both handles are open and owned by this waiter for the length of the call.
                unsafe { WaitForMultipleObjects(2, both.as_ptr(), 0, INFINITE) };
            } else {
                let ms = u32::try_from(longest.as_millis().max(1)).unwrap_or(INFINITE - 1);
                // SAFETY: the event is open and owned by this waiter for the length of the call.
                unsafe { WaitForSingleObject(event, ms) };
            }
        }
    }
}

#[cfg(not(windows))]
mod os {
    use std::io;
    use std::sync::{Arc, Condvar, Mutex, PoisonError};
    use std::time::Duration;

    type Bell = Arc<(Mutex<bool>, Condvar)>;

    #[derive(Clone)]
    pub struct Ringer(Bell);

    impl Ringer {
        pub fn ring(&self) {
            let (rung, bell) = &*self.0;
            *rung.lock().unwrap_or_else(PoisonError::into_inner) = true;
            bell.notify_one();
        }
    }

    pub struct Waiter(Bell);

    pub fn pair() -> io::Result<(Waiter, Ringer)> {
        let bell: Bell = Arc::default();
        Ok((Waiter(Arc::clone(&bell)), Ringer(bell)))
    }

    impl Waiter {
        pub fn sleep(&mut self, longest: Duration) {
            let (rung, bell) = &*self.0;
            let held = rung.lock().unwrap_or_else(PoisonError::into_inner);
            let (mut held, _) = bell.wait_timeout_while(held, longest, |rung| !*rung).unwrap_or_else(PoisonError::into_inner);
            *held = false;
        }
    }
}
