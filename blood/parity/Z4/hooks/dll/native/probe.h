/* What the host, the C shells, the assembly and Blood (`observers.blood`) share about one hooked call. */
#pragma once
#define PROBE_CONTINUED 64
#define PROBE_AMOUNT 56
#define PROBE_KEPT 96
#define PROBE_RSP 160
#define PROBE_BACK 168
#define PROBE_OBJECT 176

/* The shells: one per site, each with its own original and its own count of calls under way. */
#define SHELL_INLINE 0
#define SHELL_DISTANCE 1
#define SHELL_BRANCH 2
#define SHELL_LEADING_CALL 3
#define SHELL_CALL 4
#define SHELL_FLAG 5
#define SHELL_ASSIGN 6
#define SHELL_COUNTED_INLINE 7
#define SHELL_COUNTED_CALL 8
#define SHELL_INDIRECT 9
#define SHELL_PUSH_FRAME 10
#define SHELLS 11

/* Where the indirect call's target lies in the table RAX points at. */
#define INDIRECT_SLOT 0x48

#ifndef __ASSEMBLER__
#include <stdint.h>
typedef struct Probe {
    uint64_t entered, returned, escaped, observed, flag, caller, result, amount;
    uint64_t continued, cleaned, body;
    void (*raise)(void);
    uint64_t kept[8], rsp, back;
    void *object;
    uint64_t wrong;
} Probe;
typedef struct Landing { uint64_t entry, stub, stub_end, counter, tag, owner; } Landing;
#ifdef __cplusplus
static_assert(offsetof(Probe, continued) == PROBE_CONTINUED && offsetof(Probe, amount) == PROBE_AMOUNT && offsetof(Probe, kept) == PROBE_KEPT);
static_assert(offsetof(Probe, rsp) == PROBE_RSP && offsetof(Probe, back) == PROBE_BACK && offsetof(Probe, object) == PROBE_OBJECT);
/* Where the game's own two shortest hooked functions store: a byte at 0x24, a word at 0x78. */
static_assert(offsetof(Probe, flag) == 0x20 && offsetof(Probe, kept) + 3 * 8 == 0x78);
#endif
#endif
