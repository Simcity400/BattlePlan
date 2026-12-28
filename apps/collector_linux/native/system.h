#pragma once
#include <errno.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <x86intrin.h>

#define __declspec(what) DECLSPEC_##what
#define DECLSPEC_thread _Thread_local __attribute__((tls_model("initial-exec")))
#define DECLSPEC_noinline __attribute__((noinline))
#define DECLSPEC_noreturn __attribute__((noreturn))
#define DECLSPEC_align(bytes) _Alignas(bytes)
#define __forceinline inline __attribute__((always_inline))
#define _ReturnAddress() __builtin_return_address(0)
#define _AddressOfReturnAddress() ((void *)((uint64_t *)__builtin_frame_address(0) + 1))
#define ARRAYSIZE(list) (sizeof(list) / sizeof *(list))
#define WINAPI
#define INFINITE 0xffffffffu

typedef void *HANDLE;
typedef uint32_t DWORD, ULONG;
typedef int32_t BOOL;
typedef DWORD (*LPTHREAD_START_ROUTINE)(void *);
typedef union LARGE_INTEGER { int64_t QuadPart; } LARGE_INTEGER;
typedef struct FILETIME { DWORD dwLowDateTime, dwHighDateTime; } FILETIME;
typedef struct OVERLAPPED { DWORD Offset; } OVERLAPPED;
enum { WAIT_OBJECT_0 = 0, WAIT_TIMEOUT = 258 };
#define WAIT_FAILED 0xffffffffu
enum { FILE_BEGIN, FILE_CURRENT };
enum { THREAD_PRIORITY_NORMAL, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_HIGHEST };
enum { FALSE, TRUE };

typedef int64_t LONG64;
static inline LONG64 InterlockedCompareExchange64(volatile LONG64 *at, LONG64 to, LONG64 from) { return __sync_val_compare_and_swap(at, from, to); }
#define NtCurrentTeb() ((void *)0)
#define __try
#define __except(filter) if (0)

typedef pthread_mutex_t SRWLOCK;
#define SRWLOCK_INIT PTHREAD_MUTEX_INITIALIZER
static inline void AcquireSRWLockExclusive(SRWLOCK *lock) { pthread_mutex_lock(lock); }
static inline void ReleaseSRWLockExclusive(SRWLOCK *lock) { pthread_mutex_unlock(lock); }
static inline void AcquireSRWLockShared(SRWLOCK *lock) { pthread_mutex_lock(lock); }
static inline void ReleaseSRWLockShared(SRWLOCK *lock) { pthread_mutex_unlock(lock); }
typedef pthread_cond_t CONDITION_VARIABLE;
#define CONDITION_VARIABLE_INIT PTHREAD_COND_INITIALIZER
BOOL SleepConditionVariableSRW(CONDITION_VARIABLE *signal, SRWLOCK *lock, DWORD milliseconds, ULONG flags);
static inline void WakeConditionVariable(CONDITION_VARIABLE *signal) { pthread_cond_signal(signal); }
static inline void WakeAllConditionVariable(CONDITION_VARIABLE *signal) { pthread_cond_broadcast(signal); }

BOOL WaitOnAddress(volatile void *address, void *seen, size_t bytes, DWORD milliseconds);
void WakeByAddressAll(void *address);
void WakeByAddressSingle(void *address);
void FlushProcessWriteBuffers(void);
BOOL SwitchToThread(void);
void Sleep(DWORD milliseconds);

BOOL QueryPerformanceCounter(LARGE_INTEGER *now);
BOOL QueryPerformanceFrequency(LARGE_INTEGER *second);
uint64_t GetTickCount64(void);

DWORD GetCurrentThreadId(void);
HANDLE GetCurrentThread(void);
HANDLE GetCurrentProcess(void);
DWORD GetThreadId(HANDLE thread);
BOOL SetThreadPriority(HANDLE thread, int priority);
int GetThreadPriority(HANDLE thread);
BOOL GetThreadTimes(HANDLE thread, FILETIME *created, FILETIME *exited, FILETIME *kernel, FILETIME *user);
BOOL QueryThreadCycleTime(HANDLE thread, uint64_t *cycles);
BOOL GetProcessTimes(HANDLE process, FILETIME *created, FILETIME *exited, FILETIME *kernel, FILETIME *user);
BOOL QueryProcessCycleTime(HANDLE process, uint64_t *cycles);

BOOL SetEvent(HANDLE event);
BOOL ResetEvent(HANDLE event);
DWORD WaitForSingleObject(HANDLE handle, DWORD milliseconds);
BOOL CloseHandle(HANDLE handle);
BOOL WriteFile(HANDLE file, const void *bytes, DWORD length, DWORD *written, OVERLAPPED *place);
BOOL FlushFileBuffers(HANDLE file);
BOOL SetFilePointerEx(HANDLE file, LARGE_INTEGER distance, LARGE_INTEGER *place, DWORD from);
BOOL SetEndOfFile(HANDLE file);
DWORD GetLastError(void);
DWORD GetFullPathNameW(const uint16_t *path, DWORD room, uint16_t *out, uint16_t **file);
void SetLastError(DWORD code);

#define TLS_OUT_OF_INDEXES 0xffffffffu
static inline DWORD TlsAlloc(void) { return TLS_OUT_OF_INDEXES; }
static inline BOOL TlsFree(DWORD slot) { (void)slot; return 0; }
enum { MEM_COMMIT = 0x1000, MEM_RESERVE = 0x2000, MEM_RELEASE = 0x8000, PAGE_NOACCESS = 1, PAGE_READWRITE = 4 };
void *VirtualAlloc(void *at, size_t bytes, DWORD what, DWORD access);
BOOL VirtualFree(void *at, size_t bytes, DWORD what);
static inline uint8_t _BitScanReverse64(unsigned long *bit, uint64_t of) { if (of) *bit = 63u - (unsigned long)__builtin_clzll(of); return of != 0; }
#undef __cpuid
static inline void __cpuid(int words[4], int leaf) {
    __asm__ volatile("cpuid" : "=a"(words[0]), "=b"(words[1]), "=c"(words[2]), "=d"(words[3]) : "a"(leaf), "c"(0));
}

HANDLE system_event(void);
#define CreateEventW(security, stays, set, name) system_event()
enum { TIMER_ALL_ACCESS = 0 };
static inline HANDLE CreateWaitableTimerExW(void *security, void *name, DWORD flags, DWORD access) { (void)security; (void)name; (void)flags; (void)access; return NULL; }
static inline BOOL SetWaitableTimer(HANDLE timer, const LARGE_INTEGER *then, int32_t again, void *call, void *of, BOOL wakes) { (void)timer; (void)then; (void)again; (void)call; (void)of; (void)wakes; return 0; }
static inline DWORD WaitForMultipleObjects(DWORD count, const HANDLE *handles, BOOL all, DWORD milliseconds) { (void)count; (void)all; return WaitForSingleObject(handles[0], milliseconds); }
uint64_t system_thread_ran(DWORD id);
HANDLE system_file(int file);
HANDLE system_thread(LPTHREAD_START_ROUTINE run, size_t stack);
HANDLE system_pthread(uint64_t thread);
uint32_t system_reaches_all(void);
static inline uint64_t system_number(const char **at) {
    uint64_t number = 0;
    for (; **at >= '0' && **at <= '9'; ++*at) number = number * 10 + (uint64_t)(**at - '0');
    return number;
}
int system_thread_now(DWORD id, char *state, uint64_t *user, uint64_t *kernel);
