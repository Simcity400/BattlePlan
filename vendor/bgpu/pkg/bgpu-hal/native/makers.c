#ifndef _WIN32
#define _GNU_SOURCE
#endif
#include <stdint.h>
#include <stdlib.h>

enum { MOST = 4, CALLS = 5, DEVICES = 8 };

#ifdef _WIN32
#include <windows.h>
typedef SRWLOCK Lock;
typedef CONDITION_VARIABLE Bell;
#define UNLOCKED SRWLOCK_INIT
#define SILENT CONDITION_VARIABLE_INIT
static void take(Lock *lock) { AcquireSRWLockExclusive(lock); }
static void give(Lock *lock) { ReleaseSRWLockExclusive(lock); }
static void wait_for(Bell *bell, Lock *lock) { SleepConditionVariableSRW(bell, lock, INFINITE, 0); }
static void ring(Bell *bell) { WakeConditionVariable(bell); }
static int processors(void) {
    DWORD_PTR own = 0, all = 0;
    if (!GetProcessAffinityMask(GetCurrentProcess(), &own, &all) || !own) return MOST + 1;
    return __builtin_popcountll(own);
}
static int32_t standing(void) { return GetThreadPriority(GetCurrentThread()); }
static void stand(int32_t level) { SetThreadPriority(GetCurrentThread(), level); }
static DWORD WINAPI serve(LPVOID none);
static int begin_one(void) {
    HANDLE thread = CreateThread(NULL, 0, serve, NULL, 0, NULL);
    if (!thread) return 0;
    CloseHandle(thread);
    return 1;
}
#else
#include <pthread.h>
#include <sched.h>
#include <sys/syscall.h>
#include <unistd.h>
typedef pthread_mutex_t Lock;
typedef pthread_cond_t Bell;
#define UNLOCKED PTHREAD_MUTEX_INITIALIZER
#define SILENT PTHREAD_COND_INITIALIZER
static void take(Lock *lock) { pthread_mutex_lock(lock); }
static void give(Lock *lock) { pthread_mutex_unlock(lock); }
static void wait_for(Bell *bell, Lock *lock) { pthread_cond_wait(bell, lock); }
static void ring(Bell *bell) { pthread_cond_signal(bell); }
static int processors(void) { return (int)sysconf(_SC_NPROCESSORS_ONLN); }
static int32_t standing(void) { return syscall(SYS_gettid) == getpid(); }
static void stand(int32_t level) { (void)level; }
static void *serve(void *none);
static int begin_one(void) {
    pthread_t thread;
    if (pthread_create(&thread, NULL, serve, NULL)) return 0;
    pthread_detach(thread);
    return 1;
}
#endif

typedef int32_t (*Call)(uint64_t, uint64_t, uint64_t, uint64_t, uint64_t, uint64_t);

typedef struct Job {
    Call call;
    uint64_t words[6];
    int32_t answer, level, is_done;
    Bell done;
    struct Job *next;
} Job;

static Lock desk = UNLOCKED;
static Bell more = SILENT;
static Job *first, *last;
static int makers, idle;

static struct { uint64_t device; Call calls[CALLS]; } opened[DEVICES];

static int place_of(uint64_t device) {
    for (int i = 0; i < DEVICES; i++) if (opened[i].device == device) return i;
    return -1;
}

static void work(void) {
    int32_t level = standing();
    take(&desk);
    for (;;) {
        idle++;
        while (!first) wait_for(&more, &desk);
        idle--;
        Job *job = first;
        first = job->next;
        if (!first) last = NULL;
        give(&desk);
        if (job->level != level) stand(level = job->level);
        int32_t answer = job->call(job->words[0], job->words[1], job->words[2], job->words[3], job->words[4], job->words[5]);
        take(&desk);
        job->answer = answer;
        job->is_done = 1;
        ring(&job->done);
    }
}

#ifdef _WIN32
static DWORD WINAPI serve(LPVOID none) { (void)none; work(); return 0; }
#else
static void *serve(void *none) { (void)none; work(); return NULL; }
#endif

static int32_t made(int which, uint64_t device, uint64_t a, uint64_t b, uint64_t c, uint64_t d, uint64_t e) {
    Job job = { .words = { device, a, b, c, d, e }, .level = standing(), .done = SILENT };
    take(&desk);
    job.call = opened[place_of(device)].calls[which];
    int goes_first = job.level > 0, waiting = 0;
    for (Job *one = first; one; one = one->next) waiting++;
    if (!goes_first && waiting >= idle && makers < MOST && begin_one()) makers++;
    if (goes_first || !makers) {
        give(&desk);
        return job.call(device, a, b, c, d, e);
    }
    if (last) last->next = &job; else first = &job;
    last = &job;
    ring(&more);
    while (!job.is_done) wait_for(&job.done, &desk);
    give(&desk);
    return job.answer;
}

#define STAND_IN(n) static int32_t made_##n(uint64_t device, uint64_t a, uint64_t b, uint64_t c, uint64_t d, uint64_t e) { return made(n, device, a, b, c, d, e); }
STAND_IN(0) STAND_IN(1) STAND_IN(2) STAND_IN(3) STAND_IN(4)
static const Call stand_ins[CALLS] = { made_0, made_1, made_2, made_3, made_4 };

uint64_t bgpu_hal_few_make(uint64_t device, uint32_t which, uint64_t call) {
    if (!call || which >= CALLS || processors() <= MOST) return call;
    take(&desk);
    int place = place_of(device);
    if (place < 0) place = place_of(0);
    if (place >= 0) {
        opened[place].device = device;
        opened[place].calls[which] = (Call)(uintptr_t)call;
    }
    give(&desk);
    return place < 0 ? call : (uint64_t)(uintptr_t)stand_ins[which];
}

void bgpu_hal_few_forget(uint64_t device) {
    take(&desk);
    int place = place_of(device);
    if (place >= 0) opened[place].device = 0;
    give(&desk);
}
