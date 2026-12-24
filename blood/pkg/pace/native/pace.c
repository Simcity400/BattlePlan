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
typedef struct Stage { uint64_t wall, busiest, total, timer; } Stage;
typedef struct Sample { uint64_t thread, wall, process, outside, answer; int64_t behind; double card; size_t first, stages; int answered; } Sample;
typedef struct Memory { uint64_t committed, private_set, peak_committed, peak_private, card; } Memory;
typedef struct Threads { Thread *at; size_t count, room; } Threads;

enum { COUNT_STAGES = 1, EMPTY_CACHE = 2, SETTLED = 4 };

static struct {
    uint32_t operation, input, warm, count, flags, after, round;
    uint64_t burn;
    int running, uses_card;
} turn;
static Sample *samples, *finished;
static size_t sample_room;
static Stage *stages;
static size_t stage_count, stage_room;
static Threads before, now, ended;
typedef struct Moment { uint64_t before, process, wall, thread; } Moment;
static Moment round_began, stage_began, stopped;
static uint64_t stage_timer;
static uint64_t most_private, most_committed, cache_bytes;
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
    __asm__ volatile("syscall" : "=a"(answer) : "a"(number), "D"(a), "S"(b), "d"(c) : "rcx", "r8", "r9", "r10", "r11", "xmm0", "xmm1", "xmm2", "xmm3", "xmm4", "xmm5", "memory");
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
    static const char *const names[] = {"VmData:", "RssAnon:"};
    uint64_t bytes[2] = {0};
    for (int at = 0; at < 2; at++) {
        const char *line = strstr(told, names[at]);
        if (line) bytes[at] = strtoull(line + strlen(names[at]), NULL, 10) * 1024;
    }
    return (Memory){.committed = bytes[0], .private_set = bytes[1]};
}

#ifdef _WIN32
#include <windows.h>
#include <psapi.h>

static int on_linux(void) {
    static int known = -1;
    if (known < 0) known = GetProcAddress(GetModuleHandleW(L"ntdll.dll"), "wine_get_version") != NULL && linux_clock(MONOTONIC) != 0;
    return known;
}

static uint64_t thread_clock(void) {
    if (on_linux()) return linux_clock(THIS_THREAD);
    ULONG64 cycles = 0;
    QueryThreadCycleTime(GetCurrentThread(), &cycles);
    return cycles;
}

static uint64_t process_clock(void) {
    if (on_linux()) return linux_clock(WHOLE_PROCESS);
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

static uint64_t own_id(void) { return on_linux() ? (uint64_t)linux_call(LINUX_OWN_ID, 0, 0, 0) : GetCurrentThreadId(); }

static SRWLOCK ending = SRWLOCK_INIT;

static void lock_ended(void) { AcquireSRWLockExclusive(&ending); }
static void unlock_ended(void) { ReleaseSRWLockExclusive(&ending); }

static void NTAPI at_thread(void *module, DWORD why, void *reserved) {
    (void)module, (void)reserved;
    if (why != DLL_THREAD_DETACH || !turn.running || !(turn.flags & COUNT_STAGES)) return;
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
    if (on_linux()) {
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
            if (ask(&one) >= 0) out->card += one.usage;
        }
    }
}

static Memory memory_now(void) {
    if (on_linux()) return linux_memory();
    Memory out = {0};
    PROCESS_MEMORY_COUNTERS_EX2 told = {.cb = sizeof told};
    if (GetProcessMemoryInfo(GetCurrentProcess(), (PROCESS_MEMORY_COUNTERS *)&told, sizeof told)) {
        out.committed = told.PrivateUsage;
        out.private_set = told.PrivateWorkingSetSize;
        out.peak_committed = told.PeakPagefileUsage;
    }
    return out;
}

static void sleep_for(uint32_t ms) { Sleep(ms); }

static uint64_t largest_cache(void) {
    DWORD size = 0;
    uint64_t largest = 0;
    GetLogicalProcessorInformationEx(RelationCache, NULL, &size);
    char *told = size ? malloc(size) : NULL;
    if (told && GetLogicalProcessorInformationEx(RelationCache, (SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *)(void *)told, &size)) {
        for (DWORD at = 0; at < size;) {
            const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *one = (const void *)(told + at);
            if (one->Cache.CacheSize > largest) largest = one->Cache.CacheSize;
            at += one->Size;
        }
    }
    free(told);
    return largest;
}

static void *shared_room(uint64_t bytes) {
    HANDLE file = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, (DWORD)(bytes >> 32), (DWORD)bytes, NULL);
    return file ? MapViewOfFile(file, FILE_MAP_WRITE, 0, 0, 0) : NULL;
}

typedef HANDLE Signal;
#define ENTRY DWORD WINAPI
static Signal new_signal(void) { return CreateEventW(NULL, FALSE, FALSE, NULL); }
static void give(Signal signal) { SetEvent(signal); }
static void take(Signal signal) { WaitForSingleObject(signal, INFINITE); }
static HANDLE begin(LPTHREAD_START_ROUTINE entry, void *with) { return CreateThread(NULL, 0, entry, with, 0, NULL); }
static void join(HANDLE thread) {
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
}
typedef HANDLE Began;

static uint32_t processors(void) {
    DWORD_PTR mine = 0, all = 0;
    GetProcessAffinityMask(GetCurrentProcess(), &mine, &all);
    uint32_t count = 0;
    for (; mine; mine &= mine - 1) count++;
    return count;
}
#else
#include <pthread.h>
#include <sched.h>
#include <semaphore.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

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

static void card_memory(Memory *out) { (void)out; }
static void sleep_for(uint32_t ms) { nanosleep(&(struct timespec){ms / 1000, (long)(ms % 1000) * 1000000}, NULL); }

static uint64_t largest_cache(void) {
    long largest = sysconf(_SC_LEVEL3_CACHE_SIZE), smaller = sysconf(_SC_LEVEL2_CACHE_SIZE);
    if (smaller > largest) largest = smaller;
    return largest > 0 ? (uint64_t)largest : 0;
}

static void *shared_room(uint64_t bytes) {
    void *room = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    return room == MAP_FAILED ? NULL : room;
}

typedef sem_t *Signal;
#define ENTRY void *
static Signal new_signal(void) {
    sem_t *made = malloc(sizeof *made);
    if (made) sem_init(made, 0, 0);
    return made;
}
static void give(Signal signal) { sem_post(signal); }
static void take(Signal signal) {
    while (sem_wait(signal)) {}
}
typedef pthread_t Began;
static Began begin(void *(*entry)(void *), void *with) {
    pthread_t made = 0;
    pthread_create(&made, NULL, entry, with);
    return made;
}
static void join(Began thread) { pthread_join(thread, NULL); }
#endif

static uint64_t burn(uint64_t loops) {
    uint64_t value = loops | 1;
    for (uint64_t at = 0; at < loops; at++) {
        value = value * 0x9e3779b97f4a7c15u + 1;
        __asm__ volatile("" : "+r"(value));
    }
    return value;
}

enum { TRIAL_LOOPS = 100000, TRIALS = 300, QUICKEST = TRIALS / 10 };

typedef struct Trial { uint64_t wall, thread; } Trial;

static int by_size(const void *a, const void *b) {
    uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return (x > y) - (x < y);
}

static int by_rate(const void *a, const void *b) {
    const Trial *x = a, *y = b;
    double left = (double)x->thread * (double)y->wall, right = (double)y->thread * (double)x->wall;
    return (left > right) - (left < right);
}

static void calibrate(void) {
    static Trial trials[TRIALS];
    wall_hz = wall_rate();
    for (int at = 0; at < TRIALS; at++) {
        uint64_t w = wall_clock(), t = thread_clock();
        sink = burn(TRIAL_LOOPS);
        uint64_t w2 = wall_clock(), t2 = thread_clock();
        trials[at] = (Trial){w2 - w, t2 - t};
    }
    qsort(trials, TRIALS, sizeof *trials, by_size);
    loops_a_ns = TRIAL_LOOPS / ((double)trials[0].wall / wall_hz * 1e9);
    qsort(trials, QUICKEST, sizeof *trials, by_rate);
    thread_hz = (double)trials[QUICKEST / 2].thread / (double)trials[QUICKEST / 2].wall * wall_hz;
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

static void look_at_memory(Memory *held) {
    *held = memory_now();
    if (held->private_set > most_private) most_private = held->private_set;
    if (held->committed > most_committed) most_committed = held->committed;
    if (held->peak_committed < most_committed) held->peak_committed = most_committed;
    held->peak_private = most_private;
}

static void empty_the_cache(void) {
    static volatile char *room;
    uint64_t size = cache_bytes * 3;
    if (!room && !(room = size ? shared_room(size) : NULL)) {
        fputs("pace: the cache cannot be emptied, its size is not known or there is no memory\n", stderr);
        exit(3);
    }
    for (uint64_t at = 0; at < size; at += 64) room[at]++;
}

static Moment starting(void) {
    Moment at = {.before = thread_clock()};
    at.process = process_clock();
    at.wall = wall_clock();
    at.thread = thread_clock();
    return at;
}

static Moment stopping(void) {
    Moment at = {.thread = thread_clock()};
    at.wall = wall_clock();
    at.before = at.thread;
    at.process = process_clock();
    return at;
}

static uint64_t others_between(Moment from, Moment to) {
    uint64_t own = to.before - from.before, all = to.process - from.process;
    return all > own ? all - own : 0;
}

static void count_outside(Moment until) {
    if (finished) finished->outside = others_between(stopped, until);
    finished = NULL;
}

static void report(void) {
    if (turn.after) sleep_for(turn.after);
    count_outside(starting());
    uint32_t did = turn.round <= turn.warm ? 0 : turn.round - turn.warm;
    for (uint32_t at = 0; at < turn.count && at < did; at++) {
        const Sample *one = &samples[at];
        printf("sample %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 " %.1f ", one->thread, one->wall, one->process, one->outside, one->card);
        if (one->answered) printf("%016" PRIx64, one->answer);
        else putchar('-');
        if (one->behind >= 0) printf(" %" PRId64, one->behind);
        else printf(" -");
        for (size_t stage = one->first; stage < one->first + one->stages; stage++) {
            const Stage *held = &stages[stage];
            printf(" %" PRIu64 ":%" PRIu64 ":%" PRIu64 ":%" PRIu64, held->wall, held->busiest, held->total, held->timer);
        }
        putchar('\n');
    }
    Memory held;
    look_at_memory(&held);
    if (turn.uses_card) card_memory(&held);
    printf("done %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 "\n", held.committed, held.private_set, held.peak_committed, held.peak_private, held.card);
    fflush(stdout);
    turn.running = 0;
}

void pace_open(void) {
    look_at_threads(&now);
    calibrate();
    cache_bytes = largest_cache();
    printf("pace 2 %.0f %.0f %.6f %u %" PRIu64 "\n", thread_hz, wall_hz, loops_a_ns, processors(), cache_bytes);
    fflush(stdout);
}

uint32_t pace_operation(void) { return turn.operation; }
uint32_t pace_input(void) { return turn.input; }
uint32_t pace_rounds(void) { return turn.warm + turn.count; }
int32_t pace_settled(void) { return (turn.flags & SETTLED) != 0; }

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

static void end_stage(Moment at) {
    Stage stage = {.wall = at.wall - stage_began.wall, .busiest = at.thread - stage_began.thread, .timer = stage_timer};
    uint64_t me = own_id(), seen = 0, others = others_between(stage_began, at);
    stage.total = stage.busiest + others;
    lock_ended();
    look_at_threads(&now);
    for (size_t at = 0; at < now.count + ended.count; at++) {
        Thread other = at < now.count ? now.at[at] : ended.at[at - now.count];
        uint64_t ran = other.id == me ? 0 : since_the_mark(other);
        for (size_t gone = 0; at < now.count && gone < ended.count; gone++) {
            if (ended.at[gone].id == other.id) ran = 0;
        }
        seen += ran;
        if (ran > stage.busiest) stage.busiest = ran;
    }
    unlock_ended();
    if (others > seen && others - seen > stage.busiest) stage.busiest = others - seen;
    stages = room_for(stages, &stage_room, stage_count + 1, sizeof *stages);
    stages[stage_count++] = stage;
    Sample *one = current();
    if (one) one->stages++;
}

static void begin_stage(void) {
    if (turn.flags & COUNT_STAGES) {
        stage_timer = 0;
        lock_ended();
        ended.count = 0;
        look_at_threads(&before);
        unlock_ended();
    }
    stage_began = starting();
}

void pace_start(void) {
    if (turn.flags & EMPTY_CACHE) empty_the_cache();
    turn.round++;
    Sample *one = current();
    if (one) one->first = stage_count;
    begin_stage();
    round_began = stage_began;
    count_outside(round_began);
    round_began.thread = stage_began.thread = thread_clock();
}

void pace_mark(void) {
    if (!(turn.flags & COUNT_STAGES)) return;
    end_stage(stopping());
    look_at_memory(&(Memory){0});
    begin_stage();
}

void pace_timer(uint64_t ns) { stage_timer += ns; }

void pace_stop(void) {
    if (turn.burn) {
        pace_mark();
        sink = burn(turn.burn);
    }
    stopped = stopping();
    if (turn.flags & COUNT_STAGES) end_stage(stopped);
    look_at_memory(&(Memory){0});
    Sample *one = current();
    if (one) {
        one->thread = stopped.thread - round_began.thread;
        one->wall = stopped.wall - round_began.wall;
        one->process = one->thread + others_between(round_began, stopped);
        finished = one;
    } else if (turn.round == turn.warm) {
        stage_count = 0;
    }
}

void pace_answer(uint64_t digest) {
    Sample *one = current();
    if (!one) return;
    one->answer = digest;
    one->answered = 1;
}

void pace_behind(uint32_t hours) {
    Sample *one = current();
    if (one) one->behind = hours;
}

void pace_card(uint64_t from, uint64_t to, double ns_a_tick) {
    turn.uses_card = 1;
    Sample *one = current();
    if (one) one->card = (double)(to - from) * ns_a_tick;
}

enum { NOTHING, ONE, TWO, CHAIN, FIRST_IS_LONG, KEEPS, THREADS_END, TAKES_AND_GIVES, HANDS_OVER, WORKS_LATER, WAITS_UNTOLD, READS_A_FIELD, UNEVEN_STAGES };
enum { UNIT = 1000000, MEBIBYTE = 1 << 20, LINES = 1 << 16, WAIT_MS = 3 };

typedef struct Helper { Signal asked, done; uint64_t units; } Helper;
typedef struct Line { uint32_t next; char rest[60]; } Line;

static void work(uint64_t units) {
    uint64_t value = burn(units * UNIT);
    __asm__ volatile("" : : "r"(value));
}

static ENTRY help(void *which) {
    Helper *me = which;
    for (;;) {
        take(me->asked);
        work(me->units);
        give(me->done);
    }
}

static ENTRY work_and_end(void *units) {
    work((uintptr_t)units);
    return 0;
}

static Helper *helper(int which) {
    static Helper helpers[2];
    Helper *one = &helpers[which];
    if (!one->asked) {
        one->asked = new_signal();
        one->done = new_signal();
        begin(help, one);
    }
    return one;
}

static void hand(int which, uint64_t units) {
    Helper *one = helper(which);
    one->units = units;
    give(one->asked);
}

static void *filled(size_t size) {
    char *room = malloc(size);
    if (!room) {
        fputs("pace: no memory for work of a known size\n", stderr);
        exit(3);
    }
    memset(room, 1, size);
    __asm__ volatile("" : : "r"(room) : "memory");
    return room;
}

static void known_round(uint32_t kind, uint32_t at) {
    static Line *field;
    static void *kept;
    static int later;
    if (later) take(helper(0)->done);
    later = 0;
    if (kind == READS_A_FIELD && !field) {
        field = filled(LINES * sizeof *field);
        for (uint32_t line = 0; line < LINES; line++) field[line].next = (line * 28629u + 12345u) % LINES;
    }
    pace_start();
    if (kind != NOTHING && kind != HANDS_OVER && kind != READS_A_FIELD) work(kind == TWO ? 2 : kind == FIRST_IS_LONG && at == 0 ? 5 : 1);
    switch (kind) {
    case CHAIN:
    case UNEVEN_STAGES:
        pace_mark();
        hand(0, 2);
        hand(1, 2);
        take(helper(0)->done);
        take(helper(1)->done);
        if (kind == UNEVEN_STAGES && at % 2) break;
        pace_mark();
        sleep_for(WAIT_MS);
        pace_timer(WAIT_MS * 1000000);
        break;
    case KEEPS:
        if (!kept) kept = filled(64 * MEBIBYTE);
        break;
    case THREADS_END: {
        pace_mark();
        Began threads[3];
        for (uintptr_t units = 1; units <= 3; units++) threads[units - 1] = begin(work_and_end, (void *)units);
        for (int one = 0; one < 3; one++) join(threads[one]);
        break;
    }
    case TAKES_AND_GIVES: {
        void *taken = filled(256 * MEBIBYTE);
        pace_mark();
        free(taken);
        break;
    }
    case HANDS_OVER:
        hand(0, 1);
        take(helper(0)->done);
        break;
    case WAITS_UNTOLD:
        sleep_for(WAIT_MS);
        break;
    case READS_A_FIELD: {
        uint32_t line = 0;
        for (int step = 0; step < LINES; step++) line = field[line].next;
        sink = line;
        break;
    }
    default:
        break;
    }
    pace_stop();
    if (kind == WORKS_LATER) {
        hand(0, 1);
        later = 1;
    }
}

int32_t pace_next(void) {
    if (turn.running) report();
    char line[160], what[8];
    while (fgets(line, sizeof line, stdin)) {
        double extra_ns = 0;
        if (!strncmp(line, "probe", 5)) {
            probe();
            fflush(stdout);
            continue;
        }
        if (sscanf(line, "%7s %u %u %u %u %lf %u %u", what, &turn.operation, &turn.input, &turn.warm, &turn.count, &extra_ns, &turn.flags, &turn.after) != 8) return 0;
        turn.burn = (uint64_t)(extra_ns * loops_a_ns + 0.5);
        turn.round = 0;
        turn.running = 1;
        stage_count = 0;
        samples = room_for(samples, &sample_room, turn.count, sizeof *samples);
        memset(samples, 0, turn.count * sizeof *samples);
        for (uint32_t at = 0; at < turn.count; at++) samples[at].behind = -1;
        if (strcmp(what, "known")) return 1;
        for (uint32_t at = 0; at < pace_rounds(); at++) known_round(turn.operation, at);
        report();
    }
    return 0;
}
