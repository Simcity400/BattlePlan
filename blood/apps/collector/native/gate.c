/* The capture gate. A capture reads the game's memory only while no hooked writer is under way on another
 * thread and none can start. That is proved, not hoped for: whoever closes the gate first closes it, then
 * makes every processor finish its stores, then looks at every thread's `inside`. A writer marks itself
 * inside before it looks at the gate, so one of the two always sees the other.
 *
 * An hour that ended is read when the game thread leaves its outermost command batch. Then the game goes on
 * and our reader thread reads beside it; writers wait at the gate. Without a reader thread the game thread
 * reads itself. Without proof that every batch is seen, it reads straight after the hourly update. */
#include "core.h"
#include "ledger.h"

_Atomic(u32) core_gate;
static _Atomic(u32) waiting, admitted, batches_seen;

enum { ASLEEP, REQUESTED, STOP };
static _Atomic(u32) work, game_runs_on;
static HANDLE reader;
static _Atomic(u64) reads[2], refused, longest_wait, waited_for;

static u64 now(void) { LARGE_INTEGER t; QueryPerformanceCounter(&t); return (u64)t.QuadPart; }

u32 core_waiting(void) { return atomic_load(&waiting); }
HANDLE core_reader(void) { return reader; }

/* The reader's priority has two hands on it: a thread that waits raises it, and the reader lowers it as its last act
 * behind the closed gate. Under this lock the two can't cross, so nobody raises a reader that has just finished. */
static SRWLOCK hurry = SRWLOCK_INIT;
void core_wait_at_gate(void) {
    u32 closed = 1;
    u64 since = now(), waited, longest = atomic_load(&longest_wait);
    atomic_fetch_add(&waiting, 1);
    /* The game waits for the reader now, so the reader goes first. */
    AcquireSRWLockExclusive(&hurry);
    if (reader && atomic_load(&core_gate)) SetThreadPriority(reader, THREAD_PRIORITY_ABOVE_NORMAL);
    ReleaseSRWLockExclusive(&hurry);
    while (atomic_load(&core_gate)) WaitOnAddress(&core_gate, &closed, sizeof closed, INFINITE);
    atomic_fetch_sub(&waiting, 1);
    waited = now() - since;
    atomic_fetch_add(&waited_for, waited);
    while (waited > longest && !atomic_compare_exchange_weak(&longest_wait, &longest, waited)) {}
}

static int close_gate(void) {
    u32 open = 0;
    return atomic_compare_exchange_strong(&core_gate, &open, 1);
}
static void open_gate(void) {
    atomic_store(&core_gate, 0);
    WakeByAddressAll(&core_gate);
}

static int others_inside(void) {
    for (Thread *t = atomic_load(&core_threads); t; t = t->next)
        if (t != core_own && atomic_load(&t->inside)) return 1;
    return 0;
}
static int halfway_ourselves(void) { return core_own && atomic_load(&core_own->inside) & HALFWAY; }
/* Behind the closed gate: lets the writers that were already under way finish. One of them may wait for the
 * thread that called us, so this gives up after two milliseconds, and a later boundary reads the hour. */
static int writers_are_out(void) {
    if (halfway_ourselves()) return 0;
    FlushProcessWriteBuffers();
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    for (u64 until = now() + (u64)second.QuadPart / 500; others_inside(); SwitchToThread()) if (now() > until) return 0;
    return 1;
}

/* On a game thread a capture holds the whole game up, so it runs as fast as Windows lets it. */
static int raise_own(void) {
    int priority = GetThreadPriority(GetCurrentThread());
    int raised = priority != THREAD_PRIORITY_ERROR_RETURN && priority < THREAD_PRIORITY_HIGHEST && SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    return raised ? priority : THREAD_PRIORITY_ERROR_RETURN;
}

/* Reads the hour that waits, or, with `loaded`, the world that nobody has read yet. The gate is closed; this opens it,
 * whatever happens in between. The hour is taken only once every writer is out: until then a thread that was already in
 * its batch may go through the next update, and then that hour is the one to read. Our reader is slow until somebody
 * waits for it. Both go back to their own priority before the gate opens: until then nobody waits, and nobody else
 * touches priorities (guard.c). */
extern u32 core_read(Capture *capture);
static void read_hour(u32 placement, u32 loaded) {
    int priority = placement == HELD ? raise_own() : THREAD_PRIORITY_BELOW_NORMAL;
    u32 phase = core_phase;
    Capture capture;
    core_phase = P_ACQUISITION;
    core_reach(AT_GATE);
    if (!writers_are_out()) {
        atomic_fetch_add(&refused, 1);
    } else if (core_capture(placement, loaded, &capture)) {
        u32 answer = core_answer(core_read, &capture, "reading an hour");
        core_frame_settle(answer, &capture);
        if (answer != NOTHING) atomic_fetch_add(&reads[placement], 1);
    }
    core_phase = phase;
    if (placement == BESIDE) AcquireSRWLockExclusive(&hurry);
    if (priority != THREAD_PRIORITY_ERROR_RETURN) SetThreadPriority(GetCurrentThread(), priority);
    open_gate();
    if (placement == BESIDE) ReleaseSRWLockExclusive(&hurry);
}

/* While hooks change, no capture runs: the change stops every thread and puts its priority back, which must
 * not cross with a capture that does the same. */
void core_gate_take(void) { while (!close_gate()) SwitchToThread(); }
void core_gate_give(void) { open_gate(); }

static int may_read(void) { return atomic_load(&admitted) && !atomic_load(&core_stopped); }
/* Closes the gate if an hour waits to be read. Otherwise it answers 0 and the gate stays as it was. */
static int close_for_hour(void) {
    if (!atomic_load(&core_hour_waits) || !close_gate()) return 0;
    if (may_read() && atomic_load(&core_hour_waits)) return 1;
    open_gate();
    return 0;
}

void core_batch_left(void) {
    if (!atomic_load(&batches_seen) || !close_for_hour()) return;
    if (!reader) { read_hour(HELD, 0); return; }
    atomic_store(&game_runs_on, core_processor());
    atomic_store(&work, REQUESTED);
    WakeByAddressSingle(&work);
}
void core_update_left(void) { if (!atomic_load(&batches_seen) && close_for_hour()) read_hour(HELD, 0); }
/* The last chance for an hour that no boundary could read: the next update writes over it. And a world that was loaded, or
 * that we came into, is read once before its first update. */
void core_read_before_update(void) {
    if (close_for_hour()) read_hour(HELD, 0);
    if (!core_world_unread() || !may_read() || !close_gate()) return;
    if (may_read() && core_world_unread()) read_hour(HELD, 1); else open_gate();
}

static DWORD WINAPI run_reader(void *unused) {
    (void)unused;
    for (;;) {
        u32 idle = ASLEEP, seen = atomic_load(&work);
        if (seen == STOP) return 0;
        if (seen == ASLEEP) { WaitOnAddress(&work, &idle, sizeof idle, INFINITE); continue; }
        atomic_store(&work, ASLEEP);
        core_keep_away(atomic_load(&game_runs_on));
        read_hour(BESIDE, 0);
    }
}

/* Attach. Without a reader the game is held for each capture. */
void core_cores_read(void);
u32 core_reader_start(void) {
    core_cores_read();
    atomic_store(&work, ASLEEP);
    reader = core_thread(run_reader);
    if (!reader) return 0;
    SetThreadPriority(reader, THREAD_PRIORITY_BELOW_NORMAL);
    return 1;
}
/* From here on captures may read: every writer that is under way came through its hook. Until this was shown, one that
 * nobody saw may be in the middle of a change, and the hours are lost. `batches` too says that of the batch. */
void core_admit(u32 batches) {
    atomic_store(&batches_seen, batches);
    atomic_store(&admitted, 1);
}
u32 core_batches_seen(void) { return atomic_load(&batches_seen); }
u32 core_admitted(void) { return atomic_load(&admitted); }
u32 core_unread(void) { return atomic_load(&core_hour_waits) || atomic_load(&core_gate); }
/* Once Blood is gone for good a thread may stand in it for ever, holding what others wait for. */
enum { GONE_PATIENCE = 2000 };
DWORD core_patience(void) { return atomic_load(&core_gone) ? GONE_PATIENCE : INFINITE; }
/* Detach: no capture starts any more, and the last one is over. A thread of the game that still stands at the
 * gate may use the handle, so that stays until nobody can be in our code. */
void core_reader_stop(void) {
    atomic_store(&admitted, 0);
    for (u64 since = GetTickCount64(); atomic_load(&core_gate); Sleep(1)) {
        /* The game must live on, whatever became of the reader. What it reads from now on is thrown away. */
        if (atomic_load(&core_gone) && GetTickCount64() - since > GONE_PATIENCE) open_gate();
    }
    if (!reader) return;
    atomic_store(&work, STOP);
    WakeByAddressSingle(&work);
    WaitForSingleObject(reader, core_patience());
}
void core_reader_close(void) { if (reader) CloseHandle(reader); }
/* The process ends, and Windows has already ended every thread but this one. Whoever still calls in must not wait
 * for a reader that is gone. */
void core_gate_ends(void) {
    atomic_store(&admitted, 0);
    atomic_store(&core_watching, 0);
    atomic_store(&core_gate, 0);
}

/* As in `native.blood`. */
typedef struct GateReport { u64 beside, held, refused, longest_wait, waited, admitted, batches_seen, away, away_failures; } GateReport;
extern _Atomic(u64) core_away_captures, core_away_failures;
void core_gate_report(GateReport *out) {
    *out = (GateReport){atomic_load(&reads[BESIDE]), atomic_load(&reads[HELD]), atomic_load(&refused), atomic_load(&longest_wait), atomic_load(&waited_for),
        core_admitted(), atomic_load(&batches_seen), atomic_load(&core_away_captures), atomic_load(&core_away_failures)};
}
