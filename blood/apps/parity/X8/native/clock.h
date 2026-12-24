#include <stdint.h>

uint64_t x8_thread_cycles(void);
uint64_t x8_process_cycles(void);
uint64_t x8_nanoseconds(void);
void x8_waste(uint64_t begun, uint32_t thousandths);
uint32_t x8_keep_to_cores(uint32_t cores);
void x8_processor_time(uint64_t idle_all_own[3]);
