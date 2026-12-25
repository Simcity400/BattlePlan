#include <stdint.h>
#include <windows.h>

static HANDLE heap;
__declspec(thread) uint64_t core_refused_bytes;
static void *got(void *block, size_t size) {
    if (!block) core_refused_bytes = size ? size : 1;
    return block;
}

void *_aligned_malloc(size_t size, size_t alignment) {
    if (alignment < 16) alignment = 16;
    if (size > SIZE_MAX - alignment - sizeof(void *)) return NULL;
    uint8_t *start = got(HeapAlloc(heap, 0, size + alignment + sizeof(void *)), size);
    if (!start) return NULL;
    uintptr_t at = ((uintptr_t)start + sizeof(void *) + alignment - 1) & ~(uintptr_t)(alignment - 1);
    ((void **)at)[-1] = start;
    return (void *)at;
}
void _aligned_free(void *block) { if (block) HeapFree(heap, 0, ((void **)block)[-1]); }
void *malloc(size_t size) { return got(HeapAlloc(heap, 0, size), size); }
void *calloc(size_t count, size_t size) { return size && count > SIZE_MAX / size ? NULL : got(HeapAlloc(heap, HEAP_ZERO_MEMORY, count * size), count * size); }
void *realloc(void *block, size_t size) { return block ? got(HeapReAlloc(heap, 0, block, size), size) : malloc(size); }
void free(void *block) { if (block) HeapFree(heap, 0, block); }

void *(*__imp_malloc)(size_t) = malloc;
void *(*__imp_calloc)(size_t, size_t) = calloc;
void *(*__imp_realloc)(void *, size_t) = realloc;
void (*__imp_free)(void *) = free;

void *core_zeroed(size_t size) { return got(HeapAlloc(heap, HEAP_ZERO_MEMORY, size), size); }
void core_free(void *block) { if (block) HeapFree(heap, 0, block); }

typedef struct Reservation { struct Reservation *next; void *base; } Reservation;
static SRWLOCK guard = SRWLOCK_INIT;
static Reservation *reservations;

void *WINAPI reserve(void *at, size_t size, DWORD type, DWORD protect) __asm__("VirtualAlloc");
void *WINAPI reserve(void *at, size_t size, DWORD type, DWORD protect) {
    Reservation *entry = NULL;
    if (type & MEM_RESERVE && !(entry = HeapAlloc(heap, 0, sizeof *entry))) { SetLastError(ERROR_NOT_ENOUGH_MEMORY); return NULL; }
    void *base = got(VirtualAllocEx(GetCurrentProcess(), at, size, type, protect), size);
    if (!entry) return base;
    if (!base) { DWORD why = GetLastError(); HeapFree(heap, 0, entry); SetLastError(why); return NULL; }
    AcquireSRWLockExclusive(&guard);
    *entry = (Reservation){reservations, base};
    reservations = entry;
    ReleaseSRWLockExclusive(&guard);
    return base;
}
BOOL WINAPI release(void *base, size_t size, DWORD type) __asm__("VirtualFree");
BOOL WINAPI release(void *base, size_t size, DWORD type) {
    if (type & MEM_RELEASE) {
        AcquireSRWLockExclusive(&guard);
        for (Reservation **at = &reservations; *at; at = &(*at)->next)
            if ((*at)->base == base) { Reservation *entry = *at; *at = entry->next; HeapFree(heap, 0, entry); break; }
        ReleaseSRWLockExclusive(&guard);
    }
    return VirtualFreeEx(GetCurrentProcess(), base, size, type);
}

void *(WINAPI *__imp_VirtualAlloc)(void *, size_t, DWORD, DWORD) = reserve;
BOOL (WINAPI *__imp_VirtualFree)(void *, size_t, DWORD) = release;

static BOOL WINAPI raw_main(HANDLE module, DWORD reason, LPVOID process_exit) {
    (void)module;
    if (reason == DLL_PROCESS_ATTACH) return (heap = HeapCreate(0, 0, 0)) != NULL;
    if (reason == DLL_PROCESS_DETACH && !process_exit) {
        for (Reservation *at = reservations; at; at = at->next) VirtualFreeEx(GetCurrentProcess(), at->base, 0, MEM_RELEASE);
        HeapDestroy(heap);
    }
    return TRUE;
}
BOOL(WINAPI *const _pRawDllMain)(HANDLE, DWORD, LPVOID) = raw_main;
