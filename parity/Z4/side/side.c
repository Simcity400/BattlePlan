#include "../../../apps/collector/native/ledger.h"
#include <pthread.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

enum { CURRENT, WRITER, READER, THREADS, LOWEST = -2, PATIENCE_MS = 1000 };
static _Atomic(int) stands[THREADS], lowest, is_full, starved, is_between, is_ending, falls, stops_at_the_lowering;
_Atomic(u32) core_gone;
static _Thread_local u32 own = READER;

HANDLE GetCurrentThread(void) { return (HANDLE)CURRENT; }
HANDLE core_reader(void) { return (HANDLE)READER; }
HANDLE core_spool(void) { return (HANDLE)WRITER; }
int GetThreadPriority(HANDLE thread) { return atomic_load(&stands[(u64)thread ? (u64)thread : own]); }
void Sleep(DWORD ms) { usleep(1000 * ms); }
uint64_t GetTickCount64(void) { struct timespec at; clock_gettime(CLOCK_MONOTONIC, &at); return (u64)at.tv_sec * 1000 + (u64)at.tv_nsec / 1000000; }
BOOL WaitOnAddress(volatile void *address, void *seen, size_t bytes, DWORD ms) { (void)address; (void)seen; (void)bytes; (void)ms; return 1; }
BOOL SetThreadPriority(HANDLE thread, int priority) {
    u32 who = (u64)thread ? (u32)(u64)thread : own;
    if (who == own && priority < THREAD_PRIORITY_NORMAL && atomic_load(&stops_at_the_lowering)) {
        atomic_store(&is_between, 1);
        while (!atomic_load(&is_ending)) Sleep(1);
        Sleep(30);
    }
    atomic_store(&stands[who], priority);
    if (priority < atomic_load(&lowest)) atomic_store(&lowest, priority);
    if (who != own || !atomic_load(&is_full)) return 1;
    for (u64 since = GetTickCount64(); atomic_load(&stands[own]) < THREAD_PRIORITY_NORMAL; Sleep(1))
        if (GetTickCount64() - since > PATIENCE_MS) { atomic_store(&starved, 1); break; }
    return 1;
}
u64 core_hours_queued(void) {
    if (atomic_load(&is_full) && !atomic_load(&stops_at_the_lowering)) {
        atomic_store(&is_between, 1);
        while (!atomic_load(&is_ending)) Sleep(1);
        if (atomic_load(&falls)) { atomic_store(&core_gone, 1); for (;;) pause(); }
        Sleep(30);
    }
    return 0;
}

static int bad;
static void says(int ok, const char *what, i64 number) { bad += !ok; printf("%s %s (%lld)\n", ok ? "PASS" : "FAIL", what, (long long)number); }
static void hour(void) {
    core_side = SIDE_HIGH;
    core_side_rises(BY_THE_GATE);
    SetThreadPriority(core_reader(), THREAD_PRIORITY_HIGHEST);
    core_side_gives_way();
}
static void the_game_waits_for_a_lock(void) {
    u32 before = core_side;
    core_side = NO_SIDE;
    core_side_waits();
    core_side = before;
}
static void the_game_has_its_lock(void) {
    u32 before = core_side;
    core_side = NO_SIDE;
    core_side_waited();
    core_side = before;
}
static void the_game_waited_for_a_lock(void) { the_game_waits_for_a_lock(); the_game_has_its_lock(); }
static void ours_waits_for_a_lock(void) { core_side_waits(); }
static void nobody_asks(void) {}
static int stands_when_the_gate_opens(void (*asks)(void)) {
    core_side = SIDE_HIGH;
    core_side_rises(BY_THE_GATE);
    SetThreadPriority(core_reader(), THREAD_PRIORITY_HIGHEST);
    asks();
    core_side_gives_way();
    return stands[WRITER];
}
static u32 in_the_heap[2];
static void asks_for_the_heap(void) {
    u32 before = core_side;
    core_side = SIDE_SPOOL;
    u32 writer = core_heap_enters();
    core_side = NO_SIDE;
    u32 game = core_heap_enters();
    core_side = before;
    in_the_heap[0] = writer;
    in_the_heap[1] = game;
}
static void both_leave_the_heap(void) { core_heap_leaves(in_the_heap[1]); core_heap_leaves(in_the_heap[0]); }
static void *reads(void *unused) { hour(); return unused; }
static void end_with_somebody_waiting(int is_at_the_gate) {
    hour();
    the_game_waits_for_a_lock();
    if (is_at_the_gate) { core_side = SIDE_HIGH; core_side_rises(BY_THE_GATE); SetThreadPriority(core_reader(), THREAD_PRIORITY_HIGHEST); }
    core_side_ends();
}
static int in_a_program_of_its_own(int (*holds)(void)) {
    int ended = -1;
    fflush(stdout);
    if (!fork()) { alarm(5); _exit(holds()); }
    wait(&ended);
    return ended;
}
static int nobody_stays_above(void) {
    end_with_somebody_waiting(0);
    if (stands[WRITER] != THREAD_PRIORITY_NORMAL || stands[READER] != THREAD_PRIORITY_NORMAL) return 1;
    core_side_rises(BY_THE_GATE);
    if (stands[READER] != THREAD_PRIORITY_HIGHEST) return 2;
    core_side_gives_way();
    return stands[READER] != THREAD_PRIORITY_NORMAL ? 3 : 0;
}
static int stays_above_at_the_gate(void) {
    end_with_somebody_waiting(1);
    if (stands[WRITER] != THREAD_PRIORITY_NORMAL || stands[READER] != THREAD_PRIORITY_HIGHEST) return 1;
    core_side_gives_way();
    return stands[WRITER] != THREAD_PRIORITY_NORMAL || stands[READER] != THREAD_PRIORITY_NORMAL ? 2 : 0;
}
static pthread_t end_while_it_reads(void) {
    pthread_t reader;
    atomic_store(&is_full, 1);
    pthread_create(&reader, NULL, reads, NULL);
    for (u64 since = GetTickCount64(); !atomic_load(&is_between) && GetTickCount64() - since < PATIENCE_MS;) Sleep(1);
    own = CURRENT;
    atomic_store(&is_ending, 1);
    core_side_ends();
    return reader;
}

int main(void) {
    enum { RESTS = 1024 };
    u32 above = 0, below = 0;
    hour();
    says(stands[WRITER] == LOWEST && stands[READER] == LOWEST, "both give way behind an hour", stands[WRITER]);
    hour();
    the_game_waits_for_a_lock();
    says(stands[WRITER] == THREAD_PRIORITY_HIGHEST && stands[READER] == THREAD_PRIORITY_HIGHEST, "a waiting thread of the game raises both above it", stands[WRITER]);
    the_game_has_its_lock();
    hour();
    says(stands[WRITER] == LOWEST, "a lock that somebody waited for an hour ago keeps nobody up", stands[WRITER]);
    int stood = stands_when_the_gate_opens(the_game_waits_for_a_lock);
    says(stood == THREAD_PRIORITY_HIGHEST, "the gate that opens doesn't lower the writer while one of the game waits for a lock", stood);
    stood = stands_when_the_gate_opens(nobody_asks);
    says(stood == THREAD_PRIORITY_HIGHEST, "nor does the next gate while he still waits", stood);
    the_game_has_its_lock();
    hour();
    says(stands[WRITER] == LOWEST && stands[READER] == LOWEST, "and the first one behind his wait lowers both again", stands[WRITER]);
    stood = stands_when_the_gate_opens(the_game_waited_for_a_lock);
    says(stood == LOWEST && stands[READER] == LOWEST, "whoever has got his lock before the gate opens keeps nobody up for an hour", stood);
    stood = stands_when_the_gate_opens(ours_waits_for_a_lock);
    says(stood == LOWEST, "nor does one of ours that waits", stood);
    stood = stands_when_the_gate_opens(asks_for_the_heap);
    says(stood == THREAD_PRIORITY_HIGHEST, "nor while one of the game wants the heap that the writer is in", stood);
    both_leave_the_heap();
    hour();
    says(stands[WRITER] == LOWEST, "and once both are out the next gate lowers him", stands[WRITER]);
    the_game_waited_for_a_lock();
    core_side_was_late();
    for (u32 i = 0; i < RESTS; i++) {
        hour();
        above += stands[WRITER] > THREAD_PRIORITY_NORMAL || stands[READER] > THREAD_PRIORITY_NORMAL;
        below += stands[WRITER] < THREAD_PRIORITY_NORMAL || stands[READER] < THREAD_PRIORITY_NORMAL;
    }
    says(!above, "behind a late hour neither stands above the game: hours in which one did", above);
    says(!below, "and neither below it: hours in which one did", below);

    int left = in_a_program_of_its_own(nobody_stays_above);
    says(!left, "an end while one of the game waits leaves nobody above the game, and the last gate still has its reader above it: ended with", left);
    left = in_a_program_of_its_own(stays_above_at_the_gate);
    says(!left, "nor does an end while the gate is shut, once it is open: ended with", left);
    int ended = -1;
    fflush(stdout);
    if (!fork()) { alarm(5); atomic_store(&falls, 1); end_while_it_reads(); _exit(0); }
    wait(&ended);
    says(!ended, "the end doesn't wait for a reader that has fallen", ended);
    atomic_store(&stops_at_the_lowering, 1);
    pthread_join(end_while_it_reads(), NULL);
    atomic_store(&stops_at_the_lowering, 0);
    says(!starved && stands[WRITER] == THREAD_PRIORITY_NORMAL && stands[READER] == THREAD_PRIORITY_NORMAL, "a recording that ends while the reader lowers itself lifts it, on a full computer too", stands[READER]);
    own = READER;
    atomic_store(&is_full, 0);
    atomic_store(&lowest, THREAD_PRIORITY_HIGHEST);
    hour();
    says(lowest >= THREAD_PRIORITY_NORMAL, "behind the end nobody is lowered any more, not for a moment", lowest);
    return bad != 0;
}
