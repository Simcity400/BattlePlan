#include "ledger.h"

enum { BEHIND_FROM = 8, SOON_MS = 500, IN_A_ROW = 4, LEAST_REST = 16, MOST_REST = 1024, CALM = 64 };
__declspec(thread) u32 core_side;
__declspec(thread) u32 core_idles;
__declspec(thread) u32 core_is_ours;
static _Atomic(u32) is_low, is_over, lifting, lowering, in_heap[2], at_the_heap, was_behind;
static _Atomic(u64) low_since, gave_way, raised[SIDE_CAUSES], hours_behind, hours_starved;
static _Atomic(u32) was_short;

static void lift_to(HANDLE thread, int priority) { if (thread && GetThreadPriority(thread) < priority) SetThreadPriority(thread, priority); }
static void lift(HANDLE thread) { lift_to(thread, THREAD_PRIORITY_NORMAL); }
static void lift_both(int priority) {
    atomic_fetch_add(&lifting, 1);
    if (!atomic_load(&is_over)) { lift_to(core_reader(), priority); lift_to(core_spool(), priority); }
    atomic_fetch_sub(&lifting, 1);
}
static void rises(u32 cause) {
    if (!atomic_load(&is_low) || !atomic_exchange(&is_low, 0)) return;
    atomic_fetch_add(&raised[cause], 1);
    if (cause == BY_THE_NEXT_HOUR) atomic_store(&was_short, 1);
    lift_both(cause == BY_A_LOCK ? THREAD_PRIORITY_HIGHEST : THREAD_PRIORITY_NORMAL);
}
// One of ours that waits for another one of ours keeps nobody of the game waiting.
void core_side_rises(u32 cause) { if (cause != BY_A_LOCK || (core_side == NO_SIDE && !core_is_ours)) rises(cause); }
// Where others leave no processor idle, whoever gives way isn't done with an hour before the next one ends, and that one can be read late. So nobody gives way for 1,024 hours behind a late one whose hour before gave way. Behind four in a row that
// weren't told in time nobody does for sixteen, and twice as many each time that it happens again soon.
// (On the four threads of a computer that is three quarters busy one hour in six isn't told in time, none is late, and giving way wins all the same.)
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
// Both, for a lock can have raised the writer above the game in the hour before.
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
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    if (atomic_load(&is_low) && !atomic_load(&is_over)) return;
    lift(GetCurrentThread());
    lift(core_spool());
}
void core_side_gives_way(void) {
    atomic_store(&lowering, 1);
    if (atomic_load(&is_over)) stand_beside(); else give_way();
    atomic_store(&lowering, 0);
}
void core_side_looks(void) {
    if (!atomic_load(&is_low)) lift_both(THREAD_PRIORITY_NORMAL);
    else if (GetTickCount64() - atomic_load(&low_since) > SOON_MS) core_side_rises(BY_TIME);
}
void core_side_ends(void) {
    core_side_rises(BY_THE_END);
    atomic_store(&is_over, 1);
    // A reader that asked before and is lowering itself now gets no processor on a full computer until it is lifted. One that has fallen never says that it is done.
    for (u32 goes_on = 1; goes_on;) {
        goes_on = atomic_load(&lifting) || (atomic_load(&lowering) && !core_is_gone());
        lift(core_reader());
        lift(core_spool());
        if (goes_on) Sleep(1);
    }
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
