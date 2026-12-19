use super::{CONTROL, Control, Ordering, observe};
use std::{arch::asm, sync::atomic::AtomicBool, thread};

fn callback() {
    // SAFETY: supply the same site word as the collector's entry stubs. The
    // callback restores all registers and returns with the site still present.
    unsafe {
        asm!("push 1", "call {entry}", "add rsp, 8", entry = sym observe);
    }
}

#[test]
fn a_spurious_futex_wakeup_does_not_interrupt_recording() {
    let control = Control::default();
    // SAFETY: gettid takes no arguments and returns this test thread's id.
    control
        .pid
        .store(unsafe { libc::gettid() } as u32, Ordering::Relaxed);
    control.arm();
    CONTROL.store(std::ptr::from_ref(&control).cast_mut(), Ordering::Release);
    let returned = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            let wake = || {
                // SAFETY: the gate is aligned and remains live until the thread joins.
                unsafe { libc::syscall(libc::SYS_futex, &control.gate, libc::FUTEX_WAKE, 1) }
            };
            for _ in 0..2 {
                while wake() != 1 {
                    assert_eq!(control.interrupted.load(Ordering::Acquire), 0);
                    assert!(!returned.load(Ordering::Acquire));
                    thread::yield_now();
                }
            }
            control.resume();
        });
        callback();
        returned.store(true, Ordering::Release);
    });
    control.disarm();
    callback();
    assert_eq!(control.attempted.load(Ordering::Acquire), 1);
    control.arm();
    returned.store(false, Ordering::Release);
    thread::scope(|scope| {
        scope.spawn(|| {
            while !control.pending() {
                assert_eq!(control.interrupted.load(Ordering::Acquire), 0);
                assert!(!returned.load(Ordering::Acquire));
                thread::yield_now();
            }
            control.disarm();
        });
        callback();
        returned.store(true, Ordering::Release);
    });
    CONTROL.store(std::ptr::null_mut(), Ordering::Release);
    assert_eq!(control.interrupted.load(Ordering::Acquire), 0);
    assert_eq!(control.attempted.load(Ordering::Acquire), 2);
    assert_eq!(control.cancelled.load(Ordering::Acquire), 1);
}
