// The DLL's heap (apps/collector/native/heap.c) on a Windows that has only so much memory left.
#include <windows.h>
#include <stdatomic.h>
#include <stdint.h>

static _Atomic(uint64_t) live, most = UINT64_MAX;
static _Atomic(uint32_t) takes_ms;
void refuses_beyond(uint64_t room, uint32_t ms) { atomic_store(&takes_ms, ms); atomic_store(&most, room == UINT64_MAX ? room : atomic_load(&live) + room); }
static int has_room(uint64_t size) { return atomic_load(&live) + size <= atomic_load(&most); }
static void *limited_alloc(HANDLE heap, DWORD how, size_t size) {
    void *block = has_room(size) ? HeapAlloc(heap, how, size) : NULL;
    if (block) atomic_fetch_add(&live, HeapSize(heap, 0, block));
    return block;
}
static void *limited_again(HANDLE heap, DWORD how, void *old, size_t size) {
    uint64_t before = HeapSize(heap, 0, old);
    void *block = size <= before || has_room(size - before) ? HeapReAlloc(heap, how, old, size) : NULL;
    if (block) atomic_fetch_add(&live, HeapSize(heap, 0, block) - before);
    return block;
}
static BOOL limited_free(HANDLE heap, DWORD how, void *block) {
    if (atomic_load(&takes_ms)) Sleep(atomic_load(&takes_ms));
    atomic_fetch_sub(&live, HeapSize(heap, 0, block));
    return HeapFree(heap, how, block);
}
static void *limited_pages(HANDLE process, void *at, size_t size, DWORD type, DWORD protect) {
    if (!(type & MEM_COMMIT) || has_room(size)) return VirtualAllocEx(process, at, size, type, protect);
    SetLastError(ERROR_COMMITMENT_LIMIT);
    return NULL;
}
#define HeapAlloc limited_alloc
#define HeapReAlloc limited_again
#define HeapFree limited_free
#define VirtualAllocEx limited_pages
static void after_release(PSRWLOCK lock);
#define ReleaseSRWLockExclusive after_release
#include "../../../apps/collector/native/heap.c"
#undef ReleaseSRWLockExclusive

// Take the same block at the earliest instant another thread can acquire it.
static int take_immediately;
static void *received;
static uint64_t reported;
static void after_release(PSRWLOCK lock) {
    ReleaseSRWLockExclusive(lock);
    if (take_immediately && lock == &shelves[0].lock) {
        take_immediately = 0;
        received = taken_from(0);
        HeapReport report;
        core_heap_report(&report);
        reported = report.kept_bytes;
    }
}
int counts_at_release(void) {
    Kept block;
    uint64_t before = atomic_load(&kept_bytes);
    take_immediately = 1;
    return put_on(0, &block) && received == &block && reported == before && atomic_load(&kept_bytes) == before;
}
