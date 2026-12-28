#include "core.h"

typedef struct Rules {
    const char *name;
    void *entry;
    void **original;
    void *before, *after;
    u32 family, marks, duty, kind;
    u64 site;
    u32 sees_end, noted;
    u32 count;
    uint8_t kinds[8];
    u32 target, passes;
    const u32 *passed;
} Rules;
static const Rules *rules_of(u32 hook);
static _Atomic(u32) refused[FAMILIES], refusals;
u32 core_family_refused(u32 family) { return atomic_load_explicit(&refused[family], memory_order_acquire); }

static __forceinline void tell_inside(Thread *t, u32 depth, u32 inside) {
    atomic_store_explicit(&t->inside, inside, memory_order_relaxed);
    if (depth == 0 && atomic_load_explicit(&core_fences, memory_order_relaxed)) atomic_thread_fence(memory_order_seq_cst);
    else atomic_signal_fence(memory_order_seq_cst);
}
static __forceinline u32 hour_is_due(void) { return atomic_load_explicit(&core_hour_due, memory_order_relaxed); }
static __forceinline void writer_leaves(Thread *t, u32 depth) {
    atomic_store_explicit(&t->inside, depth, memory_order_release);
    atomic_signal_fence(memory_order_seq_cst);
    if (depth == 0 && atomic_load_explicit(&core_gate, memory_order_relaxed)) core_writer_left();
}
static __declspec(noinline) int stand_aside(Thread *t, u32 depth) {
    if (core_reads_past(t)) { core_wait_at_gate(); return 1; }
    if (depth != 1 || !core_may_stand_aside(t)) return 0;
    core_short_off(t);
    writer_leaves(t, 0);
    for (int has_waited = 0;;) {
        if (hour_is_due() == DUE) { core_wait_for_hour(0); has_waited = 1; }
        tell_inside(t, 0, depth);
        int is_shut = atomic_load_explicit(&core_gate, memory_order_acquire) != 0;
        if (!is_shut && (has_waited || hour_is_due() != DUE)) break;
        writer_leaves(t, 0);
        if (is_shut) core_wait_at_gate();
    }
    if (hour_is_due() == DUE) core_hour_is_late(LATE);
    core_short_on(t);
    return 1;
}
static __forceinline void writer_enters(Thread *t, u32 depth, u32 duty, u32 family) {
    int waited = 0, asked = 0;
    int first = depth == 0 && duty != HOUR;
    if (duty == VOIDS) core_read_before_load();
    if (depth && duty != HOUR && (hour_is_due() == DUE || atomic_load_explicit(&core_gate, memory_order_relaxed))) {
        if (stand_aside(t, depth)) bump(&t->waited[family]);
        else if (hour_is_due() == DUE) core_hour_is_late(LATE);
    }
    if (first && (hour_is_due() || (duty == BATCH && atomic_load_explicit(&core_world_waits, memory_order_relaxed))) && core_wait_for_hour(duty == BATCH)) {
        waited = 1;
        bump(&t->waited[family]);
    }
    u32 deeper = (depth + 1) | (duty == BATCH || duty == HOUR ? 0 : HALFWAY);
    tell_inside(t, depth, deeper);
    while (depth == 0 && (atomic_load_explicit(&core_gate, memory_order_acquire) || (first && !asked && hour_is_due() == DUE))) {
        writer_leaves(t, 0);
        if (!waited++) bump(&t->waited[family]);
        if (hour_is_due() == DUE) { asked = 1; core_wait_for_hour(duty == BATCH); } else core_wait_at_gate();
        tell_inside(t, depth, deeper);
    }
    if (first && hour_is_due() == DUE) core_hour_is_late(LATE);
}
static __forceinline void looker_enters(const Thread *t) {
    if (hour_is_due() == DUE && !core_is_no_writer(t)) core_hour_is_late(LATE);
}

static __forceinline void count_in(Call *call, u32 family) {
    enum { TIMED_OF = 4096, FIRST_TIMED = 64 };
    Thread *t = core_own;
    u64 earlier;
    if (t) {
        earlier = bump(&t->entered[family]);
    } else {
        t = core_arrive(family);
        earlier = atomic_load_explicit(&t->entered[family], memory_order_relaxed) - 1;
    }
    call->thread = t;
    call->timed = family == FAMILY_hours || earlier % TIMED_OF == FIRST_TIMED;
    call->begun = call->original = 0;
}
static __forceinline void count_out(const Call *call, u32 family) {
    if (call->timed) core_timed(call, family);
    bump(&call->thread->left[family]);
}
static __forceinline void time_ours(Call *call) { if (call->timed) call->begun = core_ticks(); }
static __forceinline void time_original(Call *call) { if (call->timed) call->original = core_ticks() - call->original; }

enum { ASKED = 1, HEARD };
static __forceinline u32 ask_callback(void *callback, void *of, const Rules *rules, u32 hook) {
    u32 answer = core_try(callback, of, rules->name);
    if (!answer && !core_is_gone()) core_give_family_up(hook);
    return answer;
}
static __forceinline void begin(Call *call) {
    call->depth = atomic_load_explicit(&call->thread->inside, memory_order_relaxed);
    call->row = EVERY_ROW;
    call->has_event = call->counted = 0;
    call->kept[0] = call->kept[1] = 0;
}
static __forceinline void before(Call *call, const Rules *rules) {
    begin(call);
    if (rules->duty & WRITES) writer_enters(call->thread, call->depth, rules->duty, rules->family);
    else looker_enters(call->thread);
    if (rules->duty == HOUR) core_read_before_update();
    time_ours(call);
    if (rules->duty == VOIDS) core_world_void();
    if (rules->duty == HOUR) call->counted = core_hour_begins();
    call->watched = atomic_load_explicit(&core_watching, memory_order_acquire) ? ASKED : 0;
    if (rules->duty == BATCH && call->depth == 0) core_batch_begins(call);
    if (!call->watched || core_family_refused(rules->family)) return;
    if (rules->noted) { core_note(call); return; }
    if (!rules->before) return;
    if (ask_callback(rules->before, call, rules, call->hook)) call->watched = HEARD;
    else { call->row = EVERY_ROW; call->has_event = 0; }
    if (rules->marks != MARKS_NO_MARKS) core_mark(rules->marks, call->row);
}

static __forceinline void after(Call *call, const Rules *rules) {
    i64 named = call->row;
    if (rules->duty & WRITES && atomic_load_explicit(&core_gate, memory_order_relaxed) && core_reads_past(call->thread)) core_wait_at_gate();
    if (!(rules->duty & WRITES) && rules->after) looker_enters(call->thread);
    if (call->watched && (atomic_load_explicit(&core_watching, memory_order_acquire) || (call->watched == HEARD && atomic_load(&core_lapsed)))) {
        int is_out = core_family_refused(rules->family) != 0;
        if (rules->after && (!is_out || call->watched == HEARD) && !ask_callback(rules->after, call, rules, call->hook)) { call->row = EVERY_ROW; is_out = 1; }
        if (call->has_event && !is_out) core_event(&call->event);
    }
    if (rules->marks != MARKS_NO_MARKS && !(rules->noted && call->watched)) {
        if (rules->before && call->row != named) core_mark(rules->marks, named);
        core_mark(rules->marks, call->row);
    }
    if (rules->duty == VOIDS) core_world_void();
    if (call->counted) {
        if (!atomic_load(&core_stopped)) call->row = core_hour_of(call->arguments[0]);
        core_hour_ends(call->row);
        core_update_left();
        if (!atomic_load(&call->thread->in_batch)) core_hour_is_over();
    }
    if (rules->duty == BATCH && call->depth == 0) {
        if (hour_is_due() && !core_reader()) core_hour_is_late(LATE);
        core_batch_ends(call->thread);
    }
    if (rules->duty & WRITES) writer_leaves(call->thread, call->depth);
    if (rules->duty == BATCH && call->depth == 0) core_batch_left();
}

extern u32 core_escaped(Call *call);
static __declspec(noinline) void escaped(Call *call, const Rules *rules) {
    int first = core_stop(ESCAPED, rules->name, NULL);
    if (rules->duty == VOIDS) core_world_void();
    if (call->counted) core_hour_ends(call->row);
    if (rules->duty == BATCH && call->depth == 0) core_batch_ends(call->thread);
    if (rules->duty & WRITES) writer_leaves(call->thread, call->depth);
    bump(&call->thread->escaped[rules->family]);
    if (first) core_answer(core_escaped, call, rules->name);
}

static void notice(const u64 *registers, u64 stack, const Rules *rules, u32 hook) {
    Notice n;
    Call *call = &n.call;
    count_in(call, rules->family);
    call->hook = hook;
    call->caller = *(const u64 *)stack;
    call->stack = stack;
    call->arguments[0] = registers[13]; call->arguments[1] = registers[12]; call->arguments[2] = registers[7]; call->arguments[3] = registers[6];
    for (u32 i = 0; i < 16; i++) n.registers[i] = registers[i];
    n.stack = stack;
    begin(call);
    int waits = rules->duty & (WRITES | INSIDE) || rules->noted;
    if (waits) writer_enters(call->thread, call->depth, rules->noted ? WRITES : rules->duty, rules->family); else looker_enters(call->thread);
    time_ours(call);
    if (rules->duty == INSIDE && call->depth == 0 && core_batches_seen() && atomic_load(&core_watching)) core_stop(FAILED, rules->name, "the game came here outside of every hooked writer");
    if (rules->duty == VOIDS) core_world_void();
    call->watched = atomic_load_explicit(&core_watching, memory_order_acquire);
    if (call->watched && rules->noted && !core_family_refused(rules->family)) {
        const NoteRule *rule = core_note_rule(hook);
        for (u32 i = 0; i < rule->count; i++) call->arguments[i] = registers[rule->from[i]];
        core_note(call);
    }
    if (call->watched && rules->before && !core_family_refused(rules->family)) {
        if (!ask_callback(rules->before, &n, rules, hook)) { call->row = EVERY_ROW; call->has_event = 0; }
        if (call->has_event) core_event(&call->event);
    }
    if (rules->marks != MARKS_NO_MARKS) core_mark(rules->marks, call->row);
    if (waits) writer_leaves(call->thread, call->depth);
    count_out(call, rules->family);
}
void core_noticed(const u64 *registers, u32 hook, u64 stack) { notice(registers, stack, rules_of(hook), hook); }
enum { RETURN_SLOT = 25 };
void core_tapped(const u64 *registers, u64 hook) { notice(registers, (u64)&registers[RETURN_SLOT], rules_of((u32)hook), (u32)hook); }

static __forceinline u64 bits_of_f64(f64 value) { union { f64 value; u64 bits; } u = {value}; return u.bits; }
static __forceinline u64 bits_of_f32(f32 value) { union { f32 value; u32 bits; } u = {value}; return u.bits; }
static __forceinline u64 bits_of_i32(i32 value) { return (u64)(i64)value; }
static __forceinline u64 bits_of_word(u64 value) { return value; }
#define BITS(value) _Generic((value), f64: bits_of_f64, f32: bits_of_f32, i32: bits_of_i32, default: bits_of_word)(value)

#define TYPES_1(a) a p0
#define TYPES_2(a, b) TYPES_1(a), b p1
#define TYPES_3(a, b, c) TYPES_2(a, b), c p2
#define TYPES_4(a, b, c, d) TYPES_3(a, b, c), d p3
#define TYPES_5(a, b, c, d, e) TYPES_4(a, b, c, d), e p4
#define TYPES_6(a, b, c, d, e, f) TYPES_5(a, b, c, d, e), f p5
#define TYPES_7(a, b, c, d, e, f, g) TYPES_6(a, b, c, d, e, f), g p6
#define TYPES_8(a, b, c, d, e, f, g, h) TYPES_7(a, b, c, d, e, f, g), h p7
#define EACH_1(use) use(0)
#define EACH_2(use) EACH_1(use) use(1)
#define EACH_3(use) EACH_2(use) use(2)
#define EACH_4(use) EACH_3(use) use(3)
#define EACH_5(use) EACH_4(use) use(4)
#define EACH_6(use) EACH_5(use) use(5)
#define EACH_7(use) EACH_6(use) use(6)
#define EACH_8(use) EACH_7(use) use(7)
#define KEEP(n) call.arguments[n] = BITS(p##n);
#define KIND(type) _Generic((type){0}, f64: 3, f32: 3, i32: 2, u32: 1, default: 0)
#define KINDS_1(a) KIND(a)
#define KINDS_2(a, b) KINDS_1(a), KIND(b)
#define KINDS_3(a, b, c) KINDS_2(a, b), KIND(c)
#define KINDS_4(a, b, c, d) KINDS_3(a, b, c), KIND(d)
#define KINDS_5(a, b, c, d, e) KINDS_4(a, b, c, d), KIND(e)
#define KINDS_6(a, b, c, d, e, f) KINDS_5(a, b, c, d, e), KIND(f)
#define KINDS_7(a, b, c, d, e, f, g) KINDS_6(a, b, c, d, e, f), KIND(g)
#define KINDS_8(a, b, c, d, e, f, g, h) KINDS_7(a, b, c, d, e, f, g), KIND(h)
#define NAMES_1 p0
#define NAMES_2 NAMES_1, p1
#define NAMES_3 NAMES_2, p2
#define NAMES_4 NAMES_3, p3
#define NAMES_5 NAMES_4, p4
#define NAMES_6 NAMES_5, p5
#define NAMES_7 NAMES_6, p6
#define NAMES_8 NAMES_7, p7

#define SAYS_BEFORE(name) extern u32 core_##name##_before(Call *);
#define SAYS_AFTER(name) extern u32 core_##name##_after(Call *);
#define SAYS_BOTH(name) SAYS_BEFORE(name) SAYS_AFTER(name)
#define SAYS_NOTICE(name) extern u32 core_##name##_notice(Notice *);
#define SAYS_NEITHER(name)
#define SAYS_NOTED(name)
#define ASKS_BEFORE(name) (void *)core_##name##_before, NULL
#define ASKS_AFTER(name) NULL, (void *)core_##name##_after
#define ASKS_BOTH(name) (void *)core_##name##_before, (void *)core_##name##_after
#define ASKS_NOTICE(name) (void *)core_##name##_notice, NULL
#define ASKS_NEITHER(name) NULL, NULL
#define ASKS_NOTED(name) NULL, NULL
enum { IS_BEFORE, IS_AFTER = 0, IS_BOTH = 0, IS_NEITHER = 0, IS_NOTICE = 0, IS_NOTED };

__declspec(thread) u64 core_target;
__declspec(thread) u64 core_seen[17];
u64 core_passed(u32 which) { return which < ARRAYSIZE(core_seen) ? core_seen[which] : 0; }
#define WITHIN(rva, bytes) ((u64)(rva) | (u64)(bytes) << 32)
#define BY_NAME 0
#define IN_LOOP 0xffffffffull

enum { INLINE = 0, PUSHES_FRAME = 2, OVER_CALL = 3, THROUGH_TABLE = 5, MIDDLE = 6, SKIPS = 7 };

#ifdef _WIN32
#define ARRIVES
#define THROUGH(...) __try { __VA_ARGS__ } __finally { if (!returned) escaped(&call, rules); }
#define COMES_BACK
#else
#include "../../collector_linux/native/arrives.h"
#endif

#define SHELL(name, family, marks, duty, asks, kind, entry, site, type, count, types, find, caller_is) \
    _Static_assert(MARKS_##marks == MARKS_NO_MARKS || ((duty) & WRITES), "a function that changes rows waits at the gate"); \
    _Static_assert((duty) != INSIDE, "a function whose end is seen is a writer itself"); \
    _Static_assert(!IS_##asks || (duty) != LOOKS, "a note is written by a writer: whoever only looks is never waited for, so the reader may empty his list under him"); \
    SAYS_##asks(name) \
    typedef type (*Type_##name)(TYPES_##count types); \
    void *original_##name; \
    type enter_##name(TYPES_##count types); \
    static const Rules rules_##name = {#name, (void *)entry, &original_##name, ASKS_##asks(name), FAMILY_##family, MARKS_##marks, duty, kind, site, 1, IS_##asks, count, {KINDS_##count types}, 0, 0, NULL}; \
    type enter_##name(TYPES_##count types) { \
        const Rules *rules = &rules_##name; \
        Type_##name original = (Type_##name)(find); \
        Call call; \
        type value; \
        int returned = 0; \
        count_in(&call, FAMILY_##family); \
        call.hook = HOOK_##name; \
        call.caller = (u64)_ReturnAddress() + (caller_is); \
        call.stack = (u64)_AddressOfReturnAddress(); \
        EACH_##count(KEEP) \
        ARRIVES \
        before(&call, rules); \
        time_original(&call); \
        THROUGH(value = original(NAMES_##count); returned = 1;) \
        time_original(&call); \
        call.result = BITS(value); \
        COMES_BACK \
        after(&call, rules); \
        count_out(&call, FAMILY_##family); \
        return value; \
    }
#define HOOK(name, family, marks, duty, asks, site, type, count, types) SHELL(name, family, marks, duty, asks, INLINE, enter_##name, site, type, count, types, original_##name, 0)
#define CALL(name, family, marks, duty, asks, site, type, count, types) SHELL(name, family, marks, duty, asks, OVER_CALL, enter_##name, site, type, count, types, original_##name, 0)
#define CALL_SEEN(name, family, marks, duty, asks, site, type, count, types) \
    extern char core_pass_##name[]; \
    SHELL(name, family, marks, duty, asks, OVER_CALL, core_pass_##name, site, type, count, types, original_##name, 0)
#define INDIRECT(name, family, marks, duty, asks, site, slot, type, count, types) \
    extern char core_pass_##name[]; \
    SHELL(name, family, marks, duty, asks, THROUGH_TABLE, core_pass_##name, site, type, count, types, core_target, 1)
#define NOTICED(name, family, marks, duty, asks, kind, entry, site) \
    _Static_assert((duty) == LOOKS || (duty) == INSIDE || (duty) == VOIDS, "this kind of line doesn't see the function's end"); \
    _Static_assert(MARKS_##marks == MARKS_NO_MARKS || (duty) == INSIDE, "a line that marks and sees no end is INSIDE a writer"); \
    _Static_assert(!IS_##asks || (duty) == LOOKS, "a place that leaves a note only looks"); \
    SAYS_##asks(name) \
    void *original_##name; \
    static const Rules rules_##name = {#name, (void *)entry, &original_##name, ASKS_##asks(name), FAMILY_##family, MARKS_##marks, duty, kind, site, 0, IS_##asks, 0, {0}, 0, 0, NULL};
#define PASSES(name, family, marks, duty, asks, kind, site) \
    extern char core_pass_##name[]; \
    NOTICED(name, family, marks, duty, asks, kind, core_pass_##name, site)
#define COUNTED(name, family, marks, duty, asks, site) PASSES(name, family, marks, duty, asks, INLINE, site)
#define COUNTED_CALL(name, family, marks, duty, asks, site) PASSES(name, family, marks, duty, asks, OVER_CALL, site)
#define PUSH_FRAME(name, family, marks, duty, asks, site) PASSES(name, family, marks, duty, asks, PUSHES_FRAME, site)
extern void core_keep_wide(const u64 *registers, u64 hook);
#define TAP(name, family, marks, duty, asks, site) NOTICED(name, family, marks, duty, asks, MIDDLE, core_keep_wide, site)
#define TABLE(name) MARKS_##name
#define PASS(name, family, marks, duty, asks, site, hook, ...) \
    _Static_assert(MARKS_##marks == MARKS_NO_MARKS && (duty) == LOOKS, "a pass tells of its tables alone"); \
    SAYS_##asks(name) \
    static const u32 passed_##name[] = {__VA_ARGS__}; \
    static void *original_##name; \
    static const Rules rules_##name = {#name, NULL, &original_##name, ASKS_##asks(name), FAMILY_##family, MARKS_##marks, duty, SKIPS, site, 0, 0, 0, {0}, HOOK_##hook, ARRAYSIZE(passed_##name), passed_##name};
#include "lines.h"

#define ROW(name, ...) &rules_##name,
#define PASS ROW
#define HOOK ROW
#define CALL ROW
#define CALL_SEEN ROW
#define INDIRECT ROW
#define COUNTED ROW
#define COUNTED_CALL ROW
#define PUSH_FRAME ROW
#define TAP ROW
static const Rules *const all[] = {
#include "lines.h"
};
static const Rules *rules_of(u32 hook) { return all[hook]; }
_Static_assert(HOOK_batch == HOOKS - 2 && HOOK_hourly == HOOKS - 1, "the batch and then the hourly update stand last");

u32 core_hook_family(u32 hook) { return all[hook]->family; }
u32 core_hook_marks(u32 hook) { return all[hook]->marks; }
#define TAKES(base, offset, width) {base, width, offset}
#define WORD(earlier) (MOST_ARGUMENTS + (earlier))
enum { SAYS_FROM = UINT8_MAX - 2, SAYS_READS, SAYS_TELLS };
enum { REGISTER_R15, REGISTER_R14, REGISTER_R13, REGISTER_R12, REGISTER_R11, REGISTER_R10, REGISTER_R9, REGISTER_R8, REGISTER_Rdi, REGISTER_Rsi, REGISTER_Rbp, REGISTER_Rbx, REGISTER_Rdx, REGISTER_Rcx, REGISTER_Rax, REGISTER_Flags };
#define FROM(register) {SAYS_FROM, REGISTER_##register, 0}
#define TELLS {SAYS_TELLS, 0, 0}
#define READS {SAYS_READS, 0, 0}
#define NOTE(name, ...) \
    static const Take takes_##name[] = {{0, 0, 0} __VA_OPT__(,) __VA_ARGS__}; \
    _Static_assert(ARRAYSIZE(takes_##name) <= MOST_TAKES + MOST_ARGUMENTS + 3, "a note takes six words at the most");
#include "lines.h"
#define NOTE(name, ...) {HOOK_##name, ARRAYSIZE(takes_##name) - 1, takes_##name + 1},
static const struct { u32 hook, takes; const Take *take; } notes[] = {
#include "lines.h"
    {HOOKS, 0, NULL}
};
static NoteRule note_rules[HOOKS];
void core_note_rules(void) {
    for (u32 i = 0; notes[i].hook != HOOKS; i++) {
        const Rules *rules = all[notes[i].hook];
        NoteRule *rule = &note_rules[notes[i].hook];
        *rule = (NoteRule){.count = rules->count < MOST_ARGUMENTS ? rules->count : MOST_ARGUMENTS};
        for (u32 k = 0; k < rule->count; k++) rule->kinds[k] = rules->kinds[k];
        for (u32 k = 0; k < notes[i].takes; k++)
            if (notes[i].take[k].base == SAYS_TELLS) rule->is_told = 1;
            else if (notes[i].take[k].base == SAYS_READS) rule->reads = 1;
            else if (notes[i].take[k].base == SAYS_FROM) { if (rule->count < MOST_ARGUMENTS) rule->from[rule->count++] = notes[i].take[k].width; }
            else if (rule->takes < MOST_TAKES) rule->take[rule->takes++] = notes[i].take[k];
    }
}
const NoteRule *core_note_rule(u32 hook) { return &note_rules[hook]; }
u32 core_note_plan(u32 hook, NoteRule *out) { *out = note_rules[hook]; return all[hook]->noted; }

#define OWN(name, argument, offset, index_site) \
    _Static_assert((argument) < MOST_ARGUMENTS && (offset) >= 0, "a thread's own block is named by one of the first four arguments");
#include "lines.h"
#define OWN(name, argument, offset, index_site) {HOOK_##name, {argument, offset, index_site}},
static const struct { u32 hook; OwnRule rule; } owns[] = {
#include "lines.h"
    {HOOKS, {0, 0, 0}}
};
u32 core_own_rule(u32 hook, OwnRule *out) {
    for (u32 i = 0; owns[i].hook != HOOKS; i++) if (owns[i].hook == hook) { *out = owns[i].rule; return 1; }
    return 0;
}

const u32 *core_hook_passes(u32 hook, u32 *count) { *count = all[hook]->passes; return all[hook]->passed; }
const char *core_hook_name(u32 hook) { return hook < HOOKS ? all[hook]->name : "a hook"; }

typedef struct Entry { u64 entry, site; u32 family, marks, duty, kind; } Entry;
u32 core_hooks(void) { return HOOKS; }
const char *core_hook(u32 hook, Entry *entry) {
    const Rules *rules = all[hook];
    *entry = (Entry){rules->kind == SKIPS ? (u64)*all[rules->target]->original : (u64)rules->entry, rules->site, rules->family, rules->marks, rules->duty, rules->kind};
    return rules->name;
}
static u64 sites[HOOKS];
void core_bind(u32 hook, u64 original, u64 site) { *all[hook]->original = (void *)original; sites[hook] = site; }
u32 core_target_of(u32 hook) { return all[hook]->target; }
u64 core_target_site(u32 hook) { return sites[all[hook]->target]; }
u64 core_site_of(u32 hook) { enum { CALL_BYTES = 5 }; return !all[hook]->noted || !sites[hook] ? 0 : all[hook]->kind == OVER_CALL ? sites[hook] + CALL_BYTES : sites[hook]; }

typedef struct Family { const char *text, *essential; const u32 *needs; u32 needed; } Family;
#undef OPTIONAL
#define OPTIONAL NULL
#define USES(name) FAMILY_##name
#define FAMILY(name, text, essential, ...) static const u32 needs_##name[] = {FAMILIES __VA_OPT__(,) __VA_ARGS__};
#include "lines.h"
#define FAMILY(name, text, essential, ...) {text, essential, needs_##name + 1, sizeof needs_##name / sizeof(u32) - 1},
static const Family families[] = {
#include "lines.h"
};
u32 core_families(void) { return FAMILIES; }
u32 core_family_sees(u32 family) {
    enum { ENDS = 1, PLACES_ONLY = 2 };
    u32 sees = 0;
    for (u32 hook = 0; hook < HOOKS; hook++) if (all[hook]->family == family) sees |= all[hook]->sees_end ? ENDS : PLACES_ONLY;
    return sees;
}
const char *core_family_text(u32 family) { return families[family].text; }
const char *core_family_essential(u32 family) { return families[family].essential; }
u32 core_family_needs(u32 family, u32 other) {
    for (u32 i = 0; i < families[family].needed; i++) if (families[family].needs[i] == other) return 1;
    return 0;
}

#define MARKS(name, family, ...) static const u32 marks_of_##name[] = {FAMILY_##family __VA_OPT__(,) __VA_ARGS__};
#include "lines.h"
#define MARKS(name, ...) {marks_of_##name, sizeof marks_of_##name / sizeof(u32)},
static const struct { const u32 *families; u32 count; } marked_by[] = {
#include "lines.h"
    {NULL, 0}
};
void core_family_refuse(u32 family) {
    for (u32 table = 0; table < MARKED_TABLES; table++)
        for (u32 i = 0; i < marked_by[table].count; i++) if (marked_by[table].families[i] == family) core_marks_blind(table);
    if (!atomic_exchange(&refused[family], 1)) atomic_fetch_add(&refusals, 1);
}
enum { CAUSE = 400 };
static SRWLOCK causes_lock = SRWLOCK_INIT;
static char causes[FAMILIES][CAUSE];
static void take_family_out(u32 family, const char *cause) {
    AcquireSRWLockExclusive(&causes_lock);
    int is_first = !core_family_refused(family);
    if (is_first) { core_join(causes[family], CAUSE, cause, NULL, NULL); core_family_refuse(family); }
    ReleaseSRWLockExclusive(&causes_lock);
    if (!is_first) return;
    char line[200];
    core_join(line, sizeof line, "hook family ", families[family].text, " withdrawn: ");
    core_step(line, causes[family], -1);
}
u32 core_family_withdraw(u32 family, const char *cause) {
    uint8_t goes[FAMILIES] = {0};
    goes[family] = 1;
    for (int more = 1; more;) {
        more = 0;
        for (u32 one = 0; one < FAMILIES; one++)
            for (u32 i = 0; i < families[one].needed; i++) if (!goes[one] && goes[families[one].needs[i]]) goes[one] = more = 1;
    }
    for (u32 one = 0; one < FAMILIES; one++) if (goes[one] && families[one].essential) return 0;
    char behind[CAUSE], head[200];
    core_join(head, sizeof head, "forwarder ", families[family].text, " withdrawn: ");
    core_join(behind, sizeof behind, head, cause, NULL);
    take_family_out(family, cause);
    for (u32 one = 0; one < FAMILIES; one++) if (goes[one] && one != family) take_family_out(one, behind);
    return 1;
}
void core_family_cause(u32 family, uint8_t *out, size_t room, u64 *length) {
    AcquireSRWLockExclusive(&causes_lock);
    size_t n = strlen(causes[family]);
    *length = n < room ? n : room;
    memcpy(out, causes[family], *length);
    ReleaseSRWLockExclusive(&causes_lock);
}
u32 core_refusals(void) { return atomic_load(&refusals); }
u32 core_is_watched(u32 table) {
    if (table >= MARKED_TABLES) return 0;
    for (u32 i = 0; i < marked_by[table].count; i++) if (core_family_refused(marked_by[table].families[i])) return 0;
    return 1;
}
