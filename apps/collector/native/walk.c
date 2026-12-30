#include "core.h"

static CONTEXT at;
static u64 *copy, room;
static u64 from, to, away, had_run;
static u64 steps, next_word;
static int own_priority = THREAD_PRIORITY_ERROR_RETURN;

static u64 copy_stack(HANDLE thread) {
    MEMORY_BASIC_INFORMATION stack;
    u64 words = 0;
    if (SuspendThread(thread) == (DWORD)-1) return 0;
    int own = GetThreadPriority(thread);
    int raised = own < THREAD_PRIORITY_TIME_CRITICAL && SetThreadPriority(thread, THREAD_PRIORITY_TIME_CRITICAL);
    at.ContextFlags = CONTEXT_CONTROL | CONTEXT_INTEGER;
    had_run = 0;
    if (GetThreadContext(thread, &at) && VirtualQuery((void *)at.Rsp, &stack, sizeof stack)) {
        from = at.Rsp;
        to = (u64)stack.BaseAddress + stack.RegionSize;
        words = (to - from) / 8;
        if (words <= room && !ReadProcessMemory(GetCurrentProcess(), (void *)from, copy, words * 8, NULL)) words = 0;
    }
    QueryThreadCycleTime(thread, &had_run);
    if (raised) SetThreadPriority(thread, own);
    ResumeThread(thread);
    return words;
}
static int has_room(u64 words) {
    if (words <= room) return 1;
    core_free(copy);
    room = words * 2;
    copy = core_zeroed(room * 8);
    if (!copy) room = 0;
    return copy != NULL;
}
static void into_copy(void) {
    for (DWORD64 *r = &at.Rax; r <= &at.R15; r++) if (*r >= from && *r < to) *r += away;
}

u32 core_walk(u64 thread) {
    u64 words;
    if (own_priority == THREAD_PRIORITY_ERROR_RETURN) {
        own_priority = GetThreadPriority(GetCurrentThread());
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    }
    while ((words = copy_stack((HANDLE)thread)) > room) if (!has_room(words)) return 0;
    away = (u64)copy - from;
    steps = next_word = 0;
    into_copy();
    return words != 0;
}
u64 core_walk_at(void) { return at.Rip; }
u64 core_walk_had_run(void) { return had_run; }
u32 core_has_run_since(u64 thread, u64 had) {
    u64 has = 0;
    return !QueryThreadCycleTime((HANDLE)thread, &has) || has != had || WaitForSingleObject((HANDLE)thread, 0) == WAIT_OBJECT_0;
}
int32_t sys_guarded(void (*what)(void *of), void *of, int (*refused)(const EXCEPTION_RECORD *fault, const void *of));
static void walk_step_run(void *of) {
    int *ok = of;
    DWORD64 base, frame;
    void *data;
    RUNTIME_FUNCTION *entry = RtlLookupFunctionEntry(at.Rip, &base, NULL);
    if (entry) RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, at.Rip, entry, &at, &data, &frame, NULL);
    else if (steps || !RtlPcToFileHeader((void *)at.Rip, &data)) { *ok = 0; return; }
    else { at.Rip = *(u64 *)at.Rsp; at.Rsp += 8; }
    *ok = 1;
}
static int walk_step_any(const EXCEPTION_RECORD *fault, const void *of) { (void)fault; (void)of; return EXCEPTION_EXECUTE_HANDLER; }
u32 core_walk_out(void) {
    if (at.Rsp < from + away || at.Rsp + 8 > to + away) return 0;
    int ok = 0;
    if (!sys_guarded(walk_step_run, &ok, walk_step_any) || !ok) return 0;
    steps++;
    into_copy();
    return 1;
}
LONG NTAPI NtQueryInformationThread(HANDLE thread, int what, void *out, ULONG size, ULONG *written);
u32 core_walk_stack(u64 thread) {
    struct { u64 status, teb, process, id, affinity, priorities; } basic;
    NT_TIB tib;
    if (NtQueryInformationThread((HANDLE)thread, 0, &basic, sizeof basic, NULL) < 0 || !ReadProcessMemory(GetCurrentProcess(), (void *)basic.teb, &tib, sizeof tib, NULL)) return 0;
    from = (u64)tib.StackLimit;
    to = (u64)tib.StackBase;
    next_word = 0;
    return from < to && has_room((to - from) / 8) && ReadProcessMemory(GetCurrentProcess(), (void *)from, copy, to - from, NULL);
}
u32 core_walk_word(u64 *word) {
    if (next_word == (to - from) / 8) return 0;
    *word = copy[next_word++];
    return 1;
}
void core_walk_ends(void) {
    core_free(copy);
    copy = NULL;
    room = 0;
    if (own_priority != THREAD_PRIORITY_ERROR_RETURN) SetThreadPriority(GetCurrentThread(), own_priority);
    own_priority = THREAD_PRIORITY_ERROR_RETURN;
}
