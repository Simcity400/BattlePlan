#include "core.h"
#include "ledger.h"
#include "../../../pkg/collector/native/list.h"

static _Atomic(u32) closings, for_a_stop, waiting, admitted, batches_seen;
static _Atomic(u32) turns, served, serves, asked, answered;
static u32 answers;

static _Atomic(u32) work, wants_held, wants_beside, game_runs_on, is_over, is_calm, crews_hurry;
static HANDLE reader, stirs, alarm;
#if defined(_WIN32) && !defined(__clang__)
WIN_TLS_STORAGE_LOCAL(collector_is_reader, 4, ".long 0")
WIN_TLS_PTR(int, collector_is_reader)
#define is_reader (*win_tls_at_collector_is_reader())
#else
static __declspec(thread) int is_reader;
#endif
static _Atomic(u64) reads[2], refused, late_hours, longest_wait, waited_for, shut_since, shut_for, longest_shut;
static _Atomic(u32) telling, kept_waiting;
static Thread *_Atomic stands_still;
static _Atomic(u32) reads_behind, looks_at_writers, is_last, reads_past;
static _Atomic(u32) goes_without, waits_once_more, cut_short;
static _Atomic(u64) times_without, moves;
static int is_torn;
static _Atomic(u64) half_done;

static u64 now(void) { LARGE_INTEGER t; QueryPerformanceCounter(&t); return (u64)t.QuadPart; }

u32 core_waiting(void) { return atomic_load(&waiting); }
HANDLE core_reader(void) { return reader; }

static void raise_reader(void) { SetThreadPriority(reader, THREAD_PRIORITY_HIGHEST); }
static void rise(void) {
    if (!atomic_exchange(&is_calm, 0)) return;
    core_side_rises(BY_THE_NEXT_HOUR);
    raise_reader();
}
static void hurry_reader(void) {
    rise();
    if (!atomic_exchange(&crews_hurry, 1)) core_readers_hurry();
}
static void crews_beside(void) {
    core_readers_beside(atomic_load(&game_runs_on));
    atomic_store(&crews_hurry, 0);
}
static void crews_rest(void) {
    core_readers_rest();
    atomic_store(&crews_hurry, 0);
}
void core_moves(void) { atomic_fetch_add_explicit(&moves, 1, memory_order_relaxed); }
static u64 moves_now(void) { return atomic_load_explicit(&moves, memory_order_relaxed) + list_done(); }
typedef struct Wait { u64 since, looked, moves, ran, silent, idle, most_ms; int is_halfway; } Wait;
static Wait begin_to_wait(void) {
    u64 since = now();
    core_moment_waits(since);
    atomic_fetch_add(&waiting, 1);
    if (atomic_load(&looks_at_writers)) SetEvent(stirs);
    return (Wait){.since = since, .looked = since, .moves = moves_now()};
}
static u64 add_time(u64 since, _Atomic(u64) *all, _Atomic(u64) *most) {
    u64 end = now(), took = end - since, longest = atomic_load(most);
    atomic_fetch_add(all, took);
    while (took > longest && !atomic_compare_exchange_weak(most, &longest, took)) {}
    return end;
}
static void has_waited(const Wait *w) {
    atomic_fetch_sub(&waiting, 1);
    core_moment_waited(w->since, add_time(w->since, &waited_for, &longest_wait));
}
static void next_turn(void) {
    atomic_fetch_add(&turns, 1);
    for (Thread *t = atomic_load(&core_threads); t; t = t->next)
        if (atomic_exchange(&t->sleeps, 0)) SetEvent(t->wakes);
}
enum { LOOKS_AGAIN_MS = 10 };
static void sleep_until_next(u32 turn, DWORD most) {
    Thread *own = core_own;
    if (!own) { Sleep(1); return; }
    atomic_store(&own->sleeps, 1);
    int sleeps = atomic_load(&turns) == turn;
    if (sleeps && reader && !is_reader && !atomic_load(&for_a_stop)) {
        sleeps = WaitForSingleObject(own->wakes, LOOKS_AGAIN_MS) == WAIT_TIMEOUT && atomic_load(&turns) == turn;
        if (sleeps) raise_reader();
    }
    if (sleeps) WaitForSingleObject(own->wakes, most);
    atomic_store(&own->sleeps, 0);
}
static void call_helpers(void) { core_moves(); if (core_waiting()) next_turn(); }
enum { IS_SHUT_NOW = 1, OF_A_STOP = 2, CLOSINGS_APART = 4 };
static int is_shut_to_read(void) { u32 closing = atomic_load(&core_gate); return closing && !(closing & OF_A_STOP); }
enum { LOOKS_LATER_MS = 50 };
static int reader_stands(Wait *w) {
    enum { LONGEST_MS = 750, WHILE_IT_RUNS = 8, DOUBLED = 16, REAL_WORK_US = 3000 };
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    u64 ms = (u64)second.QuadPart / 1000, at = now(), since = at - w->looked;
    if (since < (w->most_ms ? LOOKS_AGAIN_MS : LOOKS_LATER_MS) * ms) return 0;
    u32 cut = atomic_load(&cut_short);
    u64 moved = moves_now(), ran = core_readers_ran(), step = since < 2 * LOOKS_LATER_MS * ms ? since : 2 * LOOKS_LATER_MS * ms, longest = w->most_ms ? w->most_ms * ms : LONGEST_MS * ms << (cut < DOUBLED ? cut : DOUBLED);
    w->silent = moved != w->moves ? 0 : w->silent + step;
    int has_worked = moved != w->moves || ran - w->ran >= REAL_WORK_US;
    w->idle = has_worked ? 0 : w->idle + step;
    if (has_worked) w->ran = ran;
    w->looked = at;
    w->moves = moved;
    if (!w->is_halfway && !w->most_ms && w->idle > longest / 2) { w->is_halfway = 1; core_stands_halfway(); }
    return w->idle > longest || w->silent > WHILE_IT_RUNS * longest;
}
enum { LAPSE_BEGINS = 1, HAS_LAPSED };
static void until_lapse_stands(void) { while (atomic_load(&core_lapsed) == LAPSE_BEGINS) Sleep(1); }
static void wake_reader(void);
static void go_without(void) {
    u32 closing = atomic_load(&core_gate), nobody = 0;
    if (!atomic_load(&goes_without)) atomic_store(&waits_once_more, 1);
    atomic_store(&goes_without, 1);
    if (closing && !(closing & OF_A_STOP)) {
        if (atomic_compare_exchange_strong(&core_lapsed, &nobody, LAPSE_BEGINS)) {
            atomic_fetch_add(&times_without, 1);
            core_stood();
            core_world_lapses();
            atomic_store(&core_lapsed, HAS_LAPSED);
        }
        until_lapse_stands();
        atomic_compare_exchange_strong(&core_gate, &closing, 0);
    }
    wake_reader();
    next_turn();
}
#ifdef REHEARSAL
void core_goes_without(void) { go_without(); }
#endif
static void help_or_wait(u32 turn, Wait *w) {
    if (list_help()) return;
    int has_end = w && reader && !is_reader && !(atomic_load(&core_gate) & OF_A_STOP);
    if (has_end && reader_stands(w)) { go_without(); return; }
    if (reader && !atomic_load(&for_a_stop)) hurry_reader();
    sleep_until_next(turn, has_end ? LOOKS_LATER_MS : core_patience());
}
void core_wait_at_gate(void) {
    Wait w = begin_to_wait();
    for (u32 turn; turn = atomic_load(&turns), atomic_load(&core_gate);) help_or_wait(turn, &w);
    has_waited(&w);
}

u32 core_reading_now(void) {
    u32 own = is_reader || (core_own && atomic_load(&core_own->inside)) ? atomic_load(&reads_behind) : 0;
    return own || (core_own && atomic_load(&core_own->inside)) ? own : atomic_load(&core_gate);
}
void core_wait_until_read(u32 closing) {
    if (!closing || atomic_load(&core_gate) != closing) return;
    Wait w = begin_to_wait();
    for (u32 turn; turn = atomic_load(&turns), atomic_load(&core_gate) == closing;) help_or_wait(turn, &w);
    has_waited(&w);
}

#ifdef _WIN32
enum { FLUSHES = 16, ROUNDS = 8, GAP = 700, CLOSE_BY = 5000, NOTICES_WITHIN = 200000, UP_WITHIN_MS = 20 };
typedef struct Felt { COLLECTOR_ALIGN(64) _Atomic(u64) began; _Atomic(u32) gaps, is_up; COLLECTOR_ALIGN(64) _Atomic(u32) is_over; } Felt;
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
#else
static int flush_is_felt(void) { return 1; }
#endif

static u32 close_gate(u32 whose) {
    u32 open = 0, closing = atomic_fetch_add(&closings, CLOSINGS_APART) | IS_SHUT_NOW | whose;
    if (whose == OF_A_STOP) atomic_store(&for_a_stop, closing);
    if (atomic_compare_exchange_strong(&core_gate, &open, closing)) return closing;
    if (whose == OF_A_STOP) atomic_store(&for_a_stop, 0);
    return 0;
}
static int open_gate(u32 closing) {
    if (is_reader && atomic_load(&core_gate) == closing) atomic_store(&answered, answers);
    if (!closing || !atomic_compare_exchange_strong(&core_gate, &closing, 0)) return 0;
    u64 since = atomic_exchange(&shut_since, 0);
    if (since) add_time(since, &shut_for, &longest_shut);
    if (atomic_exchange(&serves, 0)) atomic_fetch_add(&served, 1);
    next_turn();
    return 1;
}
static u32 close_in_time(void) {
    for (;;) {
        u32 turn = atomic_load(&turns), closing = close_gate(0);
        if (closing) { answers = atomic_load(&asked); return closing; }
        if (atomic_load(&core_gate)) sleep_until_next(turn, core_patience());
    }
}

static int others_inside(const Thread *held) {
    for (Thread *t = atomic_load(&core_threads); t; t = t->next)
        if (t != held && atomic_load(&t->inside)) return 1;
    return 0;
}
static int all_get_on(const Thread *held, f64 most_ns, int had_two_ticks) {
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        if (t == held || !atomic_load(&t->inside)) continue;
        int asleep = core_sleeps(t);
        if (asleep > 0 || (asleep < 0 && had_two_ticks) || !core_gets_on(t, most_ns)) return 0;
    }
    return 1;
}
static void help_them_out(const Thread *held) {
    for (Thread *t = atomic_load(&core_threads); t; t = t->next)
        if (t != held && !t->helped && atomic_load(&t->inside)) core_help_out(t);
}
void core_writer_left(void) { if (atomic_load(&looks_at_writers)) SetEvent(stirs); }
static void until_somebody_stirs(u64 us) {
    enum { UNITS_PER_US = 10 };
    LARGE_INTEGER then = {.QuadPart = -(i64)(us * UNITS_PER_US)};
    HANDLE both[] = {stirs, alarm};
    if (!stirs) SwitchToThread();
    else if (!us || !alarm || !SetWaitableTimer(alarm, &then, 0, NULL, NULL, FALSE)) WaitForSingleObject(stirs, 1);
    else WaitForMultipleObjects(ARRAYSIZE(both), both, FALSE, INFINITE);
}
enum { STARVED = 16 };
static int may_read(void) { return atomic_load(&admitted) && !atomic_load(&core_stopped) && !atomic_load(&core_lapsed); }
enum { STILL_IN, ALL_OUT, PAST_THEM };
static _Atomic(u32) passes_by;
static u32 look_for_writers(u32 placement, const Thread *held) {
    enum { US = 1000000, LOOKS_US = 500 };
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    u64 patience = (u64)second.QuadPart / 500, most = (u64)second.QuadPart / 1000 * core_two_ticks(), longest = STARVED * most < (u64)second.QuadPart / 2 ? STARVED * most : (u64)second.QuadPart / 2, hinders_since = placement == HELD ? now() : 0;
    f64 most_ns = (f64)core_two_ticks() * US;
    for (;;) {
        core_pause_others(held, 0);
        if (!others_inside(held)) return ALL_OUT;
        if (placement == BESIDE && (atomic_load(&kept_waiting) || atomic_load(&passes_by))) return STILL_IN;
        help_them_out(held);
        u64 at = now();
        if (!hinders_since && (core_waiting() || !may_read())) hinders_since = at;
        u64 hinders = hinders_since ? at - hinders_since : 0;
        if (hinders > patience && (hinders > longest || !all_get_on(held, most_ns, hinders >= most))) return STILL_IN;
        if (others_inside(held)) until_somebody_stirs(hinders_since ? LOOKS_US : 0);
    }
}
static int inside_callback(const Thread *held) {
    for (Thread *t = atomic_load(&core_threads); t; t = t->next)
        if (t != held && atomic_load(&t->in_callback)) return 1;
    return 0;
}
static int can_pass(const Thread *held) {
    atomic_store(&reads_past, 1);
    FlushProcessWriteBuffers();
    if (!inside_callback(held)) return may_read();
    u64 since = GetTickCount64();
    DWORD ticks = core_two_ticks();
    while (inside_callback(held)) {
        if (!may_read()) return 0;
        if (GetTickCount64() - since >= ticks) { go_without(); return 0; }
        until_somebody_stirs(500);
    }
    return may_read();
}
static u32 writers_are_out(u32 placement) {
    const Thread *held = placement == HELD ? atomic_load(&stands_still) : NULL;
    int halfway = held && (atomic_load(&held->inside) & HALFWAY || held->halfway), last = atomic_load(placement == HELD ? &is_last : &passes_by);
    if (halfway && !last) return STILL_IN;
    atomic_store(&looks_at_writers, 1);
    FlushProcessWriteBuffers();
    u32 out = look_for_writers(placement, held);
    if (last && (halfway || out == STILL_IN)) out = can_pass(held) ? PAST_THEM : STILL_IN;
    atomic_store(&looks_at_writers, 0);
    core_helped_out();
    return out;
}
u32 core_reads_past(const Thread *t) { return atomic_load(&reads_past) && t != atomic_load(&stands_still); }

static int somebody_needs_it(void) { return (atomic_load(&core_gate) || atomic_load(&kept_waiting) || atomic_load(&core_hour_waits) || atomic_load(&core_world_waits)) && core_waiting(); }
static void slow_down(void) {
    crews_rest();
    core_may_go_anywhere();
    atomic_store(&is_calm, 1);
    core_side_gives_way();
    if (somebody_needs_it()) { raise_reader(); hurry_reader(); }
    core_reach(AT_LOWERED);
}

u32 core_reading_is_over(void) {
    u32 closing = atomic_exchange(&reads_behind, 0);
    if (!closing) return !is_torn;
    int is_one_world = core_world_is_read();
    core_reach(AT_OVER);
    atomic_store(&telling, 1);
    is_torn = !open_gate(closing) || !is_one_world;
    if (is_reader) slow_down();
    return !is_torn;
}
static void has_told(void) {
    if (!atomic_exchange(&telling, 0)) return;
    core_moment_told();
    core_heap_hour();
    if (is_reader) crews_rest();
    next_turn();
}

extern u32 core_read(Capture *capture);
static void read_hour(u32 placement, u32 closing) {
    u32 phase = core_phase;
    Capture capture;
    core_phase = P_ACQUISITION;
    atomic_store(&shut_since, now());
    core_side_rises(BY_THE_GATE);
    crews_beside();
    if ((placement == HELD || core_waiting()) && !atomic_exchange(&crews_hurry, 1)) core_readers_hurry();
    core_reach(AT_GATE);
    u32 out = writers_are_out(placement);
    core_moves();
    core_attempted_hour = core_hour_waiting();
    if (out != STILL_IN && core_wrote_since()) core_hour_is_late(LATE);
    if (out == PAST_THEM) { core_hour_is_late(HALF_DONE); core_mark_everything(); }
    if (out == STILL_IN) {
        atomic_fetch_add(&refused, 1);
        if (placement == BESIDE && atomic_load(&kept_waiting)) answers = atomic_load(&answered);
    } else if (is_torn = 0, core_events_cut(), core_notes_play() && (core_events_number(), core_passes_look(), core_capture(placement, &capture))) {
        core_attempted_hour = capture.hour;
        atomic_store(&reads_behind, closing);
        core_reading_begins();
        u32 answer = core_try(core_read, &capture, "reading an hour");
        int is_broken = !answer && !core_is_gone() && core_outlives_reading("reading an hour");
        if (is_broken) answer = core_frame_is_staged() ? STAGED : UNREADABLE;
        else answer = core_reading_settle_answer(answer, is_torn);
        atomic_store(&reads_behind, 0);
        core_attempted_hour = NO_HOUR;
        if (is_torn || (atomic_load(&core_gate) != closing && !atomic_load(&telling))) answer = answer ? UNREADABLE : answer;
        core_frame_settle(answer, &capture);
        if (is_broken) core_hour_is_broken();
        if (answer == STAGED || answer == NOTHING) atomic_store(&cut_short, 0);
        if (answer != NOTHING) atomic_fetch_add(&reads[placement], 1);
        if (answer == STAGED && capture.late) { atomic_fetch_add(&late_hours, 1); core_side_was_late(); }
        if (answer == STAGED && capture.late == HALF_DONE) atomic_fetch_add(&half_done, 1);
        if (answer != NOTHING && placement == BESIDE) core_read_away();
    }
    core_attempted_hour = NO_HOUR;
    core_phase = phase;
    if (atomic_exchange(&reads_past, 0)) core_mark_everything();
    open_gate(closing);
}

void core_gate_take(void) {
    u32 closing = close_gate(OF_A_STOP);
    if (!closing) {
        begin_to_wait();
        for (u32 turn; turn = atomic_load(&turns), !(closing = close_gate(OF_A_STOP));) if (atomic_load(&core_gate)) help_or_wait(turn, NULL);
        atomic_fetch_sub(&waiting, 1);
    }
}
u32 hooks_gate_closed(void) { return (atomic_load(&core_gate) & OF_A_STOP) != 0; }
void core_gate_give(void) { open_gate(atomic_exchange(&for_a_stop, 0)); }

static u32 hour_waits(void) { return atomic_load(&core_hour_waits); }
static u32 world_waits(void) { return atomic_load(&core_world_waits); }
static u32 anything_waits(void) { return hour_waits() || world_waits() || core_notes_wait(); }
static void wake_reader(void) {
    atomic_store(&work, 1);
    WakeByAddressSingle(&work);
}
static void ask_reader(_Atomic(u32) *wants) {
    atomic_store(&game_runs_on, core_processor());
    atomic_store(wants, 1);
    rise();
    wake_reader();
}
static int has_room_to_read(void) {
    enum { DEEPEST_SEEN = 1236 << 10 };
    if (!core_reach(AT_STACK) && core_stack_left() >= 2 * DEEPEST_SEEN) return 1;
    core_stop(FAILED, "reading an hour", "no thread of ours can read, and the game's own has too little left of its stack");
    return 0;
}
static void comes_back(void);
static void read_alone(u32 (*waits)(void)) {
    if (waits() && may_read() && !has_room_to_read()) return;
    u32 closing = close_gate(0);
    if (closing && may_read() && waits() && !atomic_load(&telling)) { read_hour(HELD, closing); has_told(); } else open_gate(closing);
    if (closing && atomic_load(&core_lapsed)) comes_back();
}
static int leaves_unread(void) {
    if (!atomic_load(&goes_without)) return 0;
    if (atomic_exchange(&wants_held, 0)) return 1;
    atomic_store(&stands_still, NULL);
    if (is_shut_to_read()) go_without();
    return 1;
}
static void read_held(u32 (*waits)(void)) {
    Thread *own = core_own;
    core_short_off(own);
    own->halfway = core_within_note(own);
    atomic_store(&stands_still, own);
    if (reader) {
        Wait w = begin_to_wait();
        u32 ticket = atomic_load(&served);
        ask_reader(&wants_held);
        for (u32 turn; turn = atomic_load(&turns), atomic_load(&served) == ticket && !leaves_unread();) help_or_wait(turn, &w);
        has_waited(&w);
    } else {
        read_alone(waits);
    }
    if (atomic_load(&own->in_batch)) core_short_on(own);
}
int core_may_stand_aside(const Thread *t) {
    return reader && atomic_load(&batches_seen) && may_read() && atomic_load(&t->in_batch) && !core_hour_goes_on(t) && !core_within_note(t);
}
static int is_answered(u32 question) { return (i32)(atomic_load(&answered) - question) >= 0; }
static u32 ask(void) { return atomic_fetch_add(&asked, 1) + 1; }
void core_batch_left(void) {
    if (!atomic_load(&batches_seen) || !may_read()) { if (hour_waits()) core_hour_is_over(); return; }
    if (!anything_waits()) return;
    if (reader) ask();
    if (hour_waits()) core_hour_is_over();
    if (reader) ask_reader(&wants_beside);
    else if (!atomic_load(&telling)) read_held(anything_waits);
}
static int is_away(void) { return (atomic_load(&goes_without) || atomic_load(&core_lapsed)) && atomic_load(&admitted) && !atomic_load(&core_stopped) && !core_is_gone(); }
static void until_it_is_back(void) {
    enum { WITHOUT_A_STEP_MS = 100 };
    if (!reader || !is_away() || !atomic_exchange(&waits_once_more, 0)) return;
    Wait w = begin_to_wait();
    w.most_ms = WITHOUT_A_STEP_MS;
    w.ran = core_readers_ran();
    hurry_reader();
    for (u32 turn; turn = atomic_load(&turns), is_away() && !reader_stands(&w);) sleep_until_next(turn, 0);
    has_waited(&w);
}
static void read_in_time(u32 (*waits)(void), int last) {
    if (!waits() || !may_read() || atomic_load(&goes_without)) return;
    atomic_fetch_add(&kept_waiting, 1);
    do {
        if (atomic_load(&telling)) {
            Wait w = begin_to_wait();
            for (u32 turn; turn = atomic_load(&turns), atomic_load(&telling) && !atomic_load(&goes_without);) help_or_wait(turn, &w);
            has_waited(&w);
        }
        if (atomic_load(&core_gate)) core_wait_at_gate();
        if (last) atomic_store(&is_last, 1);
        if (waits() && may_read() && !atomic_load(&goes_without)) read_held(waits);
        if (last) atomic_store(&is_last, 0);
    } while (last && waits() && may_read() && !atomic_load(&goes_without));
    atomic_fetch_sub(&kept_waiting, 1);
}
void core_update_left(void) {
    if (atomic_load(&batches_seen) || !hour_waits() || !may_read()) return;
    read_in_time(hour_waits, 0);
    if (hour_waits()) core_hour_is_late(LATE);
}
static int must_wait(u32 question) { return !is_answered(question) && (hour_waits() || world_waits()) && may_read() && !atomic_load(&goes_without); }
u32 core_wait_for_hour(u32 is_batch) {
    if (!atomic_load(&batches_seen) || !may_read()) return 0;
    if (!reader) {
        if (is_batch) read_in_time(hour_waits, 0);
        return 0;
    }
    u32 question = is_batch ? ask() : atomic_load(&asked);
    if (!must_wait(question)) return 0;
    Wait w = begin_to_wait();
    ask_reader(&wants_beside);
    for (u32 turn; turn = atomic_load(&turns), must_wait(question);) help_or_wait(turn, &w);
    has_waited(&w);
    return 1;
}
void core_read_before_update(void) {
    until_it_is_back();
    read_in_time(hour_waits, 1);
    read_in_time(core_world_unread, 0);
}
void core_read_before_load(void) {
    until_it_is_back();
    read_in_time(hour_waits, 1);
}

static void read_beside(void) {
    u32 question = atomic_load(&asked);
    if (is_answered(question)) return;
    if (atomic_load(&batches_seen) && !atomic_load(&kept_waiting) && may_read() && anything_waits()) {
        u32 closing = close_in_time();
        if (may_read() && anything_waits()) read_hour(BESIDE, closing); else open_gate(closing);
        return;
    }
    atomic_store(&answered, question);
    if (core_waiting()) next_turn();
}
static void read_for_them(void) {
    u32 closing = close_in_time();
    atomic_store(&serves, 1);
    if (may_read() && atomic_load(&stands_still)) read_hour(HELD, closing); else open_gate(closing);
}
static void comes_back(void) {
    int was_away = atomic_exchange(&goes_without, 0);
    if (!atomic_load(&core_lapsed)) { if (was_away) next_turn(); return; }
    until_lapse_stands();
    atomic_fetch_add(&cut_short, 1);
    atomic_store(&serves, 0);
    atomic_store(&shut_since, 0);
    atomic_store(&answered, atomic_load(&asked));
    core_step("reading_cut_short: the game went on without it", NULL, (i64)atomic_load(&times_without));
    core_tell_what_stood();
    core_world_resumes();
    next_turn();
}
static DWORD WINAPI run_reader(void *unused) {
    (void)unused;
    is_reader = 1;
    for (;;) {
        core_side = SIDE_HIGH;
        if (!atomic_exchange(&work, 0)) { core_waits_idle(&work, 0, INFINITE); continue; }
        if (atomic_load(&is_over)) break;
        core_keep_away(atomic_load(&game_runs_on));
        if (atomic_exchange(&wants_held, 0)) { read_for_them(); has_told(); }
        if (atomic_exchange(&wants_beside, 0)) { read_beside(); has_told(); core_reach(AT_TOLD); }
        comes_back();
        atomic_store(&is_calm, 0);
        raise_reader();
        core_keep_away(atomic_load(&game_runs_on));
    }
    return 0;
}

static int end_reader(DWORD patience) {
    atomic_store(&is_over, 1);
    wake_reader();
    int has_ended = WaitForSingleObject(reader, patience) == WAIT_OBJECT_0;
    atomic_fetch_add(&served, 1);
    next_turn();
    return has_ended;
}
static int can_be_raised(void) {
    SetThreadPriority(reader, THREAD_PRIORITY_HIGHEST);
    return GetThreadPriority(reader) != THREAD_PRIORITY_NORMAL;
}
static void held_up(void) { core_side_rises(BY_A_LOCK); }
u32 core_reader_start(void) {
    enum { SHARP = 2 };
    if (flush_is_felt()) atomic_store(&core_fences, 0);
    stirs = CreateEventW(NULL, FALSE, FALSE, NULL);
    alarm = CreateWaitableTimerExW(NULL, NULL, SHARP, TIMER_ALL_ACCESS);
    core_cores_read();
    core_crews_begin();
    list_calls(call_helpers);
    void slots_turn_away(void (*how)(void));
    slots_turn_away(core_turn_away);
    void slots_when_held_up(void (*pauses)(void), void (*waits)(void), void (*waited)(void));
    slots_when_held_up(held_up, core_side_waits, core_side_waited);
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
static int can_be_asked(void) { return reader && atomic_load(&batches_seen); }
static void ask_once_more(void) {
    if (!is_answered(atomic_load(&asked))) return;
    ask();
    atomic_store(&wants_beside, 1);
    rise();
    wake_reader();
}
static void gives_up(const char *why) { core_step("last_hour_given_up: ", why, -1); }
void core_read_to_the_end(void) {
    enum { SOON = 250, TELL_AGAIN = 10000, ASKS_EVERY = 20, UNADMITTED = 1000, NOBODY_READS = 10000, STANDS = 2000, HANGS = 30000, ENDLESS = 600000, TRIES = 3 };
    u64 since = GetTickCount64(), looks_at = since + SOON, tells_at = looks_at, asks_at = since, until = 0, ran = 0, moved_at = since, ready_at = since, tries = core_last_hour().tries, refusals = 0;
    u32 has_moved = 1;
    for (; !atomic_load(&core_stopped) && !core_is_called_off() && !core_is_gone(); Sleep(1)) {
        LastHour hour = core_last_hour();
        u64 at = GetTickCount64();
        int is_busy = atomic_load(&core_gate) || atomic_load(&telling);
        if (!hour.comes && !is_busy) break;
        if (at - since >= ENDLESS) { gives_up("the game has not come out of it"); break; }
        if (!core_admitted()) {
            if (!until || atomic_load(&telling)) until = at + UNADMITTED;
            if (at >= until) break;
            continue;
        }
        int is_ready = hour.can_be_read && !is_busy;
        u64 in_vain = hour.tries - tries + (atomic_load(&passes_by) ? atomic_load(&refused) - refusals : 0);
        if (is_ready && in_vain >= TRIES) { gives_up("it could not be read"); break; }
        if (!can_be_asked()) {
            if (!until || !is_ready) until = at + NOBODY_READS;
            if (at >= until) { gives_up("nobody can read it while the game stands still"); break; }
        } else if (is_ready && at >= asks_at) {
            ask_once_more();
            asks_at = at + ASKS_EVERY;
        }
        if (at < looks_at) continue;
        u64 had_run = ran;
        looks_at = at + SOON;
        ran = core_inside_ran();
        if (ran != had_run) has_moved = 1;
        if (ran != had_run) moved_at = at;
        if (!hour.can_be_read) ready_at = at;
        if (hour.is_in_game && at - moved_at >= HANGS) { gives_up("the game stands still in the middle of it"); break; }
        if (!atomic_load(&passes_by) && at - moved_at >= STANDS && at - ready_at >= STANDS) {
            refusals = atomic_load(&refused);
            atomic_store(&passes_by, 1);
        }
        if (at < tells_at) continue;
        tells_at = at + TELL_AGAIN;
        if (has_moved) core_step("last_hour_awaited", NULL, (i64)(at - since));
        has_moved = 0;
    }
    atomic_store(&passes_by, 0);
    core_step("final_hour_read", NULL, core_last_hour().is_read);
}
enum { GONE_PATIENCE = 2000 };
DWORD core_patience(void) { return atomic_load(&core_gone) ? GONE_PATIENCE : INFINITE; }
int core_reader_stop(void) {
    atomic_store(&admitted, 0);
    next_turn();
    for (u64 since = GetTickCount64(); atomic_load(&core_gate) || core_telling(); Sleep(1)) {
        if (!atomic_load(&core_gone) || GetTickCount64() - since <= GONE_PATIENCE) continue;
        open_gate(atomic_load(&core_gate));
        has_told();
    }
    int has_ended = !reader || end_reader(core_patience());
    atomic_store(&core_lapsed, 0);
    return has_ended;
}
void core_reader_close(void) { if (reader) core_let_go(reader); if (stirs) core_let_go(stirs); if (alarm) core_let_go(alarm); list_ends(); }
void core_gate_ends(void) {
    atomic_store(&admitted, 0);
    atomic_store(&core_watching, 0);
    atomic_store(&core_gate, 0);
    atomic_store(&telling, 0);
    atomic_fetch_add(&served, 1);
}

typedef struct GateReport { u64 beside, held, refused, longest_wait, waited, admitted, batches_seen, away, away_failures, shut, longest_shut, late, half_done, fences, without, broken; } GateReport;
extern _Atomic(u64) core_away_captures, core_away_failures;
void core_gate_report(GateReport *out) {
    *out = (GateReport){atomic_load(&reads[BESIDE]), atomic_load(&reads[HELD]), atomic_load(&refused), atomic_load(&longest_wait), atomic_load(&waited_for),
        core_admitted(), atomic_load(&batches_seen), atomic_load(&core_away_captures), atomic_load(&core_away_failures), atomic_load(&shut_for), atomic_load(&longest_shut), atomic_load(&late_hours), atomic_load(&half_done), atomic_load(&core_fences), atomic_load(&times_without), core_readings_broken()};
}
