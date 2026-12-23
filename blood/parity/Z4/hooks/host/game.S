/* The "game": functions whose first or middle instructions have the shapes the hooks must handle. */
#include "../dll/native/probe.h"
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

/* A frame that keeps every nonvolatile register, with 0x48 bytes below it. */
.macro ENTER
    .irp register, rbx, rbp, rsi, rdi, r12, r13, r14, r15
    push \register
    .seh_pushreg \register
    .endr
    sub rsp, 0x48
    .seh_stackalloc 0x48
    .seh_endprologue
    mov [rsp + 0x20], rcx
.endm
.macro LEAVE
    mov rcx, [rsp + 0x20]
    inc qword ptr [rcx + PROBE_CONTINUED]
    add rsp, 0x48
    .irp register, r15, r14, r13, r12, rdi, rsi, rbp, rbx
    pop \register
    .endr
    ret
    .seh_endproc
.endm
.macro OWN_REGISTERS
    mov rbx, 0x1101
    mov rbp, 0x1102
    mov rsi, 0x1103
    mov rdi, 0x1104
    mov r12, 0x1105
    mov r13, 0x1106
    mov r14, 0x1107
    mov r15, 0x1108
.endm
/* Tells the probe in RCX what a tap here must see, and where its bridge must return to. */
.macro EXPECT back
    .set slot, PROBE_KEPT
    .irp register, rbx, rbp, rsi, rdi, r12, r13, r14, r15
    mov [rcx + slot], \register
    .set slot, slot + 8
    .endr
    mov [rcx + PROBE_RSP], rsp
    lea rax, [rip + \back]
    mov [rcx + PROBE_BACK], rax
.endm

/* The prologue of the game's hourly update: 40 55 53 56 57 41 54 41 55 41 56 41 57 48 8D AC 24. */
.macro HOURLY name
BEGIN \name
    .byte 0x40, 0x55
    .seh_pushreg rbp
    .irp register, rbx, rsi, rdi, r12, r13, r14, r15
    push \register
    .seh_pushreg \register
    .endr
    lea rbp, [rsp - 0x188]
    sub rsp, 0x208
    .seh_stackalloc 0x208
    movaps [rsp + 0x1e0], xmm6
    .seh_savexmm xmm6, 0x1e0
    movaps [rsp + 0x1f0], xmm15
    .seh_savexmm xmm15, 0x1f0
    .seh_endprologue
    mov rbx, rcx
    pxor xmm6, xmm6
    pxor xmm15, xmm15
    call game_body
    inc qword ptr [rbx + PROBE_CONTINUED]
    movaps xmm6, [rsp + 0x1e0]
    movaps xmm15, [rsp + 0x1f0]
    add rsp, 0x208
    .irp register, r15, r14, r13, r12, rdi, rsi, rbx, rbp
    pop \register
    .endr
    ret
    .seh_endproc
.endm
HOURLY game_hourly
HOURLY game_hourly_counted

.macro SMALL_BODY
    push rbx
    .seh_pushreg rbx
    sub rsp, 0x20
    .seh_stackalloc 0x20
    .seh_endprologue
    mov rbx, rcx
    call game_body
    inc qword ptr [rbx + PROBE_CONTINUED]
    add rsp, 0x20
    pop rbx
    ret
.endm

/* Starts with an operand named by its distance, and an immediate behind that distance. */
BEGIN game_distance
    cmp dword ptr [rip + game_switch], 3
    sete dl
    movzx edx, dl
    mov [rcx + PROBE_OBJECT], rdx
    SMALL_BODY
    .seh_endproc

/* Starts with a conditional branch. */
BEGIN game_branch
    test rcx, rcx
    je .Lnobody
    SMALL_BODY
.Lnobody:
    mov eax, 7
    ret
    .seh_endproc

/* Starts with a call. */
BEGIN game_leading_call
    call game_leaf
    mov [rcx + PROBE_OBJECT], rax
    SMALL_BODY
    .seh_endproc
BEGIN game_leaf
    .seh_endprologue
    mov eax, 41
    ret
    .seh_endproc

/* Two functions of the game, byte for byte, that end with the fifth byte: `mark source removed` stores a flag
   and `set_default_garrison_template` its second argument. Like there, they have no unwind data. */
.macro WHOLE name, enter, code:vararg
    .p2align 4
    .globl \name
\name:
    .byte \code
    .fill 11, 1, 0xcc
BEGIN \enter
    ENTER
    OWN_REGISTERS
    mov edx, 0x7878
    call \name
    LEAVE
.endm
WHOLE game_mark_removed, game_enter_mark_removed, 0xc6, 0x41, 0x24, 0x01, 0xc3
WHOLE game_set_garrison, game_enter_set_garrison, 0x48, 0x89, 0x51, 0x78, 0xc3

/* The land wipe's prologue: 40 53 41 57 48 83 EC 58 48 8B 02. */
BEGIN game_push_frame
    .byte 0x40, 0x53
    .seh_pushreg rbx
    push r15
    .seh_pushreg r15
    sub rsp, 0x58
    .seh_stackalloc 0x58
    .seh_endprologue
SITE game_push_frame_load
    .byte 0x48, 0x8b, 0x02
    mov rbx, rcx
    mov [rbx + PROBE_OBJECT], rax
    call game_body
    inc qword ptr [rbx + PROBE_CONTINUED]
    add rsp, 0x58
    pop r15
    pop rbx
    ret
    .seh_endproc
BEGIN game_enter_push_frame
    .seh_endprologue
    lea rdx, [rcx + PROBE_AMOUNT]
    jmp game_push_frame
    .seh_endproc
BEGIN game_enter_push_frame_badly
    .seh_endprologue
    mov edx, 0x10
    jmp game_push_frame
    .seh_endproc

.macro CALLER name
BEGIN \name
    ENTER
    OWN_REGISTERS
SITE \name\()_site
    call game_body
    LEAVE
.endm
CALLER game_caller
CALLER game_counted_caller

/* A six-byte call through a table: FF 90 disp32. */
BEGIN game_dispatcher
    ENTER
    OWN_REGISTERS
    mov rax, [rcx + PROBE_OBJECT]
SITE game_dispatcher_site
    .byte 0xff, 0x90
    .long INDIRECT_SLOT
    LEAVE

/* Two plain loads: 48 8B 41 08 48 8B 11. */
BEGIN game_middle
    ENTER
    OWN_REGISTERS
    EXPECT game_middle_site + 5
SITE game_middle_site
    mov rax, [rcx + 8]
    mov rdx, [rcx]
    LEAVE

/* A store and a jump: 44 89 63 28 E9 and 89 43 30 E9. The bridge returns to the jump's target. */
.macro JUMPER name, store:vararg
BEGIN \name
    ENTER
    OWN_REGISTERS
    mov rbx, [rcx + PROBE_OBJECT]
    EXPECT .Lland_\name
    mov eax, 0x1105
SITE \name\()_site
    .byte \store, 0xe9
    .long .Lland_\name - (. + 4)
    ud2
.Lland_\name:
    LEAVE
.endm
JUMPER game_jumper, 0x44, 0x89, 0x63, 0x28
JUMPER game_short_jumper, 0x89, 0x43, 0x30

/* A store named by its distance: C7 05 disp32 imm32. */
BEGIN game_storer
    ENTER
    OWN_REGISTERS
    EXPECT game_storer_site + 5
SITE game_storer_site
    mov dword ptr [rip + game_stored], 0x7152934b
    LEAVE

/* A counter bump and a reload from the stack: FF 47 04 8B BC 24 disp32. */
BEGIN game_reloader
    ENTER
    OWN_REGISTERS
    mov rdi, [rcx + PROBE_OBJECT]
    mov dword ptr [rsp + 0x28], 0x2b2b
    EXPECT game_reloader_site + 5
SITE game_reloader_site
    .byte 0xff, 0x47, 0x04, 0x8b, 0xbc, 0x24
    .long 0x28
    mov [rcx + 48], rdi
    LEAVE

/* The end of a function: 48 83 C4 30 5F E9 rel32 and padding. */
BEGIN game_ender
    push rdi
    .seh_pushreg rdi
    sub rsp, 0x30
    .seh_stackalloc 0x30
    .seh_endprologue
    mov rdi, 0x1104
    EXPECT game_ender_site + 5
SITE game_ender_site
    add rsp, 0x30
    pop rdi
    .byte 0xe9
    .long game_ender_tail - (. + 4)
    .seh_endproc
    .fill 5, 1, 0xcc
BEGIN game_ender_tail
    .seh_endprologue
    inc qword ptr [rcx + PROBE_CONTINUED]
    ret
    .seh_endproc

/* Two stores with room for two taps, seven bytes apart: 48 89 54 01 08, 90 90, 48 89 54 01 10. */
BEGIN game_neighbours
    .seh_endprologue
    xor eax, eax
SITE game_first_neighbour
    mov [rcx + rax + 8], rdx
    .byte 0x90, 0x90
SITE game_second_neighbour
    mov [rcx + rax + 16], rdx
    ret
    .seh_endproc
    .fill 16, 1, 0x90

/* Loads every register, the flags and all 256 bits of YMM0 to YMM15, crosses a site, and stores what it
   finds behind it. `State` is in `host.cpp`. The second one runs on a stack 8 bytes off. */
#define STATE_FLAGS 128
#define STATE_VECTORS 144
#define STATE_FOUND 656
.macro FULL_HOUSE name, frame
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
SITE \name\()_site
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
FULL_HOUSE game_full_house, 0x108
FULL_HOUSE game_full_house_odd, 0x110

/* `invoke` of tools/tap-foreign-unwind/runtime.rs: calls the driver with known values in every
   nonvolatile register and writes down what is left of them. */
BEGIN invoke
    .irp register, rbx, rbp, rsi, rdi, r12, r13, r14, r15
    push \register
    .seh_pushreg \register
    .endr
    sub rsp, 216
    .seh_stackalloc 216
    .seh_endprologue
    mov [rsp + 32], r9
    mov [rsp + 40], rsp
    .set slot, 48
    .irp n, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movdqu [rsp + slot], xmm\n
    .set slot, slot + 16
    .endr
    mov r11, rcx
    mov rcx, rdx
    mov rdx, r8
    .set value, 0x2201
    .irp register, rbx, rbp, rsi, rdi, r12, r13, r14, r15
    mov \register, value
    .set value, value + 1
    .endr
    .set value, 0x3301
    .irp n, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    mov eax, value
    movq xmm\n, rax
    .set value, value + 1
    .endr
    call r11
    mov r10, [rsp + 32]
    .set slot, 0
    .irp register, rbx, rbp, rsi, rdi, r12, r13, r14, r15, rsp
    mov [r10 + slot], \register
    .set slot, slot + 8
    .endr
    mov r11, [rsp + 40]
    mov [r10 + 72], r11
    .set slot, 80
    .irp n, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movdqu [r10 + slot], xmm\n
    .set slot, slot + 16
    .endr
    .set slot, 48
    .irp n, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    movdqu xmm\n, [rsp + slot]
    .set slot, slot + 16
    .endr
    add rsp, 216
    .irp register, r15, r14, r13, r12, rdi, rsi, rbp, rbx
    pop \register
    .endr
    ret
    .seh_endproc

.data
.globl game_switch, game_stored, game_table
.p2align 3
game_switch: .long 3
game_stored: .long 0
game_table:
    .fill INDIRECT_SLOT / 8, 8, 0
    .quad game_body
