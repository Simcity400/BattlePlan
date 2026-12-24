#include <stdint.h>
#ifdef _WIN32
#define COBJMACROS
#include <windows.h>
#include <ole2.h>
#include <imm.h>
#include <shlobj.h>
#include <string.h>
#include <wchar.h>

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

static FARPROC(WINAPI *volatile find)(HMODULE, LPCSTR);
static WNDPROC before;
static LRESULT(WINAPI *volatile answer)(HWND, UINT, WPARAM, LPARAM);
static struct { int count, across, skipped; POINTER_INFO all[16]; } seen_now;
static UINT32 mouse_of, over;
static volatile WPARAM command;

static struct { int caret, has[3]; wchar_t part[3][256]; } writes;

static void hold(ATOM name) {
    wchar_t all[256] = {0}, *rest = all;
    GlobalGetAtomNameW(name, all, 256);
    GlobalDeleteAtom(name);
    for (int i = 0; i < 3; i++) {
        wchar_t *end = wcschr(rest, L'|');
        *end = 0;
        writes.has[i] = wcscmp(rest, L"-") != 0;
        wcscpy_s(writes.part[i], 256, writes.has[i] ? rest : L"");
        rest = end + 1;
    }
    writes.caret = _wtoi(rest);
}
static LONG WINAPI composition(HIMC method, DWORD what, void *out, DWORD room) {
    if (!method) return IMM_ERROR_GENERAL;
    if (what == GCS_CURSORPOS) return writes.caret;
    int which = what == GCS_RESULTSTR ? 0 : what == GCS_COMPSTR ? 1 : what == GCS_COMPATTR ? 2 : -1;
    if (which < 0 || !writes.has[which]) return IMM_ERROR_NODATA;
    DWORD units = (DWORD)wcslen(writes.part[which]), size = which == 2 ? units : units * sizeof(wchar_t);
    if (!room) return (LONG)size;
    if (size > room) size = room;
    for (DWORD i = 0; which == 2 && i < size; i++) ((BYTE *)out)[i] = (BYTE)(writes.part[2][i] - L'0');
    if (which != 2) memcpy(out, writes.part[which], size);
    return (LONG)size;
}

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

static void remember(WPARAM what, LPARAM at) {
    static const POINTER_FLAGS flags[] = {POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE, POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT, POINTER_FLAG_UP, POINTER_FLAG_INRANGE, POINTER_FLAG_UP | POINTER_FLAG_CANCELED};
    LONG x = (LONG)(int32_t)at, y = (LONG)(at >> 32);
    BOOL pen = what >> 8 & 1, beside = x < 0 || y < 0;
    if (seen_now.count == 16 || what >> 16 > 4) return;
    POINTER_INFO *one = &seen_now.all[seen_now.count++];
    memset(one, 0, sizeof *one);
    one->pointerType = pen ? PT_PEN : PT_TOUCH;
    one->pointerId = what & 0xff;
    one->pointerFlags = flags[what >> 16];
    one->sourceDevice = (HANDLE)(intptr_t)(pen ? 2 : beside ? 3 : 1);
    one->ptPixelLocation = (POINT){(x + 100000) / 100 - 1000, (y + 100000) / 100 - 1000};
    one->ptHimetricLocation = pen ? (POINT){(x - 20000) / 2, (y - 10000) / 4} : beside ? (POINT){x + 100000, y + 100000} : (POINT){x, y};
    one->ptPixelLocationRaw = (POINT){one->ptPixelLocation.x + 7, one->ptPixelLocation.y + 5};
    one->ptHimetricLocationRaw = (POINT){one->ptHimetricLocation.x + 700, one->ptHimetricLocation.y + 500};
}
static BOOL WINAPI areas(HANDLE device, RECT *own, RECT *screen) {
    BOOL pen = device == (HANDLE)(intptr_t)2, beside = device == (HANDLE)(intptr_t)3;
    *own = pen ? (RECT){0, 0, 50000, 25000} : beside ? (RECT){0, 0, 200000, 200000} : (RECT){0, 0, 100000, 100000};
    *screen = pen ? (RECT){200, 100, 1200, 1100} : beside ? (RECT){-1000, -1000, 1000, 1000} : (RECT){0, 0, 1000, 1000};
    return device != NULL;
}
static BOOL WINAPI history(UINT32 id, UINT32 *entries, UINT32 *pointers, POINTER_INFO *out) {
    int rows = seen_now.across ? seen_now.count / seen_now.across : 0;
    *entries = (UINT32)rows, *pointers = (UINT32)seen_now.across;
    for (int row = 0; out && row < rows; row++) {
        memcpy(out + row * seen_now.across, seen_now.all + (rows - 1 - row) * seen_now.across, seen_now.across * sizeof *out);
    }
    return id != 0 && rows != 0;
}
static BOOL WINAPI kind_of(UINT32 id, POINTER_INPUT_TYPE *kind) {
    for (int i = 0; i < seen_now.count; i++) {
        if (seen_now.all[i].pointerId == id) *kind = seen_now.all[i].pointerType;
    }
    return id != 0;
}
static BOOL WINAPI skip(UINT32 id) {
    for (int i = 0; i < seen_now.count; i++) {
        if (seen_now.all[i].pointerId == id) seen_now.skipped = 1;
    }
    return seen_now.skipped;
}
static BOOL WINAPI touched(HTOUCHINPUT handle, UINT count, PTOUCHINPUT out, int size) {
    if (!handle || count != (UINT)seen_now.count || size != sizeof *out) return FALSE;
    memset(out, 0, count * sizeof *out);
    for (UINT i = 0; i < count; i++) {
        const POINTER_INFO *one = &seen_now.all[i];
        out[i].hSource = (HANDLE)1;
        out[i].dwID = one->pointerId;
        out[i].dwFlags = one->pointerFlags & POINTER_FLAG_DOWN ? TOUCHEVENTF_DOWN : one->pointerFlags & POINTER_FLAG_UP ? TOUCHEVENTF_UP : TOUCHEVENTF_MOVE;
        out[i].x = one->ptHimetricLocation.x, out[i].y = one->ptHimetricLocation.y;
    }
    return TRUE;
}
static BOOL WINAPI put_away(HTOUCHINPUT handle) { return handle != NULL; }

static void as_the_mouse(HWND window, UINT32 only) {
    for (int i = 0; i < seen_now.count; i++) {
        const POINTER_INFO *one = &seen_now.all[i];
        POINT at = one->ptPixelLocation;
        if (only && one->pointerId != only) continue;
        if (!mouse_of && one->pointerFlags & POINTER_FLAG_DOWN) mouse_of = one->pointerId;
        if (one->pointerType == PT_TOUCH && one->pointerId != mouse_of) continue;
        ScreenToClient(window, &at);
        SetMessageExtraInfo((LPARAM)(0xff515700u | (one->pointerType == PT_TOUCH ? 0x80u : 0u)));
        SendMessageW(window, WM_MOUSEMOVE, one->pointerFlags & POINTER_FLAG_INCONTACT ? MK_LBUTTON : 0, MAKELPARAM(at.x, at.y));
        if (one->pointerFlags & POINTER_FLAG_DOWN) SendMessageW(window, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(at.x, at.y));
        if (one->pointerFlags & POINTER_FLAG_UP) SendMessageW(window, WM_LBUTTONUP, 0, MAKELPARAM(at.x, at.y));
        SetMessageExtraInfo(0);
        if (one->pointerFlags & POINTER_FLAG_UP) mouse_of = 0;
    }
}
enum { NO_COMMAND = 0xf1f0 };
static LRESULT WINAPI unanswered(HWND window, UINT message, WPARAM wide, LPARAM at) {
    if (message >= WM_POINTERUPDATE && message <= WM_POINTERUP) {
        as_the_mouse(window, LOWORD(wide));
        return 0;
    }
    if (message == WM_POINTERCAPTURECHANGED) {
        SendMessageW(window, WM_MOUSEMOVE, 0, MAKELPARAM(3, 4));
        SendMessageW(window, WM_LBUTTONUP, 0, MAKELPARAM(3, 4));
        return 0;
    }
    if (message == WM_SYSCOMMAND && ((wide & 0xfff0) == SC_SCREENSAVE || (wide & 0xfff0) == NO_COMMAND)) {
        command = wide & 0xfff0;
        return 0;
    }
    return answer(window, message, wide, at);
}
static void play(HWND window, int across) {
    seen_now.across = across;
    if (!seen_now.count) return;
    seen_now.skipped = 0;
    if (seen_now.all[0].pointerType == PT_TOUCH && IsTouchWindow(window, NULL)) {
        CallWindowProcW(before, window, WM_TOUCH, (WPARAM)seen_now.count, 1);
        as_the_mouse(window, 0);
    } else {
        for (int i = seen_now.count - across; i < seen_now.count && !seen_now.skipped; i++) {
            const POINTER_INFO *one = &seen_now.all[i];
            WPARAM wide = one->pointerId | (WPARAM)(one->pointerFlags & 0xffff) << 16;
            LPARAM at = MAKELPARAM(one->ptPixelLocation.x, one->ptPixelLocation.y);
            if (one->pointerFlags == POINTER_FLAG_INRANGE) continue;
            if (over != one->pointerId) CallWindowProcW(before, window, WM_POINTERENTER, wide, at);
            over = one->pointerId;
            CallWindowProcW(before, window, one->pointerFlags & POINTER_FLAG_DOWN ? WM_POINTERDOWN : one->pointerFlags & POINTER_FLAG_UP ? WM_POINTERUP : WM_POINTERUPDATE, wide, at);
        }
    }
    seen_now.count = 0;
}

static LRESULT CALLBACK told(HWND window, UINT message, WPARAM wide, LPARAM at) {
    if (message == 0xbe50) {
        drop(window, (ATOM)wide, (POINTL){LOWORD(at), HIWORD(at)});
        return 0;
    }
    if (message == 0xbe51) {
        hold((ATOM)wide);
        return 0;
    }
    if (message == 0xbe40) {
        remember(wide, at);
        return 0;
    }
    if (message == 0xbe41) {
        play(window, (int)wide);
        return 0;
    }
    if (message == 0xbe42) {
        CallWindowProcW(before, window, WM_POINTERCAPTURECHANGED, wide & 0xff, 0);
        return 0;
    }
    return CallWindowProcW(before, window, message, wide, at);
}
static LRESULT CALLBACK seen(int code, WPARAM wide, LPARAM at) {
    const MSG *message = (const MSG *)at;
    if (code >= 0 && !before && message->message >= 0xbe40 && message->message <= 0xbe51) {
        before = (WNDPROC)SetWindowLongPtrW(message->hwnd, GWLP_WNDPROC, (LONG_PTR)told);
    }
    return CallNextHookEx(NULL, code, wide, at);
}

static BOOL WINAPI wait_for_leave(TRACKMOUSEEVENT *asked) { return asked != NULL; }

static const struct { const char *name; void *ours; } instead_of[] = {
    {"GetTouchInputInfo", touched}, {"CloseTouchInputHandle", put_away}, {"GetPointerType", kind_of}, {"DefWindowProcW", unanswered}, {"TrackMouseEvent", wait_for_leave},
    {"GetPointerFrameInfoHistory", history}, {"SkipPointerFrameMessages", skip}, {"GetPointerDeviceRects", areas},
    {"ImmGetCompositionStringW", composition},
};
static FARPROC WINAPI found(HMODULE library, LPCSTR name) {
    for (size_t i = 0; (uintptr_t)name >> 16 && i < sizeof instead_of / sizeof *instead_of; i++) {
        if (strcmp(name, instead_of[i].name) == 0) return (FARPROC)instead_of[i].ours;
    }
    return find(library, name);
}

uint32_t parity_x7_hand(const wchar_t *module) {
    HMODULE user = GetModuleHandleW(L"user32.dll"), method = GetModuleHandleW(L"imm32.dll"), kernel = GetModuleHandleW(L"kernel32.dll");
    HMODULE asks = GetModuleHandleW(module), ours = GetModuleHandleW(NULL);
    find = GetProcAddress;
    answer = (LRESULT(WINAPI *)(HWND, UINT, WPARAM, LPARAM))(void *)find(user, "DefWindowProcW");
    uint32_t count = parity_x7_instead(asks, (void *)find(kernel, "GetProcAddress"), (void *)found);
    for (size_t i = 0; i < sizeof instead_of / sizeof *instead_of; i++) {
        void *asked = (void *)find(user, instead_of[i].name);
        if (!asked) asked = (void *)find(method, instead_of[i].name);
        count += parity_x7_instead(asks, asked, instead_of[i].ours);
        if (ours != asks) count += parity_x7_instead(ours, asked, instead_of[i].ours);
    }
    return SetWindowsHookExW(WH_GETMESSAGE, seen, NULL, GetCurrentThreadId()) ? count : 0;
}

int32_t parity_x7_saver(void *window) {
    command = 0;
    SendMessageW(window, WM_SYSCOMMAND, NO_COMMAND, 0);
    if (command != NO_COMMAND) return -1;
    SendMessageW(window, WM_SYSCOMMAND, SC_SCREENSAVE, 0);
    return command == SC_SCREENSAVE;
}
#else
uint32_t parity_x7_instead(void *module, void *asked, void *ours) { return module && asked && ours; }
uint32_t parity_x7_hand(const uint16_t *module) { return !module; }
int32_t parity_x7_saver(void *window) { return window ? 0 : -1; }
#endif
