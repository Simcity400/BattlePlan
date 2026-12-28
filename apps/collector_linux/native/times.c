#include "linux.h"

#define core_times core_times_ever
#include "../../collector/native/times.c"
#undef core_times

static Times earlier[FAMILIES];
void core_times_anew(void) {
    for (u32 i = 0; i < STEPS; i++) atomic_store(&spread[i], 0);
    atomic_store(&longest_hour, NO_HOUR);
    for (u32 family = 0; family < FAMILIES; family++) {
        core_times_ever(family, &earlier[family]);
        for (Thread *t = atomic_load(&core_threads); t; t = t->next) atomic_store(&t->timed[family].longest, 0);
    }
}
static u64 since(u64 all, u64 before) { return all > before ? all - before : 0; }
u32 core_times(u32 family, Times *out) {
    const Times *e = &earlier[family];
    u32 is_known = core_times_ever(family, out);
    *out = (Times){since(out->waited, e->waited), since(out->sampled, e->sampled), since(out->ours, e->ours), since(out->net, e->net), since(out->original, e->original), out->longest};
    return is_known;
}
