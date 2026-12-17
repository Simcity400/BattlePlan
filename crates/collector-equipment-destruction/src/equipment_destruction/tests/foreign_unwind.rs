use super::*;
use crate::foreign_unwind_probe as probe;
use collector_hooks::hook::Hook;
use std::ptr;
use windows_sys::Win32::System::Diagnostics::Debug::RtlLookupFunctionEntry;

static RAISE: AtomicUsize = AtomicUsize::new(0);
static NATIVE_CALLS: AtomicUsize = AtomicUsize::new(0);
static NATIVE_RETURNS: AtomicUsize = AtomicUsize::new(0);
#[repr(C)]
struct Invocation {
    reserves: usize,
    pool: usize,
    continued: usize,
}

core::arch::global_asm!(
    ".text", ".globl land_foreign_return_caller", ".seh_proc land_foreign_return_caller",
    "land_foreign_return_caller:", "push rbx", ".seh_pushreg rbx",
    "sub rsp, 0x20", ".seh_stackalloc 0x20", ".seh_endprologue",
    "mov rbx, rcx", "mov rcx, [rbx]", "mov rdx, [rbx + 8]",
    ".globl land_foreign_return_site", "land_foreign_return_site:", "call {original}",
    ".globl land_foreign_return_continuation", "land_foreign_return_continuation:",
    ".rept 11", "nop", ".endr", "inc qword ptr [rbx + 16]",
    "add rsp, 0x20", "pop rbx", "ret", ".seh_endproc",
    ".globl land_foreign_credit_original", ".seh_proc land_foreign_credit_original",
    "land_foreign_credit_original:", "sub rsp, 0x28", ".seh_stackalloc 0x28", ".seh_endprologue",
    "call {credit}", "mov rax, qword ptr [rip + {raise}]", "test rax, rax", "jz 2f",
    "call rax", "2:", "lock inc qword ptr [rip + {returned}]",
    "add rsp, 0x28", "ret", ".seh_endproc",
    original = sym land_foreign_credit_original, credit = sym credit,
    raise = sym RAISE, returned = sym NATIVE_RETURNS,
);
unsafe extern "system-unwind" {
    fn land_foreign_return_caller(argument: usize);
    fn land_foreign_return_site();
    fn land_foreign_return_continuation();
    fn land_foreign_credit_original(reserves: usize, pool: usize);
}
core::arch::global_asm!(
    ".text", ".globl land_foreign_damage_caller", ".seh_proc land_foreign_damage_caller",
    "land_foreign_damage_caller:", "sub rsp, 0x48", ".seh_stackalloc 0x48", ".seh_endprologue",
    "mov rax, [rsp + 0x70]", "mov [rsp + 0x20], rax",
    "mov rax, [rsp + 0x78]", "mov [rsp + 0x28], rax",
    "mov rax, [rsp + 0x80]", "mov [rsp + 0x30], rax",
    "mov rax, [rsp + 0x88]", "mov [rsp + 0x38], rax", "call {entry}",
    ".globl land_foreign_damage_return", "land_foreign_damage_return:",
    "add rsp, 0x48", "ret", ".seh_endproc",
    ".globl land_foreign_damage_target", ".seh_proc land_foreign_damage_target",
    "land_foreign_damage_target:", "mov [rsp + 0x20], rbx",
    "sub rsp, 0x68", ".seh_stackalloc 0x68", ".seh_endprologue",
    ".rept 7", "nop", ".endr",
    "mov rax, [rsp + 0x90]", "mov [rsp + 0x20], rax",
    "mov rax, [rsp + 0x98]", "mov [rsp + 0x28], rax",
    "mov rax, [rsp + 0xa0]", "mov [rsp + 0x30], rax",
    "mov rax, [rsp + 0xa8]", "mov [rsp + 0x38], rax", "call {damage}",
    "mov rax, qword ptr [rip + {raise}]", "test rax, rax", "jz 2f", "call rax",
    "2:", "lock inc qword ptr [rip + {returned}]", "add rsp, 0x68", "ret", ".seh_endproc",
    entry = sym land_foreign_damage_target, damage = sym land_damage,
    raise = sym RAISE, returned = sym NATIVE_RETURNS,
);
unsafe extern "system-unwind" {
    fn land_foreign_damage_caller(
        a: usize,
        b: usize,
        c: usize,
        d: usize,
        e: usize,
        f: usize,
        g: usize,
        h: usize,
    );
    fn land_foreign_damage_return();
    fn land_foreign_damage_target(
        a: usize,
        b: usize,
        c: usize,
        d: usize,
        e: usize,
        f: usize,
        g: usize,
        h: usize,
    );
}
unsafe extern "system" fn land_damage(
    a: usize,
    b: usize,
    c: usize,
    d: usize,
    e: usize,
    f: usize,
    g: usize,
    h: usize,
) {
    NATIVE_CALLS.fetch_add(1, Ordering::SeqCst);
    assert_eq!(ACTIVE[SiteId::Land as usize].load(Ordering::SeqCst), 1);
    assert!(OBSERVING.get());
    unsafe { land_removal(a, b, c, d, e, f, g, h) };
}
struct DamageInvocation {
    slots: [usize; 8],
    continued: usize,
}
unsafe extern "system-unwind" fn invoke_damage(argument: usize) {
    let invocation = unsafe { &mut *(argument as *mut DamageInvocation) };
    let [a, b, c, d, e, f, g, h] = invocation.slots;
    unsafe { land_foreign_damage_caller(a, b, c, d, e, f, g, h) };
    invocation.continued += 1;
}
unsafe extern "system" fn credit(reserves: usize, pool: usize) {
    NATIVE_CALLS.fetch_add(1, Ordering::SeqCst);
    let army = pool - carmy::EQUIPMENT_POOL;
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let handle = native::army_identity(&memory, BASE.load(Ordering::Relaxed), army).unwrap();
    assert_eq!(ACTIVE[SiteId::HqReturn as usize].load(Ordering::SeqCst), 1);
    assert!(OBSERVING.get());
    assert_eq!(
        folded()
            .credits
            .state(handle, army, 4999)
            .unwrap_err(),
        "equipment returned source lifetime incomplete"
    );
    let enabled = ENABLED.swap(false, Ordering::SeqCst);
    let supplemental = SUPPLEMENTAL_ENABLED.swap(false, Ordering::SeqCst);
    let retained = release();
    ENABLED.store(enabled, Ordering::SeqCst);
    SUPPLEMENTAL_ENABLED.store(supplemental, Ordering::SeqCst);
    assert_eq!(
        retained,
        Err("equipment event storage release before callback quiescence")
    );
    unsafe { transfer(reserves, pool) };
}
fn registered(address: usize) -> bool {
    let mut image = 0;
    !unsafe { RtlLookupFunctionEntry(address as u64, &raw mut image, ptr::null_mut()) }.is_null()
}
