#include "core.h"
#include "stand.h"

enum { NOTHING, TRAP, WAIT, ALWAYS, BAD_POINTER, TOO_DEEP, DEEP_IN_THE_HEAP, SLOW, COMPUTES, CUT, BEHIND_STOP };
static struct { _Atomic(u32) what, reached; _Atomic(i64) passes; } places[PLACES];
static _Atomic(u32) reader_ran_on = CORE_NOBODY;

__declspec(dllexport) void core_rehearse(u32 place, u32 what, i64 pass) {
    atomic_store(&places[place].reached, 0);
    atomic_store(&places[place].passes, pass);
    atomic_store(&places[place].what, what);
    WakeByAddressAll(&places[place].what);
}
__declspec(dllexport) u32 core_reached(u32 place) { return atomic_load(&places[place].reached); }

#if defined(_WIN32) && !defined(__clang__)
__asm__(".section .drectve,\"yn\"\n.ascii \" /EXPORT:core_stopped,DATA /EXPORT:core_gate,DATA /EXPORT:core_hour_waits,DATA \"\n.text\n");
#else
#pragma comment(linker, "/EXPORT:core_stopped,DATA")
#pragma comment(linker, "/EXPORT:core_gate,DATA")
#pragma comment(linker, "/EXPORT:core_hour_waits,DATA")
#endif
__declspec(dllexport) void core_enlist(void) { hooks_ours_begins(); }

typedef struct Look { u64 inside, gate, waiting, stopped, unread, admitted, callbacks_asked, callbacks_run; i64 reader_priority; u64 reader_ran_on, telling, helped; i64 spool_priority; SideReport side; } Look;
__declspec(dllexport) u32 core_shape(void) { return HOOKS | PLACES << 8 | (u32)sizeof(Look) << 16; }
__declspec(dllexport) void core_look(Look *out) {
    void core_callbacks(u64 *asked, u64 *run);
    u64 list_helped(void);
    *out = (Look){core_own ? atomic_load(&core_own->inside) : 0, atomic_load(&core_gate), core_waiting(), atomic_load(&core_stopped), core_unread(), core_admitted(), 0, 0, GetThreadPriority(core_reader()), atomic_load(&reader_ran_on), core_telling(), list_helped(), GetThreadPriority(core_spool()), {0}};
    core_side_report(&out->side);
    core_callbacks(&out->callbacks_asked, &out->callbacks_run);
}

#if defined(_WIN32) && !defined(__clang__)
WIN_TLS_STORAGE_LOCAL(rehearsal_asked, 8, ".quad 0")
WIN_TLS_PTR(const char *, rehearsal_asked)
#define asked (*win_tls_at_rehearsal_asked())
#else
static __declspec(thread) const char *asked;
#endif
void core_asking(const char *what) { asked = what; }
void core_touches(void) {
    if (!core_own || core_phase == P_ACQUISITION || atomic_load(&core_own->inside) || !atomic_load(&core_watching)) return;
    core_stop(FAILED, asked, "it touches a watch without waiting at the gate");
}

void core_compares(void) { core_reach(AT_PASS); }
void core_helps(void) { core_reach(AT_HELP); }

static COLLECTOR_NOINLINE u32 deeper(u32 depth) {
    volatile uint8_t room[2048];
    room[depth % sizeof room] = (uint8_t)depth;
    return depth == UINT32_MAX ? 0 : deeper(depth + 1) + room[depth % sizeof room];
}
static COLLECTOR_NOINLINE u32 deeper_in_the_heap(u32 depth) {
    volatile u32 kept = depth;
    core_free(core_zeroed(20000));
    return depth == UINT32_MAX ? 0 : deeper_in_the_heap(depth + 1) + kept;
}
static u32 takes_its_time(u32 place, u32 what) {
    atomic_store(&places[place].reached, 1);
    u64 since = GetTickCount64();
    while ((i64)(GetTickCount64() - since) < atomic_load(&places[place].passes)) if (what == SLOW) { core_moves(); Sleep(10); }
    if (!atomic_load(&core_lapsed)) atomic_store(&places[place].what, NOTHING);
    return 0;
}
void core_goes_without(void);
u32 core_leaves_world(u64 world) {
    static u64 last, count;
    if (!count || world != last) { last = world; count++; }
    return atomic_load(&places[AT_QUEUE].what) == ALWAYS && (u64)atomic_load(&places[AT_QUEUE].passes) == count;
}
u32 core_reach(u32 place) {
    if (place == AT_READ && core_reader() && GetThreadId(core_reader()) == GetCurrentThreadId()) atomic_store(&reader_ran_on, GetCurrentProcessorNumber());
    u32 what = atomic_load_explicit(&places[place].what, memory_order_acquire);
    if (what == ALWAYS) return 1;
    if (what == SLOW || what == COMPUTES) return takes_its_time(place, what);
    if (what == NOTHING || atomic_fetch_sub(&places[place].passes, 1) != 1) return 0;
    atomic_store(&places[place].reached, place == AT_LOCKED_READ && what == WAIT ? GetCurrentThreadId() : 1);
    if (what == CUT) { core_goes_without(); return 0; }
    if (what == BEHIND_STOP) { while (core_admitted()) Sleep(5); return 1; }
    if (place == AT_LOCKED_HOOK && what >= BAD_POINTER) Sleep(100);
    if (what == BAD_POINTER) return *(volatile u32 *)(u64)(16 + place);
    if (what == TOO_DEEP) return deeper(0);
    if (what == DEEP_IN_THE_HEAP) return deeper_in_the_heap(0);
    while (what == WAIT && atomic_load(&places[place].what) == WAIT) core_waits_idle(&places[place].what, what, INFINITE);
    return what == TRAP;
}
