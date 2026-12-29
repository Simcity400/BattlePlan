#include "ledger.h"
#include <stdio.h>

// Every hook looks at these, and little more than the end of an hour changes them. So they are one line of the processor's cache, and nothing lies beside them that our own threads write while the game goes on.
#define LOOKED_AT __attribute__((used, section("looked")))
LOOKED_AT _Alignas(64) _Atomic(u32) core_watching = 0;
LOOKED_AT _Atomic(u32) core_gate = 0;
LOOKED_AT _Atomic(u32) core_fences = 1;
LOOKED_AT _Atomic(u32) core_hour_due = 0;
LOOKED_AT _Atomic(u32) core_hour_waits = 0;
LOOKED_AT _Atomic(u32) core_world_waits = 0;
LOOKED_AT _Atomic(u32) core_lapsed = 0;
LOOKED_AT _Atomic(u32) core_stopped = 0;
LOOKED_AT _Alignas(64) static char behind_them[64] = {0};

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
enum { BREAKS_IN_A_ROW = 3, BREAKS_IN_ALL = 4 };
static _Atomic(u32) is_breaking;
static char broke_by[600];
static u32 breaks_in_a_row;
static _Atomic(u64) breaks;
static int ends_reading(u32 consecutive, u64 total) {
    return consecutive >= BREAKS_IN_A_ROW || total >= BREAKS_IN_ALL;
}
void core_reading_breaks(const char *what) {
    if (!blood_cdylib_last_trap()) { core_trapped(what); return; }
    if (core_refused_bytes) {
        // A crew member still has the failed allocation in its thread-local
        // state. Only a terminal refusal belongs in the session's witness.
        // The gate counts this hour once, after every member has returned.
        if (ends_reading(breaks_in_a_row + 1, atomic_load(&breaks) + 1)) { core_trapped(what); return; }
        // The spool uses the same gap reason for all unread hours. Keep the cause and hour together in progress.
        char when[sizeof " at -9223372036854775808:"] = "";
        if (core_attempted_hour != NO_HOUR) snprintf(when, sizeof when, " at %lld:", (long long)core_attempted_hour);
        core_step("reading_refused_bytes", when, (i64)core_refused_bytes);
    }
    if (atomic_exchange(&is_breaking, 1)) return;
    core_join(broke_by, sizeof broke_by, blood_last_trap_msg(), NULL, NULL);
    core_panicked(what, broke_by);
}
int core_outlives_reading(const char *what) {
    core_reading_breaks(what);
    atomic_store(&is_breaking, 0);
    if (atomic_load(&core_stopped)) return 0;
    u64 all = atomic_fetch_add(&breaks, 1) + 1;
    if (ends_reading(++breaks_in_a_row, all)) { stop(TRAPPED, what, broke_by); return 0; }
    core_step("reading_broken: the hour is lost, and the next one is read by a reader that knows nothing", NULL, (i64)all);
    return 1;
}
u64 core_readings_broken(void) { return atomic_load(&breaks); }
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

// The last status when the normal writer could not run. No allocation is safe here.
void core_tell_plainly(u64 session, int pinned) {
    static const char hex[] = "0123456789abcdef";
    static char text[6 * sizeof words + 256];
    uint8_t error[sizeof words];
    u64 length;
    Account account;
    core_account(&account);
    core_reason(error, sizeof error, &length);
    int n = snprintf(text, sizeof text, "{\"state\":\"%s\",\"session\":%llu,\"drain_complete\":false,\"error\":\"",
                     pinned ? "pinned" : "detached", (unsigned long long)session);
    if (n < 0) return;
    for (size_t i = 0; i < length; i++) {
        uint8_t c = error[i];
        if (c < ' ') {
            memcpy(text + n, "\\u00", 4);
            n += 4;
            text[n++] = hex[c >> 4];
            text[n++] = hex[c & 15];
        } else {
            // A long explanation may end partway through a UTF-8 character.
            if (c >= 0xc0 && length - i < (c >= 0xf0 ? 4u : c >= 0xe0 ? 3u : 2u)) break;
            if (c == '"' || c == '\\') text[n++] = '\\';
            text[n++] = (char)c;
        }
    }
    int end = snprintf(text + n, sizeof text - n, "\",\"hours\":%llu,\"dropped_frames\":%llu}",
                       (unsigned long long)account.written, (unsigned long long)account.lost);
    if (end > 0 && (size_t)(n + end) < sizeof text) core_file_write(STATUS_FILE, (const uint8_t *)text, (size_t)(n + end));
}

static SRWLOCK lock = SRWLOCK_INIT;
static struct { u64 ended, running, taken, reading, queued, settled, written, lost_to_load, over_at, world; i64 number; const Thread *ended_by; u32 is_late; _Atomic(int) open; } hours;

static _Atomic(u64) world = 1, lapses;
static u64 played = 1, captured_world, captured_played, refused_world, worlds_unread;
static _Atomic(u64) read_world;
static u64 capturing;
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

enum { A_BLOCK = 63 };
// An event stays where it was told until its hour is staged, and the hour's order is a chain through the blocks. So it needs no memory, and no refusal can end the recording there.
// What stands behind `events` is the reader's: how many of them he has gone by, and for how much the block is still held, one for each place and one for the list that it lies in.
typedef struct Order { struct Order *behind; struct Block *of; const Thread *by; } Order;
typedef struct Block { _Atomic(struct Block *) next; _Atomic(u32) used; Event events[A_BLOCK]; Order orders[A_BLOCK]; u32 seen, held; Telling *whose; } Block;
typedef struct Queue { Order *oldest, *newest; u64 count; } Queue;
static SRWLOCK told_lock = SRWLOCK_INIT;
// What is told for another thread, or by one that got no memory for a list of its own.
static Telling for_all;
static Queue numbered, left_over;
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
u32 core_world_is_read(void) {
    u64 now = world;
    atomic_store(&read_world, now);
    core_moment_read();
    return now == capturing;
}

i64 core_hour_waiting(void) {
    core_moment(WRITERS_ARE_OUT);
    AcquireSRWLockExclusive(&lock);
    i64 hour = atomic_load(&core_hour_waits) ? hours.number : NO_HOUR;
    ReleaseSRWLockExclusive(&lock);
    return hour;
}
u64 core_hours_queued(void) {
    AcquireSRWLockExclusive(&lock);
    u64 queued = hours.queued;
    ReleaseSRWLockExclusive(&lock);
    return queued;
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

// Room for a thousand events is already here when the heap refuses a block. Only the list for all takes of it.
enum { RESERVED = 16 };
static Block reserve_blocks[RESERVED];
static _Atomic(u32) reserve_used;
static int is_reserve(const Block *block) { return (uintptr_t)block - (uintptr_t)reserve_blocks < sizeof reserve_blocks; }
static Block *new_block(const Telling *own) {
    Block *block = core_zeroed(sizeof *block);
    if (block || own != &for_all) return block;
    for (u32 i = 0; i < RESERVED; i++) if (!(atomic_fetch_or(&reserve_used, 1u << i) >> i & 1)) return &reserve_blocks[i];
    return NULL;
}
static void release(Block *block) {
    if (is_reserve(block)) atomic_fetch_and(&reserve_used, ~(1u << (block - reserve_blocks))); else core_free(block);
}
static void put_ready(_Atomic(Block *) *spare, Block *first, Block *last) {
    Block *top = atomic_load_explicit(spare, memory_order_relaxed);
    do atomic_store_explicit(&last->next, top, memory_order_relaxed); while (!atomic_compare_exchange_weak_explicit(spare, &top, first, memory_order_release, memory_order_relaxed));
}
static void give_back(Block *block) {
    if (is_reserve(block)) { release(block); return; }
    put_ready(&block->whose->spare, block, block);
}
static void let_go(Block *block) { if (!--block->held) give_back(block); }

static Event *event_of(const Order *order) { return &order->of->events[order - order->of->orders]; }
static void add(Queue *queue, Order *order) {
    order->behind = NULL;
    if (queue->newest) queue->newest->behind = order; else queue->oldest = order;
    queue->newest = order;
    queue->count++;
}
static void drop_events(Queue *queue, u64 count) {
    for (queue->count -= count; count; count--) {
        Block *block = queue->oldest->of;
        queue->oldest = queue->oldest->behind;
        let_go(block);
    }
    if (!queue->oldest) queue->newest = NULL;
}
static void put_behind(Queue *queue, const Queue *more) {
    if (!more->count) return;
    if (queue->newest) queue->newest->behind = more->oldest; else queue->oldest = more->oldest;
    queue->newest = more->newest;
    queue->count += more->count;
}
static Block *next_of(const Block *block) { return atomic_load_explicit(&block->next, memory_order_acquire); }
static u32 used_of(const Block *block) { return atomic_load_explicit(&block->used, memory_order_acquire); }
static void begin_block(Block *block, Telling *own) {
    atomic_store_explicit(&block->next, NULL, memory_order_relaxed);
    atomic_store_explicit(&block->used, 0, memory_order_relaxed);
    block->seen = 0;
    block->held = A_BLOCK + 1;
    block->whose = own;
}
static Block *room_for_one(Telling *own) {
    Block *newest = own->newest;
    if (newest && atomic_load_explicit(&newest->used, memory_order_relaxed) < A_BLOCK) return newest;
    Block *block = atomic_exchange_explicit(&own->spare, NULL, memory_order_acquire);
    if (block) {
        Block *rest = atomic_load_explicit(&block->next, memory_order_relaxed), *none = NULL;
        if (rest && !atomic_compare_exchange_strong_explicit(&own->spare, &none, rest, memory_order_release, memory_order_relaxed)) {
            Block *end = rest;
            for (Block *next; (next = atomic_load_explicit(&end->next, memory_order_relaxed)); end = next) {}
            put_ready(&own->spare, rest, end);
        }
    } else if (!(block = new_block(own))) return NULL;
    begin_block(block, own);
    atomic_store_explicit(newest ? &newest->next : &own->oldest, block, memory_order_release);
    return own->newest = block;
}
static void put(Telling *own, Block *block, const Event *event) {
    u32 used = atomic_load_explicit(&block->used, memory_order_relaxed);
    block->events[used] = *event;
    atomic_store_explicit(&block->used, used + 1, memory_order_release);
    bump(&own->told);
}
// The game does some things on all its threads at once and each of them tells, so nobody here waits for another one.
static int tell(Telling *own, Event *event) {
    if (!hours.open) return 1;
    Block *block = room_for_one(own);
    if (!block) return 0;
    // The reader waits for whoever stands between his clock and the end of this, or an event from before the hour's end would come with the next one.
    atomic_store_explicit(&own->is_telling, 1, memory_order_relaxed);
    if (atomic_load_explicit(&core_fences, memory_order_relaxed)) atomic_thread_fence(memory_order_seq_cst); else atomic_signal_fence(memory_order_seq_cst);
    event->number = core_clock_alone();
    event->world = world;
    put(own, block, event);
    atomic_store_explicit(&own->is_telling, 0, memory_order_release);
    return 1;
}
static int tell_for_another(Event *event, u64 clock) {
    AcquireSRWLockExclusive(&told_lock);
    event->number = clock ? clock : core_clock_alone();
    event->world = clock ? core_played_world(clock, world) : world;
    Block *block = hours.open ? room_for_one(&for_all) : NULL;
    int kept = block || !hours.open;
    if (block) { block->orders[used_of(block)].by = clock ? NULL : core_own; put(&for_all, block, event); }
    ReleaseSRWLockExclusive(&told_lock);
    return kept;
}
enum { BY_NO_WRITER = 1u << 31 };
void core_event(Event *event) {
    u32 by_no_writer = core_is_no_writer(core_own);
    u64 clock = core_played(&event->thread, &by_no_writer);
    if (!clock) event->thread = GetCurrentThreadId();
    if (by_no_writer) event->hook |= BY_NO_WRITER;
    if (!clock && core_own && tell(&core_own->telling, event)) return;
    // Without memory for a list of his own he tells in the one for all: its reserve comes back as soon as the hour is staged, not when this thread tells again.
    if (!tell_for_another(event, clock)) core_stop(NO_MEMORY, "an event", "no memory to keep it");
}

static void until_told(const Telling *of) {
    for (u32 looks = 0; atomic_load_explicit(&of->is_telling, memory_order_acquire) && !core_is_gone(); looks++)
        if (looks < SIDE_LOOKS) _mm_pause(); else if (looks < 2 * SIDE_LOOKS) SwitchToThread(); else Sleep(1);
}
static u64 unnumbered(const Telling *of) {
    u64 taken = atomic_load_explicit(&of->taken, memory_order_acquire);
    return atomic_load_explicit(&of->told, memory_order_acquire) - taken;
}
static u64 all_unnumbered(void) {
    AcquireSRWLockExclusive(&told_lock);
    u64 count = left_over.count + unnumbered(&for_all);
    ReleaseSRWLockExclusive(&told_lock);
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) count += unnumbered(&t->telling);
    return count;
}
// Of the blocks that no hour has wanted since the last time half go.
static void give_half_away(Telling *of) {
    Block *unused = atomic_exchange_explicit(&of->spare, NULL, memory_order_acquire);
    for (int stays = 1; unused; stays = !stays) {
        Block *next = atomic_load_explicit(&unused->next, memory_order_relaxed);
        if (stays) give_back(unused); else release(unused);
        unused = next;
    }
}

static u64 clock_of(const Order *order) { return event_of(order)->number; }
// Cuts the events that rise from here on off from the rest.
static Order *cut_run(Order *order) {
    Order *behind;
    while ((behind = order->behind) && clock_of(order) <= clock_of(behind)) order = behind;
    order->behind = NULL;
    return behind;
}
static void join_runs(Order *a, Order *b, Queue *to) {
    while (a || b) {
        Order **least = !a || (b && clock_of(b) < clock_of(a)) ? &b : &a, *order = *least;
        *least = order->behind;
        add(to, order);
    }
}
static void put_in_order(Queue *events) {
    for (u64 runs = 2; runs > 1;) {
        Queue joined = {0};
        runs = 0;
        for (Order *a = events->oldest, *b, *rest; a; a = rest, runs++) {
            b = cut_run(a);
            rest = b ? cut_run(b) : NULL;
            join_runs(a, b, &joined);
        }
        *events = joined;
    }
}
static u64 end_of_hour(void) {
    AcquireSRWLockExclusive(&lock);
    u64 end = atomic_load(&core_hour_waits) ? hours.over_at : UINT64_MAX;
    ReleaseSRWLockExclusive(&lock);
    return end;
}
static int notes_were_played;
static int waits_with_notes(const Order *order) {
    const Telling *whose = order->of->whose;
    const Thread *by = whose == &for_all ? order->by : (const Thread *)((const char *)whose - offsetof(Thread, telling));
    return notes_were_played && by && by->notes_wait;
}
// Who only looked, behind the hour's end, told of the next one.
static void take_or_leave(Order *order, u64 cut, u64 end, Queue *now, Queue *next) {
    const Event *event = event_of(order);
    if (event->number > cut || (event->hook & BY_NO_WRITER && event->number > end) || waits_with_notes(order)) { add(next, order); return; }
    add(now, order);
}
// Goes by the next `most` events of a list.
static void gather(Telling *from, u64 most, u64 cut, u64 end, Queue *now, Queue *next) {
    u64 taken = 0;
    for (Block *block = atomic_load_explicit(&from->oldest, memory_order_acquire); taken < most; taken++) {
        if (block->seen == A_BLOCK) {
            Block *full = block;
            block = next_of(full);
            atomic_store_explicit(&from->oldest, block, memory_order_relaxed);
            let_go(full);
        }
        Order *order = &block->orders[block->seen++];
        order->of = block;
        take_or_leave(order, cut, end, now, next);
    }
    atomic_store_explicit(&from->taken, atomic_load_explicit(&from->taken, memory_order_relaxed) + taken, memory_order_release);
}
// A block of the reserve leaves its list by itself when another one follows it. The last one goes here once all that it held is staged, or the next refusal would find it taken.
static void give_reserve_back(void) {
    AcquireSRWLockExclusive(&told_lock);
    Block *block = for_all.newest;
    if (block && is_reserve(block) && block->held == A_BLOCK + 1 - used_of(block)) {
        for_all.newest = NULL;
        atomic_store_explicit(&for_all.oldest, NULL, memory_order_relaxed);
        release(block);
    }
    ReleaseSRWLockExclusive(&told_lock);
}
// One cut through the notes and all lists, before the first of them is looked at. Who isn't held goes on telling meanwhile, by a note, in his own list or in the one for all, and what he tells later must not be numbered first.
static u64 cut_at;
void core_events_cut(void) { cut_at = core_clock(); }
void core_events_number(void) {
    core_moment(NOTES_ARE_PLAYED);
    Queue now = {0}, next = {0};
    u64 end = end_of_hour();
    AcquireSRWLockExclusive(&told_lock);
    notes_were_played = cut_at != 0;
    u64 cut = cut_at ? cut_at : core_clock(), for_all_told = unnumbered(&for_all);
    cut_at = 0;
    for (Order *order = left_over.oldest, *behind; order; order = behind) { behind = order->behind; take_or_leave(order, cut, end, &now, &next); }
    left_over = (Queue){0};
    ReleaseSRWLockExclusive(&told_lock);
    give_half_away(&for_all);
    gather(&for_all, for_all_told, cut, end, &now, &next);
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        until_told(&t->telling);
        give_half_away(&t->telling);
        gather(&t->telling, unnumbered(&t->telling), cut, end, &now, &next);
    }
    AcquireSRWLockExclusive(&told_lock);
    left_over = next;
    ReleaseSRWLockExclusive(&told_lock);
    if (!now.count) return;
    put_in_order(&now);
    AcquireSRWLockExclusive(&lock);
    u64 number = next_number;
    int exhausted = now.count > UINT64_MAX - number;
    if (!exhausted) next_number += now.count;
    ReleaseSRWLockExclusive(&lock);
    if (exhausted) {
        drop_events(&now, now.count);
        core_stop(FAILED, "the events", "no event numbers remain");
        return;
    }
    for (const Order *order = now.oldest; order; order = order->behind) {
        Event *event = event_of(order);
        event->hook &= ~BY_NO_WRITER;
        event->number = number++;
    }
    AcquireSRWLockExclusive(&lock);
    put_behind(&numbered, &now);
    ReleaseSRWLockExclusive(&lock);
}
u64 core_events_take(Event *out, size_t room) {
    u64 taken = 0;
    AcquireSRWLockExclusive(&lock);
    for (const Order *order = numbered.oldest; order && taken < room; order = order->behind) out[taken++] = *event_of(order);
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
    // A look with nothing to read has no matching core_frame_settle to release this snapshot.
    missing.captured = hour || loaded ? missing.count : 0;
    hours.reading = hour;
    events_handed = 0;
    u32 late = hour ? hours.is_late : IN_TIME;
    if (again && late < LATE) late = LATE;
    *out = (Capture){hours.ended - hours.settled - hour, numbered.count, world, played, hour ? hours.number : NO_HOUR, placement, loaded, late};
    captures.begun += hour || loaded;
    capturing = world;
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
        events_handed = 0;
        breaks_in_a_row = 0;
        if (last) last->next = frame; else first = frame;
        last = frame;
    }
    has_read(told);
    captures.over++;
    ReleaseSRWLockExclusive(&lock);
    if (told) { give_reserve_back(); WakeConditionVariable(&arrived); return; }
    core_free(frame);
    if (!nothing) core_mark_everything();
}

u32 core_frame_is_staged(void) { return staged != NULL; }
void core_hour_is_broken(void) {
    AcquireSRWLockExclusive(&lock);
    drop_events(&numbered, events_handed);
    events_handed = 0;
    ReleaseSRWLockExclusive(&lock);
    give_reserve_back();
    core_mark_everything();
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
    core_side = SIDE_SPOOL;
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
    cut_at = 0;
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
    u64 waiting = all_unnumbered();
    AcquireSRWLockExclusive(&lock);
    u64 pending = (hours.open ? atomic_load(&core_hour_waits) + hours.reading + is_owed() : 0) + (hours.open || spool ? hours.queued : 0);
    *out = (Account){hours.ended, hours.written, hours.ended - hours.written - pending, numbered.count + waiting, next_number + waiting, played, hours.lost_to_load, worlds_unread, frames_written};
    ReleaseSRWLockExclusive(&lock);
}
