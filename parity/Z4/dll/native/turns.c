#include "core.h"
#include "beside.h"
#include <stdlib.h>

// From SIDES on: our work beside the game, in each of the ways of beside.c.
enum { READS, NOTHING, LINES, BESIDE, DEAF, AUDIT, STAMP, BARE, SIDES, KINDS = SIDES + SIDE_WAYS };
enum { MOST_PLAYED = 32, SIDE_MS = 10 };
// What is played in turn, as numbers, a kind as often as it stands there: BATTLEPLAN_TURNS. How much work stands beside the game, in milliseconds of a processor that nobody else uses: BATTLEPLAN_TURN_MS.
static u32 played[MOST_PLAYED] = {NOTHING, NOTHING, SIDES + SIDE_NORMAL, SIDES + SIDE_IDLE}, plays = 4, side_ms = SIDE_MS;
static void read_wishes(void) {
    char text[256];
    DWORD length = GetEnvironmentVariableA("BATTLEPLAN_TURNS", text, sizeof text);
    if (length && length < sizeof text) {
        plays = 0;
        for (char *at = text, *end; *at && plays < MOST_PLAYED; at = *end ? end + 1 : end) {
            u32 kind = (u32)strtoul(at, &end, 10);
            if (end == at) break;
            if (kind > READS && kind < KINDS) played[plays++] = kind;
        }
        if (!plays) played[plays++] = NOTHING;
    }
    length = GetEnvironmentVariableA("BATTLEPLAN_TURN_MS", text, sizeof text);
    if (length && length < sizeof text && strtoul(text, NULL, 10)) side_ms = (u32)strtoul(text, NULL, 10);
}
static int plays_beside(void) { for (u32 i = 0; i < plays; i++) if (played[i] >= SIDES) return 1; return 0; }
enum { READ_FIRST = 48, NOTED = 40, ROOM = 1u << 22, BESIDE_MS = 20, DAY = 24, ROUND = 100 };
int32_t sys_read_64(u64 address, u64 *to);

typedef struct Turned { u64 hour, kind, cycles, ticks, behind, side; } Turned;
static SRWLOCK lock = SRWLOCK_INIT;
static Turned *turned;
static size_t count, room;
static _Atomic(u32) kind_now, notes;
_Atomic(u32) core_deaf;
static _Atomic(u64) *noted, behind_now;
static _Atomic(u32) game_on = CORE_NOBODY;
// The hour behind which the last turn stood, and whether that has begun whatever it does. An hour that ended too soon for its turn counts for none.
static _Atomic(i64) turn_behind = NO_HOUR;
static _Atomic(u32) has_begun;
static _Atomic(u64) usual_hour, moved_at;
static u64 *lines, line_count, begun_tsc, begun_ticks, hours_read;
static u32 order[MOST_PLAYED], left;
static volatile u64 sink;

// 0: today's way through a hook. 1: straight on. Else where in its own block a thread keeps the cursor of its ring (stamps.S, and the front of a tap's bridge).
__declspec(align(64)) _Atomic(u32) core_stamp;
static u32 cursor_at;
static DWORD slot = TLS_OUT_OF_INDEXES;
extern const u64 core_stamps[];
void core_stamps_begin(void) {
    enum { NEAR_SLOTS = 64, NEAR_AT = 0x1480 };
    slot = TlsAlloc();
    cursor_at = slot < NEAR_SLOTS ? NEAR_AT + 8 * slot : 0;
}
void core_stamp_ring(void) {
    enum { RING = 0x10000, BEHIND = 0x1000 };
    if (cursor_at && !TlsGetValue(slot)) TlsSetValue(slot, VirtualAlloc(NULL, RING + BEHIND, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE));
}
#ifdef REHEARSAL
// For the made-up game: this kind of turn from now on, and where the cursor of the thread that asks stands.
__declspec(dllexport) u64 core_turn_to(u32 kind) {
    atomic_store(&core_deaf, kind == DEAF || kind == STAMP || kind == BARE);
    atomic_store(&core_stamp, kind == STAMP ? cursor_at : kind == BARE);
    return cursor_at ? (u64)TlsGetValue(slot) : 0;
}
#endif
#ifdef REHEARSAL
// For the made-up game: of the hours of one kind, how many there were (0), how much of their work was done in the mean (1, in thousandths), and in how many of them something was used (2).
__declspec(dllexport) u64 core_turn_sum(u32 kind, u32 what) {
    enum { DONE_AT = 24, USED_AT = 34, THOUSAND = 1024 };
    u64 hours = 0, done = 0, used = 0;
    AcquireSRWLockExclusive(&lock);
    for (size_t i = 0; i < count; i++) if (turned[i].kind == kind) { hours++; done += turned[i].side >> DONE_AT & (THOUSAND - 1); used += turned[i].side >> USED_AT != 0; }
    ReleaseSRWLockExclusive(&lock);
    return what == 0 ? hours : what == 1 ? (hours ? done / hours : 0) : used;
}
#endif
u64 core_stamped(u32 hook, u64 entry) { return core_stamps[hook] ? core_stamps[hook] : entry; }

static u64 ticks(void) { LARGE_INTEGER t; QueryPerformanceCounter(&t); return (u64)t.QuadPart; }

void engine_note_lines(u64 address, u64 length) {
    if (!atomic_load_explicit(&notes, memory_order_acquire) || !length) return;
    for (u64 line = address >> 6; line <= (address + length - 1) >> 6; line++) {
        for (u64 at = line * 0x9E3779B97F4A7C15u >> 42;; at = (at + 1) % ROOM) {
            u64 there = 0;
            if (atomic_compare_exchange_strong(&noted[at], &there, line) || there == line) break;
        }
    }
}
static int by_address(const void *a, const void *b) { u64 x = *(const u64 *)a, y = *(const u64 *)b; return (x > y) - (x < y); }
void core_turn_noted(void) {
    if (!atomic_exchange(&notes, 0)) return;
    for (u64 at = 0; at < ROOM; at++) if (atomic_load(&noted[at])) ((u64 *)noted)[line_count++] = atomic_load(&noted[at]) << 6;
    lines = (u64 *)noted;
    qsort(lines, line_count, sizeof *lines, by_address);
    read_wishes();
    if (!plays_beside()) return;
    enum { WORDS = 8 };
    u64 *rows = malloc(line_count * WORDS * sizeof *rows + 1), word;
    for (u64 i = 0; rows && i < line_count * WORDS; i++) rows[i] = sys_read_64(lines[i / WORDS] + i % WORDS * sizeof word, &word) ? word : 0;
    if (!rows || !side_open((const uint8_t *)rows, line_count * WORDS * sizeof *rows, side_ms)) { plays = 1; played[0] = NOTHING; }
    free(rows);
}

static u32 next_kind(void) {
    static u64 chance = 0x2545F4914F6CDD1Du;
    if (!left) for (u32 i = 0; i < plays; i++) order[left++] = played[i];
    chance ^= chance << 13; chance ^= chance >> 7; chance ^= chance << 17;
    u32 at = (u32)(chance % left), kind = order[at];
    order[at] = order[--left];
    return kind;
}
u32 core_turn(i64 hour) {
    if (hour == NO_HOUR) return READS;
    if (hours_read < READ_FIRST || !lines || (plays_beside() && !side_ready())) {
        i64 of_day = hour % DAY;
        if (++hours_read >= NOTED && !lines && of_day > 1 && of_day < DAY - 1 && (noted || (noted = calloc(ROOM, sizeof *noted)))) atomic_store(&notes, 1);
        return READS;
    }
    u32 kind = next_kind();
    u64 since = ticks(), sum = 0, word;
    if (kind == LINES) for (u64 i = 0; i < line_count; i++) if (sys_read_64(lines[i], &word)) sum += word;
    sink = sum;
    int is_quiet = kind == DEAF || kind == STAMP || kind == BARE;
    atomic_store(&core_deaf, is_quiet);
    atomic_store(&core_stamp, kind == STAMP && cursor_at ? cursor_at : kind == BARE);
    if (kind == STAMP && !cursor_at) kind = READS;
    atomic_store(&behind_now, ticks() - since);
    atomic_store(&has_begun, 0);
    atomic_store(&kind_now, kind);
    atomic_store(&turn_behind, hour);
    return kind;
}
static void turn_beside(u32 kind) {
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    u64 since = ticks(), sum = 0, word;
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
    if (kind >= SIDES) { side_begin(kind - SIDES, atomic_load(&game_on), atomic_load(&usual_hour)); return; }
    if (kind == AUDIT) {
        static u64 next;
        for (u64 i = 0; i < line_count / ROUND + 1; i++, next = (next + 1) % line_count) if (sys_read_64(lines[next], &word)) sum += word;
        sink = sum;
    }
    if (kind != BESIDE) return;
    for (u64 i = 0; ticks() - since < (u64)second.QuadPart / 1000 * BESIDE_MS; i++) sum += i * sum + 1;
    sink = sum;
}
void core_turn_beside(u32 kind) {
    turn_beside(kind);
    atomic_store(&has_begun, 1);
}
void core_turns_end(void) { side_close(); }
void core_turn_batch(void) { side_batch(); }
void core_turn_update(void) { side_update(); }
// In one number: whether it was played, how long it took, how much of it was done, and what it has used.
static u64 in_one(const Side *side) {
    enum { WHY = 2, OVER = 22, DONE = 10, USED = 22, PER_MICROSECOND = 1000000, SHIFT = 10 };
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    u64 over = side->over * PER_MICROSECOND / (u64)second.QuadPart, used = side->cycles >> SHIFT;
    u64 most_over = (1ull << OVER) - 1, most_used = (1ull << USED) - 1;
    return (((used < most_used ? used : most_used) << DONE | side->permille) << OVER | (over < most_over ? over : most_over)) << WHY | side->why_not;
}
void core_turn_hour_ends(i64 hour) {
    static DWORD thread;
    static u64 cycles, at;
    u64 now_cycles, now_at = ticks();
    Side side = {0};
    side_end(&side);
    atomic_store(&game_on, GetCurrentProcessorNumber());
    atomic_store(&moved_at, now_at);
    if (at) atomic_store(&usual_hour, (atomic_load(&usual_hour) * 7 + now_at - at) / 8);
    if (!QueryThreadCycleTime(GetCurrentThread(), &now_cycles)) return;
    AcquireSRWLockExclusive(&lock);
    if (count == room) {
        size_t more = room ? 2 * room : 4096;
        Turned *larger = realloc(turned, more * sizeof *turned);
        if (larger) { turned = larger; room = more; }
    }
    if (!begun_tsc) { begun_tsc = __rdtsc(); begun_ticks = now_at; }
    int has_turn = atomic_load(&has_begun) && atomic_load(&turn_behind) + 1 == hour;
    if (thread == GetCurrentThreadId() && has_turn && atomic_load(&kind_now) && count < room)
        turned[count++] = (Turned){(u64)hour, atomic_load(&kind_now), now_cycles - cycles, now_at - at, atomic_load(&behind_now), in_one(&side)};
    thread = GetCurrentThreadId();
    cycles = now_cycles;
    at = now_at;
    ReleaseSRWLockExclusive(&lock);
}
u64 core_turns(u64 *out, size_t most) {
    LARGE_INTEGER second;
    QueryPerformanceFrequency(&second);
    // The list is long and the status is written every second: it is told when the game stands still.
    if (ticks() - atomic_load(&moved_at) < (u64)second.QuadPart) return 0;
    AcquireSRWLockExclusive(&lock);
    u64 head[] = {(u64)second.QuadPart, __rdtsc() - begun_tsc, ticks() - begun_ticks, line_count};
    size_t whole = ARRAYSIZE(head) + count * (sizeof *turned / sizeof(u64));
    if (most >= whole) { memcpy(out, head, sizeof head); memcpy(out + ARRAYSIZE(head), turned, count * sizeof *turned); }
    ReleaseSRWLockExclusive(&lock);
    return whole;
}
