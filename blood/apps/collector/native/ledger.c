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
int core_stop(u32 cause, const char *what, const char *text) {
    u32 running = RUNNING;
    if (!atomic_compare_exchange_strong(&core_stopped, &running, cause)) return 0;
    atomic_store(&core_watching, 0);
    core_mark_everything();
    AcquireSRWLockExclusive(&words_lock);
    if (text) core_join(words, sizeof words, what, ": ", text);
    else if (!*words) core_join(words, sizeof words, what, ": ", cause == ESCAPED ? "the game threw an exception through it" : "it failed without a reason");
    ReleaseSRWLockExclusive(&words_lock);
    if (cause == NO_MEMORY) core_witness_failure(what);
    return 1;
}
void core_trapped(const char *what) {
    if (!blood_cdylib_last_trap()) { core_stop(FAILED, what, NULL); return; }
    core_panicked(what, blood_last_trap_msg());
    if (core_stop(TRAPPED, what, blood_last_trap_msg()) && core_refused_bytes) core_witness_failure(what);
}
void core_explain(u32 cause, const uint8_t *text, size_t length) {
    AcquireSRWLockExclusive(&words_lock);
    if (atomic_load(&core_stopped) == cause) {
        size_t n = length < sizeof words ? length : sizeof words - 1;
        memcpy(words, text, n);
        words[n] = 0;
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
static struct { u64 ended, running, taken, reading, queued, settled, written, lost_to_load; i64 number; int open; } hours;
_Atomic(u32) core_hour_waits, core_world_waits;

static u64 world = 1, captured_world, refused_world, worlds_unread;
static _Atomic(u64) read_world;
static void give_world_up(void) {
    worlds_unread += refused_world != 0;
    refused_world = 0;
}

typedef struct Block { struct Block *next; u32 taken, used; Event events[63]; } Block;
static Block *oldest, *newest;
static u64 events_waiting, events_handed, next_number;

typedef struct Frame { struct Frame *next; size_t length; u64 hours; i64 hour; uint8_t bytes[]; } Frame;
static Frame *staged, *first, *last;
static u64 hours_in_hand, frames_written;
static CONDITION_VARIABLE arrived = CONDITION_VARIABLE_INIT;
static int finishing;
static HANDLE spool;

void core_number_from(u64 number, u64 first_world) { next_number = number; world = first_world ? first_world : 1; }
u64 core_world_now(void) {
    AcquireSRWLockExclusive(&lock);
    u64 now = hours.open ? world : 0;
    ReleaseSRWLockExclusive(&lock);
    return now;
}
u32 core_has_stopped(void) { return atomic_load(&core_stopped); }
void core_watch(void) {
    AcquireSRWLockExclusive(&lock);
    hours.open = 1;
    ReleaseSRWLockExclusive(&lock);
    atomic_store(&core_world_waits, 1);
    atomic_store(&core_watching, 1);
}

void core_world_void(void) {
    AcquireSRWLockExclusive(&lock);
    give_world_up();
    world++;
    hours.lost_to_load += atomic_exchange(&core_hour_waits, 0);
    ReleaseSRWLockExclusive(&lock);
    core_mark_everything();
}
u32 core_world_unread(void) {
    AcquireSRWLockExclusive(&lock);
    u32 unread = hours.open && world != captured_world && world != atomic_load(&read_world);
    ReleaseSRWLockExclusive(&lock);
    return unread;
}
void core_world_is_read(void) { atomic_store(&read_world, world); }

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
    atomic_store(&core_hour_waits, 0);
    ReleaseSRWLockExclusive(&lock);
    if (!counted) return 0;
    if (core_own) core_own->updating = 1;
    ResetEvent((HANDLE)core_held(IDLE));
    return 1;
}
void core_hour_ends(i64 number) {
    AcquireSRWLockExclusive(&lock);
    if (hours.open) { hours.running--; hours.ended++; hours.number = number; atomic_store(&core_hour_waits, 1); }
    ReleaseSRWLockExclusive(&lock);
    if (core_own) core_own->updating = 0;
    SetEvent((HANDLE)core_held(IDLE));
}

static int append(Event *event) {
    event->number = next_number++;
    event->thread = GetCurrentThreadId();
    event->world = world;
    if (!newest || newest->used == ARRAYSIZE(newest->events)) {
        Block *block = core_zeroed(sizeof *block);
        if (!block) return 0;
        if (newest) newest->next = block; else oldest = block;
        newest = block;
    }
    newest->events[newest->used++] = *event;
    events_waiting++;
    return 1;
}
void core_event(Event *event) {
    AcquireSRWLockExclusive(&lock);
    int kept = !hours.open || append(event);
    ReleaseSRWLockExclusive(&lock);
    if (!kept) core_stop(NO_MEMORY, "an event", "no memory to keep it");
}
u64 core_events_take(Event *out, size_t room) {
    u64 taken = 0;
    AcquireSRWLockExclusive(&lock);
    for (Block *block = oldest; block && taken < room; block = block->next)
        for (u32 i = block->taken; i < block->used && taken < room; i++) out[taken++] = block->events[i];
    events_handed = taken;
    ReleaseSRWLockExclusive(&lock);
    return taken;
}
static void drop_events(u64 count) {
    events_waiting -= count;
    while (count) {
        Block *block = oldest;
        u64 some = block->used - block->taken < count ? block->used - block->taken : count;
        block->taken += (u32)some;
        count -= some;
        if (block->taken < block->used) break;
        oldest = block->next;
        if (!oldest) newest = NULL;
        core_free(block);
    }
}

u32 core_capture(u32 placement, Capture *out) {
    AcquireSRWLockExclusive(&lock);
    u32 hour = atomic_exchange(&core_hour_waits, 0), loaded = !hour && world != captured_world;
    atomic_store(&core_world_waits, 0);
    hours.taken = hours.ended;
    hours.reading = hour;
    events_handed = 0;
    *out = (Capture){hours.ended - hours.settled - hour, events_waiting, world, hour ? hours.number : NO_HOUR, placement, loaded};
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
    Frame *frame = staged;
    staged = NULL;
    AcquireSRWLockExclusive(&lock);
    int here = world == capture->world, same = here || atomic_load(&read_world) == capture->world;
    int told = same && answer == STAGED && frame && !atomic_load(&core_stopped), nothing = same && answer == NOTHING && capture->loaded;
    hours.reading = 0;
    atomic_store(&read_world, 0);
    if (told || nothing) {
        captured_world = capture->world;
        if (here) refused_world = 0;
    } else if (here && captured_world != world) {
        if (capture->loaded) refused_world = world;
        atomic_store(&core_world_waits, hours.open);
    }
    if (told) {
        frame->hours = !capture->loaded;
        frame->hour = capture->hour;
        hours.settled = hours.taken;
        hours.queued += frame->hours;
        drop_events(events_handed);
        if (last) last->next = frame; else first = frame;
        last = frame;
    }
    ReleaseSRWLockExclusive(&lock);
    if (told) { WakeConditionVariable(&arrived); return; }
    core_free(frame);
    if (!nothing) core_mark_everything();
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
    AcquireSRWLockExclusive(&lock);
    if (is_frame) { frames_written++; hours.written += hours_in_hand; hours.queued -= hours_in_hand; hours_in_hand = 0; }
    ReleaseSRWLockExclusive(&lock);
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
static DWORD WINAPI run_spool(void *unused) {
    (void)unused;
    int broken = 0;
    core_phase = P_SPOOL;
    for (u64 turn = GetTickCount64();;) {
        if (!left_of(turn)) {
            if (!broken && !atomic_load(&core_stopped)) core_answer(between, NULL, "writing the recording");
            turn = GetTickCount64();
        }
        AcquireSRWLockExclusive(&lock);
        while (!first && !finishing && left_of(turn)) SleepConditionVariableSRW(&arrived, &lock, left_of(turn), 0);
        Frame *frame = first;
        if (frame && !(first = frame->next)) last = NULL;
        hours_in_hand = frame ? frame->hours : 0;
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
        ReleaseSRWLockExclusive(&lock);
        core_free(frame);
    }
}
HANDLE core_spool(void) { return spool; }
u32 core_spool_start(void) { return (spool = core_thread(run_spool)) != NULL; }
void core_spool_finish(void) {
    if (!spool) return;
    AcquireSRWLockExclusive(&lock);
    finishing = 1;
    ReleaseSRWLockExclusive(&lock);
    WakeAllConditionVariable(&arrived);
    WaitForSingleObject(spool, core_patience());
    CloseHandle(spool);
    spool = NULL;
}

void core_close(void) {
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
    u64 pending = hours.open ? atomic_load(&core_hour_waits) + hours.reading + hours.queued : 0;
    *out = (Account){hours.ended, hours.written, hours.ended - hours.written - pending, events_waiting, next_number, world, hours.lost_to_load, worlds_unread, frames_written};
    ReleaseSRWLockExclusive(&lock);
}
