#include "linux.h"
#include "../../collector/native/notes.c"

void core_notes_hold(void) { AcquireSRWLockExclusive(&pausing); AcquireSRWLockExclusive(&voids_lock); AcquireSRWLockExclusive(&spare_lock); }
void core_notes_let_go(void) { ReleaseSRWLockExclusive(&spare_lock); ReleaseSRWLockExclusive(&voids_lock); ReleaseSRWLockExclusive(&pausing); }
static void free_chunks(Chunk *chunk) {
    for (Chunk *next; chunk; chunk = next) {
        next = chunk->next;
        VirtualFree((uint8_t *)chunk - CHUNK, 0, MEM_RELEASE);
    }
}
void core_notes_release_spare(void) {
    if (short_way) return;
    AcquireSRWLockExclusive(&spare_lock);
    Chunk *list = spare;
    spare = NULL;
    spare_count = 0;
    ReleaseSRWLockExclusive(&spare_lock);
    free_chunks(list);
}
void core_notes_release(void) {
    if (short_way) return;
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        Chunk *first = t->first;
        if (!first) continue;
        t->first = t->last = NULL;
        t->cursor = 0;
        free_chunks(first);
    }
    atomic_store(&more_chunks, 0);
    core_notes_release_spare();
}
void core_notes_anew(void) {
    core_notes_release();
    has_due = 0;
    AcquireSRWLockExclusive(&voids_lock);
    void_count = 0;
    ReleaseSRWLockExclusive(&voids_lock);
    for (u32 family = 0; family < FAMILIES; family++) atomic_store(&noted[family], 0);
    atomic_store(&written_short, 0);
    atomic_store(&written_long, 0);
    atomic_store(&faults, 0);
}
