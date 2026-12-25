#pragma once
#include <stdatomic.h>
#include <stdint.h>
#include <windows.h>
#include <intrin.h>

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
typedef struct Call {
    u64 caller, stack, arguments[8], result;
    u64 kept[2];
    i64 row;
    u32 has_event, hook;
    Event event;
    struct Thread *thread;
    u32 depth, watched, counted, timed;
    u64 begun, original;
} Call;
typedef struct Notice { Call call; u64 registers[16], stack; } Notice;
typedef u32 (*Question)(Call *);

void *core_zeroed(size_t size);
void core_free(void *block);
extern __declspec(thread) u64 core_refused_bytes;

typedef struct Timed { _Atomic(u64) calls, ours, original, clock; } Timed;
typedef struct Thread {
    struct Thread *next;
    _Atomic(u32) owned;
    _Atomic(u32) inside;
    _Atomic(u64) entered[FAMILIES];
    _Atomic(u64) left[FAMILIES];
    _Atomic(u64) escaped[FAMILIES];
    _Atomic(u64) waited[FAMILIES];
    Timed timed[FAMILIES];
    void *kept[4];
    u32 updating;
    char apart[64];
} Thread;
#define HALFWAY 0x80000000u
extern __declspec(thread) Thread *core_own;
extern _Atomic(Thread *) core_threads;
Thread *core_arrive(u32 family);
void core_thread_ends(void);
void core_threads_end(void);

static __forceinline u64 core_ticks(void) { _mm_lfence(); return __rdtsc(); }
void core_timed(const Call *call, u32 family);

extern _Atomic(u32) core_gate, core_fences;
u32 core_waiting(void);
HANDLE core_reader(void);
HANDLE core_spool(void);
void core_wait_at_gate(void);
void core_batch_left(void);
void core_update_left(void);
void core_read_before_update(void);
u32 core_unread(void);
u32 core_telling(void);
u32 core_admitted(void);
u32 core_batches_seen(void);
void core_reader_stop(void);
void core_reader_close(void);
void core_gate_ends(void);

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
int core_crew_stop(u32 crew);
void core_read_away(void);

void core_mark(u32 table, i64 row);
void core_mark_everything(void);
void core_marks_close(void);
void core_marks_blind(u32 table);

enum { RUNNING, TRAPPED, ESCAPED, NO_MEMORY, FAILED };
extern _Atomic(u32) core_stopped, core_watching, core_hour_waits, core_world_waits;
int core_stop(u32 cause, const char *what, const char *text);
void core_world_void(void);
u32 core_world_unread(void);
u32 core_hours_unread(void);
u32 core_hour_begins(void);
void core_hour_ends(i64 number);
void core_event(Event *event);
void core_close(void);
void core_spool_finish(void);
u32 core_reason(uint8_t *text, size_t room, u64 *length);
void core_trapped(const char *what);
void core_join(char *out, size_t room, const char *a, const char *b, const char *c);

enum { READY, DETACH, DONE, IDLE, NAME, OUTPUT, RECORDING, WITNESS, DETAIL, PROGRESS, OPENS, OPENS_NEXT, HANDLES };
u64 core_held(u32 which);
void core_hold(u32 which, u64 handle);
void core_stay(const uint8_t *text, size_t length);
u32 core_is_called_off(void);

enum { STATUS_FILE, NOT_CONTINUED_FILE };
u32 core_file_write(u32 file, const uint8_t *text, size_t length);
void core_step(const char *step, const char *more, i64 count);
enum { P_BOOTSTRAP = 1, P_CALLBACK = 2, P_ACQUISITION = 3, P_SPOOL = 7, P_STATUS = 10, P_TEARDOWN = 11 };
extern __declspec(thread) u32 core_phase;
extern __declspec(thread) i64 core_attempted_hour;
void core_witness_failure(const char *what);
void core_panicked(const char *what, const char *text);

void core_exceptions_watch(void);
void core_exceptions_leave(void);

enum { AT_BEFORE, AT_AFTER, AT_ESCAPED, AT_READ, AT_LOCKED_READ, AT_LOCKED_HOOK, AT_WRITE, AT_THREAD, AT_SLEEP, AT_RUNTIME, AT_FRAME, AT_GATE, AT_WRITTEN, AT_NESTED, AT_NOBODY, AT_HOUR, AT_LOWERED, AT_HELD, AT_TELL, AT_WAITS, PLACES };
#ifdef REHEARSAL
u32 core_reach(u32 place);
void core_asking(const char *what);
#else
static __forceinline u32 core_reach(u32 place) { (void)place; return 0; }
static __forceinline void core_asking(const char *what) { (void)what; }
#endif

extern __declspec(thread) u64 core_anchor;
extern _Atomic(u32) core_gone;
u32 core_ask(void *function, void *argument, u64 *anchor);
int blood_cdylib_last_trap(void);
const char *blood_last_trap_msg(void);
static __forceinline u32 core_answer(void *function, void *argument, const char *what) {
    if (atomic_load_explicit(&core_gone, memory_order_relaxed)) return 0;
    core_refused_bytes = 0;
    core_asking(what);
    u32 answer = core_ask(function, argument, &core_anchor);
    if (!answer && !atomic_load_explicit(&core_gone, memory_order_relaxed)) core_trapped(what);
    return answer;
}

static __forceinline u64 bump(_Atomic(u64) *count) {
    u64 earlier = atomic_load_explicit(count, memory_order_relaxed);
    atomic_store_explicit(count, earlier + 1, memory_order_release);
    return earlier;
}
