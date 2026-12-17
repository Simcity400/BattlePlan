use super::*;
use crate::foreign_unwind_probe as probe;
use std::mem::offset_of;

#[repr(C)]
#[derive(Default)]
struct NativeCall {
    arguments: [usize; 7],
    observed: [usize; 7],
    tags: [usize; 2],
    observed_tags: [usize; 2],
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
const NATIVE_RETURN: usize = 0x7450_a17f_1234_5678;

core::arch::global_asm!(
    ".text", ".globl air_foreign_caller", ".seh_proc air_foreign_caller",
    "air_foreign_caller:", "push rsi", ".seh_pushreg rsi",
    "push rdi", ".seh_pushreg rdi", "sub rsp, 0x48", ".seh_stackalloc 0x48",
    ".seh_endprologue", "mov [rsp + 0x38], rcx", "mov [rcx + {caller_rsp}], rsp", "mov r11, rcx",
    "mov rsi, [r11 + {tags}]", "mov rdi, [r11 + {tags} + 8]",
    "mov rcx, [r11]", "mov rdx, [r11 + 8]",
    "mov r8, [r11 + 16]", "mov r9, [r11 + 24]",
    "mov rax, [r11 + 32]", "mov [rsp + 0x20], rax",
    "mov rax, [r11 + 40]", "mov [rsp + 0x28], rax",
    "mov rax, [r11 + 48]", "mov [rsp + 0x30], rax",
    ".globl air_foreign_site", "air_foreign_site:", "call {original}",
    ".rept 11", "nop", ".endr",
    "mov r11, [rsp + 0x38]", "inc qword ptr [r11 + {continued}]",
    "mov [r11 + {result}], rax",
    "add rsp, 0x48", "pop rdi", "pop rsi", "ret", ".seh_endproc",
    ".globl air_foreign_original", ".seh_proc air_foreign_original",
    "air_foreign_original:", "sub rsp, 0x48", ".seh_stackalloc 0x48",
    ".seh_endprologue", "mov r11, [rip + {current}]",
    "inc qword ptr [r11 + {entered}]",
    "mov [r11 + {observed}], rcx", "mov [r11 + {observed} + 8], rdx",
    "mov [r11 + {observed} + 16], r8", "mov [r11 + {observed} + 24], r9",
    "mov r10, [rsp + 0x70]", "mov [r11 + {observed} + 32], r10",
    "mov [rsp + 0x20], r10",
    "mov r10, [rsp + 0x78]", "mov [r11 + {observed} + 40], r10",
    "mov [rsp + 0x28], r10",
    "mov r10, [rsp + 0x80]", "mov [r11 + {observed} + 48], r10",
    "mov [rsp + 0x30], r10",
    "mov [r11 + {observed_tags}], rsi", "mov [r11 + {observed_tags} + 8], rdi",
    "lea rax, [rsp + 0x48]", "mov [r11 + {rsp}], rax",
    "mov rax, [rsp + 0x48]", "mov [r11 + {return_pc}], rax",
    "mov rax, [r11 + {raise}]", "test rax, rax", "jz 2f",
    "call rax", "ud2", "2:", "call {write}",
    "mov r11, [rip + {current}]", "inc qword ptr [r11 + {returned}]",
    "mov rax, {native_return}",
    "add rsp, 0x48", "ret", ".seh_endproc",
    tags = const offset_of!(NativeCall, tags), observed = const offset_of!(NativeCall, observed),
    observed_tags = const offset_of!(NativeCall, observed_tags),
    entered = const offset_of!(NativeCall, entered), returned = const offset_of!(NativeCall, returned),
    continued = const offset_of!(NativeCall, continued), result = const offset_of!(NativeCall, result),
    caller_rsp = const offset_of!(NativeCall, caller_rsp), rsp = const offset_of!(NativeCall, rsp),
    return_pc = const offset_of!(NativeCall, return_pc),
    raise = const offset_of!(NativeCall, raise), current = sym CURRENT,
    native_return = const NATIVE_RETURN,
    original = sym air_foreign_original, write = sym native_write,
);
unsafe extern "system-unwind" {
    fn air_foreign_caller(argument: usize);
    fn air_foreign_original(
        receiver: usize,
        wing: usize,
        count: usize,
        enemy: usize,
        region: usize,
        selection: usize,
        cause: usize,
    ) -> usize;
    fn air_foreign_site();
}
