#include <stdint.h>
#include <string.h>
#include <windows.h>
#include <heapapi.h>

enum { PAGE = 4096, SMALL = 8192, FRONT = 64, SLOTS = 64, KEPT = 2 << 20 };
typedef struct Pages { uint8_t *base; size_t bytes; } Pages;

static SRWLOCK lock = SRWLOCK_INIT;
static Pages kept[SLOTS];
static size_t count, kept_bytes;
static volatile LONG64 committed;

static void release(Pages pages) {
    if (VirtualFree(pages.base, 0, MEM_RELEASE)) InterlockedAdd64(&committed, -(LONG64)pages.bytes);
}

static Pages reused(size_t bytes) {
    Pages found = {0};
    if (!TryAcquireSRWLockExclusive(&lock)) return found;
    size_t best = count;
    for (size_t at = 0; at < count; at++)
        if (kept[at].bytes >= bytes && kept[at].bytes / 2 <= bytes && (best == count || kept[at].bytes < kept[best].bytes)) best = at;
    if (best < count) {
        found = kept[best];
        kept_bytes -= found.bytes;
        count--;
        memmove(kept + best, kept + best + 1, (count - best) * sizeof *kept);
    }
    ReleaseSRWLockExclusive(&lock);
    return found;
}

static void keep(Pages pages) {
    Pages oldest[SLOTS];
    size_t leaving = 0;
    if (pages.bytes > KEPT || !TryAcquireSRWLockExclusive(&lock)) {
        release(pages);
        return;
    }
    while (count - leaving == SLOTS || kept_bytes + pages.bytes > KEPT) {
        oldest[leaving] = kept[leaving];
        kept_bytes -= kept[leaving++].bytes;
    }
    count -= leaving;
    memmove(kept, kept + leaving, count * sizeof *kept);
    kept[count++] = pages;
    kept_bytes += pages.bytes;
    ReleaseSRWLockExclusive(&lock);
    while (leaving) release(oldest[--leaving]);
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

void *sys_heap_take(size_t size, size_t align) __asm__("_aligned_malloc");
void sys_heap_give(void *block) __asm__("_aligned_free");

void *sys_heap_take(size_t size, size_t align) {
    if (align < 16) align = 16;
    if (size > SIZE_MAX / 2 || align > SIZE_MAX / 4) return NULL;
    if (size > SMALL && align <= FRONT) return take_pages(size);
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

typedef struct Summary { DWORD cb; SIZE_T allocated, committed, reserved, most; } Summary;
typedef BOOL(WINAPI *Summarise)(HANDLE, DWORD, Summary *);
uint64_t sys_heap_committed(void) {
    Summarise summarise = (Summarise)(void *)GetProcAddress(GetModuleHandleW(L"kernel32.dll"), "HeapSummary");
    Summary summary = {.cb = sizeof summary};
    return summarise && summarise(GetProcessHeap(), 0, &summary) ? summary.committed + (uint64_t)committed : 0;
}
int32_t sys_heap_segmented(void) { return *(const uint32_t *)((const uint8_t *)GetProcessHeap() + 16) == 0xddeeddee; }
