#include "stand.h"
#include "../../../pkg/collector/native/crew.h"
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include <process.h>
#include <malloc.h>
#include <stdlib.h>

_Atomic(uint32_t) core_stopped;
uint8_t core_wide;
void core_tapped(const uint64_t *r, uint64_t h) { (void)r; (void)h; }
void core_handles_watch(void) {}
extern __declspec(thread) uint64_t core_anchor;
extern _Atomic(uint32_t) core_gone;
extern uint32_t core_ask(void *function, void *argument, uint64_t *anchor);
void core_fall_on(void), core_turn_away(void), slots_turn_away(void (*)(void)), *core_zeroed(size_t), core_free(void *);
int blood_cdylib_last_trap(void);
const char *blood_last_trap_msg(void);
void core_gate_take(void) {}
__declspec(thread) uint32_t core_idles;
void core_side_waits(void) {}
void core_side_waited(void) {}
uint32_t core_heap_enters(void) { return 0; }
void core_heap_leaves(uint32_t own) { (void)own; }
void core_gate_give(void) {}
uint32_t hooks_gate_closed(void) { return 0; }
void core_join(char *out, size_t room, const char *a, const char *b, const char *c) {
    const char *parts[] = {a, b, c}; size_t n = 0;
    for (int i = 0; i < 3; i++) for (const char *p = parts[i]; p && *p && n + 1 < room;) out[n++] = *p++;
    out[n] = 0;
}
static char reason[200];
int core_stop(uint32_t cause, const char *what, const char *text) { atomic_store(&core_stopped, cause); core_join(reason, sizeof reason, what, ": ", text); return 1; }
void core_stay(const uint8_t *t, size_t n) { (void)t; (void)n; }
void core_panicked(const char *what, const char *text) { printf("  panicked: %s: %s\n", what, text); fflush(stdout); }

typedef struct T { uint32_t (*e)(uint64_t); uint64_t a; } T;
static unsigned __stdcall go(void *p) { T t = *(T *)p; free(p); return t.e(t.a); }
uint64_t sys_thread_start(uint32_t (*e)(uint64_t), uint64_t a, uint32_t (*x)(uint64_t)) { (void)x; T *t = malloc(sizeof *t); t->e = e; t->a = a; return (uint64_t)_beginthreadex(NULL, 0, go, t, 0, NULL); }
void sys_thread_join(uint64_t t) { WaitForSingleObject((HANDLE)t, INFINITE); CloseHandle((HANDLE)t); }

enum { JOB = 1, LOCKED, HOLDING, HEAP };
enum { POINTER = 1, DEEP, DEEPER_BY };
static uint32_t place, what;
static _Atomic(uint32_t) once;
static __declspec(noinline) uint32_t deeper(uint32_t d) { volatile uint8_t room[2048]; room[d % 2048] = (uint8_t)d; return d == UINT32_MAX ? 0 : deeper(d + 1) + room[d % 2048]; }
static __declspec(noinline) uint32_t heap(uint32_t d) { volatile uint8_t k[700]; k[d % 700] = (uint8_t)d; core_zeroed(30000); return d == UINT32_MAX ? 0 : heap(d + 1) + k[d % 700]; }
static __declspec(noinline) void shifted(size_t by) { volatile uint8_t *room = _alloca(by + 16); room[by / 2] = 1; heap(room[by / 2]); }
static __declspec(noinline) uint32_t fault(void) { return *(volatile uint32_t *)(uint64_t)(16 + place); }
void core_small_reach(uint32_t at) {
    if (at != place || atomic_exchange(&once, 1)) return;
    if (at == LOCKED) Sleep(200);
    if (what == POINTER) fault(); else if (what == DEEP) deeper(0); else shifted((what - DEEPER_BY) * 128);
}
extern uint32_t core_small_open(void), core_small_reads(void), core_small_job(uint64_t), core_small_hook(uint64_t), core_small_takes_out(void);
static uint32_t asks(void *f, void *a) { return atomic_load(&core_gone) ? 0 : core_ask(f, a, &core_anchor); }
static CrewContext context(void) { return (CrewContext){{0, 0}}; }
static uint32_t answer(uint32_t c, CrewDoor door, uint64_t job, const CrewContext *x) { (void)c; (void)x; return asks((void *)door, (void *)job); }
static void nothing(uint32_t c) { (void)c; }
static const CrewRules rules = {context, answer, nothing, nothing, core_fall_on};
uint32_t core_small_round(uint64_t n) { uint64_t j[8]; for (uint64_t i = 0; i < n; i++) j[i] = i; return crew_run(0, core_small_job, j, n); }
typedef struct Round { uint32_t purpose, windows_error; uint64_t threads; uint8_t is_told; } Round;
uint32_t hooks_guarded(void *, size_t, void *, size_t, const void *, size_t, void *, size_t, Round *);
uint32_t core_small_stop(void) { Round r = {0}; return hooks_guarded(NULL, 0, NULL, 0, NULL, 0, NULL, 0, &r); }
static _Atomic(uint64_t) calls[2];
static unsigned __stdcall worker(void *i) { for (;;) { asks((void *)core_small_hook, i); atomic_fetch_add(&calls[(uint64_t)i], 1); } }
static int says(int ok, const char *text) { printf("%s %s\n", ok ? "PASS" : "FAIL", text); fflush(stdout); return ok; }
static int is_ours(void) {
    extern const uint8_t __ImageBase[];
    const IMAGE_NT_HEADERS *head = (const IMAGE_NT_HEADERS *)(__ImageBase + ((const IMAGE_DOS_HEADER *)__ImageBase)->e_lfanew);
    const char *at = strstr(reason, " at 0x");
    return at && strtoull(at + 6, NULL, 16) < head->OptionalHeader.SizeOfImage;
}
__declspec(dllexport) int fall(uint32_t at, uint32_t how) {
    place = at == HEAP ? JOB : at;
    what = how;
    crew_rules(&rules);
    slots_turn_away(core_turn_away);
    asks((void *)core_small_open, NULL);
    for (uint64_t i = 0; i < 2; i++) _beginthreadex(NULL, 0, worker, (void *)i, 0, NULL);
    Sleep(50);
    if (at == JOB) for (int i = 0; i < 3; i++) asks((void *)core_small_reads, NULL);
    if (at == HEAP) asks((void *)core_small_job, (void *)3);
    if (at == HOLDING) asks((void *)core_small_takes_out, NULL);
    for (int i = 0; i < 100 && !atomic_load(&core_gone); i++) Sleep(10);
    int ok = says(!strncmp(reason, "a fault in our own code", 23), reason);
    if (at == HEAP) ok &= says(is_ours(), "the stack ran over in our own code, before the heap took its lock");
    Sleep(300);
    uint64_t before[] = {atomic_load(&calls[0]), atomic_load(&calls[1])};
    Sleep(100);
    ok &= says(atomic_load(&calls[0]) > before[0] && atomic_load(&calls[1]) > before[1], "both other threads go on");
    ok &= says(core_anchor == 0, "no way back is left on this thread");
    void *block = core_zeroed(20000);
    core_free(block);
    return ok & says(block != NULL, "the heap still answers");
}
static double now_ns(void) { LARGE_INTEGER a, f; QueryPerformanceCounter(&a); QueryPerformanceFrequency(&f); return (double)a.QuadPart * 1e9 / (double)f.QuadPart; }
static __declspec(thread) double took[3];
static uint32_t in_blood(void *x) {
    (void)x;
    double from = now_ns();
    for (int i = 0; i < 2000000; i++) core_free(core_zeroed(48));
    took[0] = (now_ns() - from) / 2e6;
    return 1;
}
static unsigned __stdcall both(void *x) { for (int i = 0; i < 100000; i++) asks((void *)core_small_hook, x); return 0; }
__declspec(dllexport) void cost(double *out) {
    for (int k = 0; k < 3; k++) out[k] = 1e9;
    crew_rules(&rules);
    asks((void *)core_small_open, NULL);
    for (int turn = 0; turn < 7; turn++) {
        asks((void *)in_blood, NULL);
        double from = now_ns();
        for (int i = 0; i < 1000000; i++) asks((void *)core_small_hook, NULL);
        took[1] = (now_ns() - from) / 1e6;
        HANDLE two[2];
        from = now_ns();
        for (int i = 0; i < 2; i++) two[i] = (HANDLE)_beginthreadex(NULL, 0, both, NULL, 0, NULL);
        WaitForMultipleObjects(2, two, TRUE, INFINITE);
        took[2] = (now_ns() - from) / 2e5;
        for (int k = 0; k < 3; k++) if (took[k] < out[k]) out[k] = took[k];
    }
}
