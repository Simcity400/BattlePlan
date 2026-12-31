#include "sync.h"
#include "pages.h"
#include "list.h"
#include <cpuid.h>
#include <immintrin.h>
#include <stdatomic.h>
#include <string.h>
#ifdef LIST_TIMED
#include <stdio.h>
#endif

enum { LINE = 64, MOST = 512, FULL = 384, LEAST = 96, OF_A_JOB = 1024, AHEAD = 48, OF_A_BLOCK = 64 };
enum { SAME = 1, COPIED, LOOKED };
enum { NOTHING_THERE = 2, LASTING = 4 };
enum { FREE, USED, DEAD, STATE = 3, IN_TURNS = 4 };
enum { LEADS = 1, REMOVES = 2, REMOVES_ALL = 4, FILLS = 8 };
enum { SHELF = 41, MOST_BLOCKS = 1 << 16, BATCH = 1 << 17 };
enum { ROOMS = 19, KB = 1024, KINDS = 96, SLAB = 1 << 20 };
#define NONE UINT32_MAX
#define UPDATED UINT32_MAX
#define LEADING 0x80000000u
#define USER_END (1ull << 47)
#define EACH_BYTE 0x0101010101010101ull
#ifdef _WIN32
#if defined(__GNUC__)
#define ALONE static __attribute__((noinline))
#else
#define ALONE static __declspec(noinline)
#endif
#else
#define ALONE static __attribute__((noinline))
#endif

typedef struct Room { char *at; uint64_t used, has; } Room;
typedef struct Held { struct Held *next; uint64_t size; uint32_t born, retired; uint8_t pool; } Held;
typedef struct __attribute__((packed)) Part { uint64_t looks; uint32_t whose; } Part;
typedef struct Cold {
    Held held;
    uint32_t parts;
    uint32_t *first;
    Part *part;
} Cold;
typedef struct Chunk {
    Held held;
    Cold *cold;
    uint64_t base;
    uint32_t lines, filled, words, hot_bytes;
    uint32_t *place;
    uint8_t *mask;
    uint64_t *kept;
} Chunk;
typedef struct Slot { uint64_t first; Chunk *chunk; } Slot;
typedef struct Table { Held held; uint64_t lines; uint32_t count; Slot slot[]; } Table;
enum { FOUND_INLINE = 16 };
typedef struct Found { const Chunk *chunk; uint32_t line, kept, is_gone; uint8_t bytes[LINE]; } Found;
typedef struct Turn { _Alignas(LINE) _Atomic(uint32_t) done; uint32_t from, to, found_count, has_overflow; Found found[FOUND_INLINE]; uint64_t differs[OF_A_JOB / 64]; } Turn;
enum { NOBODY, A_HELPER, THE_READER };
typedef struct State {
    struct State *older;
    const List *of;
    const Table *table;
    Room turns;
    uint32_t number;
    _Atomic(uint32_t) inside;
    _Alignas(LINE) _Atomic(uint32_t) next;
} State;
typedef struct Diff { Chunk *chunk; uint64_t key; uint32_t line, kept, is_gone, is_filled; uint8_t bytes[LINE]; } Diff;
typedef struct Pair { uint32_t diff, next; uint64_t changed; } Pair;
typedef struct Change { uint64_t key, looks; const uint8_t *bytes; uint32_t piece, kind; } Change;
typedef struct Mine { uint64_t key, looks[2], leads[2]; uint8_t bytes[2][LINE]; uint32_t is_other; } Mine;
typedef struct Pool {
    Held *spare[KINDS + 1];
    char *slabs, *slab;
    uint64_t slab_left, slab_count, used;
} Pool;
struct List {
    List *older;
    Table *table;
    State *own;
    Room base, seen, chain, blocks, touched, diffs, pairs, changes, sorted, keys, mine, slots, parts, parts_with, parts_without, fresh, going, doubts, doubted_at;
    Held *limbo;
    Pool pools[2];
    uint64_t compared, differed, bytes, lines;
    uint32_t number, has_dead, is_open, is_unsettled, has_failed;
    uint32_t gone, entries, made, doubted;
};

static List *lists;
static State *states;
static _Atomic(State *) open_state;
static _Atomic(uint64_t) helped, done_jobs;
static void (*calls_helpers)(void);
int list_widest = -1;
#ifdef REHEARSAL
void core_compares(void), core_helps(void);
#else
static void core_compares(void) {}
static void core_helps(void) {}
#endif

static void *room_for(Room *room, uint64_t count, size_t size) {
    uint64_t needs = (room->used + count) * size, has = room->has ? room->has : 65536;
    while (has < needs) has *= 2;
    if (has == room->has) return room->at + room->used * size;
    char *grown = pages_take(has);
    if (!grown) return NULL;
    if (room->at) { memcpy(grown, room->at, room->used * size); pages_give(room->at, room->has); }
    room->at = grown;
    room->has = has;
    return room->at + room->used * size;
}
static void *more(Room *room, uint64_t count, size_t size) {
    void *at = room_for(room, count, size);
    if (at) room->used += count;
    return at;
}
static void *anew(Room *room, uint64_t count, size_t size) { room->used = 0; return more(room, count, size); }
static void give(Room *room) { if (room->at) pages_give(room->at, room->has); *room = (Room){0}; }
#define AT(room, type) ((type *)(room).at)
static void fetches(const void *from, uint64_t length) { for (uint64_t at = 0; at < length; at += LINE) __builtin_prefetch((const char *)from + at); }

static void *take_from(List *l, uint8_t which, uint64_t size) {
    Pool *p = &l->pools[which];
    uint64_t kb = (size + KB - 1) / KB;
    Held *held;
    if (kb > KINDS) {
        held = pages_take(kb * KB);
        if (held) l->bytes += kb * KB;
    } else if ((held = p->spare[kb])) p->spare[kb] = held->next;
    else {
        if (p->slab_left < kb * KB) {
            for (uint64_t left = p->slab_left / KB; left;) {
                uint64_t some = left < KINDS ? left : KINDS;
                Held *rest = (Held *)p->slab;
                rest->next = p->spare[some];
                p->spare[some] = rest;
                p->slab += some * KB;
                left -= some;
            }
            char *slab = pages_take(SLAB);
            p->slab_left = 0;
            if (!slab) return NULL;
            *(char **)slab = p->slabs;
            p->slabs = slab;
            p->slab = slab + KB;
            p->slab_left = SLAB - KB;
            p->slab_count++;
        }
        held = (Held *)p->slab;
        p->slab += kb * KB;
        p->slab_left -= kb * KB;
    }
    if (held && kb <= KINDS) p->used += kb * KB;
    if (held) *held = (Held){.size = kb * KB, .born = l->number + 1, .pool = which};
    return held;
}
static void put_back(List *l, Held *held) {
    if (held->size > KINDS * KB) { l->bytes -= held->size; pages_give(held, held->size); return; }
    Pool *p = &l->pools[held->pool];
    p->used -= held->size;
    held->next = p->spare[held->size / KB];
    p->spare[held->size / KB] = held;
}
static void retire(List *l, Held *held) {
    if (!held) return;
    held->retired = l->number;
    held->next = l->limbo;
    l->limbo = held;
}
static void retire_chunk(List *l, Chunk *c) {
    if (!c) return;
    if (c->cold) retire(l, &c->cold->held);
    retire(l, &c->held);
}
static int is_seen(const List *l, const Held *held) {
    for (const State *s = states; s; s = s->older) if (s->of == l && atomic_load(&s->inside) && held->born <= s->number && s->number <= held->retired) return 1;
    return 0;
}
static void clear_limbo(List *l) {
    Held *all = l->limbo;
    l->limbo = NULL;
    for (Held *next; all; all = next) {
        next = all->next;
        if (!is_seen(l, all)) { put_back(l, all); continue; }
        all->next = l->limbo;
        l->limbo = all;
    }
}

static uint64_t shelf_of(const List *l, uint32_t piece) { return AT(l->blocks, uint8_t)[piece / OF_A_BLOCK] & IN_TURNS ? (uint64_t)(piece + 1) << SHELF : 0; }
static uint64_t eight(const uint8_t *line, uint32_t w) { uint64_t word = 0; if (line) memcpy(&word, line + w * 8, 8); return word; }
static void doubts_place(List *l, uint32_t piece, uint64_t address, uint64_t found, uint64_t read, uint32_t why) {
    ListDoubt *doubt = more(&l->doubted_at, 1, sizeof *doubt);
    if (doubt) *doubt = (ListDoubt){address, found, read, piece, why};
}
static void doubts(List *l, uint32_t piece) { l->doubted++; AT(l->doubts, uint32_t)[piece / OF_A_BLOCK]++; }
static int is_dead(const List *l, uint32_t piece) { return (AT(l->blocks, uint8_t)[piece / OF_A_BLOCK] & STATE) == DEAD; }
static int has_living(const List *l) {
    for (uint64_t b = 0; b < l->blocks.used; b++) if ((AT(l->blocks, uint8_t)[b] & STATE) == USED) return 1;
    return 0;
}
static inline const uint8_t *chunk_base(const Chunk *c) { return (const uint8_t *)(uintptr_t)((c->base & ((1ull << SHELF) - 1)) * LINE); }
static inline const uint8_t *address_of(const Chunk *c, uint32_t line) { return chunk_base(c) + (uint64_t)c->place[line] * LINE; }
static uint32_t count_words(uint32_t mask) { return (uint32_t)__builtin_popcount(mask); }
static uint64_t whole_bytes(uint8_t some) {
    uint64_t x = some * EACH_BYTE & 0x8040201008040201ull;
    return ((((x & ~(EACH_BYTE << 7)) + (EACH_BYTE * 127)) | x) >> 7 & EACH_BYTE) * 255;
}
static uint32_t words_of(uint64_t looks) {
    uint32_t mask = 0;
    for (uint32_t w = 0; w < 8; w++) mask |= (uint32_t)((looks >> w * 8 & 255) != 0) << w;
    return mask;
}

typedef struct Work { List *list; Turn *turn; const Chunk *volatile chunk; uint32_t before; } Work;
static void marks(List *l, uint32_t diff, uint64_t changed) {
    const Diff *d = AT(l->diffs, Diff) + diff;
    const Cold *cold = d->chunk->cold;
    uint32_t *chain = AT(l->chain, uint32_t);
    for (uint32_t i = cold->first[d->line]; i < cold->first[d->line + 1]; i++) {
        const Part *part = &cold->part[i];
        uint32_t piece = part->whose & ~LEADING;
        if (!(changed & part->looks)) continue;
        uint8_t *seen = AT(l->seen, uint8_t) + piece, what = part->whose & LEADING || d->is_gone ? LOOKED : COPIED;
        if (*seen < what) *seen = what;
        if (d->is_gone) AT(l->base, uint8_t)[piece] = LOOKED;
        Pair *pair = room_for(&l->pairs, 1, sizeof *pair);
        uint32_t *touched = chain[piece] ? &(uint32_t){0} : more(&l->touched, 1, sizeof *touched);
        if (!pair || !touched) { l->has_failed = 1; return; }
        *touched = piece;
        *pair = (Pair){diff, chain[piece], changed & part->looks};
        chain[piece] = (uint32_t)++l->pairs.used;
    }
}
ALONE void differs(List *l, const Chunk *c, uint32_t line, const uint8_t *now, uint32_t kept) {
    uint8_t bytes[LINE] = {0};
    const Cold *cold = c->cold;
    uint64_t changed = now ? 0 : ~0ull, looks = 0, *ours = c->kept + kept;
    int is_filled = line < c->filled;
    if (now) {
        memcpy(bytes, now, LINE);
        for (uint32_t w = 0, k = 0; w < 8; w++) if (c->mask[line] >> w & 1) {
            uint64_t other;
            memcpy(&other, bytes + w * 8, 8);
            if (is_filled) other ^= ours[k++];
            for (uint32_t b = 0; other && b < 8; b++) if (other >> b * 8 & 255) changed |= 1ull << (w * 8 + b);
        }
        for (uint32_t i = cold->first[line]; i < cold->first[line + 1]; i++) looks |= cold->part[i].looks;
        if (is_filled && !(changed & looks)) {
            for (uint32_t w = 0; w < 8; w++) if (c->mask[line] >> w & 1) memcpy(ours++, bytes + w * 8, 8);
            return;
        }
    } else l->gone++;
    Diff *d = more(&l->diffs, 1, sizeof *d);
    if (!d) { l->has_failed = 1; return; }
    *d = (Diff){.chunk = (Chunk *)c, .key = c->base + c->place[line], .line = line, .kept = kept, .is_gone = !now, .is_filled = is_filled};
    memcpy(d->bytes, bytes, LINE);
    marks(l, (uint32_t)l->diffs.used - 1, changed);
}
static inline void finds(const Work *work, const Chunk *c, uint32_t line, const uint8_t *now, uint32_t kept) {
    if (work->turn) {
        Turn *t = work->turn;
        if (t->found_count < FOUND_INLINE) {
            Found *f = &t->found[t->found_count++];
            f->chunk = c; f->line = line; f->kept = kept; f->is_gone = !now;
            if (now) memcpy(f->bytes, now, LINE);
        } else {
            if (!t->has_overflow) { memset(t->differs, 0, sizeof t->differs); t->has_overflow = 1; }
            uint32_t bit = work->before + line;
            t->differs[bit / 64] |= 1ull << bit % 64;
        }
    } else differs(work->list, c, line, now, kept);
}
static uint32_t kept_before(const Chunk *c, uint32_t line) {
    uint32_t kept = 0;
    for (uint32_t i = 0; i < line && i < c->filled; i++) kept += count_words(c->mask[i]);
    return kept;
}

#ifdef _WIN32
#define BEHIND_THE_DOOR __attribute__((section("wide$m")))
__asm__(".section wide$a,\"xr\"\n.p2align 4\n.globl list_over\nlist_over:\ncmpl $1, list_widest(%rip)\nje list_over_avx2\njg list_over_avx512\njmp list_over_words\n.text\n");
_Static_assert(LIST_WORDS < LIST_AVX2 && LIST_AVX2 == 1 && LIST_AVX2 < LIST_AVX512, "the door knows them by their order");
void list_over(const Work *work, const Chunk *c, const Chunk *next, uint32_t from);
#define HOT_SETUP \
    const uint8_t *base = chunk_base(c), *nbase = chunk_base(next); \
    const uint32_t *pl = c->place, *npl = next->place; \
    const uint8_t *mk = c->mask; \
    const uint64_t *ours = c->kept + kept_before(c, from); \
    uint32_t n = c->filled, lines = c->lines, i = from;
#define STEP_PF \
    do { uint32_t ah = i + AHEAD; \
        _mm_prefetch((const char *)next + (uint64_t)i * 32, _MM_HINT_T0); \
        if (ah < lines) _mm_prefetch((const char *)(base + (uint64_t)pl[ah] * LINE), _MM_HINT_NTA); \
        else if ((ah -= lines) < next->lines) _mm_prefetch((const char *)(nbase + (uint64_t)npl[ah] * LINE), _MM_HINT_NTA); \
    } while (0)
#define BODY_PF \
    do { \
        _mm_prefetch((const char *)next + (uint64_t)i * 32, _MM_HINT_T0); \
        _mm_prefetch((const char *)(base + (uint64_t)pl[i + AHEAD] * LINE), _MM_HINT_NTA); \
    } while (0)
#define DIFFERS finds(work, c, i, now, (uint32_t)(ours - c->kept))

BEHIND_THE_DOOR __attribute__((used, noinline, target("avx512f,popcnt"))) void list_over_avx512(const Work *work, const Chunk *c, const Chunk *next, uint32_t from) {
    HOT_SETUP
    uint32_t fbody = lines > AHEAD ? (n < lines - AHEAD ? n : lines - AHEAD) : 0;
    for (; i < fbody; i++) {
        BODY_PF;
        const uint8_t *now = base + (uint64_t)pl[i] * LINE;
        uint32_t m = mk[i], cnt = _mm_popcnt_u32(m);
        if (_mm512_mask_cmpneq_epi64_mask((__mmask8)((1u << cnt) - 1), _mm512_maskz_compress_epi64((__mmask8)m, _mm512_load_si512(now)), _mm512_loadu_si512(ours))) DIFFERS;
        ours += cnt;
    }
    for (; i < n; i++) {
        STEP_PF;
        const uint8_t *now = base + (uint64_t)pl[i] * LINE;
        uint32_t m = mk[i], cnt = _mm_popcnt_u32(m);
        if (_mm512_mask_cmpneq_epi64_mask((__mmask8)((1u << cnt) - 1), _mm512_maskz_compress_epi64((__mmask8)m, _mm512_load_si512(now)), _mm512_loadu_si512(ours))) DIFFERS;
        ours += cnt;
    }
    uint32_t ebody = lines > AHEAD ? lines - AHEAD : n;
    for (; i < ebody; i++) {
        BODY_PF;
        const uint8_t *now = base + (uint64_t)pl[i] * LINE;
        __m512i all = _mm512_load_si512(now);
        if (_mm512_mask_test_epi64_mask((__mmask8)mk[i], all, all)) DIFFERS;
    }
    for (; i < lines; i++) {
        STEP_PF;
        const uint8_t *now = base + (uint64_t)pl[i] * LINE;
        __m512i all = _mm512_load_si512(now);
        if (_mm512_mask_test_epi64_mask((__mmask8)mk[i], all, all)) DIFFERS;
    }
}

#define TWO(a, b) a * 2, a * 2 + 1, b * 2, b * 2 + 1
#define PLACE(a, b, c, d) {TWO(a, b), TWO(c, d)}
static const uint32_t spread[16][8] = {
    PLACE(0, 0, 0, 0), PLACE(0, 0, 0, 0), PLACE(0, 0, 0, 0), PLACE(0, 1, 0, 0), PLACE(0, 0, 0, 0), PLACE(0, 0, 1, 0), PLACE(0, 0, 1, 0), PLACE(0, 1, 2, 0),
    PLACE(0, 0, 0, 0), PLACE(0, 0, 0, 1), PLACE(0, 0, 0, 1), PLACE(0, 1, 0, 2), PLACE(0, 0, 0, 1), PLACE(0, 0, 1, 2), PLACE(0, 0, 1, 2), PLACE(0, 1, 2, 3)};
#define SAME_WORDS(half, with) (uint32_t)_mm256_movemask_pd(_mm256_castsi256_pd(_mm256_cmpeq_epi64(_mm256_load_si256((const __m256i *)(now + half * 32)), with)))
BEHIND_THE_DOOR __attribute__((used, noinline, target("avx2,popcnt"))) void list_over_avx2(const Work *work, const Chunk *c, const Chunk *next, uint32_t from) {
    HOT_SETUP
    uint32_t fbody = lines > AHEAD ? (n < lines - AHEAD ? n : lines - AHEAD) : 0;
    for (; i < fbody; i++) {
        BODY_PF;
        const uint8_t *now = base + (uint64_t)pl[i] * LINE;
        uint32_t m = mk[i], low = m & 15, high = m >> 4;
        __m256i a = _mm256_permutevar8x32_epi32(_mm256_loadu_si256((const __m256i *)ours), _mm256_loadu_si256((const __m256i *)spread[low]));
        __m256i b = _mm256_permutevar8x32_epi32(_mm256_loadu_si256((const __m256i *)(ours + _mm_popcnt_u32(low))), _mm256_loadu_si256((const __m256i *)spread[high]));
        if (m & ~(SAME_WORDS(0, a) | SAME_WORDS(1, b) << 4)) DIFFERS;
        ours += _mm_popcnt_u32(m);
    }
    for (; i < n; i++) {
        STEP_PF;
        const uint8_t *now = base + (uint64_t)pl[i] * LINE;
        uint32_t m = mk[i], low = m & 15, high = m >> 4;
        __m256i a = _mm256_permutevar8x32_epi32(_mm256_loadu_si256((const __m256i *)ours), _mm256_loadu_si256((const __m256i *)spread[low]));
        __m256i b = _mm256_permutevar8x32_epi32(_mm256_loadu_si256((const __m256i *)(ours + _mm_popcnt_u32(low))), _mm256_loadu_si256((const __m256i *)spread[high]));
        if (m & ~(SAME_WORDS(0, a) | SAME_WORDS(1, b) << 4)) DIFFERS;
        ours += _mm_popcnt_u32(m);
    }
    uint32_t ebody = lines > AHEAD ? lines - AHEAD : n;
    for (; i < ebody; i++) {
        BODY_PF;
        const uint8_t *now = base + (uint64_t)pl[i] * LINE;
        uint32_t m = mk[i];
        if (m & ~(SAME_WORDS(0, _mm256_setzero_si256()) | SAME_WORDS(1, _mm256_setzero_si256()) << 4)) DIFFERS;
    }
    for (; i < lines; i++) {
        STEP_PF;
        const uint8_t *now = base + (uint64_t)pl[i] * LINE;
        uint32_t m = mk[i];
        if (m & ~(SAME_WORDS(0, _mm256_setzero_si256()) | SAME_WORDS(1, _mm256_setzero_si256()) << 4)) DIFFERS;
    }
}

__attribute__((used, noinline, target("popcnt"))) void list_over_words(const Work *work, const Chunk *c, const Chunk *next, uint32_t from) {
    HOT_SETUP
    for (; i < n; i++) {
        STEP_PF;
        const uint8_t *now = base + (uint64_t)pl[i] * LINE;
        uint32_t m = mk[i];
        const uint64_t *k = ours;
        uint64_t other = 0;
        for (uint32_t left = m; left; left &= left - 1) other |= ((const uint64_t *)now)[__builtin_ctz(left)] ^ *k++;
        if (other) DIFFERS;
        ours = k;
    }
    for (; i < lines; i++) {
        STEP_PF;
        const uint8_t *now = base + (uint64_t)pl[i] * LINE;
        uint32_t m = mk[i];
        uint64_t other = 0;
        for (uint32_t left = m; left; left &= left - 1) other |= ((const uint64_t *)now)[__builtin_ctz(left)];
        if (other) DIFFERS;
    }
}

__attribute__((target("xsave"))) static uint32_t best_way(void) {
    uint32_t a, b, c, d;
    if (!__get_cpuid_count(1, 0, &a, &b, &c, &d) || !(c >> 27 & 1)) return LIST_WORDS;
    uint64_t kept_by_system = _xgetbv(0);
    if (!__get_cpuid_count(7, 0, &a, &b, &c, &d) || (kept_by_system & 6) != 6 || !(b >> 5 & 1)) return LIST_WORDS;
    return b >> 16 & 1 && (kept_by_system & 0xe6) == 0xe6 ? LIST_AVX512 : LIST_AVX2;
}
void engine_guard_again(uint64_t at);
int32_t sys_guarded(void (*what)(void *of), void *of, int (*refused)(const EXCEPTION_RECORD *fault, const void *of));
typedef struct { Work *work; const Chunk *c, *next; uint32_t from, *line, kept; } Look;
static void looked(void *of) { const Look *l = of; list_over(l->work, l->c, l->next, l->from); }
static void looked_again(void *of) { const Look *l = of; differs(l->work->list, l->c, l->from, address_of(l->c, l->from), l->kept); }
static int is_gone(const EXCEPTION_RECORD *fault, const void *of) {
    const Work *work = ((const Look *)of)->work;
    uint32_t from = ((const Look *)of)->from, *line = ((const Look *)of)->line;
    DWORD code = fault->ExceptionCode;
    if (code != EXCEPTION_ACCESS_VIOLATION && code != STATUS_GUARD_PAGE_VIOLATION && code != EXCEPTION_IN_PAGE_ERROR) return EXCEPTION_CONTINUE_SEARCH;
    if (fault->NumberParameters < 2) return EXCEPTION_CONTINUE_SEARCH;
    uint64_t at = fault->ExceptionInformation[1];
    const Chunk *c = work->chunk;
    while (from < c->lines && (uint64_t)(uintptr_t)address_of(c, from) != at / LINE * LINE) from++;
    if (from == c->lines) return EXCEPTION_CONTINUE_SEARCH;
    if (code == STATUS_GUARD_PAGE_VIOLATION) engine_guard_again(at);
    *line = from;
    return EXCEPTION_EXECUTE_HANDLER;
}
static uint32_t guarded(Work *work, const Chunk *c, const Chunk *next, uint32_t from) {
    uint32_t line = c->lines;
    work->chunk = c;
    Look look = {work, c, next, from, &line, 0};
    return sys_guarded(looked, &look, is_gone) ? c->lines : line;
}
static void looks_again(Work *work, const Chunk *c, uint32_t line, uint32_t kept) {
    uint32_t gone = line;
    work->chunk = c;
    Look look = {work, c, NULL, line, &gone, kept};
    if (!sys_guarded(looked_again, &look, is_gone)) differs(work->list, c, line, NULL, kept);
}
#else
int32_t sys_read_bytes(uint64_t from, uint8_t *to, size_t length);
static uint32_t best_way(void) { return LIST_WORDS; }
static uint32_t guarded(Work *work, const Chunk *c, const Chunk *next, uint32_t from) {
    (void)next;
    uint32_t kept = kept_before(c, from);
    for (uint32_t i = from; i < c->lines; i++) {
        uint64_t now[8], other = 0;
        if (!sys_read_bytes((uint64_t)(uintptr_t)address_of(c, i), (uint8_t *)now, LINE)) return i;
        const uint64_t *ours = c->kept + kept;
        for (uint32_t left = c->mask[i]; left; left &= left - 1) other |= now[__builtin_ctz(left)] ^ (i < c->filled ? *ours++ : 0);
        if (other) finds(work, c, i, (const uint8_t *)now, kept);
        if (i < c->filled) kept += count_words(c->mask[i]);
    }
    return c->lines;
}
static void looks_again(Work *work, const Chunk *c, uint32_t line, uint32_t kept) {
    uint8_t now[LINE];
    int is_there = sys_read_bytes((uint64_t)(uintptr_t)address_of(c, line), now, LINE);
    differs(work->list, c, line, is_there ? now : NULL, kept);
}
#endif
uint32_t list_way(uint32_t most) {
    uint32_t best = best_way();
    list_widest = (int)(most < best ? most : best);
    return (uint32_t)list_widest;
}
static void does(List *l, const Table *table, Turn *turn, int is_helper) {
    Work work = {l, is_helper ? turn : NULL, NULL, 0};
    for (uint32_t s = turn->from; s < turn->to; s++) {
        const Chunk *c = table->slot[s].chunk, *next = table->slot[s + 1 < table->count ? s + 1 : s].chunk;
        for (uint32_t line = 0; (line = guarded(&work, c, next, line)) < c->lines; line++) finds(&work, c, line, NULL, 0);
        work.before += c->lines;
    }
}
static void takes_down(List *l, const Table *table, const Turn *turn) {
    uint32_t n = turn->found_count;
    for (uint32_t f = 0; f < n; f++) {
        if (f + 2 < n) __builtin_prefetch(turn->found[f + 2].chunk->cold);
        const Found *one = &turn->found[f];
        differs(l, one->chunk, one->line, one->is_gone ? NULL : one->bytes, one->kept);
    }
    if (!turn->has_overflow) return;
    Work work = {l, NULL, NULL, 0};
    uint32_t s = turn->from, before = 0, cur_s = NONE, cur_i = 0, cur_kept = 0;
    for (uint32_t w = 0; w < OF_A_JOB / 64; w++) {
        uint64_t bits = turn->differs[w];
        while (bits) {
            uint32_t bit = w * 64 + (uint32_t)__builtin_ctzll(bits);
            bits &= bits - 1;
            while (s < turn->to && before + table->slot[s].chunk->lines <= bit) before += table->slot[s++].chunk->lines;
            if (s < turn->to) {
                const Chunk *c = table->slot[s].chunk;
                uint32_t line = bit - before;
                if (s != cur_s) { cur_s = s; cur_i = 0; cur_kept = 0; }
                while (cur_i < line && cur_i < c->filled) cur_kept += count_words(c->mask[cur_i++]);
                looks_again(&work, c, line, cur_kept);
            }
        }
    }
}

uint32_t list_inside(const List *l) {
    uint32_t some = 0;
    for (const State *s = states; s; s = s->older) some += s->of == l && atomic_load(&s->inside);
    return some;
}
static uint32_t takes_job(State *s) {
    uint32_t at = atomic_load(&s->next);
    do { if (at >= s->turns.used) return NONE; } while (!atomic_compare_exchange_weak(&s->next, &at, at + 1));
    return at;
}
uint32_t list_help(void) {
    State *s = atomic_load(&open_state);
    uint32_t some = 0;
    if (!s) return 0;
    atomic_fetch_add(&s->inside, 1);
    if (atomic_load(&open_state) == s) for (uint32_t i; (i = takes_job(s)) != NONE; some++) {
        Turn *turn = AT(s->turns, Turn) + i;
        uint32_t nobody = NOBODY;
        core_helps();
        does(NULL, s->table, turn, 1);
        atomic_compare_exchange_strong(&turn->done, &nobody, A_HELPER);
        atomic_fetch_add_explicit(&done_jobs, 1, memory_order_relaxed);
    }
    atomic_fetch_sub(&s->inside, 1);
    atomic_fetch_add(&helped, some);
    return some;
}
uint64_t list_helped(void) { return atomic_load(&helped); }
uint64_t list_done(void) { return atomic_load_explicit(&done_jobs, memory_order_relaxed); }
void list_calls(void (*helpers)(void)) { calls_helpers = helpers; }

static State *free_state(void) {
    for (State *s = states; s; s = s->older) if (!atomic_load(&s->inside)) return s;
    State *s = pages_take(sizeof *s);
    if (!s) return NULL;
    s->older = states;
    return states = s;
}
static int adds_turns(List *l, uint32_t from, uint32_t to) {
    const Slot *slot = l->table->slot;
    while (from < to) {
        uint32_t end = from, lines = 0;
        while (end < to && lines + slot[end].chunk->lines <= OF_A_JOB) lines += slot[end++].chunk->lines;
        Turn *turn = more(&l->own->turns, 1, sizeof *turn);
        if (!turn) return 0;
        turn->found_count = 0;
        turn->has_overflow = 0;
        atomic_store_explicit(&turn->done, NOBODY, memory_order_relaxed);
        turn->from = from;
        turn->to = from = end;
        l->compared += lines;
    }
    return 1;
}
static uint32_t slot_from(const Table *table, uint64_t key) {
    uint32_t low = 0, high = table->count;
    while (low < high) { uint32_t m = (low + high) / 2; if (table->slot[m].first < key) low = m + 1; else high = m; }
    return low;
}

static int keeps(List *l) {
    l->is_unsettled = 0;
    if (l->has_failed) return 0;
    for (uint32_t i = 0; i < l->diffs.used; i++) {
        const Diff *d = AT(l->diffs, Diff) + i;
        if (d->is_gone || !d->is_filled) {
            Change *change = more(&l->changes, 1, sizeof *change);
            if (!change) return 0;
            *change = (Change){d->key, ~0ull, d->bytes, NONE, d->is_gone ? REMOVES_ALL : FILLS};
            continue;
        }
        uint64_t *ours = d->chunk->kept + d->kept;
        for (uint32_t w = 0; w < 8; w++) if (d->chunk->mask[d->line] >> w & 1) memcpy(ours++, d->bytes + w * 8, 8);
    }
    return 1;
}
static void loosens(List *l) {
    uint32_t *chain = AT(l->chain, uint32_t);
    for (uint32_t i = 0; i < l->touched.used; i++) {
        uint32_t piece = AT(l->touched, uint32_t)[i];
        if (chain[piece] != UPDATED) AT(l->base, uint8_t)[piece] = LOOKED;
        chain[piece] = 0;
    }
    l->touched.used = 0;
}
static void loses_all(List *l) {
    for (uint32_t s = 0; l->table && s < l->table->count; s++) if (l->table->slot[s].chunk) retire_chunk(l, l->table->slot[s].chunk);
    if (l->table) retire(l, &l->table->held);
    l->table = NULL;
    if (l->base.at) memset(l->base.at, LOOKED, l->base.used);
    l->changes.used = 0;
}

List *list_new(void) {
    List *l = pages_take(sizeof *l);
    if (!l) return NULL;
    l->older = lists;
    return lists = l;
}
uint32_t list_block(List *l, uint32_t in_turns) {
    uint8_t *blocks = AT(l->blocks, uint8_t);
    uint32_t at = 0;
    while (at < l->blocks.used && (blocks[at] & STATE) != FREE) at++;
    if (at == l->blocks.used) {
        if (at == MOST_BLOCKS || !room_for(&l->base, OF_A_BLOCK, 1) || !room_for(&l->seen, OF_A_BLOCK, 1) || !room_for(&l->chain, OF_A_BLOCK, 4) || !room_for(&l->doubts, 1, 4) || !more(&l->blocks, 1, 1)) return NONE;
        memset(AT(l->chain, uint32_t) + l->chain.used, 0, OF_A_BLOCK * 4);
        l->base.used += OF_A_BLOCK;
        l->seen.used += OF_A_BLOCK;
        l->chain.used += OF_A_BLOCK;
        l->doubts.used++;
        blocks = AT(l->blocks, uint8_t);
    }
    memset(l->base.at + (uint64_t)at * OF_A_BLOCK, SAME, OF_A_BLOCK);
    AT(l->doubts, uint32_t)[at] = 0;
    blocks[at] = (uint8_t)(USED | (in_turns ? IN_TURNS : 0));
    return at;
}
void list_leaves(List *l, uint32_t block) {
    uint8_t *state = AT(l->blocks, uint8_t) + block;
    *state = (uint8_t)((*state & IN_TURNS) | DEAD);
    l->has_dead = 1;
}
uint32_t list_begins(List *l) {
    atomic_store(&open_state, NULL);
    if (list_widest < 0) list_way(LIST_AVX512);
    if (l->is_open) {
        loses_all(l);
        loosens(l);
    }
    l->is_open = 1;
    l->is_unsettled = 0;
    l->number++;
    l->compared = l->diffs.used = l->pairs.used = 0;
    l->gone = 0;
    if (!(l->own = free_state())) return 0;
    l->own->of = l;
    l->own->table = l->table;
    l->own->number = l->number;
    l->own->turns.used = 0;
    atomic_store(&l->own->next, 0);
    l->has_failed = 0;
    return 1;
}
void list_asks(List *l, const uint32_t *pieces, size_t count) {
    for (size_t i = 0; l->own && l->table && i < count; i++) {
        uint64_t shelf = shelf_of(l, pieces[i]);
        uint32_t from = shelf ? slot_from(l->table, shelf) : 0;
        if (shelf && !adds_turns(l, from, slot_from(l->table, shelf + (1ull << SHELF)))) l->has_failed = 1;
    }
}
uint32_t list_opens(List *l) {
    State *s = l->own;
    if (!s) return 0;
    if (l->has_dead && !has_living(l)) {
        loses_all(l);
        s->table = NULL;
        s->turns.used = 0;
    }
    if (l->table && !adds_turns(l, 0, slot_from(l->table, 1ull << SHELF))) l->has_failed = 1;
    if (l->base.used) memcpy(l->seen.at, l->base.at, l->base.used);
    uint32_t count = (uint32_t)s->turns.used;
    atomic_store(&open_state, s);
    if (calls_helpers && count) calls_helpers();
    core_compares();
    return count;
}
void list_does(List *l) {
    State *s = l->own;
    for (uint32_t i; s && (i = takes_job(s)) != NONE;) {
        does(l, s->table, AT(s->turns, Turn) + i, 0);
        atomic_store_explicit(&AT(s->turns, Turn)[i].done, THE_READER, memory_order_relaxed);
        atomic_fetch_add_explicit(&done_jobs, 1, memory_order_relaxed);
    }
}
uint32_t list_shuts(List *l) {
    State *s = l->own;
    if (!s) return 0;
    uint32_t count = (uint32_t)s->turns.used;
    atomic_store(&open_state, NULL);
    for (uint32_t i = 0; i < count; i++) {
        Turn *turn = AT(s->turns, Turn) + i;
        uint32_t who = atomic_load(&turn->done);
        if (who == A_HELPER) { if (turn->found_count || turn->has_overflow) takes_down(l, s->table, turn); }
        else if (who == NOBODY) does(l, s->table, turn, 0);
        if (who != THE_READER) atomic_fetch_add_explicit(&done_jobs, 1, memory_order_relaxed);
    }
    l->differed = l->diffs.used;
    l->is_unsettled = 1;
    if (l->has_failed) memset(l->seen.at, LOOKED, l->seen.used);
    return !l->has_failed;
}
uint32_t list_compares(List *l) {
    list_opens(l);
    list_does(l);
    return list_shuts(l);
}
void list_says(const List *l, const uint32_t *blocks, size_t block_count, uint8_t *out, size_t count) {
    for (size_t b = 0, at = 0; b < block_count && at < count; b++, at += OF_A_BLOCK) memcpy(out + at, l->seen.at + (uint64_t)blocks[b] * OF_A_BLOCK, count - at < OF_A_BLOCK ? count - at : OF_A_BLOCK);
}

typedef struct Reads { const ListSpan *span; const uint8_t *look, *bytes; uint32_t count; uint64_t length; } Reads;
static const uint8_t *bytes_of(const Reads *reads, uint32_t i) { return reads->look[i] == NOTHING_THERE ? NULL : reads->bytes + reads->span[i].start; }
static int is_ours(const ListSpan *span) { return span->address - 1 < USER_END - 1 - span->length; }
#define EACH_LINE_OF(span_, key_, looks_, begins_) \
    for (uint64_t from_ = (span_)->address, end_ = from_ + (span_)->length, key_ = from_ / LINE, begins_ = from_ % LINE, looks_; \
         key_ * LINE < end_ && (looks_ = (end_ - key_ * LINE >= LINE ? ~0ull : (1ull << (end_ - key_ * LINE)) - 1) & ~0ull << begins_, 1); key_++, begins_ = 0)
#define LINE_IN(bytes_, key_) ((bytes_) ? (bytes_) + ((key_) * LINE - from_) : NULL)
static uint64_t looked_at(const uint8_t *line, uint64_t looks, uint32_t w) {
    uint8_t some = (uint8_t)(looks >> w * 8);
    uint64_t word = 0;
    uint32_t half;
    if (!line || !some) return 0;
    if (some == 0xff) { memcpy(&word, line + w * 8, 8); return word; }
    if (some == 0x0f || some == 0xf0) { memcpy(&half, line + w * 8 + (some == 0xf0) * 4, 4); return (uint64_t)half << (some == 0xf0) * 32; }
    for (uint32_t b = 0; b < 8; b++) if (some >> b & 1) word |= (uint64_t)line[w * 8 + b] << b * 8;
    return word;
}
static uint32_t first_other(const uint8_t *a, const uint8_t *b, uint64_t looks) {
    uint32_t w = 0;
    while (w < 8 && (!(uint8_t)(looks >> w * 8) || looked_at(a, looks, w) == looked_at(b, looks, w))) w++;
    return w;
}
static int is_like(const uint8_t *a, const uint8_t *b, uint64_t looks) {
    if (looks == ~0ull && a && b) return !memcmp(a, b, LINE);
    return first_other(a, b, looks) == 8;
}
static void doubts_line(List *l, uint32_t piece, uint64_t key, const uint8_t *found, const uint8_t *read, uint64_t looks, uint32_t why) {
    uint32_t w = first_other(found, read, looks);
    if (w < 8) doubts_place(l, piece, (key & ((1ull << SHELF) - 1)) * LINE + w * 8, looked_at(found, looks, w), looked_at(read, looks, w), why);
}
static int says(List *l, uint64_t key, uint64_t looks, const uint8_t *bytes, uint32_t piece, uint32_t kind) {
    Change *change = more(&l->changes, 1, sizeof *change);
    if (!change) return 0;
    *change = (Change){key, looks, bytes, piece, kind};
    return 1;
}
static int says_all(List *l, uint32_t piece, uint64_t shelf, const Reads *was, const Reads *is) {
    for (uint32_t i = 0; i < was->count; i++) if (was->look[i] != LASTING && is_ours(&was->span[i])) EACH_LINE_OF(&was->span[i], key, looks, begins) if (!says(l, shelf | key, looks, NULL, piece, REMOVES)) return 0;
    for (uint32_t i = 0; i < is->count; i++) if (is->look[i] != LASTING && is_ours(&is->span[i])) {
        const uint8_t *bytes = bytes_of(is, i);
        EACH_LINE_OF(&is->span[i], key, looks, begins) if (!says(l, shelf | key, looks, LINE_IN(bytes, key), piece, is->look[i] ? LEADS : 0)) return 0;
    }
    return 1;
}
static int is_known(List *l, uint32_t piece, uint64_t key, uint64_t looks, const uint8_t *bytes) {
    Pair *pairs = AT(l->pairs, Pair);
    int is_there = 0;
    for (uint32_t p = AT(l->chain, uint32_t)[piece]; p; p = pairs[p - 1].next) {
        const Diff *d = AT(l->diffs, Diff) + pairs[p - 1].diff;
        if (d->key != key) continue;
        pairs[p - 1].changed &= ~looks;
        is_there = !d->is_gone && (!bytes || is_like(d->bytes, bytes, looks));
    }
    return is_there;
}
static void sorts(uint64_t *keys, uint64_t count) {
    for (uint64_t gap = count / 2; gap; gap = gap > 4 ? gap * 5 / 11 : gap / 2)
        for (uint64_t i = gap; i < count; i++) {
            uint64_t key = keys[i], at = i;
            for (; at >= gap && keys[at - gap] > key; at -= gap) keys[at] = keys[at - gap];
            keys[at] = key;
        }
}
static Mine *mine_at(const List *l, uint64_t key) {
    Mine *mine = AT(l->mine, Mine);
    uint64_t low = 0, high = l->mine.used;
    if (key < mine[0].key || key > mine[high - 1].key) return NULL;
    while (high - low > 1) { uint64_t m = (low + high) / 2; if (mine[m].key <= key) low = m; else high = m; }
    return mine[low].key == key ? &mine[low] : NULL;
}
static int notes_lines(List *l, const Reads *reads, uint32_t from, uint32_t to) {
    for (uint32_t i = from; i < to; i++) if (reads->look[i] != LASTING) EACH_LINE_OF(&reads->span[i], key, looks, begins) {
        (void)looks;
        uint64_t *at = more(&l->keys, 1, 8);
        if (!at) return 0;
        *at = key;
    }
    return 1;
}
static void gathers(List *l, const Reads *reads, uint32_t side) {
    for (uint32_t i = 0; i < reads->count; i++) if (reads->look[i] != LASTING) {
        const uint8_t *bytes = bytes_of(reads, i);
        EACH_LINE_OF(&reads->span[i], key, looks, begins) {
            Mine *mine = mine_at(l, key);
            if (!mine) continue;
            mine->looks[side] |= looks;
            if (reads->look[i]) mine->leads[side] |= looks;
            const uint8_t *line = LINE_IN(bytes, key);
            uint32_t some = (uint32_t)__builtin_popcountll(looks);
            if (line) memcpy(mine->bytes[side] + begins, line + begins, some);
        }
    }
}
static int says_middle(List *l, uint32_t piece, uint64_t shelf, const Reads *was, const Reads *is, uint32_t first, uint32_t was_end, uint32_t is_end, int *is_right) {
    l->keys.used = 0;
    if (!notes_lines(l, was, first, was_end) || !notes_lines(l, is, first, is_end)) return 0;
    if (!l->keys.used) return 1;
    uint64_t *keys = AT(l->keys, uint64_t), count = 0, others = 0;
    sorts(keys, l->keys.used);
    for (uint64_t i = 0; i < l->keys.used; i++) if (!count || keys[count - 1] != keys[i]) keys[count++] = keys[i];
    Mine *mine = anew(&l->mine, count, sizeof *mine);
    if (!mine) return 0;
    memset(mine, 0, count * sizeof *mine);
    for (uint64_t i = 0; i < count; i++) mine[i].key = keys[i];
    gathers(l, was, 0);
    gathers(l, is, 1);
    for (uint64_t i = 0; i < count; i++) {
        Mine *one = &mine[i];
        uint64_t key = shelf | one->key;
        one->is_other = one->looks[0] != one->looks[1] || one->leads[0] != one->leads[1];
        if (one->is_other) {
            others++;
            is_known(l, piece, key, ~0ull, NULL);
            if (one->looks[0] && !says(l, key, ~0ull, NULL, piece, REMOVES)) return 0;
        } else if (!is_like(one->bytes[0], one->bytes[1], one->looks[1]) && !is_known(l, piece, key, one->looks[1], one->bytes[1])) { *is_right = 0; doubts_line(l, piece, key, one->bytes[0], one->bytes[1], one->looks[1], LIST_READ_OTHERWISE); }
    }
    for (uint32_t i = 0; others && i < is->count; i++) if (is->look[i] != LASTING) {
        const uint8_t *bytes = bytes_of(is, i);
        EACH_LINE_OF(&is->span[i], key, looks, begins) {
            const Mine *one = mine_at(l, key);
            if (one && one->is_other && !says(l, shelf | key, looks, LINE_IN(bytes, key), piece, is->look[i] ? LEADS : 0)) return 0;
        }
    }
    return 1;
}
static int is_one(const Reads *was, uint32_t i, const Reads *is, uint32_t k) { return was->span[i].address == is->span[k].address && was->span[i].length == is->span[k].length && was->look[i] == is->look[k]; }
static int stands(List *l, uint32_t piece, uint64_t shelf, const Reads *was, uint32_t i, const Reads *is, uint32_t k) {
    const uint8_t *a = bytes_of(was, i), *b = bytes_of(is, k);
    int is_right = 1;
    if (was->look[i] == LASTING || a == b || !memcmp(a, b, was->span[i].length)) return 1;
    EACH_LINE_OF(&is->span[k], key, looks, begins) if (!is_like(LINE_IN(a, key), LINE_IN(b, key), looks) && !is_known(l, piece, shelf | key, looks, LINE_IN(b, key))) { is_right = 0; doubts_line(l, piece, key, LINE_IN(a, key), LINE_IN(b, key), looks, LIST_READ_OTHERWISE); }
    return is_right;
}
static int stands_whole(List *l, uint32_t piece, uint64_t shelf, const Reads *was, const Reads *is, uint32_t count, uint64_t length) {
    int is_right = 1;
    for (uint64_t at = 0, i = 0; at < length;) {
        uint64_t some = length - at < LINE ? length - at : LINE;
        if (!memcmp(was->bytes + at, is->bytes + at, some)) { at += some; continue; }
        while (was->bytes[at] == is->bytes[at]) at++;
        while (i < count && (is->look[i] == NOTHING_THERE || is->span[i].start + (uint64_t)is->span[i].length <= at)) i++;
        if (i == count) break;
        if (is->span[i].start <= at) is_right &= stands(l, piece, shelf, was, (uint32_t)i, is, (uint32_t)i);
        at = is->span[i].start <= at ? is->span[i].start + (uint64_t)is->span[i].length : is->span[i].start;
    }
    return is_right;
}
static uint32_t same_places(const Reads *was, const Reads *is) {
    enum { SOME = 8 };
    uint32_t first = 0, count = was->count < is->count ? was->count : is->count;
    if (was->span == is->span && was->look == is->look) return count;
    while (count - first >= SOME && !memcmp(was->span + first, is->span + first, SOME * sizeof *is->span) && !memcmp(was->look + first, is->look + first, SOME)) first += SOME;
    while (first < count && is_one(was, first, is, first) && was->span[first].start == is->span[first].start) first++;
    return first;
}
static uint64_t start_of(const Reads *reads, uint32_t i) { return i < reads->count && reads->span[i].start < reads->length ? reads->span[i].start : reads->length; }
static int says_what_is_new(List *l, uint32_t piece, uint64_t shelf, const Reads *was, const Reads *is, uint32_t first, int *is_right) {
    uint32_t was_end = was->count, is_end = is->count;
    uint64_t was_length = start_of(was, first), is_length = start_of(is, first);
    if (!stands_whole(l, piece, shelf, was, is, first, was_length < is_length ? was_length : is_length)) *is_right = 0;
    while (was_end > first && is_end > first && is_one(was, was_end - 1, is, is_end - 1)) was_end--, is_end--;
    uint64_t was_from = start_of(was, was_end), is_from = start_of(is, is_end), rest = is->length - is_from;
    if (was->length - was_from != rest || memcmp(was->bytes + was_from, is->bytes + is_from, rest))
        for (uint32_t i = was_end, k = is_end; k < is->count; i++, k++) if (!stands(l, piece, shelf, was, i, is, k)) *is_right = 0;
    if ((first < was_end || first < is_end) && !says_middle(l, piece, shelf, was, is, first, was_end, is_end, is_right)) return 0;
    for (uint32_t p = AT(l->chain, uint32_t)[piece]; p; p = AT(l->pairs, Pair)[p - 1].next) if (AT(l->pairs, Pair)[p - 1].changed) {
        const Diff *d = AT(l->diffs, Diff) + AT(l->pairs, Pair)[p - 1].diff;
        uint32_t w = (uint32_t)__builtin_ctzll(AT(l->pairs, Pair)[p - 1].changed) / 8;
        doubts_place(l, piece, (d->key & ((1ull << SHELF) - 1)) * LINE + w * 8, eight(d->bytes, w), 0, LIST_PUT_BACK);
        *is_right = 0;
    }
    return 1;
}
void list_comes(const ListSpan *was, size_t was_count, const uint8_t *was_looks, size_t was_look_count, const uint8_t *was_bytes, size_t was_length) {
    enum { MOST_AHEAD = 1024 };
    fetches(was, was_count * sizeof *was < MOST_AHEAD ? was_count * sizeof *was : MOST_AHEAD);
    fetches(was_looks, was_look_count < MOST_AHEAD ? was_look_count : MOST_AHEAD);
    fetches(was_bytes, was_length < MOST_AHEAD ? was_length : MOST_AHEAD);
}
static int builds(List *l);
uint32_t list_piece(List *l, uint32_t piece, const ListSpan *was_span, size_t was_count, const uint8_t *was_looks, size_t was_look_count, const uint8_t *was_bytes, size_t was_length,
    const ListSpan *is_span, size_t is_count, const uint8_t *is_looks, size_t is_look_count, const uint8_t *is_bytes, size_t is_length) {
    (void)was_look_count, (void)is_look_count;
    Reads was = {was_span, was_looks, was_bytes, (uint32_t)was_count, was_length}, is = {is_span, is_looks, is_bytes, (uint32_t)is_count, is_length};
    uint32_t same = same_places(&was, &is);
    uint64_t shelf = shelf_of(l, piece);
    uint8_t *base = AT(l->base, uint8_t) + piece;
    int is_right = 1, is_alike = same == was_count && same == is_count, has_room = !l->is_unsettled || keeps(l);
    for (uint32_t i = 0; i < is.count; i++) if (!is_ours(&is.span[i])) { is_right = 0; doubts_place(l, piece, is.span[i].address, 0, 0, LIST_NO_PLACE); }
    if (has_room) has_room = *base == SAME && was.count && is.count && is_right && AT(l->chain, uint32_t)[piece] != UPDATED ? says_what_is_new(l, piece, shelf, &was, &is, same, &is_right) : says_all(l, piece, shelf, &was, &is);
    *base = is_right ? SAME : LOOKED;
    if (!is_right) doubts(l, piece);
    if (AT(l->chain, uint32_t)[piece]) AT(l->chain, uint32_t)[piece] = UPDATED;
    if (has_room && l->changes.used >= BATCH) has_room = builds(l);
    if (!has_room) loses_all(l);
    return (uint32_t)is_alike;
}

typedef struct Side { uint32_t lines, words; uint32_t place[MOST], first[MOST]; uint8_t mask[MOST]; Room *parts; } Side;
typedef struct Maker { List *l; uint64_t base; uint32_t limit; Side side[2]; uint64_t kept[MOST * 8]; } Maker;
static uint32_t lines_of(const Maker *m) { return m->side[0].lines + m->side[1].lines; }
static void empties(Maker *m) { for (uint32_t k = 0; k < 2; k++) m->side[k].lines = m->side[k].words = 0, m->side[k].parts->used = 0; }
static int flushes(Maker *m) {
    List *l = m->l;
    const Side *with = &m->side[1], *without = &m->side[0];
    uint32_t lines = lines_of(m), parts = (uint32_t)(with->parts->used + without->parts->used);
    if (!lines) return 1;
    uint64_t places = (sizeof(Chunk) + 63) / 64 * 64, masks = places + (uint64_t)lines * 4, kept = (masks + lines + 7) / 8 * 8, hot_whole = kept + (uint64_t)with->words * 8 + LINE;
    uint64_t firsts = (sizeof(Cold) + 7) / 8 * 8, cold_whole = firsts + (uint64_t)(lines + 1) * 4 + (uint64_t)parts * sizeof(Part);
    char *to = take_from(l, 0, hot_whole);
    char *cto = to ? take_from(l, 1, cold_whole) : NULL;
    if (to && !cto) { put_back(l, (Held *)to); to = NULL; }
    Slot *slot = to ? more(&l->slots, 1, sizeof *slot) : NULL;
    Chunk **fresh = slot ? more(&l->fresh, 1, sizeof *fresh) : NULL;
    if (to && !fresh) {
        if (slot) l->slots.used--;
        put_back(l, (Held *)cto);
        put_back(l, (Held *)to);
        return 0;
    }
    if (!to) return 0;
    *slot = (Slot){m->base, (Chunk *)to};
    Chunk *c = *fresh = (Chunk *)to;
    Cold *cold = (Cold *)cto;
    l->lines += lines;
    c->cold = cold; c->base = m->base; c->lines = lines; c->filled = with->lines; c->words = with->words; c->hot_bytes = (uint32_t)hot_whole;
    c->place = (uint32_t *)(to + places); c->mask = (uint8_t *)to + masks; c->kept = (uint64_t *)(to + kept);
    cold->parts = parts; cold->first = (uint32_t *)(cto + firsts); cold->part = (Part *)(cold->first + lines + 1);
    memcpy(c->kept, m->kept, (uint64_t)with->words * 8);
    for (uint32_t k = 2, at = 0, part = 0; k--;) {
        const Side *side = &m->side[k];
        if (side->lines) {
            memcpy(c->place + at, side->place, (uint64_t)side->lines * 4);
            memcpy(c->mask + at, side->mask, side->lines);
        }
        for (uint32_t i = 0; i < side->lines; i++) cold->first[at + i] = side->first[i] + part;
        if (side->parts->used) memcpy(cold->part + part, side->parts->at, side->parts->used * sizeof(Part));
        at += side->lines;
        part += (uint32_t)side->parts->used;
    }
    cold->first[lines] = parts;
    empties(m);
    l->made++;
    return 1;
}
static int brings(Maker *m, uint32_t k, const Chunk *c, uint32_t from, uint32_t to, uint32_t *kept) {
    if (from == to) return 1;
    const Cold *cold = c->cold;
    Side *side = &m->side[k];
    uint32_t count = to - from, words = 0, before = (uint32_t)side->parts->used - cold->first[from], parts = cold->first[to] - cold->first[from];
    Part *part = more(side->parts, parts, sizeof *part);
    if (!part) return 0;
    if (parts) memcpy(part, cold->part + cold->first[from], parts * sizeof *part);
    for (uint32_t i = 0; i < count; i++) side->place[side->lines + i] = (uint32_t)(c->base + c->place[from + i] - m->base);
    for (uint32_t i = 0; i < count; i++) side->first[side->lines + i] = cold->first[from + i] + before;
    memcpy(side->mask + side->lines, c->mask + from, count);
    if (k) {
        for (uint32_t i = from; i < to; i++) words += count_words(c->mask[i]);
        memcpy(m->kept + side->words, c->kept + *kept, (uint64_t)words * 8);
        *kept += words;
    }
    side->words += words;
    side->lines += count;
    return 1;
}
typedef struct Whole { uint64_t word[8], known; } Whole;
static void puts_part(Room *room, uint64_t looks, uint32_t whose) {
    Part *parts = AT(*room, Part);
    for (uint64_t i = room->used; i && (parts[i - 1].whose & ~LEADING) == (whose & ~LEADING); i--) if (parts[i - 1].whose == whose) { parts[i - 1].looks |= looks; return; }
    parts[room->used++] = (Part){looks, whose};
}
static void applies(List *l, Whole *whole, const Change *change) {
    Part *parts = AT(l->parts, Part);
    if (change->kind & (REMOVES | REMOVES_ALL)) {
        uint64_t to = 0;
        for (uint64_t i = 0; i < l->parts.used; i++) if (!(change->kind & REMOVES_ALL) && (parts[i].whose & ~LEADING) != change->piece) parts[to++] = parts[i];
        l->parts.used = to;
        if (change->kind & REMOVES_ALL) *whole = (Whole){0};
        return;
    }
    int is_right = 1;
    for (uint32_t w = 0; w < 8; w++) {
        uint8_t some = (uint8_t)(change->looks >> w * 8), known = (uint8_t)(whole->known >> w * 8) & some;
        if (!some) continue;
        uint64_t word = looked_at(change->bytes, change->looks, w);
        if (change->kind & FILLS) { whole->word[w] = word; continue; }
        if ((whole->word[w] ^ word) & whole_bytes(known)) {
            if (is_right) doubts_place(l, change->piece, (change->key & ((1ull << SHELF) - 1)) * LINE + w * 8, whole->word[w], word, LIST_TWO_READINGS);
            is_right = 0;
        }
        whole->word[w] = (whole->word[w] & ~whole_bytes(some & ~known)) | (word & whole_bytes(some & ~known));
    }
    if (change->kind & FILLS) return;
    whole->known |= change->looks;
    if (!is_right) { doubts(l, change->piece); AT(l->base, uint8_t)[change->piece] = LOOKED; }
    puts_part(&l->parts, change->looks, change->piece | (change->kind & LEADS ? LEADING : 0));
}
static int makes_line(Maker *m, uint64_t key, const Chunk *c, uint32_t line, const uint64_t *kept, const Change *change, const Change *end) {
    List *l = m->l;
    Whole whole = {0};
    uint64_t looks = 0, any = 0;
    l->parts.used = 0;
    const Cold *cold = c ? c->cold : NULL;
    if (!room_for(&l->parts, (uint64_t)(end - change) + (line == NONE ? 0 : cold->first[line + 1] - cold->first[line]), sizeof(Part))) return 0;
    if (line != NONE) {
        for (uint32_t i = cold->first[line]; i < cold->first[line + 1]; i++) {
            whole.known |= cold->part[i].looks;
            if (!l->has_dead || !is_dead(l, cold->part[i].whose & ~LEADING)) AT(l->parts, Part)[l->parts.used++] = cold->part[i];
        }
        if (line < c->filled) for (uint32_t w = 0; w < 8; w++) if (c->mask[line] >> w & 1) whole.word[w] = *kept++;
    }
    for (; change < end; change++) if (change->piece == NONE || !is_dead(l, change->piece)) applies(l, &whole, change);
    for (uint64_t i = 0; i < l->parts.used; i++) looks |= AT(l->parts, Part)[i].looks;
    if (!looks) return 1;
    uint32_t mask = words_of(looks);
    for (uint32_t w = 0; w < 8; w++) if (mask >> w & 1) any |= whole.word[w];
    if (!lines_of(m)) m->base = key;
    Side *side = &m->side[any != 0];
    Part *part = more(side->parts, l->parts.used, sizeof *part);
    if (!part) return 0;
    side->place[side->lines] = (uint32_t)(key - m->base);
    side->mask[side->lines] = (uint8_t)mask;
    side->first[side->lines++] = (uint32_t)(side->parts->used - l->parts.used);
    memcpy(part, l->parts.at, l->parts.used * sizeof *part);
    if (any) for (uint32_t w = 0; w < 8; w++) if (mask >> w & 1) m->kept[side->words++] = whole.word[w];
    return 1;
}
static uint64_t key_of(const Chunk *c, uint32_t line, uint32_t end) { return line < end ? c->base + c->place[line] : UINT64_MAX; }
static uint32_t lines_before(const Chunk *c, uint32_t from, uint32_t to, uint64_t key) {
    while (from < to) { uint32_t half = (from + to) / 2; if (c->base + c->place[half] < key) from = half + 1; else to = half; }
    return from;
}
static int merges(Maker *m, const Chunk *c, int is_dead_here, const Change *change, const Change *end) {
    uint32_t filled = c ? c->filled : 0, lines = c ? c->lines : 0, with = 0, without = filled, kept = 0;
    uint64_t most = lines_of(m) + lines + (uint64_t)(end - change);
    m->limit = most > MOST ? FULL : MOST;
    while (with < filled || without < lines || change < end) {
        uint64_t key = key_of(c, with, filled), other = key_of(c, without, lines);
        uint32_t line = other < key ? without : with;
        if (other < key) key = other;
        uint64_t until = change < end ? change->key : UINT64_MAX;
        if (!is_dead_here && c && key < until) {
            if (lines_of(m) && (lines_of(m) >= m->limit || key >> SHELF != m->base >> SHELF || key - m->base > UINT32_MAX) && !flushes(m)) return 0;
            if (!lines_of(m)) m->base = key;
            uint64_t cap = m->base + (uint64_t)UINT32_MAX + 1;
            if (cap < m->base) cap = UINT64_MAX;
            uint64_t lim = until < cap ? until : cap;
            if ((lim >> SHELF) != (m->base >> SHELF)) lim = ((m->base >> SHELF) + 1) << SHELF;
            uint32_t to_with = lines_before(c, with, filled, lim);
            uint32_t to_without = lines_before(c, without, lines, lim);
            uint32_t span = (to_with - with) + (to_without - without);
            if (span && lines_of(m) + span <= m->limit) {
                if (!brings(m, 1, c, with, to_with, &kept) || !brings(m, 0, c, without, to_without, &kept)) return 0;
                with = to_with;
                without = to_without;
                continue;
            }
        }
        if (change < end && change->key < key) { key = change->key; line = NONE; }
        if (lines_of(m) && (lines_of(m) >= m->limit || key >> SHELF != m->base >> SHELF || key - m->base > UINT32_MAX) && !flushes(m)) return 0;
        const Change *last = change;
        while (last < end && last->key == key) last++;
        if (!makes_line(m, key, c, line, c ? c->kept + kept : NULL, change, last)) return 0;
        change = last;
        if (line == NONE) continue;
        if (line < filled) { kept += count_words(c->mask[line]); with++; } else without++;
    }
    return 1;
}
static Change *in_order(List *l) {
    enum { DIGIT = 11, PLACES = 1 << DIGIT };
    uint32_t counts[PLACES];
    uint64_t n = l->changes.used, other = 0;
    Change *a = AT(l->changes, Change), *b = anew(&l->sorted, n, sizeof *b);
    if (!b) return NULL;
    for (uint64_t i = 1; i < n; i++) other |= a[i].key ^ a[0].key;
    for (uint32_t shift = 0; shift < 64 && other >> shift; shift += DIGIT) {
        if (!(other >> shift & (PLACES - 1))) continue;
        memset(counts, 0, sizeof counts);
        for (uint64_t i = 0; i < n; i++) counts[a[i].key >> shift & (PLACES - 1)]++;
        for (uint32_t i = 0, sum = 0; i < PLACES; i++) { uint32_t some = counts[i]; counts[i] = sum; sum += some; }
        for (uint64_t i = 0; i < n; i++) b[counts[a[i].key >> shift & (PLACES - 1)]++] = a[i];
        Change *c = a; a = b; b = c;
    }
    return a;
}
static int has_dead_part(const List *l, const Chunk *c) {
    if (c->base >> SHELF) return is_dead(l, (uint32_t)(c->base >> SHELF) - 1);
    const Cold *cold = c->cold;
    for (uint32_t i = 0; i < cold->parts; i++) if (is_dead(l, cold->part[i].whose & ~LEADING)) return 1;
    return 0;
}
static int makes_table(List *l, const Table *old) {
    Table *table = take_from(l, 0, sizeof *table + l->slots.used * sizeof(Slot));
    if (!table) return 0;
    table->count = (uint32_t)l->slots.used;
    table->lines = l->lines;
    memcpy(table->slot, l->slots.at, l->slots.used * sizeof(Slot));
    for (uint64_t i = 0; i < l->going.used; i++) retire_chunk(l, AT(l->going, Chunk *)[i]);
    l->going.used = 0;
    if (old) retire(l, &l->table->held);
    l->table = table;
    return 1;
}
static int lets_go(List *l, Slot *slot) {
    Chunk *c = slot->chunk;
    Held *held = &c->held;
    held->retired = l->number;
    if (c->cold) c->cold->held.retired = l->number;
    l->lines -= c->lines;
    if (is_seen(l, held)) {
        Chunk **going = more(&l->going, 1, sizeof *going);
        if (going) *going = c;
        return going != NULL;
    }
    if (c->cold) put_back(l, &c->cold->held);
    put_back(l, held);
    slot->chunk = NULL;
    return 1;
}
static int makes(List *l) {
    static Maker maker;
    const Table *old = l->table;
    uint64_t n = l->changes.used;
    l->slots.used = l->fresh.used = l->going.used = 0;
    l->lines = old ? old->lines : 0;
    if (!n && !l->has_dead) return 1;
    const Change *change = in_order(l), *end = change + n;
    uint32_t count = old ? old->count : 0;
    if (!change) return 0;
    maker.l = l;
    maker.side[0].parts = &l->parts_without;
    maker.side[1].parts = &l->parts_with;
    empties(&maker);
    l->entries += (uint32_t)n;
    for (uint32_t s = 0; s < count || change < end; s++) {
        uint32_t until = l->has_dead || lines_of(&maker) || s >= count ? s : change < end ? slot_from(old, change->key + 1) : count;
        if (until > s + 1 || (until > s && change == end)) {
            uint32_t some = until - s - (change < end);
            Slot *slot = more(&l->slots, some, sizeof *slot);
            if (!slot) return 0;
            memcpy(slot, old->slot + s, some * sizeof *slot);
            s += some - 1;
            continue;
        }
        const Chunk *c = s < count ? old->slot[s].chunk : NULL, *next = s + 1 < count ? old->slot[s + 1].chunk : NULL;
        const Change *last = change;
        while (last < end && (!next || last->key < old->slot[s + 1].first)) last++;
        int is_dead_here = c && l->has_dead && has_dead_part(l, c);
        if (last > change && last < end && count) {
            uint32_t after = slot_from(old, last->key + 1);
            fetches(old->slot[after ? after - 1 : 0].chunk, 4 * KB);
        }
        if (c && last == change && !lines_of(&maker) && !is_dead_here) {
            Slot *slot = more(&l->slots, 1, sizeof *slot);
            if (!slot) return 0;
            *slot = old->slot[s];
            continue;
        }
        if (!merges(&maker, c, is_dead_here, change, last)) return 0;
        if (c && !lets_go(l, &l->table->slot[s])) return 0;
        change = last;
        if (lines_of(&maker) && lines_of(&maker) < LEAST && next && next->base >> SHELF == maker.base >> SHELF && lines_of(&maker) + next->lines <= MOST && next->base - maker.base < UINT32_MAX / 2) continue;
        if (!flushes(&maker)) return 0;
    }
    if (!makes_table(l, old)) return 0;
    l->changes.used = 0;
    for (uint64_t b = 0; l->has_dead && b < l->blocks.used; b++) if ((AT(l->blocks, uint8_t)[b] & STATE) == DEAD) AT(l->blocks, uint8_t)[b] = FREE;
    l->has_dead = 0;
    clear_limbo(l);
    return 1;
}
static void frees_slabs(char *slab) { for (char *next; slab; slab = next) { next = *(char **)slab; pages_give(slab, SLAB); } }
static int pool_loose(const Pool *p) { return p->slab_count >= 8 && p->used * 4 <= p->slab_count * SLAB * 3; }
static void packs(List *l) {
    if (!l->table || (!pool_loose(&l->pools[0]) && !pool_loose(&l->pools[1])) || l->limbo || list_inside(l)) return;
    const List before = *l;
    const Table *old = l->table;
    memset(l->pools, 0, sizeof l->pools);
    l->slots.used = l->fresh.used = 0;
    int has_room = 1;
    for (uint32_t s = 0; has_room && s < old->count; s++) {
        const Chunk *c = old->slot[s].chunk;
        const Cold *oc = c->cold;
        Slot *slot = more(&l->slots, 1, sizeof *slot);
        Cold **saved = more(&l->fresh, 1, sizeof *saved);
        Chunk *to = !slot || !saved || c->held.size > KINDS * KB ? (Chunk *)c : take_from(l, 0, c->held.size);
        Cold *cto = !slot || !saved || !to || oc->held.size > KINDS * KB ? (Cold *)oc : take_from(l, 1, oc->held.size);
        if (!slot || !saved || !to || !cto) { has_room = 0; break; }
        *saved = (Cold *)oc;
        *slot = (Slot){old->slot[s].first, to};
        if (cto != oc) {
            ptrdiff_t cmove = (char *)cto - (char *)oc;
            Held own = cto->held;
            memcpy(cto, oc, oc->held.size);
            cto->held = own;
            cto->first = (uint32_t *)((char *)cto->first + cmove);
            cto->part = (Part *)((char *)cto->part + cmove);
        }
        if (to != c) {
            ptrdiff_t move = (char *)to - (char *)c;
            Held own = to->held;
            memcpy(to, c, c->held.size);
            to->held = own;
            to->place = (uint32_t *)((char *)to->place + move);
            to->mask += move;
            to->kept = (uint64_t *)((char *)to->kept + move);
        }
        to->cold = cto;
    }
    if (has_room && makes_table(l, NULL)) {
        if (old->held.size > KINDS * KB) put_back(l, (Held *)&before.table->held);
        frees_slabs(before.pools[0].slabs);
        frees_slabs(before.pools[1].slabs);
        return;
    }
    frees_slabs(l->pools[0].slabs);
    frees_slabs(l->pools[1].slabs);
    for (uint32_t s = 0; s < l->fresh.used; s++) if (old->slot[s].chunk->held.size > KINDS * KB) old->slot[s].chunk->cold = AT(l->fresh, Cold *)[s];
    l->fresh.used = 0;
    l->pools[0] = before.pools[0];
    l->pools[1] = before.pools[1];
    l->table = before.table;
}
static int builds(List *l) {
    if (makes(l)) return 1;
    for (uint64_t i = 0; i < l->fresh.used; i++) {
        Chunk *c = AT(l->fresh, Chunk *)[i];
        if (c->cold) put_back(l, &c->cold->held);
        put_back(l, &c->held);
    }
    l->fresh.used = l->slots.used = 0;
    return 0;
}
void list_joins(List *l) {
    enum { OF_AN_HOUR = 1 << 20 };
    l->entries = l->made = l->is_open = 0;
    if (l->is_unsettled && !keeps(l)) loses_all(l);
    loosens(l);
    if (!builds(l)) loses_all(l);
    clear_limbo(l);
    packs(l);
    Room *rooms[] = {&l->changes, &l->sorted, &l->mine, &l->diffs, &l->pairs};
    for (uint32_t i = 0; i < 5; i++) if (rooms[i]->has > OF_AN_HOUR) give(rooms[i]);
}
void list_facts(const List *l, uint64_t *out, size_t count) {
    uint64_t rooms = 0;
    const Room *all = &l->base;
    for (uint32_t i = 0; i < ROOMS; i++) rooms += all[i].has;
    uint64_t slabs = (l->pools[0].slab_count + l->pools[1].slab_count) * SLAB;
    uint64_t facts[LIST_FACTS] = {l->table ? l->table->lines : 0, l->compared, l->differed, l->gone, l->entries, l->made, l->doubted, l->bytes + slabs + rooms, l->table ? l->table->count : 0};
    for (size_t i = 0; i < count && i < LIST_FACTS; i++) out[i] = facts[i];
}
uint64_t list_places(List *l, ListDoubt *out, size_t count) {
    uint64_t all = l->doubted_at.used;
    if (all > count) return all;
    if (all) memcpy(out, l->doubted_at.at, all * sizeof *out);
    l->doubted_at.used = 0;
    return all;
}
uint64_t list_doubts(List *l, const uint32_t *blocks, size_t count) {
    uint64_t all = 0;
    for (size_t i = 0; i < count; i++) { all += AT(l->doubts, uint32_t)[blocks[i]]; AT(l->doubts, uint32_t)[blocks[i]] = 0; }
    return all;
}

static void frees(List *l) {
    loses_all(l);
    clear_limbo(l);
    frees_slabs(l->pools[0].slabs);
    frees_slabs(l->pools[1].slabs);
    Room *all = &l->base;
    for (uint32_t i = 0; i < ROOMS; i++) give(&all[i]);
    pages_give(l, sizeof *l);
}
void list_closes(List *l) {
    if (!l || list_inside(l)) return;
    for (State *s = states; s; s = s->older) if (s->of == l) s->of = NULL;
    List **at = &lists;
    while (*at && *at != l) at = &(*at)->older;
    if (*at) *at = l->older;
    frees(l);
}
void list_closes_all(void) {
    atomic_store(&open_state, NULL);
    for (List *l = lists, *older; l; l = older) { older = l->older; list_closes(l); }
}
void list_ends(void) {
    list_closes_all();
    for (State **at = &states; *at;) {
        State *s = *at;
        if (atomic_load(&s->inside)) { at = &s->older; continue; }
        *at = s->older;
        give(&s->turns);
        pages_give(s, sizeof *s);
    }
}
#ifdef LIST_TIMED
void list_flushes(const List *l) {
    for (uint32_t s = 0; s < l->table->count; s++) {
        const Chunk *c = l->table->slot[s].chunk;
        for (uint64_t at = 0; at < c->held.size; at += LINE) _mm_clflush((const char *)c + at);
        for (uint64_t at = 0; at < c->cold->held.size; at += LINE) _mm_clflush((const char *)c->cold + at);
    }
}
uint64_t list_holds(const List *l, uint32_t piece, uint64_t line, uint8_t *bytes, uint32_t *is_loose) {
    uint64_t key = shelf_of(l, piece) | line, looks = 0;
    uint32_t s = l->table ? slot_from(l->table, key + 1) : 0, kept = 0;
    *is_loose = AT(l->base, uint8_t)[piece] == LOOKED;
    memset(bytes, 0, LINE);
    if (!s) return 0;
    const Chunk *c = l->table->slot[s - 1].chunk;
    const Cold *cold = c->cold;
    for (uint32_t i = 0; i < c->lines; i++) {
        uint32_t some = i < c->filled ? count_words(c->mask[i]) : 0;
        if (c->base + c->place[i] == key) {
            for (uint32_t w = 0, k = kept; some && w < 8; w++) if (c->mask[i] >> w & 1) memcpy(bytes + w * 8, &c->kept[k++], 8);
            for (uint32_t n = cold->first[i]; n < cold->first[i + 1]; n++) if ((cold->part[n].whose & ~LEADING) == piece) looks |= cold->part[n].looks;
        }
        kept += some;
    }
    return looks;
}
void list_shows(const List *l) {
    printf("%.1f MB hot (%llu slabs) + %.1f MB cold (%llu slabs), %.1f MB outside; rooms, KB:",
        l->pools[0].used / 1e6, (unsigned long long)l->pools[0].slab_count,
        l->pools[1].used / 1e6, (unsigned long long)l->pools[1].slab_count, l->bytes / 1e6);
    for (uint32_t i = 0; i < ROOMS; i++) printf(" %llu", (unsigned long long)(&l->base)[i].has / KB);
    puts("");
}
#endif
