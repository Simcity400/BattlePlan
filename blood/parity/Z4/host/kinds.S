/* The parts of the "game" whose code must have a certain shape: places in the middle of a function, calls, a call through a
   table, the one prologue that needs unwind data, and functions whose callers count on every register. */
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
.macro SITE name
    .globl \name
\name:
.endm
.macro SMALL
    push rbx
    .seh_pushreg rbx
    sub rsp, 0x20
    .seh_stackalloc 0x20
    .seh_endprologue
    mov rbx, rcx
.endm
.macro DONE
    add rsp, 0x20
    pop rbx
    ret
    .seh_endproc
.endm

/* int64_t game_enter_build(Fort *, int64_t amount): adds to a level in the middle of the function. */
BEGIN game_enter_build
    SMALL
    mov rax, rdx
SITE game_build
    mov rcx, [rbx + 8]
    add rcx, rax
    mov [rbx + 8], rcx
    mov rax, rcx
    neg rcx
    mov [rbx + 16], rcx
    DONE

/* int64_t game_raze(Fort *, const int64_t *level): 40 53 41 57 48 83 EC 28 48 8B 02, as the land wipe begins. */
BEGIN game_raze
    .byte 0x40, 0x53
    .seh_pushreg rbx
    push r15
    .seh_pushreg r15
    sub rsp, 0x28
    .seh_stackalloc 0x28
    .seh_endprologue
    .byte 0x48, 0x8b, 0x02
    mov rbx, rcx
    mov [rbx + 8], rax
    mov rcx, rax
    neg rcx
    mov [rbx + 16], rcx
    add rsp, 0x28
    pop r15
    pop rbx
    ret
    .seh_endproc

/* int64_t game_enter_drill(Fort *, int64_t amount): a five-byte call. */
BEGIN game_enter_drill
    sub rsp, 0x28
    .seh_stackalloc 0x28
    .seh_endprologue
SITE game_drill
    call game_drill_work
    add rsp, 0x28
    ret
    .seh_endproc
    .fill 16, 1, 0xcc

/* int64_t game_enter_repair(Fort *, int64_t amount, void *const *table): FF 90 disp32. */
BEGIN game_enter_repair
    sub rsp, 0x28
    .seh_stackalloc 0x28
    .seh_endprologue
    mov rax, r8
SITE game_repair
    .byte 0xff, 0x90
    .long 0x90
    add rsp, 0x28
    ret
    .seh_endproc
    .fill 16, 1, 0xcc

/* int64_t game_tribute(Country *, int64_t amount, uint64_t pause): its last act is a jump, so it isn't on the stack any more
   while the work is done. */
BEGIN game_tribute
    sub rsp, 0x28
    .seh_stackalloc 0x28
    .seh_endprologue
    test rcx, rcx
    add rsp, 0x28
    jmp game_add_stock
    .seh_endproc
    .fill 16, 1, 0xcc

/* void game_enter_reset(World *) */
BEGIN game_enter_reset
    SMALL
SITE game_world_reset
    mov rcx, rbx
    mov eax, 1
    call game_fill_world
    DONE

/* Stores what a function finds in every register, into `Seen` at RCX. */
#define SEEN_FLAGS 128
#define SEEN_VECTORS 144
.macro LOOK_AT_ALL
    mov [rcx + 8 * 0], rax
    mov [rcx + 8 * 1], rcx
    mov [rcx + 8 * 2], rdx
    mov [rcx + 8 * 3], rbx
    mov [rcx + 8 * 4], rsp
    mov [rcx + 8 * 5], rbp
    mov [rcx + 8 * 6], rsi
    mov [rcx + 8 * 7], rdi
    .irp n, 8, 9, 10, 11, 12, 13, 14, 15
    mov [rcx + 8 * \n], r\n
    .endr
    pushfq
    pop rax
    mov [rcx + SEEN_FLAGS], rax
    .set slot, SEEN_VECTORS
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movdqu [rcx + slot], xmm\n
    .set slot, slot + 16
    .endr
    ret
.endm
BEGIN game_passage
    .seh_endprologue
    LOOK_AT_ALL
    .seh_endproc
BEGIN game_survey_work
    .seh_endprologue
    LOOK_AT_ALL
    .seh_endproc

/* Fills every register, then calls. */
.macro CALLER name
BEGIN \name
    .irp register, rbx, rbp, rsi, rdi, r12, r13, r14, r15
    push \register
    .seh_pushreg \register
    .endr
    sub rsp, 0xc8
    .seh_stackalloc 0xc8
    .set slot, 0x20
    .irp n, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movups [rsp + slot], xmm\n
    .seh_savexmm xmm\n, slot
    .set slot, slot + 16
    .endr
    .seh_endprologue
    .set value, 0x1111
    .irp register, rax, rdx, rbx, rbp, rsi, rdi, r8, r9, r10, r11, r12, r13, r14, r15
    mov \register, value
    .set value, value + 0x1111
    .endr
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movq xmm\n, rax
    add rax, 0x01010101
    pshufd xmm\n, xmm\n, 0x44
    .endr
    mov rax, 0x7777
    stc
.endm
.macro CALLED
    .set slot, 0x20
    .irp n, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movups xmm\n, [rsp + slot]
    .set slot, slot + 16
    .endr
    add rsp, 0xc8
    .irp register, r15, r14, r13, r12, rdi, rsi, rbp, rbx
    pop \register
    .endr
    ret
    .seh_endproc
    .fill 16, 1, 0xcc
.endm
CALLER game_enter_passage
    call game_passage
    CALLED
CALLER game_enter_survey
SITE game_survey
    call game_survey_work
    CALLED

/* From the hook proof: loads every register, the flags and all 256 bits of YMM0 to YMM15, crosses a site, and stores what it
   finds behind it. The second one runs on a stack 8 bytes off. */
#define STATE_FLAGS 128
#define STATE_VECTORS 144
#define STATE_FOUND 656
.macro FULL_HOUSE name, site, frame
BEGIN \name
    .irp register, rbx, rbp, rsi, rdi, r12, r13, r14, r15
    push \register
    .seh_pushreg \register
    .endr
    sub rsp, \frame
    .seh_stackalloc \frame
    .seh_endprologue
    .set slot, 0x60
    .irp n, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movups [rsp + slot], xmm\n
    .set slot, slot + 16
    .endr
    mov [rsp + 0x20], rcx
    mov [rcx + 8 * 4], rsp
    .set slot, STATE_VECTORS
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovdqu ymm\n, [rcx + slot]
    .set slot, slot + 32
    .endr
    push qword ptr [rcx + STATE_FLAGS]
    popfq
    mov rax, [rcx + 8 * 0]
    mov rdx, [rcx + 8 * 2]
    mov rbx, [rcx + 8 * 3]
    mov rbp, [rcx + 8 * 5]
    mov rsi, [rcx + 8 * 6]
    mov rdi, [rcx + 8 * 7]
    .irp n, 8, 9, 10, 11, 12, 13, 14, 15
    mov r\n, [rcx + 8 * \n]
    .endr
    mov rcx, [rcx + 8 * 1]
SITE \site
    .fill 5, 1, 0x90
    mov [rsp + 0x28], rcx
    mov rcx, [rsp + 0x20]
    mov [rcx + STATE_FOUND + 8 * 0], rax
    mov [rcx + STATE_FOUND + 8 * 2], rdx
    mov [rcx + STATE_FOUND + 8 * 3], rbx
    mov [rcx + STATE_FOUND + 8 * 4], rsp
    mov [rcx + STATE_FOUND + 8 * 5], rbp
    mov [rcx + STATE_FOUND + 8 * 6], rsi
    mov [rcx + STATE_FOUND + 8 * 7], rdi
    .irp n, 8, 9, 10, 11, 12, 13, 14, 15
    mov [rcx + STATE_FOUND + 8 * \n], r\n
    .endr
    pushfq
    pop rax
    mov [rcx + STATE_FOUND + STATE_FLAGS], rax
    mov rax, [rsp + 0x28]
    mov [rcx + STATE_FOUND + 8 * 1], rax
    cld
    .set slot, STATE_FOUND + STATE_VECTORS
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vmovdqu [rcx + slot], ymm\n
    .set slot, slot + 32
    .endr
    vzeroupper
    .set slot, 0x60
    .irp n, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movups xmm\n, [rsp + slot]
    .set slot, slot + 16
    .endr
    add rsp, \frame
    .irp register, r15, r14, r13, r12, rdi, rsi, rbp, rbx
    pop \register
    .endr
    ret
    .seh_endproc
.endm
FULL_HOUSE game_enter_full_house, game_full_house, 0x108
FULL_HOUSE game_enter_full_house_odd, game_full_house_odd, 0x100

    .section .drectve,"yn"
    .ascii " /EXPORT:game_build /EXPORT:game_raze /EXPORT:game_drill /EXPORT:game_repair /EXPORT:game_tribute /EXPORT:game_world_reset"
    .ascii " /EXPORT:game_passage /EXPORT:game_survey /EXPORT:game_full_house /EXPORT:game_full_house_odd"
