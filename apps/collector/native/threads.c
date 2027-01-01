#include "core.h"

#if defined(_WIN32) && !defined(__clang__)
__asm__(".section .tls$,\"dw\"\n.balign 8\n.globl core_own\ncore_own:\n.quad 0\n.text\n");
#else
__declspec(thread) Thread *core_own;
#endif
_Atomic(Thread *) core_threads;
static _Atomic(u32) arriving;
static Thread spare;
static Thread ready[16];
static _Atomic(u32) ready_used;
void core_threads_lie_ready(void) { for (u32 i = 0; i < ARRAYSIZE(ready); i++) ready[i].wakes = CreateEventW(NULL, FALSE, FALSE, NULL); }
static Thread *new_record(void) {
    Thread *t = core_zeroed(sizeof *t);
    if (t && (t->wakes = CreateEventW(NULL, FALSE, FALSE, NULL))) return t;
    core_free(t);
    while (atomic_load(&ready_used) < ARRAYSIZE(ready)) {
        u32 at = atomic_fetch_add(&ready_used, 1);
        if (at < ARRAYSIZE(ready) && ready[at].wakes) return &ready[at];
    }
    return NULL;
}

static Thread *adopt(void) {
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        u32 nobody = 0;
        if (atomic_compare_exchange_strong(&t->owned, &nobody, 1)) return t;
    }
    Thread *t = new_record();
    if (!t) return NULL;
    atomic_store(&t->owned, 1);
    t->next = atomic_load(&core_threads);
    while (!atomic_compare_exchange_weak(&core_threads, &t->next, t)) {}
    return t;
}

COLLECTOR_NOINLINE Thread *core_arrive(u32 family) {
    atomic_fetch_add(&arriving, 1);
    Thread *t = adopt();
    if (!t) { core_stop(NO_MEMORY, "a new thread", "no memory for its record"); return &spare; }
    bump(&t->passed[family].entered);
    atomic_store(&t->id, GetCurrentThreadId());
    core_cursor_is(t);
    core_own = t;
    atomic_fetch_sub(&arriving, 1);
    return t;
}

LONG NTAPI NtQueryInformationThread(HANDLE thread, int what, void *out, ULONG size, ULONG *written);
int core_sleeps(const Thread *t) {
    enum { SCHEDULED = 40, WAITS = 5, DELAY = 4, OBJECT = 6, MESSAGE = 13, QUEUE = 15, RECEIVE = 16, REPLY = 17, ADDRESS = 37 };
    struct { u64 times[4], start, process, thread; i32 priority, base; u32 switches, state, reason, unused; } known = {0};
    HANDLE thread = OpenThread(THREAD_QUERY_INFORMATION, FALSE, atomic_load(&t->id));
    if (!thread) return -1;
    LONG answer = NtQueryInformationThread(thread, SCHEDULED, &known, sizeof known, NULL);
    CloseHandle(thread);
    if (answer < 0) return -1;
    if (known.state != WAITS) return 0;
    switch (known.reason) {
        case DELAY: case OBJECT: case MESSAGE: case QUEUE: case RECEIVE: case REPLY: case ADDRESS: return 1;
        default: return 0;
    }
}

void core_help_out(Thread *t) {
    HANDLE thread = OpenThread(THREAD_SET_INFORMATION | THREAD_QUERY_INFORMATION, FALSE, atomic_load(&t->id));
    if (!thread) return;
    int own = GetThreadPriority(thread);
    t->had_run = 0;
    QueryThreadCycleTime(thread, &t->had_run);
    t->helped = thread;
    t->own_priority = own < THREAD_PRIORITY_HIGHEST && SetThreadPriority(thread, THREAD_PRIORITY_HIGHEST) ? own : THREAD_PRIORITY_ERROR_RETURN;
}
int core_gets_on(Thread *t, f64 most_ns) {
    u64 has_run = 0;
    f64 tick = core_tick_ns();
    return !t->helped || !QueryThreadCycleTime(t->helped, &has_run) || (f64)(has_run - t->had_run) * (tick == 0 ? 1 : tick) < most_ns;
}
u64 core_inside_ran(void) {
    u64 all = 0;
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        if (!atomic_load(&t->inside) && !atomic_load(&t->in_batch)) continue;
        HANDLE thread = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, FALSE, atomic_load(&t->id));
        u64 ran = 0;
        if (!thread) continue;
        if (QueryThreadCycleTime(thread, &ran)) all += ran;
        core_let_go(thread);
    }
    return all;
}
void core_helped_out(void) {
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        if (!t->helped) continue;
        if (t->own_priority != THREAD_PRIORITY_ERROR_RETURN && GetThreadPriority(t->helped) == THREAD_PRIORITY_HIGHEST) SetThreadPriority(t->helped, t->own_priority);
        core_let_go(t->helped);
        t->helped = NULL;
    }
}

typedef struct Traffic { u64 entered, inside, escaped; } Traffic;
void core_traffic(u32 family, Traffic *sum) {
    *sum = (Traffic){0};
    sum->entered = core_noted(family);
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        u64 left = atomic_load(&t->passed[family].left), escaped = atomic_load(&t->passed[family].escaped), entered = atomic_load(&t->passed[family].entered);
        sum->entered += entered;
        sum->escaped += escaped;
        sum->inside += entered - left;
    }
}

u32 core_family_inside(u64 family) {
    Traffic sum;
    core_traffic((u32)family, &sum);
    return sum.inside != sum.escaped;
}

u32 core_occupied(void) {
    if (atomic_load(&arriving) || core_waiting()) return 1;
    for (Thread *t = atomic_load(&core_threads); t; t = t->next)
        for (u32 family = 0; family < FAMILIES; family++)
            if (atomic_load(&t->passed[family].entered) != atomic_load(&t->passed[family].left)) return 1;
    return 0;
}

static PFLS_CALLBACK_FUNCTION callbacks[4];
static _Atomic(u32) callbacks_used;
static _Atomic(u64) callbacks_run;

DWORD WINAPI keep_alloc(PFLS_CALLBACK_FUNCTION callback) __asm__("FlsAlloc");
DWORD WINAPI keep_alloc(PFLS_CALLBACK_FUNCTION callback) {
    u32 index = atomic_fetch_add(&callbacks_used, 1);
    if (index >= ARRAYSIZE(callbacks)) return FLS_OUT_OF_INDEXES;
    callbacks[index] = callback;
    return index;
}
static Thread *own_record(void) {
    if (!core_own) core_own = adopt();
    return core_own;
}
PVOID WINAPI keep_get(DWORD index) __asm__("FlsGetValue");
PVOID WINAPI keep_get(DWORD index) { return core_own && index < ARRAYSIZE(callbacks) ? core_own->kept[index] : NULL; }
BOOL WINAPI keep_set(DWORD index, PVOID value) __asm__("FlsSetValue");
BOOL WINAPI keep_set(DWORD index, PVOID value) {
    Thread *t = index < ARRAYSIZE(callbacks) ? own_record() : NULL;
    if (!t) return FALSE;
    t->kept[index] = value;
    return TRUE;
}
typedef struct Kept { PFLS_CALLBACK_FUNCTION callback; void *value; } Kept;
static u32 call_back(void *kept) { ((Kept *)kept)->callback(((Kept *)kept)->value); return 1; }
static void release_kept(Thread *t) {
    for (u32 i = 0; i < ARRAYSIZE(callbacks); i++) {
        Kept kept = {callbacks[i], t->kept[i]};
        t->kept[i] = NULL;
        if (kept.value && kept.callback && core_answer(call_back, &kept, "the end of a thread")) atomic_fetch_add(&callbacks_run, 1);
    }
}
void core_thread_ends(void) {
    Thread *t = core_own;
    if (!t) return;
    if (atomic_load(&t->inside)) core_stop(ESCAPED, "a hooked call", "its thread ended in the middle of it");
    if (t->updating) core_hour_ends(EVERY_ROW);
    core_batch_ends(t);
    core_cursor_goes(t);
    release_kept(t);
    for (u32 family = 0; family < FAMILIES; family++) {
        atomic_store(&t->passed[family].left, atomic_load(&t->passed[family].entered));
        atomic_store(&t->passed[family].escaped, 0);
    }
    atomic_store(&t->inside, 0);
    atomic_store(&t->in_callback, 0);
    core_own = NULL;
    atomic_store(&t->owned, 0);
}
void core_callbacks(u64 *asked, u64 *run) { *asked = atomic_load(&callbacks_used); *run = atomic_load(&callbacks_run); }
void core_threads_end(void) {
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) { release_kept(t); core_let_go(t->wakes); }
    for (u32 i = atomic_load(&ready_used); i < ARRAYSIZE(ready); i++) if (ready[i].wakes) core_let_go(ready[i].wakes);
}
