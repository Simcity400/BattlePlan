#include <windows.h>
#include <intrin.h>
#include <psapi.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

extern void *_aligned_malloc(size_t, size_t);
extern void _aligned_free(void *);
extern void core_heap_hour(void);
extern void core_heap_pressure(HANDLE low_memory);
extern void core_heap_report(uint64_t *out);
extern void refuses_beyond(uint64_t room, uint32_t ms_for_a_free);
extern int counts_at_release(void);
extern _Atomic(uint32_t) core_was_refused;
extern BOOL(WINAPI *const _pRawDllMain)(HANDLE, DWORD, LPVOID);
_Atomic(uint32_t) core_stopped, core_gone;
__declspec(thread) uint64_t core_anchor;
void core_handles_watch(void) {}
uint32_t core_heap_enters(void) { return 0; }
void core_heap_leaves(uint32_t own) { (void)own; }
static _Atomic(uint64_t) refused_to_reading;
void core_reading_refused(uint64_t bytes) { atomic_store(&refused_to_reading, bytes); }
static _Atomic(uint32_t) asked, still_waits;
void core_side_waits(void) { atomic_fetch_add(&asked, 1); atomic_fetch_add(&still_waits, 1); }
void core_side_waited(void) { atomic_fetch_sub(&still_waits, 1); }

enum { THREADS = 4, BLOCKS = 200, SWAPS = 64 };
typedef struct Block { uint8_t *at; size_t size; uint8_t mark; } Block;
static Block *_Atomic passed[SWAPS];
static _Atomic(uint32_t) wrong;
static uint32_t roll(uint64_t *dice) { *dice = *dice * 0x5851f42d4c957f2dull + 0x14057b7ef767814full; return (uint32_t)(*dice >> 33); }
static void looks_right(const Block *b) { for (size_t i = 0; i < b->size; i += i + 1 < b->size && i + 4096 >= b->size ? b->size - 1 - i : 4096) if (b->at[i] != b->mark) { atomic_fetch_add(&wrong, 1); return; } }
static void hour(uint64_t dice) {
    static __declspec(thread) Block own[BLOCKS];
    for (uint32_t i = 0; i < BLOCKS; i++) {
        size_t alignment = (size_t)8 << roll(&dice) % 5, size = ((size_t)1 << (6 + roll(&dice) % 15)) + roll(&dice) % 5000;
        own[i] = (Block){_aligned_malloc(size, alignment), size, (uint8_t)roll(&dice)};
        if (!own[i].at || (uintptr_t)own[i].at % alignment) { atomic_fetch_add(&wrong, 1); return; }
        memset(own[i].at, own[i].mark, size);
        if (i % 3 == 2) { looks_right(&own[i - 1]); _aligned_free(own[i - 1].at); own[i - 1].at = NULL; }
    }
    for (uint32_t i = 0; i < BLOCKS; i++) {
        if (!own[i].at) continue;
        looks_right(&own[i]);
        Block *mine = _aligned_malloc(sizeof *mine, 16);
        *mine = own[i];
        Block *other = atomic_exchange(&passed[roll(&dice) % SWAPS], mine);
        if (other) { looks_right(other); _aligned_free(other->at); _aligned_free(other); }
    }
}
static DWORD WINAPI plays(void *of) { uint64_t *given = of; for (uint64_t h = 0; h < given[1]; h++) hour(given[0]); return 0; }
enum { LARGE = 20 << 20 };
static DWORD WINAPI asks(void *after) { Sleep((DWORD)(size_t)after); return malloc(LARGE / 8) != NULL; }
static uint64_t kept(void) { uint64_t report[2]; core_heap_report(report); return report[1]; }
static uint64_t fill_then_refuse(void) { hour(3); refuses_beyond(1 << 20, 0); return kept(); }
static void refuse_no_more(void) { refuses_beyond(UINT64_MAX, 0); }
static uint64_t faults(void) { PROCESS_MEMORY_COUNTERS now = {.cb = sizeof now}; GetProcessMemoryInfo(GetCurrentProcess(), &now, sizeof now); return now.PageFaultCount; }
static double cpu_ms(void) { FILETIME a, b, k, u; GetThreadTimes(GetCurrentThread(), &a, &b, &k, &u); return (((uint64_t)k.dwHighDateTime << 32 | k.dwLowDateTime) + ((uint64_t)u.dwHighDateTime << 32 | u.dwLowDateTime)) / 1e4; }

int main(int count, char **words) {
    uint64_t hours = count > 1 ? strtoull(words[1], NULL, 10) : 60, given[THREADS][2], report[2], full;
    HANDLE thread[THREADS];
    int bad = 0;
#define SAYS(good, ...) do { int is = (good); bad += !is; printf("%s ", is ? "PASS" : "FAIL"); printf(__VA_ARGS__); puts(""); } while (0)
    _pRawDllMain(NULL, DLL_PROCESS_ATTACH, NULL);
    SAYS(counts_at_release(), "a block taken as soon as it is offered never wraps the retained byte count");
    for (uint32_t i = 0; i < THREADS; i++) { given[i][0] = 7 + i; given[i][1] = hours / 4 + 1; thread[i] = CreateThread(NULL, 0, plays, given[i], 0, NULL); }
    WaitForMultipleObjects(THREADS, thread, TRUE, INFINITE);
    SAYS(!atomic_load(&wrong), "%d threads: every block holds what was written into it, stands where it was asked to, and another thread can give it back", THREADS);
    for (uint32_t h = 0; h < 8; h++) { hour(3); core_heap_hour(); }
    uint64_t before = faults();
    double since = cpu_ms();
    for (uint64_t h = 0; h < hours; h++) { hour(3); core_heap_hour(); }
    double each = (cpu_ms() - since) / hours;
    uint64_t an_hour = (faults() - before) / hours;
    SAYS(an_hour < 100, "an hour like the one before takes no new pages: %llu faults, %.2f ms of a processor", (unsigned long long)an_hour, each);
    core_heap_report(report);
    full = report[1];
    for (uint32_t h = 0; h < 60; h++) core_heap_hour();
    core_heap_report(report);
    SAYS(full && !report[1], "what no hour wants for more than a day goes back to Windows: %.1f MB, then %.1f", full / 1e6, report[1] / 1e6);
    HANDLE low = CreateEventW(NULL, TRUE, FALSE, NULL);
    hour(3);
    uint64_t paused = kept();
    core_heap_pressure(low);
    SAYS(low && paused && paused == kept(), "a quiet pause retains %llu spare bytes", (unsigned long long)paused);
    SetEvent(low);
    core_heap_pressure(low);
    uint64_t returned = kept();
    _aligned_free(_aligned_malloc(LARGE, 16));
    SAYS(!returned && !kept() && !atomic_load(&core_was_refused), "low memory while paused returns %llu spare bytes, %llu left, %llu cached again",
        (unsigned long long)paused, (unsigned long long)returned, (unsigned long long)kept());
    ResetEvent(low);
    core_heap_pressure(low);
    CloseHandle(low);
    hour(3);
    core_heap_hour();
    SAYS(!atomic_load(&wrong) && kept(), "after recovery the next hour is intact and the collector caches again%s", "");
    for (uint32_t h = 0; h < 60; h++) core_heap_hour();
    uint64_t full_now = fill_then_refuse();
    void *block = malloc(full_now / 2);
    SAYS(full_now && block && !kept(), "Windows has no memory left: what lies on the shelves (%.1f MB) is given back, and who asked gets his block", full_now / 1e6);
    refuse_no_more();
    full_now = fill_then_refuse();
    block = realloc(block, 2 * full_now);
    SAYS(!block, "but never more than there is%s", "");
    int is_told = atomic_exchange(&core_was_refused, 0);
    refuse_no_more();
    full_now = fill_then_refuse();
    block = realloc(malloc(100), full_now / 2);
    SAYS(is_told && block && !atomic_load(&core_was_refused), "a refusal is told only when the shelves are empty%s", "");
    refuse_no_more();
    full_now = fill_then_refuse();
    block = VirtualAlloc(NULL, full_now / 2, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    SAYS(block && !kept(), "pages asked for in the other way get it as well%s", "");
    refuse_no_more();
    for (uint32_t h = 0; h < 60; h++) core_heap_hour();
    refuses_beyond(0, 0);
    atomic_store(&core_was_refused, 0);
    atomic_store(&refused_to_reading, 0);
    block = VirtualAlloc(NULL, 4096, MEM_RESERVE, PAGE_NOACCESS);
    SAYS(!block && GetLastError() == ERROR_NOT_ENOUGH_MEMORY && atomic_load(&core_was_refused) && atomic_load(&refused_to_reading) == 16,
         "refusing the 16-byte reservation list entry reports the refused bytes (%llu)", (unsigned long long)atomic_load(&refused_to_reading));
    refuse_no_more();
    for (uint32_t h = 0; h < 60; h++) core_heap_hour();
    _aligned_free(_aligned_malloc(LARGE, 16));
    refuses_beyond(1 << 20, 100);
    for (uint32_t i = 0; i < THREADS; i++) thread[i] = CreateThread(NULL, 0, asks, (void *)(size_t)(20 * i), 0, NULL);
    WaitForMultipleObjects(THREADS, thread, TRUE, INFINITE);
    DWORD got_it = 0;
    for (uint32_t i = 0; i < THREADS; i++) { DWORD one; GetExitCodeThread(thread[i], &one); got_it += one; }
    SAYS(got_it == THREADS, "%lu of %d threads that are refused while the only block is being given back get theirs", (unsigned long)got_it, THREADS);
    SAYS(atomic_load(&asked) && !atomic_load(&still_waits), "whoever waits for another one at the shelves asks for him first, and says when he has them: %lu times", (unsigned long)atomic_load(&asked));
    _pRawDllMain(NULL, DLL_PROCESS_DETACH, NULL);
    return bad;
}
