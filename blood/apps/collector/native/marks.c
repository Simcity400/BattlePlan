/* Which rows of a table may have changed since a capture last read them. A mark is set before and again after
 * the game's function. What has no mark kept its value: that is the certificate a reader relies on when it
 * carries an old value on. Whatever C can't vouch for (a trap, an exception, a call nobody watched, another
 * world, a row that no callback named or that lies beyond the table) marks every row, so the reader reads again. */
#include "core.h"

typedef struct Table { _Atomic(u64) *words; u64 rows; _Atomic(u32) everything, blind; } Table;
static Table tables[MARKED_TABLES + 1];

/* Attach, before the hooks stand. */
u32 core_marks_open(u32 table, u64 rows) {
    Table *t = &tables[table];
    t->words = core_zeroed((rows + 63) / 64 * sizeof *t->words);
    t->rows = t->words ? rows : 0;
    atomic_store(&t->everything, 1);
    return t->words != NULL;
}
/* Its hooks are not there, so every capture reads the whole table. */
void core_marks_blind(u32 table) { atomic_store(&tables[table].blind, 1); }
/* Detach, when nobody can be in a hook any more. */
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

/* For a capture, behind the closed gate. Moves the marks to `out`. Answers 0 when every row must be read. */
u32 core_marks_take(u32 table, u64 *out, size_t words) {
    Table *t = &tables[table];
    u32 everything = atomic_exchange(&t->everything, 0) | atomic_load(&t->blind);
    for (u64 i = 0; i < (t->rows + 63) / 64; i++) {
        u64 marks = atomic_exchange(&t->words[i], 0);
        if (i < words) out[i] = marks; else everything |= marks != 0;
    }
    return !everything;
}
