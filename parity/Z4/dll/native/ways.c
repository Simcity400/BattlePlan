#include "ledger.h"
#include "beside.h"
#include <stdlib.h>

// The recorder records every hour as it ships. What goes by turns, from one hour's end to the next, is only how our threads stand beside the game (turns.py says what each kind is).
enum { AS_BEFORE = 1, FIRST_WAY = 8 + SIDE_WAYS };
enum { FREE = FIRST_WAY, LOW, LOW_OFF, ALONE, MORE, MORE_LOW, CACHES, KINDS };
enum { WARM = 48, MOST_PLAYED = 32, MORE_MS = 10, OURS_MB = 32, LINE = 64 };
typedef struct Turned { u64 hour, kind, cycles, ticks, behind, side; } Turned;
static SRWLOCK lock = SRWLOCK_INIT;
static Turned *turned;
static size_t count, room;
static u32 played[MOST_PLAYED] = {AS_BEFORE, AS_BEFORE, FREE, LOW, LOW_OFF, ALONE, MORE, MORE_LOW, CACHES}, plays = 9, order[MOST_PLAYED], left, more_ms = MORE_MS, hours;
static _Atomic(u32) kind_now = AS_BEFORE, work, is_over;
static _Atomic(u64) moved_at, more_ran;
static u64 begun_tsc, begun_ticks;
static HANDLE extra;
static volatile u64 sink;

static u64 ticks(void) { LARGE_INTEGER t; QueryPerformanceCounter(&t); return (u64)t.QuadPart; }
static u32 way(void) { return atomic_load_explicit(&kind_now, memory_order_relaxed); }
int core_way_is_free(void) { return way() == FREE || way() == LOW; }
int core_way_is_low(void) { return way() == LOW || way() == LOW_OFF; }
int core_way_is_alone(void) { return way() == ALONE; }

static void read_wishes(void) {
    char text[256];
    DWORD length = GetEnvironmentVariableA("BATTLEPLAN_TURNS", text, sizeof text);
    if (length && length < sizeof text) {
        plays = 0;
        for (char *at = text, *end; *at && plays < MOST_PLAYED; at = *end ? end + 1 : end) {
            u32 kind = (u32)strtoul(at, &end, 10);
            if (end == at) break;
            if (kind == AS_BEFORE || (kind >= FIRST_WAY && kind < KINDS)) played[plays++] = kind;
        }
        if (!plays) played[plays++] = AS_BEFORE;
    }
    length = GetEnvironmentVariableA("BATTLEPLAN_TURN_MS", text, sizeof text);
    if (length && length < sizeof text && strtoul(text, NULL, 10)) more_ms = (u32)strtoul(text, NULL, 10);
}
static u32 next_kind(void) {
    static u64 chance = 0x2545F4914F6CDD1Du;
    if (!left) for (u32 i = 0; i < plays; i++) order[left++] = played[i];
    chance ^= chance << 13; chance ^= chance >> 7; chance ^= chance << 17;
    u32 at = (u32)(chance % left), kind = order[at];
    order[at] = order[--left];
    return kind;
}
static u64 ran(HANDLE thread) { u64 cycles = 0; return thread && QueryThreadCycleTime(thread, &cycles) ? cycles : 0; }

static DWORD WINAPI works_more(void *unused) {
    enum { WORDS = OURS_MB * 1024 * 1024 / sizeof(u64) };
    u64 *ours = VirtualAlloc(NULL, WORDS * sizeof *ours, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE), sum = 0, per_ms = 0;
    (void)unused;
    for (size_t i = 0; ours && i < WORDS; i++) ours[i] = i;
    for (u64 from = ticks(), tsc = __rdtsc(), second; !per_ms;) {
        QueryPerformanceFrequency((LARGE_INTEGER *)&second);
        if (ticks() - from > second / 50) per_ms = (__rdtsc() - tsc) / 20;
    }
    for (;;) {
        u32 nothing = 0, kind = atomic_exchange(&work, 0);
        if (atomic_load(&is_over)) break;
        if (!kind) { WaitOnAddress(&work, &nothing, sizeof nothing, INFINITE); continue; }
        SetThreadPriority(GetCurrentThread(), kind == MORE_LOW ? THREAD_PRIORITY_LOWEST : THREAD_PRIORITY_NORMAL);
        u64 since = ran(GetCurrentThread());
        if (kind == CACHES) for (size_t i = 0; ours && i < WORDS; i += LINE / sizeof *ours) sum += ours[i];
        // Dropped when the next hour's turn is another one, so that no turn burdens the one behind it.
        else for (u64 i = 0; ran(GetCurrentThread()) - since < per_ms * more_ms && way() == kind;) for (u32 k = 0; k < 4096; k++, i++) sum += i * sum + 1;
        sink = sum;
        atomic_fetch_add(&more_ran, ran(GetCurrentThread()) - since);
    }
    if (ours) VirtualFree(ours, 0, MEM_RELEASE);
    return 0;
}
// The gate has just opened, on the reader's thread.
void core_way_opened(void) {
    u32 kind = way();
    if (extra && (kind == MORE || kind == MORE_LOW || kind == CACHES)) { atomic_store(&work, kind); WakeByAddressSingle(&work); }
}
void core_turns_end(void) {
    if (!extra) return;
    atomic_store(&is_over, 1);
    atomic_store(&work, AS_BEFORE);
    WakeByAddressSingle(&work);
    WaitForSingleObject(extra, INFINITE);
    core_let_go(extra);
    extra = NULL;
}
void core_turn_hour_ends(i64 hour) {
    enum { SHIFT = 10, USED_AT = 34 };
    static const u64 WHOLE = 1000ull << 24;
    static DWORD thread;
    static u64 cycles, at, ours;
    u64 core_readers_ran(void), now_cycles, now_at = ticks(), now_ours = core_readers_ran() * 1000 + ran(core_spool()) + atomic_load(&more_ran);
    atomic_store(&moved_at, now_at);
    if (!QueryThreadCycleTime(GetCurrentThread(), &now_cycles)) return;
    if (!hours++) { read_wishes(); extra = core_thread(works_more); }
    AcquireSRWLockExclusive(&lock);
    if (count == room) {
        size_t larger = room ? 2 * room : 4096;
        Turned *all = realloc(turned, larger * sizeof *turned);
        if (all) { turned = all; room = larger; }
    }
    if (!begun_tsc) { begun_tsc = __rdtsc(); begun_ticks = now_at; }
    if (thread == GetCurrentThreadId() && hours > WARM + 1 && count < room)
        turned[count++] = (Turned){(u64)hour, way(), now_cycles - cycles, now_at - at, 0, (now_ours - ours) >> SHIFT << USED_AT | WHOLE};
    if (hours > WARM) atomic_store(&kind_now, next_kind());
    thread = GetCurrentThreadId();
    cycles = now_cycles;
    at = now_at;
    ours = now_ours;
    ReleaseSRWLockExclusive(&lock);
}
u64 core_turns(u64 *out, size_t most) {
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    // The list is long and the status is written every second: it is told when the game stands still.
    if (ticks() - atomic_load(&moved_at) < (u64)second.QuadPart) return 0;
    AcquireSRWLockExclusive(&lock);
    u64 head[] = {(u64)second.QuadPart, __rdtsc() - begun_tsc, ticks() - begun_ticks, 0};
    size_t whole = ARRAYSIZE(head) + count * (sizeof *turned / sizeof(u64));
    if (most >= whole) { memcpy(out, head, sizeof head); memcpy(out + ARRAYSIZE(head), turned, count * sizeof *turned); }
    ReleaseSRWLockExclusive(&lock);
    return whole;
}
