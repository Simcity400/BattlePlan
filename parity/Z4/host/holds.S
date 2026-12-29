    .intel_syntax noprefix
    .text
    .globl game_holds
    .p2align 4
    .seh_proc game_holds
game_holds:
    .irp register, rbx, rbp, rsi, rdi, r12, r13, r14, r15
    push \register
    .seh_pushreg \register
    .endr
    sub rsp, 0xd8
    .seh_stackalloc 0xd8
    .set at, 0x20
    .irp register, xmm6, xmm7, xmm8, xmm9, xmm10, xmm11, xmm12, xmm13, xmm14, xmm15
    movaps [rsp + at], \register
    .seh_savexmm \register, at
    .set at, at + 16
    .endr
    .seh_endprologue
    mov [rsp + 0xc0], r8
    mov rax, rcx
    mov rcx, rdx
    .set at, 0
    .irp register, rbx, rbp, rsi, rdi, r12, r13, r14, r15
    mov \register, [r8 + at]
    .set at, at + 8
    .endr
    .irp register, xmm6, xmm7, xmm8, xmm9, xmm10, xmm11, xmm12, xmm13, xmm14, xmm15
    movups \register, [r8 + at]
    .set at, at + 16
    .endr
    call rax
    mov rax, [rsp + 0xc0]
    .irp register, rbx, rbp, rsi, rdi, r12, r13, r14, r15
    mov [rax + at], \register
    .set at, at + 8
    .endr
    .irp register, xmm6, xmm7, xmm8, xmm9, xmm10, xmm11, xmm12, xmm13, xmm14, xmm15
    movups [rax + at], \register
    .set at, at + 16
    .endr
    .set at, 0x20
    .irp register, xmm6, xmm7, xmm8, xmm9, xmm10, xmm11, xmm12, xmm13, xmm14, xmm15
    movaps \register, [rsp + at]
    .set at, at + 16
    .endr
    add rsp, 0xd8
    .irp register, r15, r14, r13, r12, rdi, rsi, rbp, rbx
    pop \register
    .endr
    ret
    .seh_endproc
