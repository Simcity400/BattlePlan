use super::*;
use std::cell::{RefCell};

type ContextState = (Vec<Result<u64, u32>>, Vec<usize>, Vec<usize>);
thread_local! {
    static CONTEXTS: RefCell<ContextState> = RefCell::default();
}
pub(super) fn acquire(handle: HANDLE, context: &mut AlignedContext) -> Option<Result<(), u32>> {
    CONTEXTS.with(|state| {
        let mut state = state.borrow_mut();
        let (ips, calls, _) = &mut *state;
        if ips.is_empty() {
            return None;
        }
        assert_eq!(std::ptr::from_mut(context) as usize % 16, 0);
        assert_eq!(context.0.ContextFlags, CONTEXT_CONTROL_AMD64);
        let index = handle as usize - 1;
        calls[index] += 1;
        Some(ips[index].map(|ip| context.0.Rip = ip))
    })
}
pub(super) fn exited(handle: HANDLE) -> Option<bool> {
    CONTEXTS.with(|state| {
        let state = state.borrow();
        (!state.0.is_empty()).then(|| state.2.contains(&(handle as usize)))
    })
}
pub(super) fn counts() -> Vec<usize> {
    CONTEXTS.with(|state| state.borrow().1.clone())
}
pub(super) fn set_ips(ips: &[Result<u64, u32>]) {
    CONTEXTS.with(|state| state.borrow_mut().0.copy_from_slice(ips));
}
fn thread(id: u32, handle: usize) -> Thread {
    Thread {
        id,
        handle: handle as HANDLE,
        suspended: false,
        ip: None,
        sp: 0,
        exited: false,
        priority: None,
    }
}
pub(super) fn fixture(count: usize, ips: &[Result<u64, u32>]) -> ManuallyDrop<Threads> {
    CONTEXTS.with(|state| *state.borrow_mut() = (ips.to_vec(), vec![0; ips.len()], Vec::new()));
    let mut threads = Vec::with_capacity(count + count / 2 + 16);
    threads.extend((1..=count).map(|id| thread(id as u32, id)));
    ManuallyDrop::new(Threads {
        threads,
        excluded: Vec::new(),
        census: Vec::new(),
        census_required: 0,
        census_short: false,
        census_refusal: None,
        context: AlignedContext(unsafe { std::mem::zeroed() }),
        snapshot_valid: false,
        diagnostics: publication::Attempt::new(),
    })
}
pub(super) fn release(mut threads: ManuallyDrop<Threads>) {
    threads
        .resume_with(|_| Ok(()), |_| false, || unreachable!())
        .unwrap();
    threads.threads.clear();
    unsafe { ManuallyDrop::drop(&mut threads) };
    CONTEXTS.with(|state| *state.borrow_mut() = Default::default());
}
pub(super) fn stable(threads: &mut Threads) -> Result<(), u32> {
    threads.suspend_with(
        |handle, clock| suspension_with(handle, clock, thread_exited, |_| Ok(())),
        |threads| threads.discover_with(Threads::synchronize, |_| Ok(false)),
        |_| unreachable!(),
    )
}
fn range_decision(ip: Result<u64, u32>) -> Result<bool, u32> {
    ip.map(|ip| ip == 100).map_err(|_| ERROR_RETRY)
}

#[test]
fn newcomer_is_acquired_before_any_healthy_busy_or_error_decision() {
    for newcomer in [Ok(1), Ok(100), Err(87)] {
        let mut threads = fixture(1, &[Ok(1), newcomer]);
        let mut censuses = 0;
        let result = threads.suspend_with(
            |_, clock| Ok(Some(clock.now())),
            |threads| {
                threads.discover_with(Threads::synchronize, |threads| {
                    censuses += 1;
                    if censuses == 1 {
                        assert_eq!(counts(), [1, 0]);
                        assert_eq!(
                            threads.contains_ip(std::slice::from_ref(&(100..116))),
                            Err(ERROR_RETRY)
                        );
                        threads.threads.push(thread(2, 2));
                        Ok(true)
                    } else {
                        assert_eq!(counts(), [2, 1]);
                        Ok(false)
                    }
                })
            },
            |_| unreachable!(),
        );
        assert_eq!(counts(), [2, 1]);
        assert_eq!(result, newcomer.map(|_| ()));
        assert_eq!(censuses, if newcomer.is_ok() { 2 } else { 1 });
        for _ in 0..11 {
            assert_eq!(
                threads.contains_ip(std::slice::from_ref(&(100..116))),
                range_decision(newcomer)
            );
        }
        assert_eq!(counts(), [2, 1], "decisions add no context acquisition");
        release(threads);
    }
}
