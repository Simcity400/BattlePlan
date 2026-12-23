/* Failures on purpose, so that a test can prove what a real one does. Only in a test's build. Idle, a place costs one load. */
#include "core.h"

enum { NOTHING, TRAP, WAIT, ALWAYS };
static struct { _Atomic(u32) what, reached; _Atomic(i64) passes; } places[PLACES];

/* The `pass`th time somebody comes to `place` from now on, it traps, or waits there until it is released.
 * ALWAYS answers yes to everybody. */
__declspec(dllexport) void core_rehearse(u32 place, u32 what, i64 pass) {
    atomic_store(&places[place].reached, 0);
    atomic_store(&places[place].passes, pass);
    atomic_store(&places[place].what, what);
    WakeByAddressAll(&places[place].what);
}
__declspec(dllexport) u32 core_reached(u32 place) { return atomic_load(&places[place].reached); }

/* For a test that watches while the DLL may leave: it can read this word without calling into the DLL. */
#pragma comment(linker, "/EXPORT:core_stopped,DATA")

/* How things stand, seen from the thread that asks. */
typedef struct Look { u64 inside, gate, waiting, stopped, unread, admitted, callbacks_asked, callbacks_run; i64 reader_priority; u64 reader_sets; ULONG reader_set[64]; } Look;
__declspec(dllexport) void core_look(Look *out) {
    void core_callbacks(u64 *asked, u64 *run);
    ULONG sets = 0;
    *out = (Look){core_own ? atomic_load(&core_own->inside) : 0, atomic_load(&core_gate), core_waiting(), atomic_load(&core_stopped), core_unread(), core_admitted(), 0, 0, GetThreadPriority(core_reader()), 0, {0}};
    core_callbacks(&out->callbacks_asked, &out->callbacks_run);
    if (GetThreadSelectedCpuSets(core_reader(), out->reader_set, ARRAYSIZE(out->reader_set), &sets)) out->reader_sets = sets;
}

u32 core_reach(u32 place) {
    u32 what = atomic_load_explicit(&places[place].what, memory_order_acquire);
    if (what == ALWAYS) return 1;
    if (what == NOTHING || atomic_fetch_sub(&places[place].passes, 1) != 1) return 0;
    atomic_store(&places[place].reached, 1);
    while (what == WAIT && atomic_load(&places[place].what) == WAIT) WaitOnAddress(&places[place].what, &what, sizeof what, INFINITE);
    return what == TRAP;
}
