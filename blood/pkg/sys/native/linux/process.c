/* What only Linux itself can say or do about threads, processors, processes and the heap. */
#define _GNU_SOURCE
#include <errno.h>
#include <malloc.h>
#include <poll.h>
#include <sched.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

/* Threads keep their level: lowering one needs no right, but raising it again would. */
int32_t sys_thread_level(void) { return 0; }
int32_t sys_thread_set_level(int32_t level) { (void)level; return 0; }
int32_t sys_process_set_background(int32_t background) { return !background || setpriority(PRIO_PROCESS, 0, 5) == 0; }
int32_t sys_process_background(void) { errno = 0; return getpriority(PRIO_PROCESS, 0) > 0 && !errno; }

/* The first 64 processors as bits, or 0 when there are others. */
static uint64_t affinity(pid_t pid) {
    cpu_set_t set;
    CPU_ZERO(&set);
    if (sched_getaffinity(pid, sizeof set, &set)) return 0;
    uint64_t mask = 0;
    for (int cpu = 0; cpu < CPU_SETSIZE; cpu++) {
        if (!CPU_ISSET(cpu, &set)) continue;
        if (cpu >= 64) return 0;
        mask |= (uint64_t)1 << cpu;
    }
    return mask;
}
/* `0-3,8` as bits, or 0. */
static uint64_t listed(const char *path) {
    char text[4096] = {0};
    FILE *file = fopen(path, "r");
    if (!file) return 0;
    size_t length = fread(text, 1, sizeof text - 1, file);
    fclose(file);
    text[length] = 0;
    uint64_t mask = 0;
    for (char *at = text; *at && *at != '\n';) {
        char *end;
        unsigned long first = strtoul(at, &end, 10), last = first;
        if (end == at) return 0;
        if (*end == '-') { at = end + 1; last = strtoul(at, &end, 10); if (end == at) return 0; }
        if (first > last || last >= 64) return 0;
        for (unsigned long cpu = first; cpu <= last; cpu++) mask |= (uint64_t)1 << cpu;
        at = *end == ',' ? end + 1 : end;
        if (at == end && *end && *end != '\n') return 0;
    }
    return mask;
}

int32_t sys_thread_processors(uint64_t *mask, uint32_t *group) { *group = 0; return (*mask = affinity(0)) != 0; }
int32_t sys_thread_set_processors(uint64_t mask, uint32_t group) {
    cpu_set_t set;
    CPU_ZERO(&set);
    for (int cpu = 0; cpu < 64; cpu++) if (mask >> cpu & 1) CPU_SET(cpu, &set);
    return !group && sched_setaffinity(0, sizeof set, &set) == 0;
}
uint64_t sys_process_processors(void) {
    uint64_t mask = affinity(getpid());
    if (mask) return mask;
    long count = sysconf(_SC_NPROCESSORS_ONLN);
    return count >= 64 ? UINT64_MAX : count > 0 ? ((uint64_t)1 << count) - 1 : 1;
}
int32_t sys_one_group(void) { return listed("/sys/devices/system/cpu/possible") != 0; }
uint64_t sys_cores(uint32_t group, uint64_t *masks, size_t room) {
    uint64_t count = 0;
    for (int cpu = 0; !group && cpu < 64; cpu++) {
        char path[96];
        snprintf(path, sizeof path, "/sys/devices/system/cpu/cpu%d/topology/core_cpus_list", cpu);
        uint64_t core = listed(path);
        if (!core) { snprintf(path, sizeof path, "/sys/devices/system/cpu/cpu%d/topology/thread_siblings_list", cpu); core = listed(path); }
        int known = !core;
        for (uint64_t i = 0; i < count; i++) known |= masks[i] == core;
        if (!known && count < room) masks[count++] = core;
    }
    return count;
}

static uint64_t field(const char *text, const char *name) {
    for (const char *line = text; line; line = strchr(line, '\n')) {
        line += *line == '\n';
        if (!strncmp(line, name, strlen(name))) return strtoull(line + strlen(name), NULL, 10) * 1024;
    }
    return 0;
}
static size_t read_all(const char *path, char *text, size_t room) {
    FILE *file = fopen(path, "r");
    if (!file) return 0;
    size_t length = fread(text, 1, room - 1, file);
    fclose(file);
    text[length] = 0;
    return length;
}
/* A process is its number and, above it, a descriptor that keeps the number from passing on. */
int32_t sys_process_memory(uint64_t process, uint64_t *out, size_t room) {
    char path[64], text[8192];
    if (process) snprintf(path, sizeof path, "/proc/%u/status", (uint32_t)process);
    else snprintf(path, sizeof path, "/proc/self/status");
    if (room < 4 || !read_all(path, text, sizeof text)) return 0;
    out[0] = out[3] = field(text, "RssAnon:");
    out[1] = field(text, "VmHWM:");
    out[2] = field(text, "VmRSS:");
    return 1;
}
uint64_t sys_available_memory(void) {
    char text[8192];
    return read_all("/proc/meminfo", text, sizeof text) ? field(text, "MemAvailable:") : 0;
}

static uint64_t clock_ns(clockid_t clock) {
    struct timespec time;
    return clock_gettime(clock, &time) ? 0 : (uint64_t)time.tv_sec * 1000000000u + (uint64_t)time.tv_nsec;
}
uint64_t sys_thread_ns(void) { return clock_ns(CLOCK_THREAD_CPUTIME_ID); }
uint64_t sys_process_ns(void) { return clock_ns(CLOCK_PROCESS_CPUTIME_ID); }
/* The clock above is fine enough. */
uint64_t sys_thread_cycles(void) { return 0; }
uint64_t sys_cycle_counter(void) { return 0; }

uint64_t sys_process_open(uint32_t pid, int32_t *gone) {
    long descriptor = syscall(SYS_pidfd_open, (pid_t)pid, 0);
    *gone = descriptor < 0 && errno == ESRCH;
    return descriptor < 0 ? 0 : ((uint64_t)descriptor + 1) << 32 | pid;
}
int32_t sys_process_alive(uint64_t process) {
    struct pollfd ended = {.fd = (int)(process >> 32) - 1, .events = POLLIN};
    return poll(&ended, 1, 0) != 1 || !(ended.revents & POLLIN);
}
void sys_process_close(uint64_t process) { close((int)(process >> 32) - 1); }

uint64_t sys_heap_committed(void) { struct mallinfo2 held = mallinfo2(); return held.arena + held.hblkhd; }
int32_t sys_heap_compact(void) { return malloc_trim(0); }
int32_t sys_heap_segmented(void) { return 0; }
