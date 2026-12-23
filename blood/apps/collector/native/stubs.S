/* The frames that C can't write: the way back out of Blood, the entries of hooks that jump on into the game, and the
 * entry before every tap's observer. */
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

/* u32 core_ask(function, argument, anchor): calls the function, and keeps in `anchor` where to come back to.
   core_give_up(anchor) never returns: it makes the core_ask of this thread answer 0. */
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

/* Looks, puts every register and the flags back, and goes on into the game's function, of which it is never told the end.
   The registers lie in the order of a tap's bridge. */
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
    .globl core_passed_\name
core_passed_\name:
.endm

/* The site was a six-byte call through the table in RAX, and ours is five bytes long. The C shell learns the target from
   the thread's own word, which it reads before anything else. A call may change RAX, R10 and R11. */
.macro THROUGH_TABLE name, slot
    .p2align 4
    .globl core_pass_\name
core_pass_\name:
    mov r10, [rax + \slot]
    mov eax, dword ptr [rip + _tls_index]
    mov r11, qword ptr gs:[0x58]
    mov r11, [r11 + 8 * rax]
    mov [r11 + core_target@SECREL32], r10
    jmp enter_\name
    .globl core_passed_\name
core_passed_\name:
.endm

#define COUNTED(name, ...) PASSING name, HOOK_##name;
#define COUNTED_CALL(name, ...) PASSING name, HOOK_##name;
#define PUSH_FRAME(name, ...) PASSING name, HOOK_##name;
#define INDIRECT(name, family, marks, duty, asks, site, slot, ...) THROUGH_TABLE name, slot;
#include "lines.h"

/* Every tap's observer. It may stand between two 256-bit instructions of the game, but the bridge saves 128 bits. Blood's
   old-CPU build has no wide code of its own; the C runtime's block copies and Windows' handling of a fault do, and they
   clear the upper halves. So all sixteen are kept here. AVX-512 state is not. */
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
