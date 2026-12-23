/* The way out of another thread's stack, frame by frame. The thread stands still only while its registers and its stack
 * are copied; Windows then unwinds the copy. So nobody waits here for a lock that a stopped thread holds. Only the
 * collector's own thread walks, one stack at a time. */
#include "core.h"

static CONTEXT at;                 /* its registers; those that point into the stack point into the copy */
static u64 *copy, room;            /* in words */
static u64 from, to, away;         /* the stack itself, and how far the copy lies from it */
static u64 steps, next_word;

/* Answers how many words the stack has. Beyond `room` nothing was copied. */
static u64 copy_stack(HANDLE thread) {
    MEMORY_BASIC_INFORMATION stack;
    u64 words = 0;
    /* While the thread stands still on our account, no other program should get our core. */
    int priority = GetThreadPriority(GetCurrentThread());
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    if (SuspendThread(thread) == (DWORD)-1) { SetThreadPriority(GetCurrentThread(), priority); return 0; }
    at.ContextFlags = CONTEXT_CONTROL | CONTEXT_INTEGER;
    if (GetThreadContext(thread, &at) && VirtualQuery((void *)at.Rsp, &stack, sizeof stack)) {
        from = at.Rsp;
        to = (u64)stack.BaseAddress + stack.RegionSize;
        words = (to - from) / 8;
        if (words <= room && !ReadProcessMemory(GetCurrentProcess(), (void *)from, copy, words * 8, NULL)) words = 0;
    }
    ResumeThread(thread);
    SetThreadPriority(GetCurrentThread(), priority);
    return words;
}
static void into_copy(void) {
    for (DWORD64 *r = &at.Rax; r <= &at.R15; r++) if (*r >= from && *r < to) *r += away;
}

/* Copies a thread's stack. Answers 0 if that can't be done, as when the thread has ended. */
u32 core_walk(u64 thread) {
    u64 words;
    while ((words = copy_stack((HANDLE)thread)) > room) {
        core_free(copy);
        room = words * 2;
        if (!(copy = core_zeroed(room * 8))) { room = 0; return 0; }
    }
    away = (u64)copy - from;
    steps = next_word = 0;
    into_copy();
    return words != 0;
}
/* Where the thread stands or, after a step, where that frame returns to. 0 behind the thread's first frame. */
u64 core_walk_at(void) { return at.Rip; }
/* Goes one frame further out. Answers 0 if it can't tell for certain where that is. A function without unwind data
 * calls nobody and leaves the stack alone, so it can only be the first frame, and only in a program or library: of
 * generated code nobody knows what it has pushed. */
u32 core_walk_out(void) {
    if (at.Rsp < from + away || at.Rsp + 8 > to + away) return 0;
    __try {
        DWORD64 base, frame;
        void *data;
        RUNTIME_FUNCTION *entry = RtlLookupFunctionEntry(at.Rip, &base, NULL);
        if (entry) RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, at.Rip, entry, &at, &data, &frame, NULL);
        else if (steps || !RtlPcToFileHeader((void *)at.Rip, &data)) return 0;
        else { at.Rip = *(u64 *)at.Rsp; at.Rsp += 8; }
    } __except (EXCEPTION_EXECUTE_HANDLER) { return 0; }
    steps++;
    into_copy();
    return 1;
}
/* Every word of the stack, one after the other. Answers 0 behind the last. */
u32 core_walk_word(u64 *word) {
    if (next_word == (to - from) / 8) return 0;
    *word = copy[next_word++];
    return 1;
}
void core_walk_ends(void) { core_free(copy); copy = NULL; room = 0; }
