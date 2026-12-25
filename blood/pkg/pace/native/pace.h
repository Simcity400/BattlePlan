#ifndef PACE_H
#define PACE_H
#include <stdint.h>

void pace_open(void);
int32_t pace_next(void);
uint32_t pace_operation(void);
uint32_t pace_input(void);
uint32_t pace_rounds(void);
int32_t pace_settled(void);
void pace_start(void);
void pace_mark(void);
void pace_hand(void);
void pace_wait(void);
void pace_timer(uint64_t ns);
void pace_aside(int32_t begins);
void pace_stop(void);
void pace_answer(uint64_t digest);
void pace_behind(uint32_t hours);
void pace_card(uint64_t from, uint64_t to, double ns_a_tick);
void pace_card_awaited(uint64_t from, uint64_t to, double ns_a_tick);
void pace_sent(uint32_t count);

#endif
