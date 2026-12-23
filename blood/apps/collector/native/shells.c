/* The frame between the game and Blood, one for each line of hooks.def. Blood runs before and after the
 * game's function and is never on the stack while it runs, so a game exception crosses only C. */
#include "core.h"
#include <intrin.h>

/* What a line says, for C and Blood. */
typedef struct Rules {
    const char *name;
    void *entry, *stub_end;     /* the assembly in front of the shell, up to `stub_end`, or NULL */
    void **original;
    void *before, *after;       /* the Blood callbacks; of a line that sees no end, `before` gets a Notice */
    u32 family, marks, duty, kind;
    u64 site;
} Rules;
static const Rules *rules_of(u32 hook);

/* The gate looks at `inside` and a writer looks at the gate, each after its own store. The writer's side is
 * free: whoever closes the gate makes every processor finish its stores first (gate.c). */
static __forceinline void writer_enters(Thread *t, u32 depth, u32 duty) {
    u32 deeper = (depth + 1) | (duty == BATCH || duty == HOUR ? 0 : HALFWAY);
    atomic_store_explicit(&t->inside, deeper, memory_order_relaxed);
    atomic_signal_fence(memory_order_seq_cst);
    while (depth == 0 && atomic_load_explicit(&core_gate, memory_order_acquire)) {
        atomic_store_explicit(&t->inside, 0, memory_order_release);
        core_wait_at_gate();
        atomic_store_explicit(&t->inside, deeper, memory_order_relaxed);
        atomic_signal_fence(memory_order_seq_cst);
    }
}
static __forceinline void writer_leaves(Thread *t, u32 depth) { atomic_store_explicit(&t->inside, depth, memory_order_release); }

/* The first act of every hooked call, before anything can wait: from here on the DLL can't be unloaded. */
static __forceinline void count_in(Call *call, u32 family) {
    Thread *t = core_own;
    if (t) bump(&t->entered[family]);
    else t = core_arrive(family);
    call->thread = t;
}
/* The last act. An exception skips it, and the count stays raised: Windows still walks our frame long after
 * our own clean-up is done. */
static __forceinline void count_out(const Call *call, u32 family) { bump(&call->thread->left[family]); }

static __forceinline void begin(Call *call) {
    call->depth = atomic_load_explicit(&call->thread->inside, memory_order_relaxed);
    call->row = EVERY_ROW;
    call->has_event = call->counted = 0;
}
static __forceinline void before(Call *call, const Rules *rules) {
    begin(call);
    if (rules->duty & WRITES) writer_enters(call->thread, call->depth, rules->duty);
    if (rules->duty == VOIDS) core_world_void();
    if (rules->duty == HOUR) {
        core_read_before_update();
        call->counted = core_hour_begins();
    }
    call->watched = atomic_load_explicit(&core_watching, memory_order_acquire);
    if (!call->watched || !rules->before || !core_answer(rules->before, call, rules->name)) return;
    if (rules->marks != MARKS_NO_MARKS) core_mark(rules->marks, call->row);
}

/* What `before` named is marked a second time, and what only `after` could name is marked now. Until here the
 * thread was inside a writer, so nobody has read in between. A row that nobody named is every row. */
static __forceinline void after(Call *call, const Rules *rules) {
    i64 named = call->row;
    if (call->watched && atomic_load_explicit(&core_watching, memory_order_acquire)) {
        if (rules->after && !core_answer(rules->after, call, rules->name)) call->has_event = 0;
        if (call->has_event) core_event(&call->event);
    }
    if (rules->marks != MARKS_NO_MARKS) {
        if (rules->before && call->row != named) core_mark(rules->marks, named);
        core_mark(rules->marks, call->row);
    }
    if (rules->duty == VOIDS) core_world_void();
    if (call->counted) { core_hour_ends(call->row); core_update_left(); }
    if (rules->duty & WRITES) writer_leaves(call->thread, call->depth);
    if (rules->duty == BATCH && call->depth == 0) core_batch_left();
}

/* The game threw through the shell. Its data may be half changed and `after` will never see it, so the
 * recording ends here. Everything is put right before Blood is asked for the words, by the first hook it passes. */
extern u32 core_escaped(Call *call);
static __declspec(noinline) void escaped(Call *call, const Rules *rules) {
    int first = core_stop(ESCAPED, rules->name, NULL);
    if (rules->duty == VOIDS) core_world_void();
    if (call->counted) core_hour_ends(call->row);
    if (rules->duty & WRITES) writer_leaves(call->thread, call->depth);
    bump(&call->thread->escaped[rules->family]);
    if (first) core_answer(core_escaped, call, rules->name);
}

/* A call whose end nobody tells us of, or a place in the middle of a function. What is marked here is written after we
 * are gone, so the function must lie within another that the gate waits for. */
static void notice(const u64 *registers, u64 stack, const Rules *rules, u32 hook) {
    Notice n;
    Call *call = &n.call;
    count_in(call, rules->family);
    call->hook = hook;
    call->caller = *(const u64 *)stack;
    call->arguments[0] = registers[13]; call->arguments[1] = registers[12]; call->arguments[2] = registers[7]; call->arguments[3] = registers[6];
    for (u32 i = 0; i < 16; i++) n.registers[i] = registers[i];
    n.stack = stack;
    begin(call);
    int waits = rules->duty & (WRITES | INSIDE);
    if (waits) writer_enters(call->thread, call->depth, rules->duty);
    if (rules->duty == INSIDE && call->depth == 0 && core_batches_seen() && atomic_load(&core_watching)) core_stop(FAILED, rules->name, "the game came here outside of every hooked writer");
    if (rules->duty == VOIDS) core_world_void();
    call->watched = atomic_load_explicit(&core_watching, memory_order_acquire);
    if (call->watched && rules->before) {
        if (!core_answer(rules->before, &n, rules->name)) call->has_event = 0;
        if (call->has_event) core_event(&call->event);
    }
    if (rules->marks != MARKS_NO_MARKS) core_mark(rules->marks, call->row);
    if (waits) writer_leaves(call->thread, call->depth);
    count_out(call, rules->family);
}
void core_noticed(const u64 *registers, u32 hook, u64 stack) { notice(registers, stack, rules_of(hook), hook); }
/* The bridge's nine pushes and the return address lie between the registers and the game's stack. */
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
#define NAMES_1 p0
#define NAMES_2 NAMES_1, p1
#define NAMES_3 NAMES_2, p2
#define NAMES_4 NAMES_3, p3
#define NAMES_5 NAMES_4, p4
#define NAMES_6 NAMES_5, p5
#define NAMES_7 NAMES_6, p6
#define NAMES_8 NAMES_7, p7

/* The Blood callbacks a line asks for. They come from doors.blood. */
#define SAYS_BEFORE(name) extern u32 core_##name##_before(Call *);
#define SAYS_AFTER(name) extern u32 core_##name##_after(Call *);
#define SAYS_BOTH(name) SAYS_BEFORE(name) SAYS_AFTER(name)
#define SAYS_NOTICE(name) extern u32 core_##name##_notice(Notice *);
#define SAYS_NEITHER(name)
#define ASKS_BEFORE(name) (void *)core_##name##_before, NULL
#define ASKS_AFTER(name) NULL, (void *)core_##name##_after
#define ASKS_BOTH(name) (void *)core_##name##_before, (void *)core_##name##_after
#define ASKS_NOTICE(name) (void *)core_##name##_notice, NULL
#define ASKS_NEITHER(name) NULL, NULL

/* Of a call through a table: where it leads, as the assembly in front has read it for this thread. */
__declspec(thread) u64 core_target;
/* A site of the table is a position in the reference build, and how many of its bytes were checked, if not 16. */
#define WITHIN(rva, bytes) ((u64)(rva) | (u64)(bytes) << 32)
#define BY_NAME 0

/* As `collector.hook.Kind`. */
enum { INLINE = 0, PUSHES_FRAME = 2, OVER_CALL = 3, THROUGH_TABLE = 5, MIDDLE = 6 };

#define SHELL(name, family, marks, duty, asks, kind, entry, stub_end, site, type, count, types, find, caller_is) \
    _Static_assert(MARKS_##marks == MARKS_NO_MARKS || ((duty) & WRITES), "a function that changes rows waits at the gate"); \
    _Static_assert((duty) != INSIDE, "a function whose end is seen is a writer itself"); \
    SAYS_##asks(name) \
    typedef type (*Type_##name)(TYPES_##count types); \
    void *original_##name; \
    type enter_##name(TYPES_##count types); \
    static const Rules rules_##name = {#name, (void *)entry, (void *)stub_end, &original_##name, ASKS_##asks(name), FAMILY_##family, MARKS_##marks, duty, kind, site}; \
    type enter_##name(TYPES_##count types) { \
        const Rules *rules = &rules_##name; \
        Type_##name original = (Type_##name)(find); \
        Call call; \
        type value; \
        int returned = 0; \
        count_in(&call, FAMILY_##family); \
        call.hook = HOOK_##name; \
        call.caller = (u64)_ReturnAddress() + (caller_is); \
        EACH_##count(KEEP) \
        before(&call, rules); \
        __try { \
            value = original(NAMES_##count); \
            returned = 1; \
        } __finally { \
            if (!returned) escaped(&call, rules); \
        } \
        call.result = BITS(value); \
        after(&call, rules); \
        count_out(&call, FAMILY_##family); \
        return value; \
    }
#define HOOK(name, family, marks, duty, asks, site, type, count, types) SHELL(name, family, marks, duty, asks, INLINE, enter_##name, NULL, site, type, count, types, original_##name, 0)
#define CALL(name, family, marks, duty, asks, site, type, count, types) SHELL(name, family, marks, duty, asks, OVER_CALL, enter_##name, NULL, site, type, count, types, original_##name, 0)
#define INDIRECT(name, family, marks, duty, asks, site, slot, type, count, types) \
    extern char core_pass_##name[], core_passed_##name[]; \
    SHELL(name, family, marks, duty, asks, THROUGH_TABLE, core_pass_##name, core_passed_##name, site, type, count, types, core_target, 1)
/* The lines that see no end. A write they tell of is over when nobody tells us, so it has to lie INSIDE a hooked writer. */
#define NOTICED(name, family, marks, duty, asks, kind, entry, stub_end, site) \
    _Static_assert((duty) == LOOKS || (duty) == INSIDE || (duty) == VOIDS, "this kind of line doesn't see the function's end"); \
    _Static_assert(MARKS_##marks == MARKS_NO_MARKS || (duty) == INSIDE, "a line that marks and sees no end is INSIDE a writer"); \
    SAYS_##asks(name) \
    void *original_##name; \
    static const Rules rules_##name = {#name, (void *)entry, (void *)stub_end, &original_##name, ASKS_##asks(name), FAMILY_##family, MARKS_##marks, duty, kind, site};
#define PASSES(name, family, marks, duty, asks, kind, site) \
    extern char core_pass_##name[], core_passed_##name[]; \
    NOTICED(name, family, marks, duty, asks, kind, core_pass_##name, core_passed_##name, site)
#define COUNTED(name, family, marks, duty, asks, site) PASSES(name, family, marks, duty, asks, INLINE, site)
#define COUNTED_CALL(name, family, marks, duty, asks, site) PASSES(name, family, marks, duty, asks, OVER_CALL, site)
#define PUSH_FRAME(name, family, marks, duty, asks, site) PASSES(name, family, marks, duty, asks, PUSHES_FRAME, site)
extern void core_keep_wide(const u64 *registers, u64 hook);
#define TAP(name, family, marks, duty, asks, site) NOTICED(name, family, marks, duty, asks, MIDDLE, core_keep_wide, NULL, site)
#include "lines.h"

#define ROW(name, ...) &rules_##name,
#define HOOK ROW
#define CALL ROW
#define INDIRECT ROW
#define COUNTED ROW
#define COUNTED_CALL ROW
#define PUSH_FRAME ROW
#define TAP ROW
static const Rules *const all[] = {
#include "lines.h"
};
static const Rules *rules_of(u32 hook) { return all[hook]; }
/* They are placed in this order and taken out in the opposite one. */
_Static_assert(HOOK_batch == HOOKS - 2 && HOOK_hourly == HOOKS - 1, "the batch and then the hourly update stand last");

/* As in `native.blood`. */
typedef struct Entry { u64 entry, stub, stub_end, site; u32 family, marks, duty, kind; } Entry;
u32 core_hooks(void) { return HOOKS; }
const char *core_hook(u32 hook, Entry *entry) {
    const Rules *rules = all[hook];
    u64 at = (u64)rules->entry, end = (u64)rules->stub_end;
    *entry = (Entry){at, end ? at : 0, end, rules->site, rules->family, rules->marks, rules->duty, rules->kind};
    return rules->name;
}
void core_bind(u32 hook, u64 original) { *all[hook]->original = (void *)original; }

/* The families: what they are called in the status, why the recording can't do without one, if it can't, and which others
 * it stands on. One that can't be hooked takes with it those that stand on it. */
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
const char *core_family_text(u32 family) { return families[family].text; }
const char *core_family_essential(u32 family) { return families[family].essential; }
u32 core_family_needs(u32 family, u32 other) {
    for (u32 i = 0; i < families[family].needed; i++) if (families[family].needs[i] == other) return 1;
    return 0;
}

/* The table each marked table's family is asked for, so that one without its hooks is read whole. */
#define MARKS(name, family) FAMILY_##family,
static const u32 marked_by[] = {
#include "lines.h"
    FAMILIES
};
static _Atomic(u32) refused[FAMILIES];
/* `family` goes without its hooks: nothing vouches for the rows of its tables. */
void core_family_refuse(u32 family) {
    atomic_store(&refused[family], 1);
    for (u32 table = 0; table < MARKED_TABLES; table++) if (marked_by[table] == family) core_marks_blind(table);
}
u32 core_family_refused(u32 family) { return atomic_load(&refused[family]); }
