#include "ledger.h"

_Atomic(u32) core_stopped, core_watching;

void core_join(char *out, size_t room, const char *a, const char *b, const char *c) {
    const char *parts[] = {a, b, c};
    size_t n = 0;
    for (u32 i = 0; i < 3; i++) for (const char *p = parts[i]; p && *p && n + 1 < room;) out[n++] = *p++;
    out[n] = 0;
}

static SRWLOCK words_lock = SRWLOCK_INIT;
static char words[600];
static DWORD words_by;
static int stop(u32 cause, const char *what, const char *text) {
    u32 running = RUNNING;
    if (!atomic_compare_exchange_strong(&core_stopped, &running, cause)) return 0;
    atomic_store(&core_watching, 0);
    core_mark_everything();
    AcquireSRWLockExclusive(&words_lock);
    if (text) core_join(words, sizeof words, what, ": ", text);
    else if (!*words) core_join(words, sizeof words, what, ": ", cause == ESCAPED ? "the game threw an exception through it" : "it failed without a reason");
    ReleaseSRWLockExclusive(&words_lock);
    return 1;
}
static int stop_for_memory(u32 cause, const char *what, const char *text) {
    core_witness_begins();
    int first = stop(cause, what, text);
    if (first || core_refused_while_running) core_witness_failure(what);
    core_witness_ends();
    return first;
}
int core_stop(u32 cause, const char *what, const char *text) { return cause == NO_MEMORY ? stop_for_memory(cause, what, text) : stop(cause, what, text); }
static void let_the_first_speak(void) {
    enum { LONGEST = 1000 };
    for (u64 since = GetTickCount64(); !atomic_load(&core_stopped) && GetTickCount64() - since < LONGEST;) Sleep(1);
}
void core_misses(const uint8_t *text, size_t length) {
    char what[200];
    size_t n = length < sizeof what ? length : sizeof what - 1;
    memcpy(what, text, n);
    what[n] = 0;
    let_the_first_speak();
    core_stop(FAILED, what, "a trap has spoilt it");
}
static void ends_by_trap(const char *what, const char *text) {
    if (core_refused_bytes) core_witness_begins();
    core_panicked(what, text);
    if (core_refused_bytes) { stop_for_memory(TRAPPED, what, text); core_witness_ends(); return; }
    if (atomic_load(&core_was_refused)) let_the_first_speak();
    stop(TRAPPED, what, text);
}
void core_trapped(const char *what) {
    if (!blood_cdylib_last_trap()) { core_stop(FAILED, what, NULL); return; }
    ends_by_trap(what, blood_last_trap_msg());
}
int core_outlives_trap(const char *what, u32 (*is_whole)(void *)) {
    char why[600];
    if (core_refused_bytes || !blood_cdylib_last_trap()) { core_trapped(what); return 0; }
    core_join(why, sizeof why, blood_last_trap_msg(), NULL, NULL);
    if (!core_try((void *)is_whole, NULL, what)) { ends_by_trap(what, why); return 0; }
    core_panicked(what, why);
    return 1;
}
int core_give_family_up(u32 hook) {
    const char *name = core_hook_name(hook);
    char why[600], own[600];
    int trapped = blood_cdylib_last_trap();
    if (core_refused_bytes || atomic_load(&core_stopped)) { core_trapped(name); return 0; }
    AcquireSRWLockExclusive(&words_lock);
    int has_words = !trapped && *words && words_by == GetCurrentThreadId();
    if (has_words) memcpy(own, words, sizeof own);
    ReleaseSRWLockExclusive(&words_lock);
    core_join(why, sizeof why, name, ": ", trapped ? blood_last_trap_msg() : has_words ? own : "it failed without a reason");
    if (!core_family_withdraw(core_hook_family(hook), why)) { core_trapped(name); return 0; }
    if (trapped) core_panicked(name, blood_last_trap_msg());
    AcquireSRWLockExclusive(&words_lock);
    if (has_words && words_by == GetCurrentThreadId() && !atomic_load(&core_stopped)) *words = 0;
    ReleaseSRWLockExclusive(&words_lock);
    return 1;
}
void core_explain(u32 cause, const uint8_t *text, size_t length) {
    AcquireSRWLockExclusive(&words_lock);
    if (atomic_load(&core_stopped) == cause) {
        size_t n = length < sizeof words ? length : sizeof words - 1;
        memcpy(words, text, n);
        words[n] = 0;
        words_by = GetCurrentThreadId();
    }
    ReleaseSRWLockExclusive(&words_lock);
}
u32 core_reason(uint8_t *out, size_t room, u64 *length) {
    AcquireSRWLockExclusive(&words_lock);
    size_t n = strlen(words);
    *length = n < room ? n : room;
    memcpy(out, words, *length);
    ReleaseSRWLockExclusive(&words_lock);
    return atomic_load(&core_stopped);
}

static SRWLOCK lock = SRWLOCK_INIT;
static struct { u64 ended, running, taken, reading, queued, settled, written, lost_to_load, over_at, world; i64 number; const Thread *ended_by; u32 is_late; _Atomic(int) open; } hours;
_Atomic(u32) core_hour_waits, core_hour_due, core_world_waits;

static _Atomic(u64) world = 1, lapses;
static u64 played = 1, captured_world, captured_played, refused_world, worlds_unread;
static _Atomic(u64) read_world;
static u32 take_hour(void) {
    atomic_store(&core_hour_due, 0);
    return atomic_exchange(&core_hour_waits, 0);
}
static int is_owed(void) {
    return !atomic_load(&core_hour_waits) && !hours.reading && !hours.running && world != captured_world && hours.world == played && hours.ended != hours.settled && hours.number != NO_HOUR;
}
static int is_new(void) { return world != captured_world && played != captured_played; }
static u32 wants_reading(void) { return hours.open && (is_new() || is_owed()); }
typedef struct Ended { u64 world; i64 first, last; } Ended;
static struct { Ended *runs; u64 count, room, captured; } missing;
static void note_unread(i64 number) {
    if (number == NO_HOUR) return;
    Ended *last_run = missing.count > missing.captured ? &missing.runs[missing.count - 1] : NULL;
    if (last_run && last_run->world == played && last_run->last + 1 == number) { last_run->last = number; return; }
    if (missing.count == missing.room) {
        u64 room = missing.room ? 2 * missing.room : 8;
        Ended *runs = core_zeroed(room * sizeof *runs);
        if (!runs) return;
        if (missing.count) memcpy(runs, missing.runs, missing.count * sizeof *runs);
        core_free(missing.runs);
        missing.runs = runs;
        missing.room = room;
    }
    missing.runs[missing.count++] = (Ended){played, number, number};
}
static void has_read(int told) {
    if (told && missing.captured) {
        missing.count -= missing.captured;
        memmove(missing.runs, missing.runs + missing.captured, missing.count * sizeof *missing.runs);
    }
    missing.captured = 0;
}
u64 core_hours_unread_since(Ended *out, size_t room) {
    AcquireSRWLockExclusive(&lock);
    u64 count = missing.captured ? missing.captured : missing.count;
    if (count && room) memcpy(out, missing.runs, (count < room ? count : room) * sizeof *out);
    ReleaseSRWLockExclusive(&lock);
    return count;
}
static void give_world_up(void) {
    worlds_unread += refused_world != 0;
    refused_world = 0;
}

typedef struct Block { struct Block *next; u32 taken, used; Event events[63]; } Block;
typedef struct Queue { Block *oldest, *newest; u64 count; } Queue;
static SRWLOCK told_lock = SRWLOCK_INIT;
static Queue told, numbered;
static u64 events_handed, next_number;

typedef struct Frame { struct Frame *next; size_t length; u64 hours; i64 hour; uint8_t bytes[]; } Frame;
static Frame *staged, *first, *last;
static u64 hours_in_hand, frames_written;
static int frame_in_hand, asks_for_a_turn;
static CONDITION_VARIABLE arrived = CONDITION_VARIABLE_INIT;
static int finishing;
static HANDLE spool;
typedef struct Captures { u64 begun, over; } Captures;
static Captures captures;

void core_number_from(u64 number, u64 first_world) { next_number = number; world = played = first_world ? first_world : 1; }
u64 core_world_now(void) {
    AcquireSRWLockExclusive(&lock);
    u64 now = hours.open ? played : 0;
    ReleaseSRWLockExclusive(&lock);
    return now;
}
u64 core_lapses(void) { return atomic_load(&lapses); }
u32 core_has_stopped(void) { return atomic_load(&core_stopped); }
static u64 hour_at;
int32_t sys_read_32(uint64_t from, uint64_t *to);
i64 core_hour_of(u64 state) {
    u64 hour;
    return state && sys_read_32(state + hour_at, &hour) ? (i32)hour : NO_HOUR;
}
void core_watch(u64 behind_state) {
    hour_at = behind_state;
    AcquireSRWLockExclusive(&lock);
    hours.open = 1;
    ReleaseSRWLockExclusive(&lock);
    atomic_store(&core_world_waits, 1);
    atomic_store(&core_watching, 1);
}

void core_world_void(void) {
    AcquireSRWLockExclusive(&lock);
    give_world_up();
    played = ++world;
    core_notes_void(world - 1, world);
    hours.lost_to_load += take_hour();
    ReleaseSRWLockExclusive(&lock);
    core_mark_everything();
}
static void other_world(void) {
    AcquireSRWLockExclusive(&lock);
    world++;
    refused_world = 0;
    core_notes_void(world - 1, world);
    take_hour();
    ReleaseSRWLockExclusive(&lock);
    core_mark_everything();
}
void core_world_lapses(void) {
    atomic_store(&core_watching, 0);
    other_world();
}
void core_world_resumes(void) {
    other_world();
    atomic_fetch_add(&lapses, 1);
    atomic_store(&core_watching, 1);
    if (atomic_load(&core_stopped)) atomic_store(&core_watching, 0);
    AcquireSRWLockExclusive(&lock);
    atomic_store(&core_world_waits, wants_reading());
    ReleaseSRWLockExclusive(&lock);
    atomic_store(&core_lapsed, 0);
}
u32 core_world_unread(void) {
    AcquireSRWLockExclusive(&lock);
    u32 unread = wants_reading() && world != atomic_load(&read_world);
    ReleaseSRWLockExclusive(&lock);
    return unread;
}
void core_world_is_read(void) {
    atomic_store(&read_world, world);
    core_moment_read();
}

i64 core_hour_waiting(void) {
    core_moment(WRITERS_ARE_OUT);
    AcquireSRWLockExclusive(&lock);
    i64 hour = atomic_load(&core_hour_waits) ? hours.number : NO_HOUR;
    ReleaseSRWLockExclusive(&lock);
    return hour;
}
u32 core_hours_unread(void) {
    AcquireSRWLockExclusive(&lock);
    u32 unread = hours.running || atomic_load(&core_hour_waits);
    ReleaseSRWLockExclusive(&lock);
    return unread;
}

u32 core_hour_begins(void) {
    AcquireSRWLockExclusive(&lock);
    u32 counted = hours.open;
    if (counted) give_world_up();
    hours.running += counted;
    take_hour();
    ReleaseSRWLockExclusive(&lock);
    if (!counted) return 0;
    if (core_own) core_own->updating = 1;
    return 1;
}
void core_hour_ends(i64 number) {
    AcquireSRWLockExclusive(&lock);
    if (hours.open) { hours.running--; hours.ended++; hours.number = number; hours.world = played; hours.over_at = UINT64_MAX; hours.ended_by = core_own; hours.is_late = 0; note_unread(number); atomic_store(&core_hour_waits, 1); }
    ReleaseSRWLockExclusive(&lock);
    if (core_own) core_own->updating = 0;
}
void core_hour_is_over(void) {
    AcquireSRWLockExclusive(&lock);
    int is_due = hours.ended_by == core_own && atomic_load(&core_hour_waits);
    u64 ended = hours.ended;
    if (is_due) { hours.over_at = core_clock(); atomic_store(&core_hour_due, DUE); core_moment_asked(); }
    ReleaseSRWLockExclusive(&lock);
    if (!is_due) return;
    core_pause_others(core_own, 1);
    AcquireSRWLockExclusive(&lock);
    if (hours.ended == ended && atomic_load(&core_hour_waits)) hours.over_at = core_clock();
    ReleaseSRWLockExclusive(&lock);
}
void core_hour_is_late(u32 how) {
    AcquireSRWLockExclusive(&lock);
    if (atomic_load(&core_hour_waits) && hours.is_late < how) hours.is_late = how;
    if (atomic_load(&core_hour_due)) atomic_store(&core_hour_due, DUE_AND_LATE);
    ReleaseSRWLockExclusive(&lock);
}
int core_hour_goes_on(const Thread *t) {
    AcquireSRWLockExclusive(&lock);
    int goes_on = atomic_load(&core_hour_waits) && !atomic_load(&core_hour_due) && hours.ended_by == t;
    ReleaseSRWLockExclusive(&lock);
    return goes_on;
}

static int append(Queue *queue, const Event *event) {
    if (!queue->newest || queue->newest->used == ARRAYSIZE(queue->newest->events)) {
        Block *block = core_zeroed(sizeof *block);
        if (!block) return 0;
        if (queue->newest) queue->newest->next = block; else queue->oldest = block;
        queue->newest = block;
    }
    queue->newest->events[queue->newest->used++] = *event;
    queue->count++;
    return 1;
}
static void drop_events(Queue *queue, u64 count) {
    queue->count -= count;
    while (count) {
        Block *block = queue->oldest;
        u64 some = block->used - block->taken < count ? block->used - block->taken : count;
        block->taken += (u32)some;
        count -= some;
        if (block->taken < block->used) break;
        queue->oldest = block->next;
        if (!queue->oldest) queue->newest = NULL;
        core_free(block);
    }
}
static void put_behind(Queue *queue, const Queue *more) {
    if (!more->count) return;
    if (queue->newest) queue->newest->next = more->oldest; else queue->oldest = more->oldest;
    queue->newest = more->newest;
    queue->count += more->count;
}
enum { BY_NO_WRITER = 1u << 31 };
void core_event(Event *event) {
    u32 by_no_writer = core_is_no_writer(core_own);
    u64 clock = core_played(&event->thread, &by_no_writer);
    if (!clock) event->thread = GetCurrentThreadId();
    if (by_no_writer) event->hook |= BY_NO_WRITER;
    AcquireSRWLockExclusive(&told_lock);
    event->number = clock ? clock : core_clock();
    event->world = clock ? core_played_world(clock, world) : world;
    int kept = !hours.open || append(&told, event);
    ReleaseSRWLockExclusive(&told_lock);
    if (!kept) core_stop(NO_MEMORY, "an event", "no memory to keep it");
}

typedef struct Order { u64 clock; Event *event; } Order;
static void join_runs(const Order *from, Order *to, u64 begin, u64 middle, u64 end) {
    for (u64 a = begin, b = middle, at = begin; at < end; at++) to[at] = b == end || (a < middle && from[a].clock <= from[b].clock) ? from[a++] : from[b++];
}
static u64 run_end(const Order *order, u64 at, u64 count) {
    for (at++; at < count && order[at - 1].clock <= order[at].clock;) at++;
    return at;
}
static u64 end_of_hour(void) {
    AcquireSRWLockExclusive(&lock);
    u64 end = atomic_load(&core_hour_waits) ? hours.over_at : UINT64_MAX;
    ReleaseSRWLockExclusive(&lock);
    return end;
}
static int leave_for_next(const Event *event) {
    AcquireSRWLockExclusive(&told_lock);
    int kept = append(&told, event);
    ReleaseSRWLockExclusive(&told_lock);
    return kept;
}
static const Order *in_order(Order *order, Order *spare, u64 count) {
    for (;;) {
        u64 runs = 0;
        for (u64 begin = 0; begin < count; runs++) {
            u64 middle = run_end(order, begin, count), end = middle < count ? run_end(order, middle, count) : count;
            join_runs(order, spare, begin, middle, end);
            begin = end;
        }
        Order *other = order;
        order = spare;
        spare = other;
        if (runs <= 1) return order;
    }
}
void core_events_number(void) {
    core_moment(NOTES_ARE_PLAYED);
    AcquireSRWLockExclusive(&told_lock);
    Queue some = told;
    told = (Queue){0};
    ReleaseSRWLockExclusive(&told_lock);
    if (!some.count) return;
    u64 count = 0, end = end_of_hour();
    Order *room = core_zeroed(2 * some.count * sizeof *room);
    int kept = room != NULL;
    for (Block *block = some.oldest; block && room; block = block->next)
        for (u32 i = 0; i < block->used; i++) {
            Event *event = &block->events[i];
            if (event->hook & BY_NO_WRITER && event->number > end) { kept &= leave_for_next(event); continue; }
            event->hook &= ~BY_NO_WRITER;
            room[count++] = (Order){event->number, event};
        }
    const Order *order = kept ? in_order(room, room + count, count) : NULL;
    AcquireSRWLockExclusive(&lock);
    u64 number = next_number;
    next_number += kept ? count : 0;
    ReleaseSRWLockExclusive(&lock);
    Queue fresh = {0};
    for (u64 i = 0; i < count && kept; i++) {
        order[i].event->number = number++;
        kept = append(&fresh, order[i].event);
    }
    AcquireSRWLockExclusive(&lock);
    put_behind(&numbered, &fresh);
    ReleaseSRWLockExclusive(&lock);
    drop_events(&some, some.count);
    core_free(room);
    if (!kept) core_stop(NO_MEMORY, "the events", "no memory to put them in order");
}
u64 core_events_take(Event *out, size_t room) {
    u64 taken = 0;
    AcquireSRWLockExclusive(&lock);
    for (Block *block = numbered.oldest; block && taken < room; block = block->next)
        for (u32 i = block->taken; i < block->used && taken < room; i++) out[taken++] = block->events[i];
    events_handed = taken;
    ReleaseSRWLockExclusive(&lock);
    return taken;
}

u32 core_capture(u32 placement, Capture *out) {
    core_moment(EVENTS_STAND);
    AcquireSRWLockExclusive(&lock);
    u32 hour = take_hour(), again = !hour && is_owed(), loaded = !hour && !again && is_new();
    hour |= again;
    atomic_store(&core_world_waits, 0);
    hours.taken = hours.ended;
    missing.captured = missing.count;
    hours.reading = hour;
    events_handed = 0;
    *out = (Capture){hours.ended - hours.settled - hour, numbered.count, world, played, hour ? hours.number : NO_HOUR, placement, loaded, again ? LATE : hour ? hours.is_late : IN_TIME};
    captures.begun += hour || loaded;
    core_moment_of(out->hour, world != captured_world);
    ReleaseSRWLockExclusive(&lock);
    return hour || loaded;
}
u32 core_frame_stage(const uint8_t *bytes, size_t length) {
    Frame *frame = core_reach(AT_FRAME) ? NULL : core_zeroed(sizeof *frame + length);
    if (!frame) return 0;
    frame->length = length;
    memcpy(frame->bytes, bytes, length);
    core_free(staged);
    staged = frame;
    return 1;
}
void core_frame_settle(u32 answer, const Capture *capture) {
    if (capture->placement == BESIDE) core_stack_seen(OF_THE_READER);
    Frame *frame = staged;
    staged = NULL;
    AcquireSRWLockExclusive(&lock);
    int here = world == capture->world, same = here || atomic_load(&read_world) == capture->world;
    int told = same && answer == STAGED && frame && !atomic_load(&core_stopped), nothing = same && answer == NOTHING && capture->loaded;
    hours.reading = 0;
    atomic_store(&read_world, 0);
    if (told || nothing) {
        captured_world = capture->world;
        captured_played = capture->played;
        if (here) refused_world = 0;
    } else if (here && captured_world != world) {
        if (capture->loaded) refused_world = world;
        atomic_store(&core_world_waits, wants_reading());
    }
    if (told) {
        frame->hours = !capture->loaded;
        frame->hour = capture->hour;
        hours.settled = hours.taken;
        hours.queued += frame->hours;
        drop_events(&numbered, events_handed);
        if (last) last->next = frame; else first = frame;
        last = frame;
    }
    has_read(told);
    captures.over++;
    ReleaseSRWLockExclusive(&lock);
    if (told) { WakeConditionVariable(&arrived); return; }
    core_free(frame);
    if (!nothing) core_mark_everything();
}

void core_captures(Captures *out) {
    AcquireSRWLockExclusive(&lock);
    *out = captures;
    ReleaseSRWLockExclusive(&lock);
}

static void count_frame(void) {
    if (!frame_in_hand) return;
    frame_in_hand = 0;
    frames_written++;
    hours.written += hours_in_hand;
    hours.queued -= hours_in_hand;
    hours_in_hand = 0;
}
void core_frame_is_written(void) {
    AcquireSRWLockExclusive(&lock);
    count_frame();
    ReleaseSRWLockExclusive(&lock);
}
u32 core_append(const uint8_t *record, size_t length, u32 is_frame) {
    HANDLE file = (HANDLE)core_held(RECORDING);
    LARGE_INTEGER nowhere = {0}, end;
    DWORD written = 0;
    if (!SetFilePointerEx(file, nowhere, &end, FILE_CURRENT)) return 0;
    if (!WriteFile(file, record, (DWORD)length, &written, NULL) || written != length) {
        DWORD why = GetLastError();
        SetFilePointerEx(file, end, NULL, FILE_BEGIN);
        SetEndOfFile(file);
        SetLastError(why);
        return 0;
    }
    if (is_frame) core_frame_is_written();
    return 1;
}
extern u32 core_write(const uint8_t *bytes, size_t length);
static u32 write_frame(void *frame) { return core_write(((Frame *)frame)->bytes, ((Frame *)frame)->length); }
extern u32 core_between(void);
static u32 between(void *unused) { (void)unused; return core_between(); }
enum { TURN = 5000 };
static DWORD left_of(u64 turn) {
    u64 passed = GetTickCount64() - turn;
    return passed < TURN ? (DWORD)(TURN - passed) : 0;
}
static int takes_turn(u64 turn) {
    AcquireSRWLockExclusive(&lock);
    int asked = asks_for_a_turn;
    asks_for_a_turn = 0;
    ReleaseSRWLockExclusive(&lock);
    return asked || !left_of(turn);
}
void core_wake_spool(void) {
    AcquireSRWLockExclusive(&lock);
    asks_for_a_turn = 1;
    ReleaseSRWLockExclusive(&lock);
    WakeConditionVariable(&arrived);
}
static DWORD WINAPI run_spool(void *unused) {
    (void)unused;
    int broken = 0;
    core_phase = P_SPOOL;
    for (u64 turn = GetTickCount64();;) {
        if (takes_turn(turn)) {
            if (!broken && !atomic_load(&core_stopped)) core_answer(between, NULL, "writing the recording");
            turn = GetTickCount64();
        }
        AcquireSRWLockExclusive(&lock);
        while (!first && !finishing && !asks_for_a_turn && left_of(turn)) SleepConditionVariableSRW(&arrived, &lock, left_of(turn), 0);
        Frame *frame = first;
        if (frame && !(first = frame->next)) last = NULL;
        hours_in_hand = frame ? frame->hours : 0;
        frame_in_hand = frame != NULL;
        int is_over = !frame && finishing;
        ReleaseSRWLockExclusive(&lock);
        if (is_over) return 0;
        if (!frame) continue;
        core_attempted_hour = frame->hour;
        broken = broken || !core_answer(write_frame, frame, "writing the recording");
        core_attempted_hour = NO_HOUR;
        AcquireSRWLockExclusive(&lock);
        hours.queued -= hours_in_hand;
        hours_in_hand = 0;
        frame_in_hand = 0;
        ReleaseSRWLockExclusive(&lock);
        core_free(frame);
    }
}
HANDLE core_spool(void) { return spool; }
u32 core_spool_start(void) { return (spool = core_thread(run_spool)) != NULL; }
int core_spool_finish(void (*meanwhile)(u64 waiting)) {
    enum { LOOKS_EVERY = 1000 };
    if (!spool) return 1;
    AcquireSRWLockExclusive(&lock);
    finishing = 1;
    ReleaseSRWLockExclusive(&lock);
    WakeAllConditionVariable(&arrived);
    int is_over;
    for (u64 since = GetTickCount64(); !(is_over = WaitForSingleObject(spool, LOOKS_EVERY) == WAIT_OBJECT_0) && GetTickCount64() - since < core_patience();) {
        Account account;
        core_account(&account);
        meanwhile(account.ended - account.written - account.lost);
    }
    HANDLE thread = spool;
    AcquireSRWLockExclusive(&lock);
    spool = NULL;
    ReleaseSRWLockExclusive(&lock);
    CloseHandle(thread);
    return is_over;
}

void core_close(void) {
    core_events_number();
    AcquireSRWLockExclusive(&lock);
    atomic_store(&core_watching, 0);
    hours.ended += hours.running;
    hours.running = 0;
    hours.open = 0;
    give_world_up();
    ReleaseSRWLockExclusive(&lock);
    core_mark_everything();
}
void core_account(Account *out) {
    AcquireSRWLockExclusive(&lock);
    u64 pending = (hours.open ? atomic_load(&core_hour_waits) + hours.reading + is_owed() : 0) + (hours.open || spool ? hours.queued : 0);
    *out = (Account){hours.ended, hours.written, hours.ended - hours.written - pending, numbered.count + told.count, next_number + told.count, played, hours.lost_to_load, worlds_unread, frames_written};
    ReleaseSRWLockExclusive(&lock);
}
