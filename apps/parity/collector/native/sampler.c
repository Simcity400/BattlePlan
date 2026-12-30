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
uint64_t cp_cycles(void) { ULONG64 all = 0; QueryThreadCycleTime(GetCurrentThread(), &all); return all; }
#else
#include <elf.h>
#include <linux/perf_event.h>
#include <pthread.h>
#include <sys/auxv.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>
enum { DEEP = 48, ROOM = 1 << 25, EVERY_NS = 50000, PAGES = 128, STACK = 6144 };
extern const char __executable_start[];
static struct { uint64_t from, to; } code[8];
static int codes;
static uint32_t *noted, phase;
static _Atomic(int) over;
static uint64_t used, base;
static int event = -1;
static struct perf_event_mmap_page *ring;
static pthread_t looker;
static int is_code(uint64_t at) {
    for (int i = 0; i < codes; i++) if (at >= code[i].from && at < code[i].to) return 1;
    return 0;
}
static int is_return(uint64_t at) {
    if (!is_code(at - 6)) return 0;
    const uint8_t *b = (const uint8_t *)at;
    return b[-5] == 0xe8 || (b[-2] == 0xff && (b[-1] & 0x38) == 0x10) || (b[-3] == 0xff && (b[-2] & 0x38) == 0x10) || (b[-4] == 0xff && (b[-3] & 0x38) == 0x10) || (b[-6] == 0xff && (b[-5] & 0x38) == 0x10);
}
static void takes_all(void) {
    static uint8_t one[STACK + 256];
    const uint8_t *data = (const uint8_t *)ring + 4096;
    uint64_t head = __atomic_load_n(&ring->data_head, __ATOMIC_ACQUIRE), tail = ring->data_tail, size = PAGES * 4096ull;
    while (tail < head) {
        struct perf_event_header h;
        for (size_t i = 0; i < sizeof h; i++) ((uint8_t *)&h)[i] = data[(tail + i) % size];
        for (size_t i = 0; i < h.size && i < sizeof one; i++) one[i] = data[(tail + i) % size];
        tail += h.size;
        if (h.type != PERF_RECORD_SAMPLE || used + DEEP + 2 > ROOM) continue;
        uint64_t at, length, word;
        memcpy(&at, one + 8, 8);
        memcpy(&length, one + 16, 8);
        uint32_t in = phase, deep = 1, *to = noted + used;
        if (!in) continue;
        to[0] = in;
        to[2] = is_code(at) ? (uint32_t)(at - base) : 0;
        for (uint64_t i = 0; i + 8 <= length && deep < DEEP; i += 8) {
            memcpy(&word, one + 24 + i, 8);
            if (is_return(word)) to[2 + deep++] = (uint32_t)(word - base);
        }
        to[1] = deep;
        used += deep + 2;
    }
    __atomic_store_n(&ring->data_tail, tail, __ATOMIC_RELEASE);
}
static void *look(void *unused) {
    (void)unused;
    while (!over) { takes_all(); usleep(500); }
    return NULL;
}
uint32_t cp_look_begin(void) {
    struct perf_event_attr how = {.type = PERF_TYPE_SOFTWARE, .size = sizeof how, .config = PERF_COUNT_SW_CPU_CLOCK, .sample_period = EVERY_NS, .sample_type = PERF_SAMPLE_IP | PERF_SAMPLE_STACK_USER,
        .disabled = 1, .exclude_kernel = 1, .exclude_hv = 1, .sample_stack_user = STACK};
    base = (uint64_t)__executable_start;
    const Elf64_Phdr *part = (const void *)getauxval(AT_PHDR);
    for (uint64_t i = 0; i < getauxval(AT_PHNUM) && codes < 8; i++) if (part[i].p_type == PT_LOAD && part[i].p_flags & PF_X) {
        code[codes].from = part[i].p_vaddr;
        code[codes++].to = part[i].p_vaddr + part[i].p_memsz;
    }
    noted = malloc(ROOM * sizeof *noted);
    event = (int)syscall(SYS_perf_event_open, &how, 0, -1, -1, 0);
    if (!noted || event < 0) { perror("perf_event_open"); return 0; }
    ring = mmap(NULL, (PAGES + 1) * 4096, PROT_READ | PROT_WRITE, MAP_SHARED, event, 0);
    if (ring == MAP_FAILED) { perror("perf ring"); return 0; }
    return pthread_create(&looker, NULL, look, NULL) == 0;
}
void cp_phase(uint32_t now) {
    if (event < 0) return;
    if (phase) { ioctl(event, PERF_EVENT_IOC_DISABLE, 0); while (__atomic_load_n(&ring->data_head, __ATOMIC_ACQUIRE) != __atomic_load_n(&ring->data_tail, __ATOMIC_ACQUIRE)) usleep(200); }
    phase = now;
    if (now) ioctl(event, PERF_EVENT_IOC_ENABLE, 0);
}
uint64_t cp_look_end(uint32_t *out, size_t room) {
    if (event >= 0) { over = 1; pthread_join(looker, NULL); close(event); event = -1; }
    if (room >= used && noted) memcpy(out, noted, used * sizeof *noted);
    return used;
}
uint64_t cp_cycles(void) { struct timespec now; clock_gettime(CLOCK_THREAD_CPUTIME_ID, &now); return (uint64_t)now.tv_sec * 1000000000u + (uint64_t)now.tv_nsec; }
#endif
