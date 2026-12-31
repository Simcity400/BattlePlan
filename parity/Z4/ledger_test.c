#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <pthread.h>
#include <sched.h>
#include <stdlib.h>
#include <unistd.h>
#include "../../apps/collector/native/ledger.c"

__declspec(thread) Thread *core_own;
_Atomic(Thread *) core_threads;
__declspec(thread) u64 core_anchor;
__declspec(thread) u32 core_refused_while_running;
__declspec(thread) u64 core_refused_bytes;
_Atomic(u32) core_was_refused, core_gone;
__declspec(thread) u32 core_phase;
__declspec(thread) i64 core_attempted_hour = NO_HOUR;
static char last_step[256];
static i64 last_step_count;
static int step_calls;
void core_step(const char *step, const char *more, i64 count) {
    snprintf(last_step, sizeof last_step, "%s%s", step ? step : "", more ? more : "");
    last_step_count = count;
    step_calls++;
}
static char status[4096];
static int bad_witness;
u32 core_file_write(u32 file, const uint8_t *text, size_t length) {
    if (file != STATUS_FILE || length >= sizeof status) return 0;
    memcpy(status, text, length);
    status[length] = 0;
    return 1;
}
void core_panicked(const char *what, const char *text) { (void)what; (void)text; }
int blood_cdylib_last_trap(void) { return 1; }
static const char *trap_msg = "a different failure";
const char *blood_last_trap_msg(void) { return trap_msg; }
u32 core_ask(void *function, void *argument, u64 *anchor) {
    u64 prev = *anchor;
    *anchor = (u64)(uintptr_t)&prev;
    u32 answer = ((u32 (*)(void *))function)(argument);
    *anchor = prev;
    return answer;
}
static u32 recovered(void *unused) {
    (void)unused;
    core_refused_bytes = 128;
    core_refused_while_running = 1;
    atomic_store(&core_was_refused, 1);
    return 1;
}
static u32 another_trap(void *unused) { (void)unused; return 0; }
static u32 nested_ok(void *unused) { (void)unused; return 1; }
static u32 outer_refused_then_nested_then_traps(void *unused) {
    (void)unused;
    core_refused_bytes = 256;
    core_refused_while_running = 1;
    atomic_store(&core_was_refused, 1);
    core_try(nested_ok, NULL, "a nested call");
    return 0;
}
static u32 second_trap_check(void *unused) {
    (void)unused;
    trap_msg = "second trap in check";
    return 0;
}
static u32 second_trap_oom_check(void *unused) {
    (void)unused;
    core_refused_bytes = 512;
    core_refused_while_running = 1;
    atomic_store(&core_was_refused, 1);
    trap_msg = "second oom trap in check";
    return 0;
}
static int refuse_at, refuse_more, refusals;
void *core_zeroed(size_t size) {
    if (refuse_at && !--refuse_at) {
        refusals++;
        if (refuse_more) { refuse_more--; refuse_at = 1; }
        core_refused_bytes = size;
        core_refused_while_running = 1;
        atomic_store(&core_was_refused, 1);
        return NULL;
    }
    return calloc(1, size);
}
void core_free(void *p) { free(p); }
void core_moment(u32 step) { (void)step; }
void core_moment_of(i64 hour, int first) { (void)hour; (void)first; }
void core_mark_everything(void) {}
void core_stack_seen(u32 who) { (void)who; }
void core_notes_void(u64 before, u64 after) { (void)before; (void)after; }
void core_witness_begins(void) {}
void core_witness_ends(void) {}
void core_witness_failure(const char *what) { (void)what; bad_witness++; }
static __thread u32 number_of_this = 100;
DWORD GetCurrentThreadId(void) { return number_of_this; }
static u64 now;
u64 GetTickCount64(void) { return now; }
void Sleep(DWORD milliseconds) { now += milliseconds; usleep(milliseconds * 1000); }
BOOL SwitchToThread(void) { return !sched_yield(); }
static _Atomic(u32) is_held, stands;
u64 core_clock(void) {
    u64 clock = __rdtsc();
    if (atomic_load(&is_held) != number_of_this) return clock;
    atomic_store(&stands, 1);
    while (atomic_load(&is_held) == number_of_this) sched_yield();
    return clock;
}
u64 core_clock_alone(void) { return core_clock(); }
static u64 instant;
static u32 teller;
u64 core_played(u32 *thread, u32 *by_no_writer) {
    *thread = teller;
    *by_no_writer = 1;
    return instant;
}
u64 core_played_world(u64 tick, u64 current) { (void)tick; return current; }

static int failures;
static void expect(int ok, const char *what) {
    printf("%s %s\n", ok ? "PASS" : "FAIL", what);
    failures += !ok;
}

enum { TELLERS = 8, TOLD_EACH = 200000 };
static Thread tellers[TELLERS + 3];
static _Atomic(u32) at_work;
static void begin_as(u32 number) {
    number_of_this = number;
    core_own = &tellers[number];
    atomic_store(&core_own->inside, 1);
}
static void *tell_many(void *number) {
    begin_as((u32)(size_t)number);
    for (u64 i = 0; i < TOLD_EACH; i++) { Event event = {.hook = 7, .fields = {i}}; core_event(&event); }
    atomic_fetch_sub(&at_work, 1);
    return NULL;
}
static void *tell_one(void *number) {
    begin_as((u32)(size_t)number);
    Event event = {.hook = 7, .fields = {number_of_this}};
    core_event(&event);
    atomic_fetch_sub(&at_work, 1);
    return NULL;
}
static void *number_them(void *unused) { (void)unused; core_events_number(); atomic_fetch_sub(&at_work, 1); return NULL; }
static u32 blocks_ready(void) {
    u32 count = 0;
    for (u32 i = 1; i <= TELLERS; i++) {
        for (Block *block = tellers[i].telling.spare; block; block = block->next) count++;
    }
    return count;
}
static void stage(void) { drop_events(&numbered, numbered.count); give_reserve_back(); }
static void nothing_ready(void) {
    for_all = (Telling){0};
    atomic_store(&reserve_used, 0);
    for (u32 i = 1; i < ARRAYSIZE(tellers); i++) tellers[i].telling = (Telling){0};
}
static void begin_tellers(void) {
    nothing_ready();
    for (u32 i = 1; i <= TELLERS; i++) { tellers[i].next = atomic_load(&core_threads); atomic_store(&core_threads, &tellers[i]); }
    core_number_from(1, 5);
    core_watch(0);
    instant = 0;
}
static void end_tellers(void) {
    core_own = NULL;
    number_of_this = 100;
    atomic_store(&core_threads, NULL);
}
static void many_are_refused(void) {
    enum { HOURS = 5, AT_ONCE = 4 };
    begin_tellers();
    int kept = 0, before = refusals;
    u64 number = 1;
    for (u32 hour = 1; hour <= HOURS + 1; hour++) {
        u32 many = hour > HOURS ? AT_ONCE : 1, as_told = 1;
        core_hour_begins();
        refuse_at = 1;
        refuse_more = (int)many;
        for (u32 i = 0; i < many; i++) {
            begin_as(many == 1 ? hour : i + 1);
            Event event = {.hook = 7, .fields = {hour, i}};
            core_event(&event);
        }
        core_hour_ends(200 + hour);
        core_events_number();
        Event out[AT_ONCE + 1];
        u64 count = core_events_take(out, ARRAYSIZE(out));
        for (u64 i = 0; i < count; i++) as_told &= out[i].fields[0] == hour && out[i].fields[1] == i && out[i].number == number++;
        stage();
        kept += !core_has_stopped() && count == many && as_told;
        refuse_at = refuse_more = 0;
    }
    expect(refusals - before == 2 * HOURS + 1 + AT_ONCE, "in each of six hours another thread is refused twice, in the last one four of them");
    expect(kept == HOURS + 1, "and every event of all six is kept");

    enum { ALL = RESERVED * A_BLOCK };
    int filled = 0;
    for (u32 hour = 1; hour <= 3; hour++) {
        core_hour_begins();
        begin_as(8);
        core_own->telling = (Telling){0};
        for (u32 i = 0; i <= ALL; i++) {
            refuse_at = i < ALL;
            refuse_more = i < ALL;
            Event event = {.hook = 7, .fields = {hour, i}};
            core_event(&event);
        }
        core_hour_ends(300 + hour);
        core_events_number();
        filled += !core_has_stopped() && numbered.count == ALL + 1;
        stage();
    }
    refuse_at = refuse_more = 0;
    expect(filled == 3, "a thousand events that are all refused memory are kept in each of three hours");
    end_tellers();
}

static void a_busy_hour_is_refused(void) {
    enum { EACH = 128, EVENTS = EACH * TELLERS };
    static Event out[EVENTS + 1];
    begin_tellers();
    u64 number = 1;
    int requests = 0, places = 0, good = 1;
    for (int at = 0; at <= requests; at++) {
        for (int more = 0; more < 2; more++) {
            nothing_ready();
            int before = refusals;
            refuse_at = at ? at : 1 << 20;
            refuse_more = at ? more : 0;
            core_hour_begins();
            for (u32 i = 0; i < EVENTS; i++) {
                begin_as(i % TELLERS + 1);
                Event event = {.hook = 7, .fields = {i}};
                core_event(&event);
            }
            core_hour_ends(400 + at);
            core_events_number();
            u64 count = core_events_take(out, ARRAYSIZE(out));
            int is_whole = !core_has_stopped() && count == EVENTS;
            for (u64 i = 0; i < count; i++) is_whole &= out[i].fields[0] == i && out[i].number == number++;
            stage();
            if (!is_whole && good) printf("INFO request %d of the hour, %d more: %llu of %d events, %s\n", at, more, (unsigned long long)count, EVENTS, words);
            good &= is_whole;
            if (!at) requests = (1 << 20) - refuse_at; else places += refusals - before;
            atomic_store(&core_stopped, RUNNING);
        }
    }
    refuse_at = refuse_more = 0;
    printf("INFO %d requests for memory in an hour of %d events, %d refused in all\n", requests, EVENTS, places);
    expect(good && requests > TELLERS && places > requests, "in an hour of a thousand events any request is refused, alone and twice in a row, and every event is kept in its order");
    end_tellers();
}

static void one_cut_goes_through_all(void) {
    enum { REFUSED = TELLERS + 1, STANDS = TELLERS + 2 };
    begin_tellers();
    for (u32 i = REFUSED; i <= STANDS; i++) { tellers[i].next = atomic_load(&core_threads); atomic_store(&core_threads, &tellers[i]); }
    pthread_t second, reader;
    core_own = NULL;
    Event event = {.hook = 7, .fields = {1}}, out[5];
    core_event(&event);
    atomic_store(&stands, 0);
    atomic_store(&is_held, STANDS);
    pthread_create(&second, NULL, tell_one, (void *)STANDS);
    while (!atomic_load(&stands)) sched_yield();
    pthread_create(&reader, NULL, number_them, NULL);
    while (atomic_load(&for_all.taken) != atomic_load(&for_all.told)) sched_yield();
    begin_as(REFUSED);
    refuse_at = 1;
    refuse_more = 0;
    for (u64 i = 1; i <= 2; i++) { event = (Event){.hook = 7, .fields = {STANDS + i}}; core_event(&event); }
    atomic_store(&is_held, 0);
    pthread_join(reader, NULL);
    pthread_join(second, NULL);
    int first = (int)numbered.count;
    core_events_number();
    u64 count = core_events_take(out, ARRAYSIZE(out));
    expect(first == 2 && count == 4 && out[0].fields[0] == 1 && out[1].fields[0] == STANDS && out[2].fields[0] == STANDS + 1 && out[3].fields[0] == STANDS + 2,
           "whoever is refused while the reader numbers keeps his own order");
    stage();
    atomic_store(&stands, 0);
    end_tellers();
}
static void a_note_comes_first(void) {
    begin_tellers();
    Event note = {.hook = 7, .fields = {1}}, own = {.hook = 7, .fields = {2}}, out[3];
    core_events_cut();
    u64 written = core_clock();
    begin_as(1);
    core_event(&own);
    core_events_number();
    int first = (int)numbered.count;
    core_events_cut();
    core_own = NULL;
    teller = 1;
    instant = written;
    core_event(&note);
    instant = 0;
    core_events_number();
    u64 count = core_events_take(out, ARRAYSIZE(out));
    expect(!first && count == 2 && out[0].fields[0] == 1 && out[1].fields[0] == 2, "a note that the reader hasn't seen yet comes before what its thread told later");
    stage();
    end_tellers();
}
static void who_stands_still_keeps_his_order(void) {
    begin_tellers();
    Event out[5];
    int kept = 1;
    u64 written = core_clock();
    refuse_at = 1;
    refuse_more = 0;
    for (u32 i = 10; i <= 11; i++) { begin_as(1); Event event = {.hook = 7, .fields = {i}}; core_event(&event); }
    begin_as(2);
    Event another = {.hook = 7, .fields = {20}};
    core_event(&another);
    kept &= for_all.told == 1;
    core_own = NULL;
    teller = 1;
    for (int look = 0; look < 2; look++) {
        core_events_cut();
        tellers[1].notes_wait = 1;
        core_events_number();
        u64 count = core_events_take(out, ARRAYSIZE(out));
        kept &= look ? !count : count == 1 && out[0].fields[0] == 20;
        stage();
    }
    core_events_cut();
    tellers[1].notes_wait = 0;
    instant = written;
    Event note = {.hook = 7, .fields = {9}};
    core_event(&note);
    instant = 0;
    core_events_number();
    u64 count = core_events_take(out, ARRAYSIZE(out));
    expect(kept && count == 3 && out[0].fields[0] == 9 && out[1].fields[0] == 10 && out[2].fields[0] == 11 && !all_unnumbered(),
           "what a thread told waits while its notes do, and comes behind them");
    stage();
    begin_as(1);
    Event last = {.hook = 7, .fields = {12}};
    core_event(&last);
    tellers[1].notes_wait = 1;
    core_close();
    expect(numbered.count == 1, "at the end nothing waits any more");
    tellers[1].notes_wait = 0;
    stage();
    core_watch(0);
    end_tellers();
}
static void many_tell_at_once(void) {
    static Event some[4096];
    pthread_t threads[TELLERS + 1], reader;
    begin_tellers();

    core_hour_begins();
    atomic_store(&is_held, 1);
    atomic_store(&at_work, 1);
    pthread_create(&threads[1], NULL, tell_one, (void *)1);
    while (!atomic_load(&stands)) sched_yield();
    atomic_store(&at_work, 1);
    pthread_create(&threads[2], NULL, tell_one, (void *)2);
    for (u32 ms = 0; ms < 2000 && atomic_load(&at_work); ms++) usleep(1000);
    int went_by = !atomic_load(&at_work);
    expect(went_by, "whoever tells waits for no other who stands in the middle of it");
    core_hour_ends(900);
    hours.over_at = core_clock();
    atomic_store(&at_work, 1);
    pthread_create(&reader, NULL, number_them, NULL);
    usleep(30000);
    int has_waited = atomic_load(&at_work) != 0;
    atomic_store(&is_held, 0);
    pthread_join(reader, NULL);
    pthread_join(threads[1], NULL);
    pthread_join(threads[2], NULL);
    u64 count = core_events_take(some, ARRAYSIZE(some));
    expect(has_waited && count == 2 && some[0].fields[0] == 1 && some[1].fields[0] == 2, "the reader waits for him, and the hour has both in the order of their clocks");
    drop_events(&numbered, count);
    expect(!all_unnumbered(), "nothing is left for the next hour");

    u64 next[TELLERS + 1] = {0}, number = 3, all = 0;
    int in_order = 1, by_clock = 1;
    take_hour();
    atomic_store(&at_work, TELLERS);
    for (u32 i = 1; i <= TELLERS; i++) pthread_create(&threads[i], NULL, tell_many, (void *)(size_t)i);
    for (int is_last = 0; !is_last;) {
        is_last = !atomic_load(&at_work);
        core_events_number();
        for (u64 got; (got = core_events_take(some, ARRAYSIZE(some)));) {
            for (u64 i = 0; i < got; i++) {
                in_order &= some[i].thread >= 1 && some[i].thread <= TELLERS && some[i].fields[0] == next[some[i].thread]++;
                by_clock &= some[i].number == number++;
            }
            all += got;
            drop_events(&numbered, got);
        }
    }
    for (u32 i = 1; i <= TELLERS; i++) pthread_join(threads[i], NULL);
    expect(in_order && all == (u64)TELLERS * TOLD_EACH, "eight threads tell 1,600,000 events, and each comes once and in its thread's order");
    expect(by_clock && !all_unnumbered(), "their numbers have no gap");
    core_own = &tellers[1];
    for (u32 i = 0; i < 200 * A_BLOCK; i++) { Event event = {.hook = 7}; core_event(&event); }
    core_events_number();
    drop_events(&numbered, numbered.count);
    u32 rush = blocks_ready();
    for (u32 hour = 0; hour < 40; hour++) {
        core_own = &tellers[1];
        for (u32 i = 0; i < 10; i++) { Event event = {.hook = 7}; core_event(&event); }
        core_events_number();
        drop_events(&numbered, numbered.count);
    }
    expect(rush > 100 && blocks_ready() <= TELLERS + 1, "what a rush has filled goes in the quiet hours behind it");
    int refused_before = refusals;
    refuse_at = 1;
    for (u32 i = 0; i < 10; i++) { Event event = {.hook = 7}; core_event(&event); }
    expect(refusals == refused_before, "a quiet hour tells without asking for memory");
    refuse_at = 0;
    core_events_number();
    drop_events(&numbered, numbered.count);
    core_own = NULL;
    atomic_store(&core_threads, NULL);
    printf("INFO %u blocks lay ready behind the rush\n", rush);
}

int main(void) {
    Capture captured;
    core_watch(0);
    core_hour_begins();
    core_hour_ends(100);
    core_hour_is_late(HALF_DONE);
    expect(core_capture(HELD, &captured) && captured.late == HALF_DONE, "a half-done first hour");
    core_frame_settle(UNREADABLE, &captured);
    expect(core_capture(HELD, &captured) && captured.hour == 100 && captured.late == HALF_DONE, "a retry keeps the worse mark");
    core_frame_settle(UNREADABLE, &captured);

    core_world_void();
    expect(core_capture(HELD, &captured) && captured.loaded, "a load without an hour");
    core_frame_settle(NOTHING, &captured);
    expect(!core_capture(HELD, &captured), "a look with nothing to settle");
    core_hour_begins();
    core_hour_ends(50);
    core_world_void();
    Ended left[2];
    expect(core_hours_unread_since(left, 2) == 2 && left[0].world == 1 && left[0].first == 100 &&
           left[1].world == 2 && left[1].first == 50, "both clocks survive a final load");

    core_number_from(8, 3);
    for (u32 cut = 0; cut < 2; cut++) {
        core_hour_begins();
        core_hour_ends(20 + cut);
        hours.over_at = 100 + cut * 10;
        for (teller = 1; teller <= 3; teller++) {
            for (u32 side = 0; side < 2; side++) {
                Event event = {.hook = 1, .fields = {cut, side}};
                instant = hours.over_at + side;
                core_event(&event);
            }
        }
        core_events_number();
        Event events[6];
        u64 count = core_events_take(events, 6);
        int ok = count == 3 + cut * 3;
        for (u64 i = 0; i < count; i++) {
            u64 prior = i < cut * 3;
            ok &= events[i].thread == i % 3 + 1 && events[i].fields[0] == cut - prior && events[i].fields[1] == prior;
            ok &= events[i].world == 3 + cut - prior && events[i].number == 8 + cut * 3 + i && events[i].hook == 1;
        }
        expect(ok, "each note belongs to its hour and world exactly once");
        drop_events(&numbered, count);
        core_world_void();
    }
    core_events_number();
    Event last_notes[3];
    expect(core_events_take(last_notes, 3) == 3 && last_notes[2].number == 19 && last_notes[2].world == 4, "the three final notes survive the load");
    drop_events(&numbered, numbered.count);
    nothing_ready();
    core_number_from(20, 5);
    int continuous = 1;
    for (int i = 0; i < 682; i++) {
        refuse_at = !i;
        core_hour_begins();
        core_hour_ends(60 + i);
        instant = 1;
        Event incoming = {.hook = 1, .fields = {(u64)i}}, outgoing;
        core_event(&incoming);
        core_events_number();
        continuous &= !core_has_stopped() && core_events_take(&outgoing, 1) == 1 &&
                      outgoing.fields[0] == (u64)i && outgoing.number == 20u + i;
        stage();
    }
    expect(continuous && refusals == 1, "a transient allocation refusal leaves every event of 682 hours in sequence");
    if (!continuous) return 1;
    many_are_refused();
    a_busy_hour_is_refused();
    one_cut_goes_through_all();
    a_note_comes_first();
    who_stands_still_keeps_his_order();
    atomic_store(&core_stopped, RUNNING);
    core_number_from(UINT64_MAX - 1, 5);
    for (teller = 1; teller <= 3; teller++) {
        Event event = {.hook = 1};
        core_event(&event);
    }
    core_events_number();
    expect(core_has_stopped() && !numbered.count && strstr(words, "event number"), "exhausting the sequence stops by name before a duplicate");
    atomic_store(&core_stopped, RUNNING);
    expect(core_answer(recovered, NULL, "the first reading") && !core_has_stopped(), "a recovered allocation failure");
    expect(!core_answer(another_trap, NULL, "the second reading") && !bad_witness &&
           !strcmp(words, "the second reading: a different failure"), "an unrelated trap on the same thread has its own cause");
    atomic_store(&core_stopped, RUNNING);
    words[0] = 0;
    bad_witness = 0;
    trap_msg = "outer trap after refusal";
    expect(!core_answer(outer_refused_then_nested_then_traps, NULL, "the outer call") &&
           core_refused_bytes == 256 && bad_witness == 1 &&
           !strcmp(words, "the outer call: outer trap after refusal"),
           "a nested core_try preserves the outer refusal for its witness");
    atomic_store(&core_stopped, RUNNING);
    words[0] = 0;
    bad_witness = 0;
    core_refused_bytes = 0;
    trap_msg = "the first cause";
    expect(!core_outlives_trap("the recorder's questions", second_trap_check) &&
           bad_witness == 0 && !strcmp(words, "the recorder's questions: the first cause"),
           "a same-thread second trap in core_outlives_trap keeps the first cause");
    atomic_store(&core_stopped, RUNNING);
    words[0] = 0;
    bad_witness = 0;
    core_refused_bytes = 0;
    trap_msg = "the first cause before oom";
    expect(!core_outlives_trap("the recorder's questions", second_trap_oom_check) &&
           bad_witness == 1 && !strcmp(words, "the recorder's questions: the first cause before oom"),
           "a second trap on memory refusal witnesses it while keeping the first cause");
    trap_msg = "a different failure";
    atomic_store(&core_stopped, RUNNING);
    many_tell_at_once();
    atomic_store(&core_stopped, TRAPPED);
    const char *detail = "B\xc3\xa9la: \"C:\\maps\"\n";
    core_explain(TRAPPED, (const uint8_t *)detail, strlen(detail));
    frame_in_hand = 1;
    hours_in_hand = 0;
    core_frame_is_written();
    core_tell_plainly(7, 0);
    char total[64];
    snprintf(total, sizeof total, "\"hours\":%llu,", (unsigned long long)frames_written);
    expect(frames_written > hours.written && strstr(status, total) != NULL, "the fallback status counts the hour at load");
    expect(strstr(status, "\"error\":\"B\xc3\xa9la: \\\"C:\\\\maps\\\"\\u000a\"") != NULL,
           "the fallback status preserves UTF-8, quotes, slashes and control characters");
    Account a;
    core_account(&a);
    char wanted[128];
    snprintf(wanted, sizeof wanted, "\"dropped_frames\":%llu,\"capture\":{\"hours_lost_to_load\":%llu}}",
             (unsigned long long)(a.lost > a.lost_to_load ? a.lost - a.lost_to_load : 0),
             (unsigned long long)a.lost_to_load);
    expect(a.lost_to_load > 0 && strstr(status, wanted) != NULL,
           "the fallback status excludes hours lost to a save load from dropped_frames and reports them separately");
    core_phase = P_ACQUISITION;
    core_attempted_hour = 42;
    step_calls = 0;
    last_step[0] = 0;
    last_step_count = 0;
    core_reading_begins();
    core_reading_refused(64);
    expect(core_reading_settle_answer(UNREADABLE, 0) == UNREADABLE && step_calls == 0,
           "a non-memory unreadable hour does not blame an earlier recoverable refusal");
    expect(core_reading_settle_answer(NO_ROOM, 1) == UNREADABLE && step_calls == 0,
           "a torn hour does not blame an earlier refusal");
    expect(core_reading_settle_answer(NO_ROOM, 0) == UNREADABLE && step_calls == 1 &&
           !strcmp(last_step, "reading_refused_bytes at 42:") && last_step_count == 64,
           "an hour given up for memory names the refused bytes");
    return failures != 0;
}
