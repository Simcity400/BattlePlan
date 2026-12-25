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

void core_explain(uint32_t cause, const uint8_t *text, size_t length) {
    fprintf(stderr, "a callback refused (%u): %.*s\n", cause, (int)length, (const char *)text);
    exit(3);
}
void core_event(Event *event) {
    if (count == ROOM) { fprintf(stderr, "too many events in one hour\n"); exit(3); }
    event->number = ++numbered;
    event->thread = caller;
    event->world = 1;
    told[count++] = *event;
}
uint64_t core_passed(uint32_t which) { return which < 17 ? passed[which] : 0; }
uint64_t core_world_now(void) { return 1; }
uint32_t core_has_stopped(void) { return 0; }
static uint32_t closing;
uint32_t core_reading_now(void) { return closing; }
void cp_shut(uint32_t number) { closing = number; }
void core_wait_until_read(uint32_t closing) { (void)closing; }
uint32_t core_is_watched(uint32_t table) { (void)table; return 1; }
uint32_t core_family_refused(uint32_t family) { (void)family; return 0; }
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

/* The game's memory, laid at the addresses that it had. */
#ifdef _WIN32
#include <windows.h>
enum { BLOCK = 1 << 16, PLACES = 1 << 17 };
typedef struct Block { uint64_t number; uint8_t *known, *foreseen; uint32_t *turn; } Block;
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
    if (++held > PLACES / 2) return NULL;
    block->number = number;
    block->known = calloc(1, BLOCK / 8);
    block->foreseen = calloc(1, BLOCK / 8);
    if (!block->known || !block->foreseen || (uint64_t)VirtualAlloc((void *)(number * BLOCK), BLOCK, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) != number * BLOCK) return NULL;
    if (poison) memset((void *)(number * BLOCK), (int)poison, BLOCK);
    return block;
}
/* Bytes that somebody will read later on hold what he will find, until then. */
uint32_t cp_foresee(uint64_t address, const uint8_t *changes, size_t length) {
    for (size_t done = 0; done < length; done++) {
        uint64_t here = address + done, byte = here % BLOCK;
        Block *block = laid(here / BLOCK, 0);
        if (!block) return 0;
        uint8_t bit = (uint8_t)(1 << byte % 8);
        if (block->foreseen[byte / 8] & bit) continue;
        block->foreseen[byte / 8] |= bit;
        *(uint8_t *)here = changes[done];
    }
    return 1;
}
/* Words that today's app has seen in a register on their way into the game's memory, and what the trace takes to lie there. */
enum { WORDS = 4096 };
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
/* What is laid at an address is XORed onto what was there, and stands for itself where nothing was. What nobody ever read holds `poison`. */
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
/* How many of the bytes there somebody has read. */
uint64_t cp_known(uint64_t address, uint64_t length) {
    uint64_t sum = 0;
    for (uint64_t here = address; here < address + length; here++) {
        Block *block = block_of(here / BLOCK);
        sum += block->known && block->known[here % BLOCK / 8] >> here % 8 & 1;
    }
    return sum;
}

/* Reads that touch bytes nobody ever read, since the last question: how many, and the first of them. */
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

/* What the guarded reads tell of themselves once `wrong.py plant` has put calls into them. */
static uint64_t counted[3];
static uint32_t turn = 1;
void cp_read(uint64_t address, uint64_t length) {
    if (!length || !address || address >> 47) return;
    counted[0]++;
    counted[1] += length;
    for (uint64_t line = address / 64; line <= (address + length - 1) / 64; line++) {
        Block *block = block_of(line * 64 / BLOCK);
        if (!block->known) continue;
        if (!block->turn) block->turn = calloc(BLOCK / 64, sizeof *block->turn);
        if (!block->turn || block->turn[line % (BLOCK / 64)] == turn) continue;
        block->turn[line % (BLOCK / 64)] = turn;
        counted[2]++;
    }
}
void cp_counted(uint64_t *out, size_t room) {
    if (room < 3) return;
    memcpy(out, counted, sizeof counted);
    memset(counted, 0, sizeof counted);
    turn++;
}
#endif
