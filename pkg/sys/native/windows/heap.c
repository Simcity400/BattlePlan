#include <stdint.h>
#include <windows.h>
#include <heapapi.h>

enum { PAGE = 4096, FRONT = 64, LARGE = 1000 << 10, KEPT = 2 << 20, STEP = 64 << 10 };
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

typedef struct Placed { size_t file, rest, is_mapped; uint8_t *base; HANDLE section, nameless; uintptr_t tag; } Placed;
typedef void *(WINAPI *Allocate)(HANDLE, void *, SIZE_T, ULONG, ULONG, MEM_EXTENDED_PARAMETER *, ULONG);
typedef void *(WINAPI *MapView)(HANDLE, HANDLE, void *, ULONG64, SIZE_T, ULONG, ULONG, MEM_EXTENDED_PARAMETER *, ULONG);
static volatile LONG awaiting;
static __declspec(thread) size_t awaited;
static __declspec(thread) uint8_t *placed;

static void *from_system(const char *name) {
    HMODULE base = GetModuleHandleW(L"kernelbase.dll");
    return base ? (void *)GetProcAddress(base, name) : NULL;
}

static size_t whole_pages(size_t bytes) { return (bytes + PAGE - 1) & ~(size_t)(PAGE - 1); }

static int fill_place(Allocate allocate, uint8_t *at, size_t bytes) {
    return allocate(NULL, at, bytes, MEM_RESERVE | MEM_COMMIT | MEM_REPLACE_PLACEHOLDER, PAGE_READWRITE, NULL, 0) != NULL;
}

static void *take_placed(size_t size, size_t wanted) {
    size_t file = whole_pages(wanted - FRONT), rest = whole_pages(size - FRONT) - file;
    Allocate allocate = (Allocate)from_system("VirtualAlloc2");
    if (!allocate) return NULL;
    uint8_t *base = allocate(NULL, NULL, STEP + file + rest, MEM_RESERVE | MEM_RESERVE_PLACEHOLDER, PAGE_NOACCESS, NULL, 0);
    if (!base) return NULL;
    uint8_t *view = base + STEP;
    int fits = VirtualFree(base, STEP, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) && (!rest || VirtualFree(view, file, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER));
    if (!fits || !allocate(NULL, base, STEP, MEM_RESERVE | MEM_REPLACE_PLACEHOLDER, PAGE_READWRITE, NULL, 0) || !VirtualAlloc(view - PAGE, PAGE, MEM_COMMIT, PAGE_READWRITE)
        || !fill_place(allocate, view, file) || (rest && !fill_place(allocate, view + file, rest))) {
        VirtualFree(base, 0, MEM_RELEASE);
        VirtualFree(view, 0, MEM_RELEASE);
        if (rest) VirtualFree(view + file, 0, MEM_RELEASE);
        return NULL;
    }
    InterlockedAdd64(&committed, (LONG64)(PAGE + file + rest));
    placed = view - FRONT;
    ((Placed *)placed)[-1] = (Placed){.file = file, .rest = rest, .base = base, .tag = 3};
    return placed;
}

static void give_placed(uint8_t *block) {
    Placed own = ((Placed *)block)[-1];
    uint8_t *view = block + FRONT;
    if (own.is_mapped) {
        UnmapViewOfFile(view);
        CloseHandle(own.section);
        if (own.nameless) CloseHandle(own.nameless);
    } else VirtualFree(view, 0, MEM_RELEASE);
    if (own.rest) VirtualFree(view + own.file, 0, MEM_RELEASE);
    VirtualFree(own.base, 0, MEM_RELEASE);
    InterlockedAdd64(&committed, -(LONG64)(PAGE + (own.is_mapped ? 0 : own.file + own.rest)));
}

void sys_heap_await(size_t bytes) {
    InterlockedIncrement(&awaiting);
    awaited = bytes;
    placed = NULL;
}

static int32_t show(HANDLE section, uint8_t *block, size_t length) {
    Placed *held = (Placed *)block - 1;
    uint8_t *view = block + FRONT;
    MapView map = (MapView)from_system("MapViewOfFile3");
    Allocate allocate = (Allocate)from_system("VirtualAlloc2");
    if (map && VirtualFree(view, held->file, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER)) {
        if (map(section, GetCurrentProcess(), view, 0, length - FRONT, MEM_REPLACE_PLACEHOLDER, PAGE_READONLY, NULL, 0)) {
            held->is_mapped = 1;
            held->section = section;
            if (held->rest) VirtualFree(view + held->file, held->rest, MEM_DECOMMIT);
            InterlockedAdd64(&committed, -(LONG64)(held->file + held->rest));
            return 1;
        }
        if (!fill_place(allocate, view, held->file)) __fastfail(FAST_FAIL_FATAL_APP_EXIT);
    }
    CloseHandle(section);
    return 0;
}

static int takes_placed(const uint8_t *block) {
    uint8_t *own = placed;
    InterlockedDecrement(&awaiting);
    awaited = 0;
    placed = NULL;
    return own && own == block;
}

int32_t sys_heap_map(uint64_t file, uint8_t *block, size_t length) {
    LARGE_INTEGER now;
    if (!takes_placed(block) || !GetFileSizeEx((HANDLE)(uintptr_t)file, &now) || (size_t)now.QuadPart != length - FRONT) return 0;
    HANDLE section = CreateFileMappingW((HANDLE)(uintptr_t)file, NULL, PAGE_READONLY, 0, 0, NULL);
    return section ? show(section, block, length) : 0;
}

int32_t sys_heap_map_nameless(uint64_t file, uint8_t *block, size_t length) {
    if (!sys_heap_map(file, block, length)) return 0;
    ((Placed *)block)[-1].nameless = (HANDLE)(uintptr_t)file;
    return 1;
}

int32_t sys_heap_is_mapped(const uint8_t *block, size_t length) {
    MEMORY_BASIC_INFORMATION own;
    return length > FRONT && ((uintptr_t)(block + FRONT) & (STEP - 1)) == 0 && VirtualQuery(block + FRONT, &own, sizeof own) && own.Type == MEM_MAPPED && own.AllocationBase == block + FRONT;
}

int32_t sys_heap_map_again(const uint8_t *from, size_t length, uint8_t *block, size_t room) {
    HANDLE section, process = GetCurrentProcess();
    if (!takes_placed(block) || room != length || !sys_heap_is_mapped(from, length)) return 0;
    Placed own = ((const Placed *)from)[-1];
    HANDLE nameless = NULL;
    if (own.nameless && !DuplicateHandle(process, own.nameless, process, &nameless, 0, FALSE, DUPLICATE_SAME_ACCESS)) return 0;
    if (DuplicateHandle(process, own.section, process, &section, 0, FALSE, DUPLICATE_SAME_ACCESS) && show(section, block, length)) {
        ((Placed *)block)[-1].nameless = nameless;
        return 1;
    }
    if (nameless) CloseHandle(nameless);
    return 0;
}

__attribute__((weak)) void *sys_heap_take(size_t size, size_t align) __asm__("_aligned_malloc");
__attribute__((weak)) void sys_heap_give(void *block) __asm__("_aligned_free");

void *sys_heap_take(size_t size, size_t align) {
    if (align < 16) align = 16;
    if (size > SIZE_MAX / 2 || align > SIZE_MAX / 4) return NULL;
    if (awaiting && awaited && size >= awaited && size <= awaited * 2 && align <= FRONT) {
        size_t wanted = awaited;
        awaited = 0;
        void *block = take_placed(size, wanted);
        if (block) return block;
    }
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
    if (from == 3) give_placed(block);
    else if (from & 1) keep((Pages){(uint8_t *)(from - 1), ((uintptr_t *)block)[-2]});
    else HeapFree(GetProcessHeap(), 0, (void *)from);
}

void sys_heap_return_kept(void) {
    AcquireSRWLockExclusive(&lock);
    Pages gone[2] = {kept[0], kept[1]};
    kept[0] = kept[1] = (Pages){0};
    ReleaseSRWLockExclusive(&lock);
    release(gone[0]);
    release(gone[1]);
    HEAP_OPTIMIZE_RESOURCES_INFORMATION all = {.Version = HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION};
    HeapSetInformation(GetProcessHeap(), HeapOptimizeResources, &all, sizeof all);
    HeapCompact(GetProcessHeap(), 0);
}

typedef struct Summary { DWORD cb; SIZE_T allocated, committed, reserved, most; } Summary;
typedef BOOL(WINAPI *Summarise)(HANDLE, DWORD, Summary *);
uint64_t sys_heap_committed(void) {
    Summarise summarise = (Summarise)(void *)GetProcAddress(GetModuleHandleW(L"kernel32.dll"), "HeapSummary");
    Summary summary = {.cb = sizeof summary};
    return summarise && summarise(GetProcessHeap(), 0, &summary) ? summary.committed + (uint64_t)committed : 0;
}
int32_t sys_heap_segmented(void) { return *(const uint32_t *)((const uint8_t *)GetProcessHeap() + 16) == 0xddeeddee; }
