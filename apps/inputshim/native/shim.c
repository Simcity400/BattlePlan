#include <limits.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <windows.h>

enum { MAGIC = 0x4d485348, VERSION = 1, HOOKS = 7, ALL = (1 << HOOKS) - 1, BYTES = 4096 };
enum { CURSOR, ASYNC_KEY, KEY, KEYBOARD, FOREGROUND, ACTIVE, FOCUS };
enum { MOVES = 1, FOCUSED = 2, LEFT_DOWN = 4 };

typedef struct Control {
    _Atomic(uint32_t) magic, version, mask, flags;
    _Atomic(int32_t) x, y;
    _Atomic(uint64_t) window;
    _Atomic(uint32_t) calls[HOOKS], reserved, last_async, last_state, error, installed, process;
} Control;
_Static_assert(offsetof(Control, flags) == 12 && offsetof(Control, window) == 24 && offsetof(Control, calls) == 32, "the table at the head of inputshim-inject");
_Static_assert(offsetof(Control, last_async) == 64 && offsetof(Control, error) == 72 && offsetof(Control, process) == 80, "the table at the head of inputshim-inject");

static _Atomic(Control *) control;

static Control *active(int hook, uint32_t flag) {
    Control *c = atomic_load_explicit(&control, memory_order_acquire);
    if (!c) return NULL;
    atomic_fetch_add_explicit(&c->calls[hook], 1, memory_order_relaxed);
    int answers = atomic_load_explicit(&c->magic, memory_order_acquire) == MAGIC && atomic_load_explicit(&c->mask, memory_order_relaxed) & 1u << hook &&
                  atomic_load_explicit(&c->flags, memory_order_acquire) & flag;
    return answers ? c : NULL;
}
static int left_is_down(Control *c) { return (atomic_load_explicit(&c->flags, memory_order_acquire) & LEFT_DOWN) != 0; }
static HWND window_of(Control *c) { return (HWND)(uintptr_t)atomic_load_explicit(&c->window, memory_order_relaxed); }

static BOOL WINAPI cursor(POINT *point) {
    Control *c = active(CURSOR, MOVES);
    if (!c) return GetCursorPos(point);
    if (!point) return FALSE;
    point->x = atomic_load_explicit(&c->x, memory_order_relaxed);
    point->y = atomic_load_explicit(&c->y, memory_order_relaxed);
    return TRUE;
}
static SHORT WINAPI async_key(int key) {
    Control *c = active(ASYNC_KEY, FOCUSED);
    if (!c) return GetAsyncKeyState(key);
    atomic_store_explicit(&c->last_async, (uint32_t)key, memory_order_relaxed);
    return key == VK_LBUTTON && left_is_down(c) ? SHRT_MIN : 0;
}
static SHORT WINAPI key_state(int key) {
    Control *c = active(KEY, FOCUSED);
    if (!c) return GetKeyState(key);
    atomic_store_explicit(&c->last_state, (uint32_t)key, memory_order_relaxed);
    return key == VK_LBUTTON && left_is_down(c) ? SHRT_MIN : 0;
}
static BOOL WINAPI keyboard(BYTE *keys) {
    Control *c = active(KEYBOARD, FOCUSED);
    if (!c) return GetKeyboardState(keys);
    if (!keys) return FALSE;
    memset(keys, 0, 256);
    if (left_is_down(c)) keys[VK_LBUTTON] = 0x80;
    return TRUE;
}
static HWND WINAPI foreground(void) {
    Control *c = active(FOREGROUND, FOCUSED);
    return c ? window_of(c) : GetForegroundWindow();
}
static HWND WINAPI active_window(void) {
    Control *c = active(ACTIVE, FOCUSED);
    return c ? window_of(c) : GetActiveWindow();
}
static HWND WINAPI focus(void) {
    Control *c = active(FOCUS, FOCUSED);
    return c ? window_of(c) : GetFocus();
}

uint64_t shim_program(void) { return (uint64_t)(uintptr_t)GetModuleHandleW(NULL); }

uint32_t shim_replace(uint64_t slot, uint32_t hook) {
    uintptr_t const replacements[HOOKS] = {(uintptr_t)cursor, (uintptr_t)async_key, (uintptr_t)key_state, (uintptr_t)keyboard, (uintptr_t)foreground, (uintptr_t)active_window, (uintptr_t)focus};
    Control *c = atomic_load(&control);
    _Atomic(uintptr_t) *at = (_Atomic(uintptr_t) *)(uintptr_t)slot;
    DWORD before, unused;
    if (!c || hook >= HOOKS || slot % sizeof *at) return 0;
    if (!VirtualProtect((void *)at, sizeof *at, PAGE_READWRITE, &before)) {
        atomic_store(&c->error, GetLastError());
        return 0;
    }
    atomic_store_explicit(at, replacements[hook], memory_order_release);
    if (!VirtualProtect((void *)at, sizeof *at, before, &unused)) {
        atomic_store(&c->error, GetLastError());
        return 0;
    }
    atomic_fetch_or(&c->installed, 1u << hook);
    return 1;
}

uint32_t inputshim_install(void);

static int open_control(void) {
    HANDLE mapping = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, BYTES, L"Local\\hoi4_inputshim_v1");
    if (!mapping) return 0;
    int is_ours = GetLastError() != ERROR_ALREADY_EXISTS;
    Control *c = is_ours ? MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, BYTES) : NULL;
    if (!c) {
        CloseHandle(mapping);
        return 0;
    }
    atomic_store_explicit(&c->version, VERSION, memory_order_relaxed);
    atomic_store_explicit(&c->mask, ALL, memory_order_relaxed);
    atomic_store_explicit(&c->process, GetCurrentProcessId(), memory_order_release);
    atomic_store_explicit(&control, c, memory_order_release);
    return 1;
}

static DWORD WINAPI begin(void *unused) {
    (void)unused;
    if (!open_control()) return 1;
    Control *c = atomic_load(&control);
    uint32_t none = 0;
    if (inputshim_install()) {
        atomic_store_explicit(&c->magic, MAGIC, memory_order_release);
        return 0;
    }
    atomic_compare_exchange_strong(&c->error, &none, ERROR_PROC_NOT_FOUND);
    return 1;
}

BOOL WINAPI DllMain(HINSTANCE module, DWORD reason, LPVOID reserved) {
    (void)reserved;
    if (reason != DLL_PROCESS_ATTACH) return TRUE;
    DisableThreadLibraryCalls(module);
    HANDLE thread = CreateThread(NULL, 0, begin, NULL, 0, NULL);
    if (!thread) return FALSE;
    CloseHandle(thread);
    return TRUE;
}
