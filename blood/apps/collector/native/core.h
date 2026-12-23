/* What the C pieces share with each other and, where it says so, with Blood.
 *
 * The rule of the whole core: Blood answers, C commits. A Blood callback gets one `Call`, reads the
 * game's memory and writes its answer into that `Call`, which lies in the C frame. Only after it
 * returned without a trap does C act on the answer. So a trap can leave nothing half done, and every
 * count, gate, mark and priority is put right by C, which no trap skips. */
#pragma once
#include <stdatomic.h>
#include <stdint.h>
#include <windows.h>

typedef uint64_t u64;
typedef int64_t i64;
typedef uint32_t u32;
typedef int32_t i32;
typedef double f64;
typedef float f32;
/* The caller of a function without a result ignores RAX, so handing it on is right for both. */
typedef u64 NONE;

/* The families, and the tables with marks, by their lines in hooks.def. */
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

/* What a hooked function does to what is recorded, and so what its hook must do. */
enum {
    LOOKS = 0,          /* changes nothing a capture reads, so it never waits */
    WRITES = 1,         /* may change recorded data, so it waits while a capture reads */
    BATCH = WRITES | 2, /* the game's command batch: its outermost return is where captures read */
    HOUR = WRITES | 4,  /* the hourly update: each return ends one hour */
    INSIDE = 8,         /* for the kinds that don't see the function's end: writes, but always within a function that
                           is hooked as a writer. If it ever isn't, nobody can say when the change is over, and the
                           recording stops */
    VOIDS = WRITES | 16 /* throws the world away or puts another in its place */
};

/* As in `calls.blood`. */
typedef struct Event { u64 number; u32 hook, thread; u64 fields[6], world; } Event;
enum { EVERY_ROW = -1 };
typedef struct Call {
    u64 caller, arguments[8], result;
    u64 kept[2];             /* what `before` leaves for `after` */
    i64 row;                 /* of a hook with marks: the row that changes, EVERY_ROW until a callback names one;
                                of the hourly update: its hour */
    u32 has_event, hook;     /* `has_event`: the answer includes `event` */
    Event event;
    struct Thread *thread;   /* from here on C's own */
    u32 depth, watched, counted;
} Call;
/* A call of which only the way in is seen, or a place in the middle of a function: with all registers, in the order of
 * a tap's bridge, and the address of the game's stack there. */
typedef struct Notice { Call call; u64 registers[16], stack; } Notice;
typedef u32 (*Question)(Call *);

/* heap.c: the DLL's own heap, which goes with the DLL. */
void *core_zeroed(size_t size);
void core_free(void *block);
/* The size of the last request this thread was refused in its call into Blood, or 0. */
extern __declspec(thread) u64 core_refused_bytes;

/* threads.c: what each thread of the game does inside our hooks. Only that thread writes its record. */
typedef struct Thread {
    struct Thread *next;
    _Atomic(u32) owned;
    _Atomic(u32) inside;             /* hooked writers on this thread's stack, and HALFWAY */
    _Atomic(u64) entered[FAMILIES];  /* hooked calls */
    _Atomic(u64) left[FAMILIES];     /* those that returned */
    _Atomic(u64) escaped[FAMILIES];  /* those an exception ended: they never return */
    void *kept[4];                   /* what Blood's runtime keeps for the thread */
    u32 updating;                    /* it is in an hourly update that counts */
    char apart[64];                  /* two threads' counts never share a cache line */
} Thread;
/* One of the writers is neither the batch nor the hourly update, so the thread may be in the middle of a
 * change, and not even a capture on this same thread may read. */
#define HALFWAY 0x80000000u
extern __declspec(thread) Thread *core_own;
extern _Atomic(Thread *) core_threads;
Thread *core_arrive(u32 family);
void core_thread_ends(void);
void core_threads_end(void);

/* gate.c: when a capture may read, and who has to wait for it. */
extern _Atomic(u32) core_gate;
u32 core_waiting(void);
HANDLE core_reader(void);
void core_wait_at_gate(void);
void core_batch_left(void);
void core_update_left(void);
void core_read_before_update(void);
u32 core_unread(void);
u32 core_admitted(void);
/* Whether every batch came through its hook, so that a thread outside of one really is outside. */
u32 core_batches_seen(void);
void core_reader_stop(void);
void core_reader_close(void);
void core_gate_ends(void);

/* cores.c: the reader's own place among the processors. */
u32 core_processor(void);
void core_keep_away(u32 processor);

/* marks.c: which rows may have changed since a capture last read them. */
void core_mark(u32 table, i64 row);
void core_mark_everything(void);
void core_marks_close(void);
void core_marks_blind(u32 table);

/* ledger.c: worlds, hours, frames, events, and why the recording stopped. */
enum { RUNNING, TRAPPED, ESCAPED, NO_MEMORY, FAILED };
extern _Atomic(u32) core_stopped, core_watching, core_hour_waits;
int core_stop(u32 cause, const char *what, const char *text);
void core_world_void(void);
u32 core_world_unread(void);
u32 core_hour_begins(void);
void core_hour_ends(i64 number);
void core_event(Event *event);
void core_close(void);
void core_spool_finish(void);
u32 core_reason(uint8_t *text, size_t room, u64 *length);
void core_trapped(const char *what);
/* Puts `a`, `b` and `c` one after the other, as far as there is room. Takes no lock and no memory. */
void core_join(char *out, size_t room, const char *a, const char *b, const char *c);

/* dll.c: what Blood opened for this session, as in `native.blood`. */
enum { READY, DETACH, DONE, IDLE, NAME, OUTPUT, RECORDING, WITNESS, DETAIL, PROGRESS, HANDLES };
u64 core_held(u32 which);
void core_stay(const uint8_t *text, size_t length);
u32 core_is_called_off(void);

/* files.c: the files the recorder reads while and after we run, byte for byte as the Rust collector writes them. */
enum { STATUS_FILE, NOT_CONTINUED_FILE };
u32 core_file_write(u32 file, const uint8_t *text, size_t length);
/* A line of `progress`. A negative count is none. */
void core_step(const char *step, const char *more, i64 count);
/* What the thread is at, for the failure witness. As `FailurePhase` in Rust. */
enum { P_BOOTSTRAP = 1, P_CALLBACK = 2, P_ACQUISITION = 3, P_SPOOL = 7, P_STATUS = 10, P_TEARDOWN = 11 };
extern __declspec(thread) u32 core_phase;
void core_witness_failure(const char *what);
/* Keeps the words of the first trap for the status, and adds a line to `progress`. */
void core_panicked(const char *what, const char *text);

/* exceptions.c */
void core_exceptions_watch(void);
void core_exceptions_leave(void);

/* rehearsal.c, in a test's build only: failures on purpose. The build that ships has no such place. */
enum { AT_BEFORE, AT_AFTER, AT_ESCAPED, AT_READ, AT_LOCKED_READ, AT_LOCKED_HOOK, AT_WRITE, AT_THREAD, AT_SLEEP, AT_RUNTIME, AT_FRAME, AT_GATE, AT_WRITTEN, AT_NESTED, AT_NOBODY, AT_HOUR, PLACES };
#ifdef REHEARSAL
u32 core_reach(u32 place);
#else
static __forceinline u32 core_reach(u32 place) { (void)place; return 0; }
#endif

/* Calls into Blood. ask.S keeps the way back in `core_anchor`, for a trap that Blood itself has no way out of: then
 * `blood_cdylib_die` below comes back to here with 0. From then on `core_gone` is set and nobody calls Blood again. */
extern __declspec(thread) u64 core_anchor;
extern _Atomic(u32) core_gone;
u32 core_ask(void *function, void *argument, u64 *anchor);
int blood_cdylib_last_trap(void);
const char *blood_last_trap_msg(void);
/* Blood answers with something other than zero, because a trap makes any call answer zero. Then the trap must
 * be read at once: the next call into Blood forgets it. Zero without a trap says that Blood failed, and has
 * put the reason into words (core_explain). */
static __forceinline u32 core_answer(void *function, void *argument, const char *what) {
    if (atomic_load_explicit(&core_gone, memory_order_relaxed)) return 0;
    core_refused_bytes = 0;
    u32 answer = core_ask(function, argument, &core_anchor);
    if (!answer && !atomic_load_explicit(&core_gone, memory_order_relaxed)) core_trapped(what);
    return answer;
}

static __forceinline void bump(_Atomic(u64) *count) { atomic_store_explicit(count, atomic_load_explicit(count, memory_order_relaxed) + 1, memory_order_release); }
