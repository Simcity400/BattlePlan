#include "ledger.h"
#include <stdio.h>
#ifndef _WIN32
#include <errno.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>
#endif

enum { WAITING = 64, STEP = 1 << 20 };
static SRWLOCK lock = SRWLOCK_INIT;
static CONDITION_VARIABLE arrived = CONDITION_VARIABLE_INIT;
static HANDLE thread;
static u64 waiting[WAITING];
static _Atomic(u32) is_over, refused;
static u32 count, done, put_off;
static u64 begun, longest, under_way;

#ifdef _WIN32
static u64 once_more(u64 file) {
    HANDLE own = ReOpenFile((HANDLE)file, GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, 0);
    return own == INVALID_HANDLE_VALUE ? 0 : (u64)own;
}
static void let_go(u64 file) { CloseHandle((HANDLE)file); }
static u32 bring_here(u64 file) { return FlushFileBuffers((HANDLE)file) != 0; }
static u32 bring(u64 file) {
    LARGE_INTEGER length = {0};
    HANDLE section = GetFileSizeEx((HANDLE)file, &length) && length.QuadPart ? CreateFileMappingW((HANDLE)file, NULL, PAGE_READONLY, 0, 0, NULL) : NULL;
    const uint8_t *view = section ? MapViewOfFile(section, FILE_MAP_READ, 0, 0, (SIZE_T)length.QuadPart) : NULL;
    u32 fails = 0;
    for (i64 at = 0; view && at < length.QuadPart && !atomic_load(&is_over); at += STEP) {
        i64 rest = length.QuadPart - at;
        if (FlushViewOfFile(view + at, (SIZE_T)(rest < STEP ? rest : STEP))) continue;
        fails = GetLastError() != ERROR_LOCK_VIOLATION;
        break;
    }
    if (view) UnmapViewOfFile(view);
    if (section) CloseHandle(section);
    return !fails && (atomic_load(&is_over) || FlushFileBuffers((HANDLE)file));
}
#else
static u64 once_more(u64 file) {
    int own = fcntl((int)file, F_DUPFD_CLOEXEC, 3);
    return own < 0 ? 0 : (u64)own;
}
static void let_go(u64 file) { close((int)file); }
static u32 bring_here(u64 file) { return !fdatasync((int)file); }
static u32 bring(u64 file) {
    struct stat state;
    i64 length = fstat((int)file, &state) ? 0 : state.st_size;
    u32 fails = 0;
    for (i64 at = 0; at < length && !atomic_load(&is_over); at += STEP) {
        if (!sync_file_range((int)file, at, STEP, SYNC_FILE_RANGE_WAIT_BEFORE | SYNC_FILE_RANGE_WRITE | SYNC_FILE_RANGE_WAIT_AFTER)) continue;
        fails = errno != EINVAL && errno != ENOSYS && errno != EOPNOTSUPP && errno != ESPIPE;
        break;
    }
    return !fails && (atomic_load(&is_over) || !fdatasync((int)file));
}
#endif

static DWORD WINAPI run_flushes(void *unused) {
    (void)unused;
    for (;;) {
        AcquireSRWLockExclusive(&lock);
        while (!count && !atomic_load(&is_over)) SleepConditionVariableSRW(&arrived, &lock, INFINITE, 0);
        u64 file = atomic_load(&is_over) ? 0 : waiting[0];
        if (file) {
            memmove(waiting, waiting + 1, --count * sizeof *waiting);
            begun = GetTickCount64();
        }
        ReleaseSRWLockExclusive(&lock);
        if (!file) return 0;
        if (!bring(file)) atomic_store(&refused, 1);
        let_go(file);
        AcquireSRWLockExclusive(&lock);
        u64 took = GetTickCount64() - begun;
        if (took > longest) longest = took;
        begun = 0;
        done++;
        ReleaseSRWLockExclusive(&lock);
    }
}
u32 core_flush_later(u64 file) {
    if (atomic_load(&is_over)) return 1;
    if (!thread) thread = core_thread(run_flushes);
    u64 own = thread ? once_more(file) : 0;
    if (!own) {
        if (!bring_here(file)) atomic_store(&refused, 1);
        return 1;
    }
    AcquireSRWLockExclusive(&lock);
    u32 is_taken = count < WAITING && !atomic_load(&is_over);
    if (is_taken) waiting[count++] = own;
    else put_off++;
    ReleaseSRWLockExclusive(&lock);
    if (is_taken) WakeConditionVariable(&arrived);
    else let_go(own);
    return is_taken;
}
u32 core_flushes_refused(void) { return atomic_exchange(&refused, 0); }

void core_flushes_stop(void) {
    AcquireSRWLockExclusive(&lock);
    under_way = begun ? GetTickCount64() - begun : 0;
    atomic_store(&is_over, 1);
    ReleaseSRWLockExclusive(&lock);
    WakeConditionVariable(&arrived);
}
int core_flushes_end(void) {
    char text[160];
    u64 since = GetTickCount64();
    if (!thread) return 1;
    int ends = WaitForSingleObject(thread, core_patience()) == WAIT_OBJECT_0;
    CloseHandle(thread);
    thread = NULL;
    AcquireSRWLockExclusive(&lock);
    snprintf(text, sizeof text, "count=%u longest_ms=%llu under_way_ms=%llu waited_ms=%llu put_off=%u left=%u", done, (unsigned long long)longest, (unsigned long long)under_way, (unsigned long long)(GetTickCount64() - since), put_off, count);
    if (ends) while (count) let_go(waiting[--count]);
    ReleaseSRWLockExclusive(&lock);
    core_step("flushes", text, -1);
    return ends;
}
void core_flushes_anew(void) {
    count = done = put_off = 0;
    begun = longest = under_way = 0;
    atomic_store(&refused, 0);
    atomic_store(&is_over, 0);
}
