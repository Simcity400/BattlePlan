use super::*;
use collector_test_support::with_allocations_denied;
use std::{cell::Cell, hint::black_box, sync::mpsc, thread::JoinHandle};
use windows_sys::Win32::Foundation::{
    STATUS_ACCESS_DENIED, STATUS_ALERTED, STATUS_INVALID_HANDLE, STATUS_TIMEOUT,
};

struct TestThreads {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl TestThreads {
    fn new() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            threads: Vec::new(),
        }
    }

    fn finish(&mut self) -> bool {
        self.stop.store(true, Ordering::Release);
        let mut healthy = true;
        for thread in self.threads.drain(..) {
            healthy &= thread.join().is_ok();
        }
        healthy
    }
}

impl Drop for TestThreads {
    fn drop(&mut self) {
        self.finish();
    }
}

#[test]
fn worker_sampler_resume_retries_publish_before_delay_and_retain_unproved_holds() {
    let statuses = [
        STATUS_TIMEOUT,
        STATUS_ALERTED,
        STATUS_INVALID_HANDLE,
        STATUS_ACCESS_DENIED,
    ];
    for previous_count in [0, 1, 4] {
        let retries = AtomicU64::new(0);
        let attempts = Cell::new(0_usize);
        let waits = Cell::new(0_usize);
        let mut delays = 0;
        let mut visible = true;
        let resumed = resume_until_released(
            &retries,
            || {
                attempts.set(attempts.get() + 1);
                if attempts.get() <= statuses.len() {
                    u32::MAX
                } else {
                    previous_count
                }
            },
            || {
                let status = statuses[waits.get()];
                waits.set(waits.get() + 1);
                status
            },
            || {
                visible &= retries.load(Ordering::Relaxed) == attempts.get() as u64;
                delays += 1;
            },
        );
        assert!(resumed && visible);
        assert_eq!(attempts.get(), statuses.len() + 1);
        assert_eq!(waits.get(), statuses.len());
        assert_eq!(delays, statuses.len());
        assert_eq!(retries.load(Ordering::Relaxed), statuses.len() as u64);
    }
}

struct LocalCallback<'a> {
    gate: &'a GameGate,
    region: &'a AtomicU16,
}

impl<'a> LocalCallback<'a> {
    fn enter(gate: &'a GameGate, region: &'a AtomicU16) -> Self {
        region.store(1, Ordering::SeqCst);
        gate.in_callback.store(true, Ordering::SeqCst);
        Self { gate, region }
    }
}

impl Drop for LocalCallback<'_> {
    fn drop(&mut self) {
        self.region.store(2, Ordering::SeqCst);
        self.gate.leave();
        self.region.store(0, Ordering::SeqCst);
    }
}

struct LocalClaim<'a>(&'a GameGate);

impl<'a> LocalClaim<'a> {
    fn take(gate: &'a GameGate) -> Option<Self> {
        gate.claim().then_some(Self(gate))
    }
}

impl Drop for LocalClaim<'_> {
    fn drop(&mut self) {
        self.0.touching.store(false, Ordering::SeqCst);
    }
}

#[test]
fn worker_sampler_game_handshake_stays_in_callback_or_exit_and_discards_exit_race() {
    let mut running = TestThreads::new();
    let gate = Arc::new(GameGate::new());
    let region = Arc::new(AtomicU16::new(0));
    let leave_first = Arc::new(AtomicBool::new(false));
    let exits = Arc::new(AtomicU64::new(0));
    let (id_tx, id_rx) = mpsc::channel();
    let stop = Arc::clone(&running.stop);
    let worker_gate = Arc::clone(&gate);
    let worker_region = Arc::clone(&region);
    let worker_leave = Arc::clone(&leave_first);
    let worker_exits = Arc::clone(&exits);
    running.threads.push(thread::spawn(move || {
        let _ = id_tx.send(unsafe { GetCurrentThreadId() });
        {
            let _callback = LocalCallback::enter(&worker_gate, &worker_region);
            while !worker_leave.load(Ordering::Acquire) && !stop.load(Ordering::Acquire) {
                std::hint::spin_loop();
            }
        }
        worker_exits.fetch_add(1, Ordering::Release);
        while !stop.load(Ordering::Acquire) {
            {
                let _callback = LocalCallback::enter(&worker_gate, &worker_region);
                for _ in 0..128 {
                    std::hint::spin_loop();
                }
            }
            worker_exits.fetch_add(1, Ordering::Release);
            for _ in 0..32 {
                std::hint::spin_loop();
            }
        }
    }));
    let id = id_rx.recv_timeout(collector_test_support::TEST_HANG_GUARD);
    let mut target = id.ok().and_then(|id| Target::open(id, 7, 0, 0));
    if let Some(target) = &mut target {
        target.job = Some(SampledJob::fixture(Arc::clone(&region)));
    }
    let mut scratch = Scratch::default();
    let guard = Instant::now() + collector_test_support::TEST_HANG_GUARD;
    let waited = |what: &str| assert!(Instant::now() < guard, "{what} within the hang guard");
    let mut forced_claim = None;
    while forced_claim.is_none() {
        forced_claim = LocalClaim::take(&gate);
        waited("the fake game entered no callback to claim");
        thread::yield_now();
    }
    let claimed_first = forced_claim.is_some();
    leave_first.store(true, Ordering::Release);
    while gate.in_callback.load(Ordering::SeqCst) {
        waited("the claimed callback never cleared");
        thread::yield_now();
    }
    let forced_clear = claimed_first && !gate.in_callback.load(Ordering::SeqCst);
    let forced_capture = forced_clear
        && target
            .as_ref()
            .is_some_and(|target| capture_window(target, &mut scratch));
    let forced_region = scratch.job;
    let exits_before_release = exits.load(Ordering::Acquire);
    drop(forced_claim);
    while exits.load(Ordering::Acquire) == 0 {
        waited("the callback did not exit after release");
        thread::yield_now();
    }
    let first_exit_completed = exits.load(Ordering::Acquire) != 0;
    let mut captures = 0;
    let mut outside = 0;
    let mut invalid_region = 0;
    let mut discarded = u64::from(forced_capture);
    if let Some(target) = &target {
        while captures < 256 {
            waited("the sampler did not make 256 handshake captures");
            if let Some(claim) = LocalClaim::take(&gate) {
                if capture_window(target, &mut scratch) {
                    captures += 1;
                    outside += u64::from(scratch.job == 0);
                    invalid_region += u64::from(scratch.job > 2);
                    discarded += u64::from(!gate.in_callback.load(Ordering::SeqCst));
                }
                drop(claim);
            }
            thread::yield_now();
        }
    }
    gate.touching.store(false, Ordering::SeqCst);
    let joined = running.finish();
    assert!(joined);
    assert!(target.is_some(), "could not open fake game thread");
    assert!(claimed_first && forced_clear && forced_capture);
    assert_eq!(
        forced_region, 2,
        "forced race left the callback exit region"
    );
    assert_eq!(
        exits_before_release, 0,
        "callback escaped a held sampler claim"
    );
    assert!(
        first_exit_completed,
        "exit wait did not terminate after release"
    );
    assert!(captures > 0, "no repeated handshake captures");
    assert_eq!(outside, 0, "suspended fake game outside its callback");
    assert_eq!(invalid_region, 0);
    assert!(
        discarded > 0,
        "clear-before-suspend exit race was not exercised"
    );
    assert!(!gate.in_callback.load(Ordering::SeqCst));
    assert!(!gate.touching.load(Ordering::SeqCst));
    assert_eq!(region.load(Ordering::Acquire), 0);
}
