#include "linux.h"
#include "../../collector/native/ledger.h"

#define core_hour_begins core_hour_is_counted
#include "../../collector/native/ledger.c"
#undef core_hour_begins

static _Atomic(u32) is_closing;
u32 core_hour_begins(void) { return atomic_load(&is_closing) ? 0 : core_hour_is_counted(); }
void core_hours_close(void) { atomic_store(&is_closing, 1); }

void core_ledger_holds(void) { AcquireSRWLockExclusive(&told_lock); AcquireSRWLockExclusive(&lock); AcquireSRWLockExclusive(&words_lock); }
void core_ledger_lets_go(void) { ReleaseSRWLockExclusive(&words_lock); ReleaseSRWLockExclusive(&lock); ReleaseSRWLockExclusive(&told_lock); }
static void forget_told(Telling *own) {
    Block *lists[] = {own->oldest, own->spare};
    *own = (Telling){0};
    for (u32 i = 0; i < ARRAYSIZE(lists); i++) while (lists[i]) { Block *block = lists[i]; lists[i] = block->next; release(block); }
}
void core_ledger_anew(void) {
    AcquireSRWLockExclusive(&told_lock);
    drop_events(&left_over, left_over.count);
    ReleaseSRWLockExclusive(&told_lock);
    AcquireSRWLockExclusive(&lock);
    drop_events(&numbered, numbered.count);
    ReleaseSRWLockExclusive(&lock);
    // Whoever told here before may be gone in the middle of it. The blocks go only now, for what was numbered lay in them.
    AcquireSRWLockExclusive(&told_lock);
    forget_told(&for_all);
    ReleaseSRWLockExclusive(&told_lock);
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) forget_told(&t->telling);
    AcquireSRWLockExclusive(&lock);
    while (first) { Frame *frame = first; first = frame->next; core_free(frame); }
    last = NULL;
    core_free(staged);
    staged = NULL;
    hours.ended = hours.running = hours.taken = hours.reading = hours.queued = hours.settled = hours.written = hours.lost_to_load = hours.over_at = 0;
    hours.number = NO_HOUR;
    hours.world = 0;
    missing.count = missing.captured = 0;
    hours.ended_by = NULL;
    hours.is_late = 0;
    world = played = 1;
    captured_world = captured_played = refused_world = worlds_unread = capturing = 0;
    atomic_store(&lapses, 0);
    atomic_store(&read_world, 0);
    events_handed = next_number = hours_in_hand = frames_written = 0;
    finishing = frame_in_hand = asks_for_a_turn = 0;
    captures = (Captures){0};
    take_hour();
    ReleaseSRWLockExclusive(&lock);
    atomic_store(&core_world_waits, 0);
    AcquireSRWLockExclusive(&words_lock);
    *words = 0;
    breaks_in_a_row = 0;
    atomic_store(&breaks, 0);
    atomic_store(&is_breaking, 0);
    ReleaseSRWLockExclusive(&words_lock);
    atomic_store(&core_stopped, RUNNING);
    atomic_store(&is_closing, 0);
}
