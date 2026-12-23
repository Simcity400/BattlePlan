/* Frames for the hooks whose caller needs more than the C calling convention keeps. */
#include "probe.h"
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
.macro END name
    .seh_endproc
    .globl \name
\name:
.endm

/* Counts from its first act to its last. An exception that crosses it leaves the count raised, for
   Windows still walks this frame when our own cleanup is long done. */
.macro COUNTED_CALL shell, lead
    lock inc qword ptr [rip + hooks_flights + 8 * \shell]
    mov r9, rdx
    mov rdx, [rsp + 0x28]
    lea rdx, [rdx + \lead]
    call hooks_shell
    lock dec qword ptr [rip + hooks_flights + 8 * \shell]
    add rsp, 0x28
    ret
.endm

.macro COUNTED_ENTRY enter, leave, shell
BEGIN \enter
    sub rsp, 0x28
    .seh_stackalloc 0x28
    .seh_endprologue
    mov r8, qword ptr [rip + hooks_originals + 8 * \shell]
    COUNTED_CALL \shell, 0
END \leave
.endm

COUNTED_ENTRY hooks_enter_counted_inline, hooks_leave_counted_inline, SHELL_COUNTED_INLINE
COUNTED_ENTRY hooks_enter_counted_call, hooks_leave_counted_call, SHELL_COUNTED_CALL

/* The site was a six-byte call through the table in RAX; ours is five bytes long. */
BEGIN hooks_enter_indirect
    sub rsp, 0x28
    .seh_stackalloc 0x28
    .seh_endprologue
    mov r8, qword ptr [rax + INDIRECT_SLOT]
    COUNTED_CALL SHELL_INDIRECT, 1
END hooks_leave_indirect

/* Looks, puts every volatile register and the flags back, and goes on into the game's function. */
BEGIN hooks_enter_push_frame
    push rbp
    .seh_pushreg rbp
    lea rsp, [rsp - 0xd0]
    .seh_stackalloc 0xd0
    lea rbp, [rsp + 0xd0]
    .seh_setframe rbp, 0xd0
    .seh_endprologue
    mov [rsp + 0x20], rax
    mov [rsp + 0x28], rcx
    mov [rsp + 0x30], rdx
    mov [rsp + 0x38], r8
    mov [rsp + 0x40], r9
    mov [rsp + 0x48], r10
    mov [rsp + 0x50], r11
    movdqu [rsp + 0x60], xmm0
    movdqu [rsp + 0x70], xmm1
    movdqu [rsp + 0x80], xmm2
    movdqu [rsp + 0x90], xmm3
    movdqu [rsp + 0xa0], xmm4
    movdqu [rsp + 0xb0], xmm5
    pushfq
    pop rax
    mov [rsp + 0xc0], rax
    call hooks_notice
    movdqu xmm0, [rsp + 0x60]
    movdqu xmm1, [rsp + 0x70]
    movdqu xmm2, [rsp + 0x80]
    movdqu xmm3, [rsp + 0x90]
    movdqu xmm4, [rsp + 0xa0]
    movdqu xmm5, [rsp + 0xb0]
    mov rax, [rsp + 0x20]
    mov rcx, [rsp + 0x28]
    mov rdx, [rsp + 0x30]
    mov r8, [rsp + 0x38]
    mov r9, [rsp + 0x40]
    mov r10, [rsp + 0x48]
    mov r11, [rsp + 0x50]
    push qword ptr [rsp + 0xc0]
    popfq
    lea rsp, [rbp]
    pop rbp
    jmp qword ptr [rip + hooks_originals + 8 * SHELL_PUSH_FRAME]
END hooks_leave_push_frame

/* A tap's observer may stand between two 256-bit instructions of the game, but the bridge saves 128 bits.
   Blood's old-CPU build has no wide code of its own; the C runtime's block copies and Windows' handling
   of a fault do, and they clear the upper halves. This entry keeps all sixteen across the observer. */
.macro WIDE_OBSERVER enter, observer
BEGIN \enter
    sub rsp, 0x128
    .seh_stackalloc 0x128
    .seh_endprologue
    cmp byte ptr [rip + hooks_wide], 0
    je .Lnarrow_\enter
    .set slot, 0x20
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vextractf128 xmmword ptr [rsp + slot], ymm\n, 1
    .set slot, slot + 16
    .endr
    vzeroupper
    call \observer
    .set slot, 0x20
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vinsertf128 ymm\n, ymm\n, xmmword ptr [rsp + slot], 1
    .set slot, slot + 16
    .endr
    add rsp, 0x128
    ret
.Lnarrow_\enter:
    call \observer
    add rsp, 0x128
    ret
    .seh_endproc
    .section .drectve, "yn"
    .ascii " -export:\enter"
    .text
.endm
WIDE_OBSERVER hooks_keep_lightly, hooks_observe_lightly
WIDE_OBSERVER hooks_keep_samples, hooks_observe_samples
WIDE_OBSERVER hooks_keep_copy, hooks_observe_copy
WIDE_OBSERVER hooks_keep_read, hooks_observe_read
WIDE_OBSERVER hooks_keep_trap, hooks_observe_trap
WIDE_OBSERVER hooks_keep_and_raise, hooks_observe_and_raise
