#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <windows.h>
#include <psapi.h>
#include <tlhelp32.h>
#include <winternl.h>
#include <intrin.h>

int32_t sys_thread_level(void) { return GetThreadPriority(GetCurrentThread()); }
// Only a process of the usual class is moved, and only back from where this put it: whoever started it with another one meant that.
void sys_process_hasten(int32_t on) {
    HANDLE own = GetCurrentProcess();
    if (GetPriorityClass(own) == (DWORD)(on ? NORMAL_PRIORITY_CLASS : ABOVE_NORMAL_PRIORITY_CLASS)) SetPriorityClass(own, on ? ABOVE_NORMAL_PRIORITY_CLASS : NORMAL_PRIORITY_CLASS);
}
uint32_t sys_thread_set_level(int32_t level) { return SetThreadPriority(GetCurrentThread(), level) ? 0 : GetLastError(); }
int32_t sys_process_give_way(int32_t yes) {
    static DWORD own;
    HANDLE process = GetCurrentProcess();
    DWORD now = GetPriorityClass(process);
    if (yes && !own && (now == NORMAL_PRIORITY_CLASS || now == ABOVE_NORMAL_PRIORITY_CLASS) && SetPriorityClass(process, BELOW_NORMAL_PRIORITY_CLASS)) own = now;
    if (!yes && own) {
        if (now == BELOW_NORMAL_PRIORITY_CLASS) SetPriorityClass(process, own);
        own = 0;
    }
    return GetPriorityClass(process) == BELOW_NORMAL_PRIORITY_CLASS;
}

static int lies_in(const WCHAR *path, const WCHAR *folder) {
    size_t length = wcslen(folder);
    for (; *path; path++) if (!_wcsnicmp(path, folder, length)) return 1;
    return 0;
}
// The threads that a driver of the graphics card began in this program, told by where Windows keeps every driver, whoever made it. Raises only.
static void CALLBACK raise_drivers(PTP_CALLBACK_INSTANCE instance, void *wanted) {
    (void)instance;
    int level = (int)(intptr_t)wanted;
    HANDLE all = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
    if (all == INVALID_HANDLE_VALUE) return;
    THREADENTRY32 one = {.dwSize = sizeof one};
    DWORD own = GetCurrentProcessId();
    for (BOOL more = Thread32First(all, &one); more; more = Thread32Next(all, &one)) {
        if (one.th32OwnerProcessID != own) continue;
        HANDLE thread = OpenThread(THREAD_QUERY_INFORMATION | THREAD_SET_INFORMATION, FALSE, one.th32ThreadID);
        if (!thread) continue;
        void *begins = NULL;
        HMODULE library = NULL;
        WCHAR path[1024];
        // 9 is ThreadQuerySetWin32StartAddress, which the header doesn't name.
        if (!NtQueryInformationThread(thread, (THREADINFOCLASS)9, &begins, sizeof begins, NULL) && begins
            && GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, (LPCWSTR)begins, &library)) {
            DWORD length = GetModuleFileNameW(library, path, 1024);
            if (length && length < 1024 && lies_in(path, L"\\DriverStore\\") && GetThreadPriority(thread) < level) SetThreadPriority(thread, level);
        }
        CloseHandle(thread);
    }
    CloseHandle(all);
}
// On a thread of the system: looking through all threads of the computer takes milliseconds, and whoever draws has none to give.
void sys_process_raise_drivers(int32_t level) { TrySubmitThreadpoolCallback(raise_drivers, (void *)(intptr_t)level, NULL); }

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
int32_t sys_memory_is_short(void) {
    static INIT_ONCE once = INIT_ONCE_STATIC_INIT;
    static HANDLE word;
    BOOL begins = FALSE;
    if (!InitOnceBeginInitialize(&once, 0, &begins, NULL)) return 0;
    if (begins) {
        word = CreateMemoryResourceNotification(LowMemoryResourceNotification);
        InitOnceComplete(&once, 0, NULL);
    }
    BOOL is_low = FALSE;
    return word && QueryMemoryResourceNotification(word, &is_low) && is_low;
}
/* Whether Windows can still promise so much, and the job that the process runs in as well. A limit of a job around that one is not told. */
static int32_t is_promised(uint64_t bytes) {
    MEMORYSTATUSEX status = {.dwLength = sizeof status};
    if (!GlobalMemoryStatusEx(&status) || bytes > status.ullAvailPageFile) return 0;
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION job = {0};
    if (!QueryInformationJobObject(NULL, JobObjectExtendedLimitInformation, &job, sizeof job, NULL)) return 1;
    DWORD limits = job.BasicLimitInformation.LimitFlags;
    if (limits & JOB_OBJECT_LIMIT_JOB_MEMORY) {
        JOBOBJECT_LIMIT_VIOLATION_INFORMATION now = {0};
        if (!QueryInformationJobObject(NULL, JobObjectLimitViolationInformation, &now, sizeof now, NULL)) return 0;
        if (now.JobMemory > job.JobMemoryLimit || bytes > job.JobMemoryLimit - now.JobMemory) return 0;
    }
    if (limits & JOB_OBJECT_LIMIT_PROCESS_MEMORY) {
        PROCESS_MEMORY_COUNTERS_EX own = {.cb = sizeof own};
        if (!GetProcessMemoryInfo(GetCurrentProcess(), (PROCESS_MEMORY_COUNTERS *)&own, sizeof own)) return 0;
        if (own.PrivateUsage > job.ProcessMemoryLimit || bytes > job.ProcessMemoryLimit - own.PrivateUsage) return 0;
    }
    return 1;
}
/* Only where that says no is it asked for and given back untouched, because Windows can make its file larger. Until it is given back such a trial is memory of
   this process for everybody who counts: half a gigabyte at each step of the map's hours. */
int32_t sys_memory_fits(uint64_t bytes) {
    if (is_promised(bytes)) return 1;
    void *room = bytes > SIZE_MAX ? NULL : VirtualAlloc(NULL, (SIZE_T)bytes, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    return room && VirtualFree(room, 0, MEM_RELEASE);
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
// How long another process has computed, and how many bytes it has read and written, pipes included.
int32_t sys_process_work(uint32_t pid, uint64_t *out, size_t room) {
    HANDLE process = room < 2 ? NULL : OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!process) return 0;
    FILETIME created, exited, kernel, user;
    IO_COUNTERS moved = {0};
    int32_t told = GetProcessTimes(process, &created, &exited, &kernel, &user) && GetProcessIoCounters(process, &moved);
    if (told) {
        out[0] = ns(kernel) + ns(user);
        out[1] = moved.ReadTransferCount + moved.WriteTransferCount;
    }
    CloseHandle(process);
    return told;
}
void sys_process_close(uint64_t process) { CloseHandle((HANDLE)(uintptr_t)process); }

static int32_t missing_std_handle(HANDLE h) { return h == NULL || h == INVALID_HANDLE_VALUE; }
int32_t sys_console_reaches(int32_t is_err) {
    HANDLE h = GetStdHandle(is_err ? STD_ERROR_HANDLE : STD_OUTPUT_HANDLE);
    if (missing_std_handle(h)) return 0;
    DWORD mode = 0;
    switch (GetFileType(h)) {
        case FILE_TYPE_PIPE:
        case FILE_TYPE_DISK:
            return 1;
        case FILE_TYPE_CHAR:
            return GetConsoleMode(h, &mode) != 0 ? 1 : 0;
        default:
            return 0;
    }
}
int32_t sys_console_attach(void) {
    static volatile LONG state = 0;
    static int32_t attached = 0;
    if (InterlockedCompareExchange(&state, 1, 0) == 0) {
        if (AttachConsole(ATTACH_PARENT_PROCESS) || GetLastError() == ERROR_ACCESS_DENIED) {
            const DWORD streams[3] = { STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE };
            FILE *files[3] = { stdin, stdout, stderr };
            const char *names[3] = { "CONIN$", "CONOUT$", "CONOUT$" };
            const char *modes[3] = { "r", "w", "w" };
            for (int i = 0; i < 3; i++) {
                if (!missing_std_handle(GetStdHandle(streams[i]))) continue;
                FILE *reopened = NULL;
                if (freopen_s(&reopened, names[i], modes[i], files[i]) != 0 || missing_std_handle(GetStdHandle(streams[i]))) {
                    HANDLE h = CreateFileA(names[i], GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
                    if (!missing_std_handle(h)) SetStdHandle(streams[i], h);
                }
            }
            attached = 1;
        }
        InterlockedExchange(&state, 2);
    } else {
        while (InterlockedCompareExchange(&state, 2, 2) != 2) Sleep(0);
    }
    return attached;
}

uint64_t sys_process_command_line_utf16(uint16_t *out, size_t room) {
    const wchar_t *cmd = GetCommandLineW();
    if (!cmd) return 0;
    size_t len = wcslen(cmd);
    if (out && room > 0) {
        size_t copy = len < room ? len : room;
        memcpy(out, cmd, copy * sizeof(uint16_t));
    }
    return (uint64_t)len;
}
uint64_t sys_process_cmdline_bytes(uint8_t *out, size_t room) { (void)out; (void)room; return 0; }
