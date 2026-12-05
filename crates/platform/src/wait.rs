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

#[cfg(test)]
mod tests {
    use super::{Clock, Sleep, until};
    use std::cell::Cell;
    use std::collections::VecDeque;
    use std::time::Duration;

    const DEADLINE: Duration = Duration::from_micros(8_333);

    struct Scripted<'a> {
        now: &'a Cell<Duration>,
        arrivals: VecDeque<(Duration, u32)>,
        landed: &'a std::cell::RefCell<VecDeque<u32>>,
        sleeps: u32,
    }

    struct At<'a>(&'a Cell<Duration>);

    impl Clock for At<'_> {
        fn now(&self) -> Duration {
            self.0.get()
        }
    }

    impl Sleep for Scripted<'_> {
        fn sleep(&mut self, longest: Duration) {
            self.sleeps += 1;
            let woken = self.now.get() + longest;
            match self.arrivals.front().copied() {
                Some((at, what)) if at <= woken => {
                    self.arrivals.pop_front();
                    self.now.set(at.max(self.now.get()));
                    self.landed.borrow_mut().push_back(what);
                }
                _ => self.now.set(woken),
            }
        }
    }

    fn run(arrivals: &[(Duration, u32)], wanted: u32) -> (Duration, Option<u32>, u32) {
        let now = Cell::new(Duration::ZERO);
        let landed = std::cell::RefCell::new(VecDeque::new());
        let mut sleep = Scripted { now: &now, arrivals: arrivals.iter().copied().collect(), landed: &landed, sleeps: 0 };
        let mut found = None;
        while let Some(what) = until(DEADLINE, &At(&now), &mut sleep, || landed.borrow_mut().pop_front()) {
            if what == wanted {
                found = Some(what);
                break;
            }
        }
        (now.get(), found, sleep.sleeps)
    }

    #[test]
    fn a_wait_ends_when_its_answer_arrives_or_at_its_deadline_never_later() {
        let us = Duration::from_micros;
        assert_eq!(run(&[(us(3_100), 1)], 1), (us(3_100), Some(1), 1), "an answer before the deadline ends the wait when it arrives");
        assert_eq!(run(&[(us(12_000), 1)], 1), (DEADLINE, None, 1), "a late answer leaves the wait at its deadline");
        assert_eq!(run(&[(us(1_000), 7), (us(2_000), 8), (us(5_000), 1)], 1), (us(5_000), Some(1), 3), "other replies on the way do not restart the wait");
        assert_eq!(run(&[(us(1_000), 7), (us(9_000), 1)], 1), (DEADLINE, None, 2), "after another reply the wait still ends at the first deadline");
        assert_eq!(run(&[(DEADLINE, 1)], 1), (DEADLINE, Some(1), 1), "an answer at the deadline itself is taken");
        let now = Cell::new(DEADLINE + us(1));
        let landed = std::cell::RefCell::new(VecDeque::<u32>::new());
        let mut sleep = Scripted { now: &now, arrivals: VecDeque::new(), landed: &landed, sleeps: 0 };
        assert_eq!(until(DEADLINE, &At(&now), &mut sleep, || landed.borrow_mut().pop_front()), None);
        assert_eq!(sleep.sleeps, 0, "a frame already past its deadline does not wait at all");
    }

    #[test]
    fn a_ring_before_the_wait_is_kept_for_it() {
        let (mut waiter, ringer) = super::Waiter::new().unwrap();
        ringer.ring();
        waiter.sleep(Duration::from_secs(3_600));
    }
}
