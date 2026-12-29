// Where a thread spends its time, for `play .. written`: another thread looks at it some thousand times a second and notes where it stands and who called it. Only while `cp_phase` says that somebody wants to know.
#ifndef _WIN32
#define _GNU_SOURCE
#endif
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
enum { DEEP = 48, ROOM = 1 << 23, EVERY_US = 100 };
static uint32_t *noted;
static volatile LONG phase, over;
static uint64_t used, lost;
static HANDLE looked_at, looker;
static uint64_t base, length;
static DWORD WINAPI look(void *unused) {
    (void)unused;
    LARGE_INTEGER ticks, then, now;
    QueryPerformanceFrequency(&ticks);
    LONGLONG every = ticks.QuadPart * EVERY_US / 1000000;
    QueryPerformanceCounter(&then);
    while (!over) {
        QueryPerformanceCounter(&now);
        if (!phase) { Sleep(0); then = now; continue; }
        if (now.QuadPart - then.QuadPart < every) { YieldProcessor(); continue; }
        then = now;
        if (used + DEEP + 2 > ROOM) { lost++; continue; }
        CONTEXT at;
        at.ContextFlags = CONTEXT_FULL;
        uint32_t stack[DEEP], deep = 0;
        if (SuspendThread(looked_at) == (DWORD)-1) continue;
        LONG in = phase;
        if (in && GetThreadContext(looked_at, &at)) {
            while (at.Rip && deep < DEEP) {
                stack[deep++] = at.Rip - base < length ? (uint32_t)(at.Rip - base) : 0;
                DWORD64 image;
                PRUNTIME_FUNCTION entry = RtlLookupFunctionEntry(at.Rip, &image, NULL);
                if (!entry) {
                    if (deep > 1) break;
                    at.Rip = *(DWORD64 *)at.Rsp;
                    at.Rsp += 8;
                    continue;
                }
                void *handler;
                DWORD64 frame;
                RtlVirtualUnwind(UNW_FLAG_NHANDLER, image, at.Rip, entry, &at, &handler, &frame, NULL);
            }
        }
        ResumeThread(looked_at);
        if (!deep) continue;
        noted[used++] = (uint32_t)in;
        noted[used++] = deep;
        memcpy(noted + used, stack, deep * sizeof *stack);
        used += deep;
    }
    return 0;
}
uint32_t cp_look_begin(void) {
    noted = malloc(ROOM * sizeof *noted);
    IMAGE_DOS_HEADER *image = (IMAGE_DOS_HEADER *)GetModuleHandleW(NULL);
    base = (uint64_t)image;
    length = ((IMAGE_NT_HEADERS *)(base + image->e_lfanew))->OptionalHeader.SizeOfImage;
    if (!noted || !DuplicateHandle(GetCurrentProcess(), GetCurrentThread(), GetCurrentProcess(), &looked_at, 0, FALSE, DUPLICATE_SAME_ACCESS)) return 0;
    looker = CreateThread(NULL, 0, look, NULL, 0, NULL);
    return looker != NULL;
}
void cp_phase(uint32_t now) { InterlockedExchange(&phase, (LONG)now); }
uint64_t cp_look_end(uint32_t *out, size_t room) {
    if (looker) {
        over = 1;
        WaitForSingleObject(looker, INFINITE);
        CloseHandle(looker);
        looker = NULL;
    }
    if (room >= used) memcpy(out, noted, used * sizeof *noted);
    return used;
}
// The processor's cycles of this thread.
uint64_t cp_cycles(void) { ULONG64 all = 0; QueryThreadCycleTime(GetCurrentThread(), &all); return all; }
#else
#include <time.h>
uint32_t cp_look_begin(void) { return 0; }
void cp_phase(uint32_t now) { (void)now; }
uint64_t cp_look_end(uint32_t *out, size_t room) { (void)out; (void)room; return 0; }
uint64_t cp_cycles(void) { struct timespec now; clock_gettime(CLOCK_THREAD_CPUTIME_ID, &now); return (uint64_t)now.tv_sec * 1000000000u + (uint64_t)now.tv_nsec; }
#endif
