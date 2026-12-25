#include <stdint.h>
#include <windows.h>
#include <heapapi.h>

enum { PAGE = 4096, FRONT = 64, LARGE = 1000 << 10, KEPT = 2 << 20 };
typedef struct Pages { uint8_t *base; size_t bytes; } Pages;

static SRWLOCK lock = SRWLOCK_INIT;
static Pages kept[2];
static volatile LONG64 committed;

static void release(Pages pages) {
    if (pages.base && VirtualFree(pages.base, 0, MEM_RELEASE)) InterlockedAdd64(&committed, -(LONG64)pages.bytes);
}

static Pages reused(size_t bytes) {
    Pages found = {0};
    if (!TryAcquireSRWLockExclusive(&lock)) return found;
    int at = kept[0].bytes >= bytes && (kept[1].bytes < bytes || kept[0].bytes <= kept[1].bytes) ? 0 : 1;
    if (kept[at].bytes >= bytes) {
        found = kept[at];
        kept[at] = (Pages){0};
    }
    ReleaseSRWLockExclusive(&lock);
    return found;
}

static void keep(Pages pages) {
    Pages gone[2] = {pages};
    if (pages.bytes <= KEPT && TryAcquireSRWLockExclusive(&lock)) {
        if (!kept[1].base) {
            kept[1] = kept[0];
            kept[0] = (Pages){0};
        }
        gone[0] = kept[0];
        if (kept[1].bytes + pages.bytes > KEPT) {
            gone[1] = kept[1];
            kept[1] = (Pages){0};
        }
        kept[0] = kept[1];
        kept[1] = pages;
        ReleaseSRWLockExclusive(&lock);
    }
    release(gone[0]);
    release(gone[1]);
}

static void *take_pages(size_t size) {
    size_t bytes = (size + FRONT + PAGE - 1) & ~(size_t)(PAGE - 1);
    Pages pages = reused(bytes);
    if (pages.bytes > bytes) {
        if (VirtualFree(pages.base + bytes, pages.bytes - bytes, MEM_DECOMMIT)) {
            InterlockedAdd64(&committed, -(LONG64)(pages.bytes - bytes));
        } else {
            release(pages);
            pages.base = NULL;
        }
    }
    if (!pages.base) {
        pages.base = VirtualAlloc(NULL, bytes, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
        if (!pages.base) return NULL;
        InterlockedAdd64(&committed, (LONG64)bytes);
    }
    uintptr_t *block = (uintptr_t *)(pages.base + FRONT);
    block[-2] = bytes;
    block[-1] = (uintptr_t)pages.base | 1;
    return block;
}

__attribute__((weak)) void *sys_heap_take(size_t size, size_t align) __asm__("_aligned_malloc");
__attribute__((weak)) void sys_heap_give(void *block) __asm__("_aligned_free");

void *sys_heap_take(size_t size, size_t align) {
    if (align < 16) align = 16;
    if (size > SIZE_MAX / 2 || align > SIZE_MAX / 4) return NULL;
    if (size >= LARGE && align <= FRONT) return take_pages(size);
    uint8_t *raw = HeapAlloc(GetProcessHeap(), 0, size + align);
    if (!raw) return NULL;
    uintptr_t *block = (uintptr_t *)(((uintptr_t)raw + align) & ~(uintptr_t)(align - 1));
    block[-1] = (uintptr_t)raw;
    return block;
}

void sys_heap_give(void *block) {
    if (!block) return;
    uintptr_t from = ((uintptr_t *)block)[-1];
    if (from & 1) keep((Pages){(uint8_t *)(from - 1), ((uintptr_t *)block)[-2]});
    else HeapFree(GetProcessHeap(), 0, (void *)from);
}

// Whoever puts or takes a block meanwhile finds none kept: only the exchange of the two is under the lock.
void sys_heap_return_kept(void) {
    AcquireSRWLockExclusive(&lock);
    Pages gone[2] = {kept[0], kept[1]};
    kept[0] = kept[1] = (Pages){0};
    ReleaseSRWLockExclusive(&lock);
    release(gone[0]);
    release(gone[1]);
    // Windows' heap hands freed pages back less and less often the longer a program makes and frees many blocks by turns: after some
    // forty openings of a large recording it kept all of them, and HeapCompact changed nothing about it. Only this asks for them.
    HEAP_OPTIMIZE_RESOURCES_INFORMATION all = {.Version = HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION};
    HeapSetInformation(GetProcessHeap(), HeapOptimizeResources, &all, sizeof all);
}

typedef struct Summary { DWORD cb; SIZE_T allocated, committed, reserved, most; } Summary;
typedef BOOL(WINAPI *Summarise)(HANDLE, DWORD, Summary *);
uint64_t sys_heap_committed(void) {
    Summarise summarise = (Summarise)(void *)GetProcAddress(GetModuleHandleW(L"kernel32.dll"), "HeapSummary");
    Summary summary = {.cb = sizeof summary};
    return summarise && summarise(GetProcessHeap(), 0, &summary) ? summary.committed + (uint64_t)committed : 0;
}
int32_t sys_heap_segmented(void) { return *(const uint32_t *)((const uint8_t *)GetProcessHeap() + 16) == 0xddeeddee; }
