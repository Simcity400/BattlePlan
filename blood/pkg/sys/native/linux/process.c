#define _GNU_SOURCE
#include <errno.h>
#include <malloc.h>
#include <poll.h>
#include <sched.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

int32_t sys_thread_level(void) { return 0; }
uint32_t sys_thread_set_level(int32_t level) { (void)level; return 0; }

uint64_t sys_process_processors(void) {
    cpu_set_t set;
    CPU_ZERO(&set);
    uint64_t mask = 0;
    if (!sched_getaffinity(getpid(), sizeof set, &set)) {
        int beyond = 0;
        for (int cpu = 0; cpu < CPU_SETSIZE; cpu++) {
            if (!CPU_ISSET(cpu, &set)) continue;
            if (cpu < 64) mask |= (uint64_t)1 << cpu;
            else beyond = 1;
        }
        if (mask && !beyond) return mask;
    }
    long count = sysconf(_SC_NPROCESSORS_ONLN);
    return count >= 64 ? UINT64_MAX : count > 0 ? ((uint64_t)1 << count) - 1 : 1;
}

static uint64_t field(const char *text, const char *name) {
    size_t width = strlen(name);
    for (const char *line = text; line; line = strchr(line, '\n')) {
        line += *line == '\n';
        if (strncmp(line, name, width)) continue;
        const char *at = line + width;
        while (*at == ' ' || *at == '\t') at++;
        uint64_t kb = 0;
        while (*at >= '0' && *at <= '9') kb = kb * 10 + (uint64_t)(*at++ - '0');
        return kb * 1024;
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
int32_t sys_heap_segmented(void) { return 0; }
void sys_heap_return_kept(void) {}
