#include "ledger.h"

enum { BEHIND_FROM = 8, SOON_MS = 500, IN_A_ROW = 4, LEAST_REST = 16, MOST_REST = 1024, CALM = 64 };
#if defined(_WIN32) && !defined(__clang__)
__asm__(".section .tls$,\"dw\"\n.balign 4\n.globl core_side\ncore_side:\n.long 0\n.globl core_idles\ncore_idles:\n.long 0\n.globl core_is_ours\ncore_is_ours:\n.long 0\n.text\n");
#else
__declspec(thread) u32 core_side;
__declspec(thread) u32 core_idles;
__declspec(thread) u32 core_is_ours;
#endif
static _Atomic(u32) is_low, is_over, lifting, lowering, in_heap[2], at_the_heap, was_behind;
static _Atomic(u64) low_since, gave_way, raised[SIDE_CAUSES], hours_behind, hours_starved;
static _Atomic(u32) was_short, game_waits, is_at_the_gate;

static void lift_to(HANDLE thread, int priority) { if (thread && GetThreadPriority(thread) < priority) SetThreadPriority(thread, priority); }
static void lift(HANDLE thread) { lift_to(thread, THREAD_PRIORITY_NORMAL); }
static void lift_both(int priority) {
    atomic_fetch_add(&lifting, 1);
    if (!atomic_load(&is_over)) { lift_to(core_reader(), priority); lift_to(core_spool(), priority); }
    atomic_fetch_sub(&lifting, 1);
}
static int is_of_the_game(void) { return core_side == NO_SIDE && !core_is_ours; }
static int the_game_waits(void) { return atomic_load(&game_waits) || (atomic_load(&at_the_heap) && atomic_load(&in_heap[SIDE_SPOOL - SIDE_LOW])); }
static void rises(u32 cause) {
    if (cause == BY_THE_GATE) {
        atomic_store(&is_at_the_gate, 1);
        if (atomic_load(&is_over)) lift_to(core_reader(), THREAD_PRIORITY_HIGHEST);
    }
    if (!atomic_load(&is_low) || !atomic_exchange(&is_low, 0)) return;
    atomic_fetch_add(&raised[cause], 1);
    if (cause == BY_THE_NEXT_HOUR) atomic_store(&was_short, 1);
    lift_both(cause == BY_A_LOCK ? THREAD_PRIORITY_HIGHEST : THREAD_PRIORITY_NORMAL);
}
void core_side_rises(u32 cause) { if (cause != BY_A_LOCK || is_of_the_game()) rises(cause); }
void core_side_waits(void) {
    if (!is_of_the_game()) return;
    atomic_fetch_add(&game_waits, 1);
    rises(BY_A_LOCK);
}
void core_side_waited(void) { if (is_of_the_game()) atomic_fetch_sub(&game_waits, 1); }
static u32 short_in_a_row, rests, next_rest = LEAST_REST, calm, gave_last, gave_before, was_late;
void core_side_was_late(void) { was_late = gave_before; }
static int is_starved(void) {
    u32 is_short = atomic_exchange(&was_short, 0), late = was_late;
    was_late = 0;
    if (rests) { rests--; return 1; }
    short_in_a_row = is_short ? short_in_a_row + 1 : 0;
    if (!late && short_in_a_row < IN_A_ROW) {
        if (++calm == CALM) next_rest = LEAST_REST;
        return 0;
    }
    calm = short_in_a_row = 0;
    rests = (late ? MOST_REST : next_rest) - 1;
    if (!late && next_rest < MOST_REST) next_rest *= 2;
    return 1;
}
static void stand_beside(void) {
    if (core_spool()) SetThreadPriority(core_spool(), THREAD_PRIORITY_NORMAL);
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
}
static void give_way(void) {
    gave_before = gave_last;
    gave_last = !is_starved();
    if (!gave_last) {
        atomic_fetch_add(&hours_starved, 1);
        stand_beside();
        return;
    }
    u64 queued = core_hours_queued();
    u32 behind = queued > BEHIND_FROM || (atomic_load(&was_behind) && queued);
    atomic_store(&was_behind, behind);
    atomic_fetch_add(&hours_behind, behind);
    core_side = SIDE_LOW;
    atomic_store(&low_since, GetTickCount64());
    atomic_store(&is_low, 1);
    atomic_fetch_add(&gave_way, 1);
    if (core_spool()) SetThreadPriority(core_spool(), behind ? THREAD_PRIORITY_NORMAL : THREAD_PRIORITY_LOWEST);
    if (the_game_waits()) rises(BY_A_LOCK);
    if (atomic_load(&is_low) && !atomic_load(&is_over)) {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
        if (atomic_load(&is_low) && !atomic_load(&is_over)) return;
    }
    int priority = the_game_waits() ? THREAD_PRIORITY_HIGHEST : THREAD_PRIORITY_NORMAL;
    lift_to(GetCurrentThread(), priority);
    lift_to(core_spool(), priority);
}
void core_side_gives_way(void) {
    atomic_store(&lowering, 1);
    if (!atomic_load(&is_over)) give_way();
    atomic_store(&is_at_the_gate, 0);
    if (atomic_load(&is_over)) stand_beside();
    atomic_store(&lowering, 0);
}
void core_side_looks(void) {
    if (!atomic_load(&is_low)) lift_both(THREAD_PRIORITY_NORMAL);
    else if (GetTickCount64() - atomic_load(&low_since) > SOON_MS) core_side_rises(BY_TIME);
}
void core_side_ends(void) {
    core_side_rises(BY_THE_END);
    atomic_store(&is_over, 1);
    for (u32 goes_on = 1; goes_on;) {
        goes_on = atomic_load(&lifting) || (atomic_load(&lowering) && !core_is_gone());
        lift(core_reader());
        lift(core_spool());
        if (goes_on) Sleep(1);
    }
    if (core_spool()) SetThreadPriority(core_spool(), THREAD_PRIORITY_NORMAL);
    if (!core_reader()) return;
    u32 reads;
    do {
        reads = atomic_load(&is_at_the_gate);
        SetThreadPriority(core_reader(), reads ? THREAD_PRIORITY_HIGHEST : THREAD_PRIORITY_NORMAL);
    } while (atomic_load(&is_at_the_gate) != reads);
}
void core_waits_idle(_Atomic(u32) *at, u32 seen, DWORD patience) {
    core_idles = 1;
    WaitOnAddress(at, &seen, sizeof seen, patience);
    core_idles = 0;
}

u32 core_heap_enters(void) {
    u32 own = core_side;
    if (own == SIDE_HIGH || (own == NO_SIDE && core_is_ours)) return SIDE_HIGH;
    if (own == NO_SIDE) {
        atomic_fetch_add(&at_the_heap, 1);
        for (u32 looks = 0; atomic_load(&in_heap[0]) || atomic_load(&in_heap[1]); looks++) {
            if (looks == SIDE_LOOKS) { rises(BY_A_LOCK); break; }
            YieldProcessor();
        }
        return NO_SIDE;
    }
    _Atomic(u32) *in = &in_heap[own - SIDE_LOW];
    for (u32 looks = 0; atomic_store(in, 1), atomic_load(&at_the_heap); looks++) {
        if (looks == SIDE_LOOKS) { rises(BY_A_LOCK); break; }
        atomic_store(in, 0);
        YieldProcessor();
    }
    return own;
}
void core_heap_leaves(u32 own) {
    if (own == NO_SIDE) atomic_fetch_sub(&at_the_heap, 1);
    else if (own != SIDE_HIGH) atomic_store_explicit(&in_heap[own - SIDE_LOW], 0, memory_order_release);
}

void core_side_report(SideReport *out) {
    *out = (SideReport){.gave_way = atomic_load(&gave_way), .hours_behind = atomic_load(&hours_behind), .hours_starved = atomic_load(&hours_starved)};
    for (u32 i = 0; i < SIDE_CAUSES; i++) out->raised[i] = atomic_load(&raised[i]);
}
