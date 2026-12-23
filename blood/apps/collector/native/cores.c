/* Keeps the reader off the processor core the game's thread runs on, both of its halves. As the Rust collector does with
 * Windows' CPU sets (collector-workers, cpu_sets.rs): a wish that Windows follows while there is another core to run on. */
#include "core.h"

enum { MOST = 64 };
#define NOBODY 0xffffffffu
static struct { uint8_t processor, core; ULONG id; } sets[MOST];
static u32 count, known;
static u32 kept_from = NOBODY;          /* the processor the reader was kept away from last */
static u32 confined;
_Atomic(u64) core_away_captures, core_away_failures;

/* Once, before the reader starts. More than 64 processors come in groups, and then the reader runs where it likes. */
void core_cores_read(void) {
    static __declspec(align(8)) uint8_t bytes[64 * 1024];
    ULONG length = 0;
    known = 1;
    if (GetActiveProcessorGroupCount() != 1 || !GetSystemCpuSetInformation((SYSTEM_CPU_SET_INFORMATION *)bytes, sizeof bytes, &length, NULL, 0)) return;
    for (ULONG at = 0; at + sizeof(SYSTEM_CPU_SET_INFORMATION) <= length && count < MOST;) {
        const SYSTEM_CPU_SET_INFORMATION *set = (const void *)(bytes + at);
        if (set->Size < sizeof *set) break;
        if (set->Type == CpuSetInformation) {
            sets[count].processor = set->CpuSet.LogicalProcessorIndex;
            sets[count].core = set->CpuSet.CoreIndex;
            sets[count++].id = set->CpuSet.Id;
        }
        at += set->Size;
    }
}
/* The processor this thread runs on now. */
u32 core_processor(void) { return known && count ? GetCurrentProcessorNumber() : NOBODY; }

/* On the reader's own thread, before it reads beside a game thread that runs on `processor`. A thread that waits for the
 * reader raises it, but leaves it where it is: one reader always finds a free core among the others. A capture with more
 * readers than those has to let them back (K17; `away_covers` in Rust). */
void core_keep_away(u32 processor) {
    ULONG others[MOST];
    ULONG n = 0;
    u32 core = NOBODY;  /* of the game's thread */
    if (processor != kept_from || !confined) {
        for (u32 i = 0; i < count; i++) if (sets[i].processor == processor) core = sets[i].core;
        for (u32 i = 0; i < count && core != NOBODY; i++) if (sets[i].core != core) others[n++] = sets[i].id;
        kept_from = processor;
        if (!SetThreadSelectedCpuSets(GetCurrentThread(), n ? others : NULL, n)) {
            atomic_fetch_add(&core_away_failures, 1);
            n = 0;
        }
        confined = n != 0;
    }
    if (confined) atomic_fetch_add(&core_away_captures, 1);
}
