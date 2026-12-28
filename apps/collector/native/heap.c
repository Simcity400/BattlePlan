#include <stdatomic.h>
#include <stdint.h>
#include <windows.h>
#include "../../../pkg/collector/native/depth.h"

void core_handles_watch(void);
static HANDLE heap;
__declspec(thread) uint64_t core_refused_bytes;
__declspec(thread) uint32_t core_refused_while_running;
_Atomic(uint32_t) core_was_refused;
extern _Atomic(uint32_t) core_stopped;
extern __declspec(thread) uint64_t core_anchor;
static __forceinline HANDLE ours(void) {
    if (stack_is_short(STACK_FOR_THE_HEAP) && core_anchor) stack_touch(STACK_FOR_THE_HEAP);
    return heap;
}
static void *got(void *block, size_t size) {
    if (!block) {
        if (!core_refused_bytes) core_refused_while_running = !atomic_load(&core_stopped);
        core_refused_bytes = size ? size : 1;
        atomic_store(&core_was_refused, 1);
    }
    return block;
}

void *_aligned_malloc(size_t size, size_t alignment) {
    if (alignment < 16) alignment = 16;
    if (size > SIZE_MAX - alignment - sizeof(void *)) return NULL;
    uint8_t *start = got(HeapAlloc(ours(), 0, size + alignment + sizeof(void *)), size);
    if (!start) return NULL;
    uintptr_t at = ((uintptr_t)start + sizeof(void *) + alignment - 1) & ~(uintptr_t)(alignment - 1);
    ((void **)at)[-1] = start;
    return (void *)at;
}
void _aligned_free(void *block) { if (block) HeapFree(ours(), 0, ((void **)block)[-1]); }
void *malloc(size_t size) { return got(HeapAlloc(ours(), 0, size), size); }
void *calloc(size_t count, size_t size) { return size && count > SIZE_MAX / size ? NULL : got(HeapAlloc(ours(), HEAP_ZERO_MEMORY, count * size), count * size); }
void *realloc(void *block, size_t size) { return block ? got(HeapReAlloc(ours(), 0, block, size), size) : malloc(size); }
void free(void *block) { if (block) HeapFree(ours(), 0, block); }

void *(*__imp_malloc)(size_t) = malloc;
void *(*__imp_calloc)(size_t, size_t) = calloc;
void *(*__imp_realloc)(void *, size_t) = realloc;
void (*__imp_free)(void *) = free;

void *core_zeroed(size_t size) { return got(HeapAlloc(ours(), HEAP_ZERO_MEMORY, size), size); }
void core_free(void *block) { if (block) HeapFree(ours(), 0, block); }

typedef struct Reservation { struct Reservation *next; void *base; } Reservation;
static SRWLOCK guard = SRWLOCK_INIT;
static Reservation *reservations;

void *WINAPI reserve(void *at, size_t size, DWORD type, DWORD protect) __asm__("VirtualAlloc");
void *WINAPI reserve(void *at, size_t size, DWORD type, DWORD protect) {
    Reservation *entry = NULL;
    if (type & MEM_RESERVE && !(entry = HeapAlloc(ours(), 0, sizeof *entry))) { SetLastError(ERROR_NOT_ENOUGH_MEMORY); return NULL; }
    void *base = got(VirtualAllocEx(GetCurrentProcess(), at, size, type, protect), size);
    if (!entry) return base;
    if (!base) { DWORD why = GetLastError(); HeapFree(ours(), 0, entry); SetLastError(why); return NULL; }
    ours();
    AcquireSRWLockExclusive(&guard);
    *entry = (Reservation){reservations, base};
    reservations = entry;
    ReleaseSRWLockExclusive(&guard);
    return base;
}
BOOL WINAPI release(void *base, size_t size, DWORD type) __asm__("VirtualFree");
BOOL WINAPI release(void *base, size_t size, DWORD type) {
    if (type & MEM_RELEASE) {
        ours();
        AcquireSRWLockExclusive(&guard);
        for (Reservation **at = &reservations; *at; at = &(*at)->next)
            if ((*at)->base == base) { Reservation *entry = *at; *at = entry->next; HeapFree(ours(), 0, entry); break; }
        ReleaseSRWLockExclusive(&guard);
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
