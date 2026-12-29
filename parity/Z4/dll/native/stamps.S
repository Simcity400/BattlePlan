#include "numbers.h"
.intel_syntax noprefix
.text

# The shortest way there can be through a hook, for turns.py: no frame, no lock, no fence, no line that threads share but one that nobody writes to while an hour is played. `core_stamp` says which:
# 0 today's way, 1 straight on to the game's function, else the place of this thread's cursor in its own block.
.macro STAMP name, number, ends
    .p2align 6
    .globl core_stamp_\name
core_stamp_\name:
    mov r11d, dword ptr [rip + core_stamp]
    cmp r11d, 1
    jb enter_\name
    je 1f
    mov rax, qword ptr gs:[r11]
    test rax, rax
    jz enter_\name
    mov dword ptr [rax], \number
    mov r10, [rsp]
    mov [rax + 8], r10
    mov [rax + 16], rcx
    mov [rax + 24], rdx
    mov [rax + 32], r8
    mov [rax + 40], r9
    .if \ends
    mov dword ptr [rax + 48], \number
    mov [rax + 56], rcx
    add ax, 64
    .else
    add ax, 48
    .endif
    mov qword ptr gs:[r11], rax
1:  jmp qword ptr [rip + original_\name]
.endm

#define ENDS_BEFORE 0
#define ENDS_NOTED 0
#define ENDS_NEITHER 0
#define ENDS_NOTICE 0
#define ENDS_BOTH 1
#define ENDS_AFTER 1
#define HOOK(name, family, marks, duty, asks, ...) STAMP name, HOOK_##name, ENDS_##asks;
#define CALL(name, family, marks, duty, asks, ...) STAMP name, HOOK_##name, ENDS_##asks;
#include "lines.h"

.section .rdata, "dr"
.p2align 3
.globl core_stamps
core_stamps:
#define HOOK(name, ...) .quad core_stamp_##name;
#define CALL(name, ...) .quad core_stamp_##name;
#define CALL_SEEN(name, ...) .quad 0;
#define INDIRECT(name, ...) .quad 0;
#define COUNTED(name, ...) .quad 0;
#define COUNTED_CALL(name, ...) .quad 0;
#define PUSH_FRAME(name, ...) .quad 0;
#define TAP(name, ...) .quad 0;
#define PASS(name, ...) .quad 0;
#include "lines.h"
