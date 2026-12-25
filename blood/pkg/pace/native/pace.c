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

typedef struct Thread { uint64_t id, clock, aside; } Thread;
typedef struct Aside { uint64_t id, spent, since, deep; } Aside;
typedef struct Stage { uint64_t wall, alone, ran, before, after, busiest, helpers, timer; int waited, gave_up; } Stage;
typedef struct Sample {
    uint64_t thread, wall, process, outside, answer;
    int64_t behind;
    double card, awaited;
    uint32_t cards, sent;
    size_t first, stages;
    int answered, sends;
} Sample;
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
static Aside *asides;
static size_t aside_count, aside_room;
typedef struct Moment { uint64_t before, process, wall, thread; int gave_up; } Moment;
static Moment round_began, stage_began, helpers_began, stopped;
static struct { uint64_t handed_at, timer; Moment began; int handed, waiting; } wait;
static volatile uint64_t frame_thread;
static int in_a_round;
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

enum { LINUX_READ = 0, LINUX_OPEN = 2, LINUX_CLOSE = 3, LINUX_LIST = 217, LINUX_CLOCK = 228, LINUX_OWN_ID = 186, LINUX_USED = 98, LINUX_FOLDER = 0x10000 };
enum { MONOTONIC = 1, WHOLE_PROCESS = 2, THIS_THREAD = 3 };

static uint64_t linux_clock(int64_t which) {
    int64_t at[2] = {0, 0};
    linux_call(LINUX_CLOCK, which, (int64_t)(uintptr_t)at, 0);
    return (uint64_t)at[0] * 1000000000u + (uint64_t)at[1];
}

static int linux_gave_up(void) {
    enum { OF_THIS_THREAD = 1, BY_ITSELF = 16 };
    static _Thread_local int64_t last;
    int64_t used[18] = {0};
    linux_call(LINUX_USED, OF_THIS_THREAD, (int64_t)(uintptr_t)used, 0);
    int64_t before_this = last;
    last = used[BY_ITSELF];
    return last != before_this;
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
            found->at[found->count++] = (Thread){.id = (uint64_t)id, .clock = linux_clock(~id * 8 + 6)};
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
static uint64_t caller(void) { return GetCurrentThreadId(); }

typedef DWORD(WINAPI *WatchThread)(HANDLE, DWORD, DWORD64, HANDLE *);
typedef DWORD(WINAPI *AskWatch)(HANDLE, DWORD, PERFORMANCE_DATA *);
static WatchThread watch_thread;
static AskWatch ask_watch;
static _Thread_local HANDLE watch;

static void watch_this_thread(void) {
    if (watch || on_linux()) return;
    if (!watch_thread) {
        HMODULE system = GetModuleHandleW(L"kernel32.dll");
        ask_watch = (AskWatch)(void *)GetProcAddress(system, "ReadThreadProfilingData");
        watch_thread = (WatchThread)(void *)GetProcAddress(system, "EnableThreadProfiling");
    }
    if (!watch_thread || !ask_watch || watch_thread(GetCurrentThread(), THREAD_PROFILING_FLAG_DISPATCH, 0, &watch)) watch = NULL;
}

static int gave_up(void) {
    enum { RATE_CONTROL = 24, QUANTUM_END = 30, DISPATCH = 31, PREEMPTED = 32, PREEMPTED_LATER = 38 };
    static const uint64_t by_others = 1ull << RATE_CONTROL | 1ull << QUANTUM_END | 1ull << DISPATCH | 1ull << PREEMPTED | 1ull << PREEMPTED_LATER;
    if (on_linux()) return linux_gave_up();
    PERFORMANCE_DATA told = {.Size = sizeof told, .Version = PERFORMANCE_DATA_VERSION};
    if (!watch || ask_watch(watch, READ_THREAD_PROFILING_FLAG_DISPATCHING, &told)) return 1;
    return (told.WaitReasonBitMap & ~by_others) != 0;
}

static SRWLOCK threads = SRWLOCK_INIT;

static SRWLOCK known = SRWLOCK_INIT;

static void lock_known(void) { AcquireSRWLockExclusive(&known); }
static void unlock_known(void) { ReleaseSRWLockExclusive(&known); }
static void lock_threads(void) { AcquireSRWLockExclusive(&threads); }
static void unlock_threads(void) { ReleaseSRWLockExclusive(&threads); }
static void forget_thread(void);

static void NTAPI at_thread(void *module, DWORD why, void *reserved) {
    (void)module, (void)reserved;
    if (why == DLL_THREAD_DETACH) forget_thread();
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
        found->at[found->count++] = (Thread){.id = GetThreadId(thread), .clock = cycles};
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
static uint64_t caller(void) { return (uint64_t)pthread_self(); }
static void watch_this_thread(void) {}
static int gave_up(void) { return linux_gave_up(); }
static void look_at_threads(Threads *found) { linux_threads(found); }

static pthread_mutex_t threads = PTHREAD_MUTEX_INITIALIZER;

static pthread_mutex_t known = PTHREAD_MUTEX_INITIALIZER;

static void lock_known(void) { pthread_mutex_lock(&known); }
static void unlock_known(void) { pthread_mutex_unlock(&known); }
static void lock_threads(void) { pthread_mutex_lock(&threads); }
static void unlock_threads(void) { pthread_mutex_unlock(&threads); }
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

static Aside *aside_of(uint64_t id) {
    for (size_t at = 0; at < aside_count; at++) {
        if (asides[at].id == id) return &asides[at];
    }
    return NULL;
}

static uint64_t aside_until(uint64_t id, uint64_t clock) {
    const Aside *one = aside_of(id);
    if (!one) return 0;
    return one->spent + (one->deep && clock > one->since ? clock - one->since : 0);
}

#ifdef _WIN32
static void forget_thread(void) {
    if (!turn.running && !aside_count) return;
    uint64_t me = own_id();
    lock_threads();
    uint64_t clock = thread_clock();
    if (turn.running && turn.flags & COUNT_STAGES) {
        ended.at = room_for(ended.at, &ended.room, ended.count + 1, sizeof *ended.at);
        ended.at[ended.count++] = (Thread){.id = me, .clock = clock, .aside = aside_until(me, clock)};
    }
    Aside *one = aside_of(me);
    if (one) *one = asides[--aside_count];
    unlock_threads();
}
#endif

void pace_aside(int32_t begins) {
    uint64_t me = own_id();
    lock_threads();
    uint64_t clock = thread_clock();
    Aside *one = aside_of(me);
    if (!one) {
        asides = room_for(asides, &aside_room, aside_count + 1, sizeof *asides);
        one = &asides[aside_count++];
        *one = (Aside){.id = me};
    }
    if (begins) {
        if (!one->deep++) one->since = clock;
    } else if (!one->deep) {
        fputs("pace: a thread ends work aside that it never began\n", stderr);
        exit(3);
    } else if (!--one->deep) {
        one->spent += clock - one->since;
    }
    unlock_threads();
}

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
    at.gave_up = gave_up();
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
        printf("sample %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 " %.1f %.1f %u ", one->thread, one->wall, one->process, one->outside, one->card, one->awaited, one->cards);
        if (one->sends) printf("%u ", one->sent);
        else printf("- ");
        if (one->answered) printf("%016" PRIx64, one->answer);
        else putchar('-');
        if (one->behind >= 0) printf(" %" PRId64, one->behind);
        else printf(" -");
        for (size_t stage = one->first; stage < one->first + one->stages; stage++) {
            const Stage *held = &stages[stage];
            printf(" %" PRIu64 ":%" PRIu64 ":%" PRIu64 ":%" PRIu64 ":%" PRIu64 ":%" PRIu64 ":%" PRIu64 ":%" PRIu64 ":%d:%d", held->wall, held->alone, held->ran, held->before, held->after, held->busiest, held->helpers,
                   held->timer, held->waited, held->gave_up);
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
    printf("pace 5 %.0f %.0f %.6f %u %" PRIu64 "\n", thread_hz, wall_hz, loops_a_ns, processors(), cache_bytes);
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

static Thread since_the_wait(Thread thread) {
    for (size_t old = 0; old < before.count; old++) {
        const Thread *one = &before.at[old];
        if (one->id == thread.id && one->clock <= thread.clock && one->aside <= thread.aside) return (Thread){thread.id, thread.clock - one->clock, thread.aside - one->aside};
    }
    return thread;
}

static void look_at_helpers(Threads *found) {
    look_at_threads(found);
    for (size_t at = 0; at < found->count; at++) found->at[at].aside = aside_until(found->at[at].id, found->at[at].clock);
}

static void count_helpers(Stage *stage, Moment until) {
    uint64_t me = own_id(), seen = 0, others = others_between(helpers_began, until);
    lock_threads();
    look_at_helpers(&now);
    for (size_t at = 0; at < now.count + ended.count; at++) {
        Thread other = at < now.count ? now.at[at] : ended.at[at - now.count];
        if (other.id == me) continue;
        int gone = 0;
        for (size_t one = 0; at < now.count && one < ended.count; one++) gone |= ended.at[one].id == other.id;
        if (gone) continue;
        Thread ran = since_the_wait(other);
        uint64_t waited_for = ran.clock > ran.aside ? ran.clock - ran.aside : 0;
        seen += ran.clock;
        stage->helpers += waited_for;
        if (waited_for > stage->busiest) stage->busiest = waited_for;
    }
    Threads last = before;
    before = now;
    now = last;
    ended.count = 0;
    unlock_threads();
    uint64_t unseen = others > seen ? others - seen : 0;
    stage->helpers += unseen;
    if (unseen > stage->busiest) stage->busiest = unseen;
    helpers_began = starting();
}

static void end_stage(Moment at) {
    Moment alone = wait.waiting ? wait.began : at;
    Stage stage = {.wall = at.wall - stage_began.wall, .alone = alone.wall - stage_began.wall, .ran = alone.thread - stage_began.thread, .timer = wait.timer, .waited = wait.waiting, .gave_up = alone.gave_up};
    stage.before = stage.ran;
    if (wait.waiting) {
        uint64_t from = wait.handed && !wait.timer ? wait.handed_at : wait.began.thread;
        stage.before = from - stage_began.thread;
        stage.after = at.thread - from;
        count_helpers(&stage, at);
        wait.handed = wait.waiting = 0;
        wait.timer = 0;
    }
    stages = room_for(stages, &stage_room, stage_count + 1, sizeof *stages);
    stages[stage_count++] = stage;
    Sample *one = current();
    if (one) one->stages++;
}

static void only_the_frame(const char *call) {
    if (!turn.running || !frame_thread || caller() == frame_thread) return;
    fprintf(stderr, "pace: `%s` by another thread than the one that began the round. What a helper does is counted without it, or said to be `aside`\n", call);
    exit(3);
}

static int counts(const char *call) {
    if (!(turn.flags & COUNT_STAGES)) return 0;
    only_the_frame(call);
    return in_a_round;
}

void pace_start(void) {
    frame_thread = caller();
    in_a_round = 1;
    watch_this_thread();
    if (turn.flags & EMPTY_CACHE && turn.round + 1 >= turn.warm) empty_the_cache();
    turn.round++;
    Sample *one = current();
    if (one) one->first = stage_count;
    if (turn.flags & COUNT_STAGES) {
        wait.handed = wait.waiting = 0;
        wait.timer = 0;
        lock_threads();
        ended.count = 0;
        look_at_helpers(&before);
        unlock_threads();
    }
    round_began = helpers_began = starting();
    count_outside(round_began);
    stage_began = round_began;
    gave_up();
    round_began.thread = stage_began.thread = thread_clock();
}

void pace_mark(void) {
    if (!counts("mark")) return;
    end_stage(stopping());
    look_at_memory(&(Memory){0});
    gave_up();
    stage_began = starting();
    if (wait.handed) wait.handed_at = stage_began.thread;
}

void pace_hand(void) {
    if (!counts("hand")) return;
    wait.handed_at = thread_clock();
    wait.handed = 1;
}

void pace_wait(void) {
    if (!counts("wait") || wait.waiting) return;
    wait.began.gave_up = gave_up();
    wait.began.wall = wall_clock();
    wait.began.thread = thread_clock();
    wait.waiting = 1;
}

void pace_timer(uint64_t ns) {
    if (!counts("timer")) return;
    pace_wait();
    wait.timer += ns;
}

void pace_stop(void) {
    only_the_frame("stop");
    if (!in_a_round) return;
    if (turn.burn) {
        pace_mark();
        sink = burn(turn.burn);
    }
    stopped = stopping();
    if (turn.flags & COUNT_STAGES) end_stage(stopped);
    in_a_round = 0;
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
    if (!one) return;
    one->card += (double)(to - from) * ns_a_tick;
    one->cards++;
}

void pace_card_awaited(uint64_t from, uint64_t to, double ns_a_tick) {
    pace_card(from, to, ns_a_tick);
    Sample *one = current();
    if (one) one->awaited += (double)(to - from) * ns_a_tick;
}

void pace_sent(uint32_t count) {
    Sample *one = current();
    if (!one) return;
    one->sent += count;
    one->sends = 1;
}

enum { NOTHING, ONE, TWO, CHAIN, FIRST_IS_LONG, KEEPS, THREADS_END, TAKES_AND_GIVES, HANDS_OVER, WORKS_LATER, WAITS_UNTOLD, READS_A_FIELD, UNEVEN_STAGES };
enum { OTHERS_WORK_ON = UNEVEN_STAGES + 1, OTHERS_WORK_ASIDE, SIDE_BY_SIDE, HANDED_UNSAID, HANDED_TWICE, WAITS_SO_LONG, WAITS_TWICE };
enum { OTHERS_MARK = WAITS_TWICE + 1, LOCKED_OUT, WAITS_LOCKED_OUT, HELPS_THE_HELPER, WAITS_BETWEEN, LONG_WORK, CARD_COMES_AFTER, CARD_IS_AWAITED };
enum { UNIT = 1000000, A_MOMENT = UNIT / 20, MEBIBYTE = 1 << 20, LINES = 1 << 16, WAIT_MS = 3 };

typedef struct Helper { Signal asked, done; uint64_t units; struct Helper *next; int aside, late, marks; } Helper;
typedef struct Line { uint32_t next; char rest[60]; } Line;

static void work(uint64_t units) {
    uint64_t value = burn(units * UNIT);
    __asm__ volatile("" : : "r"(value));
}

static ENTRY help(void *which) {
    Helper *me = which;
    for (;;) {
        take(me->asked);
        if (me->aside) pace_aside(1);
        if (me->marks) pace_wait();
        work(me->units);
        if (me->marks) pace_mark();
        if (me->aside) pace_aside(0);
        if (me->next) give(me->next->asked);
        else give(me->done);
    }
}

static ENTRY hold(void *signals) {
    Signal *held = signals;
    for (;;) {
        take(held[0]);
        lock_known();
        give(held[1]);
        take(held[2]);
        sink = burn(A_MOMENT);
        unlock_known();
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
    one->aside = one->marks = 0;
    one->next = NULL;
    give(one->asked);
}

static void hand_for_later(int which, uint64_t units, int aside) {
    Helper *one = helper(which);
    one->units = units;
    one->aside = aside;
    one->next = NULL;
    one->late = 1;
    give(one->asked);
}

static void hand_on(uint64_t units, uint64_t then) {
    helper(1)->units = then;
    helper(1)->aside = helper(1)->marks = helper(0)->aside = helper(0)->marks = 0;
    helper(1)->next = NULL;
    helper(0)->next = helper(1);
    helper(0)->units = units;
    give(helper(0)->asked);
}

static Signal held_lock[3];

static void have_it_locked(void) {
    if (!held_lock[0]) {
        for (int at = 0; at < 3; at++) held_lock[at] = new_signal();
        begin(hold, held_lock);
    }
    give(held_lock[0]);
    take(held_lock[1]);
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
    for (int which = 0; which < 2; which++) {
        if (helper(which)->late) take(helper(which)->done);
        helper(which)->late = 0;
    }
    if (kind == READS_A_FIELD && !field) {
        field = filled(LINES * sizeof *field);
        for (uint32_t line = 0; line < LINES; line++) field[line].next = (line * 28629u + 12345u) % LINES;
    }
    if (kind == OTHERS_WORK_ON || kind == OTHERS_WORK_ASIDE || kind == OTHERS_MARK) {
        helper(1)->marks = kind == OTHERS_MARK;
        hand_for_later(1, kind == OTHERS_MARK ? 1 : 3, kind != OTHERS_WORK_ON);
    }
    if (kind == LOCKED_OUT || kind == WAITS_LOCKED_OUT) have_it_locked();
    pace_start();
    if (kind == SIDE_BY_SIDE || kind == HANDED_UNSAID || kind == HANDED_TWICE) {
        if (kind != HANDED_UNSAID) pace_hand();
        hand(0, kind == HANDED_TWICE ? 1 : 2);
    }
    if (kind == WAITS_SO_LONG) {
        pace_hand();
        hand_for_later(0, 8, 0);
    }
    if (kind != NOTHING && kind != HANDS_OVER && kind != READS_A_FIELD && kind != LOCKED_OUT && kind != WAITS_LOCKED_OUT) work(kind == TWO || kind == OTHERS_MARK ? 2 : kind == LONG_WORK ? 30 : kind == FIRST_IS_LONG && at == 0 ? 5 : 1);
    switch (kind) {
    case OTHERS_WORK_ASIDE:
        pace_hand();
        hand(0, 1);
        pace_wait();
        take(helper(0)->done);
        pace_mark();
        break;
    case HANDED_TWICE:
        pace_hand();
        hand(1, 1);
        pace_wait();
        take(helper(1)->done);
        take(helper(0)->done);
        break;
    case SIDE_BY_SIDE:
    case HANDED_UNSAID:
        pace_wait();
        take(helper(0)->done);
        break;
    case WAITS_TWICE:
        for (int wait = 0; wait < 2; wait++) {
            pace_wait();
            hand(0, 1);
            take(helper(0)->done);
            pace_mark();
        }
        break;
    case WAITS_SO_LONG:
        pace_wait();
        sleep_for(WAIT_MS);
        pace_timer(WAIT_MS * 1000000);
        pace_mark();
        break;
    case CHAIN:
    case UNEVEN_STAGES:
        pace_mark();
        pace_wait();
        hand(0, 2);
        hand(1, 2);
        take(helper(0)->done);
        take(helper(1)->done);
        if (kind == UNEVEN_STAGES && at % 2) break;
        pace_mark();
        pace_wait();
        sleep_for(WAIT_MS);
        pace_timer(WAIT_MS * 1000000);
        break;
    case KEEPS:
        if (!kept) kept = filled(64 * MEBIBYTE);
        break;
    case THREADS_END: {
        pace_mark();
        pace_wait();
        Began ending[3];
        for (uintptr_t units = 1; units <= 3; units++) ending[units - 1] = begin(work_and_end, (void *)units);
        for (int one = 0; one < 3; one++) join(ending[one]);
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
    case LOCKED_OUT:
    case WAITS_LOCKED_OUT:
        give(held_lock[2]);
        lock_known();
        unlock_known();
        if (kind == LOCKED_OUT) break;
        pace_wait();
        hand(0, 1);
        take(helper(0)->done);
        break;
    case HELPS_THE_HELPER:
    case CARD_COMES_AFTER:
        pace_wait();
        hand_on(2, 1);
        take(helper(1)->done);
        break;
    case CARD_IS_AWAITED:
        pace_wait();
        hand_for_later(0, 1, 1);
        take(helper(0)->done);
        helper(0)->late = 0;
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
    if (kind == CARD_COMES_AFTER) pace_card(0, UNIT, 1 / loops_a_ns);
    if (kind == CARD_IS_AWAITED) pace_card_awaited(0, UNIT, 1 / loops_a_ns);
    if (kind == WORKS_LATER) hand_for_later(0, 1, 0);
    if (kind == WAITS_BETWEEN) {
        pace_wait();
        hand(0, 1);
        take(helper(0)->done);
        pace_mark();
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
        in_a_round = 0;
        frame_thread = 0;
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
