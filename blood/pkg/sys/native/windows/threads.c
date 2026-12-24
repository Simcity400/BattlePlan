#include <stdint.h>
#include <windows.h>

typedef uint32_t (*Entry)(uint64_t);
typedef struct Start { Entry entry, trapped; uint64_t argument; } Start;

static DWORD WINAPI run(void *given) {
    Start start = *(Start *)given;
    HeapFree(GetProcessHeap(), 0, given);
    if (!start.entry(start.argument) && start.trapped) start.trapped(start.argument);
    return 0;
}

uint64_t sys_thread_start(Entry entry, uint64_t argument, Entry trapped) {
    Start *start = HeapAlloc(GetProcessHeap(), 0, sizeof *start);
    if (!start) return 0;
    *start = (Start){entry, trapped, argument};
    HANDLE thread = CreateThread(NULL, 8 << 20, run, start, STACK_SIZE_PARAM_IS_A_RESERVATION, NULL);
    if (!thread) HeapFree(GetProcessHeap(), 0, start);
    return (uint64_t)(uintptr_t)thread;
}

void sys_thread_join(uint64_t thread) {
    WaitForSingleObject((HANDLE)(uintptr_t)thread, INFINITE);
    CloseHandle((HANDLE)(uintptr_t)thread);
}

uint32_t sys_thread_alone(Entry entry, uint64_t argument) {
    uint64_t thread = sys_thread_start(entry, argument, NULL);
    if (!thread) return 0;
    CloseHandle((HANDLE)(uintptr_t)thread);
    return 1;
}
