// The collector's word (apps/collector/native/word.c) with a clock of its own: clang -O1 -DWIN32_LEAN_AND_MEAN -o word_test.exe word_test.c, then run it.
#include "../../collector/native/ledger.h"
#include <stdio.h>
static u64 clock_us;
static BOOL fake_counter(LARGE_INTEGER *t) { t->QuadPart = (LONGLONG)clock_us; return 1; }
static BOOL fake_frequency(LARGE_INTEGER *t) { t->QuadPart = 1000000; return 1; }
static uint8_t said[16];
static u32 written_times;
static BOOL fake_write(HANDLE file, const void *bytes, DWORD length, DWORD *count, OVERLAPPED *place) { (void)file; (void)place; memcpy(said, bytes, length); *count = length; written_times++; return 1; }
u64 core_held(u32 which) { return which == RESTS; }
static u32 waiting;
u32 core_waiting(void) { return waiting; }
#define QueryPerformanceCounter fake_counter
#define QueryPerformanceFrequency fake_frequency
#define GetTickCount64() (clock_us / 1000)
#define WriteFile fake_write
#include "../../collector/native/word.c"

enum { LOOKS_EVERY_US = 20000 };
static u64 next_look, looks, rested;
static void goes_on(u64 us) {
    for (u64 end = clock_us + us; clock_us < end;) {
        if (next_look <= clock_us) { core_word_looks(); looks++; rested += said[4]; next_look += LOOKS_EVERY_US; continue; }
        clock_us = next_look < end ? next_look : end;
    }
}
static void an_empty_batch(u64 us) { core_word_batch_begins(); goes_on(us); core_word_batch_ends(); }
static void an_hour(u64 us) { an_empty_batch(us); core_word_hour_over(); }
static int wrong;
static void expect(const char *what, u32 least, u32 most) {
    u32 share = looks ? (u32)(rested * 100 / looks) : 0;
    int is_right = share >= least && share <= most;
    printf("%s %s: the game rests at %u of 100 looks\n", is_right ? "ok   " : "WRONG", what, share);
    wrong += !is_right;
    looks = rested = 0;
}
int main(void) {
    clock_us = next_look = 1000000;
    goes_on(2000000); expect("before the first hour", 0, 0);
    for (int i = 0; i < 2000; i++) { an_hour(10000); goes_on(7600); } expect("1936 at full speed", 0, 0);
    for (int i = 0; i < 2000; i++) { an_hour(i % 24 ? 40000 : 90000); goes_on(i % 100 ? 12000 : 20000); } expect("the war at full speed", 0, 0);
    for (int i = 0; i < 1000; i++) { an_hour(90000); goes_on(36000); } expect("a slow computer at full speed", 0, 0);
    for (int i = 0; i < 1000; i++) { an_hour(10000); goes_on(7600); waiting = 1; goes_on(i % 24 ? 60000 : 900000); waiting = 0; } expect("full speed, and our gate holds the game up", 0, 0);
    for (int i = 0; i < 1000; i++) { an_hour(68000); goes_on(32000); } expect("speed 4 where the hour takes most of it", 0, 0);
    for (int i = 0; i < 1000; i++) { an_hour(18000); goes_on(20000); an_empty_batch(200); goes_on(61800); } expect("speed 4 with time left", 40, 75);
    for (int i = 0; i < 200; i++) { an_hour(18000); goes_on(482000); } expect("speed 2", 88, 96);
    looks = rested = written_times = 0;
    for (int i = 0; i < 1000; i++) { an_empty_batch(300); goes_on(16000); } expect("a pause with a batch in every frame", 99, 100);
    if (written_times > 20) { printf("WRONG written %u times in 16 seconds\n", written_times); wrong++; }
    goes_on(1000000); expect("a pause without any", 100, 100);
    for (int i = 0; i < 50; i++) { an_hour(10000); goes_on(7600); } expect("full speed again", 0, 3);
    core_word_loads(); goes_on(5000000); expect("a load", 0, 0);
    goes_on(55000000); looks = rested = 0; goes_on(1000000); expect("the main menu behind it", 100, 100);
    an_hour(10000); goes_on(1000000); expect("a pause behind it", 90, 100);
    printf("%d wrong\n", wrong);
    return wrong != 0;
}
