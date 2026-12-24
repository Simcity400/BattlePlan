#include "pages.h"
#include <stdatomic.h>
#include <stdint.h>

enum { WATCHES = 512, GROUP = 64, LEAST = 256, KEPT_FOR = 96 };

typedef struct Watch {
    _Atomic(uint64_t) *keys;
    _Atomic(uint32_t) *touched, *newest;
    uint64_t places;
    _Atomic(uint64_t) used;
    _Atomic(uint32_t) all, unlisted;
} Watch;
static Watch watches[WATCHES];
static _Atomic(uint32_t) coming = 1;

#define GET(from) atomic_load_explicit(&(from), memory_order_relaxed)
#define PUT(to, value) atomic_store_explicit(&(to), (value), memory_order_relaxed)

static size_t size_of(uint64_t places) { return places * (sizeof(uint64_t) + sizeof(uint32_t)) + places / GROUP * sizeof(uint32_t); }
static int make(Watch *w, uint64_t places) {
    uint8_t *at = pages_take(size_of(places));
    if (!at) return 0;
    *w = (Watch){.keys = (_Atomic(uint64_t) *)at, .places = places};
    w->touched = (_Atomic(uint32_t) *)(at + places * sizeof *w->keys);
    w->newest = w->touched + places;
    return 1;
}
static void drop(Watch *w) { pages_give((void *)w->keys, size_of(w->places)); }

static uint64_t first_place(const Watch *w, uint64_t name) { return (name * 0x9e3779b97f4a7c15u) >> 32 & (w->places - 1); }
static uint64_t find(const Watch *w, uint64_t name) {
    uint64_t at = first_place(w, name), there;
    while ((there = GET(w->keys[at])) && there != name) at = (at + 1) & (w->places - 1);
    return at;
}
static uint64_t most_in(uint64_t places) { return places / 4 * 3; }
static int find_or_add(Watch *w, uint64_t name, uint64_t *place) {
    for (uint64_t at = first_place(w, name);; at = (at + 1) & (w->places - 1)) {
        uint64_t there = GET(w->keys[at]);
        *place = at;
        if (there == name) return 1;
        if (there) continue;
        if (atomic_fetch_add_explicit(&w->used, 1, memory_order_relaxed) < most_in(w->places) && atomic_compare_exchange_strong_explicit(&w->keys[at], &there, name, memory_order_relaxed, memory_order_relaxed)) return 1;
        atomic_fetch_sub_explicit(&w->used, 1, memory_order_relaxed);
        if (there == name) return 1;
        if (!there) return 0;
    }
}
static void stamp(Watch *w, uint64_t at, uint32_t when) {
    PUT(w->touched[at], when);
    if (GET(w->newest[at / GROUP]) < when) PUT(w->newest[at / GROUP], when);
}

static void make_room(Watch *w, uint32_t now) {
    uint64_t used = GET(w->used), places = w->places, kept = 0, to;
    uint32_t forgotten = GET(w->unlisted);
    Watch next;
    if (used * 2 <= places) return;
    if (used >= most_in(places)) places *= 2;
    for (uint64_t at = 0; at < w->places; at++) kept += GET(w->keys[at]) && GET(w->touched[at]) + KEPT_FOR >= now;
    while (kept * 4 > places) places *= 2;
    if (!make(&next, places)) return;
    for (uint64_t at = 0; at < w->places; at++) {
        uint64_t name = GET(w->keys[at]);
        uint32_t when = GET(w->touched[at]);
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
    return 1;
}
void watch_close(uint32_t table) {
    if (watches[table].places) drop(&watches[table]);
    watches[table] = (Watch){0};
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
    else if (find_or_add(w, key + 1, &at)) stamp(w, at, when);
    else PUT(w->unlisted, when);
}

uint32_t watch_look(void) {
    uint32_t now = GET(coming);
    for (uint32_t table = 0; table < WATCHES; table++)
        if (watches[table].places) make_room(&watches[table], now);
    return atomic_fetch_add(&coming, 1);
}
uint32_t watch_same(uint32_t table, uint64_t key, uint32_t since) {
    const Watch *w = &watches[table];
    if (!w->places || key == UINT64_MAX || GET(w->all) > since) return 0;
    uint64_t at = find(w, key + 1);
    return (GET(w->keys[at]) ? GET(w->touched[at]) : GET(w->unlisted)) <= since;
}
uint32_t watch_vouches(uint32_t table, uint32_t since) {
    const Watch *w = &watches[table];
    return w->places && GET(w->all) <= since && GET(w->unlisted) <= since;
}
uint64_t watch_touched(uint32_t table, uint32_t since, uint64_t *from, uint64_t *out, size_t room) {
    const Watch *w = &watches[table];
    uint64_t found = 0, at = *from;
    while (at < w->places && found < room) {
        if (at % GROUP == 0 && GET(w->newest[at / GROUP]) <= since) { at += GROUP; continue; }
        if (GET(w->touched[at]) > since) out[found++] = GET(w->keys[at]) - 1;
        at++;
    }
    *from = at;
    return found;
}
