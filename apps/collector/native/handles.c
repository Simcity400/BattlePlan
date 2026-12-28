#include "core.h"

enum { FILE_HANDLE, SEARCH, NUMBERS = 1 << 16 };
typedef struct Opened { struct Opened *next; HANDLE handle; u32 kind, is_closed; } Opened;
static SRWLOCK lock = SRWLOCK_INIT;
static Opened *opened;
static _Atomic(uint16_t) known[NUMBERS];
static _Atomic(uint16_t) *known_of(HANDLE handle) { return &known[(uint64_t)handle >> 2 & (NUMBERS - 1)]; }

static struct {
    HANDLE(WINAPI *open)(LPCWSTR, DWORD, DWORD, LPSECURITY_ATTRIBUTES, DWORD, DWORD, HANDLE);
    HANDLE(WINAPI *open_again)(HANDLE, DWORD, DWORD, DWORD);
    HANDLE(WINAPI *search)(LPCWSTR, LPWIN32_FIND_DATAW);
    BOOL(WINAPI *close)(HANDLE);
    BOOL(WINAPI *end_search)(HANDLE);
} windows;
void core_handles_watch(void) {
    HMODULE kernel = GetModuleHandleW(L"kernel32.dll");
    windows.open = (void *)GetProcAddress(kernel, "CreateFileW");
    windows.open_again = (void *)GetProcAddress(kernel, "ReOpenFile");
    windows.search = (void *)GetProcAddress(kernel, "FindFirstFileW");
    windows.close = (void *)GetProcAddress(kernel, "CloseHandle");
    windows.end_search = (void *)GetProcAddress(kernel, "FindClose");
}

static HANDLE note(HANDLE handle, u32 kind) {
    DWORD why = GetLastError();
    u64 refused = core_refused_bytes;
    Opened *entry = handle == INVALID_HANDLE_VALUE ? NULL : core_zeroed(sizeof *entry);
    core_refused_bytes = refused;
    if (entry) {
        AcquireSRWLockExclusive(&lock);
        *entry = (Opened){opened, handle, kind, 0};
        opened = entry;
        atomic_fetch_add(known_of(handle), 1);
        ReleaseSRWLockExclusive(&lock);
    }
    SetLastError(why);
    return handle;
}
static int forget(HANDLE handle, u32 kind) {
    Opened *entry = NULL;
    if (!atomic_load(known_of(handle))) return 0;
    AcquireSRWLockExclusive(&lock);
    for (Opened **at = &opened; *at; at = &(*at)->next)
        if ((*at)->handle == handle && (*at)->kind == kind) { entry = *at; *at = entry->next; break; }
    if (entry) atomic_fetch_sub(known_of(handle), 1);
    ReleaseSRWLockExclusive(&lock);
    int was_closed = entry && entry->is_closed;
    core_free(entry);
    return was_closed;
}

HANDLE WINAPI noted_open(LPCWSTR path, DWORD access, DWORD share, LPSECURITY_ATTRIBUTES security, DWORD how, DWORD flags, HANDLE like) __asm__("CreateFileW");
HANDLE WINAPI noted_open(LPCWSTR path, DWORD access, DWORD share, LPSECURITY_ATTRIBUTES security, DWORD how, DWORD flags, HANDLE like) {
    return note(windows.open(path, access, share, security, how, flags, like), FILE_HANDLE);
}
HANDLE WINAPI noted_open_again(HANDLE file, DWORD access, DWORD share, DWORD flags) __asm__("ReOpenFile");
HANDLE WINAPI noted_open_again(HANDLE file, DWORD access, DWORD share, DWORD flags) {
    return note(windows.open_again(file, access, share, flags), FILE_HANDLE);
}
HANDLE WINAPI noted_search(LPCWSTR path, LPWIN32_FIND_DATAW found) __asm__("FindFirstFileW");
HANDLE WINAPI noted_search(LPCWSTR path, LPWIN32_FIND_DATAW found) {
    return note(windows.search(path, found), SEARCH);
}
BOOL WINAPI noted_close(HANDLE handle) __asm__("CloseHandle");
BOOL WINAPI noted_close(HANDLE handle) { return forget(handle, FILE_HANDLE) || windows.close(handle); }
void core_let_go(HANDLE handle) { windows.close(handle); }
BOOL WINAPI noted_end_search(HANDLE handle) __asm__("FindClose");
BOOL WINAPI noted_end_search(HANDLE handle) { return forget(handle, SEARCH) || windows.end_search(handle); }

HANDLE(WINAPI *__imp_CreateFileW)(LPCWSTR, DWORD, DWORD, LPSECURITY_ATTRIBUTES, DWORD, DWORD, HANDLE) = noted_open;
HANDLE(WINAPI *__imp_ReOpenFile)(HANDLE, DWORD, DWORD, DWORD) = noted_open_again;
HANDLE(WINAPI *__imp_FindFirstFileW)(LPCWSTR, LPWIN32_FIND_DATAW) = noted_search;
BOOL(WINAPI *__imp_CloseHandle)(HANDLE) = noted_close;
BOOL(WINAPI *__imp_FindClose)(HANDLE) = noted_end_search;

u32 core_handles_close(void) {
    u32 count = 0;
    AcquireSRWLockExclusive(&lock);
    for (Opened *at = opened; at; at = at->next) {
        if (at->is_closed || (at->kind == FILE_HANDLE && core_is_held(at->handle))) continue;
        if (at->kind == SEARCH) windows.end_search(at->handle); else windows.close(at->handle);
        at->is_closed = 1;
        count++;
    }
    ReleaseSRWLockExclusive(&lock);
    return count;
}
