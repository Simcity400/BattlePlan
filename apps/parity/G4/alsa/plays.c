/* Plays through native/sound_os.c as the player does: never more than 60 ms ahead, a sound of 0.5 s, a pause, and one of 20 ms. Says how it went. With a file, loud, and what was put in goes there;
 * without one so faintly that nobody hears it, for a real device:
 *     clang -std=c17 plays.c ../../../../pkg/window/native/sound_os.c -lole32 -o plays.exe */
#ifndef _WIN32
#define _POSIX_C_SOURCE 200809L
#endif
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#ifdef _WIN32
#include <windows.h>
#endif

uint64_t window_sound_begin(uint32_t *, uint32_t *, uint32_t *, char *);
bool window_sound_start(uint64_t, uint32_t *, char *);
void window_sound_name(uint64_t, char *);
int64_t window_sound_write(uint64_t, const float *, uint64_t, char *);
uint64_t window_sound_waiting(uint64_t);
bool window_sound_lost(uint64_t);
void window_sound_close(uint64_t);

#ifdef _WIN32
static double now(void) { LARGE_INTEGER f, n; QueryPerformanceFrequency(&f); QueryPerformanceCounter(&n); return (double)n.QuadPart / f.QuadPart; }
static void rest(void) { Sleep(2); }
#else
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec / 1e9; }
static void rest(void) { struct timespec t = {0, 2000000}; nanosleep(&t, NULL); }
#endif
static uint32_t rate, channels, is_s16;
static float loudness = 2.4f;
static uint32_t noise = 0x12345678;
/* Seconds until it was played, or -1. */
static double play(uint64_t at, uint64_t frames, FILE *put, char *why) {
    double since = now();
    while (frames > 0 || window_sound_waiting(at) > 0) {
        if (now() - since > 3 || window_sound_lost(at)) return -1;
        if (frames == 0 || window_sound_waiting(at) >= rate * 6 / 100) { rest(); continue; }
        float block[1024 * 8];
        uint64_t count = frames < 1024 ? frames : 1024, from = 0;
        for (uint64_t i = 0; i < count * channels; i++) {
            noise ^= noise << 13; noise ^= noise >> 17; noise ^= noise << 5;
            block[i] = ((float)noise / 4294967296.0f - 0.5f) * loudness;
            float scaled = block[i] * 32768.0f;
            int16_t whole = scaled > 32767.0f ? 32767 : scaled < -32768.0f ? -32768 : (int16_t)scaled;
            if (!put) continue;
            if (is_s16) fwrite(&whole, 2, 1, put); else fwrite(&block[i], 4, 1, put);
        }
        while (from < count) {
            int64_t took = window_sound_write(at, block + from * channels, count - from, why);
            if (took < 0) return -1;
            from += took;
            if (took == 0) rest();
        }
        frames -= count;
    }
    return now() - since;
}
int main(int count, char **given) {
    char why[256] = "", name[256];
    if (count == 1) loudness = 0.00001f;
    uint64_t at = window_sound_begin(&rate, &channels, &is_s16, why);
    if (!at || !window_sound_start(at, &is_s16, why)) { printf("refused: %s\n", why); if (at) window_sound_close(at); return 1; }
    if (channels > 8) return 1;
    window_sound_name(at, name);
    printf("%s | %u Hz %u channels %s\n", name, rate, channels, is_s16 ? "S16" : "F32");
    FILE *put = count > 1 ? fopen(given[1], "wb") : NULL;
    double first = play(at, rate / 2, put, why);
    for (int i = 0; i < 50; i++) rest();
    double second = first < 0 ? -1 : play(at, rate / 50, put, why);
    if (put) fclose(put);
    bool lost = window_sound_lost(at);
    window_sound_close(at);
    if (lost) { printf("lost: %s\n", why); return 2; }
    bool in_time = first > 0.45 && first < 0.75 && second > 0.015 && second < 0.2;
    printf(in_time ? "played in time\n" : "NOT in time: %.3f and %.3f s\n", first, second);
    return in_time ? 0 : 3;
}
