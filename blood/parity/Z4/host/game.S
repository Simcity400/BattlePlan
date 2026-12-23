# game_set_stock as one in eight functions of the real game lies in its file: in several pieces, one of them far
# away. Windows knows the piece it begins with; each further one names the piece before it.
#   begin, and end behind the work      .Lbegin .. .Lafter
#   the work's call, far away           .Lfar .. .Lback     the call is its last instruction, so it returns to
#   the way back                        .Lback .. .Lend     the first byte of the next piece
    .text
    .globl game_set_stock
    .p2align 4
game_set_stock:
.Lbegin:
    pushq %rbx
    subq $32, %rsp
    movq %rcx, %rbx
    testq %rcx, %rcx
    jne .Lfar
.Lleave:
    addq $32, %rsp
    popq %rbx
    retq
.Lafter:

    .section .text$zz,"xr"
    .p2align 4
.Lfar:
    callq game_add_stock
.Lback:
    nop
    jmp .Lleave
.Lend:

    .section .xdata,"dr"
    .p2align 2
.Lbegin_info:                        # push rbx; sub rsp, 32
    .byte 1, 5, 2, 0
    .byte 5, 0x32
    .byte 1, 0x30
.Lfar_info:                          # carries on .Lbegin
    .byte 0x21, 0, 0, 0
    .long .Lbegin@IMGREL, .Lafter@IMGREL, .Lbegin_info@IMGREL
.Lback_info:                         # carries on .Lfar
    .byte 0x21, 0, 0, 0
    .long .Lfar@IMGREL, .Lback@IMGREL, .Lfar_info@IMGREL

    .section .pdata,"dr"
    .p2align 2
    .long .Lbegin@IMGREL, .Lafter@IMGREL, .Lbegin_info@IMGREL
    .long .Lfar@IMGREL, .Lback@IMGREL, .Lfar_info@IMGREL
    .long .Lback@IMGREL, .Lend@IMGREL, .Lback_info@IMGREL

    .section .drectve,"yn"
    .ascii " /EXPORT:game_set_stock"
