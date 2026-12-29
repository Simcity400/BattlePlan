#include "core.h"

enum { MOST = 64 };
static struct { uint8_t processor, core; ULONG id; } sets[MOST];
static u32 count, known;
static __declspec(thread) u32 kept_from = CORE_NOBODY;
static __declspec(thread) u32 confined;
_Atomic(u64) core_away_captures, core_away_failures;

// Only what the game may use: whoever holds it to four processors has a computer with four, for the game and for us.
void core_cores_read(void) {
    static __declspec(align(8)) uint8_t bytes[64 * 1024];
    ULONG length = 0;
    DWORD_PTR ours = 0, all = 0;
    if (known) return;
    known = 1;
    if (GetActiveProcessorGroupCount() != 1 || !GetSystemCpuSetInformation((SYSTEM_CPU_SET_INFORMATION *)bytes, sizeof bytes, &length, NULL, 0)) return;
    if (!GetProcessAffinityMask(GetCurrentProcess(), &ours, &all) || !ours) ours = all = ~(DWORD_PTR)0;
    for (ULONG at = 0; at + sizeof(SYSTEM_CPU_SET_INFORMATION) <= length && count < MOST;) {
        const SYSTEM_CPU_SET_INFORMATION *set = (const void *)(bytes + at);
        if (set->Size < sizeof *set) break;
        if (set->Type == CpuSetInformation && ours >> set->CpuSet.LogicalProcessorIndex & 1) {
            sets[count].processor = set->CpuSet.LogicalProcessorIndex;
            sets[count].core = set->CpuSet.CoreIndex;
            sets[count++].id = set->CpuSet.Id;
        }
        at += set->Size;
    }
}
static u32 core_of(u32 processor) {
    for (u32 i = 0; i < count; i++) if (sets[i].processor == processor) return sets[i].core;
    return CORE_NOBODY;
}
u32 core_cores(u32 *processors) {
    DWORD_PTR ours = 0, all = 0;
    u64 seen[4] = {0};
    u32 cores = 0;
    core_cores_read();
    *processors = 0;
    if (GetProcessAffinityMask(GetCurrentProcess(), &ours, &all)) for (; ours; ours &= ours - 1) ++*processors;
    if (!*processors) *processors = GetActiveProcessorCount(ALL_PROCESSOR_GROUPS);
    for (u32 i = 0; i < count; i++) {
        u64 bit = 1ull << sets[i].core % 64;
        if (!(seen[sets[i].core / 64] & bit)) cores++;
        seen[sets[i].core / 64] |= bit;
    }
    return cores;
}
u32 core_cores_cover(u32 processor, u32 threads) {
    u32 own = core_of(processor), others = 0;
    for (u32 i = 0; i < count && own != CORE_NOBODY; i++) others += sets[i].core != own;
    return others >= threads;
}
u32 core_processor(void) { return known && count ? GetCurrentProcessorNumber() : CORE_NOBODY; }

void core_keep_away(u32 processor) {
    ULONG others[MOST];
    ULONG n = 0;
    if (processor != kept_from || (!confined && processor != CORE_NOBODY)) {
        u32 core = core_of(processor);
        for (u32 i = 0; i < count && core != CORE_NOBODY; i++) if (sets[i].core != core) others[n++] = sets[i].id;
        kept_from = processor;
        if (!SetThreadSelectedCpuSets(GetCurrentThread(), n ? others : NULL, n)) {
            atomic_fetch_add(&core_away_failures, 1);
            n = 0;
        }
        confined = n != 0;
    }
}
static __declspec(thread) u32 was_away;
static u32 is_away(void) { return confined && core_of(GetCurrentProcessorNumber()) != core_of(kept_from); }
void core_read_away(void) {
    if (was_away || is_away()) atomic_fetch_add(&core_away_captures, 1);
    was_away = 0;
}
void core_may_go_anywhere(void) {
    was_away = is_away();
    core_keep_away(CORE_NOBODY);
}
