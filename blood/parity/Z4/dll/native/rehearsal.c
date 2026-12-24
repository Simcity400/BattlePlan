#include "core.h"

enum { NOTHING, TRAP, WAIT, ALWAYS };
static struct { _Atomic(u32) what, reached; _Atomic(i64) passes; } places[PLACES];

__declspec(dllexport) void core_rehearse(u32 place, u32 what, i64 pass) {
    atomic_store(&places[place].reached, 0);
    atomic_store(&places[place].passes, pass);
    atomic_store(&places[place].what, what);
    WakeByAddressAll(&places[place].what);
}
__declspec(dllexport) u32 core_reached(u32 place) { return atomic_load(&places[place].reached); }

#pragma comment(linker, "/EXPORT:core_stopped,DATA")

typedef struct Look { u64 inside, gate, waiting, stopped, unread, admitted, callbacks_asked, callbacks_run; i64 reader_priority; u64 reader_sets; ULONG reader_set[64]; u64 telling; } Look;
__declspec(dllexport) void core_look(Look *out) {
    void core_callbacks(u64 *asked, u64 *run);
    ULONG sets = 0;
    *out = (Look){core_own ? atomic_load(&core_own->inside) : 0, atomic_load(&core_gate), core_waiting(), atomic_load(&core_stopped), core_unread(), core_admitted(), 0, 0, GetThreadPriority(core_reader()), 0, {0}, core_telling()};
    core_callbacks(&out->callbacks_asked, &out->callbacks_run);
    if (GetThreadSelectedCpuSets(core_reader(), out->reader_set, ARRAYSIZE(out->reader_set), &sets)) out->reader_sets = sets;
}

static __declspec(thread) const char *asked;
void core_asking(const char *what) { asked = what; }
void core_touches(void) {
    if (!core_own || core_phase == P_ACQUISITION || atomic_load(&core_own->inside) || !atomic_load(&core_watching)) return;
    core_stop(FAILED, asked, "it touches a watch without waiting at the gate");
}

u32 core_reach(u32 place) {
    u32 what = atomic_load_explicit(&places[place].what, memory_order_acquire);
    if (what == ALWAYS) return 1;
    if (what == NOTHING || atomic_fetch_sub(&places[place].passes, 1) != 1) return 0;
    atomic_store(&places[place].reached, 1);
    while (what == WAIT && atomic_load(&places[place].what) == WAIT) WaitOnAddress(&places[place].what, &what, sizeof what, INFINITE);
    return what == TRAP;
}
