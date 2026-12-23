#include <intrin.h>
#include <windows.h>
#include "probe.h"

typedef struct Flight { uint64_t order, amount; } Flight;
typedef struct Registers { uint64_t values[16]; } Registers;
typedef uint64_t (*Game)(Probe *, uint64_t);

extern void hooks_before(Probe *probe, uint64_t caller, Flight *flight);
extern void hooks_after(Probe *probe, const Flight *flight, uint64_t result);
extern void hooks_escaped(Probe *probe, const Flight *flight);
extern void hooks_observe(const Registers *registers, Probe *probe);

uint64_t hooks_originals[SHELLS];
volatile LONG64 hooks_flights[SHELLS];

/* The only frame of ours below the game's function. Blood runs before and after it, never above it. */
uint64_t hooks_shell(Probe *probe, uint64_t caller, Game original, uint64_t second) {
    Flight flight = {0};
    uint64_t result = 0;
    int returned = 0;
    __try {
        hooks_before(probe, caller, &flight);
        result = original(probe, second);
        returned = 1;
        hooks_after(probe, &flight, result);
    } __finally {
        if (!returned) hooks_escaped(probe, &flight);
    }
    return result;
}

#define PLAIN_ENTRY(name, shell) \
    uint64_t name(Probe *probe, uint64_t second) { return hooks_shell(probe, (uint64_t)_ReturnAddress(), (Game)hooks_originals[shell], second); }
PLAIN_ENTRY(hooks_enter_inline, SHELL_INLINE)
PLAIN_ENTRY(hooks_enter_distance, SHELL_DISTANCE)
PLAIN_ENTRY(hooks_enter_branch, SHELL_BRANCH)
PLAIN_ENTRY(hooks_enter_leading_call, SHELL_LEADING_CALL)
PLAIN_ENTRY(hooks_enter_call, SHELL_CALL)
PLAIN_ENTRY(hooks_enter_flag, SHELL_FLAG)
PLAIN_ENTRY(hooks_enter_assign, SHELL_ASSIGN)

extern char hooks_enter_counted_inline[], hooks_leave_counted_inline[], hooks_enter_counted_call[], hooks_leave_counted_call[];
extern char hooks_enter_indirect[], hooks_leave_indirect[], hooks_enter_push_frame[], hooks_leave_push_frame[];

/* Where the hook at a site leads. */
__declspec(dllexport) void hooks_landing(int shell, Landing *landing) {
    static void *const plain[] = {hooks_enter_inline, hooks_enter_distance, hooks_enter_branch, hooks_enter_leading_call, hooks_enter_call, hooks_enter_flag, hooks_enter_assign};
    static char *const stubs[][2] = {
        {hooks_enter_counted_inline, hooks_leave_counted_inline}, {hooks_enter_counted_call, hooks_leave_counted_call},
        {hooks_enter_indirect, hooks_leave_indirect}, {hooks_enter_push_frame, hooks_leave_push_frame}};
    *landing = (Landing){0};
    if (shell < SHELL_COUNTED_INLINE) { landing->entry = (uint64_t)plain[shell]; return; }
    landing->entry = landing->stub = (uint64_t)stubs[shell - SHELL_COUNTED_INLINE][0];
    landing->stub_end = (uint64_t)stubs[shell - SHELL_COUNTED_INLINE][1];
    if (shell != SHELL_PUSH_FRAME) landing->counter = (uint64_t)&hooks_flights[shell];
}
__declspec(dllexport) void hooks_bind(int shell, uint64_t original) { hooks_originals[shell] = original; }

/* A tap's observer that ends in the game's exception, once Blood has returned. */
__declspec(dllexport) void hooks_observe_and_raise(const Registers *registers, Probe *probe) {
    int finished = 0;
    hooks_observe(registers, probe);
    __try {
        if (probe->raise) probe->raise();
        finished = 1;
    } __finally {
        if (finished) probe->returned++; else probe->escaped++;
    }
}

typedef struct JumpTail { void (*observer)(const Registers *, uint64_t); uint64_t tag, target; } JumpTail;
enum { RETURN_SLOT = 25 };
void hooks_jump_tail(Registers *registers, const JumpTail *tail) {
    registers->values[RETURN_SLOT] = tail->target;
    tail->observer(registers, tail->tag);
}

/* Whether the processor and Windows keep 256-bit registers. */
uint8_t hooks_wide;
BOOL WINAPI DllMain(HINSTANCE module, DWORD reason, LPVOID process_exit) {
    (void)module, (void)process_exit;
    if (reason == DLL_PROCESS_ATTACH) hooks_wide = IsProcessorFeaturePresent(PF_AVX_INSTRUCTIONS_AVAILABLE) != 0;
    return TRUE;
}
