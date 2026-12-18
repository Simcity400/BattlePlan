use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

struct Signal {
    generation: AtomicU64,
    admitted: AtomicU64,
}
impl Signal {
    const fn new() -> Self {
        Self {
            generation: AtomicU64::new(1),
            admitted: AtomicU64::new(0),
        }
    }
    #[inline]
    fn invalidate(&self) {
        self.admitted.store(0, Ordering::SeqCst);
        let generation = self.generation.load(Ordering::SeqCst);
        if self
            .generation
            .compare_exchange(
                generation,
                generation.saturating_add(1),
                Ordering::SeqCst,
                Ordering::SeqCst,
            )
            .is_err()
        {
            self.generation.store(u64::MAX, Ordering::SeqCst);
        }
    }
    fn boundary(&self, generation: u64, valid_clock: bool) {
        if !valid_clock {
            self.admitted.store(0, Ordering::SeqCst);
        } else if generation != u64::MAX && generation == self.generation.load(Ordering::SeqCst) {
            self.admitted.store(generation, Ordering::SeqCst);
        }
    }
    fn token(&self) -> Option<u64> {
        let admitted = self.admitted.load(Ordering::SeqCst);
        (admitted != 0 && admitted == self.generation.load(Ordering::SeqCst)).then_some(admitted)
    }
    fn observed_generation(&self, enabled: bool) -> Option<u64> {
        let generation = self.generation.load(Ordering::SeqCst);
        (enabled && generation != u64::MAX).then_some(generation)
    }
}
static SIGNAL: Signal = Signal::new();
static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn generation() -> u64 {
    SIGNAL.generation.load(Ordering::SeqCst)
}
pub fn observed_generation() -> Option<u64> {
    SIGNAL.observed_generation(ENABLED.load(Ordering::SeqCst))
}
pub fn token() -> Option<u64> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(token) = TEST_TOKEN.with(|token| token.get()) {
        return token;
    }
    ENABLED
        .load(Ordering::SeqCst)
        .then(|| SIGNAL.token())
        .flatten()
}
#[cfg(any(test, feature = "test-support"))]
thread_local! { static TEST_TOKEN: std::cell::Cell<Option<Option<u64>>> = const { std::cell::Cell::new(None) }; }
#[cfg(any(test, feature = "test-support"))]
pub fn invalidate_for_test() {
    SIGNAL.invalidate();
}
#[cfg(any(test, feature = "test-support"))]
pub fn observe_for_test(enabled: bool) {
    TEST_TOKEN.with(|token| token.set(Some(enabled.then_some(1))));
}
pub fn current(token: Option<u64>) -> bool {
    token.is_some() && token == self::token()
}
pub fn boundary(generation: u64, valid_clock: bool) {
    SIGNAL.boundary(generation, valid_clock && ENABLED.load(Ordering::SeqCst));
}
pub fn invalidating() -> bool {
    ENABLED.load(Ordering::SeqCst) && SIGNAL.token().is_none()
}
pub fn unavailable_reason() -> Option<&'static str> {
    observation_unavailable(ENABLED.load(Ordering::SeqCst), generation(), token())
}
fn observation_unavailable(
    enabled: bool,
    generation: u64,
    token: Option<u64>,
) -> Option<&'static str> {
    if generation == u64::MAX {
        return Some("native world occurrence exhausted or concurrent invalidation");
    }
    token.is_none().then_some(if enabled {
        "native world observation has not reached an hourly boundary"
    } else {
        "native world observation is disabled"
    })
}
#[inline]
pub fn invalidate() {
    SIGNAL.invalidate();
}
pub fn begin(generation: u64) {
    SIGNAL.generation.store(generation.max(1), Ordering::SeqCst);
}
pub fn disable() {
    ENABLED.store(false, Ordering::SeqCst);
    SIGNAL.admitted.store(0, Ordering::SeqCst);
}
pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_and_address_reuse_revoke_an_occurrence_before_the_next_boundary() {
        let signal = Signal::new();
        assert_eq!(signal.token(), None);
        signal.boundary(1, true);
        let before = signal.token().unwrap();
        signal.invalidate();
        assert_eq!(signal.token(), None);
        signal.boundary(2, true);
        assert_ne!(signal.token(), Some(before));
        signal.invalidate();
        signal.invalidate();
        assert_eq!(signal.token(), None);
        signal.boundary(4, true);
        assert_eq!(signal.token(), Some(before + 3));
    }
    #[test]
    fn invalidation_during_clock_read_cannot_admit_the_replacement() {
        let signal = Signal::new();
        signal.invalidate();
        signal.boundary(1, true);
        assert_eq!(signal.token(), None);
        signal.boundary(2, true);
        assert_eq!(signal.token(), Some(2));
    }

    #[test]
    fn load_invalidations_admit_at_the_first_clean_boundary_and_detach_reports_disabled() {
        let signal = Signal::new();
        let generation = || signal.generation.load(Ordering::SeqCst);
        for _ in 0..4 {
            let reading = generation();
            signal.invalidate();
            signal.boundary(reading, true);
            signal.boundary(generation(), false);
            assert_eq!(signal.token(), None);
        }
        signal.boundary(generation(), true);
        assert_eq!(signal.token(), Some(generation()));
        assert_eq!(
            observation_unavailable(true, generation(), signal.token()),
            None
        );
        signal.boundary(generation(), false);
        assert_eq!(
            observation_unavailable(false, generation(), signal.token()),
            Some("native world observation is disabled")
        );
    }
}
