#ifdef _WIN32
#define _CRT_SECURE_NO_WARNINGS
#else
#define _GNU_SOURCE
#endif
#include "pace.h"
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct Thread { uint64_t id, clock; } Thread;
typedef struct Stage { uint64_t wall, own, busiest, total, timer; } Stage;
typedef struct Sample { uint64_t thread, wall, process, answer; double card; size_t first, stages; } Sample;
typedef struct Memory { uint64_t committed, private_set, whole_set, peak_committed, card, card_shared; } Memory;
typedef struct Threads { Thread *at; size_t count, room; } Threads;

static struct {
    uint32_t operation, input, warm, count, marks, round;
    uint64_t burn;
    int running, uses_card;
} turn;
static Sample *samples;
static size_t sample_room;
static Stage *stages;
static size_t stage_count, stage_room;
static Threads before, now, ended;
static uint64_t start_thread, start_wall, start_process, stage_wall, stage_process, stage_timer;
static double thread_hz, wall_hz, loops_a_ns;
static volatile uint64_t sink;

static void *room_for(void *held, size_t *room, size_t wanted, size_t each) {
    if (wanted <= *room) return held;
    size_t larger = wanted + wanted / 2 + 64;
    void *grown = realloc(held, larger * each);
    if (!grown) {
        fputs("pace: no memory for the samples\n", stderr);
        exit(3);
    }
    *room = larger;
    return grown;
}

static int64_t linux_call(int64_t number, int64_t a, int64_t b, int64_t c) {
    int64_t answer;
    __asm__ volatile("syscall" : "=a"(answer) : "a"(number), "D"(a), "S"(b), "d"(c) : "rcx", "r11", "memory");
    return answer;
}

enum { LINUX_READ = 0, LINUX_OPEN = 2, LINUX_CLOSE = 3, LINUX_LIST = 217, LINUX_CLOCK = 228, LINUX_OWN_ID = 186, LINUX_FOLDER = 0x10000 };
enum { MONOTONIC = 1, WHOLE_PROCESS = 2, THIS_THREAD = 3 };

static uint64_t linux_clock(int64_t which) {
    int64_t at[2] = {0, 0};
    linux_call(LINUX_CLOCK, which, (int64_t)(uintptr_t)at, 0);
    return (uint64_t)at[0] * 1000000000u + (uint64_t)at[1];
}

static void linux_threads(Threads *found) {
    static _Alignas(8) char list[65536];
    found->count = 0;
    int64_t folder = linux_call(LINUX_OPEN, (int64_t)(uintptr_t) "/proc/self/task", LINUX_FOLDER, 0);
    if (folder < 0) return;
    for (int64_t size; (size = linux_call(LINUX_LIST, folder, (int64_t)(uintptr_t)list, sizeof list)) > 0;) {
        for (int64_t at = 0; at < size;) {
            uint16_t length;
            memcpy(&length, list + at + 16, sizeof length);
            const char *name = list + at + 19;
            at += length;
            if (*name == '.') continue;
            int64_t id = strtoll(name, NULL, 10);
            found->at = room_for(found->at, &found->room, found->count + 1, sizeof *found->at);
            found->at[found->count++] = (Thread){(uint64_t)id, linux_clock(~id * 8 + 6)};
        }
    }
    linux_call(LINUX_CLOSE, folder, 0, 0);
}

static Memory linux_memory(void) {
    char told[4096];
    int64_t file = linux_call(LINUX_OPEN, (int64_t)(uintptr_t) "/proc/self/status", 0, 0);
    int64_t size = file < 0 ? 0 : linux_call(LINUX_READ, file, (int64_t)(uintptr_t)told, sizeof told - 1);
    if (file >= 0) linux_call(LINUX_CLOSE, file, 0, 0);
    told[size > 0 ? size : 0] = 0;
    static const char *const names[] = {"VmData:", "RssAnon:", "VmRSS:", "VmHWM:"};
    uint64_t bytes[4] = {0};
    for (int at = 0; at < 4; at++) {
        const char *line = strstr(told, names[at]);
        if (line) bytes[at] = strtoull(line + strlen(names[at]), NULL, 10) * 1024;
    }
    return (Memory){.committed = bytes[0], .private_set = bytes[1], .whole_set = bytes[2], .peak_committed = bytes[3]};
}

#ifdef _WIN32
#include <windows.h>
#include <psapi.h>

static int in_wine(void) {
    static int known = -1;
    if (known < 0) known = GetProcAddress(GetModuleHandleW(L"ntdll.dll"), "wine_get_version") != NULL;
    return known;
}

static uint64_t thread_clock(void) {
    if (in_wine()) return linux_clock(THIS_THREAD);
    ULONG64 cycles = 0;
    QueryThreadCycleTime(GetCurrentThread(), &cycles);
    return cycles;
}

static uint64_t process_clock(void) {
    if (in_wine()) return linux_clock(WHOLE_PROCESS);
    ULONG64 cycles = 0;
    QueryProcessCycleTime(GetCurrentProcess(), &cycles);
    return cycles;
}

static uint64_t wall_clock(void) {
    LARGE_INTEGER ticks;
    QueryPerformanceCounter(&ticks);
    return (uint64_t)ticks.QuadPart;
}

static double wall_rate(void) {
    LARGE_INTEGER rate;
    QueryPerformanceFrequency(&rate);
    return (double)rate.QuadPart;
}

static uint64_t own_id(void) { return in_wine() ? (uint64_t)linux_call(LINUX_OWN_ID, 0, 0, 0) : GetCurrentThreadId(); }

static SRWLOCK ending = SRWLOCK_INIT;

static void lock_ended(void) { AcquireSRWLockExclusive(&ending); }
static void unlock_ended(void) { ReleaseSRWLockExclusive(&ending); }

static void NTAPI at_thread(void *module, DWORD why, void *reserved) {
    (void)module, (void)reserved;
    if (why != DLL_THREAD_DETACH || !turn.running || !turn.marks) return;
    lock_ended();
    ended.at = room_for(ended.at, &ended.room, ended.count + 1, sizeof *ended.at);
    ended.at[ended.count++] = (Thread){own_id(), thread_clock()};
    unlock_ended();
}

#pragma section(".CRT$XLP", long, read)
__declspec(allocate(".CRT$XLP")) extern const PIMAGE_TLS_CALLBACK pace_at_thread;
const PIMAGE_TLS_CALLBACK pace_at_thread = at_thread;
#pragma comment(linker, "/INCLUDE:_tls_used")
#pragma comment(linker, "/INCLUDE:pace_at_thread")

typedef LONG(NTAPI *NextThread)(HANDLE, HANDLE, ACCESS_MASK, ULONG, ULONG, PHANDLE);

static void look_at_threads(Threads *found) {
    if (in_wine()) {
        linux_threads(found);
        return;
    }
    static NextThread next;
    if (!next) next = (NextThread)(void *)GetProcAddress(GetModuleHandleW(L"ntdll.dll"), "NtGetNextThread");
    found->count = 0;
    HANDLE last = NULL, thread = NULL;
    while (next && next(GetCurrentProcess(), last, THREAD_QUERY_LIMITED_INFORMATION, 0, 0, &thread) >= 0) {
        ULONG64 cycles = 0;
        QueryThreadCycleTime(thread, &cycles);
        found->at = room_for(found->at, &found->room, found->count + 1, sizeof *found->at);
        found->at[found->count++] = (Thread){GetThreadId(thread), cycles};
        if (last) CloseHandle(last);
        last = thread;
    }
    if (last) CloseHandle(last);
}

typedef struct CardInfo { UINT adapter; LUID id; ULONG sources; BOOL precise; } CardInfo;
typedef struct CardList { ULONG count; CardInfo *cards; } CardList;
typedef struct CardMemory {
    HANDLE process;
    UINT adapter;
    int group;
    UINT64 budget, usage, reserved, may_reserve;
    UINT physical;
} CardMemory;
typedef LONG(APIENTRY *ListCards)(CardList *);
typedef LONG(APIENTRY *AskMemory)(CardMemory *);

static void card_memory(Memory *out) {
    static CardInfo *cards;
    static size_t room;
    static ULONG count;
    static AskMemory ask;
    if (!ask) {
        HMODULE system = LoadLibraryExW(L"gdi32.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
        ListCards list = system ? (ListCards)(void *)GetProcAddress(system, "D3DKMTEnumAdapters2") : NULL;
        ask = system ? (AskMemory)(void *)GetProcAddress(system, "D3DKMTQueryVideoMemoryInfo") : NULL;
        CardList all = {0};
        if (list && ask && list(&all) >= 0) {
            cards = room_for(cards, &room, all.count, sizeof *cards);
            all.cards = cards;
            if (list(&all) >= 0) count = all.count;
        }
        if (!count) {
            ask = NULL;
            return;
        }
    }
    for (ULONG at = 0; at < count; at++) {
        for (int group = 0; group < 2; group++) {
            CardMemory one = {.adapter = cards[at].adapter, .group = group};
            if (ask(&one) >= 0) *(group ? &out->card_shared : &out->card) += one.usage;
        }
    }
}

static Memory memory_now(void) {
    if (in_wine()) return linux_memory();
    Memory out = {0};
    PROCESS_MEMORY_COUNTERS_EX2 told = {.cb = sizeof told};
    if (GetProcessMemoryInfo(GetCurrentProcess(), (PROCESS_MEMORY_COUNTERS *)&told, sizeof told)) {
        out.committed = told.PrivateUsage;
        out.private_set = told.PrivateWorkingSetSize;
        out.whole_set = told.WorkingSetSize;
        out.peak_committed = told.PeakPagefileUsage;
    }
    if (turn.uses_card) card_memory(&out);
    return out;
}

static uint32_t processors(void) {
    DWORD_PTR mine = 0, all = 0;
    GetProcessAffinityMask(GetCurrentProcess(), &mine, &all);
    uint32_t count = 0;
    for (; mine; mine &= mine - 1) count++;
    return count;
}
#else
#include <sched.h>

static uint64_t thread_clock(void) { return linux_clock(THIS_THREAD); }
static uint64_t process_clock(void) { return linux_clock(WHOLE_PROCESS); }
static uint64_t wall_clock(void) { return linux_clock(MONOTONIC); }
static double wall_rate(void) { return 1e9; }
static uint64_t own_id(void) { return (uint64_t)linux_call(LINUX_OWN_ID, 0, 0, 0); }
static void look_at_threads(Threads *found) { linux_threads(found); }

static void lock_ended(void) {}
static void unlock_ended(void) {}
static Memory memory_now(void) { return linux_memory(); }

static uint32_t processors(void) {
    cpu_set_t mine;
    CPU_ZERO(&mine);
    return sched_getaffinity(0, sizeof mine, &mine) ? 0 : (uint32_t)CPU_COUNT(&mine);
}
#endif

static uint64_t burn(uint64_t loops) {
    uint64_t value = loops | 1;
    for (uint64_t at = 0; at < loops; at++) {
        value = value * 0x9e3779b97f4a7c15u + 1;
        __asm__ volatile("" : "+r"(value));
    }
    return value;
}

enum { TRIAL_LOOPS = 100000, TRIALS = 300, UNDISTURBED = TRIALS * 9 / 10 };

static int by_size(const void *a, const void *b) {
    uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return (x > y) - (x < y);
}

static int by_rate(const void *a, const void *b) {
    double x = *(const double *)a, y = *(const double *)b;
    return (x > y) - (x < y);
}

static void calibrate(void) {
    static double rates[TRIALS];
    uint64_t least = UINT64_MAX;
    wall_hz = wall_rate();
    for (int trial = 0; trial < TRIALS; trial++) {
        uint64_t t = thread_clock(), w = wall_clock();
        sink = burn(TRIAL_LOOPS);
        uint64_t w2 = wall_clock(), t2 = thread_clock();
        if (w2 - w < least) least = w2 - w;
        rates[trial] = (double)(t2 - t) / (double)(w2 - w) * wall_hz;
    }
    qsort(rates, TRIALS, sizeof *rates, by_rate);
    thread_hz = rates[UNDISTURBED];
    loops_a_ns = TRIAL_LOOPS / ((double)least / wall_hz * 1e9);
}

static void probe(void) {
    enum { COUNT = 1001 };
    static uint64_t nothing[COUNT], fixed[COUNT];
    for (int at = 0; at < COUNT; at++) {
        uint64_t from = thread_clock();
        nothing[at] = thread_clock() - from;
        from = thread_clock();
        sink = burn(TRIAL_LOOPS / 10);
        fixed[at] = thread_clock() - from;
    }
    qsort(nothing, COUNT, sizeof *nothing, by_size);
    qsort(fixed, COUNT, sizeof *fixed, by_size);
    printf("probe %" PRIu64 " %" PRIu64 "\n", nothing[COUNT / 2], fixed[COUNT / 2]);
}

static void report(void) {
    uint32_t did = turn.round <= turn.warm ? 0 : turn.round - turn.warm;
    for (uint32_t at = 0; at < turn.count && at < did; at++) {
        const Sample *one = &samples[at];
        printf("sample %" PRIu64 " %" PRIu64 " %" PRIu64 " %016" PRIx64 " %.1f", one->thread, one->wall, one->process, one->answer, one->card);
        for (size_t stage = one->first; stage < one->first + one->stages; stage++) {
            const Stage *held = &stages[stage];
            printf(" %" PRIu64 ":%" PRIu64 ":%" PRIu64 ":%" PRIu64 ":%" PRIu64, held->wall, held->own, held->busiest, held->total, held->timer);
        }
        putchar('\n');
    }
    Memory held = memory_now();
    printf("done %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 "\n", held.committed, held.private_set, held.whole_set,
           held.peak_committed, held.card, held.card_shared);
    fflush(stdout);
}

int32_t pace_open(void) {
    look_at_threads(&now);
    calibrate();
    printf("pace 1 %.0f %.0f %.6f %u\n", thread_hz, wall_hz, loops_a_ns, processors());
    fflush(stdout);
    return thread_hz > 0;
}

int32_t pace_next(void) {
    if (turn.running) report();
    turn.running = 0;
    char line[160];
    while (fgets(line, sizeof line, stdin)) {
        double extra_ns = 0;
        if (sscanf(line, "turn %u %u %u %u %lf %u", &turn.operation, &turn.input, &turn.warm, &turn.count, &extra_ns, &turn.marks) == 6) {
            turn.burn = (uint64_t)(extra_ns * loops_a_ns + 0.5);
            turn.round = 0;
            turn.running = 1;
            stage_count = 0;
            samples = room_for(samples, &sample_room, turn.count, sizeof *samples);
            memset(samples, 0, turn.count * sizeof *samples);
            return 1;
        }
        if (strncmp(line, "probe", 5)) return 0;
        probe();
        fflush(stdout);
    }
    return 0;
}

uint32_t pace_operation(void) { return turn.operation; }
uint32_t pace_input(void) { return turn.input; }
uint32_t pace_rounds(void) { return turn.warm + turn.count; }

static Sample *current(void) {
    if (!turn.running || turn.round <= turn.warm || turn.round - turn.warm > turn.count) return NULL;
    return &samples[turn.round - turn.warm - 1];
}

static uint64_t since_the_mark(Thread thread) {
    for (size_t old = 0; old < before.count; old++) {
        if (before.at[old].id == thread.id && before.at[old].clock <= thread.clock) return thread.clock - before.at[old].clock;
    }
    return thread.clock;
}

static void end_stage(uint64_t wall) {
    Stage stage = {.wall = wall - stage_wall, .timer = stage_timer, .total = process_clock() - stage_process};
    lock_ended();
    look_at_threads(&now);
    uint64_t me = own_id(), seen = 0;
    for (size_t at = 0; at < now.count + ended.count; at++) {
        Thread thread = at < now.count ? now.at[at] : ended.at[at - now.count];
        uint64_t ran = since_the_mark(thread);
        for (size_t gone = 0; at < now.count && gone < ended.count; gone++) {
            if (ended.at[gone].id == thread.id) ran = 0;
        }
        seen += ran;
        if (ran > stage.busiest) stage.busiest = ran;
        if (thread.id == me) stage.own = ran;
    }
    unlock_ended();
    if (stage.total > seen && stage.total - seen > stage.busiest) stage.busiest = stage.total - seen;
    stages = room_for(stages, &stage_room, stage_count + 1, sizeof *stages);
    stages[stage_count++] = stage;
    Sample *one = current();
    if (one) one->stages++;
}

static void begin_stage(void) {
    stage_timer = 0;
    lock_ended();
    ended.count = 0;
    look_at_threads(&before);
    unlock_ended();
    stage_process = process_clock();
    stage_wall = wall_clock();
}

void pace_start(void) {
    turn.round++;
    Sample *one = current();
    if (one) one->first = stage_count;
    if (turn.marks) begin_stage();
    start_process = process_clock();
    start_wall = wall_clock();
    start_thread = thread_clock();
}

void pace_mark(void) {
    if (!turn.marks) return;
    end_stage(wall_clock());
    begin_stage();
}

void pace_timer(uint64_t ns) { stage_timer += ns; }

void pace_stop(void) {
    if (turn.burn) {
        pace_mark();
        sink = burn(turn.burn);
    }
    uint64_t thread = thread_clock(), wall = wall_clock(), process = process_clock();
    if (turn.marks) end_stage(wall);
    Sample *one = current();
    if (one) {
        one->thread = thread - start_thread;
        one->wall = wall - start_wall;
        one->process = process - start_process;
    } else if (turn.round == turn.warm) {
        stage_count = 0;
    }
}

void pace_answer(uint64_t digest) {
    Sample *one = current();
    if (one) one->answer = digest;
}

void pace_card(uint64_t from, uint64_t to, double ns_a_tick) {
    turn.uses_card = 1;
    Sample *one = current();
    if (one) one->card = (double)(to - from) * ns_a_tick;
}
