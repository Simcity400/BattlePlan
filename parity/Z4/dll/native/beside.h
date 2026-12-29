#pragma once
#include <stdint.h>
enum { SIDE_NORMAL, SIDE_FREE, SIDE_LOWEST, SIDE_LOWEST_FREE, SIDE_IDLE, SIDE_IDLE_FREE, SIDE_LATE, SIDE_ECO, SIDE_LOWEST_ECO, SIDE_ONE, SIDE_LOWEST_ONE, SIDE_SLICES, SIDE_GAP, SIDE_YIELD, SIDE_WAYS };
enum { SIDE_NOBODY = 0xffffffffu };
typedef struct Side { uint64_t cycles, permille, over; uint32_t why_not; } Side;
int side_open(const uint8_t *rows, uint64_t bytes, uint32_t ms);
int side_ready(void);
void side_begin(uint32_t way, uint32_t away, uint64_t hour);
void side_batch(void);
void side_update(void);
void side_end(Side *out);
void side_close(void);
