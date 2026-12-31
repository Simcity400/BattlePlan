#pragma once
#include <stdint.h>
#include <windows.h>

void *hooks_zeroed(size_t size);
void hooks_free(void *block);
void hooks_goes_on(void);
uint32_t hooks_gate_closed(void);
DWORD core_two_ticks(void);

uint32_t hooks_make_room(uint64_t threads);
uint32_t hooks_stand_begins(void);
uint32_t hooks_hold(uint64_t thread, uint32_t *error);
uint32_t hooks_hurry(uint64_t thread);
uint32_t hooks_is_late(void);
uint32_t hooks_still_held(void);
void hooks_give_up(void);
uint32_t hooks_may_change(void);
uint32_t hooks_watcher(void);
void hooks_nobody_tells(void);
uint64_t hooks_time_one(uint64_t thread);
uint64_t hooks_need(uint64_t units);
void hooks_ours_begins(void);
void hooks_ours_ends(void);
uint32_t hooks_is_ours(uint32_t thread);
void hooks_all_go(void);
void hooks_stand_ends(void);
typedef struct Stood { uint64_t stops, late, last, longest, longest_late, total; } Stood;
void hooks_stood(Stood *out);
void hooks_count_anew(void);
