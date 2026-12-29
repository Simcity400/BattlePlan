#pragma once
#include <stdint.h>
// Our work beside the game, for turns.c and for the small game of side-price's bench: one thread that does so many rounds of what telling and packing do, in one of several ways.
enum { SIDE_NORMAL, SIDE_FREE, SIDE_LOWEST, SIDE_LOWEST_FREE, SIDE_IDLE, SIDE_IDLE_FREE, SIDE_LATE, SIDE_ECO, SIDE_LOWEST_ECO, SIDE_ONE, SIDE_LOWEST_ONE, SIDE_SLICES, SIDE_GAP, SIDE_YIELD, SIDE_WAYS };
enum { SIDE_NOBODY = 0xffffffffu };
typedef struct Side { uint64_t cycles, permille, over; uint32_t why_not; } Side;
// `rows` is our own copy of what the units keep, `bytes` long; it stays. False: no memory, no thread.
int side_open(const uint8_t *rows, uint64_t bytes, uint32_t ms);
int side_ready(void);
// Behind the hour's end, the gate is open. `away`: the processor on which the game's thread runs. `hour`: how long an hour takes just now, in ticks.
void side_begin(uint32_t way, uint32_t away, uint64_t hour);
void side_batch(void);
void side_update(void);
// The hour is over: what isn't done of the work is dropped, so that it burdens no other hour.
void side_end(Side *out);
// The DLL goes, and the thread before it.
void side_close(void);
