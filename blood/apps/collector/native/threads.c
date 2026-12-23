/* One record for each thread that ever came through a hook. Records are never freed while the DLL is loaded;
 * one whose thread ended goes to the next new thread. */
#include "core.h"

__declspec(thread) Thread *core_own;
_Atomic(Thread *) core_threads;
/* Threads on their way to a record. Without memory for one this stays raised, and the DLL stays loaded. */
static _Atomic(u32) arriving;
static Thread spare;

static Thread *adopt(void) {
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        u32 nobody = 0;
        if (atomic_compare_exchange_strong(&t->owned, &nobody, 1)) return t;
    }
    Thread *t = core_zeroed(sizeof *t);
    if (!t) return NULL;
    atomic_store(&t->owned, 1);
    t->next = atomic_load(&core_threads);
    while (!atomic_compare_exchange_weak(&core_threads, &t->next, t)) {}
    return t;
}

/* A thread's first hooked call. */
__declspec(noinline) Thread *core_arrive(u32 family) {
    atomic_fetch_add(&arriving, 1);
    Thread *t = adopt();
    if (!t) { core_stop(NO_MEMORY, "a new thread", "no memory for its record"); return &spare; }
    bump(&t->entered[family]);
    core_own = t;
    atomic_fetch_sub(&arriving, 1);
    return t;
}

typedef struct Traffic { u64 entered, inside, escaped; } Traffic;
void core_traffic(u32 family, Traffic *sum) {
    *sum = (Traffic){0};
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        u64 left = atomic_load(&t->left[family]), escaped = atomic_load(&t->escaped[family]), entered = atomic_load(&t->entered[family]);
        sum->entered += entered;
        sum->escaped += escaped;
        sum->inside += entered - left;
    }
}

/* Whether a call through one of the family's hooks is under way and will come back to the game. One that an exception ended
 * never does. */
u32 core_family_inside(u64 family) {
    Traffic sum;
    core_traffic((u32)family, &sum);
    return sum.inside != sum.escaped;
}

/* Whether a frame of ours may still be on a stack. Exact only while every other thread stands still. */
u32 core_occupied(void) {
    if (atomic_load(&arriving) || core_waiting()) return 1;
    for (Thread *t = atomic_load(&core_threads); t; t = t->next)
        for (u32 family = 0; family < FAMILIES; family++)
            if (atomic_load(&t->entered[family]) != atomic_load(&t->left[family])) return 1;
    return 0;
}

/* Blood's runtime asks Windows to call it back at the end of every thread, and never takes that back. After
 * unloading such a call would land in freed memory. So the DLL answers these functions itself and makes the
 * calls from DllMain, which Windows never runs while it unloads the DLL. */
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
/* A thread that has ended can't be inside anything, whatever it left behind. If it was in the middle of a writer,
 * nobody saw what that changed, as with an exception. */
void core_thread_ends(void) {
    Thread *t = core_own;
    if (!t) return;
    if (atomic_load(&t->inside)) core_stop(ESCAPED, "a hooked call", "its thread ended in the middle of it");
    if (t->updating) core_hour_ends(EVERY_ROW);
    release_kept(t);
    for (u32 family = 0; family < FAMILIES; family++) {
        atomic_store(&t->left[family], atomic_load(&t->entered[family]));
        atomic_store(&t->escaped[family], 0);
    }
    atomic_store(&t->inside, 0);
    core_own = NULL;
    atomic_store(&t->owned, 0);
}
void core_callbacks(u64 *asked, u64 *run) { *asked = atomic_load(&callbacks_used); *run = atomic_load(&callbacks_run); }
/* Unloading: what the threads that live on would have released. */
void core_threads_end(void) { for (Thread *t = atomic_load(&core_threads); t; t = t->next) release_kept(t); }
