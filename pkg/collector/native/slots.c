#include <stdatomic.h>
#include <stdint.h>
#include <windows.h>
#include "win_tls.h"

enum { SLOTS = 2048, LOCALS = 128 };
static _Alignas(64) _Atomic(uint64_t) slots[SLOTS];
#if defined(_WIN32) && !defined(__clang__)
typedef uint64_t slots_locals_t[LOCALS];
_Static_assert(sizeof(slots_locals_t) == 1024, "locals bytes");
WIN_TLS_STORAGE_LOCAL(collector_slots_locals, 8, ".zero 1024")
WIN_TLS_PTR(slots_locals_t, collector_slots_locals)
#define locals (*win_tls_at_collector_slots_locals())
#else
static __declspec(thread) uint64_t locals[LOCALS];
#endif

uint64_t slots_load(uint32_t at) { return atomic_load_explicit(&slots[at], memory_order_acquire); }
void slots_store(uint32_t at, uint64_t value) { atomic_store_explicit(&slots[at], value, memory_order_release); }
uint64_t slots_swap(uint32_t at, uint64_t value) { return atomic_exchange_explicit(&slots[at], value, memory_order_acq_rel); }
uint64_t slots_add(uint32_t at, uint64_t value) { return atomic_fetch_add_explicit(&slots[at], value, memory_order_acq_rel); }
int32_t slots_replace(uint32_t at, uint64_t expected, uint64_t value) {
    return atomic_compare_exchange_strong_explicit(&slots[at], &expected, value, memory_order_acq_rel, memory_order_acquire);
}
void slots_wait(uint32_t at, uint64_t seen) { WaitOnAddress((volatile void *)&slots[at], &seen, sizeof seen, INFINITE); }
void slots_wake(uint32_t at) { WakeByAddressAll((void *)&slots[at]); }
uint64_t slots_local_load(uint32_t at) { return locals[at]; }
void slots_local_store(uint32_t at, uint64_t value) { locals[at] = value; }
uint64_t slots_thread_cycles(void) {
    ULONG64 cycles = 0;
    return QueryThreadCycleTime(GetCurrentThread(), &cycles) ? cycles : 0;
}
static void (*_Atomic turns_away)(void);
void slots_turn_away(void (*how)(void)) { atomic_store(&turns_away, how); }
static void (*_Atomic when_it_pauses)(void), (*_Atomic when_it_waits)(void), (*_Atomic when_it_waited)(void);
void slots_when_held_up(void (*pauses)(void), void (*waits)(void), void (*waited)(void)) {
    atomic_store(&when_it_pauses, pauses);
    atomic_store(&when_it_waited, waited);
    atomic_store(&when_it_waits, waits);
}
int slots_waits(void) {
    void (*how)(void) = atomic_load(&when_it_waits);
    if (how) how();
    return how != NULL;
}
void slots_waited(void) { atomic_load(&when_it_waited)(); }
void slots_pause(uint32_t tries) {
    if (tries < 64) { YieldProcessor(); return; }
    void (*how)(void) = atomic_load(&when_it_pauses);
    if (how) how();
    how = atomic_load(&turns_away);
    if (how) how();
    SwitchToThread();
}
