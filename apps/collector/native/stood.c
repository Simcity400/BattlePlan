#include "core.h"

enum { MOST_READERS = 64, ROOM = 8 << 20, PROCESSES_NOW = 5, THREADS_BEHIND = 256, MB = 1 << 20 };
typedef struct ThreadNow { LARGE_INTEGER kernel, user, created; ULONG waited; void *start; HANDLE process, thread; LONG priority, base; ULONG switches, state, reason; } ThreadNow;
typedef struct ProcessNow { ULONG next, threads; LARGE_INTEGER own_set; ULONG hard_faults, most_threads; LARGE_INTEGER cycles, created, user, kernel; USHORT length, room; WCHAR *name; LONG base; HANDLE process; } ProcessNow;
_Static_assert(sizeof(ThreadNow) == 80 && offsetof(ProcessNow, hard_faults) == 16 && offsetof(ProcessNow, process) == 80, "as Windows writes them");
LONG NTAPI NtQuerySystemInformation(ULONG what, void *out, ULONG room, ULONG *length);

typedef struct Reader { u32 thread, switches, state, reason, priority; } Reader;
typedef struct Moment { u64 idle, all, hard_faults, free_mb; u32 count; Reader readers[MOST_READERS]; } Moment;
static Moment halfway, at_the_end;
static _Atomic(u32) somebody_looks, is_known;

static u64 number_of(FILETIME time) { return (u64)time.dwHighDateTime << 32 | time.dwLowDateTime; }
static int look(Moment *out) {
    u32 ids[MOST_READERS], count = core_readers_list(ids, MOST_READERS);
    FILETIME idle, kernel, user;
    MEMORYSTATUSEX memory = {.dwLength = sizeof memory};
    uint8_t *all = VirtualAlloc(NULL, ROOM, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    ULONG length;
    *out = (Moment){0};
    if (!all) return 0;
    int found = NtQuerySystemInformation(PROCESSES_NOW, all, ROOM, &length) >= 0;
    for (const uint8_t *at = all; found;) {
        const ProcessNow *process = (const ProcessNow *)at;
        const ThreadNow *threads = (const ThreadNow *)(at + THREADS_BEHIND);
        if ((u64)process->process == GetCurrentProcessId()) {
            out->hard_faults = process->hard_faults;
            for (u32 i = 0; i < count; i++) for (u32 k = 0; k < process->threads; k++) if ((u64)threads[k].thread == ids[i])
                out->readers[out->count++] = (Reader){ids[i], threads[k].switches, threads[k].state, threads[k].reason, (u32)threads[k].priority};
            break;
        }
        if (!process->next) break;
        at += process->next;
    }
    VirtualFree(all, 0, MEM_RELEASE);
    if (GetSystemTimes(&idle, &kernel, &user)) { out->idle = number_of(idle); out->all = number_of(kernel) + number_of(user); }
    if (GlobalMemoryStatusEx(&memory)) out->free_mb = memory.ullAvailPhys / MB;
    return found;
}
void core_stands_halfway(void) {
    if (atomic_exchange(&somebody_looks, 1)) return;
    look(&halfway);
    atomic_store(&somebody_looks, 0);
}
void core_stood(void) {
    if (atomic_exchange(&somebody_looks, 1)) return;
    atomic_store(&is_known, (u32)look(&at_the_end));
    atomic_store(&somebody_looks, 0);
}
static u32 switches_before(u32 thread) {
    for (u32 i = 0; i < halfway.count; i++) if (halfway.readers[i].thread == thread) return halfway.readers[i].switches;
    return 0;
}
static char *puts_number(char *to, const char *name, u64 value) {
    char back[20];
    u32 n = 0;
    while (*name) *to++ = *name++;
    do back[n++] = (char)('0' + value % 10); while (value /= 10);
    while (n) *to++ = back[--n];
    return to;
}
void core_tell_what_stood(void) {
    char text[200], *to;
    if (!atomic_exchange(&is_known, 0) || atomic_exchange(&somebody_looks, 1)) return;
    const Moment *a = &halfway, *b = &at_the_end;
    u64 all = b->all - a->all, idle = b->idle - a->idle;
    to = puts_number(text, "hard_faults=", b->hard_faults - a->hard_faults);
    to = puts_number(to, " free_mb=", b->free_mb);
    to = puts_number(to, " busy_percent=", all > idle ? (all - idle) * 100 / all : 0);
    *to = 0;
    core_step("reading_stood ", text, -1);
    for (u32 i = 0; i < b->count; i++) {
        const Reader *r = &b->readers[i];
        to = puts_number(text, "thread=", r->thread);
        to = puts_number(to, " state=", r->state);
        to = puts_number(to, " reason=", r->reason);
        to = puts_number(to, " priority=", r->priority);
        to = puts_number(to, " switches=", r->switches - switches_before(r->thread));
        *to = 0;
        core_step("reading_stood ", text, -1);
    }
    atomic_store(&somebody_looks, 0);
}
