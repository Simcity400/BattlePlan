#include "linux.h"

__declspec(thread) Thread *core_own;
_Atomic(Thread *) core_threads;
static _Atomic(u32) arriving;
static Thread spare;
static pthread_key_t ends;

static void ended(void *thread) { (void)thread; core_thread_ends(); }
int core_threads_begin(void) { return !pthread_key_create(&ends, ended); }

static Thread *adopt(void) {
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        u32 nobody = 0;
        if (atomic_compare_exchange_strong(&t->owned, &nobody, 1)) return t;
    }
    Thread *t = core_zeroed(sizeof *t);
    if (!t) return NULL;
    t->wakes = system_event();
    if (!t->wakes) { core_free(t); return NULL; }
    atomic_store(&t->owned, 1);
    t->next = atomic_load(&core_threads);
    while (!atomic_compare_exchange_weak(&core_threads, &t->next, t)) {}
    return t;
}
__declspec(noinline) Thread *core_arrive(u32 family) {
    atomic_fetch_add(&arriving, 1);
    Thread *t = adopt();
    if (!t || pthread_setspecific(ends, t)) { atomic_fetch_sub(&arriving, 1); core_stop(NO_MEMORY, "a new thread", "no memory for its record"); return &spare; }
    bump(&t->passed[family].entered);
    atomic_store(&t->id, GetCurrentThreadId());
    core_cursor_is(t);
    core_own = t;
    atomic_fetch_sub(&arriving, 1);
    return t;
}
void core_thread_ends(void) {
    Thread *t = core_own;
    if (!t) return;
    if (atomic_load(&t->inside)) core_stop(ESCAPED, "a hooked call", "its thread ended in the middle of it");
    if (t->updating) core_hour_ends(EVERY_ROW);
    core_batch_ends(t);
    core_cursor_goes(t);
    core_opens_end(t);
    for (u32 family = 0; family < FAMILIES; family++) {
        u64 entered = atomic_load(&t->passed[family].entered), left = atomic_load(&t->passed[family].left);
        atomic_store(&t->passed[family].escaped, entered - left);
    }
    atomic_store(asks_of(t), 0);
    atomic_store(&t->inside, 0);
    atomic_store(&t->in_callback, 0);
    core_own = NULL;
    atomic_store(&t->owned, 0);
}

int core_sleeps(const Thread *t) {
    char state;
    u64 user, kernel;
    if (!system_thread_now(atomic_load(&t->id), &state, &user, &kernel)) return -1;
    return state == 'S';
}

void core_help_out(Thread *t) {
    t->had_run = system_thread_ran(atomic_load(&t->id));
    t->helped = t->wakes;
}
int core_gets_on(Thread *t, f64 most_ns) {
    return !t->helped || (f64)(system_thread_ran(atomic_load(&t->id)) - t->had_run) < most_ns;
}
u64 core_inside_ran(void) {
    u64 all = 0;
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) if (atomic_load(&t->inside) || atomic_load(&t->in_batch)) all += system_thread_ran(atomic_load(&t->id));
    return all;
}
void core_helped_out(void) { for (Thread *t = atomic_load(&core_threads); t; t = t->next) t->helped = NULL; }

typedef struct Traffic { u64 entered, inside, escaped; } Traffic;
static Traffic earlier[FAMILIES];
static void thread_traffic(u32 family, Traffic *sum) {
    *sum = (Traffic){0};
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        u64 left = atomic_load(&t->passed[family].left), escaped = atomic_load(&t->passed[family].escaped), entered = atomic_load(&t->passed[family].entered);
        sum->entered += entered;
        sum->escaped += escaped;
        sum->inside += entered - left;
    }
}
void core_traffic(u32 family, Traffic *sum) {
    thread_traffic(family, sum);
    const Traffic *before = &earlier[family];
    sum->entered = sum->entered - before->entered + core_noted(family);
    sum->inside -= before->escaped;
    sum->escaped -= before->escaped;
}
void core_threads_anew(void) { for (u32 family = 0; family < FAMILIES; family++) thread_traffic(family, &earlier[family]); }

static int is_free(const Thread *t) {
    u64 over = 0, begun = 0;
    for (u32 family = 0; family < FAMILIES; family++) over += atomic_load(&t->passed[family].left) + atomic_load(&t->passed[family].escaped);
    for (u32 family = 0; family < FAMILIES; family++) begun += atomic_load(&t->passed[family].entered);
    return over == begun;
}
static int calls_left(void) {
    if (atomic_load(&arriving)) return 1;
    for (const Thread *t = atomic_load(&core_threads); t; t = t->next)
        if (!is_free(t)) return 1;
    return atomic_load(&arriving) != 0;
}
u32 core_calls_end(DWORD patience) {
    u64 until = GetTickCount64() + patience;
    while (calls_left()) {
        if (GetTickCount64() >= until) return 0;
        Sleep(1);
    }
    return 1;
}
