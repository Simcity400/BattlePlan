#include "stand.h"
#include <stdatomic.h>
#include <stddef.h>
#include <malloc.h>
#include "../../../pkg/collector/native/depth.h"

typedef struct Hook Hook;
typedef struct Group Group;
typedef struct Stretch Stretch;
typedef struct Thread Thread;
typedef struct Round { uint32_t purpose, windows_error; uint64_t threads; uint8_t is_told; } Round;
enum { FAILED = 4, TRAPPED = 6 };

extern uint32_t hooks_held(Hook *hooks, size_t count, Group *groups, size_t families, const Stretch *code, size_t stretches, Thread *threads, size_t room, Round *round);
extern int blood_cdylib_last_trap(void);
extern const char *blood_last_trap_msg(void);
extern void core_gate_take(void), core_gate_give(void);
extern uint32_t core_ask(void *function, void *argument, uint64_t *anchor);
extern COLLECTOR_NORETURN void core_give_up(uint64_t *anchor);
extern int core_stop(uint32_t cause, const char *what, const char *text);
extern void core_stay(const uint8_t *text, size_t length);
extern void core_panicked(const char *what, const char *text);
extern void *core_zeroed(size_t size);
extern void core_free(void *block);
void *hooks_zeroed(size_t size) { return core_zeroed(size); }
void hooks_free(void *block) { core_free(block); }
void hooks_goes_on(void) { core_gate_give(); }

#if defined(_WIN32) && !defined(__clang__)
WIN_TLS_STORAGE_GLOBAL(core_anchor, 8, ".quad 0")
WIN_TLS_PTR(uint64_t, core_anchor)
#define core_anchor (*win_tls_at_core_anchor())
_Atomic(uint32_t) core_gone;
WIN_TLS_STORAGE_LOCAL(collector_has_fallen, 4, ".long 0")
WIN_TLS_PTR(uint32_t, collector_has_fallen)
#define has_fallen (*win_tls_at_collector_has_fallen())
WIN_TLS_STORAGE_LOCAL(collector_holds_the_game, 4, ".long 0")
WIN_TLS_PTR(uint32_t, collector_holds_the_game)
#define holds_the_game (*win_tls_at_collector_holds_the_game())
#else
__declspec(thread) uint64_t core_anchor;
_Atomic(uint32_t) core_gone;
static __declspec(thread) uint32_t has_fallen, holds_the_game;
#endif
void core_fall_on(void) { if (has_fallen && core_anchor) core_give_up(&core_anchor); }
void core_turn_away(void) {
    if (!atomic_load(&core_gone) || !core_anchor) return;
    has_fallen = 1;
    core_give_up(&core_anchor);
}
#if defined(_WIN32) && !defined(__clang__)
WIN_TLS_PTR(uint32_t, core_idles)
#define core_idles (*win_tls_at_core_idles())
#else
extern __declspec(thread) uint32_t core_idles;
#endif
extern void core_side_waits(void);
extern void core_side_waited(void);
LONG NTAPI RtlWaitOnAddress(volatile void *address, void *seen, size_t size, const LARGE_INTEGER *patience);
BOOL WINAPI wait_or_fall(volatile void *address, void *seen, size_t size, DWORD patience) __asm__("WaitOnAddress");
BOOL WINAPI wait_or_fall(volatile void *address, void *seen, size_t size, DWORD patience) {
    enum { LOOKS_AGAIN_MS = 50, UNITS_PER_MS = 10000 };
    for (DWORD left = patience;;) {
        core_turn_away();
        if (!core_idles) core_side_waits();
        DWORD some = core_anchor && left > LOOKS_AGAIN_MS ? LOOKS_AGAIN_MS : left;
        LARGE_INTEGER then = {.QuadPart = -(int64_t)some * UNITS_PER_MS};
        LONG answer = RtlWaitOnAddress(address, seen, size, some == INFINITE ? NULL : &then);
        if (!core_idles) core_side_waited();
        if (answer != STATUS_TIMEOUT) { if (answer < 0) SetLastError(ERROR_INVALID_PARAMETER); return answer >= 0; }
        if (left != INFINITE) left -= some;
        if (!left) { SetLastError(ERROR_TIMEOUT); return FALSE; }
    }
}

typedef struct Held { Hook *hooks; size_t count; Group *groups; size_t families; const Stretch *code; size_t stretches; Thread *threads; size_t room; Round *round; uint32_t outcome; } Held;
static uint32_t held(void *of) {
    Held *h = of;
    h->outcome = hooks_held(h->hooks, h->count, h->groups, h->families, h->code, h->stretches, h->threads, h->room, h->round);
    return !blood_cdylib_last_trap();
}
uint32_t hooks_guarded(Hook *hooks, size_t count, Group *groups, size_t families, const Stretch *code, size_t stretches, Thread *threads, size_t room, Round *round) {
    Held h = {hooks, count, groups, families, code, stretches, threads, room, round, FAILED};
    if (!hooks_stand_begins()) { round->windows_error = GetLastError(); return FAILED; }
    if (stack_is_short(STACK_FOR_A_STOP)) stack_touch(STACK_FOR_A_STOP);
    core_gate_take();
    holds_the_game = 1;
    uint32_t came_back = core_ask(held, &h, &core_anchor);
    holds_the_game = 0;
    hooks_all_go();
    core_gate_give();
    if (!came_back) {
        if (!has_fallen) core_panicked("while the game stood still", blood_last_trap_msg());
        h.outcome = TRAPPED;
    }
    hooks_stand_ends();
    core_fall_on();
    return h.outcome;
}

enum { RETURN_SLOT = 25 };
typedef struct Registers { uint64_t values[RETURN_SLOT + 1]; } Registers;
typedef struct JumpTail { void (*observer)(const Registers *, uint64_t); uint64_t tag, target; } JumpTail;
void hooks_jump_tail(Registers *registers, const JumpTail *tail) {
    registers->values[RETURN_SLOT] = tail->target;
    tail->observer(registers, tail->tag);
}

static void breaks_off(const char *what, const char *why) {
    static const char stays[] = "a thread of the game or of ours broke off in the middle of Blood";
    atomic_store(&core_gone, 1);
    has_fallen = 1;
    if (holds_the_game) hooks_all_go();
    core_panicked(what, why);
    core_stop(1, what, why);
    core_stay((const uint8_t *)stays, sizeof stays - 1);
}
extern void core_fell(void);
EXCEPTION_DISPOSITION core_falls(EXCEPTION_RECORD *fault, void *frame, CONTEXT *context, DISPATCHER_CONTEXT *there) {
    (void)there;
    if (fault->ExceptionFlags & (EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND) || core_anchor != (uint64_t)frame) return ExceptionContinueSearch;
    switch (fault->ExceptionCode) {
    case EXCEPTION_ACCESS_VIOLATION: case EXCEPTION_IN_PAGE_ERROR: case EXCEPTION_STACK_OVERFLOW: case EXCEPTION_DATATYPE_MISALIGNMENT:
    case EXCEPTION_ILLEGAL_INSTRUCTION: case EXCEPTION_PRIV_INSTRUCTION: case EXCEPTION_INT_DIVIDE_BY_ZERO: case EXCEPTION_BREAKPOINT: break;
    default: return ExceptionContinueSearch;
    }
    context->Rcx = (uint64_t)&core_anchor;
    context->Rdx = fault->ExceptionCode;
    context->R8 = (uint64_t)fault->ExceptionAddress;
    context->Rsp = core_anchor;
    context->Rip = (uint64_t)core_fell;
    return ExceptionContinueExecution;
}
extern void core_join(char *out, size_t room, const char *a, const char *b, const char *c);
static void in_hex(char *out, uint64_t value, int least) {
    int digits = least;
    while (digits < 16 && value >> 4 * digits) digits++;
    for (out[digits] = 0; digits--; value >>= 4) out[digits] = "0123456789abcdef"[value & 15];
}
void core_has_fallen(uint64_t code, uint64_t address) {
    extern const uint8_t __ImageBase[];
    char why[96], what[40], where[40], number[17];
    if (code == EXCEPTION_STACK_OVERFLOW) _resetstkoflw();
    in_hex(number, code, 8);
    core_join(what, sizeof what, code == EXCEPTION_STACK_OVERFLOW ? "its stack ran over" : "a fault of the processor", ", ", number);
    in_hex(number, address - (uint64_t)__ImageBase, 1);
    core_join(where, sizeof where, " at 0x", number, " of the library");
    core_join(why, sizeof why, what, where, NULL);
    breaks_off("a fault in our own code", why);
}

COLLECTOR_NORETURN void blood_cdylib_die(int32_t nested) {
    breaks_off(nested ? "a trap within a trap" : "a trap that nothing of ours stood around", blood_last_trap_msg());
    if (core_anchor) core_give_up(&core_anchor);
    for (;;) Sleep(INFINITE);
}
