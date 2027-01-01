#pragma once
#include <stdatomic.h>
#include <stdint.h>
#ifdef _WIN32
#include <windows.h>
#include <intrin.h>
#else
#include "../../collector_linux/native/system.h"
#endif
#include "../../../pkg/collector/native/depth.h"

typedef uint64_t u64;
typedef int64_t i64;
typedef uint32_t u32;
typedef int32_t i32;
typedef double f64;
typedef float f32;
typedef u64 NONE;

#define FAMILY(name, ...) FAMILY_##name,
enum {
#include "lines.h"
    FAMILIES
};
#define MARKS(name, ...) MARKS_##name,
enum {
#include "lines.h"
    MARKED_TABLES, MARKS_NO_MARKS = MARKED_TABLES
};
#include "numbers.h"

enum {
    LOOKS = 0,
    WRITES = 1,
    BATCH = WRITES | 2,
    HOUR = WRITES | 4,
    INSIDE = 8,
    VOIDS = WRITES | 16
};

typedef struct Event { u64 number; u32 hook, thread; u64 fields[6], world; } Event;
enum { EVERY_ROW = -1, NO_HOUR = EVERY_ROW };
enum { MOST_ARGUMENTS = 4, MOST_TAKES = 6 };
typedef struct Call {
    u64 caller, stack, arguments[8], result;
    u64 kept[2];
    i64 row;
    u32 has_event, hook;
    Event event;
    struct Thread *thread;
    u32 depth, watched, counted, timed;
    u64 begun, original;
    u64 taken[MOST_TAKES];
    u32 missed, is_played;
} Call;
typedef struct Notice { Call call; u64 registers[16], stack; } Notice;
typedef u32 (*Question)(Call *);

void *core_zeroed(size_t size);
void core_free(void *block);
#if defined(_WIN32) && !defined(__clang__)
WIN_TLS_PTR(u64, core_refused_bytes)
#define core_refused_bytes (*win_tls_at_core_refused_bytes())
WIN_TLS_PTR(u32, core_refused_while_running)
#define core_refused_while_running (*win_tls_at_core_refused_while_running())
#else
extern __declspec(thread) u64 core_refused_bytes;
extern __declspec(thread) u32 core_refused_while_running;
#endif
extern _Atomic(u32) core_was_refused;

typedef struct Take { uint8_t base, width; int32_t offset; } Take;
typedef struct NoteRule { uint32_t count, is_told, takes; uint8_t kinds[MOST_ARGUMENTS]; Take take[MOST_TAKES]; uint32_t reads; uint8_t from[MOST_ARGUMENTS]; } NoteRule;
const NoteRule *core_note_rule(u32 hook);
typedef struct OwnRule { u32 argument, offset; u64 index_site; } OwnRule;
u32 core_hook_family(u32 hook);
u32 core_hook_marks(u32 hook);
u32 core_family_refused(u32 family);
u32 core_family_withdraw(u32 family, const char *cause);

typedef struct Timed { _Atomic(u64) calls, ours, original, clock, longest; } Timed;
typedef struct Passed { _Atomic(u64) entered, left, escaped, waited; } Passed;
typedef struct Telling {
    _Atomic(u32) is_telling;
    struct Block *newest;
    _Atomic(u64) told;
    _Atomic(struct Block *) spare;
    char apart[64];
    _Atomic(struct Block *) oldest;
    _Atomic(u64) taken;
} Telling;
typedef struct Thread {
    struct Thread *next;
    _Atomic(u32) owned;
    _Atomic(u32) inside;
    _Atomic(u32) in_callback;
    _Atomic(u32) in_batch;
    u32 is_short, halfway, notes_wait;
    Telling telling;
    Passed passed[FAMILIES];
    Timed timed[FAMILIES];
    void *kept[4];
    u32 updating;
    _Atomic(u32) id;
    u64 batch_stack, cursor;
    struct Chunk *first, *last;
    HANDLE wakes;
    _Atomic(u32) sleeps;
    volatile LONG64 *cursor_at;
    _Atomic(u64) paused_at;
    u64 due_at, had_run;
    HANDLE helped;
    int own_priority;
    char apart[64];
} Thread;
#define HALFWAY 0x80000000u
#if defined(_WIN32) && !defined(__clang__)
WIN_TLS_PTR(Thread *, core_own)
#define core_own (*win_tls_at_core_own())
#else
extern __declspec(thread) Thread *core_own;
#endif
extern _Atomic(Thread *) core_threads;
COLLECTOR_INLINE int core_is_no_writer(const Thread *t) { return t && !atomic_load_explicit(&t->inside, memory_order_relaxed) && !atomic_load_explicit(&t->in_batch, memory_order_relaxed); }
Thread *core_arrive(u32 family);
void core_thread_ends(void);
void core_threads_lie_ready(void);
void core_threads_end(void);
int core_sleeps(const Thread *t);
DWORD core_two_ticks(void);
void core_help_out(Thread *t);
void core_helped_out(void);
int core_gets_on(Thread *t, f64 most_ns);
u64 core_inside_ran(void);
f64 core_tick_ns(void);

COLLECTOR_INLINE u64 core_ticks(void) { _mm_lfence(); return __rdtsc(); }
void core_timed(const Call *call, u32 family);

extern _Atomic(u32) core_gate, core_fences, core_lapsed;
u32 core_waiting(void);
HANDLE core_reader(void);
HANDLE core_spool(void);
void core_wait_at_gate(void);
void core_moves(void);
void core_writer_left(void);
int core_may_stand_aside(const Thread *t);
u32 core_reads_past(const Thread *t);
void core_batch_left(void);
u32 core_wait_for_hour(u32 is_batch);
void core_moment_comes(void);
void core_update_left(void);
void core_read_before_update(void);
void core_read_before_load(void);
u32 core_unread(void);
void core_read_to_the_end(void);
u32 core_telling(void);
u32 core_admitted(void);
u32 core_batches_seen(void);
int core_reader_stop(void);
void core_reader_close(void);
void core_gate_ends(void);

enum { NO_SIDE, SIDE_HIGH, SIDE_LOW, SIDE_SPOOL };
enum { BY_THE_GATE, BY_THE_NEXT_HOUR, BY_A_LOCK, BY_TIME, BY_THE_END, SIDE_CAUSES };
enum { SIDE_LOOKS = 100 };
#if defined(_WIN32) && !defined(__clang__)
WIN_TLS_PTR(u32, core_side)
#define core_side (*win_tls_at_core_side())
WIN_TLS_PTR(u32, core_idles)
#define core_idles (*win_tls_at_core_idles())
WIN_TLS_PTR(u32, core_is_ours)
#define core_is_ours (*win_tls_at_core_is_ours())
#else
extern __declspec(thread) u32 core_side, core_idles, core_is_ours;
#endif
typedef struct SideReport { u64 gave_way, raised[SIDE_CAUSES], hours_behind, hours_starved; } SideReport;
void core_side_report(SideReport *out);
void core_side_gives_way(void);
void core_side_was_late(void);
void core_side_rises(u32 cause);
void core_side_waits(void);
void core_side_waited(void);
void core_side_looks(void);
void core_side_ends(void);
void core_waits_idle(_Atomic(u32) *at, u32 seen, DWORD patience);
u32 core_heap_enters(void);
void core_heap_leaves(u32 own);
void core_heap_hour(void);
void core_heap_pressure(HANDLE low_memory);
u64 core_hours_queued(void);

#define CORE_NOBODY 0xffffffffu
u32 core_processor(void);
void core_cores_read(void);
void core_keep_away(u32 processor);
u32 core_cores_cover(u32 processor, u32 threads);
DWORD core_patience(void);
void core_crews_begin(void);
void core_readers_beside(u32 processor);
void core_readers_rest(void);
void core_readers_hurry(void);
u64 core_readers_ran(void);
int core_crew_stop(u32 crew);
void hooks_ours_begins(void);
void hooks_ours_ends(void);
void core_read_away(void);
void core_may_go_anywhere(void);

void core_batch_begins(Call *call);
void core_batch_ends(Thread *t);
void core_short_off(Thread *t);
void core_short_on(Thread *t);
void core_cursor_is(Thread *t);
void core_cursor_goes(Thread *t);
void core_pause_others(const Thread *own, int is_due);
int core_wrote_since(void);
void core_note(Call *call);
int core_notes_play(void);
void core_notes_lie_ready(void);
u32 core_notes_wait(void);
u32 core_within_note(const Thread *t);
u64 core_noted(u32 family);
void core_passes_look(void);
const u32 *core_hook_passes(u32 hook, u32 *count);
u64 core_clock(void);
u64 core_site_of(u32 hook);
const char *core_hook_name(u32 hook);

void core_mark(u32 table, i64 row);
void core_mark_everything(void);
void core_marks_close(void);
void core_marks_blind(u32 table);

enum { NOT_DUE, DUE, DUE_AND_LATE };
enum { IN_TIME, LATE, HALF_DONE };
enum { RUNNING, TRAPPED, ESCAPED, NO_MEMORY, FAILED };
extern _Atomic(u32) core_stopped, core_watching, core_hour_waits, core_hour_due, core_world_waits;
int core_stop(u32 cause, const char *what, const char *text);
int core_give_family_up(u32 hook);
void core_world_void(void);
void core_world_lapses(void);
void core_world_resumes(void);
u32 core_world_unread(void);
u32 core_hours_unread(void);
i64 core_hour_waiting(void);
u32 core_hour_begins(void);
void core_hours_close(void);
typedef struct LastHour { u32 comes, is_in_game, can_be_read, is_read; u64 tries; } LastHour;
LastHour core_last_hour(void);
void core_hour_ends(i64 number);
i64 core_hour_of(u64 state);
void core_hour_is_over(void);
void core_hour_is_late(u32 how);
int core_hour_goes_on(const Thread *t);
void core_event(Event *event);
void core_events_cut(void);
void core_events_number(void);
u64 core_clock_alone(void);
u64 core_played(u32 *thread, u32 *by_no_writer);
u64 core_played_world(u64 clock, u64 world);
void core_notes_void(u64 before, u64 after);
void core_close(void);
int core_spool_finish(void (*meanwhile)(u64 waiting));
void core_flushes_stop(void);
int core_flushes_end(void);
void core_flushes_anew(void);
u32 core_reason(uint8_t *text, size_t room, u64 *length);
void core_trapped(const char *what);
void core_reading_breaks(const char *what);
u64 core_readings_broken(void);
u32 core_readers_list(u32 *threads, u32 room);
#ifdef _WIN32
void core_stands_halfway(void);
void core_stood(void);
void core_tell_what_stood(void);
#else
COLLECTOR_INLINE void core_stands_halfway(void) {}
COLLECTOR_INLINE void core_stood(void) {}
COLLECTOR_INLINE void core_tell_what_stood(void) {}
#endif
int core_outlives_trap(const char *what, u32 (*is_whole)(void *));
void core_join(char *out, size_t room, const char *a, const char *b, const char *c);

enum { READY, DETACH, DONE, IDLE, NAME, OUTPUT, RECORDING, WITNESS, DETAIL, PROGRESS, HANDLES };
u64 core_held(u32 which);
int core_is_held(HANDLE handle);
void core_handles_watch(void);
u32 core_handles_close(void);
void core_let_go(HANDLE handle);
void core_hold(u32 which, u64 handle);
void core_stay(const uint8_t *text, size_t length);
u32 core_is_called_off(void);

enum { STATUS_FILE, NOT_CONTINUED_FILE, CONTENT_FILE, DETACHED_FILE };
u32 core_file_write(u32 file, const uint8_t *text, size_t length);
void core_step(const char *step, const char *more, i64 count);
void core_reading_refused(u64 bytes);
enum { P_BOOTSTRAP = 1, P_CALLBACK = 2, P_ACQUISITION = 3, P_SPOOL = 7, P_STATUS = 10, P_TEARDOWN = 11 };
#if defined(_WIN32) && !defined(__clang__)
WIN_TLS_PTR(u32, core_phase)
#define core_phase (*win_tls_at_core_phase())
WIN_TLS_PTR(i64, core_attempted_hour)
#define core_attempted_hour (*win_tls_at_core_attempted_hour())
#else
extern __declspec(thread) u32 core_phase;
extern __declspec(thread) i64 core_attempted_hour;
#endif
void core_witness_begins(void);
void core_witness_failure(const char *what);
void core_witness_ends(void);
void core_witness_close(void);
void core_panicked(const char *what, const char *text);

void core_exceptions_watch(void);
void core_exceptions_leave(void);

enum { AT_BEFORE, AT_AFTER, AT_ESCAPED, AT_READ, AT_LOCKED_READ, AT_LOCKED_HOOK, AT_WRITE, AT_THREAD, AT_SLEEP, AT_RUNTIME, AT_FRAME, AT_GATE, AT_WRITTEN, AT_NESTED, AT_NOBODY, AT_HOUR, AT_LOWERED, AT_HELD, AT_TELL, AT_WAITS, AT_NO_SLOT, AT_LONG_WAY, AT_PASS, AT_HELP, AT_TOLD, AT_WITNESS, AT_QUEUE, AT_SAID, AT_WRITER, AT_ASKED, AT_STACK, AT_PART, AT_JOB, AT_LOCKED_TELL, AT_OVER, AT_KEPT, AT_ERRAND, AT_DAILY, AT_INNER, AT_COARSE_CLOCK, PLACES };
#ifdef REHEARSAL
u32 core_reach(u32 place);
void core_asking(const char *what);
#else
COLLECTOR_INLINE u32 core_reach(u32 place) { (void)place; return 0; }
COLLECTOR_INLINE void core_asking(const char *what) { (void)what; }
#endif

#if defined(_WIN32) && !defined(__clang__)
WIN_TLS_PTR(u64, core_anchor)
#define core_anchor (*win_tls_at_core_anchor())
#else
extern __declspec(thread) u64 core_anchor;
#endif
extern _Atomic(u32) core_gone;
void core_fall_on(void);
void core_turn_away(void);
COLLECTOR_INLINE void core_take(SRWLOCK *lock) {
    if (stack_is_short(STACK_FOR_A_LOCK) && core_anchor) stack_touch(STACK_FOR_A_LOCK);
#ifdef _WIN32
    for (u32 looks = 0; looks < SIDE_LOOKS; looks++) {
        if (TryAcquireSRWLockExclusive(lock)) return;
        YieldProcessor();
    }
    core_side_waits();
    AcquireSRWLockExclusive(lock);
    core_side_waited();
#else
    AcquireSRWLockExclusive(lock);
#endif
}
#define AcquireSRWLockExclusive core_take
u32 core_ask(void *function, void *argument, u64 *anchor);
int blood_cdylib_last_trap(void);
const char *blood_last_trap_msg(void);
COLLECTOR_INLINE int core_is_gone(void) { return atomic_load_explicit(&core_gone, memory_order_relaxed) != 0; }
COLLECTOR_INLINE u32 core_try(void *function, void *argument, const char *what) {
    if (core_is_gone()) return 0;
    if (!core_anchor) core_refused_bytes = 0;
    core_asking(what);
    return core_ask(function, argument, &core_anchor);
}
COLLECTOR_INLINE u32 core_answer(void *function, void *argument, const char *what) {
    u32 answer = core_try(function, argument, what);
    if (!answer && !core_is_gone()) core_trapped(what);
    return answer;
}

COLLECTOR_INLINE u64 bump(_Atomic(u64) *count) {
    u64 earlier = atomic_load_explicit(count, memory_order_relaxed);
    atomic_store_explicit(count, earlier + 1, memory_order_release);
    return earlier;
}
