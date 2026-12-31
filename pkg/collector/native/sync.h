#pragma once
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <stdint.h>

#ifdef _WIN32
#include <windows.h>
typedef SRWLOCK Lock;
typedef CONDITION_VARIABLE Signal;
#define LOCK_INIT SRWLOCK_INIT
#define SIGNAL_INIT CONDITION_VARIABLE_INIT
int slots_waits(void);
void slots_waited(void);
static inline void lock_take(Lock *lock) {
    if (TryAcquireSRWLockExclusive(lock)) return;
    int is_told = slots_waits();
    AcquireSRWLockExclusive(lock);
    if (is_told) slots_waited();
}
static inline void lock_give(Lock *lock) { ReleaseSRWLockExclusive(lock); }
static inline void signal_wait(Signal *signal, Lock *lock) { SleepConditionVariableSRW(signal, lock, INFINITE, 0); }
static inline void signal_all(Signal *signal) { WakeAllConditionVariable(signal); }
static inline void signal_one(Signal *signal) { WakeConditionVariable(signal); }
static inline int64_t sync_now(void) { LARGE_INTEGER t; QueryPerformanceCounter(&t); return t.QuadPart; }
static inline int64_t sync_second(void) { LARGE_INTEGER f; QueryPerformanceFrequency(&f); return f.QuadPart; }
#else
#include <pthread.h>
#include <time.h>
typedef pthread_mutex_t Lock;
typedef pthread_cond_t Signal;
#define LOCK_INIT PTHREAD_MUTEX_INITIALIZER
#define SIGNAL_INIT PTHREAD_COND_INITIALIZER
static inline void lock_take(Lock *lock) { pthread_mutex_lock(lock); }
static inline void lock_give(Lock *lock) { pthread_mutex_unlock(lock); }
static inline void signal_wait(Signal *signal, Lock *lock) { pthread_cond_wait(signal, lock); }
static inline void signal_all(Signal *signal) { pthread_cond_broadcast(signal); }
static inline void signal_one(Signal *signal) { pthread_cond_signal(signal); }
static inline int64_t sync_now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 10000000ll + t.tv_nsec / 100; }
static inline int64_t sync_second(void) { return 10000000; }
#endif
