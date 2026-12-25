#define _GNU_SOURCE
#include <stdatomic.h>
#include <stdint.h>

#ifdef _WIN32
#include <windows.h>
static void *look_up(const char *name) { return (void *)(uintptr_t)GetProcAddress(GetModuleHandleA("wgpu_native.dll"), name); }
#else
#include <dlfcn.h>
static void *look_up(const char *name) { return dlsym(RTLD_DEFAULT, name); }
#endif

static char missing;

static void *function(void *_Atomic *place, const char *name) {
    void *at = atomic_load_explicit(place, memory_order_relaxed);
    if (!at) {
        at = look_up(name);
        if (!at) at = &missing;
        atomic_store_explicit(place, at, memory_order_relaxed);
    }
    return at == &missing ? 0 : at;
}

uint64_t kept_finish(uint64_t encoder, uint32_t *is_kept) {
    static void *_Atomic place;
    void *call = function(&place, "wgpuCommandEncoderFinishToKeep");
    return call ? ((uint64_t (*)(uint64_t, uint32_t *))(uintptr_t)call)(encoder, is_kept) : 0;
}

uint64_t kept_again(uint64_t kept) {
    static void *_Atomic place;
    void *call = function(&place, "wgpuKeptCommandsAgain");
    return call ? ((uint64_t (*)(uint64_t))(uintptr_t)call)(kept) : 0;
}

void kept_release(uint64_t kept) {
    static void *_Atomic place;
    void *call = function(&place, "wgpuKeptCommandsRelease");
    if (call) ((void (*)(uint64_t))(uintptr_t)call)(kept);
}
