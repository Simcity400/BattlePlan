#include "pages.h"
#include <stdatomic.h>
#include <stdint.h>

enum { WATCHES = 512, GROUP = 64, LEAST = 256, FORGOTTEN_AFTER = 48 };

typedef struct Watch {
    uint64_t *keys;
    _Atomic(uint32_t) *touched, *newest;
    uint32_t *asked;
    uint64_t places, used;
    _Atomic(uint32_t) all, beyond;
    uint32_t by_key;
} Watch;
static Watch watches[WATCHES];
static _Atomic(uint32_t) coming = 1;

static uint64_t find(const Watch *w, uint64_t key) {
    uint64_t at = (key * 0x9e3779b97f4a7c15u) >> 32 & (w->places - 1);
    while (w->keys[at] && w->keys[at] != key) at = (at + 1) & (w->places - 1);
    return at;
}

static size_t size_of(uint64_t places, uint32_t by_key) {
    size_t each = sizeof(uint32_t) + (by_key ? sizeof(uint64_t) + sizeof(uint32_t) : 0);
    return places * each + places / GROUP * sizeof(uint32_t);
}
static int make(Watch *w, uint64_t places, uint32_t by_key) {
    uint8_t *at = pages_take(size_of(places, by_key));
    if (!at) return 0;
    *w = (Watch){.places = places, .by_key = by_key};
    if (by_key) {
        w->keys = (uint64_t *)at;
        at += places * sizeof *w->keys;
        w->asked = (uint32_t *)at;
        at += places * sizeof *w->asked;
    }
    w->touched = (_Atomic(uint32_t) *)at;
    w->newest = w->touched + places;
    return 1;
}
static void drop(Watch *w) { pages_give(w->by_key ? (void *)w->keys : (void *)w->touched, size_of(w->places, w->by_key)); }
static void stamp(Watch *w, uint64_t at, uint32_t when) {
    atomic_store_explicit(&w->touched[at], when, memory_order_relaxed);
    if (atomic_load_explicit(&w->newest[at / GROUP], memory_order_relaxed) < when) atomic_store_explicit(&w->newest[at / GROUP], when, memory_order_relaxed);
}

static int make_room(Watch *w, uint64_t wanted) {
    uint32_t now = atomic_load(&coming) - 1;
    uint64_t places = w->places, kept = 0;
    Watch next;
    if (w->by_key) {
        for (uint64_t at = 0; at < w->places; at++) kept += w->keys[at] && w->asked[at] + FORGOTTEN_AFTER >= now;
        while (kept * 4 > places) places *= 2;
    } else {
        while (places < wanted) places *= 2;
    }
    if (!make(&next, places, w->by_key)) return 0;
    atomic_store(&next.all, atomic_load(&w->all));
    atomic_store(&next.beyond, atomic_load(&w->beyond));
    for (uint64_t at = 0; at < w->places; at++) {
        uint32_t when = atomic_load_explicit(&w->touched[at], memory_order_relaxed);
        uint64_t to = at;
        if (w->by_key) {
            if (!w->keys[at] || w->asked[at] + FORGOTTEN_AFTER < now) continue;
            to = find(&next, w->keys[at]);
            next.keys[to] = w->keys[at];
            next.asked[to] = w->asked[at];
            next.used++;
        }
        if (when) stamp(&next, to, when);
    }
    if (!w->by_key && atomic_load(&w->beyond))
        for (uint64_t at = w->places; at < places; at++) stamp(&next, at, atomic_load(&w->beyond));
    drop(w);
    *w = next;
    return 1;
}

uint32_t watch_open(uint32_t table, uint64_t room, uint32_t by_key) {
    uint64_t places = LEAST;
    if (table >= WATCHES || watches[table].places || room > UINT32_MAX) return 0;
    while (places < (by_key ? room * 2 : room)) places *= 2;
    Watch made;
    if (!make(&made, places, by_key)) return 0;
    atomic_store(&made.all, atomic_load(&coming));
    watches[table] = made;
    return 1;
}
void watch_close(uint32_t table) {
    if (watches[table].places) drop(&watches[table]);
    watches[table] = (Watch){0};
}

void watch_touch(uint32_t table, uint64_t key) {
    Watch *w = &watches[table];
    uint32_t when = atomic_load_explicit(&coming, memory_order_relaxed);
    if (!w->places) return;
    if (w->by_key) {
        if (!key) return;
        key = find(w, key);
        if (!w->keys[key]) return;
    } else if (key >= w->places) {
        atomic_store_explicit(&w->beyond, when, memory_order_relaxed);
        return;
    }
    stamp(w, key, when);
}

uint32_t watch_look(void) { return atomic_fetch_add(&coming, 1); }
void watch_touch_all(uint32_t table) { atomic_store_explicit(&watches[table].all, atomic_load_explicit(&coming, memory_order_relaxed), memory_order_relaxed); }
uint32_t watch_is_open(uint32_t table) { return table < WATCHES && watches[table].places != 0; }
uint32_t watch_vouches(uint32_t table, uint32_t since) { return watches[table].places && atomic_load(&watches[table].all) <= since && atomic_load(&watches[table].beyond) <= since; }

uint32_t watch_same(uint32_t table, uint64_t key, uint32_t *place, uint32_t since) {
    Watch *w = &watches[table];
    uint32_t now = atomic_load_explicit(&coming, memory_order_relaxed) - 1;
    uint64_t at = key;
    if (!w->places) return 0;
    if (w->by_key) {
        if (!key) return 0;
        at = *place;
        if (at >= w->places || w->keys[at] != key) at = find(w, key);
        if (!w->keys[at]) {
            if ((w->used + 1) * 2 > w->places) {
                if (!make_room(w, 0)) return 0;
                at = find(w, key);
            }
            w->keys[at] = key;
            w->used++;
            stamp(w, at, now);
        }
        w->asked[at] = now;
        *place = (uint32_t)at;
    } else if (at >= w->places && (at > UINT32_MAX || !make_room(w, at + 1))) {
        return 0;
    }
    return atomic_load_explicit(&w->all, memory_order_relaxed) <= since && atomic_load_explicit(&w->touched[at], memory_order_relaxed) <= since;
}

uint64_t watch_touched(uint32_t table, uint32_t since, uint64_t *from, uint64_t *out, size_t room) {
    const Watch *w = &watches[table];
    uint64_t found = 0, at = *from;
    while (at < w->places && found < room) {
        if (at % GROUP == 0 && atomic_load_explicit(&w->newest[at / GROUP], memory_order_relaxed) <= since) { at += GROUP; continue; }
        if (atomic_load_explicit(&w->touched[at], memory_order_relaxed) > since) out[found++] = w->by_key ? w->keys[at] : at;
        at++;
    }
    *from = at;
    return found;
}
