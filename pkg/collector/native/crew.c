#include "sync.h"
#include "crew.h"
#include "depth.h"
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
    uint32_t failed, is_called;
    int64_t work;
} Round;
enum { DOORS = 64 };
typedef struct Habit { CrewDoor door; int64_t each; } Habit;
typedef struct Seat { uint64_t thread; Signal turn; uint32_t sleeps, comes; int64_t called; } Seat;
typedef struct Crew {
    Lock lock;
    Signal over;
    Round *open;
    Seat *seats;
    uint32_t room, started, width, stopping;
    uint64_t coming, rounds, jobs, helped, called;
    int64_t call, wake, awaited, calling, waking, waited, worked;
    Habit habits[DOORS];
} Crew;
static Crew crews[CREWS] = {
    {.lock = LOCK_INIT, .over = SIGNAL_INIT},
    {.lock = LOCK_INIT, .over = SIGNAL_INIT},
};

static CrewContext no_context(void) { return (CrewContext){{0, 0}}; }
static uint32_t plain_answer(uint32_t crew, CrewDoor door, uint64_t job, const CrewContext *context) { (void)crew; (void)context; return door(job); }
static void nothing(uint32_t crew) { (void)crew; }
static void goes_on(void) {}
static const CrewRules plain = {no_context, plain_answer, nothing, nothing, goes_on};
static _Atomic(const CrewRules *) rules = &plain;
void crew_rules(const CrewRules *given) { atomic_store(&rules, given ? given : &plain); }

static Round *with_work(Crew *crew) {
    Round *round = crew->open;
    while (round && round->taken == round->count) round = round->next;
    return round;
}

static void learn(int64_t *usual, int64_t took) { *usual += *usual ? (took - *usual) / (took > *usual ? 4 : 2) : took; }
static void learn_wait(int64_t *usual, int64_t took) {
    int64_t most = *usual / 2 + 1, more = took - *usual;
    *usual += more > most ? most : more < 0 ? more / 4 : more;
}
static Habit *habit_of(Crew *crew, CrewDoor door) {
    for (uint32_t i = 0; i < DOORS; i++) {
        if (!crew->habits[i].door) crew->habits[i].door = door;
        if (crew->habits[i].door == door) return &crew->habits[i];
    }
    return NULL;
}
static uint64_t left_over(const Crew *crew, const Round *only) {
    uint64_t left = 0;
    for (const Round *round = only ? only : crew->open; round; round = only ? NULL : round->next) left += round->count - round->taken;
    return left > crew->coming + 1 ? left - crew->coming - 1 : 0;
}
static uint32_t call(Crew *crew, const Round *only) {
    int64_t begun = sync_now(), last = begun;
    uint32_t woken = 0;
    for (uint32_t i = 0; i < crew->width && i < crew->room && left_over(crew, only); i++) {
        Seat *seat = &crew->seats[i];
        if (!seat->sleeps) continue;
        seat->sleeps = 0;
        seat->comes = 1;
        seat->called = last;
        if (!crew->awaited) crew->awaited = last;
        crew->coming++;
        woken++;
        lock_give(&crew->lock);
        signal_one(&seat->turn);
        last = sync_now();
        lock_take(&crew->lock);
    }
    if (!woken) return 0;
    crew->calling += last - begun;
    learn_wait(&crew->call, last - begun);
    return 1;
}
static void arrives(Crew *crew, Seat *seat) {
    seat->comes = 0;
    crew->coming -= (uint64_t)(seat - crew->seats) < crew->width;
    if (seat->called != crew->awaited) return;
    int64_t took = sync_now() - crew->awaited;
    crew->awaited = 0;
    crew->waking += took;
    learn_wait(&crew->wake, took);
}
static void call_once(Crew *crew, Round *round) {
    round->is_called = call(crew, round);
    crew->called += round->is_called;
}
static int may_call(const Crew *crew, const Round *round) { return !round->is_called && crew->width && round->count - round->taken > 1; }

static void do_next(Crew *crew, Round *round, int helps) {
    uint64_t job = round->jobs[round->taken++];
    CrewContext context = round->context;
    CrewDoor door = round->door;
    crew->helped += (uint64_t)helps;
    lock_give(&crew->lock);
    int64_t begun = sync_now();
    uint32_t answer = atomic_load(&rules)->answer((uint32_t)(crew - crews), door, job, &context);
    int64_t took = sync_now() - begun;
    lock_take(&crew->lock);
    round->work += took;
    crew->worked += took;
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
    Seat *seat = &crew->seats[index];
    while (!crew->stopping) {
        Round *round = index < crew->width ? with_work(crew) : NULL;
        if (round) { do_next(crew, round, 1); continue; }
        seat->sleeps = 1;
        while (seat->sleeps && !crew->stopping) signal_wait(&seat->turn, &crew->lock);
        if (!seat->sleeps) arrives(crew, seat);
    }
    seat->sleeps = 0;
    lock_give(&crew->lock);
    atomic_load(&rules)->ends((uint32_t)(given >> 32));
    return 1;
}

uint32_t crew_start(uint32_t which, uint32_t threads) {
    Crew *crew = &crews[which];
    lock_take(&crew->lock);
    if (crew->seats) {
        crew->width = 0;
        lock_give(&crew->lock);
        return 0;
    }
    if (threads) crew->seats = calloc(threads, sizeof *crew->seats);
    uint32_t wanted = crew->seats ? threads : 0;
    for (uint32_t i = 0; i < wanted; i++) crew->seats[i].turn = (Signal)SIGNAL_INIT;
    crew->started = crew->stopping = 0;
    crew->coming = crew->rounds = crew->jobs = crew->helped = crew->called = 0;
    crew->call = crew->wake = crew->awaited = crew->calling = crew->waking = crew->waited = crew->worked = 0;
    for (uint32_t i = 0; i < DOORS; i++) crew->habits[i] = (Habit){0};
    crew->room = crew->width = wanted;
    lock_give(&crew->lock);
    for (uint32_t i = 0; i < wanted; i++) {
        uint64_t thread = sys_thread_start(works, (uint64_t)which << 32 | i, NULL);
        if (!thread) break;
        lock_take(&crew->lock);
        crew->seats[crew->started++].thread = thread;
        lock_give(&crew->lock);
    }
    return crew->started;
}

uint32_t crew_run(uint32_t which, CrewDoor door, const uint64_t *jobs, size_t count) {
    Crew *crew = &crews[which];
    Round round = {.door = door, .jobs = jobs, .count = count, .unfinished = count, .context = atomic_load(&rules)->context()};
    if (!count) return 1;
    if (stack_is_short(STACK_FOR_A_LOCK)) stack_touch(STACK_FOR_A_LOCK);
    lock_take(&crew->lock);
    round.next = crew->open;
    crew->open = &round;
    crew->rounds++;
    crew->jobs += count;
    Habit *habit = habit_of(crew, door);
    int64_t begun = sync_now();
    if (may_call(crew, &round) && (!habit || !habit->each || habit->each * (int64_t)count > crew->call + crew->wake)) call_once(crew, &round);
    while (round.taken < round.count) {
        do_next(crew, &round, 0);
        if (may_call(crew, &round) && sync_now() - begun > crew->call + crew->wake) call_once(crew, &round);
    }
    if (count > 1 && crew->width && !round.is_called) crew->wake -= crew->wake / 64;
    int64_t alone = sync_now();
    while (round.unfinished) signal_wait(&crew->over, &crew->lock);
    crew->waited += sync_now() - alone;
    if (habit && !round.failed) learn(&habit->each, round.work / (int64_t)count + 1);
    Round **at = &crew->open;
    while (*at != &round) at = &(*at)->next;
    *at = round.next;
    lock_give(&crew->lock);
    if (round.failed) atomic_load(&rules)->has_failed();
    return !round.failed;
}

void crew_width(uint32_t which, uint32_t threads) {
    Crew *crew = &crews[which];
    lock_take(&crew->lock);
    int wider = threads > crew->width;
    crew->width = threads;
    crew->coming = 0;
    for (uint32_t i = 0; i < threads && i < crew->room; i++) crew->coming += crew->seats[i].comes;
    if (wider) call(crew, NULL);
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
    for (uint32_t i = 0; i < crew->room; i++) signal_all(&crew->seats[i].turn);
    lock_give(&crew->lock);
    for (uint32_t i = 0; i < crew->started; i++) left += !ends(crew->seats[i].thread, patience);
    if (left) return 0;
    lock_take(&crew->lock);
    free(crew->seats);
    crew->seats = NULL;
    crew->room = crew->started = crew->width = 0;
    lock_give(&crew->lock);
    return 1;
}

uint64_t crew_member(uint32_t which, uint32_t index) {
    Crew *crew = &crews[which];
    lock_take(&crew->lock);
    uint64_t thread = index < crew->started ? crew->seats[index].thread : 0;
    lock_give(&crew->lock);
    return thread;
}

typedef struct CrewReport { uint64_t threads, width, rounds, jobs, helped, called, calling, waking, waited, worked, asleep; } CrewReport;
static uint64_t in_ns(int64_t ticks) { int64_t second = sync_second(); return (uint64_t)(ticks / second * 1000000000 + ticks % second * 1000000000 / second); }
void crew_report(uint32_t which, CrewReport *out) {
    Crew *crew = &crews[which];
    lock_take(&crew->lock);
    *out = (CrewReport){crew->started, crew->width < crew->started ? crew->width : crew->started, crew->rounds, crew->jobs, crew->helped, crew->called,
        in_ns(crew->calling), in_ns(crew->waking), in_ns(crew->waited), in_ns(crew->worked), 0};
    for (uint32_t i = 0; i < crew->room; i++) out->asleep += crew->seats[i].sleeps;
    lock_give(&crew->lock);
}

int64_t crew_ticks(void) { return sync_now(); }
