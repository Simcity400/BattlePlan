use super::*;
use crate::foreign_unwind_probe as probe;
use std::mem::offset_of;

#[repr(C)]
#[derive(Default)]
struct NativeCall {
    arguments: [usize; 4],
    observed: [usize; 4],
    raise: Option<probe::Raise>,
    entered: usize,
    returned: usize,
    continued: usize,
    result: usize,
}

static CURRENT: AtomicUsize = AtomicUsize::new(0);

core::arch::global_asm!(
    ".text",
    ".globl engagement_foreign_caller",
    ".seh_proc engagement_foreign_caller",
    "engagement_foreign_caller:",
    "sub rsp, 0x38",
    ".seh_stackalloc 0x38",
    ".seh_endprologue",
    "mov [rsp + 0x28], rcx",
    "mov r11, rcx",
    "mov rcx, [r11]",
    "mov rdx, [r11 + 8]",
    "mov r8, [r11 + 16]",
    "mov r9, [r11 + 24]",
    "call {original}",
    "mov r11, [rsp + 0x28]",
    "inc qword ptr [r11 + {continued}]",
    "mov [r11 + {result}], rax",
    "add rsp, 0x38",
    "ret",
    ".seh_endproc",
    ".globl engagement_foreign_original",
    ".seh_proc engagement_foreign_original",
    "engagement_foreign_original:",
    "push rbx",
    ".seh_pushreg rbx",
    "push rsi",
    ".seh_pushreg rsi",
    "push rdi",
    ".seh_pushreg rdi",
    "sub rsp, 0x20",
    ".seh_stackalloc 0x20",
    ".seh_endprologue",
    "mov rbx, 0x4601",
    "mov rsi, 0x4602",
    "mov rdi, 0x4603",
    "mov r11, [rip + {current}]",
    "inc qword ptr [r11 + {entered}]",
    "mov [r11 + {observed}], rcx",
    "mov [r11 + {observed} + 8], rdx",
    "mov [r11 + {observed} + 16], r8",
    "mov [r11 + {observed} + 24], r9",
    "mov rax, [r11 + {raise}]",
    "test rax, rax",
    "jz 2f",
    "call rax",
    "ud2",
    "2:",
    "mov rax, 0x77",
    "inc qword ptr [r11 + {returned}]",
    "add rsp, 0x20",
    "pop rdi",
    "pop rsi",
    "pop rbx",
    "ret",
    ".seh_endproc",
    observed = const offset_of!(NativeCall, observed),
    entered = const offset_of!(NativeCall, entered),
    returned = const offset_of!(NativeCall, returned),
    continued = const offset_of!(NativeCall, continued),
    result = const offset_of!(NativeCall, result),
    raise = const offset_of!(NativeCall, raise),
    current = sym CURRENT,
    original = sym engagement_foreign_original,
);

unsafe extern "system-unwind" {
    fn engagement_foreign_caller(argument: usize);
    fn engagement_foreign_original(command: usize, rdx: usize, r8: usize, r9: usize) -> usize;
}
