#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>
uint32_t parity_x7_instead(void *module, void *asked, void *ours);
void **SDL_GetWindows(int *count);
const char *SDL_GetWindowTitle(void *window);
void SDL_free(void *memory);
#ifdef _WIN32
#include <windows.h>
#include <imm.h>
uint32_t SDL_GetWindowProperties(void *window);
void *SDL_GetPointerProperty(uint32_t properties, const char *name, void *otherwise);
static bool writes(void *window, int32_t *area) {
    HWND at = SDL_GetPointerProperty(SDL_GetWindowProperties(window), "SDL.window.win32.hwnd", NULL);
    HIMC held = ImmGetContext(at);
    CANDIDATEFORM list = {0};
    if (held) {
        ImmGetCandidateWindow(held, 0, &list);
        ImmReleaseContext(at, held);
    }
    area[0] = list.rcArea.left, area[1] = list.rcArea.top;
    area[2] = list.rcArea.right - list.rcArea.left, area[3] = list.rcArea.bottom - list.rcArea.top;
    return held != NULL;
}
static RECT kept;
static BOOL WINAPI clip(const RECT *area) {
    kept = area ? *area : (RECT){0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)};
    return TRUE;
}
static BOOL WINAPI clipped(RECT *area) {
    *area = kept;
    return TRUE;
}
uint32_t parity_x7_away(void) {
    HMODULE user = GetModuleHandleW(L"user32.dll"), sdl = GetModuleHandleW(L"SDL3.dll");
    clip(NULL);
    return parity_x7_instead(sdl, (void *)GetProcAddress(user, "GetForegroundWindow"), (void *)GetProcAddress(user, "GetActiveWindow"))
        + parity_x7_instead(sdl, (void *)GetProcAddress(user, "ClipCursor"), (void *)clip)
        + parity_x7_instead(sdl, (void *)GetProcAddress(user, "GetClipCursor"), (void *)clipped);
}
static HKEY settings;
int32_t parity_x7_own_settings(const wchar_t *file) {
    if (RegLoadAppKeyW(file, &settings, KEY_ALL_ACCESS, REG_PROCESS_APPKEY, 0) != ERROR_SUCCESS) return 0;
    return RegOverridePredefKey(HKEY_CURRENT_USER, settings) == ERROR_SUCCESS;
}
void parity_x7_setting(const wchar_t *name, const wchar_t *value) {
    static const wchar_t themes[] = L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
    static const wchar_t internet[] = L"Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";
    const wchar_t *path = wcsstr(name, L"LightTheme") ? themes : internet;
    if (wcscmp(value, L"-") == 0) {
        RegDeleteKeyValueW(settings, path, name);
    } else if (value[0] == L'#') {
        DWORD number = (DWORD)wcstoul(value + 1, NULL, 10);
        RegSetKeyValueW(settings, path, name, REG_DWORD, &number, sizeof number);
    } else {
        RegSetKeyValueW(settings, path, name, REG_SZ, value, (DWORD)((wcslen(value) + 1) * sizeof(wchar_t)));
    }
}
uint32_t parity_x7_kept(void *area) {
    memcpy(area, &kept, sizeof kept);
    UINT devices = 0;
    GetRegisteredRawInputDevices(NULL, &devices, sizeof(RAWINPUTDEVICE));
    return devices;
}
#else
bool SDL_TextInputActive(void *window);
bool SDL_GetTextInputArea(void *window, int32_t *area, int32_t *cursor);
static bool writes(void *window, int32_t *area) {
    SDL_GetTextInputArea(window, area, NULL);
    return SDL_TextInputActive(window);
}
uint32_t parity_x7_away(void) { return 0; }
uint32_t parity_x7_kept(void *area) { return area != NULL; }
int32_t parity_x7_own_settings(const uint16_t *file) { return file == NULL; }
void parity_x7_setting(const uint16_t *name, const uint16_t *value) { (void)name, (void)value; }
#endif
int32_t parity_x7_method(const char *title, void *area) {
    int32_t found = -1;
    void **windows = SDL_GetWindows(NULL);
    for (void **at = windows; at && *at; at++) {
        if (strcmp(SDL_GetWindowTitle(*at), title) == 0) found = writes(*at, area);
    }
    SDL_free(windows);
    return found;
}
