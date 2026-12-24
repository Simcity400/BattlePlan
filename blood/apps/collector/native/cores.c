#include "core.h"

enum { MOST = 64 };
#define NOBODY 0xffffffffu
static struct { uint8_t processor, core; ULONG id; } sets[MOST];
static u32 count, known;
static u32 kept_from = NOBODY;
static u32 confined;
_Atomic(u64) core_away_captures, core_away_failures;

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
u32 core_processor(void) { return known && count ? GetCurrentProcessorNumber() : NOBODY; }

void core_keep_away(u32 processor) {
    ULONG others[MOST];
    ULONG n = 0;
    u32 core = NOBODY;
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
}
void core_read_away(void) { if (confined) atomic_fetch_add(&core_away_captures, 1); }
