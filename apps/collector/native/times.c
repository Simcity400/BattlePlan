#include "core.h"

typedef struct Clock { u64 ticks, counter; } Clock;
static Clock begin;
static u64 of_reading, of_original;

static Clock clock_now(void) {
    LARGE_INTEGER t;
    QueryPerformanceCounter(&t);
    return (Clock){core_ticks(), (u64)t.QuadPart};
}
void core_times_start(void) {
    enum { TRIES = 512 };
    u64 alone = UINT64_MAX, both = UINT64_MAX;
    for (u32 i = 0; i < TRIES; i++) {
        u64 a = core_ticks(), b = core_ticks(), c = core_ticks(), d = core_ticks();
        if (b - a < alone) alone = b - a;
        if (d - a - (c - b) < both) both = d - a - (c - b);
    }
    of_reading = alone;
    of_original = both > alone ? both - alone : 0;
    begin = clock_now();
}

enum { STEPS = 16 };
static _Atomic(u32) spread[STEPS];
static _Atomic(i64) longest_hour = NO_HOUR;
static void note_hour(i64 hour, u64 ticks, int is_longest) {
    enum { FIRST_BIT = 11 };
    unsigned long bit = 0;
    _BitScanReverse64(&bit, ticks | 1);
    u32 step = bit < FIRST_BIT ? 0 : bit - FIRST_BIT + 1;
    atomic_fetch_add_explicit(&spread[step < STEPS ? step : STEPS - 1], 1, memory_order_relaxed);
    if (is_longest) atomic_store_explicit(&longest_hour, hour, memory_order_relaxed);
}

// The timed calls of each hook, and what they took of ours without the clock: a family says that something is dear, and this says what.
typedef struct OfHook { _Atomic(u64) calls, ours; } OfHook;
static OfHook of_hook[HOOKS];
static void add(_Atomic(u64) *sum, u64 more) { atomic_store_explicit(sum, atomic_load_explicit(sum, memory_order_relaxed) + more, memory_order_relaxed); }
void core_timed(const Call *call, u32 family) {
    u64 now = core_ticks(), all = now > call->begun ? now - call->begun : 0;
    u64 original = call->original < all ? call->original : all, ours = all - original;
    u64 clock = of_reading + (call->original ? of_original : 0);
    Timed *timed = &call->thread->timed[family];
    add(&timed->calls, 1);
    add(&timed->ours, ours);
    add(&timed->original, original);
    add(&timed->clock, clock < ours ? clock : ours);
    atomic_fetch_add_explicit(&of_hook[call->hook].calls, 1, memory_order_relaxed);
    atomic_fetch_add_explicit(&of_hook[call->hook].ours, clock < ours ? ours - clock : 0, memory_order_relaxed);
    int is_longest = ours > atomic_load_explicit(&timed->longest, memory_order_relaxed);
    if (is_longest) atomic_store_explicit(&timed->longest, ours, memory_order_relaxed);
    if (family == FAMILY_hours) note_hour(call->row, ours, is_longest);
}

f64 core_tick_ns(void) {
    LARGE_INTEGER second;
    Clock now = clock_now();
    QueryPerformanceFrequency(&second);
    if (!begin.counter || now.counter - begin.counter < (u64)second.QuadPart / 100 || now.ticks <= begin.ticks) return 0;
    return (f64)(now.counter - begin.counter) / (f64)second.QuadPart * 1e9 / (f64)(now.ticks - begin.ticks);
}

typedef struct HourReport { i64 longest_hour; u64 first_step_ns; u32 spread[STEPS]; } HourReport;
void core_hour_report(HourReport *out) {
    out->longest_hour = atomic_load(&longest_hour);
    out->first_step_ns = (u64)(2048 * core_tick_ns());
    for (u32 i = 0; i < STEPS; i++) out->spread[i] = atomic_load(&spread[i]);
}

u64 core_hook_times(u32 hook, u64 *ns) {
    u64 calls = atomic_load(&of_hook[hook].calls);
    *ns = calls ? (u64)((f64)atomic_load(&of_hook[hook].ours) * core_tick_ns()) : 0;
    return calls;
}
typedef struct Times { u64 waited, sampled, ours, net, original, longest; } Times;
u32 core_times(u32 family, Times *out) {
    f64 ours = 0, clock = 0, original = 0;
    u64 longest = 0;
    *out = (Times){0};
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        const Timed *timed = &t->timed[family];
        u64 sampled = atomic_load(&timed->calls);
        out->waited += atomic_load(&t->passed[family].waited);
        out->sampled += sampled;
        if (!sampled) continue;
        f64 each = (f64)atomic_load(&t->passed[family].entered) / (f64)sampled;
        ours += (f64)atomic_load(&timed->ours) * each;
        clock += (f64)atomic_load(&timed->clock) * each;
        original += (f64)atomic_load(&timed->original) * each;
        if (atomic_load(&timed->longest) > longest) longest = atomic_load(&timed->longest);
    }
    f64 tick = core_tick_ns();
    if (tick == 0) return 0;
    out->ours = (u64)(ours * tick);
    out->net = (u64)((ours - clock) * tick);
    out->original = (u64)(original * tick);
    out->longest = (u64)((f64)longest * tick);
    return 1;
}
