#include "core.h"
#include <stdlib.h>

enum { READS, NOTHING, LINES, BESIDE, DEAF, KINDS };
enum { READ_FIRST = 48, NOTED = 40, ROOM = 1u << 22, BESIDE_MS = 20, DAY = 24 };
int32_t sys_read_64(u64 address, u64 *to);

typedef struct Turned { u64 hour, kind, cycles, ticks, behind; } Turned;
static SRWLOCK lock = SRWLOCK_INIT;
static Turned *turned;
static size_t count, room;
static _Atomic(u32) kind_now, notes;
_Atomic(u32) core_deaf;
static _Atomic(u64) *noted, behind_now;
static u64 *lines, line_count, begun_tsc, begun_ticks, hours_read;
static u32 order[KINDS - 1], left;
static volatile u64 sink;

static u64 ticks(void) { LARGE_INTEGER t; QueryPerformanceCounter(&t); return (u64)t.QuadPart; }

void engine_note_lines(u64 address, u64 length) {
    if (!atomic_load_explicit(&notes, memory_order_acquire) || !length) return;
    for (u64 line = address >> 6; line <= (address + length - 1) >> 6; line++) {
        for (u64 at = line * 0x9E3779B97F4A7C15u >> 42;; at = (at + 1) % ROOM) {
            u64 there = 0;
            if (atomic_compare_exchange_strong(&noted[at], &there, line) || there == line) break;
        }
    }
}
static int by_address(const void *a, const void *b) { u64 x = *(const u64 *)a, y = *(const u64 *)b; return (x > y) - (x < y); }
void core_turn_noted(void) {
    if (!atomic_exchange(&notes, 0)) return;
    for (u64 at = 0; at < ROOM; at++) if (atomic_load(&noted[at])) ((u64 *)noted)[line_count++] = atomic_load(&noted[at]) << 6;
    lines = (u64 *)noted;
    qsort(lines, line_count, sizeof *lines, by_address);
}

static u32 next_kind(void) {
    static u64 chance = 0x2545F4914F6CDD1Du;
    if (!left) for (u32 i = 0; i < KINDS - 1; i++) order[left++] = i + 1;
    chance ^= chance << 13; chance ^= chance >> 7; chance ^= chance << 17;
    u32 at = (u32)(chance % left), kind = order[at];
    order[at] = order[--left];
    return kind;
}
u32 core_turn(i64 hour) {
    if (hour == NO_HOUR) return READS;
    if (hours_read < READ_FIRST || !lines) {
        i64 of_day = hour % DAY;
        if (++hours_read >= NOTED && !lines && of_day > 1 && of_day < DAY - 1 && (noted || (noted = calloc(ROOM, sizeof *noted)))) atomic_store(&notes, 1);
        return READS;
    }
    u32 kind = next_kind();
    u64 since = ticks(), sum = 0, word;
    if (kind == LINES) for (u64 i = 0; i < line_count; i++) if (sys_read_64(lines[i], &word)) sum += word;
    sink = sum;
    atomic_store(&core_deaf, kind == DEAF);
    atomic_store(&behind_now, ticks() - since);
    atomic_store(&kind_now, kind);
    return kind;
}
void core_turn_beside(u32 kind) {
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    if (kind != BESIDE) return;
    u64 since = ticks(), sum = 0;
    for (u64 i = 0; ticks() - since < (u64)second.QuadPart / 1000 * BESIDE_MS; i++) sum += i * sum + 1;
    sink = sum;
}
void core_turn_hour_ends(i64 hour) {
    static DWORD thread;
    static u64 cycles, at;
    u64 now_cycles, now_at = ticks();
    if (!QueryThreadCycleTime(GetCurrentThread(), &now_cycles)) return;
    AcquireSRWLockExclusive(&lock);
    if (count == room) {
        size_t more = room ? 2 * room : 4096;
        Turned *larger = realloc(turned, more * sizeof *turned);
        if (larger) { turned = larger; room = more; }
    }
    if (!begun_tsc) { begun_tsc = __rdtsc(); begun_ticks = now_at; }
    if (thread == GetCurrentThreadId() && atomic_load(&kind_now) && count < room)
        turned[count++] = (Turned){(u64)hour, atomic_load(&kind_now), now_cycles - cycles, now_at - at, atomic_load(&behind_now)};
    thread = GetCurrentThreadId();
    cycles = now_cycles;
    at = now_at;
    ReleaseSRWLockExclusive(&lock);
}
u64 core_turns(u64 *out, size_t most) {
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    AcquireSRWLockExclusive(&lock);
    u64 head[] = {(u64)second.QuadPart, __rdtsc() - begun_tsc, ticks() - begun_ticks, line_count};
    size_t whole = ARRAYSIZE(head) + count * (sizeof *turned / sizeof(u64));
    if (most >= whole) { memcpy(out, head, sizeof head); memcpy(out + ARRAYSIZE(head), turned, count * sizeof *turned); }
    ReleaseSRWLockExclusive(&lock);
    return whole;
}
