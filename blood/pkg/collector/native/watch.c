#include "pages.h"
#include <emmintrin.h>
#include <stdatomic.h>
#include <stdint.h>
#include <string.h>
#ifdef _MSC_VER
#include <intrin.h>
#endif

enum { WATCHES = 512, GROUP = 64, LEAST = 256, KEPT_FOR = 96 };

typedef struct Entry { _Atomic(uint64_t) name; _Atomic(uint32_t) touched, spare; } Entry;
typedef struct Watch {
    Entry *entries;
    _Atomic(uint32_t) *newest;
    _Atomic(uint8_t) *traces;
    uint64_t places;
    _Atomic(uint32_t) all, unlisted;
    _Atomic(uint64_t) used;
} Watch;
static Watch watches[WATCHES];
static uint32_t opened;
static _Atomic(uint32_t) coming = 1;

#define GET(from) atomic_load_explicit(&(from), memory_order_relaxed)
#define PUT(to, value) atomic_store_explicit(&(to), (value), memory_order_relaxed)
#define ADD(to, value) atomic_fetch_add_explicit(&(to), (value), memory_order_relaxed)

static uint64_t most_in(uint64_t places) { return places / 4 * 3; }
static size_t size_of(uint64_t places) { return places * (sizeof(Entry) + 1) + places / GROUP * sizeof(uint32_t); }
static int make(Watch *w, uint64_t places) {
    uint8_t *at = pages_take(size_of(places));
    if (!at) return 0;
    memset(w, 0, sizeof *w);
    w->entries = (Entry *)at;
    w->traces = (_Atomic(uint8_t) *)(at + places * sizeof(Entry));
    w->newest = (_Atomic(uint32_t) *)(w->traces + places);
    w->places = places;
    return 1;
}
static void drop(Watch *w) { pages_give(w->entries, size_of(w->places)); }

static uint64_t first_place(const Watch *w, uint64_t name) { return (((name >> 2) * 0x9e3779b97f4a7c15u) >> 32 ^ (name & 3)) & (w->places - 1); }
static const Entry *find(const Watch *w, uint64_t name) {
    uint64_t at = first_place(w, name), there;
    while ((there = GET(w->entries[at].name)) && there != name) at = (at + 1) & (w->places - 1);
    return &w->entries[at];
}
static int find_or_add(Watch *w, uint64_t name, uint64_t *place) {
    for (uint64_t at = first_place(w, name);; at = (at + 1) & (w->places - 1)) {
        uint64_t there = GET(w->entries[at].name);
        *place = at;
        if (there == name) return 1;
        if (there) continue;
        if (ADD(w->used, 1) < most_in(w->places) && atomic_compare_exchange_strong_explicit(&w->entries[at].name, &there, name, memory_order_relaxed, memory_order_relaxed)) return 1;
        atomic_fetch_sub_explicit(&w->used, 1, memory_order_relaxed);
        if (there == name) return 1;
        if (!there) return 0;
    }
}
static void stamp(Watch *w, uint64_t at, uint32_t when) {
    PUT(w->entries[at].touched, when);
    PUT(w->traces[at], (uint8_t)when);
    if (GET(w->newest[at / GROUP]) < when) PUT(w->newest[at / GROUP], when);
}

static void make_room(Watch *w, uint32_t now) {
    uint64_t used = GET(w->used), places = w->places, kept = 0, to;
    uint32_t forgotten = GET(w->unlisted);
    Watch next;
    if (used * 2 <= places) return;
    if (used >= most_in(places)) places *= 2;
    for (uint64_t at = 0; at < w->places; at++) kept += GET(w->entries[at].name) && GET(w->entries[at].touched) + KEPT_FOR >= now;
    while (kept * 4 > places) places *= 2;
    if (!make(&next, places)) return;
    for (uint64_t at = 0; at < w->places; at++) {
        uint64_t name = GET(w->entries[at].name);
        uint32_t when = GET(w->entries[at].touched);
        if (!name) continue;
        if (when + KEPT_FOR >= now && find_or_add(&next, name, &to)) stamp(&next, to, when);
        else if (forgotten < when) forgotten = when;
    }
    PUT(next.all, GET(w->all));
    PUT(next.unlisted, forgotten);
    drop(w);
    *w = next;
}

uint32_t watch_open(uint32_t table, uint64_t room) {
    uint64_t places = LEAST;
    Watch made;
    if (table >= WATCHES || watches[table].places || room > UINT32_MAX) return 0;
    while (places < room * 2) places *= 2;
    if (!make(&made, places)) return 0;
    PUT(made.all, GET(coming));
    watches[table] = made;
    if (opened <= table) opened = table + 1;
    return 1;
}
void watch_close(uint32_t table) {
    if (watches[table].places) drop(&watches[table]);
    memset(&watches[table], 0, sizeof(Watch));
}
uint32_t watch_is_open(uint32_t table) { return table < WATCHES && watches[table].places != 0; }
uint64_t watch_places(uint32_t table) { return watches[table].places; }

void watch_touch_all(uint32_t table) { PUT(watches[table].all, GET(coming)); }
void watch_touch(uint32_t table, uint64_t key) {
    Watch *w = &watches[table];
    uint32_t when = GET(coming);
    uint64_t at;
    if (!w->places) return;
    if (key == UINT64_MAX) PUT(w->all, when);
    else if (!find_or_add(w, key + 1, &at)) PUT(w->unlisted, when);
    else if (GET(w->entries[at].touched) != when) stamp(w, at, when);
}

uint32_t watch_look(void) {
    uint32_t now = GET(coming);
    for (uint32_t table = 0; table < opened; table++)
        if (watches[table].places) make_room(&watches[table], now);
    return atomic_fetch_add(&coming, 1);
}
uint32_t watch_same(uint32_t table, uint64_t key, uint32_t since) {
    const Watch *w = &watches[table];
    if (!w->places || key == UINT64_MAX || GET(w->all) > since) return 0;
    const Entry *entry = find(w, key + 1);
    return (GET(entry->name) ? GET(entry->touched) : GET(w->unlisted)) <= since;
}
uint32_t watch_vouches(uint32_t table, uint32_t since) {
    const Watch *w = &watches[table];
    return w->places && GET(w->all) <= since && GET(w->unlisted) <= since;
}

static uint64_t touched_at(const Watch *w, uint64_t group, uint8_t when) {
    const __m128i *traces = (const __m128i *)(w->traces + group);
    uint64_t found = 0;
    for (int i = 0; i < 4; i++) found |= (uint64_t)(uint32_t)_mm_movemask_epi8(_mm_cmpeq_epi8(_mm_loadu_si128(traces + i), _mm_set1_epi8((char)when))) << i * 16;
    return found;
}
uint64_t watch_touched(uint32_t table, uint32_t since, uint64_t *from, uint64_t *out, size_t room) {
    const Watch *w = &watches[table];
    uint64_t found = 0, at = *from;
    int is_last = since + 2 == GET(coming);
    for (; at < w->places && found + GROUP <= room; at += GROUP) {
        uint32_t newest = GET(w->newest[at / GROUP]);
        if (newest <= since) continue;
        for (uint64_t some = is_last && newest == since + 1 ? touched_at(w, at, (uint8_t)newest) : ~0ull; some; some &= some - 1) {
            unsigned long bit;
#ifdef _MSC_VER
            _BitScanForward64(&bit, some);
#else
            bit = (unsigned long)__builtin_ctzll(some);
#endif
            const Entry *entry = &w->entries[at + bit];
            out[found] = GET(entry->name) - 1;
            found += GET(entry->touched) > since;
        }
    }
    *from = at;
    return found;
}
