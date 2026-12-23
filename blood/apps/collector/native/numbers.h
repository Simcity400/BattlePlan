/* A number for every hook, by its line in hooks.def. Assembly reads this too, so it holds nothing but numbers. */
#ifdef __ASSEMBLER__
#define NUMBERED(name, ...) .equ HOOK_##name, next_hook; .set next_hook, next_hook + 1;
.set next_hook, 0
#else
#define NUMBERED(name, ...) HOOK_##name,
enum {
#endif
#define HOOK NUMBERED
#define CALL NUMBERED
#define INDIRECT NUMBERED
#define COUNTED NUMBERED
#define COUNTED_CALL NUMBERED
#define PUSH_FRAME NUMBERED
#define TAP NUMBERED
#include "lines.h"
#ifndef __ASSEMBLER__
    HOOKS
};
#endif
#undef NUMBERED
