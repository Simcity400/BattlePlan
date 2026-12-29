// A Vulkan layer that writes down every image, buffer, block of memory and pipeline as it is made and let go of, with its size: LAYER_OUT names the file.
// The same for any program: ours and the Rust app's viewer. compare.py tells what lived when it was the most.
//   clang -O1 -shared -o card_layer.dll card_layer.c
//   VK_ADD_LAYER_PATH=(this folder) VK_INSTANCE_LAYERS=VK_LAYER_COUNT_pieces LAYER_OUT=ours.txt parity_map_memory memory ..
#include <windows.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
typedef void (*Any)(void);
typedef Any (__stdcall *Get)(void *, const char *);
typedef struct Link { struct Link *next; Get get_instance; Get get_device; } Link;
typedef struct Head { uint32_t type; const void *next; } Head;
typedef struct Chain { uint32_t type; const void *next; uint32_t function; Link *link; } Chain;
typedef struct Image { uint32_t type; const void *next; uint32_t flags, kind, format, width, height, depth, mips, layers, samples, tiling, usage, sharing, families; const uint32_t *list; uint32_t layout; } Image;
typedef struct Buffer { uint32_t type; const void *next; uint32_t flags; uint64_t size; uint32_t usage, sharing, families; const uint32_t *list; } Buffer;
typedef struct Memory { uint32_t type; const void *next; uint64_t size; uint32_t kind; } Memory;
typedef struct Needs { uint64_t size, alignment; uint32_t kinds; } Needs;
typedef struct Negotiate { uint32_t type; void *next; uint32_t version; Get get_instance, get_device, get_physical; } Negotiate;
static Get next_instance, next_device; static void *instance, *device; static FILE *out; static CRITICAL_SECTION lock; static LONGLONG begun;
#define NEXT(name) next_device(device, name)
static void line(const char *form, ...) {
    va_list args; va_start(args, form); EnterCriticalSection(&lock);
    if (!out) { char name[512]; DWORD n = GetEnvironmentVariableA("LAYER_OUT", name, sizeof name); if (n && n < sizeof name) out = fopen(name, "w"); begun = GetTickCount64(); }
    if (out) { fprintf(out, "%lld ", GetTickCount64() - begun); vfprintf(out, form, args); fputc('\n', out); fflush(out); }
    LeaveCriticalSection(&lock); va_end(args);
}
static int32_t __stdcall create_image(void *d, const Image *ask, const void *a, uint64_t *image) {
    int32_t r = ((int32_t(__stdcall *)(void *, const Image *, const void *, uint64_t *))NEXT("vkCreateImage"))(d, ask, a, image);
    if (r == 0) { Needs n = {0}; ((void(__stdcall *)(void *, uint64_t, Needs *))NEXT("vkGetImageMemoryRequirements"))(d, *image, &n);
        line("+I %llx %llu %u %ux%ux%u mips %u samples %u usage %x", *image, n.size, ask->format, ask->width, ask->height, ask->layers * ask->depth, ask->mips, ask->samples, ask->usage); }
    return r;
}
static void __stdcall destroy_image(void *d, uint64_t image, const void *a) { line("-I %llx", image); ((void(__stdcall *)(void *, uint64_t, const void *))NEXT("vkDestroyImage"))(d, image, a); }
static int32_t __stdcall create_buffer(void *d, const Buffer *ask, const void *a, uint64_t *buffer) {
    int32_t r = ((int32_t(__stdcall *)(void *, const Buffer *, const void *, uint64_t *))NEXT("vkCreateBuffer"))(d, ask, a, buffer);
    if (r == 0) line("+B %llx %llu usage %x", *buffer, ask->size, ask->usage);
    return r;
}
static void __stdcall destroy_buffer(void *d, uint64_t buffer, const void *a) { line("-B %llx", buffer); ((void(__stdcall *)(void *, uint64_t, const void *))NEXT("vkDestroyBuffer"))(d, buffer, a); }
static int32_t __stdcall allocate(void *d, const Memory *ask, const void *a, uint64_t *memory) {
    int32_t r = ((int32_t(__stdcall *)(void *, const Memory *, const void *, uint64_t *))NEXT("vkAllocateMemory"))(d, ask, a, memory);
    if (r == 0) line("+M %llx %llu kind %u", *memory, ask->size, ask->kind);
    return r;
}
static void __stdcall free_memory(void *d, uint64_t memory, const void *a) { line("-M %llx", memory); ((void(__stdcall *)(void *, uint64_t, const void *))NEXT("vkFreeMemory"))(d, memory, a); }
typedef int32_t (__stdcall *Pipes)(void *, uint64_t, uint32_t, const void *, const void *, uint64_t *);
static int32_t __stdcall graphics(void *d, uint64_t cache, uint32_t n, const void *asks, const void *a, uint64_t *made) { int32_t r = ((Pipes)NEXT("vkCreateGraphicsPipelines"))(d, cache, n, asks, a, made); line("+P %llx %u graphics", made[0], n); return r; }
static int32_t __stdcall compute(void *d, uint64_t cache, uint32_t n, const void *asks, const void *a, uint64_t *made) { int32_t r = ((Pipes)NEXT("vkCreateComputePipelines"))(d, cache, n, asks, a, made); line("+P %llx %u compute", made[0], n); return r; }
static void __stdcall destroy_pipeline(void *d, uint64_t p, const void *a) { line("-P %llx", p); ((void(__stdcall *)(void *, uint64_t, const void *))NEXT("vkDestroyPipeline"))(d, p, a); }
static Chain *chain_of(const void *ask, uint32_t type) {
    for (Chain *c = (Chain *)((const Head *)ask)->next; c; c = (Chain *)c->next) if (c->type == type && c->function == 0) return c;
    return 0;
}
static Any __stdcall get_device(void *d, const char *name);
static Any __stdcall get_instance(void *i, const char *name);
static int32_t __stdcall create_instance(const void *ask, const void *a, void **made) {
    Chain *c = chain_of(ask, 47); if (!c) return -3;
    Get next = c->link->get_instance; c->link = c->link->next;
    int32_t r = ((int32_t(__stdcall *)(const void *, const void *, void **))next(0, "vkCreateInstance"))(ask, a, made);
    if (r == 0) { next_instance = next; instance = *made; }
    return r;
}
static int32_t __stdcall create_device(void *physical, const void *ask, const void *a, void **made) {
    Chain *c = chain_of(ask, 48); if (!c) return -3;
    Get next = c->link->get_instance, own = c->link->get_device; c->link = c->link->next;
    int32_t r = ((int32_t(__stdcall *)(void *, const void *, const void *, void **))next(instance, "vkCreateDevice"))(physical, ask, a, made);
    if (r == 0) { next_device = own; device = *made; line("device"); }
    return r;
}
static Any mine(const char *name) {
    static const struct { const char *name; void *own; } all[] = {{"vkGetDeviceProcAddr", get_device}, {"vkCreateDevice", create_device}, {"vkCreateImage", create_image}, {"vkDestroyImage", destroy_image},
        {"vkCreateBuffer", create_buffer}, {"vkDestroyBuffer", destroy_buffer}, {"vkAllocateMemory", allocate}, {"vkFreeMemory", free_memory}, {"vkCreateGraphicsPipelines", graphics}, {"vkCreateComputePipelines", compute}, {"vkDestroyPipeline", destroy_pipeline}};
    for (int i = 0; i < sizeof all / sizeof *all; i++) if (!strcmp(all[i].name, name)) return (Any)all[i].own;
    return 0;
}
static Any __stdcall get_device(void *d, const char *name) { Any own = mine(name); return own ? own : next_device ? next_device(d, name) : 0; }
static Any __stdcall get_instance(void *i, const char *name) {
    if (!strcmp(name, "vkGetInstanceProcAddr")) return (Any)get_instance;
    if (!strcmp(name, "vkCreateInstance")) return (Any)create_instance;
    Any own = mine(name); return own ? own : next_instance ? next_instance(i, name) : 0;
}
__declspec(dllexport) int32_t __stdcall vkNegotiateLoaderLayerInterfaceVersion(Negotiate *ask) { if (ask->version > 2) ask->version = 2; ask->get_instance = get_instance; ask->get_device = get_device; ask->get_physical = 0; return 0; }
BOOL WINAPI DllMain(HINSTANCE h, DWORD why, void *r) { if (why == DLL_PROCESS_ATTACH) InitializeCriticalSection(&lock); return TRUE; }
