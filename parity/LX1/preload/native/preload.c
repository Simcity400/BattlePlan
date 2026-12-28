#include <dlfcn.h>
#include <signal.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern uint32_t lx_open(void), lx_work(uint64_t number), lx_trap(const uint64_t *numbers, size_t count), lx_calls(uint64_t *out);
extern int blood_cdylib_last_trap(void);
extern const char *blood_last_trap_msg(void);

typedef struct Signals { void *handlers[65]; int flags[65]; stack_t stack; sigset_t blocked; } Signals;
static void look(Signals *out) {
    memset(out, 0, sizeof *out);
    for (int i = 1; i < 65; i++) {
        struct sigaction now;
        if (sigaction(i, NULL, &now)) continue;
        out->handlers[i] = now.sa_flags & SA_SIGINFO ? (void *)now.sa_sigaction : (void *)now.sa_handler;
        out->flags[i] = now.sa_flags;
    }
    sigaltstack(NULL, &out->stack);
    pthread_sigmask(0, NULL, &out->blocked);
}
static int differ(const Signals *a, const Signals *b) {
    int count = a->stack.ss_sp != b->stack.ss_sp || memcmp(&a->blocked, &b->blocked, sizeof a->blocked);
    for (int i = 1; i < 65; i++) count += a->handlers[i] != b->handlers[i] || a->flags[i] != b->flags[i];
    return count;
}

static int taken_at_load, changed_by_first_call, opened;
__attribute__((constructor)) static void begins(void) {
    Signals before, after;
    unsetenv("LD_PRELOAD");
    look(&before);
    for (int i = 1; i < 65; i++) taken_at_load += before.handlers[i] != (void *)SIG_DFL && before.handlers[i] != (void *)SIG_IGN;
    taken_at_load += before.stack.ss_sp != NULL;
    opened = (int)lx_open();
    look(&after);
    changed_by_first_call = differ(&before, &after);
}
static void lx_told(int *at_load, int *by_call, int *is_open) { *at_load = taken_at_load; *by_call = changed_by_first_call; *is_open = opened; }
static int lx_point(uint64_t number) {
    Signals before, after;
    int looks = number % 1000 == 0;
    if (looks) look(&before);
    uint32_t done = lx_work(number);
    if (looks) { look(&after); if (differ(&before, &after)) return -1; }
    return done && !blood_cdylib_last_trap();
}
static int lx_break(char *message, size_t room) {
    static const uint64_t numbers[] = {1, 2, 3};
    Signals before, after;
    look(&before);
    uint32_t answer = lx_trap(numbers, 3);
    int trapped = blood_cdylib_last_trap();
    snprintf(message, room, "%s", blood_last_trap_msg());
    look(&after);
    return !answer && trapped && !differ(&before, &after);
}
uint64_t lx_at(uint32_t which) { return which == 0 ? (uint64_t)(uintptr_t)lx_point : which == 1 ? (uint64_t)(uintptr_t)lx_break : (uint64_t)(uintptr_t)lx_told; }
