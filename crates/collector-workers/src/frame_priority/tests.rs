use super::*;
use std::sync::Arc;

fn fixture(high: bool) -> Arc<Pipeline> {
    let pipeline = Arc::new(Pipeline::new());
    if !high {
        for _ in 0..collector_extended_support::hourly::BUFFERS {
            pipeline.publish();
        }
    }
    // SAFETY: Only the current session's designated thread registers this role.
    unsafe { pipeline.register(Role::Decode) };
    pipeline
}
fn change(pipeline: &Pipeline, high: bool) {
    pipeline.available.store(
        if high {
            0
        } else {
            collector_extended_support::hourly::BUFFERS
        },
        Ordering::SeqCst,
    );
    pipeline.refresh();
}

fn apply(pipeline: &Pipeline, budget: &mut Budget, now: u64, native: &AtomicU32) {
    pipeline.reconcile(
        budget,
        || now,
        |_, _, value| {
            native.store(value, Ordering::SeqCst);
            true
        },
    );
}

#[test]
fn every_final_read_registration_and_syscall_race_retries_off_callback() {
    for boundary in [
        Boundary::WriterRegistered,
        Boundary::DesiredRead,
        Boundary::BeforeSyscall,
        Boundary::AfterSyscall,
        Boundary::Published,
        Boundary::FinalDesiredRead,
    ] {
        for high in [false, true] {
            let pipeline = fixture(high);
            let _callback = pipeline.callback();
            pipeline.targets[0]
                .get()
                .unwrap()
                .applied
                .store(UNKNOWN, Ordering::SeqCst);
            let weak = Arc::downgrade(&pipeline);
            let fired = Arc::new(AtomicBool::new(false));
            let hook_fired = Arc::clone(&fired);
            assert!(
                pipeline
                    .hook
                    .set(Box::new(move |at| {
                        if at == boundary && !hook_fired.swap(true, Ordering::SeqCst) {
                            change(&weak.upgrade().unwrap(), !high);
                        }
                    }))
                    .is_ok()
            );
            let native = AtomicU32::new(1);
            let mut budget = Budget::default();
            apply(&pipeline, &mut budget, 0, &native);
            assert!(fired.load(Ordering::SeqCst), "{boundary:?}");
            apply(&pipeline, &mut budget, 0, &native);
            assert_eq!(
                native.load(Ordering::SeqCst),
                if high { 0 } else { 2 },
                "{boundary:?}"
            );
            assert!(!pipeline.pending.load(Ordering::SeqCst), "{boundary:?}");
        }
    }
}
