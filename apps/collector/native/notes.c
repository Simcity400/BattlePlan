#include "core.h"

enum { CHUNK = 0x8000, SLACK = 0x1000, NEAR_SLOTS = 64, NEAR_AT = 0x1480, KEPT_SPARE = 256, LIE_READY = 16, MANY = 64, VOIDS_KEPT = 256 };
#define BY_SHELL (1ull << 63)
#define BY_NO_WRITER (1ull << 62)
typedef struct Chunk { struct Chunk *next; u64 end; u32 thread; } Chunk;
_Static_assert(sizeof(Chunk) <= 64, "the first note begins behind the head");

#if defined(_WIN32) && !defined(__clang__)
WIN_TLS_STORAGE_GLOBAL(core_cursor, 8, ".quad 0")
WIN_TLS_PTR(u64, core_cursor)
#define core_cursor (*win_tls_at_core_cursor())
#else
__declspec(thread) u64 core_cursor;
#endif
#ifdef _WIN32
extern ULONG _tls_index;
#endif
static DWORD slot = TLS_OUT_OF_INDEXES;
static u32 near_at, short_way;
static SRWLOCK spare_lock = SRWLOCK_INIT;
static Chunk *spare;
static u32 spare_count;
static _Atomic(u64) faults, written_short, written_long, chunks_made;
static _Atomic(u32) more_chunks;
static u32 is_steady;
static _Atomic(u64) noted[FAMILIES];

u64 core_clock(void) {
    LARGE_INTEGER t;
    if (is_steady) return __rdtsc();
    QueryPerformanceCounter(&t);
    return (u64)t.QuadPart;
}
u64 core_clock_alone(void) {
    u64 before = core_clock(), clock = before;
    if (is_steady) return clock;
    while (clock == before) clock = core_clock();
    while (core_clock() == clock) _mm_pause();
    return clock;
}
static int has_steady_clock(void) {
    static const u32 highest = 0x80000000, power = 0x80000007;
    enum { STEADY = 1 << 8 };
    int words[4];
    __cpuid(words, (int)highest);
    if ((u32)words[0] < power) return 0;
    __cpuid(words, (int)power);
    return (words[3] & STEADY) != 0;
}

enum { NOTE_HOOK, NOTE_CALLER, NOTE_ARGUMENTS };
static u64 cursor(void) {
    if (!near_at) return core_cursor;
    u64 at;
    __asm__ volatile("movq %%gs:(%1), %0" : "=r"(at) : "r"((u64)near_at) : "memory");
    return at;
}
static SRWLOCK pausing = SRWLOCK_INIT;
static _Atomic(u32) batches_open;
static u32 has_due;
#if defined(_WIN32) && !defined(__clang__)
static inline u64 read_gs_64(u32 off) {
    u64 v;
    __asm__ volatile("movq %%gs:(%1), %0" : "=r"(v) : "r"((u64)off) : "memory");
    return v;
}
#endif
void core_cursor_is(Thread *t) {
#if defined(_WIN32) && !defined(__clang__)
    t->cursor_at = near_at ? (volatile LONG64 *)(read_gs_64(0x30) + near_at) : (volatile LONG64 *)&core_cursor;
#else
    t->cursor_at = near_at ? (volatile LONG64 *)((u64)NtCurrentTeb() + near_at) : (volatile LONG64 *)&core_cursor;
#endif
}
void core_cursor_goes(Thread *t) {
    AcquireSRWLockExclusive(&pausing);
    t->cursor_at = NULL;
    ReleaseSRWLockExclusive(&pausing);
}
static COLLECTOR_NOINLINE u64 close_cursor(Thread *t) {
    u64 at;
    while ((at = (u64)*t->cursor_at)) {
        atomic_store(&t->paused_at, at);
        if ((u64)InterlockedCompareExchange64(t->cursor_at, 0, (LONG64)at) == at) break;
    }
    return at;
}
#ifdef _WIN32
int32_t sys_guarded(void (*what)(void *of), void *of, int (*refused)(const EXCEPTION_RECORD *fault, const void *of));
typedef struct { Thread *thread; u64 at; } PauseCursor;
static void pause_cursor_run(void *of) { PauseCursor *p = of; p->at = close_cursor(p->thread); }
static int pause_cursor_any(const EXCEPTION_RECORD *fault, const void *of) { (void)fault; (void)of; return EXCEPTION_EXECUTE_HANDLER; }
static u64 pause(Thread *t) {
    if (!t->cursor_at) return 0;
    PauseCursor p = {t, 0};
    if (!sys_guarded(pause_cursor_run, &p, pause_cursor_any)) { t->cursor_at = NULL; return 0; }
    return p.at;
}
#else
static u64 pause(Thread *t) { return t->cursor_at ? close_cursor(t) : 0; }
#endif
static u64 stands_at(const Thread *t) { return *(const volatile u32 *)&t->is_short ? atomic_load(&t->paused_at) : 0; }
void core_pause_others(const Thread *own, int is_due) {
    if (!has_due && !atomic_load(&batches_open)) return;
    AcquireSRWLockExclusive(&pausing);
    if (is_due) has_due = atomic_load(&batches_open) != 0;
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        int is_other = t != own && atomic_load(&t->in_batch);
        u64 at = is_other ? pause(t) : 0;
        if (is_due) t->due_at = at || !is_other ? at : stands_at(t);
    }
    ReleaseSRWLockExclusive(&pausing);
}
static u64 open_cursor(const Thread *t) {
    u64 at = cursor();
    return at ? at : atomic_load(&t->paused_at);
}
static u64 behind(u64 at) {
    u32 hook = (u32)*(const u64 *)at;
    if (hook >= HOOKS) return 0;
    const NoteRule *rule = core_note_rule(hook);
    return at + 8 * (NOTE_ARGUMENTS + rule->count + rule->is_told + rule->takes);
}
int core_wrote_since(void) {
    int wrote = 0;
    if (!has_due) return 0;
    has_due = 0;
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        if (t->due_at && t->cursor != t->due_at && t->cursor != behind(t->due_at)) wrote = 1;
        t->due_at = 0;
    }
    return wrote;
}
static void set_cursor(u64 at) {
    if (!near_at) { core_cursor = at; return; }
    __asm__("movq %0, %%gs:(%1)" : : "r"(at), "r"((u64)near_at) : "memory");
}
static COLLECTOR_NOINLINE void close_own(Thread *t) {
    AcquireSRWLockExclusive(&pausing);
    atomic_store(&t->paused_at, t->cursor);
    set_cursor(0);
    ReleaseSRWLockExclusive(&pausing);
}
static void open_short(Thread *t) {
    atomic_store_explicit(&t->paused_at, t->cursor, memory_order_release);
    *(volatile u32 *)&t->is_short = 1;
    set_cursor(t->cursor);
    atomic_thread_fence(memory_order_seq_cst);
    if (atomic_load_explicit(&core_hour_due, memory_order_relaxed) == DUE) close_own(t);
}

#ifdef _WIN32
typedef struct Way { u32 near_at, index, offset, is_steady; u64 fault; } Way;
EXCEPTION_DISPOSITION core_note_fault(EXCEPTION_RECORD *fault, void *frame, CONTEXT *context, DISPATCHER_CONTEXT *there);
void core_note_way(Way *out) {
#if defined(_WIN32) && !defined(__clang__)
    u64 block = ((const u64 *)read_gs_64(0x58))[_tls_index];
#else
    u64 block = ((const u64 *)__readgsqword(0x58))[_tls_index];
#endif
    *out = (Way){near_at, _tls_index, (u32)((u64)&core_cursor - block), is_steady, (u64)core_note_fault};
}
#endif
void core_notes_open(u32 yes) { short_way = yes; }

static u64 first_of(const Chunk *chunk) { return (u64)chunk + 64; }
static Chunk *add_chunk(void) {
    uint8_t *at = VirtualAlloc(NULL, 2 * CHUNK + SLACK, MEM_RESERVE, PAGE_NOACCESS);
    if (!at) return NULL;
    if (!VirtualAlloc(at + CHUNK, CHUNK + SLACK, MEM_COMMIT, PAGE_READWRITE)) { VirtualFree(at, 0, MEM_RELEASE); return NULL; }
    atomic_fetch_add(&chunks_made, 1);
    return (Chunk *)(at + CHUNK);
}
static Chunk *take_spare(u32 stay) {
    AcquireSRWLockExclusive(&spare_lock);
    Chunk *chunk = spare_count > stay ? spare : NULL;
    if (chunk) { spare = chunk->next; spare_count--; }
    ReleaseSRWLockExclusive(&spare_lock);
    return chunk;
}
static Chunk *take_chunk(void) {
    Chunk *chunk = take_spare(LIE_READY);
    if (!chunk) chunk = add_chunk();
    return chunk ? chunk : take_spare(0);
}
static void drop_chunk(Chunk *chunk) {
    AcquireSRWLockExclusive(&spare_lock);
    int keep = spare_count < KEPT_SPARE;
    if (keep) { chunk->next = spare; spare = chunk; spare_count++; }
    ReleaseSRWLockExclusive(&spare_lock);
    if (!keep) VirtualFree((uint8_t *)chunk - CHUNK, 0, MEM_RELEASE);
}
void core_notes_lie_ready(void) { for (u32 i = 0; i < LIE_READY; i++) { Chunk *chunk = add_chunk(); if (chunk) drop_chunk(chunk); } }
void core_notes_begin(u32 no_slot) {
    core_notes_lie_ready();
    void core_note_rules(void);
    core_note_rules();
    is_steady = has_steady_clock() && !core_reach(AT_COARSE_CLOCK);
    slot = no_slot ? TLS_OUT_OF_INDEXES : TlsAlloc();
    if (slot != TLS_OUT_OF_INDEXES && slot >= NEAR_SLOTS) { TlsFree(slot); slot = TLS_OUT_OF_INDEXES; }
    near_at = slot == TLS_OUT_OF_INDEXES ? 0 : NEAR_AT + 8 * slot;
}
static int next_chunk(Thread *t, u64 at) {
    Chunk *chunk = take_chunk();
    if (!chunk) return 0;
    *chunk = (Chunk){NULL, 0, GetCurrentThreadId()};
    if (t->last) { t->last->end = at; t->last->next = chunk; atomic_fetch_add(&more_chunks, 1); } else t->first = chunk;
    t->last = chunk;
    return 1;
}

int32_t sys_read_8(uint64_t from, uint64_t *to), sys_read_16(uint64_t from, uint64_t *to), sys_read_32(uint64_t from, uint64_t *to), sys_read_64(uint64_t from, uint64_t *to);
void engine_guard_again(uint64_t at);
static int reads(u64 from, u32 width, u64 *to) {
    switch (width) {
        case 8: return sys_read_64(from, to);
        case 4: return sys_read_32(from, to);
        case 2: return sys_read_16(from, to);
        default: return sys_read_8(from, to);
    }
}
static u32 take_words(const NoteRule *rule, const u64 *arguments, u64 *taken) {
    u32 missed = 0;
    for (u32 i = 0; i < rule->takes; i++) {
        const Take *take = &rule->take[i];
        u32 earlier = take->base - MOST_ARGUMENTS;
        u64 base = take->base < MOST_ARGUMENTS ? arguments[take->base] : missed >> earlier & 1 ? 0 : taken[earlier];
        taken[i] = 0;
        if (!base || !reads(base + (i64)take->offset, take->width, &taken[i])) missed |= 1u << i;
    }
    return missed;
}

void core_note(Call *call) {
    Thread *t = call->thread;
    const NoteRule *rule = core_note_rule(call->hook);
    u64 at = t->is_short ? open_cursor(t) : t->cursor, taken[MOST_TAKES];
    if (!(at & CHUNK) || t->last->thread != GetCurrentThreadId()) {
        if (!next_chunk(t, at)) { core_stop(NO_MEMORY, "a note", "no memory to keep it"); return; }
        at = first_of(t->last);
    }
    u64 *note = (u64 *)at, *to = note + NOTE_ARGUMENTS;
    u32 missed = take_words(rule, call->arguments, taken);
    note[NOTE_HOOK] = call->hook | (u64)missed << 32 | BY_SHELL | (core_is_no_writer(t) ? BY_NO_WRITER : 0);
    note[NOTE_CALLER] = call->caller;
    for (u32 i = 0; i < rule->count; i++) *to++ = call->arguments[i];
    if (rule->is_told) *to++ = core_clock();
    for (u32 i = 0; i < rule->takes; i++) *to++ = taken[i];
    t->cursor = (u64)to;
    if (t->is_short) open_short(t); else if (atomic_load_explicit(&t->in_batch, memory_order_relaxed)) core_short_on(t);
}

void core_short_on(Thread *t) {
    if (!short_way || t->is_short || !t->last || t->last->thread != GetCurrentThreadId() || !atomic_load_explicit(&core_watching, memory_order_relaxed) || !core_batches_seen()) return;
    open_short(t);
}
void core_short_off(Thread *t) {
    if (!t->is_short) return;
    t->cursor = open_cursor(t);
    *(volatile u32 *)&t->is_short = 0;
    atomic_signal_fence(memory_order_seq_cst);
    set_cursor(0);
}
void core_batch_begins(Call *call) {
    core_moment_comes();
    core_word_batch_begins();
    call->thread->batch_stack = call->stack;
    atomic_store_explicit(&call->thread->in_batch, 1, memory_order_release);
    atomic_fetch_add(&batches_open, 1);
    core_short_on(call->thread);
}
void core_batch_ends(Thread *t) {
    core_short_off(t);
    if (!atomic_load_explicit(&t->in_batch, memory_order_relaxed)) return;
    atomic_store_explicit(&t->in_batch, 0, memory_order_release);
    atomic_fetch_sub(&batches_open, 1);
    core_word_batch_ends();
}
u32 core_notes_wait(void) { return atomic_load_explicit(&more_chunks, memory_order_relaxed) >= MANY; }

#ifdef _WIN32
EXCEPTION_DISPOSITION core_note_fault(EXCEPTION_RECORD *fault, void *frame, CONTEXT *context, DISPATCHER_CONTEXT *there) {
    (void)frame;
    if (fault->ExceptionFlags & (EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND)) return ExceptionContinueSearch;
    if (fault->ExceptionCode != EXCEPTION_ACCESS_VIOLATION && fault->ExceptionCode != STATUS_GUARD_PAGE_VIOLATION && fault->ExceptionCode != EXCEPTION_IN_PAGE_ERROR) return ExceptionContinueSearch;
    if (fault->ExceptionCode == STATUS_GUARD_PAGE_VIOLATION && fault->NumberParameters > 1) engine_guard_again(fault->ExceptionInformation[1]);
    atomic_fetch_add(&faults, 1);
    context->Rip = there->ImageBase + *(const u32 *)there->HandlerData;
    return ExceptionContinueExecution;
}
#endif

static uint8_t *passed;
void core_passes_at(u64 flags) { passed = (uint8_t *)flags; }
void core_passes_look(void) {
    if (!passed) return;
    for (u32 hook = 0; hook < HOOKS; hook++) {
        u32 count;
        const u32 *tables = core_hook_passes(hook, &count);
        if (!count || !passed[hook]) continue;
        passed[hook] = 0;
        for (u32 i = 0; i < count; i++) core_mark(tables[i], EVERY_ROW);
    }
}

#ifdef _WIN32
static int is_noted(u64 address) {
    if (address) for (u32 hook = 0; hook < HOOKS; hook++) if (core_site_of(hook) == address) return 1;
    return 0;
}
static u64 begin_of(u64 base, const RUNTIME_FUNCTION *entry) {
    for (;;) {
        const uint8_t *unwind = (const uint8_t *)(base + entry->UnwindData);
        if (!(unwind[0] >> 3 & UNW_FLAG_CHAININFO)) return base + entry->BeginAddress;
        entry = (const RUNTIME_FUNCTION *)(unwind + 4 + 2 * ((unwind[2] + 1) & ~1));
    }
}
u32 core_within_note(const Thread *t) {
    CONTEXT at;
    if (!atomic_load_explicit(&t->in_batch, memory_order_relaxed)) return 0;
    RtlCaptureContext(&at);
    while (at.Rsp < t->batch_stack) {
        DWORD64 base, frame;
        void *data;
        RUNTIME_FUNCTION *entry = RtlLookupFunctionEntry(at.Rip, &base, NULL);
        if (entry && is_noted(begin_of(base, entry))) return 1;
        if (entry) RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, at.Rip, entry, &at, &data, &frame, NULL);
        else { at.Rip = *(const u64 *)at.Rsp; at.Rsp += 8; }
        if (is_noted(at.Rip)) return 1;
    }
    return 0;
}
#else
u32 core_within_note(const Thread *t) { (void)t; return 0; }
#endif

static SRWLOCK voids_lock = SRWLOCK_INIT;
static struct { u64 clock, world; } voids[VOIDS_KEPT];
static u32 void_count;
static u64 world_before;
void core_notes_void(u64 before, u64 after) {
    AcquireSRWLockExclusive(&voids_lock);
    if (!void_count) world_before = before;
    if (void_count == VOIDS_KEPT) { void_count = 0; world_before = 0; }
    voids[void_count].clock = core_clock();
    voids[void_count++].world = after;
    ReleaseSRWLockExclusive(&voids_lock);
}
static u64 world_at(u64 clock, u64 now) {
    AcquireSRWLockExclusive(&voids_lock);
    u64 world = void_count ? world_before : now;
    for (u32 i = 0; i < void_count && voids[i].clock <= clock; i++) world = voids[i].world;
    ReleaseSRWLockExclusive(&voids_lock);
    return world;
}

typedef struct List { Thread *thread; Chunk *chunk; u64 at, end; } List;
static List first_lists[256], *lists = first_lists, *now;
static u32 list_room = ARRAYSIZE(first_lists), list_count;
static Call *under_way;
static int is_playing;
static u32 played_hook;

static u64 end_of(const List *l) { return l->chunk == l->thread->last ? l->thread->cursor : l->chunk->end; }
static const u64 *head(List *l) {
    while (l->at >= l->end) {
        if (!l->chunk->next || l->chunk == l->thread->last) return NULL;
        core_moves();
        l->chunk = l->chunk->next;
        l->at = first_of(l->chunk);
        l->end = end_of(l);
    }
    return (const u64 *)l->at;
}
static u64 clock_of(const u64 *note) {
    const NoteRule *rule = core_note_rule((u32)note[NOTE_HOOK]);
    return rule->is_told ? note[NOTE_ARGUMENTS + rule->count] : 0;
}
static List *choose(void) {
    List *first = NULL;
    u64 least = UINT64_MAX;
    const u64 *note = now ? head(now) : NULL;
    if (note && !clock_of(note)) return now;
    for (u32 i = 0; i < list_count; i++) {
        if (!(note = head(&lists[i]))) continue;
        u64 clock = clock_of(note);
        if (!clock) return &lists[i];
        if (clock < least) { least = clock; first = &lists[i]; }
    }
    return first;
}
#if defined(_WIN32) && !defined(__clang__)
WIN_TLS_STORAGE_LOCAL(collector_played_clock, 8, ".quad 0")
WIN_TLS_PTR(u64, collector_played_clock)
#define played_clock (*win_tls_at_collector_played_clock())
WIN_TLS_STORAGE_LOCAL(collector_played_thread, 4, ".long 0")
WIN_TLS_PTR(u32, collector_played_thread)
#define played_thread (*win_tls_at_collector_played_thread())
WIN_TLS_STORAGE_LOCAL(collector_played_by_no_writer, 4, ".long 0")
WIN_TLS_PTR(u32, collector_played_by_no_writer)
#define played_by_no_writer (*win_tls_at_collector_played_by_no_writer())
#else
static __declspec(thread) u64 played_clock;
static __declspec(thread) u32 played_thread, played_by_no_writer;
#endif
u64 core_played(u32 *thread, u32 *by_no_writer) {
    if (played_clock) { *thread = played_thread; *by_no_writer = played_by_no_writer; }
    return played_clock;
}
static void finish_note(void) {
    Call *call = under_way;
    under_way = NULL;
    if (!call) return;
    u32 marks = core_hook_marks(call->hook);
    if (marks != MARKS_NO_MARKS) core_mark(marks, call->row);
    if (call->has_event) core_event(&call->event);
}
u32 core_note_next(Call *call) {
    finish_note();
    played_clock = 0;
    const u64 *note, *from;
    const NoteRule *rule;
    u32 hook;
    for (;;) {
        now = is_playing ? choose() : NULL;
        if (!now) return 0;
        note = (const u64 *)now->at;
        from = note + NOTE_ARGUMENTS;
        hook = (u32)note[NOTE_HOOK];
        rule = core_note_rule(hook);
        if (!core_family_refused(core_hook_family(hook))) break;
        now->at = (u64)(from + rule->count + rule->is_told + rule->takes);
    }
    call->hook = played_hook = hook;
    call->caller = note[NOTE_CALLER];
    call->stack = 0;
    call->row = EVERY_ROW;
    call->has_event = 0;
    for (u32 i = 0; i < 8; i++) call->arguments[i] = i < rule->count ? *from++ : 0;
    if (rule->is_told) { played_clock = *from++; played_thread = now->chunk->thread; }
    for (u32 i = 0; i < MOST_TAKES; i++) call->taken[i] = i < rule->takes ? *from++ : 0;
    call->missed = (u32)(note[NOTE_HOOK] >> 32) & ((1u << MOST_TAKES) - 1);
    call->is_played = 1;
    now->at = (u64)from;
    u32 by_shell = (note[NOTE_HOOK] & BY_SHELL) != 0;
    played_by_no_writer = (note[NOTE_HOOK] & BY_NO_WRITER) != 0;
    if (!by_shell) atomic_fetch_add_explicit(&noted[core_hook_family(hook)], 1, memory_order_relaxed);
    atomic_fetch_add_explicit(by_shell ? &written_long : &written_short, 1, memory_order_relaxed);
    under_way = call;
    return 1 + rule->is_told + 2 * rule->reads;
}
u64 core_noted(u32 family) { return atomic_load(&noted[family]); }

static void empty(Thread *t) {
    for (Chunk *chunk = t->first; chunk != t->last;) { Chunk *next = chunk->next; drop_chunk(chunk); atomic_fetch_sub(&more_chunks, 1); chunk = next; }
    t->first = t->last;
    t->last->next = NULL;
    t->cursor = first_of(t->last);
}
extern u32 core_play(void *unused);
static int plays(void) {
    for (;;) {
        played_hook = HOOKS;
        if (core_try(core_play, NULL, "playing the notes")) return 1;
        under_way = NULL;
        played_clock = 0;
        if (core_is_gone()) return 0;
        if (played_hook == HOOKS) { core_trapped("playing the notes"); return 0; }
        if (!core_give_family_up(played_hook)) return 0;
    }
}
int core_notes_play(void) {
    u32 count = 0;
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) count++;
    if (count > list_room) {
        List *more = core_zeroed(2 * count * sizeof *more);
        if (!more) { core_stop(NO_MEMORY, "the notes", "no memory to play them"); return 0; }
        if (lists != first_lists) core_free(lists);
        lists = more;
        list_room = 2 * count;
    }
    list_count = 0;
    int all = 1;
    for (Thread *t = atomic_load(&core_threads); t; t = t->next) {
        int is_passed = core_reads_past(t) && atomic_load(&t->inside);
        int has_notes = !is_passed && t->first && (t->first != t->last || t->cursor != first_of(t->first));
        t->notes_wait = is_passed || (has_notes && list_count == list_room);
        if (t->notes_wait) all = 0;
        else if (has_notes) {
            List *l = &lists[list_count++];
            *l = (List){t, t->first, first_of(t->first), 0};
            l->end = end_of(l);
        }
    }
    now = NULL;
    under_way = NULL;
    is_playing = 1;
    int played = !list_count || plays();
    is_playing = 0;
    played_clock = 0;
    for (u32 i = 0; i < list_count; i++) empty(lists[i].thread);
    AcquireSRWLockExclusive(&voids_lock);
    if (all) void_count = 0;
    ReleaseSRWLockExclusive(&voids_lock);
    return played;
}
u64 core_played_world(u64 clock, u64 world) { return world_at(clock, world); }

typedef struct NotesReport { u64 short_way, long_way, faults, chunks, is_near; } NotesReport;
void core_notes_report(NotesReport *out) { *out = (NotesReport){atomic_load(&written_short), atomic_load(&written_long), atomic_load(&faults), atomic_load(&chunks_made), near_at != 0}; }
void core_notes_end(void) {
    short_way = 0;
    if (slot != TLS_OUT_OF_INDEXES) TlsFree(slot);
    slot = TLS_OUT_OF_INDEXES;
    near_at = 0;
    passed = NULL;
}
