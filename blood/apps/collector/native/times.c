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
}

f64 core_tick_ns(void) {
    LARGE_INTEGER second;
    Clock now = clock_now();
    QueryPerformanceFrequency(&second);
    if (!begin.counter || now.counter - begin.counter < (u64)second.QuadPart / 100 || now.ticks <= begin.ticks) return 0;
    return (f64)(now.counter - begin.counter) / (f64)second.QuadPart * 1e9 / (f64)(now.ticks - begin.ticks);
}

typedef struct Times { u64 waited, sampled, ours, net, original; } Times;
u32 core_times(u32 family, Times *out) {
    f64 ours = 0, clock = 0, original = 0;
    *out = (Times){0};
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        const Timed *timed = &t->timed[family];
        u64 sampled = atomic_load(&timed->calls);
        out->waited += atomic_load(&t->waited[family]);
        out->sampled += sampled;
        if (!sampled) continue;
        f64 each = (f64)atomic_load(&t->entered[family]) / (f64)sampled;
        ours += (f64)atomic_load(&timed->ours) * each;
        clock += (f64)atomic_load(&timed->clock) * each;
        original += (f64)atomic_load(&timed->original) * each;
    }
    f64 tick = core_tick_ns();
    if (tick == 0) return 0;
    out->ours = (u64)(ours * tick);
    out->net = (u64)((ours - clock) * tick);
    out->original = (u64)(original * tick);
    return 1;
}
