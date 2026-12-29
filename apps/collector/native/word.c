#include "ledger.h"

// Whether the game waits by itself, for the recorder: it writes only then. An hour is over, no batch is at work, and that has lasted for longer than the frame behind an hour takes at full speed. So the game stands paused, or its own clock isn't due
// yet. Never which speed is set: below the highest a busy computer is at its limit as well.
typedef struct Word { uint8_t mark[4]; u32 rests; u64 beat; } Word;
enum { A_FRAME_MS = 25, SHORT_BATCH_MS = 5, BEATS_EVERY_MS = 1000, A_LOAD_MS = 60000 };
static _Atomic(u64) began, over_at, took, loads_at;
static _Atomic(u32) at_work;
static Word word;
static u64 written;

static u64 now(void) { LARGE_INTEGER t; QueryPerformanceCounter(&t); return (u64)t.QuadPart; }
void core_word_batch_begins(void) {
    atomic_store_explicit(&began, now(), memory_order_relaxed);
    atomic_store_explicit(&loads_at, 0, memory_order_relaxed);
    atomic_store_explicit(&at_work, 1, memory_order_release);
}
void core_word_batch_ends(void) { atomic_store_explicit(&at_work, 0, memory_order_release); }
void core_word_hour_over(void) {
    u64 then = now(), since = atomic_load(&began);
    atomic_store(&took, since && then > since ? then - since : 0);
    atomic_store(&over_at, then);
}
// A load wants every processor. Behind one that ends in the main menu no batch comes.
void core_word_loads(void) { atomic_store(&loads_at, now()); }

static u32 rests_now(u32 before) {
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    u64 ms = (u64)second.QuadPart / 1000, over = atomic_load(&over_at), hour = atomic_load(&took), since = atomic_load(&began), load = atomic_load(&loads_at), frame = A_FRAME_MS * ms;
    int is_working = atomic_load(&at_work) != 0;
    u64 then = now();
    if (core_waiting()) return 0;
    if ((load && then < load + A_LOAD_MS * ms) || !over || then < over + (hour > frame ? hour : frame)) return 0;
    return !is_working || (before && then < since + SHORT_BATCH_MS * ms);
}
void core_word_looks(void) {
    HANDLE file = (HANDLE)core_held(RESTS);
    if (!file) return;
    u32 rests = rests_now(word.rests);
    u64 tick = GetTickCount64();
    if (word.beat && rests == word.rests && tick - written < BEATS_EVERY_MS) return;
    word = (Word){.mark = {'B', 'P', 'W', '1'}, .rests = rests, .beat = word.beat + 1};
    written = tick;
    OVERLAPPED place = {0};
    DWORD count = 0;
    WriteFile(file, &word, sizeof word, &count, &place);
}
