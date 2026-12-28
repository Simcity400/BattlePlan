#include "system.h"
#include <fcntl.h>
#include <limits.h>
#include <linux/futex.h>
#include <linux/membarrier.h>
#include <sched.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

enum { A_THREAD, A_FILE, AN_EVENT, A_PTHREAD };
enum { MS = 1000000, SECOND = 1000000000, STEP_NS = 100 };
typedef struct Event { _Atomic(uint32_t) set; } Event;
typedef struct Worker {
    pthread_t thread;
    LPTHREAD_START_ROUTINE run;
    _Atomic(uint32_t) id, is_over, is_left;
    FILETIME user, kernel;
    uint64_t worked_ns;
} Worker;

static uint32_t kind_of(HANDLE handle) { return (uint32_t)((uintptr_t)handle & 3); }
HANDLE system_file(int file) { return (HANDLE)((uintptr_t)(uint32_t)file << 2 | A_FILE); }
static int file_in(HANDLE handle) { return (int)((uintptr_t)handle >> 2); }
static Event *event_in(HANDLE handle) { return (Event *)((uintptr_t)handle - AN_EVENT); }
HANDLE system_pthread(uint64_t thread) { return thread ? (HANDLE)(uintptr_t)(thread | A_PTHREAD) : NULL; }
static pthread_t thread_in(HANDLE handle) { return kind_of(handle) == A_THREAD ? ((Worker *)handle)->thread : (pthread_t)((uintptr_t)handle - A_PTHREAD); }

static uint64_t clock_ns(clockid_t clock) {
    struct timespec t;
    return clock_gettime(clock, &t) ? 0 : (uint64_t)t.tv_sec * SECOND + (uint64_t)t.tv_nsec;
}
static uint64_t now(void) { return clock_ns(CLOCK_MONOTONIC); }
static struct timespec time_of(uint64_t ns) { return (struct timespec){(time_t)(ns / SECOND), (long)(ns % SECOND)}; }

static int futex_wait(void *at, uint32_t seen, const struct timespec *limit) {
    return syscall(SYS_futex, at, FUTEX_WAIT_PRIVATE, seen, limit, NULL, 0) ? errno : 0;
}
static void futex_wake(void *at, int threads) { syscall(SYS_futex, at, FUTEX_WAKE_PRIVATE, threads, NULL, NULL, 0); }

BOOL WaitOnAddress(volatile void *address, void *seen, size_t bytes, DWORD milliseconds) {
    uint32_t old;
    struct timespec limit = time_of((uint64_t)milliseconds * MS);
    if (bytes != sizeof old) { errno = EINVAL; return 0; }
    memcpy(&old, seen, sizeof old);
    return futex_wait((void *)address, old, milliseconds == INFINITE ? NULL : &limit) != ETIMEDOUT;
}
void WakeByAddressAll(void *address) { futex_wake(address, INT_MAX); }
void WakeByAddressSingle(void *address) { futex_wake(address, 1); }

uint32_t system_reaches_all(void) { return !syscall(SYS_membarrier, MEMBARRIER_CMD_REGISTER_PRIVATE_EXPEDITED, 0, 0); }
void FlushProcessWriteBuffers(void) { syscall(SYS_membarrier, MEMBARRIER_CMD_PRIVATE_EXPEDITED, 0, 0); }

BOOL SwitchToThread(void) { return !sched_yield(); }
void Sleep(DWORD milliseconds) {
    struct timespec left = time_of((uint64_t)milliseconds * MS);
    if (milliseconds == INFINITE) for (;;) pause();
    while (nanosleep(&left, &left) && errno == EINTR) {}
}
BOOL SleepConditionVariableSRW(CONDITION_VARIABLE *signal, SRWLOCK *lock, DWORD milliseconds, ULONG flags) {
    (void)flags;
    if (milliseconds == INFINITE) return !pthread_cond_wait(signal, lock);
    struct timespec until = time_of(now() + (uint64_t)milliseconds * MS);
    return !pthread_cond_clockwait(signal, lock, CLOCK_MONOTONIC, &until);
}

BOOL QueryPerformanceCounter(LARGE_INTEGER *at) { at->QuadPart = (int64_t)(now() / STEP_NS); return 1; }
BOOL QueryPerformanceFrequency(LARGE_INTEGER *second) { second->QuadPart = SECOND / STEP_NS; return 1; }
uint64_t GetTickCount64(void) { return now() / MS; }

HANDLE system_event(void) {
    Event *event = calloc(1, sizeof *event);
    return event ? (HANDLE)((uintptr_t)event + AN_EVENT) : NULL;
}
BOOL SetEvent(HANDLE handle) {
    if (!handle) return 0;
    Event *event = event_in(handle);
    if (!atomic_exchange(&event->set, 1)) futex_wake(&event->set, 1);
    return 1;
}
BOOL ResetEvent(HANDLE handle) {
    if (!handle) return 0;
    atomic_store(&event_in(handle)->set, 0);
    return 1;
}
static DWORD wait_for(_Atomic(uint32_t) *set, int takes, DWORD milliseconds) {
    uint64_t until = now() + (uint64_t)milliseconds * MS;
    while (!(takes ? atomic_exchange(set, 0) : atomic_load(set))) {
        uint64_t at = now();
        struct timespec left = time_of(until > at ? until - at : 0);
        if (milliseconds != INFINITE && at >= until) return WAIT_TIMEOUT;
        futex_wait(set, 0, milliseconds == INFINITE ? NULL : &left);
    }
    return WAIT_OBJECT_0;
}
DWORD WaitForSingleObject(HANDLE handle, DWORD milliseconds) {
    if (!handle || kind_of(handle) == A_FILE || kind_of(handle) == A_PTHREAD) return WAIT_FAILED;
    return kind_of(handle) == AN_EVENT ? wait_for(&event_in(handle)->set, 1, milliseconds) : wait_for(&((Worker *)handle)->is_over, 0, milliseconds);
}
static void leave(Worker *worker) {
    pthread_t thread = worker->thread;
    if (!atomic_exchange(&worker->is_left, 1)) { pthread_detach(thread); return; }
    pthread_join(thread, NULL);
    free(worker);
}
BOOL CloseHandle(HANDLE handle) {
    if (!handle) return 0;
    if (kind_of(handle) == A_FILE) return !close(file_in(handle));
    if (kind_of(handle) == AN_EVENT) free(event_in(handle));
    if (kind_of(handle) == A_THREAD) leave(handle);
    return 1;
}

static void *starts(void *of) {
    Worker *own = of;
    FILETIME unused;
    atomic_store(&own->id, GetCurrentThreadId());
    futex_wake(&own->id, INT_MAX);
    own->run(NULL);
    GetThreadTimes(GetCurrentThread(), &unused, &unused, &own->kernel, &own->user);
    own->worked_ns = clock_ns(CLOCK_THREAD_CPUTIME_ID);
    atomic_store(&own->is_over, 1);
    futex_wake(&own->is_over, INT_MAX);
    if (atomic_exchange(&own->is_left, 1)) free(own);
    return NULL;
}
HANDLE system_thread(LPTHREAD_START_ROUTINE run, size_t stack) {
    pthread_attr_t with;
    Worker *worker = calloc(1, sizeof *worker);
    if (!worker || pthread_attr_init(&with)) { free(worker); return NULL; }
    worker->run = run;
    int refused = pthread_attr_setstacksize(&with, stack) || pthread_create(&worker->thread, &with, starts, worker);
    pthread_attr_destroy(&with);
    if (refused) { free(worker); return NULL; }
    return worker;
}
DWORD GetCurrentThreadId(void) {
    static _Thread_local DWORD own;
    if (!own) own = (DWORD)syscall(SYS_gettid);
    return own;
}
HANDLE GetCurrentThread(void) { return system_pthread(pthread_self()); }
HANDLE GetCurrentProcess(void) { return NULL; }
BOOL SetThreadPriority(HANDLE thread, int priority) { (void)thread; (void)priority; return 1; }
int GetThreadPriority(HANDLE thread) { (void)thread; return THREAD_PRIORITY_ABOVE_NORMAL; }

enum { NO_CLOCK = -1, NUMBER_FROM_BIT = 3 };
static clockid_t clock_of(HANDLE thread) {
    clockid_t clock;
    return pthread_getcpuclockid(thread_in(thread), &clock) ? NO_CLOCK : clock;
}
DWORD GetThreadId(HANDLE thread) {
    if (kind_of(thread) == A_PTHREAD) return (DWORD)~(clock_of(thread) >> NUMBER_FROM_BIT);
    Worker *worker = thread;
    while (!atomic_load(&worker->id)) futex_wait(&worker->id, 0, NULL);
    return atomic_load(&worker->id);
}
int system_thread_now(DWORD id, char *state, uint64_t *user, uint64_t *kernel) {
    enum { FROM_STATE_TO_USER = 11 };
    char path[48], text[512];
    snprintf(path, sizeof path, "/proc/self/task/%u/stat", id);
    int file = open(path, O_RDONLY | O_CLOEXEC);
    if (file < 0) return 0;
    ssize_t length = read(file, text, sizeof text - 1);
    close(file);
    if (length <= 0) return 0;
    text[length] = 0;
    const char *at = strrchr(text, ')');
    if (!at || at[1] != ' ' || !at[2]) return 0;
    at += 2;
    *state = *at;
    for (uint32_t i = 0; i < FROM_STATE_TO_USER; i++, at++) if (!(at = strchr(at, ' '))) return 0;
    *user = system_number(&at);
    if (*at++ != ' ') return 0;
    *kernel = system_number(&at);
    return *at == ' ';
}
uint64_t system_thread_ran(DWORD id) {
    enum { OF_A_THREAD = 4, SCHEDULED = 2 };
    return clock_ns((clockid_t)(~id << NUMBER_FROM_BIT | OF_A_THREAD | SCHEDULED));
}
static FILETIME steps(uint64_t count) { return (FILETIME){(DWORD)count, (DWORD)(count >> 32)}; }
BOOL GetThreadTimes(HANDLE thread, FILETIME *created, FILETIME *exited, FILETIME *kernel, FILETIME *user) {
    char state;
    uint64_t u, k;
    long rate = sysconf(_SC_CLK_TCK);
    const Worker *worker = kind_of(thread) == A_THREAD ? thread : NULL;
    *created = *exited = steps(0);
    int runs = rate > 0 && system_thread_now(GetThreadId(thread), &state, &u, &k);
    if (worker && atomic_load(&worker->is_over)) { *user = worker->user; *kernel = worker->kernel; return 1; }
    if (!runs) return 0;
    *user = steps(u * (SECOND / STEP_NS) / (uint64_t)rate);
    *kernel = steps(k * (SECOND / STEP_NS) / (uint64_t)rate);
    return 1;
}
double core_tick_ns(void);
static BOOL cycles_in(uint64_t ns, uint64_t *cycles) {
    double tick = core_tick_ns();
    if (tick <= 0) return 0;
    *cycles = (uint64_t)((double)ns / tick);
    return 1;
}
BOOL QueryThreadCycleTime(HANDLE thread, uint64_t *cycles) {
    const Worker *worker = kind_of(thread) == A_THREAD ? thread : NULL;
    clockid_t clock = clock_of(thread);
    uint64_t ns = clock == NO_CLOCK ? 0 : clock_ns(clock);
    if (worker && atomic_load(&worker->is_over)) ns = worker->worked_ns;
    return ns && cycles_in(ns, cycles);
}
BOOL QueryProcessCycleTime(HANDLE process, uint64_t *cycles) { (void)process; return cycles_in(clock_ns(CLOCK_PROCESS_CPUTIME_ID), cycles); }
static FILETIME steps_of(struct timeval t) { return steps((uint64_t)t.tv_sec * (SECOND / STEP_NS) + (uint64_t)t.tv_usec * 1000 / STEP_NS); }
BOOL GetProcessTimes(HANDLE process, FILETIME *created, FILETIME *exited, FILETIME *kernel, FILETIME *user) {
    struct rusage used;
    (void)process;
    *created = *exited = steps(0);
    if (getrusage(RUSAGE_SELF, &used)) return 0;
    *kernel = steps_of(used.ru_stime);
    *user = steps_of(used.ru_utime);
    return 1;
}

BOOL WriteFile(HANDLE file, const void *bytes, DWORD length, DWORD *written, OVERLAPPED *place) {
    for (*written = 0; *written < length;) {
        const char *from = (const char *)bytes + *written;
        ssize_t some = place ? pwrite(file_in(file), from, length - *written, (off_t)place->Offset + *written) : write(file_in(file), from, length - *written);
        if (some < 0 && errno == EINTR) continue;
        if (some <= 0) return 0;
        *written += (DWORD)some;
    }
    return 1;
}
BOOL FlushFileBuffers(HANDLE file) { return !fdatasync(file_in(file)); }
BOOL SetFilePointerEx(HANDLE file, LARGE_INTEGER distance, LARGE_INTEGER *place, DWORD from) {
    off_t at = lseek(file_in(file), (off_t)distance.QuadPart, from == FILE_CURRENT ? SEEK_CUR : SEEK_SET);
    if (at < 0) return 0;
    if (place) place->QuadPart = at;
    return 1;
}
BOOL SetEndOfFile(HANDLE file) {
    off_t at = lseek(file_in(file), 0, SEEK_CUR);
    return at >= 0 && !ftruncate(file_in(file), at);
}
DWORD GetFullPathNameW(const uint16_t *path, DWORD room, uint16_t *out, uint16_t **file) { (void)path; (void)room; (void)out; (void)file; return 0; }
DWORD GetLastError(void) { return (DWORD)errno; }
void SetLastError(DWORD code) { errno = (int)code; }

enum { PAGE = 4096, GRAIN = 65536 };
static void *reserve(size_t bytes) {
    size_t whole = bytes + PAGE + GRAIN;
    uint8_t *from = mmap(NULL, whole, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
    if (from == MAP_FAILED) return NULL;
    uint8_t *at = (uint8_t *)(((uintptr_t)from + PAGE + GRAIN - 1) & ~(uintptr_t)(GRAIN - 1)), *head = at - PAGE, *end = at + bytes;
    if (head > from) munmap(from, (size_t)(head - from));
    if (end < from + whole) munmap(end, (size_t)(from + whole - end));
    if (mprotect(head, PAGE, PROT_READ | PROT_WRITE)) { munmap(head, PAGE + bytes); return NULL; }
    *(size_t *)head = bytes;
    return at;
}
void *VirtualAlloc(void *at, size_t bytes, DWORD what, DWORD access) {
    bytes = (bytes + PAGE - 1) & ~(size_t)(PAGE - 1);
    if (what & MEM_RESERVE && !at) at = reserve(bytes);
    if (at && what & MEM_COMMIT && mprotect(at, bytes, access == PAGE_READWRITE ? PROT_READ | PROT_WRITE : PROT_NONE)) return NULL;
    return at;
}
BOOL VirtualFree(void *at, size_t bytes, DWORD what) {
    uint8_t *head = (uint8_t *)at - PAGE;
    (void)bytes;
    return what & MEM_RELEASE && !munmap(head, PAGE + *(size_t *)head);
}
