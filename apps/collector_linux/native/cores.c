#include "linux.h"
#include <sched.h>
#include <unistd.h>

static u32 processors, cores;
_Atomic(u64) core_away_captures, core_away_failures;

static int first_of_core(int processor) {
    char path[96];
    char text[32];
    snprintf(path, sizeof path, "/sys/devices/system/cpu/cpu%d/topology/thread_siblings_list", processor);
    FILE *file = fopen(path, "re");
    if (!file) return -1;
    const char *at = fgets(text, sizeof text, file), *digits = at;
    uint64_t first = at ? system_number(&at) : 0;
    fclose(file);
    return at > digits && first < CPU_SETSIZE ? (int)first : -1;
}
void core_cores_read(void) {
    cpu_set_t ours, seen;
    CPU_ZERO(&seen);
    processors = cores = 0;
    if (sched_getaffinity(0, sizeof ours, &ours)) { processors = (u32)sysconf(_SC_NPROCESSORS_ONLN); return; }
    processors = (u32)CPU_COUNT(&ours);
    for (int i = 0; i < CPU_SETSIZE; i++) {
        if (!CPU_ISSET(i, &ours)) continue;
        int first = first_of_core(i);
        if (first < 0) { cores = 0; return; }
        cores += !CPU_ISSET(first, &seen);
        CPU_SET(first, &seen);
    }
}
u32 core_cores(u32 *count) {
    core_cores_read();
    *count = processors;
    return cores;
}
u32 core_cores_cover(u32 processor, u32 threads) { (void)processor; (void)threads; return 1; }
u32 core_processor(void) { return CORE_NOBODY; }
void core_keep_away(u32 processor) { (void)processor; }
void core_read_away(void) {}
void core_may_go_anywhere(void) {}

DWORD core_two_ticks(void) { enum { AS_ON_WINDOWS = 32 }; return AS_ON_WINDOWS; }
