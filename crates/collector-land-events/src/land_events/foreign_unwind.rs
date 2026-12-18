use super::*;
use crate::foreign_unwind_probe as probe;
use windows_sys::Win32::System::Diagnostics::Debug::RtlLookupFunctionEntry;

#[repr(C)]
struct Side {
    leader: usize,
    calls: usize,
    returned: usize,
}
struct Invocation {
    side: Side,
    vtable: [usize; 30],
    nonvolatile: [usize; 8],
    result: usize,
    continued: usize,
}
static RAISE: AtomicUsize = AtomicUsize::new(0);
core::arch::global_asm!(
    ".text", ".globl land_foreign_commander", ".seh_proc land_foreign_commander",
    "land_foreign_commander:", "push rbx", ".seh_pushreg rbx",
    "sub rsp, 0x20", ".seh_stackalloc 0x20", ".seh_endprologue",
    "mov rbx, rcx", "inc qword ptr [rbx + 8]", "call {retained}",
    "mov rax, qword ptr [rip + {raise}]", "test rax, rax", "jz 2f", "call rax",
    "2:", "inc qword ptr [rbx + 16]", "mov rax, [rbx]",
    "add rsp, 0x20", "pop rbx", "ret", ".seh_endproc",
    retained = sym retain_log, raise = sym RAISE,
);
unsafe extern "system-unwind" {
    fn land_foreign_commander(side: usize) -> usize;
}
unsafe extern "system" fn retain_log() {
    assert_eq!(LIVE.active.load(Ordering::SeqCst), 1);
    assert_eq!(
        TAP_IN_FLIGHT.load(Ordering::SeqCst),
        TAP_ESCAPED_UNWINDS.load(Ordering::SeqCst) as usize + 1
    );
    let storage = LIVE.log.load(Ordering::SeqCst);
    let enabled = LIVE.enabled.swap(false, Ordering::SeqCst);
    let retained = unsafe { release() };
    LIVE.enabled.store(enabled, Ordering::SeqCst);
    assert_eq!(
        retained,
        Err("land event storage release before callback quiescence")
    );
    assert_eq!(LIVE.log.load(Ordering::SeqCst), storage);
}
unsafe extern "system-unwind" fn invoke(argument: usize) {
    let invocation = unsafe { &mut *(argument as *mut Invocation) };
    invocation.result = unsafe {
        tests::land_leader_tap_test_caller(
            std::ptr::addr_of_mut!(invocation.side) as usize,
            invocation.vtable.as_ptr() as usize,
            invocation.nonvolatile.as_mut_ptr(),
        )
    };
    invocation.continued += 1;
}
fn registered(address: usize) -> bool {
    let mut image = 0;
    !unsafe { RtlLookupFunctionEntry(address as u64, &raw mut image, ptr::null_mut()) }.is_null()
}
