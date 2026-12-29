#include "linux.h"

static struct { _Atomic(u32) is_armed; _Atomic(i64) passes; } places[PLACES];
void core_rehearse(u32 place, u32 what, i64 pass) {
    atomic_store(&places[place].passes, pass);
    atomic_store(&places[place].is_armed, what);
}
u32 core_reach(u32 place) { return atomic_load(&places[place].is_armed) && atomic_fetch_sub(&places[place].passes, 1) == 1; }

// Nobody here leaves a world unread.
u32 core_leaves_world(u64 world) { (void)world; return 0; }

u32 core_native_open(u32 which, const uint8_t *path, size_t length, u32 empties, u32 adds);
u32 core_rehearse_open(const uint8_t *path, size_t length) { return core_native_open(RECORDING, path, length, 1, 0); }

static __declspec(thread) const char *asked;
void core_asking(const char *what) { asked = what; }
void core_touches(void) {
    if (!core_own || core_phase == P_ACQUISITION || atomic_load(&core_own->inside) || !atomic_load(&core_watching)) return;
    core_stop(FAILED, asked, "it touches a watch without waiting at the gate");
}
void core_compares(void) {}
void core_helps(void) {}
