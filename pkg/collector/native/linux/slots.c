#define _GNU_SOURCE
#include <limits.h>
#include <linux/futex.h>
#include <sched.h>
#include <stdatomic.h>
#include <stdint.h>
#include <string.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

enum { SLOTS = 2048, LOCALS = 128 };
static _Alignas(64) _Atomic(uint64_t) slots[SLOTS];
static _Thread_local uint64_t locals[LOCALS], own_age;
static _Atomic(uint64_t) age;
static uint64_t *own(void) {
    uint64_t now = atomic_load_explicit(&age, memory_order_relaxed);
    if (own_age != now) { memset(locals, 0, sizeof locals); own_age = now; }
    return locals;
}
void slots_forget(uint32_t kept, uint32_t also) {
    for (uint32_t i = 0; i < SLOTS; i++) if (i != kept && i != also) atomic_store(&slots[i], 0);
    atomic_fetch_add(&age, 1);
}

uint64_t slots_load(uint32_t at) { return atomic_load_explicit(&slots[at], memory_order_acquire); }
void slots_store(uint32_t at, uint64_t value) { atomic_store_explicit(&slots[at], value, memory_order_release); }
uint64_t slots_swap(uint32_t at, uint64_t value) { return atomic_exchange_explicit(&slots[at], value, memory_order_acq_rel); }
uint64_t slots_add(uint32_t at, uint64_t value) { return atomic_fetch_add_explicit(&slots[at], value, memory_order_acq_rel); }
int32_t slots_replace(uint32_t at, uint64_t expected, uint64_t value) {
    return atomic_compare_exchange_strong_explicit(&slots[at], &expected, value, memory_order_acq_rel, memory_order_acquire);
}
void slots_wait(uint32_t at, uint64_t seen) {
    if (atomic_load(&slots[at]) == seen) syscall(SYS_futex, &slots[at], FUTEX_WAIT_PRIVATE, (uint32_t)seen, NULL, NULL, 0);
}
void slots_wake(uint32_t at) { syscall(SYS_futex, &slots[at], FUTEX_WAKE_PRIVATE, INT_MAX, NULL, NULL, 0); }
uint64_t slots_local_load(uint32_t at) { return own()[at]; }
void slots_local_store(uint32_t at, uint64_t value) { own()[at] = value; }
uint64_t slots_thread_cycles(void) {
    struct timespec now;
    return clock_gettime(CLOCK_THREAD_CPUTIME_ID, &now) ? 0 : (uint64_t)now.tv_sec * 1000000000u + (uint64_t)now.tv_nsec;
}
static void (*_Atomic turns_away)(void);
void slots_turn_away(void (*how)(void)) { atomic_store(&turns_away, how); }
void slots_when_held_up(void (*pauses)(void), void (*waits)(void), void (*waited)(void)) { (void)pauses; (void)waits; (void)waited; }
void slots_pause(uint32_t tries) {
    if (tries < 64) return;
    void (*how)(void) = atomic_load(&turns_away);
    if (how) how();
    sched_yield();
}
