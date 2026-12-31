#include <stdatomic.h>
#include <stdint.h>
#include <windows.h>
#include "../../../pkg/collector/native/depth.h"

void core_handles_watch(void);
static HANDLE heap;
#if defined(_WIN32) && !defined(__clang__)
WIN_TLS_STORAGE_GLOBAL(core_refused_bytes, 8, ".quad 0")
WIN_TLS_PTR(uint64_t, core_refused_bytes)
#define core_refused_bytes (*win_tls_at_core_refused_bytes())
WIN_TLS_STORAGE_GLOBAL(core_refused_while_running, 4, ".long 0")
WIN_TLS_PTR(uint32_t, core_refused_while_running)
#define core_refused_while_running (*win_tls_at_core_refused_while_running())
_Atomic(uint32_t) core_was_refused;
extern _Atomic(uint32_t) core_stopped;
WIN_TLS_PTR(uint64_t, core_anchor)
#define core_anchor (*win_tls_at_core_anchor())
#else
__declspec(thread) uint64_t core_refused_bytes;
__declspec(thread) uint32_t core_refused_while_running;
_Atomic(uint32_t) core_was_refused;
extern _Atomic(uint32_t) core_stopped;
extern __declspec(thread) uint64_t core_anchor;
#endif
COLLECTOR_INLINE HANDLE ours(void) {
    if (stack_is_short(STACK_FOR_THE_HEAP) && core_anchor) stack_touch(STACK_FOR_THE_HEAP);
    return heap;
}
extern uint32_t core_heap_enters(void);
extern void core_heap_leaves(uint32_t own);
extern void core_side_waits(void);
extern void core_side_waited(void);
extern void core_reading_refused(uint64_t bytes);
static void *take_from(HANDLE from, DWORD how, void *old, size_t size) {
    uint32_t own = core_heap_enters();
    void *block = old ? HeapReAlloc(from, how, old, size) : HeapAlloc(from, how, size);
    core_heap_leaves(own);
    return block;
}
static void give_to(HANDLE to, void *block) {
    uint32_t own = core_heap_enters();
    HeapFree(to, 0, block);
    core_heap_leaves(own);
}
static void empty_shelves(void);
static void *take(DWORD how, void *old, size_t size) {
    HANDLE from = ours();
    void *block = take_from(from, how, old, size);
    if (block) return block;
    empty_shelves();
    return take_from(from, how, old, size);
}
static void give(void *block) { give_to(ours(), block); }
static void *got(void *block, size_t size) {
    if (!block) {
        if (!core_refused_bytes) core_refused_while_running = !atomic_load(&core_stopped);
        core_refused_bytes = size ? size : 1;
        atomic_store(&core_was_refused, 1);
        core_reading_refused(core_refused_bytes);
    }
    return block;
}

enum { SMALLEST_BIT = 12, DOUBLINGS = 14, STEP_BITS = 3, SHELVES = DOUBLINGS << STEP_BITS, SHELVES_AN_HOUR = 8, HOURS_KEPT = 26 };
typedef struct Kept { struct Kept *next; uint64_t given; } Kept;
typedef struct Shelf { COLLECTOR_ALIGN(64) SRWLOCK lock; Kept *first; } Shelf;
static Shelf shelves[SHELVES];
static _Atomic(uint64_t) hours, reused, kept_bytes;
static _Atomic(uint32_t) under_pressure;
static size_t size_on(uint32_t shelf) { return ((size_t)(1u << STEP_BITS) + (shelf & ((1u << STEP_BITS) - 1)) + 1) << (SMALLEST_BIT - STEP_BITS + (shelf >> STEP_BITS)); }
static uint32_t shelf_for(size_t size) {
    unsigned long bit;
    if (size <= (size_t)1 << SMALLEST_BIT || size > size_on(SHELVES - 1)) return SHELVES;
    _BitScanReverse64(&bit, size - 1);
    return (uint32_t)((bit - SMALLEST_BIT) << STEP_BITS) + (uint32_t)((size - 1) >> (bit - STEP_BITS) & ((1u << STEP_BITS) - 1));
}
static void *taken_from(uint32_t shelf) {
    Shelf *from = &shelves[shelf];
    if (!from->first || !TryAcquireSRWLockExclusive(&from->lock)) return NULL;
    Kept *block = from->first;
    if (block) from->first = block->next;
    ReleaseSRWLockExclusive(&from->lock);
    if (!block) return NULL;
    atomic_fetch_add_explicit(&reused, 1, memory_order_relaxed);
    atomic_fetch_sub_explicit(&kept_bytes, size_on(shelf), memory_order_relaxed);
    return block;
}
static int put_on(uint32_t shelf, void *block) {
    Shelf *to = &shelves[shelf];
    if (!TryAcquireSRWLockExclusive(&to->lock)) return 0;
    if (atomic_load_explicit(&under_pressure, memory_order_relaxed)) {
        ReleaseSRWLockExclusive(&to->lock);
        return 0;
    }
    *(Kept *)block = (Kept){to->first, atomic_load_explicit(&hours, memory_order_relaxed)};
    to->first = block;
    atomic_fetch_add_explicit(&kept_bytes, size_on(shelf), memory_order_relaxed);
    ReleaseSRWLockExclusive(&to->lock);
    return 1;
}
void core_heap_hour(void) {
    uint64_t hour = atomic_fetch_add(&hours, 1) + 1;
    for (uint32_t i = 0; i < SHELVES_AN_HOUR; i++) {
        uint32_t shelf = (uint32_t)((hour * SHELVES_AN_HOUR + i) % SHELVES);
        Kept *old = NULL;
        if (!shelves[shelf].first || !TryAcquireSRWLockExclusive(&shelves[shelf].lock)) continue;
        for (Kept **at = &shelves[shelf].first; *at; at = &(*at)->next)
            if ((*at)->given + HOURS_KEPT < hour) { old = *at; *at = NULL; break; }
        ReleaseSRWLockExclusive(&shelves[shelf].lock);
        for (Kept *next; old; old = next) { next = old->next; atomic_fetch_sub(&kept_bytes, size_on(shelf)); give(old); }
    }
}
static void wait_for(SRWLOCK *lock) {
    if (TryAcquireSRWLockExclusive(lock)) return;
    core_side_waits();
    AcquireSRWLockExclusive(lock);
    core_side_waited();
}
static void empty_shelves(void) {
    static SRWLOCK one_at_a_time = SRWLOCK_INIT;
    HANDLE to = ours();
    wait_for(&one_at_a_time);
    for (uint32_t shelf = 0; shelf < SHELVES; shelf++) {
        wait_for(&shelves[shelf].lock);
        Kept *block = shelves[shelf].first;
        shelves[shelf].first = NULL;
        ReleaseSRWLockExclusive(&shelves[shelf].lock);
        for (Kept *next; block; block = next) { next = block->next; atomic_fetch_sub(&kept_bytes, size_on(shelf)); give_to(to, block); }
    }
    ReleaseSRWLockExclusive(&one_at_a_time);
}
void core_heap_pressure(HANDLE low_memory) {
    if (!low_memory) return;
    DWORD state = WaitForSingleObject(low_memory, 0);
    if (state == WAIT_TIMEOUT) atomic_store(&under_pressure, 0);
    if (state == WAIT_OBJECT_0 && !atomic_exchange(&under_pressure, 1)) empty_shelves();
}
typedef struct HeapReport { uint64_t reused, kept_bytes; } HeapReport;
void core_heap_report(HeapReport *out) { *out = (HeapReport){atomic_load(&reused), atomic_load(&kept_bytes)}; }

typedef struct Before { uint64_t shelf; void *start; } Before;
void *allocate_aligned(size_t size, size_t alignment) __asm__("_aligned_malloc");
void *allocate_aligned(size_t size, size_t alignment) {
    if (alignment < sizeof(Before)) alignment = sizeof(Before);
    if (size > SIZE_MAX - alignment - sizeof(void *)) return NULL;
    size_t whole = size + alignment + sizeof(void *);
    uint32_t shelf = shelf_for(whole);
    uint8_t *start = NULL;
    if (shelf < SHELVES) { ours(); whole = size_on(shelf); start = taken_from(shelf); }
    if (!start) start = got(take(0, NULL, whole), size);
    if (!start) return NULL;
    uintptr_t at = ((uintptr_t)start + sizeof(void *) + alignment - 1) & ~(uintptr_t)(alignment - 1);
    ((Before *)at)[-1] = (Before){shelf < SHELVES ? shelf + 1 : 0, start};
    return (void *)at;
}
void release_aligned(void *block) __asm__("_aligned_free");
void release_aligned(void *block) {
    if (!block) return;
    Before before = ((Before *)block)[-1];
    if (before.shelf) ours();
    if (!before.shelf || !put_on((uint32_t)before.shelf - 1, before.start)) give(before.start);
}
void *malloc(size_t size) { return got(take(0, NULL, size), size); }
void *calloc(size_t count, size_t size) { return size && count > SIZE_MAX / size ? NULL : got(take(HEAP_ZERO_MEMORY, NULL, count * size), count * size); }
void *realloc(void *block, size_t size) { return block ? got(take(0, block, size), size) : malloc(size); }
void free(void *block) { if (block) give(block); }

void *(*__imp__aligned_malloc)(size_t, size_t) = allocate_aligned;
void (*__imp__aligned_free)(void *) = release_aligned;
void *(*__imp_malloc)(size_t) = malloc;
void *(*__imp_calloc)(size_t, size_t) = calloc;
void *(*__imp_realloc)(void *, size_t) = realloc;
void (*__imp_free)(void *) = free;

void *core_zeroed(size_t size) { return got(take(HEAP_ZERO_MEMORY, NULL, size), size); }
void core_free(void *block) { if (block) give(block); }

typedef struct Reservation { struct Reservation *next; void *base; } Reservation;
static SRWLOCK guard = SRWLOCK_INIT;
static Reservation *reservations;
static void *reserve_in(void *at, size_t size, DWORD type, DWORD protect) {
    void *base = VirtualAllocEx(GetCurrentProcess(), at, size, type, protect);
    DWORD why = base ? ERROR_SUCCESS : GetLastError();
    if (why != ERROR_NOT_ENOUGH_MEMORY && why != ERROR_COMMITMENT_LIMIT) return base;
    empty_shelves();
    return got(VirtualAllocEx(GetCurrentProcess(), at, size, type, protect), size);
}

void *WINAPI reserve(void *at, size_t size, DWORD type, DWORD protect) __asm__("VirtualAlloc");
void *WINAPI reserve(void *at, size_t size, DWORD type, DWORD protect) {
    Reservation *entry = NULL;
    if (type & MEM_RESERVE && !(entry = got(take(0, NULL, sizeof *entry), sizeof *entry))) { SetLastError(ERROR_NOT_ENOUGH_MEMORY); return NULL; }
    void *base = reserve_in(at, size, type, protect);
    if (!entry) return base;
    if (!base) { DWORD why = GetLastError(); give(entry); SetLastError(why); return NULL; }
    ours();
    uint32_t own = core_heap_enters();
    AcquireSRWLockExclusive(&guard);
    *entry = (Reservation){reservations, base};
    reservations = entry;
    ReleaseSRWLockExclusive(&guard);
    core_heap_leaves(own);
    return base;
}
BOOL WINAPI release(void *base, size_t size, DWORD type) __asm__("VirtualFree");
BOOL WINAPI release(void *base, size_t size, DWORD type) {
    if (type & MEM_RELEASE) {
        Reservation *entry = NULL;
        ours();
        uint32_t own = core_heap_enters();
        AcquireSRWLockExclusive(&guard);
        for (Reservation **at = &reservations; *at; at = &(*at)->next)
            if ((*at)->base == base) { entry = *at; *at = entry->next; break; }
        ReleaseSRWLockExclusive(&guard);
        core_heap_leaves(own);
        if (entry) give(entry);
    }
    return VirtualFreeEx(GetCurrentProcess(), base, size, type);
}

void *(WINAPI *__imp_VirtualAlloc)(void *, size_t, DWORD, DWORD) = reserve;
BOOL (WINAPI *__imp_VirtualFree)(void *, size_t, DWORD) = release;

static BOOL WINAPI raw_main(HANDLE module, DWORD reason, LPVOID process_exit) {
    (void)module;
    if (reason == DLL_PROCESS_ATTACH) { core_handles_watch(); return (heap = HeapCreate(0, 0, 0)) != NULL; }
    if (reason == DLL_PROCESS_DETACH && !process_exit) {
        for (Reservation *at = reservations; at; at = at->next) VirtualFreeEx(GetCurrentProcess(), at->base, 0, MEM_RELEASE);
        HeapDestroy(heap);
    }
    return TRUE;
}
BOOL(WINAPI *const _pRawDllMain)(HANDLE, DWORD, LPVOID) = raw_main;
