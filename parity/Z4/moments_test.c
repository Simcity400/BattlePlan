// Run on Linux, from blood/parity/Z4:
// clang -std=c17 -O1 -ffunction-sections -Wl,--gc-sections -pthread moments_test.c -o moments
// The real count of the game's waits, told waits of known length by four threads while a reader names the hours.
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <pthread.h>
#include <stdio.h>
#include "../../apps/collector_linux/native/moments.c"

enum { THREADS = 4, DAYS = 3, TICK = 10 };
static u64 clock_now = 1000;
BOOL QueryPerformanceCounter(LARGE_INTEGER *t) { t->QuadPart = (i64)++clock_now; return 1; }
BOOL QueryPerformanceFrequency(LARGE_INTEGER *t) { t->QuadPart = 10000000; return 1; }
static int bad;
static void is(const char *what, u64 found, u64 wanted) { if (found != wanted) { printf("NOT %s: %llu and not %llu\n", what, (unsigned long long)found, (unsigned long long)wanted); bad = 1; } }

static u32 of_day;
// In each hour of the day as many waits as its number and one more, each that many ticks long.
static void *waits_of_a_thread(void *unused) {
    (void)unused;
    for (u32 i = 0; i <= of_day; i++) core_moment_waited(1000, 1000 + TICK * (of_day + 1));
    return NULL;
}
int main(void) {
    Moments m;
    core_moment_waited(1000, 1500); // nobody has read an hour yet
    for (i64 hour = 60791040; hour < 60791040 + DAYS * 24; hour++) { // the first is a midnight
        pthread_t all[THREADS];
        of_day = (u32)(hour % 24);
        core_moment_shut();
        core_moment_of(hour, 0);
        core_moment_read();
        for (u32 i = 0; i < THREADS; i++) pthread_create(&all[i], NULL, waits_of_a_thread, NULL);
        for (u32 i = 0; i < THREADS; i++) pthread_join(all[i], NULL);
    }
    core_moment_of(NO_HOUR, 1); // the first world of a game that is loading
    core_moment_waited(1000, 1700);
    core_moments_report(&m);
    u64 count = 0, ticks = 0, by_length = 0, by_cause = 0;
    for (u32 h = 0; h < 24; h++) {
        char name[32];
        snprintf(name, sizeof name, "the waits of %u:00", h);
        is(name, m.waits_at[h], THREADS * DAYS * (h + 1));
        is("their length", m.waited_at[h], (u64)THREADS * DAYS * (h + 1) * TICK * (h + 1));
        count += m.waits_at[h];
        ticks += m.waited_at[h];
    }
    for (u32 i = 0; i < LENGTHS; i++) by_length += m.waits[i];
    for (u32 i = 0; i < CAUSES; i++) by_cause += m.waited[i];
    is("all waits but those without an hour", by_length, count + 2);
    is("the same time by its causes", by_cause, ticks + 500 + 700);
    puts(bad ? "FAIL" : "ok");
    return bad;
}
