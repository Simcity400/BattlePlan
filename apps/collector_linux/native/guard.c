#include "linux.h"

extern __declspec(noreturn) void core_give_up(u64 *anchor);
__declspec(thread) u64 core_anchor;
_Atomic(u32) core_gone;

__declspec(noreturn) void blood_cdylib_die(int32_t nested) {
    const char *what = nested ? "a trap within a trap" : "a trap that nothing of ours stood around";
    atomic_store(&core_gone, 1);
    core_panicked(what, blood_last_trap_msg());
    core_stop(TRAPPED, what, blood_last_trap_msg());
    if (core_anchor) core_give_up(&core_anchor);
    for (;;) Sleep(INFINITE);
}

void core_fall_on(void) {}
void core_turn_away(void) {}
void core_exceptions_watch(void) {}
void core_exceptions_leave(void) {}
u32 core_exceptions(u64 *cpp, u64 *all) { *cpp = *all = 0; return 0; }
