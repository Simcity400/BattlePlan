// Fills a Wayland surface with grey, for the test only: a compositor shows no window before something is drawn in it, and the
// window package draws nothing. Everything else needs no painter.
#define _GNU_SOURCE
#include <stdint.h>
#ifdef __linux__
#include <dlfcn.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

int memfd_create(const char *name, unsigned flags);
typedef void *(*Request)(void *object, uint32_t request, const void *makes, uint32_t version, uint32_t flags, ...);
static Request ask;
static void *library, *shm;

static void *named(const char *name) { return dlsym(library, name); }

static void global(void *data, void *registry, uint32_t name, const char *interface, uint32_t version) {
    (void)data, (void)version;
    if (strcmp(interface, "wl_shm") == 0) shm = ask(registry, 0, named("wl_shm_interface"), 1, 0, name, interface, 1, NULL);
}
static void nothing(void *data, void *object, uint32_t number) { (void)data, (void)object, (void)number; }

void parity_x7_paint(void *display, void *surface, int32_t width, int32_t height) {
    static void (*const registry_heard[])(void) = {(void (*)(void))global, (void (*)(void))nothing};
    static void (*const shm_heard[])(void) = {(void (*)(void))nothing};
    if (!library) {
        library = dlopen("libwayland-client.so.0", RTLD_NOW);
        if (!library) return;
        ask = (Request)named("wl_proxy_marshal_flags");
        void *queue = ((void *(*)(void *))named("wl_display_create_queue"))(display);
        void *ours = ((void *(*)(void *))named("wl_proxy_create_wrapper"))(display);
        ((void (*)(void *, void *))named("wl_proxy_set_queue"))(ours, queue);
        void *registry = ask(ours, 1, named("wl_registry_interface"), 1, 0, NULL);
        int (*listen)(void *, const void *, void *) = (int (*)(void *, const void *, void *))named("wl_proxy_add_listener");
        listen(registry, registry_heard, NULL);
        ((int (*)(void *, void *))named("wl_display_roundtrip_queue"))(display, queue);
        if (shm) listen(shm, shm_heard, NULL);
    }
    if (!shm) return;
    int size = width * height * 4, file = memfd_create("x7", 1);
    if (ftruncate(file, size) != 0) return;
    void *pixels = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, file, 0);
    memset(pixels, 0x80, size);
    void *pool = ask(shm, 0, named("wl_shm_pool_interface"), 1, 0, NULL, file, size);
    void *buffer = ask(pool, 0, named("wl_buffer_interface"), 1, 0, NULL, 0, width, height, width * 4, 1);
    ask(surface, 1, NULL, 1, 0, buffer, 0, 0);
    ask(surface, 2, NULL, 1, 0, 0, 0, width, height);
    ask(surface, 6, NULL, 1, 0);
    ((int (*)(void *))named("wl_display_flush"))(display);
    munmap(pixels, size);
    close(file);
}
#else
void parity_x7_paint(void *display, void *surface, int32_t width, int32_t height) { (void)display, (void)surface, (void)width, (void)height; }
#endif
