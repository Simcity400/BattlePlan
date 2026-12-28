.intel_syntax noprefix
.set THE_FLAGS, 0x78
.set VECTORS, 0x80
.set BELOW, 0x480

.macro FUNCTION name
    .p2align 4
    .globl \name
    .type \name, @function
\name:
    .cfi_startproc
.endm
.macro OVER name
    .cfi_endproc
    .size \name, . - \name
.endm
.macro CROSSING line
    lea rsp, [rsp - 128]
    push \line
    call [rip + watch_at]
    lea rsp, [rsp + 8]
    lea rsp, [rsp + 128]
.endm

.data
.p2align 3
watch_at: .quad core_native_watch
over_at: .quad core_native_over_call
after_at: .quad 0
stack_at: .quad 0
kept_rax: .quad 0
.globl game_stack
game_stack: .quad 0
is_wide: .long 0
has_xgetbv: .long 0
.text

FUNCTION walk_through
    .irp register, rbx, rbp, r12, r13, r14, r15
    push \register
    .endr
    mov [rip + after_at], rsi
    mov [rip + stack_at], rsp
    mov [rip + game_stack], rsp
    mov [rip + is_wide], edx
    mov [rip + has_xgetbv], ecx
    cmp edx, 2
    je 5f
    test edx, edx
    je 1f
    vzeroupper
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovups ymm\n, ymmword ptr [rdi + VECTORS + 64 * \n]
    .endr
    jmp 2f
5:
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovups zmm\n, zmmword ptr [rdi + VECTORS + 64 * \n]
    .endr
    jmp 2f
1:
    cmp byte ptr [rip + core_wide], 0
    je 3f
    vzeroupper
3:
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movups xmm\n, xmmword ptr [rdi + VECTORS + 64 * \n]
    .endr
2:
    push qword ptr [rdi + THE_FLAGS]
    popfq
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    mov rax, [rdi + BELOW + 8 * \n]
    mov [rsp - 128 + 8 * \n], rax
    .endr
    mov r15, [rdi]
    mov r14, [rdi + 0x08]
    mov r13, [rdi + 0x10]
    mov r12, [rdi + 0x18]
    mov r11, [rdi + 0x20]
    mov r10, [rdi + 0x28]
    mov r9, [rdi + 0x30]
    mov r8, [rdi + 0x38]
    mov rsi, [rdi + 0x48]
    mov rbp, [rdi + 0x50]
    mov rbx, [rdi + 0x58]
    mov rdx, [rdi + 0x60]
    mov rcx, [rdi + 0x68]
    mov rax, [rdi + 0x70]
    mov rdi, [rdi + 0x40]
    CROSSING 0
    mov [rip + kept_rax], rax
    mov rax, [rip + after_at]
    mov [rax], r15
    mov [rax + 0x08], r14
    mov [rax + 0x10], r13
    mov [rax + 0x18], r12
    mov [rax + 0x20], r11
    mov [rax + 0x28], r10
    mov [rax + 0x30], r9
    mov [rax + 0x38], r8
    mov [rax + 0x40], rdi
    mov [rax + 0x48], rsi
    mov [rax + 0x50], rbp
    mov [rax + 0x58], rbx
    mov [rax + 0x60], rdx
    mov [rax + 0x68], rcx
    mov rbx, [rip + kept_rax]
    mov [rax + 0x70], rbx
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    mov rbx, [rsp - 128 + 8 * \n]
    mov [rax + BELOW + 8 * \n], rbx
    .endr
    mov rbx, rsp
    mov rsp, [rip + stack_at]
    pushfq
    pop qword ptr [rax + THE_FLAGS]
    cld
    sub rbx, rsp
    mov [rax + BELOW + 0x80], rbx
    mov qword ptr [rax + BELOW + 0x88], 0
    cmp dword ptr [rip + has_xgetbv], 0
    je 4f
    mov r8, rax
    mov ecx, 1
    xgetbv
    mov [r8 + BELOW + 0x88], eax
    mov rax, r8
4:
    cmp dword ptr [rip + is_wide], 2
    je 6f
    cmp dword ptr [rip + is_wide], 0
    je 1f
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovups ymmword ptr [rax + VECTORS + 64 * \n], ymm\n
    .endr
    vzeroupper
    jmp 2f
6:
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovups zmmword ptr [rax + VECTORS + 64 * \n], zmm\n
    .endr
    vzeroupper
    jmp 2f
1:
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movups xmmword ptr [rax + VECTORS + 64 * \n], xmm\n
    .endr
2:
    .irp register, r15, r14, r13, r12, rbp, rbx
    pop \register
    .endr
    ret
OVER walk_through

FUNCTION game_middle
    push rbx
    .cfi_adjust_cfa_offset 8
    .cfi_rel_offset rbx, 0
    CROSSING 1
    call middle_works
    CROSSING 2
    pop rbx
    .cfi_adjust_cfa_offset -8
    .cfi_restore rbx
    ret
OVER game_middle
FUNCTION game_middle_leaves
    push rbx
    .cfi_adjust_cfa_offset 8
    .cfi_rel_offset rbx, 0
    CROSSING 1
    call middle_works
    pop rbx
    .cfi_adjust_cfa_offset -8
    .cfi_restore rbx
    ret
OVER game_middle_leaves
FUNCTION game_end_alone
    sub rsp, 8
    .cfi_adjust_cfa_offset 8
    CROSSING 2
    add rsp, 8
    .cfi_adjust_cfa_offset -8
    ret
OVER game_end_alone

FUNCTION game_calls_over
    sub rsp, 8
    .cfi_adjust_cfa_offset 8
    call leads_over
    add rsp, 8
    .cfi_adjust_cfa_offset -8
    ret
OVER game_calls_over
FUNCTION leads_over
    mov r11d, 3
    mov r10, [rip + game_called_at]
    jmp [rip + over_at]
OVER leads_over
FUNCTION game_sees
    push rbx
    .cfi_adjust_cfa_offset 8
    .cfi_rel_offset rbx, 0
    mov rbx, 0x1234
    call core_pass_sees
    pop rbx
    .cfi_adjust_cfa_offset -8
    .cfi_restore rbx
    ret
OVER game_sees
.data
.p2align 3
.globl game_called_at
game_called_at: .quad 0

.section .note.GNU-stack, "", @progbits
