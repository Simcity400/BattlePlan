#include "ledger.h"
#include "../../../pkg/collector/native/crew.h"

typedef struct Asked { CrewDoor door; u64 job; } Asked;
static u32 ask(void *of) { Asked *asked = of; return asked->door(asked->job); }

static CrewContext context(void) { return (CrewContext){{core_phase, (u64)core_attempted_hour}}; }
static _Atomic(u32) away_from = CORE_NOBODY;
#if defined(_WIN32) && !defined(__clang__)
WIN_TLS_STORAGE_LOCAL(collector_helper, 4, ".long 0")
WIN_TLS_PTR(u32, collector_helper)
#define helper (*win_tls_at_collector_helper())
#else
static __declspec(thread) u32 helper;
#endif
static void begins(u32 crew) {
    if (crew == CREW_READERS) SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    helper = 1;
    core_is_ours = 1;
    hooks_ours_begins();
}
static void ends(u32 crew) {
    if (crew == CREW_READERS) core_stack_seen(OF_THE_CREW);
    hooks_ours_ends();
}
static u32 answer(u32 crew, CrewDoor door, u64 job, const CrewContext *given) {
    Asked asked = {door, job};
    core_phase = (u32)given->words[0];
    core_attempted_hour = (i64)given->words[1];
    if (crew != CREW_READERS) return core_answer(ask, &asked, "writing the recording");
    if (helper) core_keep_away(atomic_load(&away_from));
    core_moves();
    u32 answered = core_try(ask, &asked, "reading an hour");
    if (!answered && !core_is_gone()) core_reading_breaks("reading an hour");
    core_moves();
    return answered;
}
static const CrewRules rules = {context, answer, begins, ends, core_fall_on};
void core_crews_begin(void) { crew_rules(&rules); }

static u32 beside_width, readers;
static HANDLE *members;
static _Atomic(u32) member_count;
static u64 of(FILETIME time) { return (u64)time.dwHighDateTime << 32 | time.dwLowDateTime; }
static u64 has_run_us(HANDLE thread) {
    enum { CYCLES_A_US = 1000, TIMES_A_US = 10 };
    FILETIME created, exited, kernel, user;
    u64 cycles = 0;
    if (QueryThreadCycleTime(thread, &cycles) && cycles) return cycles / CYCLES_A_US;
    return GetThreadTimes(thread, &created, &exited, &kernel, &user) ? (of(kernel) + of(user)) / TIMES_A_US : 0;
}
u64 core_readers_ran(void) {
    u64 all = has_run_us(core_reader());
    for (u32 i = 0; i < atomic_load(&member_count); i++) all += has_run_us(members[i]);
    return all;
}
u32 core_readers_list(u32 *threads, u32 room) {
    u32 count = 0;
    if (core_reader() && count < room) threads[count++] = GetThreadId(core_reader());
    for (u32 i = 0; i < atomic_load(&member_count) && count < room; i++) threads[count++] = GetThreadId(members[i]);
    return count;
}
u32 core_readers_start(u32 threads, u32 beside) {
    readers = crew_start(CREW_READERS, threads);
    core_free(members);
    members = core_zeroed(readers * sizeof *members + 1);
    for (u32 i = 0; i < readers && members; i++) members[i] = (HANDLE)crew_member(CREW_READERS, i);
    atomic_store(&member_count, members ? readers : 0);
    beside_width = beside < readers ? beside : readers;
    return readers;
}
void core_readers_beside(u32 processor) {
    core_moment_shut();
    atomic_store(&away_from, processor);
    crew_width(CREW_READERS, beside_width);
}
void core_readers_rest(void) { crew_width(CREW_READERS, 0); }
void core_readers_hurry(void) {
    if (!core_cores_cover(atomic_load(&away_from), readers + 1)) atomic_store(&away_from, CORE_NOBODY);
    crew_width(CREW_READERS, readers);
}

int core_crew_stop(u32 crew) {
    if (crew == CREW_READERS) atomic_store(&member_count, 0);
    return (int)crew_stop(crew, core_patience());
}

enum { RUNTIME, CAPTURE, SPOOL, READING, WRITING };
typedef struct Cpu { u32 role, index, thread, known; u64 cycles, user, kernel; } Cpu;
static void look(HANDLE thread, Cpu *out) {
    FILETIME created, exited, kernel, user;
    out->thread = GetThreadId(thread);
    out->known = GetThreadTimes(thread, &created, &exited, &kernel, &user) && QueryThreadCycleTime(thread, &out->cycles);
    if (out->known) { out->user = of(user); out->kernel = of(kernel); }
}
u32 core_cpu(u32 place, Cpu *out) {
    *out = (Cpu){0};
    if (place == RUNTIME) { look(GetCurrentThread(), out); return 1; }
    if (place == CAPTURE || place == SPOOL) {
        HANDLE thread = place == CAPTURE ? core_reader() : core_spool();
        out->role = place;
        if (thread) look(thread, out);
        return thread ? 1 : 2;
    }
    for (u32 crew = 0, index = place - READING; crew < CREWS; crew++) {
        HANDLE thread = (HANDLE)crew_member(crew, index);
        out->role = READING + crew;
        out->index = index;
        if (thread) { look(thread, out); return 1; }
        for (u32 i = 0; crew_member(crew, i); i++) index--;
    }
    return 0;
}
u32 core_cpu_of_process(u64 *cycles, u64 *user, u64 *kernel) {
    FILETIME created, exited, k, u;
    if (!GetProcessTimes(GetCurrentProcess(), &created, &exited, &k, &u) || !QueryProcessCycleTime(GetCurrentProcess(), cycles) || !*cycles) return 0;
    *user = of(u);
    *kernel = of(k);
    return 1;
}
