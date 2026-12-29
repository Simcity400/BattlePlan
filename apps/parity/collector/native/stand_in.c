#ifndef _WIN32
#define _GNU_SOURCE
#endif
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct Event { uint64_t number; uint32_t hook, thread; uint64_t fields[6], world; } Event;

enum { ROOM = 1 << 20 };
static Event told[ROOM];
static uint64_t count, numbered, passed[17];
static uint32_t caller;
static uint64_t world = 1;
void cp_world(uint64_t number) { world = number; }

void core_explain(uint32_t cause, const uint8_t *text, size_t length) {
    fprintf(stderr, "a callback refused (%u): %.*s\n", cause, (int)length, (const char *)text);
    exit(3);
}
void core_event(Event *event) {
    if (count == ROOM) { fprintf(stderr, "too many events in one hour\n"); exit(3); }
    event->number = ++numbered;
    event->thread = caller;
    event->world = world;
    told[count++] = *event;
}
uint64_t core_passed(uint32_t which) { return which < 17 ? passed[which] : 0; }
uint64_t core_world_now(void) { return world; }
uint32_t core_has_stopped(void) { return 0; }
static uint32_t closing;
uint32_t core_reading_now(void) { return closing; }
#ifndef _WIN32
#include <signal.h>
#include "../../../../pkg/collector/native/crew.h"
uint32_t sys_catch_begin(void);
void sys_catch_end(void);
uint32_t sys_reads_are_caught(uint32_t yes);
static CrewContext cp_ctx(void) { return (CrewContext){{0, 0}}; }
static uint32_t cp_ans(uint32_t crew, CrewDoor door, uint64_t job, const CrewContext *ctx) {
    (void)ctx;
    uint32_t before = sys_reads_are_caught(crew == CREW_READERS);
    uint32_t ans = door(job);
    sys_reads_are_caught(before);
    return ans;
}
static void cp_noop_u32(uint32_t crew) { (void)crew; }
static void cp_noop(void) {}
static const CrewRules cp_rules = {cp_ctx, cp_ans, cp_noop_u32, cp_noop_u32, cp_noop};
static int cp_caught, cp_unreset;
void cp_shut(uint32_t number) {
    closing = number;
    if (number) {
        if (!cp_unreset) {
            int sigs[2] = {SIGSEGV, SIGBUS};
            for (int i = 0; i < 2; i++) {
                struct sigaction sa;
                if (sigaction(sigs[i], NULL, &sa) == 0 && (sa.sa_flags & SA_RESETHAND)) {
                    sa.sa_flags &= ~SA_RESETHAND;
                    sigaction(sigs[i], &sa, NULL);
                }
            }
            cp_unreset = 1;
        }
        crew_rules(&cp_rules);
        if (!cp_caught && sys_catch_begin()) { sys_reads_are_caught(1); cp_caught = 1; }
    } else if (cp_caught) {
        sys_reads_are_caught(0);
        sys_catch_end();
        cp_caught = 0;
    }
}
#else
void cp_shut(uint32_t number) { closing = number; }
#endif
void cp_cold(void) {
    enum { LARGER_THAN_ANY = 160 << 20 };
    static volatile uint8_t *much;
    if (!much) much = calloc(1, LARGER_THAN_ANY);
    for (size_t at = 0; much && at < LARGER_THAN_ANY; at += 64) much[at]++;
}
void core_wait_until_read(uint32_t closing) { (void)closing; }
uint32_t core_is_watched(uint32_t table) { (void)table; return 1; }
static uint8_t refused[256];
static uint32_t refusals;
void cp_refuse(uint32_t family) { if (!refused[family]) refusals++; refused[family] = 1; }
uint32_t core_family_refused(uint32_t family) { return refused[family]; }
uint32_t core_refusals(void) { return refusals; }
uint64_t core_lapses(void) { return 0; }
void core_family_cause(uint32_t family, uint8_t *text, size_t room, uint64_t *length) { (void)family; (void)text; (void)room; *length = 0; }
const char *core_family_text(uint32_t family) { (void)family; return ""; }
uint32_t core_idle(uint32_t hook, uint32_t argument, int64_t offset, uint32_t what) { (void)hook; (void)argument; (void)offset; (void)what; return 1; }
uint32_t core_marks_open(uint32_t table, uint64_t rows) { (void)table; (void)rows; return 1; }
uint32_t core_marks_take(uint32_t table, uint64_t *words, size_t given) { (void)table; (void)words; (void)given; return 1; }
uint32_t core_exceptions(uint64_t *cpp, uint64_t *all) { *cpp = *all = 0; return 1; }

void cp_calls(uint32_t thread, const uint64_t *registers, size_t given) {
    caller = thread;
    memcpy(passed, registers, given * sizeof *registers);
}
uint64_t cp_events(void) { return count; }
uint64_t cp_take(Event *out, size_t room) {
    uint64_t taken = count < room ? count : room;
    memcpy(out, told, taken * sizeof *out);
    count = 0;
    return taken;
}

#ifdef _WIN32
#include <windows.h>
static int takes(uint64_t address, size_t length) { return (uint64_t)VirtualAlloc((void *)address, length, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) == address; }
#else
#include <sys/mman.h>
static int takes(uint64_t address, size_t length) { return (uint64_t)mmap((void *)address, length, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0) == address; }
#endif
enum { BLOCK = 1 << 16, PLACES = 1 << 17 };
typedef struct Block { uint64_t number; uint8_t *known, *foreseen; } Block;
static Block blocks[PLACES];
static uint64_t held;
typedef struct Before { uint64_t address; uint8_t value, was_known; } Before;
static Before *undo;
static uint64_t undone, undo_room;

static Block *block_of(uint64_t number) {
    uint64_t at = number * 0x9e3779b97f4a7c15u >> 47;
    while (blocks[at].known && blocks[at].number != number) at = (at + 1) % PLACES;
    return &blocks[at];
}
static Block *laid(uint64_t number, uint32_t poison) {
    Block *block = block_of(number);
    if (block->known) return block;
    if (held >= PLACES / 2) return NULL;
    uint8_t *known = calloc(1, BLOCK / 8);
    uint8_t *foreseen = calloc(1, BLOCK / 8);
    if (!known || !foreseen || !takes(number * BLOCK, BLOCK)) {
        free(known);
        free(foreseen);
        return NULL;
    }
    ++held;
    *block = (Block){number, known, foreseen};
    if (poison) memset((void *)(number * BLOCK), (int)poison, BLOCK);
    return block;
}
uint32_t cp_foresee(uint64_t address, const uint8_t *changes, size_t length) {
    for (size_t done = 0; done < length; done++) {
        uint64_t here = address + done, byte = here % BLOCK;
        Block *block = laid(here / BLOCK, 238);
        if (!block) return 0;
        uint8_t bit = (uint8_t)(1 << byte % 8);
        if (block->foreseen[byte / 8] & bit) continue;
        block->foreseen[byte / 8] |= bit;
        *(uint8_t *)here = changes[done];
    }
    return 1;
}
enum { WORDS = 65536 };
static struct { uint64_t address, base; } words[WORDS];
static uint32_t written;
uint32_t cp_put(uint64_t address, uint64_t value) {
    Block *block = block_of(address / BLOCK), *end = block_of((address + 7) / BLOCK);
    if (!block->known || !end->known || written == WORDS) return 0;
    words[written].address = address;
    memcpy(&words[written++].base, (void *)address, 8);
    memcpy((void *)address, &value, 8);
    return 1;
}
static void put_back(uint64_t address, uint64_t length) {
    for (uint32_t i = written; i-- > 0;) {
        if (words[i].address >= address + length || words[i].address + 8 <= address) continue;
        memcpy((void *)words[i].address, &words[i].base, 8);
        memmove(&words[i], &words[i + 1], (--written - i) * sizeof *words);
    }
}
uint32_t cp_lay(uint64_t address, const uint8_t *changes, size_t length, uint32_t poison, uint32_t is_late) {
    if (written) put_back(address, length);
    for (size_t done = 0; done < length;) {
        uint64_t here = address + done, number = here / BLOCK, at = here % BLOCK;
        size_t some = length - done < BLOCK - at ? length - done : BLOCK - at;
        Block *block = laid(number, poison);
        if (!block) return 0;
        uint8_t *to = (uint8_t *)(number * BLOCK);
        for (size_t i = 0; i < some; i++) {
            size_t byte = at + i;
            uint8_t bit = (uint8_t)(1 << byte % 8), known = block->known[byte / 8] & bit;
            if (is_late) {
                if (undone == undo_room) {
                    undo_room = undo_room ? undo_room * 2 : 4096;
                    undo = realloc(undo, undo_room * sizeof *undo);
                    if (!undo) return 0;
                }
                undo[undone++] = (Before){here + i, to[byte], known != 0};
            }
            to[byte] = known ? to[byte] ^ changes[done + i] : changes[done + i];
            block->known[byte / 8] |= bit;
        }
        done += some;
    }
    return 1;
}
void cp_take_back(void) {
    while (undone) {
        Before before = undo[--undone];
        Block *block = block_of(before.address / BLOCK);
        uint64_t byte = before.address % BLOCK;
        *(uint8_t *)before.address = before.value;
        if (!before.was_known) block->known[byte / 8] &= (uint8_t)~(1 << byte % 8);
    }
}
uint64_t cp_known(uint64_t address, uint64_t length) {
    uint64_t sum = 0;
    for (uint64_t here = address; here < address + length; here++) {
        Block *block = block_of(here / BLOCK);
        sum += block->known && block->known[here % BLOCK / 8] >> here % 8 & 1;
    }
    return sum;
}

enum { NOTED = 12 };
static uint64_t strange, first_strange[NOTED][3];
void cp_reads(uint64_t address, uint64_t length) {
    if (!length || address >> 47 || !address) return;
    uint64_t known = cp_known(address, length);
    if (known == length) return;
    if (strange < NOTED) {
        first_strange[strange][0] = address;
        first_strange[strange][1] = length;
        first_strange[strange][2] = known;
    }
    strange++;
}
uint64_t cp_strange(uint64_t *out, size_t room) {
    uint64_t all = strange;
    memcpy(out, first_strange, (room < NOTED * 3 ? room : NOTED * 3) * sizeof *out);
    memset(first_strange, 0, sizeof first_strange);
    strange = 0;
    return all;
}

enum { AHEAD = 1 << 18, HOOKS = 4096 };
static struct { uint64_t address; uint32_t length, hook; } ahead[AHEAD];
static struct { uint64_t reads, soon, late, address; } by_hook[HOOKS];
static uint32_t ahead_count, ahead_told, ahead_lost;
void cp_reads_ahead(uint32_t hook, uint64_t address, uint64_t length) {
    if (!length || address >> 47 || !address || hook >= HOOKS || cp_known(address, length) == length) return;
    if (ahead_count == AHEAD) { ahead_lost++; return; }
    ahead[ahead_count].address = address;
    ahead[ahead_count].length = (uint32_t)length;
    ahead[ahead_count++].hook = hook;
}
uint32_t cp_ahead(uint64_t *out, size_t room) {
    for (uint32_t i = 0; i < ahead_count; i++) {
        uint32_t hook = ahead[i].hook;
        by_hook[hook].reads++;
        if (cp_known(ahead[i].address, ahead[i].length) == ahead[i].length) by_hook[hook].soon++;
        else {
            by_hook[hook].late++;
            by_hook[hook].address = ahead[i].address;
        }
    }
    ahead_count = 0;
    if (ahead_lost) { fprintf(stderr, "too many reads ahead in one hour\n"); exit(3); }
    for (; room >= 5 && ahead_told < HOOKS; ahead_told++) {
        if (!by_hook[ahead_told].reads) continue;
        out[0] = ahead_told;
        memcpy(out + 1, &by_hook[ahead_told], sizeof by_hook[0]);
        memset(&by_hook[ahead_told++], 0, sizeof by_hook[0]);
        return 1;
    }
    ahead_told = 0;
    return 0;
}

enum { LABELS = 1024, ALL = LABELS - 2, NOBODY = LABELS - 1, SEEN = 1 << 24 };
static struct { uint64_t reads, bytes, lines, alone; } counted[LABELS];
static struct { uint64_t line; uint32_t hour; uint16_t is_first, has_more; } seen[SEEN];
static uint32_t label = NOBODY, counting = 1, told_label, places;
static uint32_t outer[64], depth;
void cp_label(uint64_t label_or_end) {
    if (label_or_end >> 62 & 1) label = outer[--depth % 64];
    else {
        outer[depth++ % 64] = label;
        label = (uint32_t)(label_or_end & (LABELS - 1));
    }
}
static void note(uint64_t line) {
    uint64_t at = line * 0x9e3779b97f4a7c15u >> 40, first = SEEN;
    for (; seen[at].hour == counting; at = (at + 1) % SEEN) {
        if (seen[at].line >> 10 != line) continue;
        if ((seen[at].line & (LABELS - 1)) == label) return;
        if (seen[at].is_first) first = at;
    }
    seen[at].line = line << 10 | label;
    seen[at].hour = counting;
    seen[at].is_first = first == SEEN;
    seen[at].has_more = 0;
    counted[label].lines++;
    if (++places > SEEN / 4 * 3) { fprintf(stderr, "too many lines in one hour\n"); exit(3); }
    if (first == SEEN) {
        counted[label].alone++;
        counted[ALL].reads++;
        counted[ALL].lines++;
    } else if (!seen[first].has_more) {
        seen[first].has_more = 1;
        counted[seen[first].line & (LABELS - 1)].alone--;
    }
}
void cp_read(uint64_t address, uint64_t length) {
    if (!closing || !length || !address || address >> 47) return;
    counted[label].reads++;
    counted[label].bytes += length;
    for (uint64_t line = address / 64; line <= (address + length - 1) / 64; line++) if (block_of(line * 64 / BLOCK)->known) note(line);
}
uint32_t cp_counted(uint64_t *out, size_t room) {
    for (; room >= 5 && told_label < LABELS; told_label++) {
        if (!counted[told_label].reads) continue;
        out[0] = told_label;
        memcpy(out + 1, &counted[told_label], sizeof counted[0]);
        memset(&counted[told_label++], 0, sizeof counted[0]);
        return 1;
    }
    told_label = 0;
    counting++;
    places = 0;
    return 0;
}

#ifdef _WIN32
typedef struct Counters { DWORD size, faults; SIZE_T most, now, u[6], private_bytes; } Counters;
__declspec(dllimport) BOOL WINAPI K32GetProcessMemoryInfo(HANDLE, Counters *, DWORD);
uint64_t cp_memory(void) {
    Counters all = {.size = sizeof all};
    HeapCompact(GetProcessHeap(), 0);
    return K32GetProcessMemoryInfo(GetCurrentProcess(), &all, sizeof all) ? all.private_bytes : 0;
}
#else
#include <malloc.h>
uint64_t cp_memory(void) {
    uint64_t there = 0;
    malloc_trim(0);
    FILE *file = fopen("/proc/self/statm", "r");
    if (!file) return 0;
    while (fgetc(file) > ' ') {}
    for (int c; (c = fgetc(file)) >= '0' && c <= '9';) there = there * 10 + (uint64_t)(c - '0');
    fclose(file);
    return there * 4096;
}
#endif
