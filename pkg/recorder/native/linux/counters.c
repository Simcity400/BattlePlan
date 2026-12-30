#define _GNU_SOURCE
#include <errno.h>
#include <signal.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/statvfs.h>
#include <time.h>

uint64_t recorder_counter(void) {
    struct timespec now;
    return clock_gettime(CLOCK_MONOTONIC, &now) ? 0 : (uint64_t)now.tv_sec * 10000000u + (uint64_t)now.tv_nsec / 100u;
}

uint32_t recorder_processors(uint64_t *times) {
    unsigned long long user = 0, nice = 0, kernel = 0, idle = 0, waiting = 0, hard = 0, soft = 0, stolen = 0;
    FILE *file = fopen("/proc/stat", "re");
    if (!file) return 0;
    int count = fscanf(file, "cpu %llu %llu %llu %llu %llu %llu %llu %llu", &user, &nice, &kernel, &idle, &waiting, &hard, &soft, &stolen);
    fclose(file);
    if (count != 8) return 0;
    times[0] = idle + waiting;
    times[1] = user + nice + kernel + idle + waiting + hard + soft + stolen;
    return 1;
}

uint64_t recorder_free_space(const uint8_t *folder, size_t length) {
    char path[4096];
    struct statvfs found;
    if (length >= sizeof path) return UINT64_MAX;
    memcpy(path, folder, length);
    path[length] = 0;
    return statvfs(path, &found) ? UINT64_MAX : (uint64_t)found.f_bavail * found.f_frsize;
}

static const int ends[] = {SIGINT, SIGTERM, SIGHUP};
static _Atomic uint32_t asked;
static void asks(int number) { (void)number; atomic_store(&asked, 1); }

static uint32_t handle_ends(void (*handler)(int)) {
    struct sigaction on = {.sa_handler = handler, .sa_flags = SA_RESTART};
    sigemptyset(&on.sa_mask);
    for (size_t i = 0; i < sizeof ends / sizeof *ends; i++) if (sigaction(ends[i], &on, NULL)) return (uint32_t)errno;
    return signal(SIGPIPE, SIG_IGN) == SIG_ERR ? (uint32_t)errno : 0;
}

uint32_t recorder_listen(void) { return handle_ends(asks); }
uint32_t recorder_heard(void) { return atomic_load(&asked); }
uint32_t recorder_stays(void) { return handle_ends(SIG_IGN); }
