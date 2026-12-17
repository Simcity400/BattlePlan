use super::*;
use crate::foreign_unwind_probe as probe;
use std::mem::offset_of;
use windows_sys::Win32::System::Diagnostics::Debug::RtlLookupFunctionEntry;

#[repr(C)]
#[derive(Default)]
struct NativeCall {
    arguments: [usize; 2],
    observed: [usize; 2],
    raise: Option<probe::Raise>,
    site: usize,
    entered: usize,
    returned: usize,
    continued: usize,
    result: usize,
    caller_rsp: usize,
    rsp: usize,
    return_pc: usize,
    completed_rsp: usize,
    hooked: bool,
}
static CURRENT: AtomicUsize = AtomicUsize::new(0);

core::arch::global_asm!(
    ".text", ".globl naval_foreign_caller", ".seh_proc naval_foreign_caller",
    "naval_foreign_caller:", "sub rsp, 0x38", ".seh_stackalloc 0x38",
    ".seh_endprologue", "mov [rsp + 0x20], rcx", "mov [rcx + {caller_rsp}], rsp",
    "mov r11, rcx", "mov rcx, [r11]", "mov rdx, [r11 + 8]",
    ".globl naval_foreign_site", "naval_foreign_site:", "call {original}",
    ".rept 11", "nop", ".endr",
    "mov r11, [rsp + 0x20]", "inc qword ptr [r11 + {continued}]",
    "mov [r11 + {result}], rax", "mov [r11 + {completed_rsp}], rsp",
    "add rsp, 0x38", "ret", ".seh_endproc",
    ".globl naval_foreign_original", ".seh_proc naval_foreign_original",
    "naval_foreign_original:", "mov [rsp + 8], rbx", "sub rsp, 0x48",
    ".seh_stackalloc 0x48", ".seh_savereg rbx, 0x50",
    ".rept 7", "nop", ".endr", ".seh_endprologue",
    "lea r8, [rsp + 0x48]", "mov r9, [rsp + 0x48]", "call {record}",
    "mov rbx, [rip + {current}]", "mov rax, [rbx + {raise}]",
    "test rax, rax", "jz 2f", "call rax", "ud2", "2:",
    "inc qword ptr [rbx + {returned}]", "mov rax, [rbx]",
    "mov rbx, [rsp + 0x50]", "add rsp, 0x48", "ret", ".seh_endproc",
    caller_rsp = const offset_of!(NativeCall, caller_rsp),
    continued = const offset_of!(NativeCall, continued),
    result = const offset_of!(NativeCall, result),
    completed_rsp = const offset_of!(NativeCall, completed_rsp),
    returned = const offset_of!(NativeCall, returned),
    raise = const offset_of!(NativeCall, raise), current = sym CURRENT,
    original = sym naval_foreign_original, record = sym record_original,
);
unsafe extern "system-unwind" {
    fn naval_foreign_caller(argument: usize);
    fn naval_foreign_original(first: usize, second: usize) -> usize;
    fn naval_foreign_site();
}

unsafe extern "system" fn record_original(first: usize, second: usize, rsp: usize, pc: usize) {
    let call = unsafe { &mut *(CURRENT.load(Ordering::Acquire) as *mut NativeCall) };
    call.entered += 1;
    call.observed = [first, second];
    call.rsp = rsp;
    call.return_pc = pc;
    if call.hooked {
        assert_eq!(active(), 1);
        assert!(active() != 0);
        assert!(store().try_lock().is_ok());
        let enabled = ENABLED.swap(false, Ordering::SeqCst);
        let installed = SITE_ENABLED[call.site].swap(false, Ordering::SeqCst);
        assert_eq!(
            release(),
            Err("naval result source release before callback quiescence")
        );
        SITE_ENABLED[call.site].store(installed, Ordering::SeqCst);
        ENABLED.store(enabled, Ordering::SeqCst);
    }
    if call.site < 2 {
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let hour = native::creation_hour(&memory, BASE.load(Ordering::Relaxed)).unwrap();
        unsafe { *((first + cnaval_combat_results::RESULT_HOUR) as *mut i32) = hour };
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Retained {
    entries: Vec<Entry>,
    entries_pointer: usize,
    entries_capacity: usize,
    births_capacity: usize,
    next_id: u64,
    poisoned: bool,
}
fn retained() -> Retained {
    let mut current = store().try_lock().expect("foreign cleanup released STORE");
    current.fold();
    Retained {
        entries: current.entries.clone(),
        entries_pointer: current.entries.as_ptr() as usize,
        entries_capacity: current.entries.capacity(),
        births_capacity: current.births.capacity(),
        next_id: current.next_id,
        poisoned: current.poisoned,
    }
}
fn registered(pc: usize) {
    let mut image_base = 0;
    assert!(
        !unsafe { RtlLookupFunctionEntry(pc as u64, &raw mut image_base, std::ptr::null_mut()) }
            .is_null()
    );
}
fn normal_return(call: &NativeCall, count: usize) {
    assert_eq!(call.observed[0], call.arguments[0]);
    if call.site < 2 {
        assert_eq!(call.observed, call.arguments);
    }
    assert_eq!(
        (call.entered, call.returned, call.continued),
        (count, count, count)
    );
    assert_eq!(call.result, call.arguments[0]);
    assert_eq!(call.completed_rsp, call.caller_rsp);
    assert_eq!(call.rsp & 15, 8);
    assert_eq!(active(), 0);
}
