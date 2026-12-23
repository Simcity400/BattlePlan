#include <stdint.h>
#include <string.h>
#include <windows.h>

#define ALONE static __declspec(noinline)

static void guard_again(uint64_t at) {
    MEMORY_BASIC_INFORMATION page;
    if (VirtualQuery((const void *)(uintptr_t)at, &page, sizeof page) && page.State == MEM_COMMIT && !(page.Protect & PAGE_GUARD)) {
        DWORD before;
        VirtualProtect((void *)(uintptr_t)at, 1, page.Protect | PAGE_GUARD, &before);
    }
}

static int refused(const EXCEPTION_RECORD *fault, uint64_t from, const void *to, uint64_t length) {
    DWORD code = fault->ExceptionCode;
    if (code != EXCEPTION_ACCESS_VIOLATION && code != STATUS_GUARD_PAGE_VIOLATION && code != EXCEPTION_IN_PAGE_ERROR) return EXCEPTION_CONTINUE_SEARCH;
    if (fault->NumberParameters < 2) return EXCEPTION_CONTINUE_SEARCH;
    uint64_t at = fault->ExceptionInformation[1];
    if (at != UINT64_MAX && at - from >= length && at - (uint64_t)(uintptr_t)to >= length) return EXCEPTION_CONTINUE_SEARCH;
    if (code == STATUS_GUARD_PAGE_VIOLATION) guard_again(at);
    return EXCEPTION_EXECUTE_HANDLER;
}

#define WORD(bits) \
    ALONE void load##bits(uint64_t *to, uint64_t from) { *to = *(const volatile uint##bits##_t *)(uintptr_t)from; } \
    int32_t sys_read_##bits(uint64_t from, uint64_t *to) { \
        __try { load##bits(to, from); return 1; } \
        __except (refused(GetExceptionInformation()->ExceptionRecord, from, to, bits / 8)) { return 0; } \
    }
WORD(8)
WORD(16)
WORD(32)
WORD(64)

ALONE void copy(uint8_t *to, uint64_t from, size_t length) { memcpy(to, (const void *)(uintptr_t)from, length); }
int32_t sys_read_bytes(uint64_t from, uint8_t *to, size_t length) {
    __try { copy(to, from, length); return 1; }
    __except (refused(GetExceptionInformation()->ExceptionRecord, from, to, length)) { return 0; }
}

uint64_t sys_test_page(uint32_t kind) {
    uint8_t *page = VirtualAlloc(NULL, 8192, MEM_RESERVE, PAGE_NOACCESS);
    if (!page || kind == 0) return (uint64_t)(uintptr_t)page;
    if (!VirtualAlloc(page, 4096, MEM_COMMIT, PAGE_READWRITE)) return 0;
    memset(page, 1, 4096);
    DWORD before;
    if (kind == 2 && !VirtualProtect(page, 4096, PAGE_READWRITE | PAGE_GUARD, &before)) return 0;
    return (uint64_t)(uintptr_t)page;
}
