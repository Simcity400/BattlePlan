.intel_syntax noprefix
.text

.macro FUNCTION name
    .p2align 4
    .globl \name
    .hidden \name
    .type \name, @function
\name:
    .cfi_startproc
.endm
.macro OVER name
    .cfi_endproc
    .size \name, . - \name
.endm
.macro PLACE name
    .globl \name
    .hidden \name
\name:
.endm
.macro SAVE register
    push \register
    .cfi_adjust_cfa_offset 8
    .cfi_rel_offset \register, 0
.endm
.macro BACK register
    pop \register
    .cfi_adjust_cfa_offset -8
    .cfi_restore \register
.endm
.macro DOWN bytes
    sub rsp, \bytes
    .cfi_adjust_cfa_offset \bytes
.endm
.macro UP bytes
    add rsp, \bytes
    .cfi_adjust_cfa_offset -\bytes
.endm

FUNCTION game_batch
    SAVE rbx
    mov rbx, rdi
    call batch_works
    BACK rbx
    ret
OVER game_batch

FUNCTION game_hourly
    DOWN 8
    lea rax, [rip + game_world]
    cmp rax, rdi
    jne .Lno_hour
    call hourly_works
.Lno_hour:
    UP 8
    ret
OVER game_hourly

FUNCTION game_set_stock
    SAVE rbx
    test rdi, rdi
    je .Lno_country
    call add_stock_works
    .cfi_remember_state
    BACK rbx
    ret
    .cfi_restore_state
.Lno_country:
    xor eax, eax
    BACK rbx
    ret
OVER game_set_stock

FUNCTION game_grant
    mov rax, rdi
    jmp grant_works
OVER game_grant
FUNCTION game_enter_grant
    SAVE r12
    SAVE r13
    SAVE rbx
    mov r12, rdi
    mov r13, rsi
PLACE at_grant
    mov rdi, r12
    mov rsi, r13
    call grant_works
PLACE at_granted
    mov rbx, rax
    mov rax, rbx
    BACK rbx
    BACK r13
    BACK r12
    ret
OVER game_enter_grant

FUNCTION game_levy
    nop dword ptr [rax]
    DOWN 8
    call levy_works
    UP 8
    ret
OVER game_levy

FUNCTION game_enter_tribute
    DOWN 8
PLACE at_tribute
    call tribute_works
    UP 8
    ret
OVER game_enter_tribute

FUNCTION game_enter_rename
    SAVE r12
    SAVE rbp
    DOWN 0x18
    mov r12, rdi
    mov rbp, rsi
    mov [rsp + 0x10], rdx
PLACE at_rename
    mov rdi, r12
    mov rsi, rbp
    mov rdx, [rsp + 0x10]
    call rename_works
PLACE at_renamed
    UP 0x18
    BACK rbp
    BACK r12
    ret
OVER game_enter_rename

FUNCTION game_strike
    DOWN 0x18
    mov [rsp + 8], rdi
    call strike_works
PLACE at_struck
    UP 0x18
    ret
OVER game_strike

FUNCTION game_forecast
    SAVE rbx
    mov rbx, rdi
    cvtsi2ss xmm1, dword ptr [rdi]
    mulss xmm0, xmm1
    addss xmm0, dword ptr [rip + .Lhalf]
PLACE at_forecast_over
    BACK rbx
    ret
OVER game_forecast
PLACE at_gap
    .fill 16, 1, 0xcc

FUNCTION game_enter_drill
    SAVE rbx
    SAVE r15
    DOWN 8
    mov rbx, rdi
    mov r15, rsi
PLACE at_drill
    call drill_works
    UP 8
    BACK r15
    BACK rbx
    ret
OVER game_enter_drill

FUNCTION game_enter_repair
    SAVE r12
    mov rax, rdx
    mov r12, rdi
PLACE at_repair
    call [rax + 0x90]
    BACK r12
    ret
OVER game_enter_repair

FUNCTION game_enter_build
    SAVE r14
    SAVE r12
    mov r14, rdi
    mov r12, rsi
PLACE at_build
    mov rax, [r14 + 8]
    add rax, r12
    mov [r14 + 8], rax
    mov rcx, rax
    neg rcx
    mov [r14 + 16], rcx
    BACK r12
    BACK r14
    ret
OVER game_enter_build

FUNCTION game_raze
    SAVE rbx
    mov rax, [rsi]
    mov rbx, rdi
    mov [rbx + 8], rax
    mov rcx, rax
    neg rcx
    mov [rbx + 16], rcx
    BACK rbx
    ret
OVER game_raze

FUNCTION game_change_fort
    SAVE rbx
    SAVE r13
    DOWN 8
    mov rbx, rdi
    mov r13, rsi
    mov [rsp], rdx
PLACE at_change
    mov rdi, rbx
    mov rsi, r13
    call widen_works
PLACE at_changed
    mov rdx, [rsp]
    UP 8
    BACK r13
    BACK rbx
    ret
OVER game_change_fort

.macro LOOK name, place, more
FUNCTION \name
    DOWN \more
    mov rdx, rdi
    stc
PLACE \place
    mov rax, rdx
    mov rcx, rcx
    adc rax, 0
    UP \more
    ret
OVER \name
.endm
LOOK game_look, at_look, 8
LOOK game_look_odd, at_look_odd, 16

FUNCTION game_passage
    lea rax, [rdi + rdi * 2]
    nop
    add rax, r11
    ret
OVER game_passage
FUNCTION game_enter_passage
    DOWN 8
    mov r11d, 7
    call game_passage
    UP 8
    ret
OVER game_enter_passage
FUNCTION game_enter_survey
    DOWN 8
    mov r11d, 9
PLACE at_survey
    call survey_works
    UP 8
    ret
OVER game_enter_survey

FUNCTION game_enlist
    SAVE rbx
    mov rbx, rdx
    call enlist_works
    BACK rbx
    ret
OVER game_enlist
FUNCTION game_decree
    DOWN 8
    lea rax, [rip + game_world]
    call decree_works
    UP 8
    ret
OVER game_decree
FUNCTION game_enter_proclaim
    DOWN 8
PLACE at_proclaim
    call proclaim_works
    UP 8
    ret
OVER game_enter_proclaim
FUNCTION game_muster
    SAVE rbx
    mov rbx, rsi
    call muster_works
    BACK rbx
    ret
OVER game_muster
FUNCTION game_settle
    SAVE rbx
    mov rbx, rdx
    call settle_works
    BACK rbx
    ret
OVER game_settle

FUNCTION game_enter_reset
    SAVE rbx
    mov rbx, rdi
PLACE at_reset
    mov rdi, rbx
    mov eax, 1
    call reset_works
    BACK rbx
    ret
OVER game_enter_reset
FUNCTION game_world_delete
    DOWN 8
    test rdi, rdi
    call delete_works
    UP 8
    ret
OVER game_world_delete
FUNCTION game_world_load
    SAVE rbx
    mov rbx, rsi
    call load_works
    BACK rbx
    ret
OVER game_world_load

.section .rodata
.p2align 2
.Lhalf: .long 0x3f000000

.section .note.GNU-stack, "", @progbits
