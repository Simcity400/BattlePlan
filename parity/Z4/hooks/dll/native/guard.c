#include "stand.h"
#include <stddef.h>
#include <stdlib.h>

typedef struct Hook Hook;
typedef struct Group Group;
typedef struct Stretch Stretch;
typedef struct Thread Thread;
typedef struct Round { uint32_t purpose, windows_error; uint64_t threads; uint8_t is_told; } Round;
enum { FAILED = 4, TRAPPED = 6 };

extern uint32_t hooks_held(Hook *hooks, size_t count, Group *groups, size_t families, const Stretch *code, size_t stretches, Thread *threads, size_t room, Round *round);
extern int blood_cdylib_last_trap(void);

uint32_t hooks_guarded(Hook *hooks, size_t count, Group *groups, size_t families, const Stretch *code, size_t stretches, Thread *threads, size_t room, Round *round) {
    if (!hooks_stand_begins()) return FAILED;
    uint32_t outcome = hooks_held(hooks, count, groups, families, code, stretches, threads, room, round);
    int trapped = blood_cdylib_last_trap();
    hooks_all_go();
    hooks_stand_ends();
    return trapped ? TRAPPED : outcome;
}

void *hooks_zeroed(size_t size) { return calloc(1, size); }
void hooks_free(void *block) { free(block); }
void hooks_goes_on(void) {}
uint32_t hooks_gate_closed(void) { return 0; }
uint32_t core_occupied(void) { return 0; }
uint32_t core_family_inside(uint64_t owner) { (void)owner; return 0; }
