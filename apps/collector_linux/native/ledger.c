#include "linux.h"
#include "../../collector/native/ledger.h"

#include "../../collector/native/ledger.c"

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
    is_closing = has_gone_on = 0;
}
