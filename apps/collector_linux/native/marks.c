#include "linux.h"

#define core_marks_open core_marks_open_once
#define core_marks_close core_marks_close_for_good
#include "../../collector/native/marks.c"
#undef core_marks_open
#undef core_marks_close

u32 core_marks_open(u32 table, u64 rows) {
    Table *t = &tables[table];
    if (rows > t->rows) {
        _Atomic(u64) *words = core_zeroed((rows + 63) / 64 * sizeof *words);
        if (!words) return 0;
        t->words = words;
        atomic_thread_fence(memory_order_release);
        t->rows = (rows + 63) / 64 * 64;
    }
    for (u64 i = 0; i < t->rows / 64; i++) atomic_store(&t->words[i], 0);
    atomic_store(&t->everything, 1);
    return 1;
}
void core_marks_close(void) {}
void core_marks_anew(void) {
    for (u32 i = 0; i < MARKED_TABLES; i++) { atomic_store(&tables[i].everything, 1); atomic_store(&tables[i].blind, 0); }
}
