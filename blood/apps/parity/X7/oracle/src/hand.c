#include <stdint.h>
#ifdef _WIN32
#define COBJMACROS
#include <windows.h>
#include <ole2.h>
#include <shlobj.h>
#include <string.h>

uint32_t parity_x7_instead(void *module, void *asked, void *ours) {
    char *base = module;
    if (!base || !asked || !ours) return 0;
    IMAGE_NT_HEADERS *head = (void *)(base + ((IMAGE_DOS_HEADER *)base)->e_lfanew);
    IMAGE_DATA_DIRECTORY table = head->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IAT];
    void **slot = (void **)(base + table.VirtualAddress);
    DWORD before;
    if (!VirtualProtect(slot, table.Size, PAGE_READWRITE, &before)) return 0;
    uint32_t found = 0;
    for (DWORD at = 0; at < table.Size / sizeof *slot; at++) {
        if (slot[at] == asked) {
            slot[at] = ours;
            found = 1;
        }
    }
    VirtualProtect(slot, table.Size, before, &before);
    return found;
}

static FARPROC(WINAPI *find)(HMODULE, LPCSTR);
static WNDPROC before;
static struct { UINT message; WPARAM wide; LPARAM at; } pen;

static const GUID ITEM = {0x43826d1e, 0xe718, 0x42ee, {0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe}};
static const GUID AS_DATA = {0xb8c0bd9f, 0xed24, 0x455c, {0x83, 0xe6, 0xd5, 0x39, 0x0c, 0x4f, 0xe8, 0xc4}};
static const GUID DATA = {0x0000010e, 0, 0, {0xc0, 0, 0, 0, 0, 0, 0, 0x46}};

static void drop(HWND window, ATOM name, POINTL at) {
    wchar_t path[256] = {0};
    IDropTarget *target = GetPropW(window, L"OleDropTargetInterface");
    IShellItem *item = NULL;
    IDataObject *data = NULL;
    DWORD effect = DROPEFFECT_COPY;
    GlobalGetAtomNameW(name, path, 256);
    GlobalDeleteAtom(name);
    if (!target || FAILED(SHCreateItemFromParsingName(path, NULL, &ITEM, (void **)&item))) return;
    if (SUCCEEDED(IShellItem_BindToHandler(item, NULL, &AS_DATA, &DATA, (void **)&data))) {
        IDropTarget_DragEnter(target, data, MK_LBUTTON, at, &effect);
        IDropTarget_DragOver(target, MK_LBUTTON, at, &effect);
        IDropTarget_Drop(target, data, 0, at, &effect);
        IDataObject_Release(data);
    }
    IShellItem_Release(item);
}

static LRESULT CALLBACK told(HWND window, UINT message, WPARAM wide, LPARAM at) {
    if (message == 0xbe50) {
        drop(window, (ATOM)wide, (POINTL){LOWORD(at), HIWORD(at)});
        return 0;
    }
    if (message >= 0xbe40 && message <= 0xbe4f) message += WM_TOUCH - 0xbe40;
    if (message >= WM_POINTERUPDATE && message <= WM_POINTERUP) {
        pen.message = message;
        pen.wide = wide;
        pen.at = at;
    }
    return CallWindowProcW(before, window, message, wide, at);
}
static LRESULT CALLBACK seen(int code, WPARAM wide, LPARAM at) {
    const MSG *message = (const MSG *)at;
    if (code >= 0 && !before && message->message >= 0xbe40 && message->message <= 0xbe50) {
        before = (WNDPROC)SetWindowLongPtrW(message->hwnd, GWLP_WNDPROC, (LONG_PTR)told);
    }
    return CallNextHookEx(NULL, code, wide, at);
}

static BOOL WINAPI touched(HTOUCHINPUT handle, UINT count, PTOUCHINPUT out, int size) {
    uint64_t told = (uint64_t)(uintptr_t)handle;
    if (count != 1 || size != sizeof *out) return FALSE;
    memset(out, 0, sizeof *out);
    out->hSource = (HANDLE)1;
    out->dwFlags = told & 0xff;
    out->dwID = told >> 8 & 0xff;
    out->x = (LONG)(told >> 16 & 0xffffff);
    out->y = (LONG)(told >> 40);
    return TRUE;
}
static BOOL WINAPI put_away(HTOUCHINPUT handle) { return handle != NULL; }

static void pointer(POINTER_INFO *out) {
    static const POINTER_FLAGS flags[] = {POINTER_FLAG_UPDATE, POINTER_FLAG_DOWN, POINTER_FLAG_UP};
    memset(out, 0, sizeof *out);
    out->pointerType = PT_PEN;
    out->pointerId = LOWORD(pen.wide);
    out->sourceDevice = (HANDLE)1;
    out->pointerFlags = flags[pen.message - WM_POINTERUPDATE];
    out->ptHimetricLocation.x = out->ptHimetricLocationRaw.x = LOWORD(pen.at) * 100;
    out->ptHimetricLocation.y = out->ptHimetricLocationRaw.y = HIWORD(pen.at) * 100;
}
static BOOL WINAPI kind_of(UINT32 id, POINTER_INPUT_TYPE *kind) {
    *kind = PT_PEN;
    return id != 0;
}
static BOOL WINAPI pen_of(UINT32 id, POINTER_PEN_INFO *out) {
    memset(out, 0, sizeof *out);
    pointer(&out->pointerInfo);
    return id != 0;
}
static BOOL WINAPI history(UINT32 id, UINT32 *entries, UINT32 *pointers, POINTER_INFO *out) {
    *entries = *pointers = 1;
    if (out) pointer(out);
    return id != 0;
}
static BOOL WINAPI skip(UINT32 id) { return id != 0; }
static BOOL WINAPI areas(HANDLE device, RECT *tablet, RECT *screen) {
    *tablet = (RECT){0, 0, 100000, 100000};
    *screen = (RECT){0, 0, 1000, 1000};
    return device != NULL;
}

static const struct { const char *name; void *ours; } instead_of[] = {
    {"GetTouchInputInfo", touched}, {"CloseTouchInputHandle", put_away}, {"GetPointerType", kind_of}, {"GetPointerPenInfo", pen_of},
    {"GetPointerFrameInfoHistory", history}, {"SkipPointerFrameMessages", skip}, {"GetPointerDeviceRects", areas},
};
static FARPROC WINAPI found(HMODULE library, LPCSTR name) {
    for (size_t i = 0; (uintptr_t)name >> 16 && i < sizeof instead_of / sizeof *instead_of; i++) {
        if (strcmp(name, instead_of[i].name) == 0) return (FARPROC)instead_of[i].ours;
    }
    return find(library, name);
}

uint32_t parity_x7_hand(const wchar_t *module) {
    HMODULE user = GetModuleHandleW(L"user32.dll"), kernel = GetModuleHandleW(L"kernel32.dll"), asks = GetModuleHandleW(module);
    find = GetProcAddress;
    uint32_t count = parity_x7_instead(asks, (void *)find(kernel, "GetProcAddress"), (void *)found);
    for (size_t i = 0; i < sizeof instead_of / sizeof *instead_of; i++) {
        count += parity_x7_instead(asks, (void *)find(user, instead_of[i].name), instead_of[i].ours);
    }
    return SetWindowsHookExW(WH_GETMESSAGE, seen, NULL, GetCurrentThreadId()) ? count : 0;
}
#else
uint32_t parity_x7_instead(void *module, void *asked, void *ours) { return module && asked && ours; }
uint32_t parity_x7_hand(const uint16_t *module) { return !module; }
#endif
