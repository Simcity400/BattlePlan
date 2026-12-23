/* As `apps/collector/native/guard.c`, without the recording that a trap ends there. */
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

/* A trap skips the rest of the Blood call, and with it the part that starts the threads again. */
uint32_t hooks_guarded(Hook *hooks, size_t count, const Stretch *code, size_t stretches, Thread *threads, size_t room, Round *round) {
    uint32_t outcome = hooks_held(hooks, count, code, stretches, threads, room, round);
    if (!blood_cdylib_last_trap()) return outcome;
    for (size_t i = round->threads; i-- > 0;) {
        HANDLE handle = (HANDLE)threads[i].handle;
        if (threads[i].raised) SetThreadPriority(handle, threads[i].priority);
        if (threads[i].held) ResumeThread(handle);
    }
    return TRAPPED;
}

/* The collector counts calls in the record of each thread. This test's shells count in the hook's own word. */
uint32_t core_occupied(void) { return 0; }
uint32_t core_family_inside(uint64_t owner) { (void)owner; return 0; }
