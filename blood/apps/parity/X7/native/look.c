#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>
void **SDL_GetWindows(int *count);
const char *SDL_GetWindowTitle(void *window);
void SDL_free(void *memory);
#ifdef _WIN32
#include <windows.h>
#include <imm.h>
uint32_t SDL_GetWindowProperties(void *window);
void *SDL_GetPointerProperty(uint32_t properties, const char *name, void *otherwise);
static bool writes(void *window) {
    HWND at = SDL_GetPointerProperty(SDL_GetWindowProperties(window), "SDL.window.win32.hwnd", NULL);
    HIMC held = ImmGetContext(at);
    if (held) ImmReleaseContext(at, held);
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
uint64_t parity_x7_stand_in(int32_t which) {
    clip(NULL);
    return which == 0 ? (uint64_t)(uintptr_t)clip : (uint64_t)(uintptr_t)clipped;
}
static HKEY settings;
int32_t parity_x7_own_settings(const wchar_t *file) {
    if (RegLoadAppKeyW(file, &settings, KEY_ALL_ACCESS, REG_PROCESS_APPKEY, 0) != ERROR_SUCCESS) return 0;
    return RegOverridePredefKey(HKEY_CURRENT_USER, settings) == ERROR_SUCCESS;
}
void parity_x7_setting(const wchar_t *name, const wchar_t *value) {
    static const wchar_t path[] = L"Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";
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
static bool writes(void *window) { return SDL_TextInputActive(window); }
uint64_t parity_x7_stand_in(int32_t which) { return (uint64_t)which; }
uint32_t parity_x7_kept(void *area) { return area != NULL; }
int32_t parity_x7_own_settings(const uint16_t *file) { return file == NULL; }
void parity_x7_setting(const uint16_t *name, const uint16_t *value) { (void)name, (void)value; }
#endif
int32_t parity_x7_method(const char *title) {
    int32_t found = -1;
    void **windows = SDL_GetWindows(NULL);
    for (void **at = windows; at && *at; at++) {
        if (strcmp(SDL_GetWindowTitle(*at), title) == 0) found = writes(*at);
    }
    SDL_free(windows);
    return found;
}
