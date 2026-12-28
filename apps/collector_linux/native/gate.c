#include "linux.h"
#include "../../collector/native/ledger.h"

static _Atomic(u32) reads_are_on;
u32 core_reads_are_on(void) { return atomic_load(&reads_are_on); }
static void begin_reads(void) {
    if (!sys_catch_begin()) return;
    atomic_store(&reads_are_on, 1);
    sys_reads_are_caught(1);
}
static void end_reads(void) {
    if (!atomic_exchange(&reads_are_on, 0)) return;
    sys_reads_are_caught(0);
    sys_catch_end();
}
static u32 answers_with_reads(void *function, void *of, const char *what) {
    begin_reads();
    u32 answer = core_answer(function, of, what);
    end_reads();
    return answer;
}
static void world_is_read(void) { end_reads(); core_world_is_read(); }
#define core_answer(function, of, what) answers_with_reads((void *)(function), of, what)
#define core_world_is_read() world_is_read()
#include "../../collector/native/gate.c"
#undef core_answer
#undef core_world_is_read

void core_gate_anew(void) {
    _Atomic(u32) *const flags[] = {&is_over, &work, &wants_held, &wants_beside, &serves, &is_calm, &crews_hurry, &telling, &kept_waiting, &looks_at_writers, &is_last, &reads_past, &goes_without, &core_lapsed, &cut_short};
    _Atomic(u64) *const counts[] = {&reads[HELD], &reads[BESIDE], &refused, &late_hours, &longest_wait, &waited_for, &shut_since, &shut_for, &longest_shut, &half_done, &times_without, &moves};
    for (u32 i = 0; i < ARRAYSIZE(flags); i++) atomic_store(flags[i], 0);
    for (u32 i = 0; i < ARRAYSIZE(counts); i++) atomic_store(counts[i], 0);
    atomic_store(&answered, atomic_load(&asked));
    reader = stirs = NULL;
}
