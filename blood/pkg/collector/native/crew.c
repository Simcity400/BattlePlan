#include "sync.h"
#include "crew.h"
#include <stdatomic.h>
#include <stdlib.h>

uint64_t sys_thread_start(uint32_t (*entry)(uint64_t), uint64_t argument, uint32_t (*trapped)(uint64_t));
void sys_thread_join(uint64_t thread);

typedef struct Round {
    struct Round *next;
    CrewDoor door;
    const uint64_t *jobs;
    uint64_t count, taken, unfinished;
    CrewContext context;
    uint32_t failed;
} Round;
typedef struct Crew {
    Lock lock;
    Signal work, over;
    Round *open;
    uint64_t *threads;
    uint32_t started, width, stopping, hurried;
    uint64_t rounds, jobs, helped, called;
} Crew;
static Crew crews[CREWS] = {
    {.lock = LOCK_INIT, .work = SIGNAL_INIT, .over = SIGNAL_INIT},
    {.lock = LOCK_INIT, .work = SIGNAL_INIT, .over = SIGNAL_INIT},
};

static CrewContext no_context(void) { return (CrewContext){{0, 0}}; }
static uint32_t plain_answer(uint32_t crew, CrewDoor door, uint64_t job, const CrewContext *context) { (void)crew; (void)context; return door(job); }
static void nothing(uint32_t crew) { (void)crew; }
static const CrewRules plain = {no_context, plain_answer, nothing, nothing};
static _Atomic(const CrewRules *) rules = &plain;
void crew_rules(const CrewRules *given) { atomic_store(&rules, given ? given : &plain); }

static Round *with_work(Crew *crew) {
    Round *round = crew->open;
    while (round && round->taken == round->count) round = round->next;
    return round;
}

static void do_next(Crew *crew, Round *round, int helps) {
    uint64_t job = round->jobs[round->taken++];
    CrewContext context = round->context;
    CrewDoor door = round->door;
    crew->helped += (uint64_t)helps;
    lock_give(&crew->lock);
    uint32_t answer = atomic_load(&rules)->answer((uint32_t)(crew - crews), door, job, &context);
    lock_take(&crew->lock);
    if (!answer) {
        round->failed = 1;
        round->unfinished -= round->count - round->taken;
        round->taken = round->count;
    }
    if (!--round->unfinished) signal_all(&crew->over);
}

static uint32_t works(uint64_t given) {
    Crew *crew = &crews[given >> 32];
    uint32_t index = (uint32_t)given;
    atomic_load(&rules)->begins((uint32_t)(given >> 32));
    lock_take(&crew->lock);
    while (!crew->stopping) {
        Round *round = index < crew->width ? with_work(crew) : NULL;
        if (round) do_next(crew, round, 1); else signal_wait(&crew->work, &crew->lock);
    }
    lock_give(&crew->lock);
    atomic_load(&rules)->ends((uint32_t)(given >> 32));
    return 1;
}

uint32_t crew_start(uint32_t which, uint32_t threads) {
    Crew *crew = &crews[which];
    lock_take(&crew->lock);
    int is_free = !crew->threads;
    if (is_free && threads) crew->threads = calloc(threads, sizeof *crew->threads);
    crew->started = crew->stopping = crew->hurried = 0;
    crew->rounds = crew->jobs = crew->helped = crew->called = 0;
    uint32_t wanted = is_free && crew->threads ? threads : 0;
    crew->width = wanted;
    lock_give(&crew->lock);
    for (uint32_t i = 0; i < wanted; i++) {
        uint64_t thread = sys_thread_start(works, (uint64_t)which << 32 | i, NULL);
        if (!thread) break;
        lock_take(&crew->lock);
        crew->threads[crew->started++] = thread;
        lock_give(&crew->lock);
    }
    return crew->started;
}

uint32_t crew_run(uint32_t which, CrewDoor door, const uint64_t *jobs, size_t count) {
    Crew *crew = &crews[which];
    Round round = {.door = door, .jobs = jobs, .count = count, .unfinished = count, .context = atomic_load(&rules)->context()};
    if (!count) return 1;
    lock_take(&crew->lock);
    round.next = crew->open;
    crew->open = &round;
    crew->rounds++;
    crew->jobs += count;
    if (count > 1 && crew->width) {
        crew->called++;
        signal_all(&crew->work);
    }
    while (round.taken < round.count) do_next(crew, &round, 0);
    while (round.unfinished) signal_wait(&crew->over, &crew->lock);
    Round **at = &crew->open;
    while (*at != &round) at = &(*at)->next;
    *at = round.next;
    lock_give(&crew->lock);
    return !round.failed;
}

void crew_width(uint32_t which, uint32_t threads) {
    Crew *crew = &crews[which];
    lock_take(&crew->lock);
    int wider = threads > crew->width;
    crew->width = threads;
    if (wider && with_work(crew)) signal_all(&crew->work);
    lock_give(&crew->lock);
}

void crew_hurry(uint32_t which, uint32_t on) {
    Crew *crew = &crews[which];
    lock_take(&crew->lock);
#ifdef _WIN32
    if (crew->hurried != on)
        for (uint32_t i = 0; i < crew->started; i++) SetThreadPriority((HANDLE)(uintptr_t)crew->threads[i], on ? THREAD_PRIORITY_ABOVE_NORMAL : THREAD_PRIORITY_NORMAL);
#endif
    crew->hurried = on;
    lock_give(&crew->lock);
}

static uint32_t ends(uint64_t thread, uint32_t patience) {
#ifdef _WIN32
    if (WaitForSingleObject((HANDLE)(uintptr_t)thread, patience) != WAIT_OBJECT_0) return 0;
#else
    (void)patience;
#endif
    sys_thread_join(thread);
    return 1;
}
uint32_t crew_stop(uint32_t which, uint32_t patience) {
    Crew *crew = &crews[which];
    uint32_t left = 0;
    lock_take(&crew->lock);
    crew->stopping = 1;
    signal_all(&crew->work);
    lock_give(&crew->lock);
    for (uint32_t i = 0; i < crew->started; i++) left += !ends(crew->threads[i], patience);
    if (left) return 0;
    lock_take(&crew->lock);
    free(crew->threads);
    crew->threads = NULL;
    crew->started = crew->width = 0;
    lock_give(&crew->lock);
    return 1;
}

uint64_t crew_member(uint32_t which, uint32_t index) {
    Crew *crew = &crews[which];
    lock_take(&crew->lock);
    uint64_t thread = index < crew->started ? crew->threads[index] : 0;
    lock_give(&crew->lock);
    return thread;
}

typedef struct CrewReport { uint64_t threads, width, rounds, jobs, helped, called; } CrewReport;
void crew_report(uint32_t which, CrewReport *out) {
    Crew *crew = &crews[which];
    lock_take(&crew->lock);
    *out = (CrewReport){crew->started, crew->width < crew->started ? crew->width : crew->started, crew->rounds, crew->jobs, crew->helped, crew->called};
    lock_give(&crew->lock);
}

int64_t crew_ticks(void) { return sync_now(); }
