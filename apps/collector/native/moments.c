#include "ledger.h"

enum { BY_TELLING, BY_WAKING, BY_WRITERS, BY_READING, BY_RETURN, CAUSES, HOURS = 24 };
typedef struct Moments {
    u64 readings, all[PARTS], longest[PARTS], worst[PARTS];
    i64 worst_hour;
    u64 stacks[STACKS], worlds, of_worlds[PARTS], gaps_all, waited[CAUSES], gaps[LENGTHS], waits[LENGTHS], waits_at[HOURS], waited_at[HOURS];
} Moments;
static _Atomic(u64) readings, all[PARTS], longest[PARTS], worst[PARTS], asked_at;
static _Atomic(u64) worlds, of_worlds[PARTS], over_at, gaps_all, gaps[LENGTHS], waits[LENGTHS], waited[CAUSES];
enum { BEFORE_TOLD, GATE_SHUT, ALL_OUT, HOUR_READ, STAMPS };
static _Atomic(u64) stamps[STAMPS], told_at;
static _Atomic(u64) waits_at[HOURS], waited_at[HOURS];
static _Atomic(i64) worst_hour = NO_HOUR, read_hour = NO_HOUR;
static _Atomic(u64) stacks[STACKS];
static u64 at[PARTS + 1], longest_shut, told_before;
static u32 come;
static i64 hour;
static int is_world;

static u64 now(void) { LARGE_INTEGER t; QueryPerformanceCounter(&t); return (u64)t.QuadPart; }
static u32 length_of(u64 ticks) {
    enum { IN_A_SECOND = 2000 };
    static _Atomic(u64) step;
    if (!atomic_load(&step)) { LARGE_INTEGER second; QueryPerformanceFrequency(&second); atomic_store(&step, (u64)second.QuadPart / IN_A_SECOND); }
    u64 length = ticks / atomic_load(&step);
    return length < LENGTHS ? (u32)length : LENGTHS - 1;
}
void core_moment_asked(void) {
    u64 nobody = 0, then = now();
    atomic_compare_exchange_strong(&asked_at, &nobody, then);
    atomic_store(&over_at, then);
    core_word_hour_over();
}
static void game_comes(u64 then) {
    u64 since = atomic_exchange(&over_at, 0), gap = then > since ? then - since : 0;
    if (!since) return;
    atomic_fetch_add(&gaps_all, gap);
    atomic_fetch_add(&gaps[length_of(gap)], 1);
}
void core_moment_comes(void) { if (atomic_load_explicit(&over_at, memory_order_relaxed)) game_comes(now()); }
void core_moment_waits(u64 since) { if (atomic_load(&over_at)) game_comes(since); }
void core_moment_told(void) { atomic_store(&told_at, now()); }
static u64 until(u64 *from, u64 to, u64 end) {
    if (to > end) to = end;
    if (to <= *from) return 0;
    u64 took = to - *from;
    *from = to;
    return took;
}
void core_moment_waited(u64 since, u64 end) {
    u64 read = atomic_load(&stamps[HOUR_READ]), told = atomic_load(&told_at);
    int is_behind = since >= read;
    i64 at_hour = atomic_load(&read_hour);
    if (at_hour >= 0) { atomic_fetch_add(&waits_at[at_hour % HOURS], 1); atomic_fetch_add(&waited_at[at_hour % HOURS], end - since); }
    atomic_fetch_add(&waits[length_of(end - since)], 1);
    atomic_fetch_add(&waited[BY_TELLING], until(&since, atomic_load(&stamps[BEFORE_TOLD]), end));
    atomic_fetch_add(&waited[BY_WAKING], until(&since, atomic_load(&stamps[GATE_SHUT]), end));
    atomic_fetch_add(&waited[BY_WRITERS], until(&since, atomic_load(&stamps[ALL_OUT]), end));
    atomic_fetch_add(&waited[BY_READING], until(&since, read, end));
    if (is_behind) atomic_fetch_add(&waited[BY_TELLING], until(&since, told, end));
    atomic_fetch_add(&waited[BY_RETURN], end - since);
}
void core_moment_shut(void) {
    at[IS_SHUT] = now();
    told_before = atomic_load(&told_at);
    u64 asked = atomic_exchange(&asked_at, 0);
    at[IS_ASKED] = asked && asked < at[IS_SHUT] ? asked : at[IS_SHUT];
    come = IS_SHUT;
}
void core_moment(u32 moment) {
    if (come < IS_SHUT || moment <= come) return;
    for (u64 then = now(); come < moment;) at[++come] = then;
}
void core_moment_looks(void) { core_moment(READER_LOOKS); }
void core_moment_of(i64 number, int is_first_of_world) { hour = number; atomic_store(&read_hour, number); is_world = is_first_of_world; }
void core_moment_read(void) {
    core_moment(IS_READ);
    if (come != IS_READ) return;
    come = IS_ASKED;
    atomic_store(&stamps[BEFORE_TOLD], told_before);
    atomic_store(&stamps[GATE_SHUT], at[IS_SHUT]);
    atomic_store(&stamps[ALL_OUT], at[WRITERS_ARE_OUT]);
    atomic_store(&stamps[HOUR_READ], at[IS_READ]);
    atomic_fetch_add(&readings, 1);
    atomic_fetch_add(&worlds, (u64)is_world);
    for (u32 i = 0; i < PARTS; i++) {
        u64 took = at[i + 1] - at[i];
        atomic_fetch_add(&all[i], took);
        if (is_world) atomic_fetch_add(&of_worlds[i], took);
        if (took > atomic_load(&longest[i])) atomic_store(&longest[i], took);
    }
    if (is_world || at[IS_READ] - at[IS_SHUT] <= longest_shut) return;
    longest_shut = at[IS_READ] - at[IS_SHUT];
    for (u32 i = 0; i < PARTS; i++) atomic_store(&worst[i], at[i + 1] - at[i]);
    atomic_store(&worst_hour, hour);
}
#ifdef _WIN32
void core_stack_seen(u32 whose) {
    ULONG_PTR low, high;
    MEMORY_BASIC_INFORMATION part;
    GetCurrentThreadStackLimits(&low, &high);
    for (u64 from = low; from < high && VirtualQuery((void *)from, &part, sizeof part); from = (u64)part.BaseAddress + part.RegionSize) {
        if (part.State != MEM_COMMIT || part.Protect & PAGE_GUARD) continue;
        u64 used = high - from, most = atomic_load(&stacks[whose]);
        while (used > most && !atomic_compare_exchange_weak(&stacks[whose], &most, used)) {}
        return;
    }
}
u64 core_stack_left(void) {
    ULONG_PTR low, high;
    GetCurrentThreadStackLimits(&low, &high);
    return (u64)&low - low;
}
#endif
void core_moments_report(Moments *out) {
    *out = (Moments){.readings = atomic_load(&readings), .worst_hour = atomic_load(&worst_hour), .worlds = atomic_load(&worlds), .gaps_all = atomic_load(&gaps_all)};
    for (u32 i = 0; i < PARTS; i++) { out->all[i] = atomic_load(&all[i]); out->longest[i] = atomic_load(&longest[i]); out->worst[i] = atomic_load(&worst[i]); out->of_worlds[i] = atomic_load(&of_worlds[i]); }
    for (u32 i = 0; i < CAUSES; i++) out->waited[i] = atomic_load(&waited[i]);
    for (u32 i = 0; i < LENGTHS; i++) { out->gaps[i] = atomic_load(&gaps[i]); out->waits[i] = atomic_load(&waits[i]); }
    for (u32 i = 0; i < HOURS; i++) { out->waits_at[i] = atomic_load(&waits_at[i]); out->waited_at[i] = atomic_load(&waited_at[i]); }
    for (u32 i = 0; i < STACKS; i++) out->stacks[i] = atomic_load(&stacks[i]);
}
