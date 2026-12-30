#pragma once
#include <stdint.h>
#include "win_tls.h"

#if defined(__GNUC__)
#define COLLECTOR_INLINE static inline __attribute__((always_inline))
#define COLLECTOR_NOINLINE __attribute__((noinline))
#define COLLECTOR_NORETURN __attribute__((noreturn))
#define COLLECTOR_ALIGN(n) _Alignas(n)
#else
#define COLLECTOR_INLINE static __forceinline
#define COLLECTOR_NOINLINE __declspec(noinline)
#define COLLECTOR_NORETURN __declspec(noreturn)
#define COLLECTOR_ALIGN(n) __declspec(align(n))
#endif

enum { STACK_FOR_THE_HEAP = 16 << 10, STACK_FOR_A_LOCK = 32 << 10, STACK_FOR_A_STOP = 64 << 10 };
#ifdef _WIN32
enum { STACK_PAGE = 4 << 10 };
COLLECTOR_INLINE uint64_t stack_now(void) { uint64_t at; __asm__ volatile("mov %%rsp, %0" : "=r"(at)); return at; }
COLLECTOR_INLINE uint64_t stack_limit(void) { uint64_t at; __asm__ volatile("mov %%gs:0x10, %0" : "=r"(at)); return at; }
COLLECTOR_INLINE int stack_is_short(uint64_t room) { return stack_now() - stack_limit() < room; }
static COLLECTOR_NOINLINE __attribute__((unused)) void stack_touch(uint64_t room) {
    uint64_t from = stack_now();
    for (uint64_t down = 0; down <= room; down += STACK_PAGE) (void)*(volatile uint8_t *)(from - down);
}
#else
static inline int stack_is_short(uint64_t room) { (void)room; return 0; }
static inline void stack_touch(uint64_t room) { (void)room; }
#endif
