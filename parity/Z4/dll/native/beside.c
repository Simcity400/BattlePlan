#include "beside.h"
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <windows.h>

size_t ZSTD_compress(void *to, size_t room, const void *from, size_t size, int level);
size_t ZSTD_compressBound(size_t size);
unsigned ZSTD_isError(size_t code);

// A round: some hundred kept rows are compared with what was read, in an order that jumps, as rows are found by their keys. What differs goes into fresh memory and is kept; every third round packs what lies around it. That is what the
// sampler has seen of the telling (a quarter of it in fresh memory) and of the recorder's writer, 50 microseconds or so at a time.
enum { ROW = 256, AT_A_TIME = 192, CHANGES_ONE_IN = 24, PACKS_EVERY = 3, PACKED = 8 << 10, LEVEL = 6, FRESH = 96 << 10, TRIED = 600 };
enum { SLICES = 20 };
enum { ANYWHERE, AWAY, ONE };
enum { BLOCK, IN_SLICES, IN_GAP, YIELDS };
static const struct { int priority; uint8_t eco, place, shape, rises; } ways[SIDE_WAYS] = {
    [SIDE_NORMAL] = {THREAD_PRIORITY_NORMAL, 0, AWAY, BLOCK, 0},
    [SIDE_FREE] = {THREAD_PRIORITY_NORMAL, 0, ANYWHERE, BLOCK, 0},
    [SIDE_LOWEST] = {THREAD_PRIORITY_LOWEST, 0, AWAY, BLOCK, 0},
    [SIDE_LOWEST_FREE] = {THREAD_PRIORITY_LOWEST, 0, ANYWHERE, BLOCK, 0},
    [SIDE_IDLE] = {THREAD_PRIORITY_IDLE, 0, AWAY, BLOCK, 0},
    [SIDE_IDLE_FREE] = {THREAD_PRIORITY_IDLE, 0, ANYWHERE, BLOCK, 0},
    [SIDE_LATE] = {THREAD_PRIORITY_LOWEST, 0, AWAY, BLOCK, 1},
    [SIDE_ECO] = {THREAD_PRIORITY_NORMAL, 1, AWAY, BLOCK, 0},
    [SIDE_LOWEST_ECO] = {THREAD_PRIORITY_LOWEST, 1, AWAY, BLOCK, 0},
    [SIDE_ONE] = {THREAD_PRIORITY_NORMAL, 0, ONE, BLOCK, 0},
    [SIDE_LOWEST_ONE] = {THREAD_PRIORITY_LOWEST, 0, ONE, BLOCK, 0},
    [SIDE_SLICES] = {THREAD_PRIORITY_NORMAL, 0, AWAY, IN_SLICES, 0},
    [SIDE_GAP] = {THREAD_PRIORITY_NORMAL, 0, AWAY, IN_GAP, 0},
    [SIDE_YIELD] = {THREAD_PRIORITY_NORMAL, 0, AWAY, YIELDS, 0},
};

static HANDLE thread, alarm;
static uint8_t *kept, *seen, *packed;
static uint32_t *order;
static uint64_t rows, next, changed, whole, wanted_ms;
static _Atomic(uint32_t) job, way_now, batch_begun, is_ready, is_closed;
static _Atomic(uint64_t) done, cycles_used, over_at, pause;
static uint32_t jobs, why_not;
static uint64_t begun_at;
static volatile uint64_t sink;

static uint64_t ticks(void) { LARGE_INTEGER t; QueryPerformanceCounter(&t); return (uint64_t)t.QuadPart; }
static uint64_t own_cycles(void) { ULONG64 now = 0; QueryThreadCycleTime(GetCurrentThread(), &now); return now; }

static void do_round(void) {
    uint8_t *fresh = malloc(FRESH);
    uint64_t used = 0, at = 0;
    for (uint32_t i = 0; i < AT_A_TIME; i++, next = next + 1 < rows ? next + 1 : 0) {
        at = (uint64_t)order[next] * ROW;
        if (!(++changed % CHANGES_ONE_IN)) ++*(uint32_t *)(seen + at + changed / CHANGES_ONE_IN % (ROW / 4) * 4);
        if (!memcmp(kept + at, seen + at, ROW)) continue;
        for (uint32_t cell = 0; cell < ROW; cell += 4) sink += *(uint32_t *)(kept + at + cell) != *(uint32_t *)(seen + at + cell);
        memcpy(kept + at, seen + at, ROW);
        if (fresh && used + ROW <= FRESH) { memcpy(fresh + used, seen + at, ROW); used += ROW; }
    }
    if (!(next / AT_A_TIME % PACKS_EVERY)) {
        uint64_t all = rows * ROW, size = all < PACKED ? all : PACKED, from = at + size <= all ? at : 0;
        sink += ZSTD_compress(packed, ZSTD_compressBound(PACKED), kept + from, size, LEVEL);
    }
    free(fresh);
}

static int goes_on(uint32_t own) { return atomic_load(&job) == own; }
static void rest_between(uint32_t own) {
    LARGE_INTEGER then = {.QuadPart = -(LONGLONG)atomic_load(&pause)};
    if (goes_on(own) && then.QuadPart && SetWaitableTimer(alarm, &then, 0, NULL, NULL, FALSE)) WaitForSingleObject(alarm, 100);
}
static void do_job(uint32_t own) {
    uint32_t shape = ways[atomic_load(&way_now)].shape;
    uint64_t begun = own_cycles(), slice = whole / SLICES + 1;
    for (uint64_t i = 1; i <= whole && goes_on(own); i++) {
        if (shape == IN_GAP && atomic_load(&batch_begun)) return;
        do_round();
        uint64_t used = own_cycles() - begun;
        if (!goes_on(own)) return;
        atomic_store(&cycles_used, used);
        atomic_store(&done, i);
        if (shape == YIELDS) SwitchToThread();
        if (shape == IN_SLICES && i % slice == 0) rest_between(own);
    }
    if (goes_on(own)) atomic_store(&over_at, ticks());
}
static void learn_the_measure(void) {
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    uint64_t since = ticks(), tsc = __rdtsc();
    for (uint32_t i = 0; i < TRIED; i++) do_round();
    uint64_t begun = own_cycles();
    for (uint32_t i = 0; i < TRIED; i++) do_round();
    uint64_t each = (own_cycles() - begun) / TRIED + 1, a_second = (uint64_t)((double)(__rdtsc() - tsc) / (double)(ticks() - since) * (double)second.QuadPart);
    whole = a_second / 1000 * wanted_ms / each + 1;
}
static DWORD WINAPI run(void *unused) {
    (void)unused;
    learn_the_measure();
    atomic_store(&is_ready, 1);
    for (uint32_t last = 0, now; !atomic_load(&is_closed);) {
        now = atomic_load(&job);
        if (!now || now == last) { WaitOnAddress(&job, &now, sizeof now, INFINITE); continue; }
        last = now;
        do_job(now);
    }
    return 0;
}
static void shuffle(void) {
    uint64_t chance = 0x9E3779B97F4A7C15u;
    for (uint64_t i = 0; i < rows; i++) order[i] = (uint32_t)i;
    for (uint64_t i = rows - 1; i; i--) {
        chance ^= chance << 13; chance ^= chance >> 7; chance ^= chance << 17;
        uint64_t j = chance % (i + 1);
        uint32_t held = order[i]; order[i] = order[j]; order[j] = held;
    }
}
int side_open(const uint8_t *given, uint64_t bytes, uint32_t ms) {
    enum { SHARP = 2 };
    rows = bytes / ROW;
    wanted_ms = ms;
    if (thread || !rows) return thread != NULL;
    kept = malloc(rows * ROW);
    seen = malloc(rows * ROW);
    order = malloc(rows * sizeof *order);
    packed = malloc(ZSTD_compressBound(PACKED));
    alarm = CreateWaitableTimerExW(NULL, NULL, SHARP, TIMER_ALL_ACCESS);
    if (!kept || !seen || !order || !packed || !alarm) return 0;
    memcpy(kept, given, rows * ROW);
    memcpy(seen, given, rows * ROW);
    shuffle();
    thread = CreateThread(NULL, 0, run, NULL, 0, NULL);
    return thread != NULL;
}
int side_ready(void) { return (int)atomic_load(&is_ready); }

typedef struct Places { DWORD_PTR away, one; } Places;
// The processors that the process has, by their cores. `one` has a sibling, which it leaves to the game; both lie on another core than the game's thread. 0: there is no such processor.
static Places places_beside(uint32_t game) {
    static __declspec(align(8)) uint8_t bytes[64 << 10];
    static struct { uint8_t core; } of[64];
    static ULONG length;
    Places found = {0};
    DWORD_PTR ours = 0, all = 0, cores[256] = {0};
    if (!length) {
        if (GetActiveProcessorGroupCount() != 1 || !GetSystemCpuSetInformation((SYSTEM_CPU_SET_INFORMATION *)bytes, sizeof bytes, &length, NULL, 0)) return found;
        for (ULONG at = 0; at < length;) {
            const SYSTEM_CPU_SET_INFORMATION *set = (const void *)(bytes + at);
            if (!set->Size) break;
            if (set->Type == CpuSetInformation && set->CpuSet.LogicalProcessorIndex < 64) of[set->CpuSet.LogicalProcessorIndex].core = set->CpuSet.CoreIndex;
            at += set->Size;
        }
    }
    if (!GetProcessAffinityMask(GetCurrentProcess(), &ours, &all)) return found;
    for (uint32_t i = 0; i < 64; i++) if (ours >> i & 1) cores[of[i].core] |= (DWORD_PTR)1 << i;
    for (uint32_t i = 0; i < 64; i++) {
        DWORD_PTR own = (DWORD_PTR)1 << i;
        if (!(ours & own) || (game < 64 && of[i].core == of[game].core)) continue;
        found.away |= own;
        if (cores[of[i].core] != own) found.one = own;
    }
    return found;
}
static int place(uint32_t where, uint32_t game) {
    DWORD_PTR ours = 0, all = 0;
    Places beside = places_beside(game);
    if (!GetProcessAffinityMask(GetCurrentProcess(), &ours, &all)) return 0;
    if (where == ONE && !beside.one) return 0;
    DWORD_PTR wanted = where == ONE ? beside.one : where == AWAY && beside.away ? beside.away : ours;
    return SetThreadAffinityMask(thread, wanted) != 0;
}
static int save_power(int is_on) {
    THREAD_POWER_THROTTLING_STATE state = {THREAD_POWER_THROTTLING_CURRENT_VERSION, THREAD_POWER_THROTTLING_EXECUTION_SPEED, is_on ? THREAD_POWER_THROTTLING_EXECUTION_SPEED : 0};
    return SetThreadInformation(thread, ThreadPowerThrottling, &state, sizeof state);
}
void side_begin(uint32_t way, uint32_t away, uint64_t hour) {
    LARGE_INTEGER second;
    enum { UNITS = 10000000 };
    QueryPerformanceFrequency(&second);
    atomic_store(&done, 0);
    atomic_store(&cycles_used, 0);
    atomic_store(&over_at, 0);
    atomic_store(&batch_begun, 0);
    atomic_store(&way_now, way);
    uint64_t left = hour * 7 / 10, own = wanted_ms * (uint64_t)second.QuadPart / 1000;
    atomic_store(&pause, left > own ? (left - own) / SLICES * UNITS / (uint64_t)second.QuadPart : 0);
    why_not = 0;
    if (!place(ways[way].place, away)) why_not = 1;
    if (!save_power(ways[way].eco) && ways[way].eco) why_not = 2;
    if (!SetThreadPriority(thread, ways[way].priority) || GetThreadPriority(thread) != ways[way].priority) why_not = 3;
    begun_at = ticks();
    if (why_not) return;
    if (!++jobs) jobs = 1;
    atomic_store(&job, jobs);
    WakeByAddressSingle(&job);
}
void side_batch(void) { atomic_store(&batch_begun, 1); }
void side_update(void) { if (atomic_load(&job) && ways[atomic_load(&way_now)].rises && !atomic_load(&over_at)) SetThreadPriority(thread, THREAD_PRIORITY_NORMAL); }
void side_close(void) {
    enum { PATIENCE = 10000, NO_WAY = 0x80000000u };
    if (!thread) return;
    atomic_store(&is_closed, 1);
    atomic_store(&job, NO_WAY);
    SetThreadPriority(thread, THREAD_PRIORITY_NORMAL);
    WakeByAddressAll(&job);
    if (WaitForSingleObject(thread, PATIENCE) == WAIT_OBJECT_0) { CloseHandle(thread); CloseHandle(alarm); thread = NULL; }
}
void side_end(Side *out) {
    if (!atomic_exchange(&job, 0)) { *out = (Side){.why_not = why_not}; return; }
    uint64_t over = atomic_load(&over_at);
    *out = (Side){atomic_load(&cycles_used), whole ? atomic_load(&done) * 1000 / whole : 0, over > begun_at ? over - begun_at : 0, 0};
}
