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
int32_t sys_process_give_way(int32_t yes) { (void)yes; return 0; }
void sys_process_raise_drivers(int32_t level) { (void)level; }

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

uint64_t sys_process_kb_field(const char *text, const char *name) {
    size_t width = strlen(name);
    for (const char *line = text; line; line = strchr(line, '\n')) {
        line += *line == '\n';
        if (strncmp(line, name, width)) continue;
        const char *at = line + width;
        while (*at == ' ' || *at == '\t') at++;
        const uint64_t limit = UINT64_MAX / 1024;
        uint64_t kb = 0;
        while (*at >= '0' && *at <= '9') {
            uint64_t digit = (uint64_t)(*at++ - '0');
            if (kb > (limit - digit) / 10) return 0;
            kb = kb * 10 + digit;
        }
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
    out[0] = out[3] = sys_process_kb_field(text, "RssAnon:");
    out[1] = sys_process_kb_field(text, "VmHWM:");
    out[2] = sys_process_kb_field(text, "VmRSS:");
    return 1;
}
uint64_t sys_available_memory(void) {
    char text[8192];
    return read_all("/proc/meminfo", text, sizeof text) ? sys_process_kb_field(text, "MemAvailable:") : 0;
}
static int32_t memory_short(const char *meminfo, FILE *zones, uint64_t page) {
    if (!zones) return 0;
    char *line = NULL;
    size_t room = 0;
    uint64_t low = 0;
    while (getline(&line, &room, zones) >= 0) {
        const char *field = line + strspn(line, " \t");
        if (!strncmp(field, "low", 3) && (field[3] == ' ' || field[3] == '\t')) {
            low += strtoull(field + 3, NULL, 10);
        }
    }
    free(line);
    int complete = feof(zones) && !ferror(zones);
    fclose(zones);
    return complete && low && strstr(meminfo, "MemAvailable:") && sys_process_kb_field(meminfo, "MemAvailable:") <= low * page;
}
int32_t sys_memory_short_in(const char *meminfo, const char *zones, uint64_t page) {
    return memory_short(meminfo, fmemopen((void *)zones, strlen(zones), "r"), page);
}
int32_t sys_memory_is_short(void) {
    char meminfo[8192];
    long page = sysconf(_SC_PAGESIZE);
    if (page <= 0 || !read_all("/proc/meminfo", meminfo, sizeof meminfo)) return 0;
    return memory_short(meminfo, fopen("/proc/zoneinfo", "r"), (uint64_t)page);
}
/* Linux promises more than it has, so what is there counts. */
int32_t sys_memory_fits(uint64_t bytes) {
    uint64_t there = sys_available_memory();
    return there == 0 || bytes <= there;
}

static uint64_t clock_ns(clockid_t clock) {
    struct timespec time;
    return clock_gettime(clock, &time) ? 0 : (uint64_t)time.tv_sec * 1000000000u + (uint64_t)time.tv_nsec;
}
uint64_t sys_thread_ns(void) { return clock_ns(CLOCK_THREAD_CPUTIME_ID); }
// Linux lets no program of a user go before the others.
void sys_process_hasten(int32_t on) { (void)on; }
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
// How long another process has computed, and how many bytes it has read and written, pipes included.
int32_t sys_process_work(uint32_t pid, uint64_t *out, size_t room) {
    char path[64], text[8192];
    snprintf(path, sizeof path, "/proc/%u/stat", pid);
    if (room < 2 || !read_all(path, text, sizeof text)) return 0;
    // The name before the last bracket may hold blanks and brackets of its own.
    const char *rest = strrchr(text, ')');
    unsigned long long user, kernel;
    if (!rest || sscanf(rest + 1, " %*c %*d %*d %*d %*d %*d %*u %*u %*u %*u %*u %llu %llu", &user, &kernel) != 2) return 0;
    long ticks = sysconf(_SC_CLK_TCK);
    out[0] = (user + kernel) * (1000000000u / (uint64_t)(ticks > 0 ? ticks : 100));
    snprintf(path, sizeof path, "/proc/%u/io", pid);
    out[1] = read_all(path, text, sizeof text) ? (sys_process_kb_field(text, "rchar:") + sys_process_kb_field(text, "wchar:")) / 1024 : 0;
    return 1;
}
void sys_process_close(uint64_t process) { close((int)(process >> 32) - 1); }

uint64_t sys_heap_committed(void) { struct mallinfo2 held = mallinfo2(); return held.arena + held.hblkhd; }
int32_t sys_heap_segmented(void) { return 0; }
void sys_heap_return_kept(void) {}

int32_t sys_console_reaches(int32_t is_err) { (void)is_err; return 1; }
int32_t sys_console_attach(void) { return 0; }

uint64_t sys_process_command_line_utf16(uint16_t *out, size_t room) { (void)out; (void)room; return 0; }
uint64_t sys_process_cmdline_bytes(uint8_t *out, size_t room) {
    FILE *file = fopen("/proc/self/cmdline", "rb");
    if (!file) return 0;
    uint8_t chunk[4096];
    uint64_t total = 0;
    for (;;) {
        size_t n = fread(chunk, 1, sizeof chunk, file);
        if (n == 0) break;
        if (out && total < room) {
            size_t space = room - (size_t)total;
            size_t copy = n < space ? n : space;
            memcpy(out + total, chunk, copy);
        }
        total += (uint64_t)n;
    }
    fclose(file);
    return total;
}
