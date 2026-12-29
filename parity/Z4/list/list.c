// list.c: the one list of the pictures' lines (pkg/collector/native/list.c) on made-up memory, and timed on the lines of a recorded hour.
//   list test ROUNDS [SEED]            pieces that change, go and come, memory given back, writers while the gate is shut, helpers stopped for an hour or for many: held against a plain look at every byte
//   list stopped ROUNDS                a helper is stopped in a job, the reader ends the pass and makes a larger list, the helper goes on (this crashed the prototype)
//   list hour FILE WAY SECONDS [HELPERS]   FILE: the pictures of a recorded hour
// Build: clang -O2 -o list.exe blood/parity/Z4/list/list.c blood/pkg/collector/native/list.c
#define _CRT_SECURE_NO_WARNINGS
#include "../../../pkg/collector/native/list.h"
#include <windows.h>
#include <intrin.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#pragma comment(lib, "synchronization")
typedef uint8_t u8; typedef uint32_t u32; typedef uint64_t u64;
enum { SAME = 1, COPIED, LOOKED };
void engine_guard_again(u64 at) { (void)at; }
static u64 dice = 7;
static u64 roll(void) { dice = dice * 0x5851f42d4c957f2dull + 0x14057b7ef767814full; return dice >> 24; }
static double now_us(void) { static LARGE_INTEGER hz; LARGE_INTEGER t; if (!hz.QuadPart) QueryPerformanceFrequency(&hz); QueryPerformanceCounter(&t); return t.QuadPart * 1e6 / hz.QuadPart; }
static _Atomic(u32) calls;
static DWORD WINAPI helper(void *of) { (void)of; for (u32 seen = 0, now;;) { while ((now = atomic_load(&calls)) == seen) WaitOnAddress(&calls, &seen, 4, INFINITE); seen = now; list_help(); } }
static void call_all(void) { atomic_fetch_add(&calls, 1); WakeByAddressAll(&calls); }
static HANDLE to_stop;
static u32 stops_after;
static void call_and_stop(void) { // the pass is open: somebody who helps loses his processor in the middle of it
    call_all();
    if (!to_stop) return;
    for (double since = now_us(); now_us() - since < stops_after;) _mm_pause();
    SuspendThread(to_stop);
    CONTEXT c = {.ContextFlags = CONTEXT_CONTROL};
    GetThreadContext(to_stop, &c);
}
static __declspec(noinline) void copies(u8 *to, const u8 *from, u32 length) { memcpy(to, from, length); }
static int reads(u8 *to, u64 from, u32 length) { __try { copies(to, (const u8 *)from, length); return 1; } __except (EXCEPTION_EXECUTE_HANDLER) { return 0; } }
static LONG WINAPI last_word(EXCEPTION_POINTERS *e) { printf("UNHANDLED %08lx at %llx, address %llx: the game would end here\n", e->ExceptionRecord->ExceptionCode, (u64)e->ExceptionRecord->ExceptionAddress - (u64)GetModuleHandle(NULL) + 0x140000000ull, (u64)e->ExceptionRecord->ExceptionInformation[1]); fflush(stdout); TerminateProcess(GetCurrentProcess(), 9); return 0; }

enum { MOST_READS = 60, PIECES = 1200, GAME = 6 << 20, PAGE = 4096, OF_A_BLOCK = 64 };
typedef struct Piece { ListSpan span[MOST_READS]; u8 look[MOST_READS], *bytes; u32 count, length, is_there, is_loose, was_asked; } Piece;
static Piece pieces[PIECES];
static u32 blocks[PIECES / OF_A_BLOCK + 1], piece_count;
static u8 *game;
static int in_turns(u32 i) { return i / OF_A_BLOCK % 5 == 4; }
static u32 number(u32 i) { return blocks[i / OF_A_BLOCK] * OF_A_BLOCK + i % OF_A_BLOCK; }
static void walks(Piece *to, const ListSpan *want, u32 count) { // what can't be read isn't kept
    to->bytes = malloc(MOST_READS * 300);
    to->count = to->length = 0;
    for (u32 i = 0; i < count; i++) {
        ListSpan span = want[i];
        span.start = to->length;
        if (!reads(to->bytes + to->length, span.address, span.length)) continue;
        int none = 1;
        for (u32 b = 0; b < span.length; b++) none &= !to->bytes[to->length + b];
        u8 look = span.address * 0x9e3779b97f4a7c15ull >> 62; // 0 taken, 1 looked at, 2 nothing there, 3 another reader's
        if (look == 2 && !none) look = 1;
        to->look[to->count] = look;
        to->span[to->count++] = span;
        to->length += span.length;
    }
}
static u32 wants(ListSpan *to, u32 most) {
    u32 count = roll() % most;
    u64 object = roll() % (GAME - 8192);
    for (u32 i = 0; i < count; i++) {
        u32 length = roll() % 10 == 0 ? 1 + roll() % 299 : 1u << roll() % 7;
        to[i] = (ListSpan){(u64)game + (roll() % 4 ? object + roll() % 700 : roll() % (GAME - 400)), 0, length};
    }
    return count;
}
static u8 verdict(const Piece *p) {
    static u8 now[400];
    u8 what = SAME;
    for (u32 i = 0; i < p->count; i++) {
        if (!reads(now, p->span[i].address, p->span[i].length)) return LOOKED;
        int other = 0;
        for (u32 b = 0; b < p->span[i].length; b++) other |= now[b] != (p->look[i] == 2 ? 0 : p->bytes[p->span[i].start + b]);
        if (other && p->look[i]) return LOOKED;
        if (other) what = COPIED;
    }
    return what;
}
static void tells(List *l, u32 i, const Piece *was, const Piece *is) {
    list_piece(l, number(i), was->span, was->count, was->look, was->count, was->bytes, was->length, is->span, is->count, is->look, is->count, is->bytes, is->length);
}
static int by_number(const void *a, const void *b) { u64 x = *(const u64 *)a, y = *(const u64 *)b; return (x > y) - (x < y); }
static u64 distinct_lines(void) {
    static u64 all[PIECES * MOST_READS * 6];
    u64 n = 0, count = 0;
    for (u32 i = 0; i < piece_count; i++) if (pieces[i].is_there) for (u32 r = 0; r < pieces[i].count; r++) {
        const ListSpan *s = &pieces[i].span[r];
        for (u64 line = s->address / 64; line * 64 < s->address + s->length; line++) all[n++] = (in_turns(i) ? (u64)(i + 1) << 41 : 0) | line;
    }
    qsort(all, n, 8, by_number);
    for (u64 i = 0; i < n; i++) count += !i || all[i] != all[i - 1];
    return count;
}
// Whether the list keeps of every piece the places and the bytes that the piece keeps, but for those that it means to have walked.
static u32 others_held(List *l, u32 round, u32 hour) {
    extern u64 list_holds(const List *, u32, u64, u8 *, u32 *);
    static u32 told;
    u32 wrong = 0;
    for (u32 i = 0; i < piece_count; i++) {
        const Piece *p = &pieces[i];
        for (u32 r = 0; p->is_there && r < p->count; r++) for (u64 a = p->span[r].address, end = a + p->span[r].length; a < end; a = (a / 64 + 1) * 64) {
            u8 bytes[64];
            u32 is_loose;
            u64 looks = list_holds(l, number(i), a / 64, bytes, &is_loose);
            if (is_loose) goto next;
            for (u64 b = a; b < end && b / 64 == a / 64; b++) {
                u8 own = p->look[r] == 2 ? 0 : p->bytes[p->span[r].start + (b - p->span[r].address)];
                if (looks >> b % 64 & 1 && bytes[b % 64] == own) continue;
                if (told++ < 6) printf("round %u hour %u piece %u of %u: read %u of %u, byte %llu of line %llx: the list has %s %02x, the piece %02x\n", round, hour, i, piece_count, r, p->count, b % 64, a / 64, looks >> b % 64 & 1 ? "a" : "none", bytes[b % 64], own);
                wrong++;
                goto next;
            }
        }
        next:;
    }
    return wrong;
}
static int test(u32 rounds, u64 seed) {
    static u8 seen[PIECES + OF_A_BLOCK];
    u64 wrong = 0, alarms = 0, asked = 0, others = 0, gone = 0, again = 0, unlike = 0, compared_lines = 0, checked = 0, races = 0, lost = 0;
    HANDLE threads[3];
    dice = seed;
    list_calls(call_and_stop);
    for (u32 i = 0; i < 3; i++) threads[i] = CreateThread(NULL, 0, helper, NULL, 0, NULL);
    for (u32 round = 0; round < rounds; round++) {
        game = VirtualAlloc(NULL, GAME, 0x3000, 4);
        for (u64 i = 0; i < GAME; i += 8) *(u64 *)(game + i) = roll() % 3 ? roll() : 0;
        List *l = list_new();
        HANDLE frozen = NULL;
        u32 thaws = 0, lost_page = 0, was_lost = 0;
        list_way(round % 3);
        piece_count = 100 + roll() % 200;
        for (u32 b = 0; b * OF_A_BLOCK < PIECES; b++) blocks[b] = list_block(l, b % 5 == 4);
        for (u32 hour = 0; hour < 40; hour++) {
            int is_race = roll() % 8 == 0;
            for (u32 c = roll() % 3 ? roll() % 200 : 0; c--;) { u64 at = roll() % GAME; if (at / PAGE != lost_page) game[at] = roll() % 3 ? game[at] ^ 1 << roll() % 8 : 0; }
            if (was_lost) for (u32 c = 0; c < 6000; c++) { // two hours in one, or another world: far more than an hour has brought until now
                const Piece *p = &pieces[roll() % piece_count];
                if (!p->is_there || !p->count) continue;
                u64 at = p->span[roll() % p->count].address;
                if ((at - (u64)game) / PAGE != lost_page) *(u8 *)at ^= 1;
            }
            was_lost = 0;
            DWORD before;
            if (lost_page && roll() % 3 == 0) { VirtualProtect(game + (u64)lost_page * PAGE, PAGE, PAGE_READWRITE, &before); lost_page = 0; }
            else if (!lost_page && roll() % 4 == 0) { lost_page = 1 + roll() % (GAME / PAGE - 1); VirtualProtect(game + (u64)lost_page * PAGE, PAGE, PAGE_NOACCESS, &before); }
            u32 turn = hour % 3, wanted[PIECES], wanted_count = 0;
            for (u32 i = 0; i < piece_count; i++) if ((pieces[i].was_asked = !in_turns(i) || i % 3 == turn) && in_turns(i) && pieces[i].is_there) wanted[wanted_count++] = number(i);
            if (!list_begins(l)) return puts("no memory"), 1;
            list_asks(l, wanted, wanted_count);
            to_stop = NULL;
            if (!frozen && roll() % 3) {
                to_stop = frozen = threads[roll() % 3];
                thaws = hour + (u32)(roll() % 9);
                stops_after = (u32)(roll() % 40);
            }
            if (!list_compares(l)) return puts("no memory"), 1;
            u64 facts[LIST_FACTS];
            list_facts(l, facts, LIST_FACTS);
            gone += facts[LIST_GONE]; compared_lines += facts[LIST_COMPARED];
            again += list_inside(l);
            list_says(l, blocks, sizeof blocks / sizeof *blocks, seen, piece_count);
            for (u32 i = 0; i < piece_count; i++) {
                Piece *p = &pieces[i];
                if (!p->is_there || !p->was_asked) continue;
                u8 is = verdict(p);
                asked++;
                others += is != SAME;
                if (seen[i] == is || (seen[i] == LOOKED && p->is_loose)) continue;
                if (seen[i] > is) { alarms++; if (alarms < 5) printf("round %u hour %u piece %u: %u for %u\n", round, hour, i, seen[i], is); continue; }
                if (wrong++ < 10) printf("round %u way %u hour %u piece %u: the bytes say %u, the list %u\n", round, round % 3, hour, i, is, seen[i]);
            }
            if (is_race) for (u32 c = 0; c < 400; c++) { // somebody writes while the gate is shut, into what pieces rest on
                Piece *p = &pieces[roll() % piece_count];
                if (!p->is_there || !p->count) continue;
                u64 at = p->span[roll() % p->count].address;
                if ((at - (u64)game) / PAGE != lost_page) { *(u8 *)at ^= 1; races++; }
            }
            if (roll() % 12 == 0) { // the hour is lost, before anything of it was told or in the middle of that
                for (u32 i = 0, some = roll() % 2 * piece_count / 2; i < some; i++) {
                    static u8 other[MOST_READS * 300];
                    Piece *p = &pieces[i], is = *p;
                    if (!p->is_there || !p->was_asked) continue;
                    for (u32 b = 0; b < is.length; b++) other[b] = (u8)roll();
                    is.bytes = other;
                    tells(l, i, p, &is);
                }
                for (u32 i = 0; i < piece_count; i++) pieces[i].is_loose = 1;
                was_lost = 1;
                lost++;
                if (frozen && hour >= thaws) { ResumeThread(frozen); frozen = NULL; }
                continue;
            }
            // the gate opens behind the walks
            int is_new_world = roll() % 25 == 0;
            if (is_new_world) { // all of them are forgotten, and what comes is larger
                for (u32 b = 0; b * OF_A_BLOCK < PIECES; b++) if (in_turns(b * OF_A_BLOCK) == (int)(roll() & 1)) {
                    list_leaves(l, blocks[b]);
                    blocks[b] = list_block(l, b % 5 == 4);
                    for (u32 i = b * OF_A_BLOCK; i < (b + 1) * OF_A_BLOCK && i < PIECES; i++) { free(pieces[i].bytes); memset(&pieces[i], 0, sizeof pieces[i]); }
                }
                if (piece_count < PIECES / 2) piece_count *= 2;
            }
            for (u32 i = 0; i < piece_count; i++) {
                Piece *p = &pieces[i], was = *p, is = {0};
                static const Piece nothing;
                if (!p->is_there) {
                    if (roll() % 3 && hour) continue;
                    ListSpan want[MOST_READS];
                    walks(&is, want, wants(want, MOST_READS));
                    is.is_there = 1;
                    is.is_loose = is_race;
                    tells(l, i, &nothing, &is);
                    *p = is;
                    continue;
                }
                if (!p->was_asked) continue;
                u8 what = seen[i];
                if (is_new_world && !was.bytes) continue;
                if (roll() % 40 == 0) { tells(l, i, &was, &nothing); free(was.bytes); *p = nothing; continue; }
                if (what == SAME) continue;
                if (roll() % 30 == 0) { p->is_loose = 1; continue; } // nobody asks for it
                if (what == COPIED) {
                    is = was;
                    is.bytes = malloc(MOST_READS * 300);
                    int whole = 1;
                    for (u32 r = 0; r < is.count; r++) whole &= is.look[r] == 2 || reads(is.bytes + is.span[r].start, is.span[r].address, is.span[r].length);
                    if (!whole) { free(is.bytes); what = LOOKED; }
                }
                if (what == LOOKED) {
                    ListSpan want[MOST_READS * 2];
                    u32 count = 0;
                    for (u32 r = 0; r < was.count; r++) {
                        if (roll() % 40 == 0) continue;
                        if (roll() % 40 == 0 && count < MOST_READS - 1) want[count++] = (ListSpan){was.span[r].address + 64, 0, 8};
                        if (count < MOST_READS) want[count++] = was.span[r];
                    }
                    if (roll() % 20 == 0) count = wants(want, MOST_READS);
                    walks(&is, want, count);
                }
                is.is_there = 1;
                is.is_loose = is_race;
                tells(l, i, &was, &is);
                free(was.bytes);
                *p = is;
            }
            list_joins(l);
            list_facts(l, facts, LIST_FACTS);
            unlike += others_held(l, round, hour);
            int is_firm = !is_race;
            for (u32 i = 0; i < piece_count; i++) is_firm &= !pieces[i].is_there || !pieces[i].is_loose;
            if (is_firm) { checked++; u64 lines = distinct_lines(); if (lines != facts[LIST_LINES] && unlike++ < 5) printf("round %u hour %u: %llu lines in the list, %llu in the pieces\n", round, hour, facts[LIST_LINES], lines); }
            if (frozen && hour >= thaws) { ResumeThread(frozen); frozen = NULL; if (roll() % 2) SwitchToThread(); }
        }
        int stays = list_inside(l) != 0; // he keeps it until he is out
        if (!stays) list_closes(l);
        else {
            list_closes(l);
            if (frozen) ResumeThread(frozen);
            frozen = NULL;
            while (list_inside(l)) SwitchToThread();
            list_ends();
        }
        if (frozen) ResumeThread(frozen);
        for (u32 i = 0; i < PIECES; i++) { free(pieces[i].bytes); memset(&pieces[i], 0, sizeof pieces[i]); }
        VirtualFree(game, 0, MEM_RELEASE);
    }
    printf("%u rounds: %llu pieces asked for, %llu of them others, %llu lines compared, %llu given back, %llu passes with somebody still inside, %llu writes behind the gate, %llu hours lost, %llu times all lines counted, %llu unlike, %llu false alarms, %llu WRONG\n", rounds, asked, others, compared_lines, gone, again, races, lost, checked, unlike, alarms, wrong);
    return wrong || unlike || alarms;
}

typedef struct Picture { ListSpan *spans; u8 *looks, *bytes; u32 *first, *count, *from, *length, span_count, piece_count, byte_count, block; } Picture;
static void even(Picture *p, u8 *at, u32 count) {
    *p = (Picture){calloc(count, sizeof(ListSpan)), malloc(count), malloc(count * 8ull), 0};
    p->span_count = p->piece_count = count;
    for (u32 i = 0; i < count; i++) { p->spans[i] = (ListSpan){(u64)at + i * 64ull, 0, 8}; p->looks[i] = 1; memcpy(p->bytes + i * 8ull, at + i * 64ull, 8); }
}
static void lends(List *l, const Picture *p, u32 *of) {
    for (u32 i = 0; i < p->piece_count; i++) { if (i % OF_A_BLOCK == 0) of[i / OF_A_BLOCK] = list_block(l, 0); list_piece(l, of[i / OF_A_BLOCK] * OF_A_BLOCK + i % OF_A_BLOCK, NULL, 0, NULL, 0, NULL, 0, &p->spans[i], 1, &p->looks[i], 1, p->bytes + i * 8ull, 8); }
    list_joins(l);
}
static int stopped(u32 rounds) {
    enum { FEW = 60000, MANY = 1500000 };
    u8 *at = VirtualAlloc(NULL, MANY * 64ull, 0x3000, 4);
    static u32 of[MANY / OF_A_BLOCK + 1];
    Picture few, many;
    for (u64 i = 0; i < MANY * 64ull; i += 64) *(u64 *)(at + i) = roll() | 1;
    even(&few, at, FEW);
    even(&many, at, MANY);
    HANDLE t = CreateThread(NULL, 0, helper, NULL, 0, NULL);
    u32 inside = 0, wrong = 0;
    static u8 seen[FEW];
    for (u32 round = 0; round < rounds; round++) {
        List *l = list_new();
        lends(l, &few, of);
        for (u32 i = 0; i < FEW; i++) _mm_clflush(at + i * 64ull);
        list_begins(l);
        to_stop = t;
        stops_after = 5 + (u32)(roll() % 60);
        list_calls(call_and_stop);
        list_compares(l);
        list_calls(NULL);
        list_says(l, of, FEW / OF_A_BLOCK, seen, FEW / OF_A_BLOCK * OF_A_BLOCK);
        for (u32 i = 0; i < FEW / OF_A_BLOCK * OF_A_BLOCK; i++) wrong += seen[i] != SAME;
        for (u32 b = 0; b <= (FEW - 1) / OF_A_BLOCK; b++) list_leaves(l, of[b]);
        lends(l, &many, of);
        inside += list_inside(l);
        ResumeThread(t);
        while (list_inside(l)) SwitchToThread();
        list_begins(l); list_compares(l); list_joins(l);
        u64 facts[LIST_FACTS];
        list_facts(l, facts, LIST_FACTS);
        wrong += facts[LIST_LINES] != MANY || facts[LIST_COMPARED] != MANY || facts[LIST_DIFFERED];
        for (u32 b = 0; b <= (MANY - 1) / OF_A_BLOCK; b++) list_leaves(l, of[b]); // a load: nobody asks for any of it, so nothing of it may be compared
        list_begins(l); list_compares(l); list_joins(l);
        list_facts(l, facts, LIST_FACTS);
        wrong += facts[LIST_LINES] || facts[LIST_COMPARED];
        list_closes(l);
    }
    printf("%u rounds, in %u the helper stood in the pass while the larger list was made, %u wrong\n", rounds, inside, wrong);
    return wrong || !inside;
}
#include "hour.c"
int main(int argc, char **argv) {
    SetUnhandledExceptionFilter(last_word);
    if (argc >= 3 && !strcmp(argv[1], "test")) return test(atoi(argv[2]), argc > 3 ? atoi(argv[3]) : 7);
    if (argc >= 3 && !strcmp(argv[1], "stopped")) return stopped(atoi(argv[2]));
    if (argc >= 5 && !strcmp(argv[1], "hour")) return hour_of(argv, argc);
    return puts("list test ROUNDS [SEED] | stopped ROUNDS | hour FILE WAY SECONDS [HELPERS]"), 2;
}
