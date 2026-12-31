#include "stand.h"
#include <stdatomic.h>

enum { OVER, HOLDING, CHANGING, LET_GO };
typedef struct Held { _Atomic(HANDLE) thread; int32_t own; _Atomic(uint32_t) raised; } Held;
static Held *held;
static uint64_t room;
static _Atomic(uint64_t) count;
static _Atomic(uint32_t) state;

static HANDLE watcher, up, begins, over;
static DWORD watcher_id;
static int64_t since, heard, until, gone;
static Stood stood;
enum { TICKS = 2, UNITS_PER_US = 10, UNITS_PER_MS = 1000 * UNITS_PER_US, UNITS_PER_SECOND = 1000 * UNITS_PER_MS };
static uint64_t usual, needed;
static _Atomic(uint32_t) untold;

enum { OURS = 256 };
static _Atomic(uint32_t) ours[OURS], ours_used;
void hooks_ours_begins(void) {
    for (uint32_t i = 0; i < OURS; i++) {
        uint32_t nobody = 0, used = atomic_load(&ours_used);
        if (!atomic_compare_exchange_strong(&ours[i], &nobody, GetCurrentThreadId())) continue;
        while (used <= i && !atomic_compare_exchange_weak(&ours_used, &used, i + 1)) {}
        return;
    }
}
void hooks_ours_ends(void) { for (uint32_t i = 0; i < OURS; i++) if (atomic_load(&ours[i]) == GetCurrentThreadId()) atomic_store(&ours[i], 0); }
uint32_t hooks_is_ours(uint32_t thread) {
    for (uint32_t i = 0; i < atomic_load(&ours_used); i++) if (atomic_load(&ours[i]) == thread) return 1;
    return 0;
}

static int64_t now(void) { LARGE_INTEGER t; QueryPerformanceCounter(&t); return t.QuadPart; }

uint32_t hooks_make_room(uint64_t threads) {
    if (threads <= room) return 1;
    Held *more = hooks_zeroed(threads * sizeof *more);
    if (!more) return 0;
    hooks_free(held);
    held = more;
    room = threads;
    return 1;
}

static void let_all_go(void) {
    for (uint64_t i = atomic_load(&count); i-- > 0;) {
        HANDLE thread = atomic_exchange(&held[i].thread, NULL);
        if (!thread) continue;
        if (atomic_load(&held[i].raised)) SetThreadPriority(thread, held[i].own);
        while (ResumeThread(thread) == (DWORD)-1 && WaitForSingleObject(thread, 0) != WAIT_OBJECT_0) {}
    }
}

uint32_t hooks_hold(uint64_t thread, uint32_t *error) {
    if (hooks_is_late()) return 1;
    uint64_t at = atomic_load(&count);
    if (at == room) { *error = ERROR_NOT_ENOUGH_MEMORY; return 0; }
    if (!since) { since = heard = now(); SetEvent(begins); }
    if (SuspendThread((HANDLE)thread) == (DWORD)-1) { *error = GetLastError(); return 0; }
    atomic_store(&held[at].raised, 0);
    atomic_store(&held[at].thread, (HANDLE)thread);
    atomic_store(&count, at + 1);
    if (hooks_is_late()) let_all_go();
    return 1;
}
uint32_t hooks_hurry(uint64_t thread) {
    if (hooks_is_late()) return 0;
    Held *last = &held[atomic_load(&count) - 1];
    last->own = GetThreadPriority((HANDLE)thread);
    if (last->own == THREAD_PRIORITY_ERROR_RETURN) return 0;
    if (last->own >= THREAD_PRIORITY_TIME_CRITICAL) return 1;
    atomic_store(&last->raised, 1);
    SetThreadPriority((HANDLE)thread, THREAD_PRIORITY_TIME_CRITICAL);
    uint32_t works = GetThreadPriority((HANDLE)thread) == THREAD_PRIORITY_TIME_CRITICAL;
    if (hooks_is_late()) SetThreadPriority((HANDLE)thread, last->own);
    return works;
}
uint32_t hooks_is_late(void) { return atomic_load(&state) == LET_GO; }
uint32_t hooks_still_held(void) {
    if (hooks_is_late()) return 0;
    heard = now();
    return 1;
}
void hooks_give_up(void) {
    uint32_t holding = HOLDING;
    atomic_compare_exchange_strong(&state, &holding, LET_GO);
}
uint32_t hooks_may_change(void) {
    uint32_t holding = HOLDING;
    return atomic_compare_exchange_strong(&state, &holding, CHANGING);
}
uint32_t hooks_watcher(void) { return watcher_id; }

LONG NTAPI NtGetNextThread(HANDLE process, HANDLE thread, ACCESS_MASK access, ULONG attributes, ULONG flags, HANDLE *next);
static DWORD tick_length(void) {
    enum { USUAL_TICK = 156250 };
    DWORD adjustment, tick;
    BOOL disabled;
    return GetSystemTimeAdjustment(&adjustment, &tick, &disabled) ? tick : USUAL_TICK;
}
DWORD core_two_ticks(void) { return (TICKS * tick_length() + UNITS_PER_MS - 1) / UNITS_PER_MS; }
uint64_t hooks_time_one(uint64_t thread) {
    CONTEXT at;
    LARGE_INTEGER second;
    int64_t from = now();
    at.ContextFlags = CONTEXT_CONTROL;
    HANDLE next = NULL;
    if (SuspendThread((HANDLE)thread) == (DWORD)-1) return 0;
    GetThreadContext((HANDLE)thread, &at);
    ResumeThread((HANDLE)thread);
    if (NtGetNextThread(GetCurrentProcess(), (HANDLE)thread, THREAD_QUERY_LIMITED_INFORMATION, 0, 0, &next) >= 0) { GetThreadId(next); CloseHandle(next); }
    QueryPerformanceFrequency(&second);
    return (uint64_t)(now() - from) * UNITS_PER_SECOND / (uint64_t)second.QuadPart;
}
uint64_t hooks_need(uint64_t units) { if (units > needed) needed = units; return needed; }
static int waited_for_one(int64_t second) {
    int64_t silent = until - heard;
    return silent > second / 4 && 2 * silent > until - since;
}
static uint64_t longest_stop(void) { return atomic_load(&untold) && 2 * needed > usual ? 2 * needed : usual; }
static DWORD WINAPI watch(void *unused) {
    (void)unused;
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    SetEvent(up);
    while (WaitForSingleObject(begins, 1) == WAIT_TIMEOUT && !hooks_gate_closed()) {}
    if (WaitForSingleObject(over, (DWORD)((longest_stop() + UNITS_PER_MS - 1) / UNITS_PER_MS)) == WAIT_OBJECT_0) return 0;
    uint32_t holding = HOLDING;
    if (!atomic_compare_exchange_strong(&state, &holding, LET_GO)) return 0;
    let_all_go();
    hooks_goes_on();
    until = now();
    return 0;
}

static void close(HANDLE *handle) { if (*handle) CloseHandle(*handle); *handle = NULL; }
static void close_all(void) { close(&watcher); close(&up); close(&begins); close(&over); watcher_id = 0; }
uint32_t hooks_stand_begins(void) {
    enum { STACK = 64 << 10 };
    since = until = gone = 0;
    atomic_store(&count, 0);
    atomic_store(&state, HOLDING);
    atomic_store(&untold, 0);
    usual = TICKS * (uint64_t)tick_length();
    up = CreateEventW(NULL, TRUE, FALSE, NULL);
    begins = CreateEventW(NULL, TRUE, FALSE, NULL);
    over = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (up && begins && over) watcher = CreateThread(NULL, STACK, watch, NULL, STACK_SIZE_PARAM_IS_A_RESERVATION, &watcher_id);
    if (!watcher) { DWORD why = GetLastError(); close_all(); SetLastError(why); return 0; }
    WaitForSingleObject(up, INFINITE);
    return 1;
}
void hooks_nobody_tells(void) { atomic_store(&untold, 1); }
void hooks_all_go(void) { let_all_go(); gone = now(); }
void hooks_stand_ends(void) {
    LARGE_INTEGER second;
    SetEvent(over);
    SetEvent(begins);
    WaitForSingleObject(watcher, INFINITE);
    close_all();
    if (!since) return;
    if (until < since) until = gone;
    QueryPerformanceFrequency(&second);
    uint64_t *longest = hooks_is_late() ? &stood.longest_late : &stood.longest;
    stood.last = (uint64_t)(until - since) * 1000000 / (uint64_t)second.QuadPart;
    stood.stops++;
    stood.total += stood.last;
    if (stood.last > *longest) *longest = stood.last;
    stood.late += hooks_is_late();
    if (atomic_load(&untold)) hooks_need(!hooks_is_late() ? stood.last * UNITS_PER_US : waited_for_one(second.QuadPart) ? 0 : longest_stop());
}
void hooks_stood(Stood *out) { *out = stood; }
void hooks_count_anew(void) { stood = (Stood){0}; }
