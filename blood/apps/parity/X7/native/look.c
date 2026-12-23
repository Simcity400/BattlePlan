#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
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
