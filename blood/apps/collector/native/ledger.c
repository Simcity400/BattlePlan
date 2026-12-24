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
static struct { u64 ended, running, taken, settled, written, lost_to_load; i64 number; int open; } hours;
_Atomic(u32) core_hour_waits, core_world_waits;

static u64 world = 1, captured_world;

typedef struct Block { struct Block *next; u32 taken, used; Event events[63]; } Block;
static Block *oldest, *newest;
static u64 events_waiting, next_number;

typedef struct Frame { struct Frame *next; size_t length; u64 hours; uint8_t bytes[]; } Frame;
static Frame *staged, *first, *last;
static u64 hours_in_hand;
static CONDITION_VARIABLE arrived = CONDITION_VARIABLE_INIT;
static int finishing;
static HANDLE spool;

void core_number_from(u64 number, u64 first_world) { next_number = number; world = first_world ? first_world : 1; }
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
    world++;
    hours.lost_to_load += atomic_exchange(&core_hour_waits, 0);
    ReleaseSRWLockExclusive(&lock);
    core_mark_everything();
}
u32 core_world_unread(void) {
    AcquireSRWLockExclusive(&lock);
    u32 unread = hours.open && world != captured_world;
    ReleaseSRWLockExclusive(&lock);
    return unread;
}

u32 core_hour_begins(void) {
    AcquireSRWLockExclusive(&lock);
    u32 counted = hours.open;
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
    while (oldest && taken < room) {
        Block *block = oldest;
        while (taken < room && block->taken < block->used) out[taken++] = block->events[block->taken++];
        if (block->taken < block->used) break;
        oldest = block->next;
        if (!oldest) newest = NULL;
        core_free(block);
    }
    events_waiting -= taken;
    ReleaseSRWLockExclusive(&lock);
    return taken;
}

u32 core_capture(u32 placement, u32 loaded, Capture *out) {
    AcquireSRWLockExclusive(&lock);
    u32 waits = loaded ? world != captured_world : atomic_exchange(&core_hour_waits, 0);
    hours.taken = hours.ended;
    atomic_store(&core_world_waits, 0);
    *out = (Capture){hours.ended - hours.settled - !loaded, events_waiting, world, loaded ? 0 : hours.number, placement, loaded};
    ReleaseSRWLockExclusive(&lock);
    return waits;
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
    int same = world == capture->world;
    if (same && (answer == NOTHING || (answer == STAGED && frame))) captured_world = world;
    ReleaseSRWLockExclusive(&lock);
    if (answer == NOTHING && capture->loaded && same) return;
    if (answer != STAGED || !frame || !same || atomic_load(&core_stopped)) {
        core_free(frame);
        core_mark_everything();
        return;
    }
    frame->hours = !capture->loaded;
    AcquireSRWLockExclusive(&lock);
    hours.settled = hours.taken;
    if (last) last->next = frame; else first = frame;
    last = frame;
    ReleaseSRWLockExclusive(&lock);
    WakeConditionVariable(&arrived);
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
    if (is_frame) { hours.written += hours_in_hand; hours_in_hand = 0; }
    ReleaseSRWLockExclusive(&lock);
    return 1;
}
extern u32 core_write(const uint8_t *bytes, size_t length);
static u32 write_frame(void *frame) { return core_write(((Frame *)frame)->bytes, ((Frame *)frame)->length); }
static DWORD WINAPI run_spool(void *unused) {
    (void)unused;
    int broken = 0;
    core_phase = P_SPOOL;
    for (;;) {
        AcquireSRWLockExclusive(&lock);
        while (!first && !finishing) SleepConditionVariableSRW(&arrived, &lock, INFINITE, 0);
        Frame *frame = first;
        if (frame && !(first = frame->next)) last = NULL;
        hours_in_hand = frame ? frame->hours : 0;
        ReleaseSRWLockExclusive(&lock);
        if (!frame) return 0;
        broken = broken || !core_answer(write_frame, frame, "writing the recording");
        core_free(frame);
    }
}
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
    ReleaseSRWLockExclusive(&lock);
    core_mark_everything();
}
void core_account(Account *out) {
    AcquireSRWLockExclusive(&lock);
    *out = (Account){hours.ended, hours.ended - hours.written, events_waiting, next_number, world, hours.lost_to_load};
    ReleaseSRWLockExclusive(&lock);
}
