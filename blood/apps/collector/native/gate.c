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

static SRWLOCK hurry = SRWLOCK_INIT;
static void begin_to_wait(void) {
    atomic_fetch_add(&waiting, 1);
    WakeByAddressAll(&waiting);
    AcquireSRWLockExclusive(&hurry);
    if (reader && atomic_load(&core_gate)) { SetThreadPriority(reader, THREAD_PRIORITY_ABOVE_NORMAL); core_readers_hurry(); }
    ReleaseSRWLockExclusive(&hurry);
}
void core_wait_at_gate(void) {
    u32 closed = 1;
    u64 since = now(), waited, longest = atomic_load(&longest_wait);
    begin_to_wait();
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
static int may_read(void) { return atomic_load(&admitted) && !atomic_load(&core_stopped); }
static int writers_are_out(u32 placement) {
    if (halfway_ourselves()) return 0;
    FlushProcessWriteBuffers();
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    u64 patience = (u64)second.QuadPart / 500, begun = now(), hinders_since = placement == HELD ? begun : 0;
    for (u32 nobody = 0; others_inside();) {
        u64 at = now();
        if (!hinders_since && (core_waiting() || !may_read())) hinders_since = at;
        if (hinders_since && at - hinders_since > patience) return 0;
        if (hinders_since || at - begun < patience) SwitchToThread();
        else WaitOnAddress(&waiting, &nobody, sizeof nobody, 1);
    }
    return 1;
}

static int raise_own(void) {
    int priority = GetThreadPriority(GetCurrentThread());
    int raised = priority != THREAD_PRIORITY_ERROR_RETURN && priority < THREAD_PRIORITY_HIGHEST && SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    return raised ? priority : THREAD_PRIORITY_ERROR_RETURN;
}

extern u32 core_read(Capture *capture);
static void read_hour(u32 placement) {
    int priority = placement == HELD ? raise_own() : THREAD_PRIORITY_ERROR_RETURN;
    u32 phase = core_phase;
    Capture capture;
    core_phase = P_ACQUISITION;
    if (placement == HELD) core_readers_hurry(); else core_readers_beside(atomic_load(&game_runs_on));
    if (placement == BESIDE && core_waiting()) core_readers_hurry();
    core_reach(AT_GATE);
    if (!writers_are_out(placement)) {
        atomic_fetch_add(&refused, 1);
    } else if (core_capture(placement, &capture)) {
        core_attempted_hour = capture.hour;
        u32 answer = core_answer(core_read, &capture, "reading an hour");
        core_attempted_hour = NO_HOUR;
        core_frame_settle(answer, &capture);
        if (answer != NOTHING) atomic_fetch_add(&reads[placement], 1);
        if (answer != NOTHING && placement == BESIDE) core_read_away();
    }
    core_phase = phase;
    if (placement == HELD) {
        if (priority != THREAD_PRIORITY_ERROR_RETURN) SetThreadPriority(GetCurrentThread(), priority);
    }
    AcquireSRWLockExclusive(&hurry);
    open_gate();
    if (placement == BESIDE) SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
    core_readers_rest();
    if (placement == BESIDE) core_reach(AT_LOWERED);
    ReleaseSRWLockExclusive(&hurry);
}

void core_gate_take(void) {
    if (!close_gate()) {
        begin_to_wait();
        while (!close_gate()) SwitchToThread();
        atomic_fetch_sub(&waiting, 1);
    }
    AcquireSRWLockExclusive(&hurry);
    ReleaseSRWLockExclusive(&hurry);
}
void core_gate_give(void) { open_gate(); }

static int close_for(_Atomic(u32) *waits) {
    if (!atomic_load(waits) || !close_gate()) return 0;
    if (may_read() && atomic_load(waits)) return 1;
    open_gate();
    return 0;
}
static int close_for_hour(void) { return close_for(&core_hour_waits); }

void core_batch_left(void) {
    if (!atomic_load(&batches_seen)) return;
    if (!close_for_hour() && !close_for(&core_world_waits)) return;
    if (!reader) { read_hour(HELD); return; }
    atomic_store(&game_runs_on, core_processor());
    atomic_store(&work, REQUESTED);
    WakeByAddressSingle(&work);
}
void core_update_left(void) { if (!atomic_load(&batches_seen) && close_for_hour()) read_hour(HELD); }
void core_read_before_update(void) {
    if (close_for_hour()) read_hour(HELD);
    if (!core_world_unread() || !may_read() || !close_gate()) return;
    if (may_read() && core_world_unread()) read_hour(HELD); else open_gate();
}

static DWORD WINAPI run_reader(void *unused) {
    (void)unused;
    for (;;) {
        u32 idle = ASLEEP, seen = atomic_load(&work);
        if (seen == STOP) return 0;
        if (seen == ASLEEP) { WaitOnAddress(&work, &idle, sizeof idle, INFINITE); continue; }
        atomic_store(&work, ASLEEP);
        core_keep_away(atomic_load(&game_runs_on));
        read_hour(BESIDE);
    }
}

static void end_reader(DWORD patience) {
    atomic_store(&work, STOP);
    WakeByAddressSingle(&work);
    WaitForSingleObject(reader, patience);
}
static int can_be_raised(void) {
    SetThreadPriority(reader, THREAD_PRIORITY_ABOVE_NORMAL);
    int can = GetThreadPriority(reader) != THREAD_PRIORITY_NORMAL;
    SetThreadPriority(reader, THREAD_PRIORITY_NORMAL);
    return can;
}
void core_cores_read(void);
u32 core_reader_start(void) {
    core_cores_read();
    core_crews_begin();
    atomic_store(&work, ASLEEP);
    reader = core_thread(run_reader);
    if (!reader) return 0;
    if (can_be_raised()) return 1;
    end_reader(INFINITE);
    CloseHandle(reader);
    reader = NULL;
    return 0;
}
void core_admit(u32 batches) {
    atomic_store(&batches_seen, batches);
    atomic_store(&admitted, 1);
}
u32 core_batches_seen(void) { return atomic_load(&batches_seen); }
u32 core_admitted(void) { return atomic_load(&admitted); }
u32 core_unread(void) { return core_hours_unread() || atomic_load(&core_gate); }
enum { GONE_PATIENCE = 2000 };
DWORD core_patience(void) { return atomic_load(&core_gone) ? GONE_PATIENCE : INFINITE; }
void core_reader_stop(void) {
    atomic_store(&admitted, 0);
    for (u64 since = GetTickCount64(); atomic_load(&core_gate); Sleep(1)) {
        if (atomic_load(&core_gone) && GetTickCount64() - since > GONE_PATIENCE) open_gate();
    }
    if (reader) end_reader(core_patience());
}
void core_reader_close(void) { if (reader) CloseHandle(reader); }
void core_gate_ends(void) {
    atomic_store(&admitted, 0);
    atomic_store(&core_watching, 0);
    atomic_store(&core_gate, 0);
}

typedef struct GateReport { u64 beside, held, refused, longest_wait, waited, admitted, batches_seen, away, away_failures; } GateReport;
extern _Atomic(u64) core_away_captures, core_away_failures;
void core_gate_report(GateReport *out) {
    *out = (GateReport){atomic_load(&reads[BESIDE]), atomic_load(&reads[HELD]), atomic_load(&refused), atomic_load(&longest_wait), atomic_load(&waited_for),
        core_admitted(), atomic_load(&batches_seen), atomic_load(&core_away_captures), atomic_load(&core_away_failures)};
}
