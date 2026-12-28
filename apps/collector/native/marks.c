#include "core.h"

typedef struct Table { _Atomic(u64) *words; u64 rows; _Atomic(u32) everything, blind; } Table;
static Table tables[MARKED_TABLES + 1];

u32 core_marks_open(u32 table, u64 rows) {
    Table *t = &tables[table];
    t->words = core_zeroed((rows + 63) / 64 * sizeof *t->words);
    t->rows = t->words ? rows : 0;
    atomic_store(&t->everything, 1);
    return t->words != NULL;
}
void core_marks_blind(u32 table) { atomic_store(&tables[table].blind, 1); }
void core_marks_close(void) {
    for (u32 i = 0; i < MARKED_TABLES; i++) { core_free((void *)tables[i].words); tables[i].words = NULL; tables[i].rows = 0; }
}

void core_mark(u32 table, i64 row) {
    Table *t = &tables[table];
    if (row < 0 || (u64)row >= t->rows) { atomic_store(&t->everything, 1); return; }
    _Atomic(u64) *word = &t->words[row / 64];
    u64 bit = 1ull << (row % 64);
    if (!(atomic_load_explicit(word, memory_order_relaxed) & bit)) atomic_fetch_or(word, bit);
}
void core_mark_everything(void) { for (u32 i = 0; i < MARKED_TABLES; i++) atomic_store(&tables[i].everything, 1); }

u32 core_marks_take(u32 table, u64 *out, size_t words) {
    Table *t = &tables[table];
    core_moves();
    u32 everything = atomic_exchange(&t->everything, 0) | atomic_load(&t->blind);
    for (u64 i = 0; i < (t->rows + 63) / 64; i++) {
        u64 marks = atomic_exchange(&t->words[i], 0);
        if (i < words) out[i] = marks; else everything |= marks != 0;
    }
    return !everything;
}
