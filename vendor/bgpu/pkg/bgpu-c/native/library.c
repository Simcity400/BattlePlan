#include <stdatomic.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <windows.h>
typedef SRWLOCK Lock;
#define UNLOCKED SRWLOCK_INIT
static void take(Lock *lock) { AcquireSRWLockExclusive(lock); }
static void give(Lock *lock) { ReleaseSRWLockExclusive(lock); }
static void next_thread(void) { SwitchToThread(); }
static int32_t standing(void) { return GetThreadPriority(GetCurrentThread()); }
static int stand(int32_t level) { return SetThreadPriority(GetCurrentThread(), level); }
#else
#include <pthread.h>
#include <sched.h>
typedef pthread_mutex_t Lock;
#define UNLOCKED PTHREAD_MUTEX_INITIALIZER
static void take(Lock *lock) { pthread_mutex_lock(lock); }
static void give(Lock *lock) { pthread_mutex_unlock(lock); }
static void next_thread(void) { sched_yield(); }
static int32_t standing(void) { return 0; }
static int stand(int32_t level) { return level < 0; }
double fmod_of_2_2_5(double, double);
__asm__(".symver fmod_of_2_2_5, fmod@GLIBC_2.2.5");
__attribute__((visibility("hidden"))) double fmod(double a, double b) { return fmod_of_2_2_5(a, b); }
#endif

void bgpu_c_pause(uint32_t tries) {
    if (tries < 64) __builtin_ia32_pause();
    else next_thread();
}

static void *grown(void *old, size_t bytes) {
    void *now = realloc(old, bytes);
    if (!now) abort();
    return now;
}

enum { LENT = 14, ENCODER = 16, PASS = 17 };

enum { KINDS = 18, FIRST = 1024, CHUNKS = 23 };

typedef struct {
    _Atomic uint64_t state;
    _Atomic uint32_t owners;
    uint32_t kind, next;
    uint32_t index, epoch, tag;
    uint64_t device;
} Place;

static Place *_Atomic chunks[CHUNKS];
static _Atomic uint32_t held[KINDS];
static Lock places_lock = UNLOCKED;
static uint32_t made, first_free;

static Place *place_at(uint32_t number) {
    if (number == 0) return NULL;
    uint64_t at = (uint64_t)number - 1 + FIRST;
    int chunk = 53 - __builtin_clzll(at);
    if (chunk >= CHUNKS) return NULL;
    Place *first = atomic_load_explicit(&chunks[chunk], memory_order_acquire);
    return first ? first + (at - ((uint64_t)FIRST << chunk)) : NULL;
}

/* pkg/wgpu reserves the low bit for storage on the CPU. Keep all 32 bits of the
   place number and retire a slot before its 31-bit generation would repeat. */
static uint32_t number_of(uint64_t handle) {
    return handle & 1 ? 0 : (uint32_t)(handle >> 1);
}

static Place *living(uint64_t handle, uint32_t kind) {
    Place *place = place_at(number_of(handle));
    if (!place || atomic_load_explicit(&place->state, memory_order_acquire) >> 32 != handle >> 33) return NULL;
    return atomic_load_explicit(&place->owners, memory_order_relaxed) && place->kind == kind ? place : NULL;
}

uint64_t bgpu_c_place(uint32_t kind, uint64_t device, uint32_t index, uint32_t epoch, uint32_t tag) {
    take(&places_lock);
    uint32_t number = first_free;
    if (number) {
        first_free = place_at(number)->next;
    } else {
        if (++made == 0) abort();
        number = made;
        int chunk = 53 - __builtin_clzll((uint64_t)number - 1 + FIRST);
        if (!atomic_load_explicit(&chunks[chunk], memory_order_relaxed)) {
            Place *first = calloc((size_t)FIRST << chunk, sizeof(Place));
            if (!first) abort();
            atomic_store_explicit(&chunks[chunk], first, memory_order_release);
        }
    }
    give(&places_lock);
    Place *place = place_at(number);
    place->kind = kind;
    place->index = index;
    place->epoch = epoch;
    place->tag = tag;
    place->device = device;
    atomic_store_explicit(&place->owners, 1, memory_order_relaxed);
    atomic_fetch_add_explicit(&held[kind], 1, memory_order_relaxed);
    uint64_t turn = atomic_load_explicit(&place->state, memory_order_relaxed) >> 32;
    atomic_store_explicit(&place->state, turn << 32 | 1, memory_order_release);
    return turn << 33 | (uint64_t)number << 1;
}

static void tell(const Place *place, uint64_t *out) {
    out[0] = place->kind;
    out[1] = place->device;
    out[2] = place->index;
    out[3] = place->epoch;
    out[4] = place->tag;
}

uint64_t bgpu_c_device_of(uint64_t handle) {
    const Place *place = place_at(number_of(handle));
    return place ? place->device : 0;
}

int32_t bgpu_c_look(uint64_t handle, uint32_t kind, uint64_t *out) {
    const Place *place = living(handle, kind);
    if (place) tell(place, out);
    return place != NULL;
}

void bgpu_c_keep(uint64_t handle, uint32_t kind) {
    Place *place = living(handle, kind);
    if (place) atomic_fetch_add_explicit(&place->owners, 1, memory_order_relaxed);
}

static int32_t loosen(Place *place, uint32_t number, uint64_t *out) {
    uint64_t before = atomic_fetch_sub_explicit(&place->state, 1, memory_order_acq_rel);
    if ((uint32_t)before != 1) return 0;
    tell(place, out);
    atomic_store_explicit(&place->state, ((before >> 32) + 1) << 32, memory_order_release);
    if ((before >> 32) == (UINT32_MAX >> 1)) return 1;
    take(&places_lock);
    place->next = first_free;
    first_free = number;
    give(&places_lock);
    return 1;
}

int32_t bgpu_c_release(uint64_t handle, uint32_t kind, uint64_t *out) {
    Place *place = living(handle, kind);
    if (!place || atomic_fetch_sub_explicit(&place->owners, 1, memory_order_acq_rel) != 1) return 0;
    atomic_fetch_sub_explicit(&held[kind], 1, memory_order_relaxed);
    return loosen(place, number_of(handle), out);
}

/* Even a refused submission consumes its own loans. A foreign queue cannot take them back. */
void bgpu_c_spend(uint64_t handle, uint64_t queue) {
    Place *place = living(handle, LENT);
    if (place && place->device == queue) place->epoch = 0;
}

/* Encoders live in runtime boxes, passes in their own pool. Neither has a Place. */
void bgpu_c_encoder_begins(void) { atomic_fetch_add_explicit(&held[ENCODER], 1, memory_order_relaxed); }
void bgpu_c_encoder_ends(void) { atomic_fetch_sub_explicit(&held[ENCODER], 1, memory_order_relaxed); }
uint32_t bgpu_c_held(uint32_t kind) { return atomic_load_explicit(&held[kind], memory_order_relaxed); }

typedef struct Pass {
    uint64_t encoder;
    uint32_t *words, *needs;
    size_t count, room, need_count, need_room;
    struct Pass *next;
} Pass;

static Lock passes_lock = UNLOCKED;
static Pass *idle_passes;

uint64_t bgpu_c_pass(uint64_t encoder) {
    take(&passes_lock);
    Pass *pass = idle_passes;
    if (pass) idle_passes = pass->next;
    give(&passes_lock);
    if (!pass && !(pass = calloc(1, sizeof(Pass)))) abort();
    pass->encoder = encoder;
    pass->count = pass->need_count = 0;
    atomic_fetch_add_explicit(&held[PASS], 1, memory_order_relaxed);
    return (uint64_t)(uintptr_t)pass;
}

static uint32_t *room_for(Pass *pass, size_t words) {
    if (pass->room - pass->count < words) {
        pass->room = pass->room * 2 + words + 64;
        pass->words = grown(pass->words, pass->room * sizeof(uint32_t));
    }
    uint32_t *at = pass->words + pass->count;
    pass->count += words;
    return at;
}

static void refer(Pass *pass, uint32_t *to, uint64_t handle, uint32_t kind) {
    Place *place = living(handle, kind);
    if (!place) {
        to[0] = to[1] = to[2] = 0;
        return;
    }
    to[0] = place->index;
    to[1] = place->epoch;
    to[2] = place->tag;
    uint32_t number = number_of(handle);
    if (pass->need_count && pass->needs[pass->need_count - 1] == number) return;
    if (pass->need_count == pass->need_room) {
        pass->need_room = pass->need_room * 2 + 64;
        pass->needs = grown(pass->needs, pass->need_room * sizeof(uint32_t));
    }
    pass->needs[pass->need_count++] = number;
    atomic_fetch_add_explicit(&place->state, 1, memory_order_relaxed);
}

static Pass *pass_of(uint64_t pass) { return (Pass *)(uintptr_t)pass; }

#ifdef _WIN32
#define NOTED(name) __declspec(dllexport) void name
#else
#define NOTED(name) void noted_##name
#endif

enum { SET_PIPELINE = 1, SET_GROUP, SET_VERTEX, SET_INDEX, DRAW, DRAW_INDEXED, DRAW_INDIRECT, DRAW_INDEXED_INDIRECT, SET_BLEND, SET_STENCIL, SET_SCISSOR,
       SET_VIEWPORT, BEGIN_COUNT, END_COUNT, DISPATCH, DISPATCH_INDIRECT, WRITE_TIMESTAMP };
enum { BUFFER = 1, BIND_GROUP = 8, RENDER_PIPELINE = 9, COMPUTE_PIPELINE = 10, QUERY_SET = 11 };

static void note(uint64_t to, uint32_t what, const void *words, size_t count) {
    uint32_t *at = room_for(pass_of(to), 1 + count);
    at[0] = what;
    memcpy(at + 1, words, count * sizeof(uint32_t));
}

static void note_pipeline(uint64_t to, uint64_t pipeline, uint32_t kind) {
    uint32_t *at = room_for(pass_of(to), 4);
    at[0] = SET_PIPELINE;
    refer(pass_of(to), at + 1, pipeline, kind);
}

static void note_group(uint64_t to, uint32_t slot, uint64_t group, size_t count, const uint32_t *offsets) {
    uint32_t *at = room_for(pass_of(to), 6 + count);
    at[0] = SET_GROUP;
    at[1] = slot;
    refer(pass_of(to), at + 2, group, BIND_GROUP);
    at[5] = (uint32_t)count;
    if (count) memcpy(at + 6, offsets, count * sizeof(uint32_t));
}

static void note_buffer(uint64_t to, uint32_t what, uint32_t word, uint64_t buffer, uint64_t offset, uint64_t size) {
    uint32_t *at = room_for(pass_of(to), 9);
    at[0] = what;
    at[1] = word;
    refer(pass_of(to), at + 2, buffer, BUFFER);
    memcpy(at + 5, &offset, sizeof offset);
    memcpy(at + 7, &size, sizeof size);
}

NOTED(wgpuRenderPassEncoderSetPipeline)(uint64_t pass, uint64_t pipeline) { note_pipeline(pass, pipeline, RENDER_PIPELINE); }
NOTED(wgpuRenderPassEncoderSetBindGroup)(uint64_t pass, uint32_t slot, uint64_t group, size_t count, const uint32_t *offsets) {
    note_group(pass, slot, group, count, offsets);
}
NOTED(wgpuRenderPassEncoderSetVertexBuffer)(uint64_t pass, uint32_t slot, uint64_t buffer, uint64_t offset, uint64_t size) {
    note_buffer(pass, SET_VERTEX, slot, buffer, offset, size);
}
NOTED(wgpuRenderPassEncoderSetIndexBuffer)(uint64_t pass, uint64_t buffer, uint32_t format, uint64_t offset, uint64_t size) {
    note_buffer(pass, SET_INDEX, format, buffer, offset, size);
}
NOTED(wgpuRenderPassEncoderDraw)(uint64_t pass, uint32_t vertices, uint32_t instances, uint32_t first, uint32_t first_instance) {
    note(pass, DRAW, (uint32_t[]){vertices, instances, first, first_instance}, 4);
}
NOTED(wgpuRenderPassEncoderDrawIndexed)(uint64_t pass, uint32_t indices, uint32_t instances, uint32_t first, int32_t base, uint32_t first_instance) {
    note(pass, DRAW_INDEXED, (uint32_t[]){indices, instances, first, (uint32_t)base, first_instance}, 5);
}
NOTED(wgpuRenderPassEncoderDrawIndirect)(uint64_t pass, uint64_t buffer, uint64_t offset) { note_buffer(pass, DRAW_INDIRECT, 0, buffer, offset, 0); }
NOTED(wgpuRenderPassEncoderDrawIndexedIndirect)(uint64_t pass, uint64_t buffer, uint64_t offset) {
    note_buffer(pass, DRAW_INDEXED_INDIRECT, 0, buffer, offset, 0);
}
NOTED(wgpuRenderPassEncoderSetBlendConstant)(uint64_t pass, const double *color) { note(pass, SET_BLEND, color, 8); }
NOTED(wgpuRenderPassEncoderSetStencilReference)(uint64_t pass, uint32_t reference) { note(pass, SET_STENCIL, &reference, 1); }
NOTED(wgpuRenderPassEncoderSetScissorRect)(uint64_t pass, uint32_t x, uint32_t y, uint32_t width, uint32_t height) {
    note(pass, SET_SCISSOR, (uint32_t[]){x, y, width, height}, 4);
}
NOTED(wgpuRenderPassEncoderSetViewport)(uint64_t pass, float x, float y, float width, float height, float least, float greatest) {
    note(pass, SET_VIEWPORT, (float[]){x, y, width, height, least, greatest}, 6);
}
NOTED(wgpuRenderPassEncoderBeginOcclusionQuery)(uint64_t pass, uint32_t at) { note(pass, BEGIN_COUNT, &at, 1); }
NOTED(wgpuRenderPassEncoderEndOcclusionQuery)(uint64_t pass) { note(pass, END_COUNT, "", 0); }
NOTED(wgpuRenderPassEncoderWriteTimestamp)(uint64_t pass, uint64_t set, uint32_t index) {
    uint32_t *at = room_for(pass_of(pass), 5);
    at[0] = WRITE_TIMESTAMP;
    refer(pass_of(pass), at + 1, set, QUERY_SET);
    at[4] = index;
}

NOTED(wgpuComputePassEncoderSetPipeline)(uint64_t pass, uint64_t pipeline) { note_pipeline(pass, pipeline, COMPUTE_PIPELINE); }
NOTED(wgpuComputePassEncoderSetBindGroup)(uint64_t pass, uint32_t slot, uint64_t group, size_t count, const uint32_t *offsets) {
    note_group(pass, slot, group, count, offsets);
}
NOTED(wgpuComputePassEncoderDispatchWorkgroups)(uint64_t pass, uint32_t x, uint32_t y, uint32_t z) { note(pass, DISPATCH, (uint32_t[]){x, y, z}, 3); }
NOTED(wgpuComputePassEncoderDispatchWorkgroupsIndirect)(uint64_t pass, uint64_t buffer, uint64_t offset) {
    note_buffer(pass, DISPATCH_INDIRECT, 0, buffer, offset, 0);
}

uint64_t bgpu_c_encoder_of(uint64_t pass) { return pass_of(pass)->encoder; }

void bgpu_c_noted(uint64_t pass, uint64_t *out) {
    out[0] = (uint64_t)(uintptr_t)pass_of(pass)->words;
    out[1] = pass_of(pass)->count;
}

int32_t bgpu_c_unneeded(uint64_t from, uint64_t *out) {
    Pass *pass = pass_of(from);
    while (pass->need_count) {
        uint32_t number = pass->needs[--pass->need_count];
        if (loosen(place_at(number), number, out)) return 1;
    }
    return 0;
}

void bgpu_c_pass_ends(uint64_t which) {
    Pass *pass = pass_of(which);
    atomic_fetch_sub_explicit(&held[PASS], 1, memory_order_relaxed);
    take(&passes_lock);
    pass->next = idle_passes;
    idle_passes = pass;
    give(&passes_lock);
}

typedef struct {
    const char *data;
    size_t length;
} Text;

void bgpu_c_text(const char *from, size_t length, Text *out) {
    out->data = NULL;
    out->length = length;
    if (length == 0) return;
    char *copy = grown(NULL, length);
    memcpy(copy, from, length);
    out->data = copy;
}

uint64_t bgpu_c_longs(const uint64_t *from, size_t count) {
    Text copy;
    bgpu_c_text((const char *)from, count * sizeof(uint64_t), &copy);
    return (uint64_t)(uintptr_t)copy.data;
}

uint64_t bgpu_c_words(const uint32_t *from, size_t count) {
    Text copy;
    bgpu_c_text((const char *)from, count * sizeof(uint32_t), &copy);
    return (uint64_t)(uintptr_t)copy.data;
}

void bgpu_c_copy(char *to, const char *from, size_t size) { if (size) memcpy(to, from, size); }

void bgpu_c_answer(uint64_t callback, uint32_t status, uint64_t device, const char *why, size_t length, uint64_t first, uint64_t second) {
    ((void (*)(uint32_t, uint64_t, Text, uint64_t, uint64_t))(uintptr_t)callback)(status, device, (Text){why, length}, first, second);
}

enum { LAST = 4 };
static Lock said_lock = UNLOCKED;
static Text said[LAST];

void bgpu_c_say(const char *error, size_t length) {
    char *line = grown(NULL, length + 1);
    size_t end = 0;
    for (size_t i = 0; i < length; i++) {
        int blank = error[i] == ' ' || (error[i] >= '\t' && error[i] <= '\r');
        if (!blank) line[end++] = error[i];
        else if (end && line[end - 1] != ' ') line[end++] = ' ';
    }
    if (end && line[end - 1] == ' ') end--;
    take(&said_lock);
    free((char *)said[0].data);
    memmove(said, said + 1, (LAST - 1) * sizeof(Text));
    said[LAST - 1] = (Text){line, end};
    give(&said_lock);
}

void bgpu_c_said(Text *out) {
    take(&said_lock);
    size_t all = 0;
    for (int i = 0; i < LAST; i++) all += said[i].data ? said[i].length + 2 : 0;
    char *text = all ? grown(NULL, all) : NULL;
    size_t end = 0;
    for (int i = 0; i < LAST; i++) {
        if (!said[i].data) continue;
        if (end) {
            memcpy(text + end, "; ", 2);
            end += 2;
        }
        memcpy(text + end, said[i].data, said[i].length);
        end += said[i].length;
    }
    give(&said_lock);
    *out = (Text){text, end};
}

#ifndef _WIN32
__attribute__((tls_model("global-dynamic")))
#endif
static _Thread_local struct { const char *call; uint32_t broken; int32_t is_lost, is_high, stood; } under_way;
static _Atomic int32_t height;
static _Atomic uint32_t broken;
static const char *_Atomic broken_in;

void bgpu_c_count_mistake(void) {
    if (!under_way.call) return;
    uint32_t before = under_way.broken;
    if (!under_way.is_lost && atomic_load_explicit(&broken, memory_order_acquire) == before) {
        atomic_store_explicit(&broken_in, under_way.call, memory_order_relaxed);
        atomic_compare_exchange_strong_explicit(&broken, &before, before + 1, memory_order_release, memory_order_relaxed);
    }
    under_way.call = NULL;
}

void bgpu_c_height(int32_t on) { atomic_store_explicit(&height, on ? standing() : 0, memory_order_release); }

void bgpu_c_stands_high(void) {
    int32_t level = atomic_load_explicit(&height, memory_order_acquire);
    if (level <= 0) return;
    under_way.stood = standing();
    under_way.is_high = under_way.stood < level && stand(level);
}

static void stands_as_before(void) {
    if (under_way.is_high) stand(under_way.stood);
    under_way.is_high = 0;
}

void bgpu_c_begins(const char *call) {
    stands_as_before();
    bgpu_c_count_mistake();
    under_way.call = call;
    under_way.broken = atomic_load_explicit(&broken, memory_order_acquire);
    under_way.is_lost = 0;
}

void bgpu_c_on_lost(void) { under_way.is_lost = 1; }

void bgpu_c_is_through(void) {
    stands_as_before();
    under_way.call = NULL;
}

uint32_t bgpu_c_broken(void) { return atomic_load_explicit(&broken, memory_order_acquire); }

void bgpu_c_broken_in(Text *out) {
    const char *call = atomic_load_explicit(&broken_in, memory_order_relaxed);
    bgpu_c_text(call ? call : "", call ? strlen(call) : 0, out);
}
