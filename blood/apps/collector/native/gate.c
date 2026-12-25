#include "core.h"
#include "ledger.h"

_Atomic(u32) core_gate, core_fences = 1;
static _Atomic(u32) closings, for_a_stop, waiting, admitted, batches_seen;

enum { ASLEEP, STOP, READ_HELD, READ_BESIDE };
static _Atomic(u32) work, game_runs_on;
static HANDLE reader;
static __declspec(thread) int is_reader;
static _Atomic(u64) reads[2], refused, longest_wait, waited_for;
static _Atomic(u32) telling, kept_waiting, raised_now;
static const Thread *stands_still;
static _Atomic(u32) reads_behind;

static u64 now(void) { LARGE_INTEGER t; QueryPerformanceCounter(&t); return (u64)t.QuadPart; }

u32 core_waiting(void) { return atomic_load(&waiting); }
HANDLE core_reader(void) { return reader; }

static void hurry_reader(void) {
    SetThreadPriority(reader, THREAD_PRIORITY_ABOVE_NORMAL);
    core_readers_hurry();
}
static u64 begin_to_wait(void) {
    u64 since = now();
    atomic_fetch_add(&waiting, 1);
    WakeByAddressAll(&waiting);
    return since;
}
static void has_waited(u64 since) {
    u64 waited, longest = atomic_load(&longest_wait);
    atomic_fetch_sub(&waiting, 1);
    waited = now() - since;
    atomic_fetch_add(&waited_for, waited);
    while (waited > longest && !atomic_compare_exchange_weak(&longest_wait, &longest, waited)) {}
}
static void wait_once(u32 closing) {
    if (!closing) return;
    if (reader && !atomic_load(&for_a_stop)) hurry_reader();
    WaitOnAddress(&core_gate, &closing, sizeof closing, INFINITE);
}
void core_wait_at_gate(void) {
    u64 since = begin_to_wait();
    for (u32 closing; (closing = atomic_load(&core_gate));) wait_once(closing);
    has_waited(since);
}

u32 core_reading_now(void) { return core_own && atomic_load(&core_own->inside) ? atomic_load(&reads_behind) : atomic_load(&core_gate); }
void core_wait_until_read(u32 closing) {
    if (!closing || atomic_load(&core_gate) != closing) return;
    u64 since = begin_to_wait();
    while (atomic_load(&core_gate) == closing) wait_once(closing);
    has_waited(since);
}

enum { FLUSHES = 16, ROUNDS = 8, GAP = 700, CLOSE_BY = 5000, NOTICES_WITHIN = 200000, UP_WITHIN_MS = 20 };
typedef struct Felt { __declspec(align(64)) _Atomic(u64) began; _Atomic(u32) gaps, is_up; __declspec(align(64)) _Atomic(u32) is_over; } Felt;
static DWORD WINAPI feel(void *of) {
    Felt *felt = of;
    for (u64 last = __rdtsc(), at; !atomic_load_explicit(&felt->is_over, memory_order_relaxed); last = at) {
        at = __rdtsc();
        if (at - last <= GAP) continue;
        atomic_store_explicit(&felt->began, last, memory_order_relaxed);
        atomic_fetch_add(&felt->gaps, 1);
        atomic_store_explicit(&felt->is_up, 1, memory_order_relaxed);
        at = __rdtsc();
    }
    return 0;
}
static int feels_one(Felt *felt) {
    u32 before = atomic_load(&felt->gaps);
    u64 from = __rdtsc();
    while (__rdtsc() - from < 2 * CLOSE_BY) YieldProcessor();
    if (atomic_load(&felt->gaps) != before) return 0;
    from = __rdtsc();
    FlushProcessWriteBuffers();
    u64 to = __rdtsc();
    while (atomic_load(&felt->gaps) == before && __rdtsc() - to < NOTICES_WITHIN) YieldProcessor();
    u64 began = atomic_load(&felt->began);
    return atomic_load(&felt->gaps) != before && began + CLOSE_BY > from && began < to + CLOSE_BY;
}
static int flush_is_felt(void) {
    Felt felt = {0};
    HANDLE thread = CreateThread(NULL, 0, feel, &felt, 0, NULL);
    if (!thread) return 0;
    int is_felt = 0;
    SetThreadPriority(thread, THREAD_PRIORITY_HIGHEST);
    for (u64 since = GetTickCount64(); !atomic_load(&felt.is_up) && GetTickCount64() - since < UP_WITHIN_MS;) { FlushProcessWriteBuffers(); SwitchToThread(); }
    for (u32 round = 0; round < ROUNDS && !is_felt; round++) {
        u32 times = 0;
        while (times < FLUSHES && feels_one(&felt)) times++;
        is_felt = times == FLUSHES;
    }
    atomic_store(&felt.is_over, 1);
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
    return is_felt;
}

static u32 close_gate(void) {
    u32 open = 0, closing = atomic_fetch_add(&closings, 2) | 1;
    return atomic_compare_exchange_strong(&core_gate, &open, closing) ? closing : 0;
}
static void open_gate(u32 closing) {
    if (closing && atomic_compare_exchange_strong(&core_gate, &closing, 0)) WakeByAddressAll(&core_gate);
}

static int others_inside(const Thread *held) {
    for (Thread *t = atomic_load(&core_threads); t; t = t->next)
        if (t != held && atomic_load(&t->inside)) return 1;
    return 0;
}
static int may_read(void) { return atomic_load(&admitted) && !atomic_load(&core_stopped); }
static int writers_are_out(u32 placement) {
    const Thread *held = placement == HELD ? stands_still : NULL;
    if (held && atomic_load(&held->inside) & HALFWAY) return 0;
    FlushProcessWriteBuffers();
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    u64 patience = (u64)second.QuadPart / 500, begun = now(), hinders_since = placement == HELD ? begun : 0;
    for (u32 nobody = 0; others_inside(held);) {
        u64 at = now();
        if (placement == BESIDE && atomic_load(&kept_waiting)) return 0;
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
static void lower_own(int priority) { if (priority != THREAD_PRIORITY_ERROR_RETURN) SetThreadPriority(GetCurrentThread(), priority); }
static __declspec(thread) int is_counted, own_priority;
static void calm_down(void) {
    if (!is_counted) return;
    is_counted = 0;
    lower_own(own_priority);
    atomic_fetch_sub(&raised_now, 1);
    WakeByAddressAll(&raised_now);
}
static void slow_down(void) {
    core_readers_beside(atomic_load(&game_runs_on));
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
    if ((atomic_load(&core_gate) || atomic_load(&kept_waiting)) && core_waiting()) hurry_reader();
    core_reach(AT_LOWERED);
}

void core_reading_is_over(void) {
    u32 closing = atomic_exchange(&reads_behind, 0);
    if (!closing) return;
    core_world_is_read();
    atomic_store(&telling, 1);
    open_gate(closing);
    if (is_reader) slow_down(); else calm_down();
}
static void has_told(void) { if (atomic_exchange(&telling, 0)) WakeByAddressAll(&telling); }

extern u32 core_read(Capture *capture);
static int read_hour(u32 placement) {
    u32 phase = core_phase, closing = atomic_load(&core_gate);
    int taken = 0;
    Capture capture;
    core_phase = P_ACQUISITION;
    if (placement == HELD) core_readers_hurry(); else core_readers_beside(atomic_load(&game_runs_on));
    if (placement == BESIDE && core_waiting()) core_readers_hurry();
    core_reach(AT_GATE);
    if (!writers_are_out(placement)) {
        atomic_fetch_add(&refused, 1);
    } else if (core_capture(placement, &capture)) {
        core_attempted_hour = capture.hour;
        atomic_store(&reads_behind, closing);
        u32 answer = core_answer(core_read, &capture, "reading an hour");
        atomic_store(&reads_behind, 0);
        core_attempted_hour = NO_HOUR;
        core_frame_settle(answer, &capture);
        if (answer != NOTHING) atomic_fetch_add(&reads[placement], 1);
        if (answer != NOTHING && placement == BESIDE) core_read_away();
        taken = 1;
    }
    core_phase = phase;
    open_gate(closing);
    return taken;
}

void core_gate_take(void) {
    u32 closing = close_gate();
    if (!closing) {
        begin_to_wait();
        while (!(closing = close_gate())) wait_once(atomic_load(&core_gate));
        atomic_fetch_sub(&waiting, 1);
    }
    atomic_store(&for_a_stop, closing);
    for (u32 some; (some = atomic_load(&raised_now));) WaitOnAddress(&raised_now, &some, sizeof some, INFINITE);
}
void core_gate_give(void) { open_gate(atomic_exchange(&for_a_stop, 0)); }

static u32 hour_waits(void) { return atomic_load(&core_hour_waits); }
static u32 world_waits(void) { return atomic_load(&core_world_waits); }
static void ask_reader(u32 how) {
    atomic_store(&game_runs_on, core_processor());
    atomic_store(&work, how);
    WakeByAddressSingle(&work);
}
static void read_beside(void) { ask_reader(READ_BESIDE); }
static void read_held(void) {
    u32 closing = atomic_load(&core_gate);
    stands_still = core_own;
    if (!reader) { read_hour(HELD); has_told(); return; }
    u64 since = begin_to_wait();
    ask_reader(READ_HELD);
    while (atomic_load(&core_gate) == closing) wait_once(closing);
    has_waited(since);
}
static int close_and(void (*reads)(void), u32 (*waits)(void)) {
    if (!waits() || !may_read()) return 0;
    int wanted = 0;
    atomic_fetch_add(&raised_now, 1);
    is_counted = 1;
    own_priority = THREAD_PRIORITY_ERROR_RETURN;
    if (!atomic_load(&core_gate) && !atomic_load(&telling)) {
        own_priority = raise_own();
        u32 closing = close_gate();
        wanted = closing && may_read() && waits() && !atomic_load(&telling);
        if (wanted) reads(); else open_gate(closing);
    }
    calm_down();
    return wanted;
}
void core_batch_left(void) {
    if (!atomic_load(&batches_seen)) return;
    void (*reads)(void) = reader ? read_beside : read_held;
    if (!close_and(reads, hour_waits)) close_and(reads, world_waits);
}
void core_update_left(void) { if (!atomic_load(&batches_seen)) close_and(read_held, hour_waits); }
static void read_in_time(u32 (*waits)(void)) {
    if (!waits() || !may_read()) return;
    if (atomic_load(&telling)) {
        atomic_fetch_add(&kept_waiting, 1);
        u64 since = begin_to_wait();
        for (u32 yes = 1; atomic_load(&telling);) {
            if (reader) hurry_reader();
            if (!WaitOnAddress(&telling, &yes, sizeof yes, core_patience())) break;
        }
        has_waited(since);
        atomic_fetch_sub(&kept_waiting, 1);
    }
    close_and(read_held, waits);
}
void core_read_before_update(void) {
    read_in_time(hour_waits);
    read_in_time(core_world_unread);
}

static int goes_on(void) {
    if (!atomic_load(&batches_seen) || atomic_load(&kept_waiting) || !may_read() || !(hour_waits() || world_waits())) return 0;
    hurry_reader();
    u32 closing = close_gate();
    int wanted = closing && may_read() && (hour_waits() || world_waits());
    int taken = wanted && read_hour(BESIDE);
    if (!wanted) open_gate(closing);
    slow_down();
    return taken;
}
static DWORD WINAPI run_reader(void *unused) {
    (void)unused;
    is_reader = 1;
    for (;;) {
        u32 idle = ASLEEP, asked = atomic_load(&work);
        if (asked == STOP) return 0;
        if (asked == ASLEEP) { WaitOnAddress(&work, &idle, sizeof idle, INFINITE); continue; }
        atomic_store(&work, ASLEEP);
        core_keep_away(atomic_load(&game_runs_on));
        int taken = read_hour(asked == READ_HELD ? HELD : BESIDE);
        slow_down();
        while (taken) taken = goes_on();
        has_told();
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
u32 core_reader_start(void) {
    if (flush_is_felt()) atomic_store(&core_fences, 0);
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
u32 core_telling(void) { return atomic_load(&telling); }
u32 core_unread(void) { return core_hours_unread() || atomic_load(&core_gate) || core_telling(); }
enum { GONE_PATIENCE = 2000 };
DWORD core_patience(void) { return atomic_load(&core_gone) ? GONE_PATIENCE : INFINITE; }
void core_reader_stop(void) {
    atomic_store(&admitted, 0);
    for (u64 since = GetTickCount64(); atomic_load(&core_gate) || core_telling(); Sleep(1)) {
        if (!atomic_load(&core_gone) || GetTickCount64() - since <= GONE_PATIENCE) continue;
        open_gate(atomic_load(&core_gate));
        has_told();
    }
    if (reader) end_reader(core_patience());
}
void core_reader_close(void) { if (reader) CloseHandle(reader); }
void core_gate_ends(void) {
    atomic_store(&admitted, 0);
    atomic_store(&core_watching, 0);
    atomic_store(&core_gate, 0);
    atomic_store(&telling, 0);
}

typedef struct GateReport { u64 beside, held, refused, longest_wait, waited, admitted, batches_seen, away, away_failures, fences; } GateReport;
extern _Atomic(u64) core_away_captures, core_away_failures;
void core_gate_report(GateReport *out) {
    *out = (GateReport){atomic_load(&reads[BESIDE]), atomic_load(&reads[HELD]), atomic_load(&refused), atomic_load(&longest_wait), atomic_load(&waited_for),
        core_admitted(), atomic_load(&batches_seen), atomic_load(&core_away_captures), atomic_load(&core_away_failures), atomic_load(&core_fences)};
}
