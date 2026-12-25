#include "core.h"

static uint8_t *pages;
static PVOID handler;
enum { PAGE = 4096, CPP_COUNT = PAGE, ALL_COUNT = PAGE + 8 };

static const uint8_t code[] = {
    0x48, 0x8b, 0x01,
    0xf0, 0x48, 0xff, 0x05, (ALL_COUNT - 11) & 0xff, (ALL_COUNT - 11) >> 8, 0, 0,
    0x81, 0x38, 0x63, 0x73, 0x6d, 0xe0,
    0x75, 0x08,
    0xf0, 0x48, 0xff, 0x05, (CPP_COUNT - 27) & 0xff, (CPP_COUNT - 27) >> 8, 0, 0,
    0x31, 0xc0, 0xc3,
};

void core_exceptions_watch(void) {
    DWORD before;
    pages = VirtualAllocEx(GetCurrentProcess(), NULL, 2 * PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    if (!pages) return;
    memcpy(pages, code, sizeof code);
    if (!VirtualProtect(pages, PAGE, PAGE_EXECUTE_READ, &before)) return;
    FlushInstructionCache(GetCurrentProcess(), pages, sizeof code);
    handler = AddVectoredExceptionHandler(1, (PVECTORED_EXCEPTION_HANDLER)(void *)pages);
}
void core_exceptions_leave(void) {
    if (handler) RemoveVectoredExceptionHandler(handler);
    handler = NULL;
}
u32 core_exceptions(u64 *cpp, u64 *all) {
    *cpp = pages ? atomic_load((_Atomic(u64) *)(pages + CPP_COUNT)) : 0;
    *all = pages ? atomic_load((_Atomic(u64) *)(pages + ALL_COUNT)) : 0;
    return handler != NULL;
}
