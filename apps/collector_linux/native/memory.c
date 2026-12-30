#include "linux.h"
#include <stdlib.h>

__declspec(thread) u64 core_refused_bytes;
__declspec(thread) u32 core_refused_while_running;
_Atomic(u32) core_was_refused;
void *core_zeroed(size_t size) {
    void *block = calloc(1, size);
    if (block) return block;
    if (!core_refused_bytes) core_refused_while_running = !atomic_load(&core_stopped);
    core_refused_bytes = size ? size : 1;
    atomic_store(&core_was_refused, 1);
    core_reading_refused(core_refused_bytes);
    return NULL;
}
void core_free(void *block) { free(block); }
