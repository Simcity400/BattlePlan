#include <stddef.h>
#include <stdint.h>

int32_t gate_machine_ns(uint64_t *out, size_t room);
uint64_t gate_process_age_ns(void);

#ifdef _WIN32
#include <windows.h>

static uint64_t ns(FILETIME time) { return ((uint64_t)time.dwHighDateTime << 32 | time.dwLowDateTime) * 100; }

int32_t gate_machine_ns(uint64_t *out, size_t room) {
    FILETIME idle, kernel, user;
    if (room < 2 || !GetSystemTimes(&idle, &kernel, &user)) return 0;
    uint64_t all = ns(kernel) + ns(user), rested = ns(idle);
    out[0] = all > rested ? all - rested : 0;
    out[1] = all;
    return 1;
}

uint64_t gate_process_age_ns(void) {
    FILETIME created, exited, kernel, user, now;
    if (!GetProcessTimes(GetCurrentProcess(), &created, &exited, &kernel, &user)) return 0;
    GetSystemTimePreciseAsFileTime(&now);
    return ns(now) > ns(created) ? ns(now) - ns(created) : 0;
}
#else
int32_t gate_machine_ns(uint64_t *out, size_t room) {
    (void)out, (void)room;
    return 0;
}

uint64_t gate_process_age_ns(void) { return 0; }
#endif
