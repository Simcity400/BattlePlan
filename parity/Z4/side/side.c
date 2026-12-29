// side.c: how the reader and the writer stand beside the game (apps/collector/native/side.c), tried alone on Linux. alone.py builds and plays it.
// The threads' priorities are a table here, and the computer can be full: whoever stands below the game then gets no processor until somebody lifts him.
#include "../../../apps/collector/native/ledger.h"
#include <pthread.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

enum { CURRENT, WRITER, READER, THREADS, LOWEST = -2, PATIENCE_MS = 1000 };
static _Atomic(int) stands[THREADS], lowest, is_full, starved, is_between, is_ending, falls;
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
    atomic_store(&stands[who], priority);
    if (priority < atomic_load(&lowest)) atomic_store(&lowest, priority);
    if (who != own || !atomic_load(&is_full)) return 1;
    for (u64 since = GetTickCount64(); atomic_load(&stands[own]) < THREAD_PRIORITY_NORMAL; Sleep(1))
        if (GetTickCount64() - since > PATIENCE_MS) { atomic_store(&starved, 1); break; }
    return 1;
}
// Asked between the look whether all is over and the lowering.
u64 core_hours_queued(void) {
    if (atomic_load(&is_full)) {
        atomic_store(&is_between, 1);
        while (!atomic_load(&is_ending)) Sleep(1);
        if (atomic_load(&falls)) { atomic_store(&core_gone, 1); for (;;) pause(); }
        Sleep(30);
    }
    return 0;
}

static int bad;
static void says(int ok, const char *what, i64 number) { bad += !ok; printf("%s %s (%lld)\n", ok ? "PASS" : "FAIL", what, (long long)number); }
static void hour(void) { // as gate.c goes through it
    core_side = SIDE_HIGH;
    core_side_rises(BY_THE_GATE);
    SetThreadPriority(core_reader(), THREAD_PRIORITY_HIGHEST);
    core_side_gives_way();
}
static void the_game_waits_for_a_lock(void) {
    u32 before = core_side;
    core_side = NO_SIDE;
    core_side_rises(BY_A_LOCK);
    core_side = before;
}
static void *reads(void *unused) { hour(); return unused; }
static pthread_t end_while_it_reads(void) {
    pthread_t reader;
    atomic_store(&is_full, 1);
    pthread_create(&reader, NULL, reads, NULL);
    while (!atomic_load(&is_between)) Sleep(1);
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
    core_side_was_late();
    for (u32 i = 0; i < RESTS; i++) {
        hour();
        above += stands[WRITER] > THREAD_PRIORITY_NORMAL || stands[READER] > THREAD_PRIORITY_NORMAL;
        below += stands[WRITER] < THREAD_PRIORITY_NORMAL || stands[READER] < THREAD_PRIORITY_NORMAL;
    }
    says(!above, "behind a late hour neither stands above the game: hours in which one did", above);
    says(!below, "and neither below it: hours in which one did", below);

    int ended = -1;
    fflush(stdout);
    if (!fork()) { alarm(5); atomic_store(&falls, 1); end_while_it_reads(); _exit(0); }
    wait(&ended);
    says(!ended, "the end doesn't wait for a reader that has fallen", ended);
    pthread_join(end_while_it_reads(), NULL);
    says(!starved && stands[WRITER] == THREAD_PRIORITY_NORMAL && stands[READER] == THREAD_PRIORITY_NORMAL, "a recording that ends while the reader lowers itself lifts it, on a full computer too", stands[READER]);
    own = READER;
    atomic_store(&is_full, 0);
    atomic_store(&lowest, THREAD_PRIORITY_HIGHEST);
    hour();
    says(lowest >= THREAD_PRIORITY_NORMAL, "behind the end nobody is lowered any more, not for a moment", lowest);
    return bad != 0;
}
