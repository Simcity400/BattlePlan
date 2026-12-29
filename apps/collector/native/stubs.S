#include "numbers.h"
.intel_syntax noprefix
.text

.macro BEGIN name
    .p2align 4
    .globl \name
    .def \name
    .scl 2
    .type 32
    .endef
    .seh_proc \name
\name:
.endm

BEGIN core_ask
    .irp register, rbp, rbx, rsi, rdi, r12, r13, r14, r15
    push \register
    .seh_pushreg \register
    .endr
    sub rsp, 0xd8
    .seh_stackalloc 0xd8
    .set slot, 0x20
    .irp n, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movaps [rsp + slot], xmm\n
    .seh_savexmm xmm\n, slot
    .set slot, slot + 16
    .endr
    .seh_endprologue
    .seh_handler core_falls, @except
    mov rbx, r8
    mov rax, [r8]
    mov [rsp + 0xc0], rax
    mov [r8], rsp
    mov rax, rcx
    mov rcx, rdx
    call rax
.Lback:
    mov rcx, [rsp + 0xc0]
    mov [rbx], rcx
    .set slot, 0x20
    .irp n, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movaps xmm\n, [rsp + slot]
    .set slot, slot + 16
    .endr
    add rsp, 0xd8
    .irp register, r15, r14, r13, r12, rdi, rsi, rbx, rbp
    pop \register
    .endr
    ret
    .seh_endproc
BEGIN core_give_up
    .seh_endprologue
    mov rbx, rcx
    mov rsp, [rcx]
    xor eax, eax
    jmp .Lback
    .seh_endproc
BEGIN core_fell
    .seh_endprologue
    mov rbx, rcx
    mov rsp, [rcx]
    mov rcx, rdx
    mov rdx, r8
    call core_has_fallen
    xor eax, eax
    jmp .Lback
    .seh_endproc

.macro PASSING name, number
BEGIN core_pass_\name
    push rbp
    .seh_pushreg rbp
    lea rsp, [rsp - 0x120]
    .seh_stackalloc 0x120
    lea rbp, [rsp + 0x80]
    .seh_setframe rbp, 0x80
    .seh_endprologue
    .set slot, 0x20
    .irp register, r15, r14, r13, r12, r11, r10, r9, r8, rdi, rsi
    mov [rsp + slot], \register
    .set slot, slot + 8
    .endr
    mov [rsp + 0x78], rbx
    mov [rsp + 0x80], rdx
    mov [rsp + 0x88], rcx
    mov [rsp + 0x90], rax
    mov rax, [rsp + 0x120]
    mov [rsp + 0x70], rax
    pushfq
    pop rax
    mov [rsp + 0x98], rax
    .set slot, 0xa0
    .irp n, 0, 1, 2, 3, 4, 5
    movdqu [rsp + slot], xmm\n
    .set slot, slot + 16
    .endr
    cld
    lea rcx, [rsp + 0x20]
    mov edx, \number
    lea r8, [rsp + 0x128]
    call core_noticed
    .set slot, 0xa0
    .irp n, 0, 1, 2, 3, 4, 5
    movdqu xmm\n, [rsp + slot]
    .set slot, slot + 16
    .endr
    mov r11, [rsp + 0x40]
    mov r10, [rsp + 0x48]
    mov r9, [rsp + 0x50]
    mov r8, [rsp + 0x58]
    mov rdx, [rsp + 0x80]
    mov rcx, [rsp + 0x88]
    mov rax, [rsp + 0x90]
    push qword ptr [rsp + 0x98]
    popfq
    lea rsp, [rbp + 0xa0]
    pop rbp
    jmp qword ptr [rip + original_\name]
    .seh_endproc
.endm

.macro THROUGH_TABLE name, slot
    .p2align 4
    .globl core_pass_\name
core_pass_\name:
    mov r10, [rax + \slot]
    mov eax, dword ptr [rip + _tls_index]
    mov r11, qword ptr gs:[0x58]
    mov r11, [r11 + 8 * rax]
    // GNU as reads @SECREL32 as part of the name in Intel syntax.
    .att_syntax prefix
    movq %r10, core_target@SECREL32(%r11)
    .intel_syntax noprefix
    jmp enter_\name
.endm

.macro SEEING name
    .p2align 4
    .globl core_pass_\name
core_pass_\name:
    mov eax, dword ptr [rip + _tls_index]
    mov r11, qword ptr gs:[0x58]
    mov r11, [r11 + 8 * rax]
    .att_syntax prefix
    leaq core_seen@SECREL32(%r11), %r11
    .intel_syntax noprefix
    .set slot, 0
    .irp register, r15, r14, r13, r12
    mov [r11 + slot], \register
    .set slot, slot + 8
    .endr
    mov [r11 + 0x40], rdi
    mov [r11 + 0x48], rsi
    mov [r11 + 0x50], rbp
    mov [r11 + 0x58], rbx
    mov [r11 + 0x80], rsp
    jmp enter_\name
.endm

#define COUNTED(name, ...) PASSING name, HOOK_##name;
#define COUNTED_CALL(name, ...) PASSING name, HOOK_##name;
#define PUSH_FRAME(name, ...) PASSING name, HOOK_##name;
#define CALL_SEEN(name, ...) SEEING name;
#define INDIRECT(name, family, marks, duty, asks, site, slot, ...) THROUGH_TABLE name, slot;
#include "lines.h"

BEGIN core_keep_wide
    sub rsp, 0x128
    .seh_stackalloc 0x128
    .seh_endprologue
    cmp byte ptr [rip + core_wide], 0
    je .Lnarrow
    .set slot, 0x20
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vextractf128 xmmword ptr [rsp + slot], ymm\n, 1
    .set slot, slot + 16
    .endr
    vzeroupper
    call core_tapped
    .set slot, 0x20
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vinsertf128 ymm\n, ymm\n, xmmword ptr [rsp + slot], 1
    .set slot, slot + 16
    .endr
    add rsp, 0x128
    ret
.Lnarrow:
    call core_tapped
    add rsp, 0x128
    ret
    .seh_endproc

#ifndef __clang__
BEGIN core_through
    sub rsp, 0x38
    .seh_stackalloc 0x38
    .seh_endprologue
    .seh_handler core_through_unwind, @unwind
    mov [rsp + 0x20], rcx
    mov rax, [rcx + 16]
    mov rcx, [rcx + 24]
    call rax
    mov rcx, [rsp + 0x20]
    mov dword ptr [rcx + 32], 1
    add rsp, 0x38
    ret
    .seh_endproc
#endif
