#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <windows.h>

typedef struct Hook Hook;
typedef struct Stretch Stretch;
typedef struct Thread { uint64_t handle, ip, sp; uint32_t id; int32_t priority; uint8_t held, raised; } Thread;
typedef struct Round { uint32_t purpose, windows_error; uint64_t threads; } Round;
enum { TRAPPED = 6 };

extern uint32_t hooks_held(Hook *hooks, size_t count, const Stretch *code, size_t stretches, Thread *threads, size_t room, Round *round);
extern int blood_cdylib_last_trap(void);
extern const char *blood_last_trap_msg(void);
extern void core_gate_take(void), core_gate_give(void);
extern uint32_t core_ask(void *function, void *argument, uint64_t *anchor);
extern __declspec(noreturn) void core_give_up(uint64_t *anchor);
extern int core_stop(uint32_t cause, const char *what, const char *text);
extern void core_stay(const uint8_t *text, size_t length);
extern void core_panicked(const char *what, const char *text);

__declspec(thread) uint64_t core_anchor;
_Atomic(uint32_t) core_gone;

static void let_go(Thread *thread) {
    HANDLE handle = (HANDLE)thread->handle;
    if (thread->raised) SetThreadPriority(handle, thread->priority);
    if (thread->held) ResumeThread(handle);
}

typedef struct Held { Hook *hooks; size_t count; const Stretch *code; size_t stretches; Thread *threads; size_t room; Round *round; uint32_t outcome; } Held;
static uint32_t held(void *of) {
    Held *h = of;
    h->outcome = hooks_held(h->hooks, h->count, h->code, h->stretches, h->threads, h->room, h->round);
    return !blood_cdylib_last_trap();
}
uint32_t hooks_guarded(Hook *hooks, size_t count, const Stretch *code, size_t stretches, Thread *threads, size_t room, Round *round) {
    Held h = {hooks, count, code, stretches, threads, room, round, TRAPPED};
    core_gate_take();
    if (!core_ask(held, &h, &core_anchor)) {
        for (size_t i = round->threads; i-- > 0;) let_go(&threads[i]);
        core_panicked("while the game stood still", blood_last_trap_msg());
        h.outcome = TRAPPED;
    }
    core_gate_give();
    return h.outcome;
}

typedef struct Registers { uint64_t values[16]; } Registers;
typedef struct JumpTail { void (*observer)(const Registers *, uint64_t); uint64_t tag, target; } JumpTail;
enum { RETURN_SLOT = 25 };
void hooks_jump_tail(Registers *registers, const JumpTail *tail) {
    registers->values[RETURN_SLOT] = tail->target;
    tail->observer(registers, tail->tag);
}

__declspec(noreturn) void blood_cdylib_die(int32_t nested) {
    static const char stays[] = "a thread of the game or of ours broke off in the middle of Blood";
    const char *what = nested ? "a trap within a trap" : "a trap that nothing of ours stood around";
    atomic_store(&core_gone, 1);
    core_panicked(what, blood_last_trap_msg());
    core_stop(1, what, blood_last_trap_msg());
    core_stay((const uint8_t *)stays, sizeof stays - 1);
    if (core_anchor) core_give_up(&core_anchor);
    for (;;) Sleep(INFINITE);
}
