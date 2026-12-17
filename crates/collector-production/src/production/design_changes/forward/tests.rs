use super::*;
use std::sync::atomic::{AtomicBool, AtomicU64};

static TEST: Mutex<()> = Mutex::new(());
static EVENTS: AtomicU64 = AtomicU64::new(0);
static LIVE: AtomicBool = AtomicBool::new(false);
fn event(value: u64) {
    EVENTS
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |old| {
            Some(old * 16 + value)
        })
        .unwrap();
}
fn enabled(value: Availability) {
    LIVE.store(value.is_current(), Ordering::SeqCst);
}
unsafe fn receive(writer: Writer, pointer: usize, phase: Phase) {
    assert_eq!(writer, Writer::Update);
    assert_eq!(pointer, 0x1234);
    event(match phase {
        Phase::Before => 1,
        Phase::After => 3,
        Phase::Unwound => 4,
    });
}
static RECEIVER: Forwarder = Forwarder {
    call: receive,
    enabled,
};

#[test]
fn live_removal_waits_for_the_paired_return_and_allows_reregistration() {
    let _serial = TEST.lock().unwrap();
    let forwarding: &'static Forwarding = Box::leak(Box::new(Forwarding::new(|| false)));
    forwarding.available(true);
    forwarding.register(Some(&RECEIVER));
    EVENTS.store(0, Ordering::SeqCst);
    let carry = forwarding.capability(forwarding.admission.load(Ordering::SeqCst));
    assert!(carry.is_current());
    let removed = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let invocation = unsafe { forwarding.begin(Writer::Update, 0x1234) }.unwrap();
        let removal = &removed;
        let control = &forwarding;
        let removal_thread = scope.spawn(move || {
            control.register(None);
            removal.store(true, Ordering::SeqCst);
        });
        while !forwarding.receiver.load(Ordering::SeqCst).is_null() {
            std::thread::yield_now();
        }
        assert!(!removed.load(Ordering::SeqCst));
        assert!(
            !carry.is_current(),
            "dispatch withdrawal revokes existing carry immediately"
        );
        assert!(LIVE.load(Ordering::SeqCst));
        assert!(unsafe { forwarding.begin(Writer::Update, 0x1234) }.is_none());
        unsafe { invocation.finish() };
        removal_thread.join().unwrap();
        assert!(removed.load(Ordering::SeqCst));
    });
    assert!(!LIVE.load(Ordering::SeqCst));
    assert_eq!(EVENTS.load(Ordering::SeqCst), 0x13);
    forwarding.register(Some(&RECEIVER));
    assert!(LIVE.load(Ordering::SeqCst));
    assert!(
        !carry.is_current(),
        "reregistration must not revive an earlier baseline"
    );
    forwarding.register(None);
}

#[test]
fn a_publisher_paused_after_admission_cas_cannot_enable_after_reset() {
    let _serial = TEST.lock().unwrap();
    let forwarding: &'static Forwarding = Box::leak(Box::new(Forwarding::new(|| false)));
    forwarding.register(Some(&RECEIVER));
    let pause = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let pause = &pause;
        let publisher = scope.spawn(move || {
            forwarding.available_at_with(forwarding.admission.load(Ordering::SeqCst), true, || {
                pause.wait();
                pause.wait();
            })
        });
        pause.wait();
        let stale = forwarding.capability(forwarding.admission.load(Ordering::SeqCst));
        forwarding.invalidate();
        assert!(!LIVE.load(Ordering::SeqCst));
        assert!(!stale.is_current());
        assert!(unsafe { forwarding.begin(Writer::MoveAssign, 0x1234) }.is_none());
        pause.wait();
        publisher.join().unwrap();
        assert!(!LIVE.load(Ordering::SeqCst));
        assert!(forwarding.receiver.load(Ordering::SeqCst).is_null());
    });
    forwarding.register(None);
}


static GAP_WRITERS: collector_certificates::watch_registry::WatchRegistry =
    collector_certificates::watch_registry::WatchRegistry::new();
static MOVE_EVENTS: AtomicU64 = AtomicU64::new(0);
static GAP_DRAIN_SEEN: AtomicBool = AtomicBool::new(false);
unsafe fn receive_move(writer: Writer, pointer: usize, phase: Phase) {
    assert_eq!(writer, Writer::MoveAssign);
    assert_eq!(pointer, 0x1234);
    MOVE_EVENTS.fetch_or(
        match phase {
            Phase::Before => 1,
            Phase::After => 2,
            Phase::Unwound => 4,
        },
        Ordering::SeqCst,
    );
}
static MOVE_RECEIVER: Forwarder = Forwarder {
    call: receive_move,
    enabled,
};
fn gap_writers_active() -> bool {
    let active = GAP_WRITERS.active() != 0;
    if active {
        GAP_DRAIN_SEEN.store(true, Ordering::SeqCst);
    }
    active
}

#[test]
fn withdraw_then_register_waits_for_rejected_move_return_or_unwind() {
    let _serial = TEST.lock().unwrap();
    for unwind in [false, true] {
        let forwarding: &'static Forwarding =
            Box::leak(Box::new(Forwarding::new(gap_writers_active)));
        forwarding.available(true);
        forwarding.register(Some(&MOVE_RECEIVER));
        let old = forwarding.capability(forwarding.admission.load(Ordering::SeqCst));
        forwarding.invalidate();
        let rejected = std::sync::Barrier::new(2);
        let resume = std::sync::Barrier::new(2);
        let registered = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                let result = std::panic::catch_unwind(|| {
                    let _flight = GAP_WRITERS.notify(0);
                    assert!(unsafe { forwarding.begin(Writer::MoveAssign, 0x1234) }.is_none());
                    rejected.wait();
                    resume.wait();
                    if unwind {
                        panic!("synthetic rejected move unwinds");
                    }
                });
                assert_eq!(result.is_err(), unwind);
            });
            rejected.wait();
            GAP_DRAIN_SEEN.store(false, Ordering::SeqCst);
            let registration = scope.spawn(|| {
                forwarding.register(Some(&MOVE_RECEIVER));
                forwarding.available(true);
                registered.store(true, Ordering::SeqCst);
            });
            while !GAP_DRAIN_SEEN.load(Ordering::SeqCst) && !registered.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            let published_early = registered.load(Ordering::SeqCst);
            let old_current = old.is_current();
            let candidate_current = forwarding
                .capability(forwarding.admission.load(Ordering::SeqCst))
                .is_current();
            resume.wait();
            writer.join().unwrap();
            registration.join().unwrap();
            assert!(!published_early);
            assert!(!old_current);
            assert!(!candidate_current);
            assert!(registered.load(Ordering::SeqCst));
            assert!(
                forwarding
                    .capability(forwarding.admission.load(Ordering::SeqCst))
                    .is_current()
            );
            let _flight = GAP_WRITERS.notify(0);
            let invocation = unsafe { forwarding.begin(Writer::MoveAssign, 0x1234) }.unwrap();
            unsafe { invocation.finish() };
        });
        forwarding.register(None);
    }
}
