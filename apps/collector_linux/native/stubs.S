.intel_syntax noprefix
.text
.hidden core_wide
.hidden core_watching
.hidden core_native_seen

.macro BEGIN name
    .p2align 4
    .globl \name
    .hidden \name
    .type \name, @function
\name:
    .cfi_startproc
    endbr64
.endm
.macro END name
    .cfi_endproc
    .size \name, . - \name
.endm

BEGIN core_ask
    .irp register, rbp, rbx, r12, r13, r14, r15
    push \register
    .cfi_adjust_cfa_offset 8
    .cfi_rel_offset \register, 0
    .endr
    sub rsp, 24
    .cfi_adjust_cfa_offset 24
    mov rbx, rdx
    mov rax, [rdx]
    mov [rsp + 8], rax
    mov [rdx], rsp
    mov rax, rdi
    mov rdi, rsi
    call rax
.Lback:
    mov rcx, [rsp + 8]
    mov [rbx], rcx
    add rsp, 24
    .cfi_adjust_cfa_offset -24
    .irp register, r15, r14, r13, r12, rbx, rbp
    pop \register
    .cfi_adjust_cfa_offset -8
    .cfi_restore \register
    .endr
    ret
END core_ask
BEGIN core_give_up
    mov rbx, rdi
    mov rsp, [rdi]
    xor eax, eax
    jmp .Lback
END core_give_up

.set STACK, 0x80
.set VECTORS, 0x90
.set SAVED_WIDE, 0x120
.set ZMM, 0x140
BEGIN core_native_watch
    push rcx
    .cfi_adjust_cfa_offset 8
    .cfi_rel_offset rcx, 0
    mov ecx, dword ptr [rip + core_watching]
    jrcxz .Lidle
    pop rcx
    .cfi_adjust_cfa_offset -8
    .cfi_restore rcx
    jmp .Lwatch
.Lidle:
    .cfi_remember_state
    .cfi_adjust_cfa_offset 8
    .cfi_rel_offset rcx, 0
    pop rcx
    .cfi_adjust_cfa_offset -8
    .cfi_restore rcx
    ret
.Lwatch:
    .cfi_restore_state
    push rbp
    .cfi_adjust_cfa_offset 8
    .cfi_rel_offset rbp, 0
    pushfq
    push rax
    lea rbp, [rsp + 16]
    .cfi_def_cfa rbp, 16
    lea rsp, [rsp - 0x540]
    and rsp, -64
    .set slot, 0
    .irp register, r15, r14, r13, r12, r11, r10, r9, r8, rdi, rsi
    mov [rsp + slot], \register
    .set slot, slot + 8
    .endr
    mov rax, [rbp]
    mov [rsp + 0x50], rax
    mov [rsp + 0x58], rbx
    mov [rsp + 0x60], rdx
    mov [rsp + 0x68], rcx
    mov rax, [rbp - 16]
    mov [rsp + 0x70], rax
    mov rax, [rbp - 8]
    mov [rsp + 0x78], rax
    lea rax, [rbp + 0x98]
    mov [rsp + STACK], rax
    mov qword ptr [rsp + STACK + 8], 0
    mov qword ptr [rsp + VECTORS + 0x80], 0
    mov [rsp + VECTORS + 0x88], rsp
    movzx eax, byte ptr [rip + core_wide]
    cmp eax, 2
    je .Lsave_zmm_check
    ja .Lsave_xgetbv
    test eax, eax
    je .Lsave_sse
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovq qword ptr [rsp + VECTORS + 8 * \n], xmm\n
    vmovaps ymmword ptr [rsp + ZMM + 64 * \n], ymm\n
    .endr
    vorps ymm0, ymm0, ymm1
    vorps ymm2, ymm2, ymm3
    vorps ymm4, ymm4, ymm5
    vorps ymm6, ymm6, ymm7
    vorps ymm8, ymm8, ymm9
    vorps ymm10, ymm10, ymm11
    vorps ymm12, ymm12, ymm13
    vorps ymm14, ymm14, ymm15
    vorps ymm0, ymm0, ymm2
    vorps ymm4, ymm4, ymm6
    vorps ymm8, ymm8, ymm10
    vorps ymm12, ymm12, ymm14
    vorps ymm0, ymm0, ymm4
    vorps ymm8, ymm8, ymm12
    vorps ymm0, ymm0, ymm8
    vextractf128 xmm1, ymm0, 1
    xor eax, eax
    vptest xmm1, xmm1
    setnz al
    shl eax, 2
    mov dword ptr [rsp + SAVED_WIDE], eax
    vzeroupper
    jmp .Lcall
.Lsave_sse:
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movq qword ptr [rsp + VECTORS + 8 * \n], xmm\n
    movaps xmmword ptr [rsp + ZMM + 64 * \n], xmm\n
    .endr
    jmp .Lcall
.Lsave_zmm_check:
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovq qword ptr [rsp + VECTORS + 8 * \n], xmm\n
    vmovaps zmmword ptr [rsp + ZMM + 64 * \n], zmm\n
    .endr
    vorps zmm0, zmm0, zmm1
    vorps zmm2, zmm2, zmm3
    vorps zmm4, zmm4, zmm5
    vorps zmm6, zmm6, zmm7
    vorps zmm8, zmm8, zmm9
    vorps zmm10, zmm10, zmm11
    vorps zmm12, zmm12, zmm13
    vorps zmm14, zmm14, zmm15
    vorps zmm0, zmm0, zmm2
    vorps zmm4, zmm4, zmm6
    vorps zmm8, zmm8, zmm10
    vorps zmm12, zmm12, zmm14
    vorps zmm0, zmm0, zmm4
    vorps zmm8, zmm8, zmm12
    vorps zmm0, zmm0, zmm8
    vextractf64x4 ymm1, zmm0, 1
    vextractf128 xmm2, ymm0, 1
    xor eax, eax
    xor edx, edx
    vptest ymm1, ymm1
    setnz al
    shl eax, 6
    vptest xmm2, xmm2
    setnz dl
    shl edx, 2
    or eax, edx
    mov dword ptr [rsp + SAVED_WIDE], eax
    vzeroupper
    jmp .Lcall
.Lsave_xgetbv:
    mov ecx, 1
    xgetbv
    mov dword ptr [rsp + SAVED_WIDE], eax
    test eax, 0x40
    je .Lsave_xgetbv_ymm
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovq qword ptr [rsp + VECTORS + 8 * \n], xmm\n
    vmovaps zmmword ptr [rsp + ZMM + 64 * \n], zmm\n
    .endr
    vzeroupper
    jmp .Lcall
.Lsave_xgetbv_ymm:
    test eax, 0x04
    je .Lsave_avx_xmm
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovq qword ptr [rsp + VECTORS + 8 * \n], xmm\n
    vmovaps ymmword ptr [rsp + ZMM + 64 * \n], ymm\n
    .endr
    vzeroupper
    jmp .Lcall
.Lsave_avx_xmm:
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovq qword ptr [rsp + VECTORS + 8 * \n], xmm\n
    vmovaps xmmword ptr [rsp + ZMM + 64 * \n], xmm\n
    .endr
.Lcall:
    cld
    mov rdi, rsp
    mov rsi, [rbp + 16]
    call core_native_watched@PLT
    cmp byte ptr [rip + core_wide], 0
    je .Lrestore_sse
    mov eax, dword ptr [rsp + SAVED_WIDE]
    test eax, 0x40
    je .Lrestore_not_zmm
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovaps zmm\n, zmmword ptr [rsp + ZMM + 64 * \n]
    .endr
    jmp .Lwhole
.Lrestore_not_zmm:
    vzeroupper
    test eax, 0x04
    je .Lrestore_avx_xmm
.Lrestore_ymm:
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovaps ymm\n, ymmword ptr [rsp + ZMM + 64 * \n]
    .endr
    jmp .Lwhole
.Lrestore_avx_xmm:
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovaps xmm\n, xmmword ptr [rsp + ZMM + 64 * \n]
    .endr
    jmp .Lwhole
.Lrestore_sse:
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movaps xmm\n, xmmword ptr [rsp + ZMM + 64 * \n]
    .endr
.Lwhole:
    .set slot, 0x20
    .irp register, r11, r10, r9, r8, rdi, rsi
    mov \register, [rsp + slot]
    .set slot, slot + 8
    .endr
    mov rdx, [rsp + 0x60]
    mov rcx, [rsp + 0x68]
    lea rsp, [rbp - 16]
    pop rax
    popfq
    pop rbp
    .cfi_def_cfa rsp, 8
    .cfi_restore rbp
    ret
END core_native_watch

BEGIN core_native_over_call
    push rbx
    .cfi_adjust_cfa_offset 8
    .cfi_rel_offset rbx, 0
    mov ebx, r11d
    call r10
    mov r11d, ebx
    pop rbx
    .cfi_adjust_cfa_offset -8
    .cfi_restore rbx
    lea rsp, [rsp - 120]
    .cfi_adjust_cfa_offset 120
    push r11
    .cfi_adjust_cfa_offset 8
    call core_native_watch
    lea rsp, [rsp + 128]
    .cfi_adjust_cfa_offset -128
    ret
END core_native_over_call

.macro SEEING name
BEGIN core_pass_\name
    mov r11, qword ptr [rip + core_native_seen@GOTTPOFF]
    .set slot, 0
    .irp register, rbx, rbp, r12, r13, r14, r15, rsp
    mov qword ptr fs:[r11 + slot], \register
    .set slot, slot + 8
    .endr
    jmp enter_\name@PLT
END core_pass_\name
.endm
.macro NOWHERE name
BEGIN \name
    ud2
END \name
.endm

#define CALL_SEEN(name, ...) SEEING name;
#define COUNTED(name, ...) NOWHERE core_pass_##name;
#define COUNTED_CALL(name, ...) NOWHERE core_pass_##name;
#define PUSH_FRAME(name, ...) NOWHERE core_pass_##name;
#define INDIRECT(name, ...) NOWHERE core_pass_##name;
#include "../../collector/native/lines.h"
NOWHERE core_keep_wide

.section .note.GNU-stack, "", @progbits
