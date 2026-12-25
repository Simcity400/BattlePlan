#include "core.h"
#include "stand.h"
#include "../../../pkg/collector/native/crew.h"

typedef struct Asked { CrewDoor door; u64 job; } Asked;
static u32 ask(void *of) { Asked *asked = of; return asked->door(asked->job); }

static CrewContext context(void) { return (CrewContext){{core_phase, (u64)core_attempted_hour}}; }
static _Atomic(u32) away_from = CORE_NOBODY;
static __declspec(thread) u32 helper;
static void begins(u32 crew) { (void)crew; helper = 1; hooks_ours_begins(); }
static void ends(u32 crew) { (void)crew; hooks_ours_ends(); }
static u32 answer(u32 crew, CrewDoor door, u64 job, const CrewContext *given) {
    Asked asked = {door, job};
    core_phase = (u32)given->words[0];
    core_attempted_hour = (i64)given->words[1];
    if (helper && crew == CREW_READERS) core_keep_away(atomic_load(&away_from));
    return core_answer(ask, &asked, crew == CREW_READERS ? "reading an hour" : "writing the recording");
}
static const CrewRules rules = {context, answer, begins, ends};
void core_crews_begin(void) { crew_rules(&rules); }

static u32 beside_width, readers;
u32 core_readers_start(u32 threads, u32 beside) {
    readers = crew_start(CREW_READERS, threads);
    beside_width = beside < readers ? beside : readers;
    return readers;
}
void core_readers_beside(u32 processor) {
    crew_hurry(CREW_READERS, 0);
    atomic_store(&away_from, processor);
    crew_width(CREW_READERS, beside_width);
}
void core_readers_rest(void) {
    crew_hurry(CREW_READERS, 0);
    crew_width(CREW_READERS, 0);
}
void core_readers_hurry(void) {
    if (!core_cores_cover(atomic_load(&away_from), readers + 1)) atomic_store(&away_from, CORE_NOBODY);
    crew_width(CREW_READERS, readers);
    crew_hurry(CREW_READERS, 1);
}

int core_crew_stop(u32 crew) { return (int)crew_stop(crew, core_patience()); }

enum { RUNTIME, CAPTURE, SPOOL, READING, WRITING };
typedef struct Cpu { u32 role, index, thread, known; u64 cycles, user, kernel; } Cpu;
static u64 of(FILETIME time) { return (u64)time.dwHighDateTime << 32 | time.dwLowDateTime; }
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
