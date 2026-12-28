#include "pages.h"
#include <stdatomic.h>
#include <stdint.h>

typedef struct Owner { uint64_t history, first; uint32_t country, fields; _Atomic(uint64_t) changed; } Owner;
typedef struct Cell { _Atomic(uint64_t) state; uint64_t began, values; int64_t balance, available; } Cell;
typedef struct Book { Owner *owners; Cell *cells; uint64_t count, bytes, world, made; } Book;
static Book book;
static _Atomic(uint64_t) moment = 1, lost;

enum { STORED, OVERLAPPED, REFUSED, UNKNOWN, STRANGE, RESULTS };
static _Atomic(uint64_t) results[RESULTS];
static const uint64_t CONTENDED = 1ull << 32, CERTIFIED = 1ull << 33, WRITERS = 0xffffffff, SECOND = 1ull << 63;

static void count(uint32_t result) { atomic_fetch_add_explicit(&results[result], 1, memory_order_relaxed); }
uint64_t balance_count(uint32_t result) { return result < RESULTS ? atomic_load_explicit(&results[result], memory_order_relaxed) : 0; }

static uint64_t next_moment(void) { return atomic_fetch_add(&moment, 1) + 1; }
static void raise(_Atomic(uint64_t) *at, uint64_t to) {
    uint64_t held = atomic_load(at);
    while (held < to && !atomic_compare_exchange_weak(at, &held, to)) {}
}

static Owner *owner_of(uint64_t history) {
    uint64_t low = 0, high = book.count;
    while (low < high) {
        uint64_t middle = low + (high - low) / 2;
        if (book.owners[middle].history == history) return &book.owners[middle];
        if (book.owners[middle].history < history) low = middle + 1; else high = middle;
    }
    return NULL;
}

void balance_close(void) {
    if (book.owners) pages_give(book.owners, book.bytes);
    book = (Book){0};
}

uint32_t balance_open(uint64_t world, const uint64_t *rows, size_t words) {
    uint64_t owners = words / 3, cells = 0;
    int same = book.world == world && book.count == owners;
    for (uint64_t i = 0; i < owners; i++) {
        const uint64_t *row = &rows[i * 3];
        if (i && row[0] <= row[-3]) return 0;
        same = same && book.owners[i].history == row[0] && book.owners[i].country == row[1] && book.owners[i].fields == row[2];
        cells += row[2];
    }
    if (same) return 1;
    Book next = {.count = owners, .world = world, .bytes = owners * sizeof(Owner) + cells * sizeof(Cell)};
    if (owners) {
        next.owners = pages_take(next.bytes);
        if (!next.owners) { balance_close(); return 0; }
        next.cells = (Cell *)(next.owners + owners);
    }
    cells = 0;
    for (uint64_t i = 0; i < owners; i++) {
        const uint64_t *row = &rows[i * 3];
        const Owner *old = book.world == world ? owner_of(row[0]) : NULL;
        Owner *made = &next.owners[i];
        made->history = row[0];
        made->first = cells;
        made->country = (uint32_t)row[1];
        made->fields = (uint32_t)row[2];
        cells += row[2];
        if (!old || old->country != made->country || old->fields != made->fields) continue;
        atomic_store(&made->changed, atomic_load(&old->changed));
        for (uint32_t field = 0; field < made->fields; field++) {
            const Cell *from = &book.cells[old->first + field];
            Cell *to = &next.cells[made->first + field];
            to->began = from->began; to->values = from->values; to->balance = from->balance; to->available = from->available;
            atomic_store_explicit(&to->state, atomic_load_explicit(&from->state, memory_order_relaxed), memory_order_relaxed);
        }
    }
    balance_close();
    next.made = next_moment();
    book = next;
    return 1;
}

void balance_changed(uint64_t history) {
    Owner *owner = owner_of(history);
    if (owner) raise(&owner->changed, next_moment());
}
void balance_lost(void) { raise(&lost, next_moment()); }

uint64_t balance_begin(uint64_t history, uint32_t archetype, uint64_t values) {
    const Owner *owner = owner_of(history);
    if (!owner || archetype >= owner->fields) { if (book.count) count(STRANGE); return 0; }
    uint64_t at = owner->first + archetype;
    Cell *cell = &book.cells[at];
    if (atomic_fetch_add(&cell->state, 1) & WRITERS) {
        atomic_fetch_or(&cell->state, CONTENDED);
        return SECOND | (at + 1);
    }
    cell->values = values;
    cell->began = atomic_load(&moment);
    return at + 1;
}

void balance_end(uint64_t ticket, uint32_t is_good, uint64_t values, int64_t balance, int64_t available) {
    if (!ticket) return;
    Cell *cell = &book.cells[(ticket & ~SECOND) - 1];
    uint64_t state = atomic_load(&cell->state);
    int overlapped = (ticket & SECOND) || (state & (WRITERS | CONTENDED)) != 1;
    if (!overlapped && is_good && cell->values == values) {
        cell->balance = balance;
        cell->available = available;
        if (atomic_compare_exchange_strong(&cell->state, &state, CERTIFIED)) { count(STORED); return; }
        overlapped = 1;
    }
    state = atomic_load(&cell->state);
    while (!atomic_compare_exchange_weak(&cell->state, &state, (state & WRITERS) == 1 ? 0 : (state - 1) & ~CERTIFIED)) {}
    count(overlapped ? OVERLAPPED : REFUSED);
}
void balance_unknown(void) { count(UNKNOWN); }

uint32_t balance_available(uint64_t history, uint32_t country, uint32_t archetype, uint64_t values, int64_t balance, int64_t *available) {
    static const Owner *last;
    static uint64_t last_history, last_moment;
    if (history != last_history || last_moment != book.made) { last = owner_of(history); last_history = history; last_moment = book.made; }
    const Owner *owner = last;
    if (!owner || owner->country != country || archetype >= owner->fields) return 0;
    const Cell *cell = &book.cells[owner->first + archetype];
    if (atomic_load(&cell->state) != CERTIFIED || cell->values != values || cell->balance != balance) return 0;
    if (atomic_load(&owner->changed) > cell->began || atomic_load(&lost) > cell->began) return 0;
    *available = cell->available;
    return 1;
}
