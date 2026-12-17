use super::*;
use crate::foreign_unwind_probe as probe;
use std::mem::offset_of;

#[repr(C)]
#[derive(Default)]
struct NativeCall {
    arguments: [usize; 6],
    observed: [usize; 6],
    raise: Option<probe::Raise>,
    entered: usize,
    returned: usize,
    continued: usize,
    result: usize,
    caller_rsp: usize,
    rsp: usize,
    return_pc: usize,
}
static CURRENT: AtomicUsize = AtomicUsize::new(0);

core::arch::global_asm!(
    ".text", ".globl bombing_foreign_caller", ".seh_proc bombing_foreign_caller",
    "bombing_foreign_caller:", "sub rsp, 0x48", ".seh_stackalloc 0x48",
    ".seh_endprologue", "mov [rsp + 0x38], rcx", "mov [rcx + {caller_rsp}], rsp", "mov r11, rcx",
    "mov rcx, [r11]", "mov rdx, [r11 + 8]",
    "mov r8, [r11 + 16]", "mov r9, [r11 + 24]",
    "mov rax, [r11 + 32]", "mov [rsp + 0x20], rax",
    "mov rax, [r11 + 40]", "mov [rsp + 0x28], rax",
    "call {original}", ".globl bombing_foreign_caller_return", "bombing_foreign_caller_return:",
    "mov r11, [rsp + 0x38]",
    "inc qword ptr [r11 + {continued}]", "mov [r11 + {result}], rax",
    "add rsp, 0x48", "ret", ".seh_endproc",
    ".globl bombing_foreign_original", ".seh_proc bombing_foreign_original",
    "bombing_foreign_original:", "mov [rsp + 0x20], rbx", ".seh_savereg rbx, 0x68",
    "push rsi", ".seh_pushreg rsi", "push rdi", ".seh_pushreg rdi",
    "push r15", ".seh_pushreg r15", "sub rsp, 0x30", ".seh_stackalloc 0x30",
    ".byte 0x48, 0x8b, 0xf9", ".seh_endprologue",
    "mov rbx, 0x4501", "mov rsi, 0x4502", "mov r15, 0x450f",
    "mov r11, [rip + {current}]", "inc qword ptr [r11 + {entered}]",
    "mov [r11 + {observed}], rcx", "mov [r11 + {observed} + 8], rdx",
    "mov [r11 + {observed} + 16], r8", "mov [r11 + {observed} + 24], r9",
    "mov r10, [rsp + 0x70]", "mov [r11 + {observed} + 32], r10",
    "mov r10, [rsp + 0x78]", "mov [r11 + {observed} + 40], r10",
    "lea rax, [rsp + 0x48]", "mov [r11 + {rsp}], rax",
    "mov rax, [rsp + 0x48]", "mov [r11 + {return_pc}], rax",
    "mov rax, [r11 + {raise}]", "test rax, rax", "jz 2f", "call rax", "ud2", "2:",
    "mov dword ptr [rdi + {level}], 0x10005", "mov qword ptr [rdi + {partial}], 0",
    "mov qword ptr [rdx], 1", "mov rax, rdx", "inc qword ptr [r11 + {returned}]",
    "add rsp, 0x30", "pop r15", "pop rdi", "pop rsi", "mov rbx, [rsp + 0x20]",
    "ret", ".seh_endproc",
    observed = const offset_of!(NativeCall, observed), entered = const offset_of!(NativeCall, entered),
    returned = const offset_of!(NativeCall, returned), continued = const offset_of!(NativeCall, continued),
    result = const offset_of!(NativeCall, result), caller_rsp = const offset_of!(NativeCall, caller_rsp),
    rsp = const offset_of!(NativeCall, rsp),
    return_pc = const offset_of!(NativeCall, return_pc), raise = const offset_of!(NativeCall, raise),
    current = sym CURRENT, original = sym bombing_foreign_original,
    level = const cbuilding::LEVEL, partial = const cbuilding::PARTIAL_HEALTH,
);
unsafe extern "system-unwind" {
    fn bombing_foreign_caller(argument: usize);
    fn bombing_foreign_original(
        building: usize,
        output: usize,
        request: usize,
        notify: usize,
        source: usize,
        extra: usize,
    ) -> usize;
    fn bombing_foreign_caller_return();
}
