#include <stdint.h>
#include <string.h>
#include <windows.h>
#include <heapapi.h>
#include <psapi.h>
#include <intrin.h>

int32_t sys_thread_level(void) { return GetThreadPriority(GetCurrentThread()); }
uint32_t sys_thread_set_level(int32_t level) { return SetThreadPriority(GetCurrentThread(), level) ? 0 : GetLastError(); }

uint64_t sys_process_processors(void) {
    DWORD_PTR process = 0, system = 0;
    if (GetProcessAffinityMask(GetCurrentProcess(), &process, &system) && process) return process;
    DWORD count = GetActiveProcessorCount(ALL_PROCESSOR_GROUPS);
    return count >= 64 ? UINT64_MAX : ((uint64_t)1 << count) - 1;
}

int32_t sys_process_memory(uint64_t process, uint64_t *out, size_t room) {
    HANDLE handle = process ? (HANDLE)(uintptr_t)process : GetCurrentProcess();
    PROCESS_MEMORY_COUNTERS_EX2 newer = {.cb = sizeof newer};
    PROCESS_MEMORY_COUNTERS_EX older = {.cb = sizeof older};
    if (room < 4) return 0;
    if (GetProcessMemoryInfo(handle, (PROCESS_MEMORY_COUNTERS *)&newer, sizeof newer)) {
        out[0] = newer.PrivateUsage;
        out[1] = newer.PeakPagefileUsage;
        out[2] = newer.WorkingSetSize;
        out[3] = newer.PrivateWorkingSetSize;
        return 1;
    }
    if (!GetProcessMemoryInfo(handle, (PROCESS_MEMORY_COUNTERS *)&older, sizeof older)) return 0;
    out[0] = older.PrivateUsage;
    out[1] = older.PeakPagefileUsage;
    out[2] = out[3] = older.WorkingSetSize;
    return 1;
}
uint64_t sys_available_memory(void) {
    MEMORYSTATUSEX status = {.dwLength = sizeof status};
    return GlobalMemoryStatusEx(&status) ? status.ullAvailPhys : 0;
}

static uint64_t ns(FILETIME time) { return ((uint64_t)time.dwHighDateTime << 32 | time.dwLowDateTime) * 100; }
uint64_t sys_thread_ns(void) {
    FILETIME created, exited, kernel, user;
    return GetThreadTimes(GetCurrentThread(), &created, &exited, &kernel, &user) ? ns(kernel) + ns(user) : 0;
}
uint64_t sys_process_ns(void) {
    FILETIME created, exited, kernel, user;
    return GetProcessTimes(GetCurrentProcess(), &created, &exited, &kernel, &user) ? ns(kernel) + ns(user) : 0;
}
uint64_t sys_thread_cycles(void) {
    ULONG64 cycles = 0;
    return QueryThreadCycleTime(GetCurrentThread(), &cycles) ? cycles : 0;
}
uint64_t sys_cycle_counter(void) { return __rdtsc(); }

uint64_t sys_process_open(uint32_t pid, int32_t *gone) {
    HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, FALSE, pid);
    *gone = !process && GetLastError() == ERROR_INVALID_PARAMETER;
    return (uint64_t)(uintptr_t)process;
}
int32_t sys_process_alive(uint64_t process) { return WaitForSingleObject((HANDLE)(uintptr_t)process, 0) != WAIT_OBJECT_0; }
void sys_process_close(uint64_t process) { CloseHandle((HANDLE)(uintptr_t)process); }

typedef struct Summary { DWORD cb; SIZE_T allocated, committed, reserved, most; } Summary;
typedef BOOL(WINAPI *Summarise)(HANDLE, DWORD, Summary *);
uint64_t sys_heap_committed(void) {
    Summarise summarise = (Summarise)(void *)GetProcAddress(GetModuleHandleW(L"kernel32.dll"), "HeapSummary");
    Summary summary = {.cb = sizeof summary};
    return summarise && summarise(GetProcessHeap(), 0, &summary) ? summary.committed : 0;
}
int32_t sys_heap_segmented(void) { return *(const uint32_t *)((const uint8_t *)GetProcessHeap() + 16) == 0xddeeddee; }
